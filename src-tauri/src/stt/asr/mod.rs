//! Streaming speech recognition for Sales Copilot.
//!
//! Each audio source (Client = speaker loopback, Me = microphone) gets one long-lived
//! [`StreamingAsr`] session. Sessions are fed every captured frame and report partial text,
//! committed text and end-of-turn signals; [`TurnTracker`] turns those into live captions and
//! "the speaker has finished" events, which fire reply cards without any hotkey.
//!
//! Engines are switched at runtime from Settings (`SttEngineMode`): the pipeline drops its
//! sessions, loads the newly chosen engine and starts again.

pub mod models;
pub mod moonshine_engine;
pub mod tinyasr_engine;
pub mod worker;

use crate::platform::traits::AudioSourceKind;
use serde::Serialize;

/// Audio sample rate every engine receives (capture already resamples to it).
pub const ASR_SAMPLE_RATE: u32 = 16_000;

/// Who is speaking. The speaker loopback carries the client's voice; the mic carries yours.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Speaker {
    Client,
    Me,
}

impl Speaker {
    pub fn from_source(source: AudioSourceKind) -> Self {
        match source {
            AudioSourceKind::Loopback => Speaker::Client,
            AudioSourceKind::Microphone => Speaker::Me,
        }
    }

    /// The label shown on captions.
    pub fn label(self) -> &'static str {
        match self {
            Speaker::Client => "Client",
            Speaker::Me => "Me",
        }
    }
}

/// What a streaming session reports. Times are seconds of audio since the session started.
#[derive(Debug, Clone, PartialEq)]
pub enum AsrEvent {
    /// Text not final yet. Replaces the previous partial.
    Partial { text: String, end_s: Option<f32> },
    /// Final text, appended after everything committed before.
    Commit { text: String, end_s: Option<f32> },
    /// The engine believes the speaker paused at the end of a thought (probability 0..1).
    EndOfTurn { p: f32 },
}

/// One live recognition stream. Sessions may borrow their engine and need not be `Send`:
/// the voice worker creates and uses them on its own thread.
pub trait StreamingAsr {
    /// Feeds 16 kHz mono samples in [-1, 1] and returns what changed.
    fn push(&mut self, pcm_16k: &[f32]) -> Vec<AsrEvent>;
    /// End of audio: commits whatever is still open.
    fn finish(&mut self) -> Vec<AsrEvent>;
    /// A turn was reported up to this time. Later events must not repeat its words: engines
    /// signal the end of a turn before they commit its last sentence.
    fn turn_reported_until(&mut self, _end_s: f32) {}
    /// Biases recognition toward these words (product names, SKUs, the client's company).
    fn set_bias_terms(&mut self, _terms: &[String]) {}
}

/// A loaded recognizer that can open sessions. Loaded once, shared by both speakers.
pub trait AsrEngine: Send + Sync {
    fn name(&self) -> &'static str;
    fn new_session<'a>(&'a self, lang: &str) -> Result<Box<dyn StreamingAsr + 'a>, String>;
}

/// Turn-taking settings shared by every engine.
#[derive(Debug, Clone, Copy)]
pub struct TurnConfig {
    /// Silence after the last word before an end of turn the engine signalled is acted on.
    pub min_pause_s: f32,
    /// Silence after which a turn ends even without an engine signal.
    pub fallback_pause_s: f32,
    /// Engine end-of-turn probability needed to end a turn after `min_pause_s`.
    pub eou_threshold: f32,
}

impl TurnConfig {
    pub fn from_pause_ms(min_pause_ms: u32) -> Self {
        let min = (min_pause_ms.clamp(250, 5000) as f32) / 1000.0;
        Self {
            min_pause_s: min,
            fallback_pause_s: (min * 3.0).max(1.4),
            eou_threshold: 0.5,
        }
    }
}

const PAUSE_SLACK_S: f32 = 0.005;
/// How early the time of the newest word can be. Shorter than the silence fallback.
const WORD_TIME_SLACK_S: f32 = 0.6;

/// What the tracker reports for one speaker.
#[derive(Debug, Clone, PartialEq)]
pub enum TurnOutput {
    /// The whole open turn so far (committed + partial), for the live caption.
    Caption(String),
    /// The speaker finished. `confidence`: the engine's end-of-turn probability, or 0.0 when the
    /// turn ended on the silence fallback.
    TurnEnd { text: String, confidence: f32 },
}

/// Joins engine events into turns for one speaker, using audio time (not wall time), so the
/// same audio always gives the same turns.
#[derive(Debug, Clone)]
pub struct TurnTracker {
    config: TurnConfig,
    committed: String,
    partial: String,
    /// Audio fed so far, in samples (exact, unlike summing float seconds).
    audio_samples: u64,
    /// End time of the newest word seen, or the audio time when text last changed.
    last_word_end_s: f32,
    /// Set when the engine signalled an end of turn that waits for `min_pause_s` of silence.
    pending_eou: Option<f32>,
    /// Audio time of that signal. It comes in silence, so it splits two turns exactly; word
    /// times can be half a second early until their sentence is committed.
    eou_at_s: f32,
    reported_until_s: f32,
}

