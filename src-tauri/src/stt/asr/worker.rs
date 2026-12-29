//! Runs one streaming session per speaker, each on its own thread, and reports captions and
//! turn ends. Engine sessions may borrow the engine and need not be `Send`, so each thread
//! opens its own session from the shared engine.

use super::{
    ASR_SAMPLE_RATE, AsrEngine, Speaker, StreamingAsr, TurnConfig, TurnOutput, TurnTracker,
};
use crate::config::settings::SttEngineMode;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, OnceLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use tracing::warn;

/// What the worker reports to the app.
#[derive(Debug, Clone, PartialEq)]
pub enum WorkerOutput {
    Caption {
        speaker: Speaker,
        text: String,
    },
    TurnEnd {
        speaker: Speaker,
        text: String,
        confidence: f32,
    },
    Error {
        speaker: Speaker,
        message: String,
    },
}

pub type Emit = Arc<dyn Fn(WorkerOutput) + Send + Sync>;

#[derive(Debug, Clone)]
pub struct WorkerConfig {
    pub lang: String,
    pub turn: TurnConfig,
    pub bias_terms: Vec<String>,
}

/// Loads the engine the settings name. Slow (reads model files): call off the async runtime.
pub fn load_engine(mode: SttEngineMode, models_dir: &Path) -> Result<Arc<dyn AsrEngine>, String> {
    match mode {
        SttEngineMode::TinyAsr => {
            let threads = std::thread::available_parallelism()
                .map(|n| (n.get() / 4).clamp(1, 4))
                .unwrap_or(1);
            Ok(Arc::new(super::tinyasr_engine::TinyAsrEngine::load(
                models_dir, threads,
            )?))
        }
        SttEngineMode::MoonshineStreaming => {
            super::moonshine_engine::MoonshineEngine::load(models_dir).map(Arc::from)
        }
        other => Err(format!("{other:?} is not a streaming engine")),
    }
}

enum LaneMsg {
    Audio(Vec<f32>),
    Stop,
}

/// When a source sends nothing for this long (WASAPI loopback goes quiet when nothing plays),
/// the lane feeds silence so pauses are still measured and turns still end.
const SILENCE_FILL_AFTER: Duration = Duration::from_millis(150);
const POLL: Duration = Duration::from_millis(50);
/// At most this much silence is filled in one go.
const MAX_FILL_SAMPLES: usize = ASR_SAMPLE_RATE as usize;

/// More waiting audio than this means recognition is too slow for this PC. The lane then skips
/// to the newest sound, because a late caption or card is worse than a gap.
const MAX_BACKLOG_SAMPLES: usize = 6 * ASR_SAMPLE_RATE as usize;
const KEEP_BACKLOG_SAMPLES: usize = ASR_SAMPLE_RATE as usize;
/// After a stop, waiting audio gets this long to become the last turn.
const STOP_DRAIN: Duration = Duration::from_secs(2);
const SLOW_WARNING_EVERY: Duration = Duration::from_secs(30);

/// State that `Lanes` shares with its threads.
#[derive(Default)]
struct Control {
    stopped_at: OnceLock<Instant>,
    /// Set when nobody wants more output (panic wipe).
    abandoned: AtomicBool,
}

struct Lane {
    speaker: Speaker,
    tx: mpsc::Sender<LaneMsg>,
    /// Samples sent to the lane that it has not read yet.
    waiting: Arc<AtomicUsize>,
    handle: JoinHandle<()>,
}

/// The running lanes. Dropping it without `stop` ends the threads without more output.
pub struct Lanes {
    lanes: Vec<Lane>,
    control: Arc<Control>,
}

impl Drop for Lanes {
    fn drop(&mut self) {
        self.control.abandoned.store(true, Ordering::Release);
    }
}

