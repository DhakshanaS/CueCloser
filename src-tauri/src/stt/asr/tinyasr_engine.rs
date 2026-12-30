//! tinyasr (Telegram) as a [`StreamingAsr`] engine: INT4 Zipformer-family models with a
//! built-in Silero VAD and an end-of-turn head.

use super::models::{TINYASR_EN_RU_UK, file_path};
use super::{AsrEngine, AsrEvent, StreamingAsr};
use std::path::Path;

/// Context-biasing weight for KB terms (tinyasr's default is 1.5).
const BIAS_SCORE: f32 = 2.0;

pub struct TinyAsrEngine {
    models: tinyasr::Models,
}

impl TinyAsrEngine {
    /// Loads the en-ru-uk pack and its VAD from the models folder.
    pub fn load(models_dir: &Path, threads: usize) -> Result<Self, String> {
        let asr = file_path(models_dir, &TINYASR_EN_RU_UK.files[0]);
        let vad = file_path(models_dir, &TINYASR_EN_RU_UK.files[1]);
        if !asr.is_file() || !vad.is_file() {
            return Err(format!(
                "{} isn't downloaded yet. Open Settings -> Audio & Speech to download it.",
                TINYASR_EN_RU_UK.label
            ));
        }
        let mut models = tinyasr::Models::load_file(&asr, &vad)
            .map_err(|e| format!("failed loading TinyASR model: {e}"))?;
        models.set_threads(threads.max(1));
        Ok(Self { models })
    }

    pub fn languages(&self) -> Vec<String> {
        self.models
            .langs()
            .into_iter()
            .map(str::to_string)
            .collect()
    }
}

impl AsrEngine for TinyAsrEngine {
    fn name(&self) -> &'static str {
        "TinyASR"
    }

    fn new_session<'a>(&'a self, lang: &str) -> Result<Box<dyn StreamingAsr + 'a>, String> {
        let start = std::time::Instant::now();
        let options = tinyasr::Options {
            clock: Some(Box::new(move || start.elapsed().as_secs_f64())),
            // Greedy full-context passes: lower latency for live calls; streaming text is greedy anyway.
            beam: 1,
            ..tinyasr::Options::default()
        };
        let session = tinyasr::Session::new(&self.models, lang, options)?;
        Ok(Box::new(TinyAsrSession {
            session,
            reported: Reported::default(),
        }))
    }
}

struct TinyAsrSession<'m> {
    session: tinyasr::Session<'m>,
    reported: Reported,
}

fn words_text(words: &[tinyasr::Word]) -> String {
    let mut out = String::new();
    for w in words {
        let piece = w.text.as_str();
        if piece == "\n" || piece == "\n\n" {
            continue;
        }
        if !out.is_empty() && !w.join {
            out.push(' ');
        }
        out.push_str(piece);
    }
    out
}

fn last_end(words: &[tinyasr::Word]) -> Option<f32> {
    words.last().map(|w| w.end)
}

/// Words that a finished turn already holds. The engine ends a turn before it commits the last
/// sentence, so those words come again, sometimes corrected, together with new ones.
#[derive(Default)]
struct Reported {
    until_s: f32,
    /// The words of the turn that were not committed when it ended.
    words: Vec<String>,
    /// Uncommitted words now.
    open: Vec<String>,
}

fn plain(word: &str) -> String {
    word.chars()
        .filter(|c| c.is_alphanumeric())
        .collect::<String>()
        .to_lowercase()
}

impl Reported {
    fn turn_ended(&mut self, until_s: f32) {
        self.until_s = self.until_s.max(until_s);
        self.words = self.open.clone();
    }

    /// Removes the reported words from the start of `words`. Word times alone can't tell: near
    /// the end of a turn they are off by up to half a second.
    fn strip(&mut self, words: &mut Vec<tinyasr::Word>, committed: bool) {
        if self.words.is_empty() {
            return;
        }
        let old: Vec<String> = words
            .iter()
            .take_while(|w| (w.start + w.end) / 2.0 <= self.until_s)
            .map(|w| plain(&w.text))
            .collect();
        let (again, covered) = matching_start(&old, &self.words);
        // Words after the last match were corrected: as many new words stand for them.
        let corrected = (self.words.len() - covered).min(old.len() - again);
        words.drain(..again + corrected);
        if committed {
            self.words.drain(..covered + corrected);
        }
    }
}