impl TurnTracker {
    pub fn new(config: TurnConfig) -> Self {
        Self {
            config,
            committed: String::new(),
            partial: String::new(),
            audio_samples: 0,
            last_word_end_s: 0.0,
            pending_eou: None,
            eou_at_s: 0.0,
            reported_until_s: 0.0,
        }
    }

    fn open_text(&self) -> String {
        join_text(&self.committed, &self.partial)
    }

    fn audio_s(&self) -> f32 {
        (self.audio_samples as f64 / f64::from(ASR_SAMPLE_RATE)) as f32
    }

    /// Every word before this time belongs to a turn that has ended.
    pub fn reported_until_s(&self) -> f32 {
        self.reported_until_s
    }

    fn note_words(&mut self, end_s: Option<f32>) {
        let end = end_s.unwrap_or_else(|| self.audio_s());
        if end > self.last_word_end_s {
            self.last_word_end_s = end;
        }
    }

    /// Records `samples` more audio and the events the session returned for it.
    pub fn on_audio(&mut self, samples: usize, events: Vec<AsrEvent>) -> Vec<TurnOutput> {
        self.audio_samples += samples as u64;
        let mut out = Vec::new();
        let mut caption_changed = false;
        for event in events {
            match event {
                AsrEvent::Commit { text, end_s } => {
                    let text = text.trim();
                    if !text.is_empty() {
                        // A commit finalizes words already heard; it is not new speech, so it
                        // keeps a pending end of turn (tinyasr sends the signal first).
                        self.committed = join_text(&self.committed, text);
                        self.partial.clear();
                        self.note_words(end_s);
                        caption_changed = true;
                    }
                }
                AsrEvent::Partial { text, end_s } => {
                    let text = text.trim();
                    if text != self.partial {
                        // New words after an end-of-turn signal: the speaker went on.
                        if text.len() > self.partial.len() {
                            self.pending_eou = None;
                            self.note_words(end_s);
                        }
                        self.partial = text.to_string();
                        caption_changed = true;
                    }
                }
                AsrEvent::EndOfTurn { p } => {
                    if p >= self.config.eou_threshold && !self.open_text().is_empty() {
                        self.pending_eou = Some(p);
                        self.eou_at_s = self.audio_s();
                    }
                }
            }
        }
        if caption_changed {
            let text = self.open_text();
            if !text.is_empty() {
                out.push(TurnOutput::Caption(text));
            }
        }
        if let Some(end) = self.check_turn_end() {
            out.push(end);
        }
        out
    }

    fn check_turn_end(&mut self) -> Option<TurnOutput> {
        let text = self.open_text();
        if text.is_empty() {
            return None;
        }
        // 5 ms of slack: word times are rounded by the engine.
        let silence = self.audio_s() - self.last_word_end_s + PAUSE_SLACK_S;
        let confidence = match self.pending_eou {
            Some(p) if silence >= self.config.min_pause_s => p,
            _ if silence >= self.config.fallback_pause_s => 0.0,
            _ => return None,
        };
        self.reported_until_s = if self.pending_eou.is_some() {
            self.eou_at_s.max(self.last_word_end_s)
        } else {
            self.last_word_end_s + WORD_TIME_SLACK_S
        };
        self.reset_turn();
        Some(TurnOutput::TurnEnd { text, confidence })
    }

    fn reset_turn(&mut self) {
        self.committed.clear();
        self.partial.clear();
        self.pending_eou = None;
    }

    /// Ends the open turn (at stop), with the session's last events.
    pub fn flush(&mut self, events: Vec<AsrEvent>) -> Option<TurnOutput> {
        let _ = self.on_audio(0, events);
        let text = self.open_text();
        self.reset_turn();
        (!text.is_empty()).then_some(TurnOutput::TurnEnd {
            text,
            confidence: 0.0,
        })
    }
}