impl Lanes {
    pub fn start(
        engine: Arc<dyn AsrEngine>,
        speakers: &[Speaker],
        config: WorkerConfig,
        emit: Emit,
    ) -> Self {
        let control = Arc::new(Control::default());
        let lanes = speakers
            .iter()
            .map(|&speaker| {
                let (tx, rx) = mpsc::channel();
                let engine = Arc::clone(&engine);
                let config = config.clone();
                let emit = Arc::clone(&emit);
                let control = Arc::clone(&control);
                let waiting = Arc::new(AtomicUsize::new(0));
                let unread = Arc::clone(&waiting);
                let handle = std::thread::Builder::new()
                    .name(format!("asr-{}", speaker.label().to_ascii_lowercase()))
                    .spawn(move || run_lane(engine, speaker, config, rx, &unread, &control, emit))
                    .expect("failed spawning ASR lane thread");
                Lane {
                    speaker,
                    tx,
                    waiting,
                    handle,
                }
            })
            .collect();
        Self { lanes, control }
    }

    /// Sends captured audio to the lane for `speaker`.
    pub fn push(&self, speaker: Speaker, samples: Vec<f32>) {
        if let Some(lane) = self.lanes.iter().find(|lane| lane.speaker == speaker) {
            lane.waiting.fetch_add(samples.len(), Ordering::AcqRel);
            let _ = lane.tx.send(LaneMsg::Audio(samples));
        }
    }

    /// Ends every lane: open turns are flushed as final turns. Blocks until the threads end.
    pub fn stop(mut self) {
        let _ = self.control.stopped_at.set(Instant::now());
        for lane in &self.lanes {
            let _ = lane.tx.send(LaneMsg::Stop);
        }
        for lane in std::mem::take(&mut self.lanes) {
            let _ = lane.handle.join();
        }
    }
}

fn emit_outputs(emit: &Emit, speaker: Speaker, outputs: Vec<TurnOutput>) {
    for out in outputs {
        emit(match out {
            TurnOutput::Caption(text) => WorkerOutput::Caption { speaker, text },
            TurnOutput::TurnEnd { text, confidence } => WorkerOutput::TurnEnd {
                speaker,
                text,
                confidence,
            },
        });
    }
}

fn feed(
    session: &mut dyn StreamingAsr,
    tracker: &mut TurnTracker,
    emit: &Emit,
    speaker: Speaker,
    samples: &[f32],
) {
    let events = session.push(samples);
    let outputs = tracker.on_audio(samples.len(), events);
    if outputs
        .iter()
        .any(|out| matches!(out, TurnOutput::TurnEnd { .. }))
    {
        session.turn_reported_until(tracker.reported_until_s());
    }
    emit_outputs(emit, speaker, outputs);
}

fn run_lane(
    engine: Arc<dyn AsrEngine>,
    speaker: Speaker,
    config: WorkerConfig,
    rx: mpsc::Receiver<LaneMsg>,
    waiting: &AtomicUsize,
    control: &Control,
    emit: Emit,
) {
    let mut session: Box<dyn StreamingAsr + '_> = match engine.new_session(&config.lang) {
        Ok(s) => s,
        Err(message) => {
            emit(WorkerOutput::Error { speaker, message });
            return;
        }
    };
    if !config.bias_terms.is_empty() {
        session.set_bias_terms(&config.bias_terms);
    }
    let mut tracker = TurnTracker::new(config.turn);
    let mut last_audio = Instant::now();
    let mut skipping = false;
    let mut skipped = 0usize;
    let mut last_warning: Option<Instant> = None;

    loop {
        if control.abandoned.load(Ordering::Acquire) {
            return;
        }
        match rx.recv_timeout(POLL) {
            Ok(LaneMsg::Audio(samples)) => {
                last_audio = Instant::now();
                let left = waiting.fetch_sub(samples.len(), Ordering::AcqRel) - samples.len();
                if control
                    .stopped_at
                    .get()
                    .is_some_and(|at| at.elapsed() > STOP_DRAIN)
                {
                    continue;
                }
                skipping = left > MAX_BACKLOG_SAMPLES || (skipping && left > KEEP_BACKLOG_SAMPLES);
                if skipping {
                    skipped += samples.len();
                    continue;
                }
                if skipped > 0 {
                    let seconds = skipped as f32 / ASR_SAMPLE_RATE as f32;
                    warn!(
                        ?speaker,
                        seconds, "speech recognition fell behind, audio skipped"
                    );
                    if last_warning.is_none_or(|at| at.elapsed() > SLOW_WARNING_EVERY) {
                        last_warning = Some(Instant::now());
                        let message = format!(
                            "speech recognition is too slow on this PC, skipped {seconds:.0} s of sound"
                        );
                        emit(WorkerOutput::Error { speaker, message });
                    }
                    skipped = 0;
                }
                feed(&mut *session, &mut tracker, &emit, speaker, &samples);
            }
            Ok(LaneMsg::Stop) | Err(RecvTimeoutError::Disconnected) => break,
            // Only a source with nothing waiting is silent. After a slow step, sound is waiting:
            // silence added then would cut words apart and make the lane fall further behind.
            Err(RecvTimeoutError::Timeout) => {
                let quiet = last_audio.elapsed();
                if quiet >= SILENCE_FILL_AFTER {
                    let n = ((quiet.as_secs_f64() * f64::from(ASR_SAMPLE_RATE)) as usize)
                        .min(MAX_FILL_SAMPLES);
                    last_audio = Instant::now();
                    feed(&mut *session, &mut tracker, &emit, speaker, &vec![0.0; n]);
                }
            }
        }
    }

    let events = session.finish();
    if let Some(end) = tracker.flush(events) {
        emit_outputs(&emit, speaker, vec![end]);
    }
}