/// Aligns two word lists (longest common subsequence) and returns how many words of each the
/// alignment covers.
fn matching_start(new: &[String], reported: &[String]) -> (usize, usize) {
    let mut best = (0, 0, 0);
    let mut previous = vec![0usize; reported.len() + 1];
    for (i, word) in new.iter().enumerate() {
        let mut row = vec![0usize; reported.len() + 1];
        for (j, other) in reported.iter().enumerate() {
            row[j + 1] = if word == other {
                previous[j] + 1
            } else {
                row[j].max(previous[j + 1])
            };
            if row[j + 1] > best.0 {
                best = (row[j + 1], i + 1, j + 1);
            }
        }
        previous = row;
    }
    (best.1, best.2)
}

/// Maps tinyasr events onto engine-neutral ones, without the words of reported turns.
fn map_events(events: Vec<tinyasr::Event>, reported: &mut Reported) -> Vec<AsrEvent> {
    events
        .into_iter()
        .filter_map(|e| match e {
            tinyasr::Event::Commit(mut words) => {
                reported.strip(&mut words, true);
                Some(AsrEvent::Commit {
                    text: words_text(&words),
                    end_s: last_end(&words),
                })
            }
            tinyasr::Event::Partial { open, tail } => {
                let mut all = open;
                all.extend(tail);
                reported.open = all.iter().map(|w| plain(&w.text)).collect();
                reported.strip(&mut all, false);
                Some(AsrEvent::Partial {
                    text: words_text(&all),
                    end_s: last_end(&all),
                })
            }
            tinyasr::Event::Eou { p, .. } => Some(AsrEvent::EndOfTurn { p }),
            // Only emitted with the paragraph model, which live sessions don't load.
            tinyasr::Event::Replace(_) => None,
        })
        .collect()
}

