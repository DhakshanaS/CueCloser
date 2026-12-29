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
            reported_until_s: 0.0,
        }))
    }
}

struct TinyAsrSession<'m> {
    session: tinyasr::Session<'m>,
    /// Words up to here belong to turns that were already reported.
    reported_until_s: f32,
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

/// Maps tinyasr events onto engine-neutral ones, without words from before `reported_until_s`.
fn map_events(events: Vec<tinyasr::Event>, reported_until_s: f32) -> Vec<AsrEvent> {
    // A word's times move a little between passes, so its middle decides.
    let is_new = |w: &tinyasr::Word| (w.start + w.end) / 2.0 > reported_until_s;
    events
        .into_iter()
        .filter_map(|e| match e {
            tinyasr::Event::Commit(mut words) => {
                words.retain(is_new);
                Some(AsrEvent::Commit {
                    text: words_text(&words),
                    end_s: last_end(&words),
                })
            }
            tinyasr::Event::Partial { open, tail } => {
                let mut all = open;
                all.extend(tail);
                all.retain(is_new);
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
        map_events(self.session.push(pcm_16k), self.reported_until_s)
    }

    fn finish(&mut self) -> Vec<AsrEvent> {
        map_events(self.session.finish(), self.reported_until_s)
    }

    fn turn_reported_until(&mut self, end_s: f32) {
        self.reported_until_s = self.reported_until_s.max(end_s);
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
            0.0,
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

    #[test]
    fn words_of_a_reported_turn_do_not_come_back() {
        let out = map_events(
            vec![
                tinyasr::Event::Commit(vec![w("What", 0.5, false), w("cost?", 1.0, false)]),
                tinyasr::Event::Partial {
                    open: vec![w("cost?", 1.02, false), w("And", 1.5, false)],
                    tail: vec![],
                },
            ],
            1.0,
        );
        assert_eq!(
            out,
            vec![
                AsrEvent::Commit {
                    text: String::new(),
                    end_s: None
                },
                AsrEvent::Partial {
                    text: "And".into(),
                    end_s: Some(1.5)
                },
            ]
        );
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
            .chunks_exact(2)
            .map(|b| f32::from(i16::from_le_bytes([b[0], b[1]])) / 32768.0)
            .collect()
    }

    /// Real-model check: `SALESCOPILOT_TEST_MODELS=<models dir> SALESCOPILOT_TEST_WAV=<clip>
    /// cargo test --lib real_model -- --ignored --nocapture`. The clip holds two questions
    /// with a pause between them; each must become its own turn.
    #[test]
    #[ignore]
    fn real_model_turns_from_a_recorded_clip() {
        use super::super::{TurnConfig, TurnOutput, TurnTracker};
        let models = std::env::var("SALESCOPILOT_TEST_MODELS").expect("SALESCOPILOT_TEST_MODELS");
        let wav = std::env::var("SALESCOPILOT_TEST_WAV").expect("SALESCOPILOT_TEST_WAV");
        let number = |name: &str, or: usize| {
            std::env::var(name)
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(or)
        };
        let threads = number("SALESCOPILOT_TEST_THREADS", 2);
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
        let expected = number("SALESCOPILOT_TEST_TURNS", 2);
        assert_eq!(turns.len(), expected, "{turns:?}");
    }

    #[test]
    fn missing_model_files_give_an_actionable_error() {
        let dir = std::env::temp_dir().join("salescopilot-no-models");
        let err = TinyAsrEngine::load(&dir, 1).err().unwrap();
        assert!(err.contains("Settings"));
    }
}
