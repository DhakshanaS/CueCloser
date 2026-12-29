//! Runs one streaming session per speaker, each on its own thread, and reports captions and
//! turn ends. Engine sessions may borrow the engine and need not be `Send`, so each thread
//! opens its own session from the shared engine.

use super::{
    ASR_SAMPLE_RATE, AsrEngine, Speaker, StreamingAsr, TurnConfig, TurnOutput, TurnTracker,
};
use crate::config::settings::SttEngineMode;
use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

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

/// The running lanes. Dropping it without `stop` detaches the threads; they end when their
/// channel closes.
pub struct Lanes {
    lanes: Vec<(Speaker, mpsc::Sender<LaneMsg>, JoinHandle<()>)>,
}

impl Lanes {
    pub fn start(
        engine: Arc<dyn AsrEngine>,
        speakers: &[Speaker],
        config: WorkerConfig,
        emit: Emit,
    ) -> Self {
        let lanes = speakers
            .iter()
            .map(|&speaker| {
                let (tx, rx) = mpsc::channel();
                let engine = Arc::clone(&engine);
                let config = config.clone();
                let emit = Arc::clone(&emit);
                let handle = std::thread::Builder::new()
                    .name(format!("asr-{}", speaker.label().to_ascii_lowercase()))
                    .spawn(move || run_lane(engine, speaker, config, rx, emit))
                    .expect("failed spawning ASR lane thread");
                (speaker, tx, handle)
            })
            .collect();
        Self { lanes }
    }

    /// Sends captured audio to the lane for `speaker`.
    pub fn push(&self, speaker: Speaker, samples: Vec<f32>) {
        if let Some((_, tx, _)) = self.lanes.iter().find(|(s, _, _)| *s == speaker) {
            let _ = tx.send(LaneMsg::Audio(samples));
        }
    }

    /// Ends every lane: open turns are flushed as final turns. Blocks until the threads end.
    pub fn stop(self) {
        for (_, tx, _) in &self.lanes {
            let _ = tx.send(LaneMsg::Stop);
        }
        for (_, _, handle) in self.lanes {
            let _ = handle.join();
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

fn run_lane(
    engine: Arc<dyn AsrEngine>,
    speaker: Speaker,
    config: WorkerConfig,
    rx: mpsc::Receiver<LaneMsg>,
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

    loop {
        match rx.recv_timeout(POLL) {
            Ok(LaneMsg::Audio(samples)) => {
                last_audio = Instant::now();
                let events = session.push(&samples);
                emit_outputs(&emit, speaker, tracker.on_audio(samples.len(), events));
            }
            Ok(LaneMsg::Stop) | Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {}
        }
        let quiet = last_audio.elapsed();
        if quiet >= SILENCE_FILL_AFTER {
            let n =
                ((quiet.as_secs_f64() * f64::from(ASR_SAMPLE_RATE)) as usize).min(MAX_FILL_SAMPLES);
            let silence = vec![0.0f32; n];
            last_audio = Instant::now();
            let events = session.push(&silence);
            emit_outputs(&emit, speaker, tracker.on_audio(n, events));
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