fn join_text(a: &str, b: &str) -> String {
    match (a.is_empty(), b.is_empty()) {
        (true, _) => b.to_string(),
        (_, true) => a.to_string(),
        _ => format!("{a} {b}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: usize = 16; // samples per millisecond

    fn tracker() -> TurnTracker {
        TurnTracker::new(TurnConfig::from_pause_ms(400))
    }

    fn partial(text: &str, end_s: f32) -> AsrEvent {
        AsrEvent::Partial {
            text: text.into(),
            end_s: Some(end_s),
        }
    }

    fn commit(text: &str, end_s: f32) -> AsrEvent {
        AsrEvent::Commit {
            text: text.into(),
            end_s: Some(end_s),
        }
    }

    fn turn_ends(out: &[TurnOutput]) -> Vec<(String, f32)> {
        out.iter()
            .filter_map(|o| match o {
                TurnOutput::TurnEnd { text, confidence } => Some((text.clone(), *confidence)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn engine_end_of_turn_fires_after_the_minimum_pause() {
        let mut t = tracker();
        let out = t.on_audio(1000 * MS, vec![partial("what does the pro plan", 0.9)]);
        assert_eq!(
            out,
            vec![TurnOutput::Caption("what does the pro plan".into())]
        );
        let out = t.on_audio(200 * MS, vec![commit("What does the pro plan cost?", 1.1)]);
        assert!(turn_ends(&out).is_empty());
        // The engine says the thought ended, but only 0.1 s of silence so far.
        let out = t.on_audio(0, vec![AsrEvent::EndOfTurn { p: 0.9 }]);
        assert!(turn_ends(&out).is_empty());
        // 0.4 s after the last word, the turn ends with the engine's confidence.
        let out = t.on_audio(300 * MS, vec![]);
        assert_eq!(
            turn_ends(&out),
            vec![("What does the pro plan cost?".to_string(), 0.9)]
        );
        // Nothing is left open.
        assert!(t.flush(vec![]).is_none());
    }

    #[test]
    fn a_turn_covers_everything_up_to_its_end_signal() {
        let mut t = tracker();
        // The newest word's time is still 0.5 s early.
        t.on_audio(2000 * MS, vec![partial("what does it cost", 1.3)]);
        let out = t.on_audio(200 * MS, vec![AsrEvent::EndOfTurn { p: 0.9 }]);
        assert_eq!(turn_ends(&out).len(), 1);
        assert!((t.reported_until_s() - 2.2).abs() < 1e-3);
    }

    #[test]
    fn end_of_turn_sent_before_its_commit_still_counts() {
        // Order seen from the real tinyasr model: the signal, then the commit, in one batch.
        let mut t = tracker();
        t.on_audio(
            2600 * MS,
            vec![partial("What does the pro plan cost per", 2.6)],
        );
        let out = t.on_audio(
            560 * MS,
            vec![
                AsrEvent::EndOfTurn { p: 0.51 },
                commit("What does the pro plan cost per month?", 2.68),
            ],
        );
        assert_eq!(
            turn_ends(&out),
            vec![("What does the pro plan cost per month?".to_string(), 0.51)]
        );
    }

    #[test]
    fn a_low_end_of_turn_probability_waits_for_the_fallback() {
        let mut t = tracker();
        t.on_audio(1000 * MS, vec![commit("We were thinking about", 1.0)]);
        let out = t.on_audio(500 * MS, vec![AsrEvent::EndOfTurn { p: 0.2 }]);
        assert!(
            turn_ends(&out).is_empty(),
            "a mid-sentence breath must not fire"
        );
        let out = t.on_audio(1000 * MS, vec![]);
        assert_eq!(
            turn_ends(&out),
            vec![("We were thinking about".to_string(), 0.0)]
        );
    }

    #[test]
    fn new_words_cancel_a_pending_end_of_turn() {
        let mut t = tracker();
        t.on_audio(1000 * MS, vec![commit("Okay.", 1.0)]);
        t.on_audio(100 * MS, vec![AsrEvent::EndOfTurn { p: 0.8 }]);
        let out = t.on_audio(200 * MS, vec![partial("and what about", 1.3)]);
        assert!(turn_ends(&out).is_empty());
        let out = t.on_audio(300 * MS, vec![]);
        assert!(
            turn_ends(&out).is_empty(),
            "pending signal was cleared by new words"
        );
        let ends = turn_ends(&t.on_audio(1200 * MS, vec![]));
        assert_eq!(ends, vec![("Okay. and what about".to_string(), 0.0)]);
    }

    #[test]
    fn silence_alone_never_fires_an_empty_turn() {
        let mut t = tracker();
        let out = t.on_audio(5000 * MS, vec![AsrEvent::EndOfTurn { p: 0.99 }]);
        assert!(out.is_empty());
        assert!(t.flush(vec![]).is_none());
    }

    #[test]
    fn flush_ends_the_open_turn_at_stop() {
        let mut t = tracker();
        t.on_audio(800 * MS, vec![partial("send me the", 0.8)]);
        let end = t.flush(vec![commit("Send me the proposal.", 0.9)]);
        assert_eq!(
            end,
            Some(TurnOutput::TurnEnd {
                text: "Send me the proposal.".into(),
                confidence: 0.0
            })
        );
    }

    #[test]
    fn speakers_map_from_capture_sources() {
        assert_eq!(
            Speaker::from_source(AudioSourceKind::Loopback),
            Speaker::Client
        );
        assert_eq!(
            Speaker::from_source(AudioSourceKind::Microphone),
            Speaker::Me
        );
        assert_eq!(Speaker::Client.label(), "Client");
    }

    #[test]
    fn turn_config_clamps_and_keeps_fallback_above_minimum() {
        let c = TurnConfig::from_pause_ms(400);
        assert!((c.min_pause_s - 0.4).abs() < 1e-6);
        assert!(c.fallback_pause_s >= 1.4);
        let c = TurnConfig::from_pause_ms(10);
        assert!((c.min_pause_s - 0.25).abs() < 1e-6);
    }
}