#[cfg(test)]
mod tests {
    use super::super::AsrEvent;
    use super::*;
    use std::sync::Mutex;

    /// Says "hello" while it hears sound, then commits and signals an end of turn at the
    /// first silence.
    struct FakeEngine;
    struct FakeSession {
        heard: bool,
        signalled: bool,
    }

    impl AsrEngine for FakeEngine {
        fn name(&self) -> &'static str {
            "fake"
        }
        fn new_session<'a>(&'a self, _lang: &str) -> Result<Box<dyn StreamingAsr + 'a>, String> {
            Ok(Box::new(FakeSession {
                heard: false,
                signalled: false,
            }))
        }
    }

    impl StreamingAsr for FakeSession {
        fn push(&mut self, pcm: &[f32]) -> Vec<AsrEvent> {
            let loud = pcm.iter().any(|s| s.abs() > 0.1);
            if loud {
                self.heard = true;
                vec![AsrEvent::Partial {
                    text: "hello".into(),
                    end_s: None,
                }]
            } else if self.heard && !self.signalled {
                self.signalled = true;
                vec![
                    AsrEvent::Commit {
                        text: "Hello.".into(),
                        end_s: None,
                    },
                    AsrEvent::EndOfTurn { p: 0.9 },
                ]
            } else {
                vec![]
            }
        }
        fn finish(&mut self) -> Vec<AsrEvent> {
            vec![]
        }
    }

    fn collect() -> (Emit, Arc<Mutex<Vec<WorkerOutput>>>) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&seen);
        (Arc::new(move |o| sink.lock().unwrap().push(o)), seen)
    }

    fn config() -> WorkerConfig {
        WorkerConfig {
            lang: "en".into(),
            turn: TurnConfig::from_pause_ms(400),
            bias_terms: vec![],
        }
    }

    #[test]
    fn client_turn_ends_after_a_pause_without_any_hotkey() {
        let (emit, seen) = collect();
        let lanes = Lanes::start(
            Arc::new(FakeEngine),
            &[Speaker::Client, Speaker::Me],
            config(),
            emit,
        );
        lanes.push(Speaker::Client, vec![0.3; 16_000]);
        // 0.5 s of silence passes the 0.4 s minimum pause.
        for _ in 0..50 {
            lanes.push(Speaker::Client, vec![0.0; 160]);
        }
        lanes.stop();
        let seen = seen.lock().unwrap();
        assert!(seen.contains(&WorkerOutput::Caption {
            speaker: Speaker::Client,
            text: "hello".into()
        }));
        let ends: Vec<_> = seen
            .iter()
            .filter(|o| matches!(o, WorkerOutput::TurnEnd { .. }))
            .collect();
        assert_eq!(
            ends,
            vec![&WorkerOutput::TurnEnd {
                speaker: Speaker::Client,
                text: "Hello.".into(),
                confidence: 0.9
            }]
        );
    }

    #[test]
    fn a_silent_source_still_ends_its_turn() {
        let (emit, seen) = collect();
        let lanes = Lanes::start(Arc::new(FakeEngine), &[Speaker::Client], config(), emit);
        lanes.push(Speaker::Client, vec![0.3; 8_000]);
        // The loopback sends nothing more; silence fill must end the turn.
        std::thread::sleep(Duration::from_millis(900));
        let ended = seen.lock().unwrap().iter().any(|o| {
            matches!(
                o,
                WorkerOutput::TurnEnd {
                    speaker: Speaker::Client,
                    ..
                }
            )
        });
        lanes.stop();
        assert!(ended);
    }

    /// Takes far longer than real time, and says how much audio it heard.
    struct SlowEngine(Arc<AtomicUsize>, Duration);
    struct SlowSession(Arc<AtomicUsize>, Duration);
    impl AsrEngine for SlowEngine {
        fn name(&self) -> &'static str {
            "slow"
        }
        fn new_session<'a>(&'a self, _: &str) -> Result<Box<dyn StreamingAsr + 'a>, String> {
            Ok(Box::new(SlowSession(Arc::clone(&self.0), self.1)))
        }
    }
    impl StreamingAsr for SlowSession {
        fn push(&mut self, pcm: &[f32]) -> Vec<AsrEvent> {
            std::thread::sleep(self.1);
            self.0.fetch_add(pcm.len(), Ordering::AcqRel);
            vec![AsrEvent::Partial {
                text: "x".repeat(self.0.load(Ordering::Acquire) / 1600),
                end_s: None,
            }]
        }
        fn finish(&mut self) -> Vec<AsrEvent> {
            vec![]
        }
    }

    #[test]
    fn a_slow_engine_skips_old_audio_and_says_so() {
        let (emit, seen) = collect();
        let heard = Arc::new(AtomicUsize::new(0));
        let engine = Arc::new(SlowEngine(Arc::clone(&heard), Duration::from_millis(100)));
        let lanes = Lanes::start(engine, &[Speaker::Client], config(), emit);
        for _ in 0..200 {
            lanes.push(Speaker::Client, vec![0.3; 1600]); // 20 s in all
        }
        lanes.stop();
        assert!(heard.load(Ordering::Acquire) < 3 * 16_000);
        let seen = seen.lock().unwrap();
        assert!(
            seen.iter().any(
                |o| matches!(o, WorkerOutput::Error { message, .. } if message.contains("slow"))
            )
        );
    }

    #[test]
    fn a_slow_step_does_not_add_silence_to_the_speech() {
        let (emit, _seen) = collect();
        let heard = Arc::new(AtomicUsize::new(0));
        let engine = Arc::new(SlowEngine(Arc::clone(&heard), Duration::from_millis(200)));
        let lanes = Lanes::start(engine, &[Speaker::Client], config(), emit);
        for _ in 0..5 {
            lanes.push(Speaker::Client, vec![0.3; 1600]);
        }
        lanes.stop();
        assert_eq!(heard.load(Ordering::Acquire), 5 * 1600);
    }

    #[test]
    fn dropped_lanes_say_nothing_more() {
        let (emit, seen) = collect();
        let engine = Arc::new(SlowEngine(Arc::default(), Duration::from_millis(100)));
        let lanes = Lanes::start(engine, &[Speaker::Client], config(), emit);
        for _ in 0..30 {
            lanes.push(Speaker::Client, vec![0.3; 1600]);
        }
        drop(lanes);
        std::thread::sleep(Duration::from_millis(250));
        let count = seen.lock().unwrap().len();
        std::thread::sleep(Duration::from_millis(400));
        assert_eq!(seen.lock().unwrap().len(), count);
        assert!(count <= 2, "{count}");
    }

    #[test]
    fn engine_errors_are_reported_per_speaker() {
        struct Broken;
        impl AsrEngine for Broken {
            fn name(&self) -> &'static str {
                "broken"
            }
            fn new_session<'a>(&'a self, _: &str) -> Result<Box<dyn StreamingAsr + 'a>, String> {
                Err("no such language".into())
            }
        }
        let (emit, seen) = collect();
        Lanes::start(Arc::new(Broken), &[Speaker::Me], config(), emit).stop();
        assert_eq!(
            *seen.lock().unwrap(),
            vec![WorkerOutput::Error {
                speaker: Speaker::Me,
                message: "no such language".into()
            }]
        );
    }
}