impl StreamingAsr for TinyAsrSession<'_> {
    fn push(&mut self, pcm_16k: &[f32]) -> Vec<AsrEvent> {
        map_events(self.session.push(pcm_16k), &mut self.reported)
    }

    fn finish(&mut self) -> Vec<AsrEvent> {
        map_events(self.session.finish(), &mut self.reported)
    }

    fn turn_reported_until(&mut self, end_s: f32) {
        self.reported.turn_ended(end_s);
    }

    fn set_bias_terms(&mut self, terms: &[String]) {
        let phrases: Vec<&str> = terms
            .iter()
            .map(|t| t.trim())
            .filter(|t| !t.is_empty())
            .collect();
        self.session.set_context_phrases(&phrases, BIAS_SCORE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(text: &str, end: f32, join: bool) -> tinyasr::Word {
        tinyasr::Word {
            text: text.into(),
            start: end - 0.2,
            end,
            join,
        }
    }

    #[test]
    fn events_map_to_text_with_end_times() {
        let out = map_events(
            vec![
                tinyasr::Event::Commit(vec![w("Hello,", 0.5, false), w("there.", 0.9, false)]),
                tinyasr::Event::Partial {
                    open: vec![w("what", 1.4, false)],
                    tail: vec![w("is", 1.6, false), w("\n", 1.6, true)],
                },
                tinyasr::Event::Eou { at: 1.7, p: 0.8 },
                tinyasr::Event::Replace(vec![]),
            ],
            &mut Reported::default(),
        );
        assert_eq!(
            out,
            vec![
                AsrEvent::Commit {
                    text: "Hello, there.".into(),
                    end_s: Some(0.9)
                },
                AsrEvent::Partial {
                    text: "what is".into(),
                    end_s: Some(1.6)
                },
                AsrEvent::EndOfTurn { p: 0.8 },
            ]
        );
    }

    /// The words of `next` that are still new after a turn that ended with `shown`.
    fn left_over(shown: &str, next: &str, until_s: f32) -> (String, String) {
        let spoken = |text: &str| -> Vec<tinyasr::Word> {
            text.split(' ')
                .enumerate()
                .map(|(i, t)| w(t, (i + 1) as f32, false))
                .collect()
        };
        let partial = |text: &str| tinyasr::Event::Partial {
            open: spoken(text),
            tail: vec![],
        };
        let mut reported = Reported::default();
        map_events(vec![partial(shown)], &mut reported);
        reported.turn_ended(until_s);
        let mut texts = map_events(
            vec![partial(next), tinyasr::Event::Commit(spoken(next))],
            &mut reported,
        )
        .into_iter()
        .map(|e| match e {
            AsrEvent::Partial { text, .. } | AsrEvent::Commit { text, .. } => text,
            AsrEvent::EndOfTurn { .. } => unreachable!(),
        });
        (texts.next().unwrap(), texts.next().unwrap())
    }

    #[test]
    fn a_reported_turn_does_not_come_back_and_no_new_word_is_lost() {
        for (shown, next, new) in [
            ("What does it cost", "What does it cost?", ""),
            // Corrected words are not new.
            ("it is pretty simply", "It is pretty simple.", ""),
            (
                "who handles the support for team",
                "Who handles support for team?",
                "",
            ),
            // Said before the turn ended, but not in it yet.
            (
                "you are only reacting",
                "you are only reacting to it.",
                "to it.",
            ),
            ("reacting to it", "reacting to it. What I", "What I"),
        ] {
            let got = left_over(shown, next, 20.0);
            assert_eq!(got, (new.to_string(), new.to_string()), "{next}");
        }
        // The next turn may repeat a word.
        assert_eq!(left_over("is it", "is it is it", 2.0).0, "is it");
    }

    /// Reads a 16 kHz mono 16-bit PCM WAV.
    fn read_wav_16k(path: &std::path::Path) -> Vec<f32> {
        let bytes = std::fs::read(path).expect("read wav");
        let data = bytes
            .windows(4)
            .position(|w| w == b"data")
            .expect("wav data chunk")
            + 8;
        bytes[data..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| f32::from(i16::from_le_bytes(*b)) / 32768.0)
            .collect()
    }

    /// Real-model check: `CUECLOSER_TEST_MODELS=<models dir> CUECLOSER_TEST_WAV=<clip>
    /// cargo test --lib real_model -- --ignored --nocapture`. The clip holds two questions
    /// with a pause between them; each must become its own turn.
    #[test]
    #[ignore]
    fn real_model_turns_from_a_recorded_clip() {
        use super::super::{TurnConfig, TurnOutput, TurnTracker};
        let models = std::env::var("CUECLOSER_TEST_MODELS").expect("CUECLOSER_TEST_MODELS");
        let wav = std::env::var("CUECLOSER_TEST_WAV").expect("CUECLOSER_TEST_WAV");
        let number = |name: &str, or: usize| {
            std::env::var(name)
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(or)
        };
        let threads = number("CUECLOSER_TEST_THREADS", 2);
        let engine = TinyAsrEngine::load(std::path::Path::new(&models), threads).expect("load");
        println!("languages: {:?}", engine.languages());
        let mut session = engine.new_session("en").expect("session");
        session.set_bias_terms(&["annual billing".to_string()]);
        let mut tracker = TurnTracker::new(TurnConfig::from_pause_ms(400));
        let audio = read_wav_16k(std::path::Path::new(&wav));
        let started = std::time::Instant::now();
        let mut turns = Vec::new();
        for (i, chunk) in audio.chunks(160).enumerate() {
            let events = session.push(chunk);
            for e in &events {
                if let super::super::AsrEvent::EndOfTurn { p } = e {
                    println!("  eou at {:.2}s: p={p:.2}", (i + 1) as f32 * 0.01);
                }
                if let super::super::AsrEvent::Commit { text, end_s } = e {
                    println!(
                        "  commit at {:.2}s (word end {end_s:?}): {text}",
                        (i + 1) as f32 * 0.01
                    );
                }
            }
            for out in tracker.on_audio(chunk.len(), events) {
                if let TurnOutput::TurnEnd { text, confidence } = out {
                    let at = (i + 1) as f32 * 0.01;
                    println!("turn end at {at:.2}s audio (p={confidence:.2}): {text}");
                    turns.push(text);
                    session.turn_reported_until(tracker.reported_until_s());
                }
            }
        }
        if let Some(TurnOutput::TurnEnd { text, .. }) = tracker.flush(session.finish()) {
            println!("flushed at stop: {text}");
            turns.push(text);
        }
        let secs = audio.len() as f32 / 16_000.0;
        println!(
            "{secs:.1}s of audio in {:.2}s ({:.1}x realtime)",
            started.elapsed().as_secs_f32(),
            secs / started.elapsed().as_secs_f32()
        );
        let expected = number("CUECLOSER_TEST_TURNS", 2);
        assert_eq!(turns.len(), expected, "{turns:?}");
    }

    /// Live-speed check with the real model and the real lane: does it keep up without skipping
    /// sound? Takes as long as the clip. Set CUECLOSER_TEST_MODELS and CUECLOSER_TEST_WAV,
    /// CUECLOSER_TEST_WAV_ME for a second person who talks at the same time, and
    /// CUECLOSER_TEST_BUSY for a number of threads that keep the CPU busy.
    #[test]
    #[ignore]
    fn real_model_keeps_up_with_live_speech() {
        use super::super::Speaker;
        use super::super::worker::{Lanes, WorkerConfig, WorkerOutput};
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::{Arc, Mutex};
        use std::time::{Duration, Instant};
        let models = std::env::var("CUECLOSER_TEST_MODELS").expect("CUECLOSER_TEST_MODELS");
        let wav = std::env::var("CUECLOSER_TEST_WAV").expect("CUECLOSER_TEST_WAV");
        let number = |name: &str, or: usize| {
            std::env::var(name)
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(or)
        };
        let engine = TinyAsrEngine::load(std::path::Path::new(&models), 2).expect("load");
        let audio = read_wav_16k(std::path::Path::new(&wav));
        let me = std::env::var("CUECLOSER_TEST_WAV_ME").ok();
        let me = me.map(|wav| read_wav_16k(std::path::Path::new(&wav)));
        let speakers = [Speaker::Client, Speaker::Me];
        let speakers = &speakers[..if me.is_some() { 2 } else { 1 }];
        let done = AtomicBool::new(false);
        let errors = Arc::new(Mutex::new(Vec::new()));
        std::thread::scope(|scope| {
            for _ in 0..number("CUECLOSER_TEST_BUSY", 0) {
                scope.spawn(|| {
                    while !done.load(Ordering::Relaxed) {
                        std::hint::spin_loop()
                    }
                });
            }
            let started = Instant::now();
            let sink = Arc::clone(&errors);
            let config = WorkerConfig {
                lang: "en".into(),
                turn: super::super::TurnConfig::from_pause_ms(400),
                bias_terms: vec![],
            };
            let lanes = Lanes::start(
                Arc::new(engine),
                speakers,
                config,
                Arc::new(move |out| match out {
                    WorkerOutput::TurnEnd { speaker, text, .. } => {
                        let at = started.elapsed().as_secs_f32();
                        println!("  {at:.1}s {speaker:?}: {text}");
                    }
                    WorkerOutput::Error { message, .. } => {
                        println!("  {:.1}s ERROR {message}", started.elapsed().as_secs_f32());
                        sink.lock().unwrap().push(message);
                    }
                    WorkerOutput::Caption { speaker, text } => {
                        let at = started.elapsed().as_secs_f32();
                        println!("  {at:.1}s {speaker:?} live: {text}");
                    }
                }),
            );
            for (i, chunk) in audio.chunks(160).enumerate() {
                let due = Duration::from_millis(10 * i as u64);
                std::thread::sleep(due.saturating_sub(started.elapsed()));
                lanes.push(Speaker::Client, chunk.to_vec());
                if let Some(chunk) = me.as_ref().and_then(|me| me.chunks(160).nth(i)) {
                    lanes.push(Speaker::Me, chunk.to_vec());
                }
            }
            let stopping = Instant::now();
            lanes.stop();
            println!(
                "  finished {:.1}s after the clip",
                stopping.elapsed().as_secs_f32()
            );
            done.store(true, Ordering::Relaxed);
        });
        let errors = errors.lock().unwrap();
        assert!(errors.is_empty(), "{errors:?}");
    }

    #[test]
    fn missing_model_files_give_an_actionable_error() {
        let dir = std::env::temp_dir().join("cuecloser-no-models");
        let err = TinyAsrEngine::load(&dir, 1).err().unwrap();
        assert!(err.contains("Settings"));
    }
}
