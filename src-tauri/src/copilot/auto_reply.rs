//! Fires a reply card when the client finishes a turn.
//!
//! A turn waits a short moment first, because people pause in the middle of a question. A new
//! client turn stops the request that is waiting or running and asks again with both turns.

use super::card::{self, ReplyCard};
use super::kb;
use crate::AppState;
use crate::ai::providers::{InferenceRequest, RequestKind};
use crate::ai::router::{ai_routes_readiness_error, run_with_failover};
use crate::config::settings::AppSettings;
use crate::stt::asr::Speaker;
use serde::Serialize;
use std::collections::VecDeque;
use std::future::Future;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};
use tracing::{info, warn};

const DEBOUNCE: Duration = Duration::from_millis(500);
/// Speech after the turn holds the request back, but never longer than this.
const MAX_WAIT: Duration = Duration::from_secs(3);
/// How much of the call goes into a request.
const TRANSCRIPT_WINDOW: Duration = Duration::from_secs(90);
/// A later card would come too late to read out.
const CARD_TIMEOUT: Duration = Duration::from_secs(25);

struct Line {
    at: Instant,
    speaker: Speaker,
    text: String,
}

#[derive(Default)]
struct Inner {
    lines: VecDeque<Line>,
    /// Client turns that have no card yet.
    unanswered: Vec<(Instant, String)>,
    /// Number of the newest card. Results of older ones are dropped.
    seq: u64,
    task: Option<tauri::async_runtime::JoinHandle<()>>,
    /// True from the client's turn end until its card is ready or has failed.
    busy: bool,
    fire_at: Option<Instant>,
    latest_fire_at: Option<Instant>,
}

/// What one card answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
    pub seq: u64,
    pub transcript: String,
    pub client_turn: String,
}

pub struct AutoReply {
    inner: Mutex<Inner>,
    debounce: Duration,
}

impl Default for AutoReply {
    fn default() -> Self {
        Self::with_debounce(DEBOUNCE)
    }
}

impl AutoReply {
    fn with_debounce(debounce: Duration) -> Self {
        Self {
            inner: Mutex::new(Inner::default()),
            debounce,
        }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Someone is speaking. When it is the client, a waiting request waits a little longer.
    pub fn on_caption(&self, speaker: Speaker) {
        if speaker != Speaker::Client {
            return;
        }
        let mut inner = self.lock();
        if let (Some(_), Some(latest)) = (inner.fire_at, inner.latest_fire_at) {
            inner.fire_at = Some((Instant::now() + self.debounce).min(latest));
        }
    }

    /// Notes a finished turn. A client turn that says something starts a new card: `started`
    /// runs at once, `run` after the wait.
    pub fn on_turn<S, R, Fut>(self: &Arc<Self>, speaker: Speaker, text: &str, started: S, run: R)
    where
        S: FnOnce(u64, &str),
        R: FnOnce(Question) -> Fut + Send + 'static,
        Fut: Future<Output = ()> + Send + 'static,
    {
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        let now = Instant::now();
        let mut inner = self.lock();
        inner.lines.push_back(Line {
            at: now,
            speaker,
            text: text.to_string(),
        });
        let recent = |at: Instant| now.duration_since(at) <= TRANSCRIPT_WINDOW;
        while inner.lines.front().is_some_and(|line| !recent(line.at)) {
            inner.lines.pop_front();
        }
        inner.unanswered.retain(|(at, _)| recent(*at));
        if is_filler(text) {
            return;
        }
        if speaker == Speaker::Me {
            // You answered, so an earlier question without a card is over.
            if !inner.busy {
                inner.unanswered.clear();
            }
            return;
        }

        if let Some(task) = inner.task.take() {
            task.abort();
        }
        inner.unanswered.push((now, text.to_string()));
        inner.seq += 1;
        inner.busy = true;
        inner.fire_at = Some(now + self.debounce);
        inner.latest_fire_at = Some(now + MAX_WAIT.max(self.debounce));
        let seq = inner.seq;
        started(seq, &inner.client_turn());
        let this = Arc::clone(self);
        inner.task = Some(tauri::async_runtime::spawn(async move {
            if let Some(question) = this.wait(seq).await {
                run(question).await;
            }
        }));
    }

    /// Waits until the client is quiet, then takes the question. `None` when a newer turn or a
    /// stop came first.
    async fn wait(&self, seq: u64) -> Option<Question> {
        loop {
            let left = {
                let mut inner = self.lock();
                if inner.seq != seq {
                    return None;
                }
                let left = inner.fire_at?.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    inner.fire_at = None;
                    return Some(Question {
                        seq,
                        transcript: inner.transcript(),
                        client_turn: inner.client_turn(),
                    });
                }
                left
            };
            tokio::time::sleep(left).await;
        }
    }

    /// Ends a card: runs `publish` only when no newer card or stop replaced it.
    fn finish(&self, seq: u64, answered: bool, publish: impl FnOnce()) {
        let mut inner = self.lock();
        if inner.seq != seq {
            return;
        }
        inner.busy = false;
        if answered {
            inner.unanswered.clear();
        }
        publish();
    }

    /// Stops the current request and forgets the call. Returns the new sequence number.
    fn reset(&self) -> u64 {
        let mut inner = self.lock();
        if let Some(task) = inner.task.take() {
            task.abort();
        }
        *inner = Inner {
            seq: inner.seq + 1,
            ..Inner::default()
        };
        inner.seq
    }

    /// Stops the current request, forgets the call, and tells the windows.
    pub fn stop(&self, app: &AppHandle) {
        let seq = self.reset();
        let _ = app.emit(CARD_EVENT, CardEvent::new(seq, "cancelled"));
    }
}

impl Inner {
    fn transcript(&self) -> String {
        let lines: Vec<String> = self
            .lines
            .iter()
            .map(|line| format!("{}: {}", line.speaker.label(), line.text))
            .collect();
        lines.join("\n")
    }

    fn client_turn(&self) -> String {
        let turns: Vec<&str> = self
            .unanswered
            .iter()
            .map(|(_, text)| text.as_str())
            .collect();
        turns.join(" ")
    }
}

/// True for a turn that only shows the client is listening ("okay, yeah").
fn is_filler(text: &str) -> bool {
    const FILLER: &[&str] = &[
        "ah", "aha", "alright", "cool", "er", "hm", "hmm", "mhm", "mm", "mmm", "ok", "okay", "oh",
        "right", "sure", "uh", "uhhuh", "huh", "um", "yeah", "yep", "yes", "yup",
    ];
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .all(|word| FILLER.contains(&word.to_lowercase().as_str()))
}

const CARD_EVENT: &str = "copilot:card";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct CardEvent {
    seq: u64,
    /// "loading", "ready", "error" or "cancelled".
    status: &'static str,
    client_text: Option<String>,
    card: Option<ReplyCard>,
    warning: Option<String>,
    error: Option<String>,
    provider: Option<String>,
    model: Option<String>,
    latency_ms: Option<u64>,
}

impl CardEvent {
    fn new(seq: u64, status: &'static str) -> Self {
        Self {
            seq,
            status,
            client_text: None,
            card: None,
            warning: None,
            error: None,
            provider: None,
            model: None,
            latency_ms: None,
        }
    }
}

fn is_on(state: &AppState) -> bool {
    // A stopped listener still sends its last turn. No card for that one.
    state.pipeline.is_listening() && state.settings.lock().map(|s| s.auto_reply).unwrap_or(false)
}

/// Called for every caption of the streaming speech engine.
pub fn caption(app: &AppHandle, speaker: Speaker) {
    if let Some(state) = app.try_state::<AppState>() {
        state.auto_reply.on_caption(speaker);
    }
}

/// Called for every finished turn of the streaming speech engine.
pub fn turn_end(app: &AppHandle, speaker: Speaker, text: &str) {
    let Some(state) = app.try_state::<AppState>() else {
        return;
    };
    if !is_on(&state) {
        return;
    }
    let started = |seq: u64, client_turn: &str| {
        let mut event = CardEvent::new(seq, "loading");
        event.client_text = Some(client_turn.to_string());
        let _ = app.emit(CARD_EVENT, event);
    };
    let task_app = app.clone();
    state
        .auto_reply
        .on_turn(speaker, text, started, move |question| {
            answer(task_app, question)
        });
}

async fn answer(app: AppHandle, question: Question) {
    let state = app.state::<AppState>();
    let settings = state.settings.lock().map(|s| s.clone()).unwrap_or_default();
    let asked = Instant::now();
    let mut event = CardEvent::new(question.seq, "ready");
    event.client_text = Some(question.client_turn.clone());
    let result = tokio::time::timeout(
        CARD_TIMEOUT,
        make_card(&state.pipeline.stream_client, &settings, &question),
    )
    .await
    .unwrap_or_else(|_| Err(format!("No reply card within {} s", CARD_TIMEOUT.as_secs())));
    let answered = result.is_ok();
    match result {
        Ok(made) => {
            let blocked = made.card.blocked.join("; ");
            info!(
                seq = question.seq,
                ms = asked.elapsed().as_millis() as u64,
                blocked = %blocked,
                "reply card ready"
            );
            event.card = Some(made.card);
            event.warning = made.warning;
            event.provider = Some(made.provider);
            event.model = Some(made.model);
            event.latency_ms = Some(asked.elapsed().as_millis() as u64);
        }
        Err(err) => {
            warn!(seq = question.seq, error = %err, "reply card failed");
            event.status = "error";
            event.error = Some(err);
        }
    }
    state.auto_reply.finish(question.seq, answered, || {
        let _ = app.emit(CARD_EVENT, event);
    });
}

#[derive(Debug)]
pub struct MadeCard {
    pub card: ReplyCard,
    pub warning: Option<String>,
    pub provider: String,
    pub model: String,
}

/// Loads the knowledge base, asks the AI, and checks its card.
pub async fn make_card(
    client: &reqwest::Client,
    settings: &AppSettings,
    question: &Question,
) -> Result<MadeCard, String> {
    if let Some(err) = ai_routes_readiness_error(&settings.routes) {
        return Err(err);
    }
    let folder = settings.sales_kb_dir.clone();
    let kb = tokio::task::spawn_blocking(move || kb::load(&kb::find_dir(&folder)?))
        .await
        .map_err(|e| format!("Could not read the knowledge base: {e}"))??;
    let request_id = format!("card-{}", question.seq);
    let req = InferenceRequest {
        request_id: request_id.clone(),
        kind: RequestKind::Card,
        system_prompt: card::system_prompt(&kb),
        user_prompt: card::user_prompt(&question.transcript, &question.client_turn),
        ..Default::default()
    };
    let mut raw = String::new();
    let (mut provider, mut model) = (String::new(), String::new());
    run_with_failover(
        client,
        &settings.routes,
        &request_id,
        &req,
        |delta| match delta.kind {
            "start" => {
                raw.clear();
                provider = delta.provider.unwrap_or_default();
                model = delta.model.unwrap_or_default();
            }
            "chunk" => raw.push_str(delta.text.as_deref().unwrap_or_default()),
            _ => {}
        },
    )
    .await?;
    Ok(MadeCard {
        card: card::build(&raw, &kb, &question.transcript)?,
        warning: kb
            .pricing
            .packages
            .is_empty()
            .then(|| "pricing.yaml has no prices yet, so cards can't quote any".to_string()),
        provider,
        model,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::settings::{LlmProviderId, ProviderRoute};
    use crate::copilot::kb::tests::TempKb;
    use std::sync::mpsc;

    const STEP: Duration = Duration::from_millis(80);

    struct Call {
        auto: Arc<AutoReply>,
        asked: mpsc::Receiver<Question>,
        sender: mpsc::Sender<Question>,
    }

    impl Call {
        fn new() -> Self {
            let (sender, asked) = mpsc::channel();
            Self {
                auto: Arc::new(AutoReply::with_debounce(STEP)),
                asked,
                sender,
            }
        }

        /// Each request reports itself, then answers after `work`.
        fn turn(&self, speaker: Speaker, text: &str, work: Duration) {
            let auto = Arc::clone(&self.auto);
            let sender = self.sender.clone();
            self.auto.on_turn(
                speaker,
                text,
                |_, _| {},
                move |q| async move {
                    let seq = q.seq;
                    let _ = sender.send(q);
                    tokio::time::sleep(work).await;
                    auto.finish(seq, true, || {});
                },
            );
        }

        fn next(&self) -> Option<Question> {
            self.asked.recv_timeout(STEP * 8).ok()
        }
    }

    #[test]
    fn a_client_turn_fires_once_with_the_transcript() {
        let call = Call::new();
        call.turn(Speaker::Me, "We help teams sell.", Duration::ZERO);
        call.turn(Speaker::Client, "How much is it?", Duration::ZERO);
        let q = call.next().expect("a request");
        assert_eq!(q.client_turn, "How much is it?");
        assert_eq!(
            q.transcript,
            "Me: We help teams sell.\nClient: How much is it?"
        );
        assert_eq!(call.next(), None);
    }

    #[test]
    fn a_pause_inside_a_question_makes_one_request() {
        let call = Call::new();
        call.turn(Speaker::Client, "How much is it", Duration::ZERO);
        call.turn(Speaker::Client, "for ten users?", Duration::ZERO);
        let q = call.next().expect("a request");
        assert_eq!(q.client_turn, "How much is it for ten users?");
        assert_eq!(call.next(), None);
    }

    #[test]
    fn a_new_client_turn_cancels_the_running_request() {
        let call = Call::new();
        call.turn(Speaker::Client, "Is it safe?", Duration::from_secs(30));
        let first = call.next().expect("first request");
        call.turn(Speaker::Client, "And who hosts it?", Duration::ZERO);
        let second = call.next().expect("second request");
        assert_eq!(second.client_turn, "Is it safe? And who hosts it?");
        let mut shown = false;
        call.auto.finish(first.seq, true, || shown = true);
        assert!(!shown, "an old card must not show");
    }

    #[test]
    fn an_answered_turn_is_not_asked_again() {
        let call = Call::new();
        call.turn(Speaker::Client, "Is it safe?", Duration::ZERO);
        assert!(call.next().is_some());
        std::thread::sleep(STEP);
        call.turn(Speaker::Client, "Who hosts it?", Duration::ZERO);
        assert_eq!(call.next().expect("request").client_turn, "Who hosts it?");
    }

    #[test]
    fn my_turns_and_filler_neither_fire_nor_cancel() {
        let call = Call::new();
        call.turn(Speaker::Me, "Shall I explain the price?", Duration::ZERO);
        call.turn(Speaker::Client, "Yeah, okay.", Duration::ZERO);
        assert_eq!(call.next(), None);
        call.turn(Speaker::Client, "What about support?", Duration::ZERO);
        call.turn(Speaker::Client, "Hmm.", Duration::ZERO);
        call.turn(Speaker::Me, "Good question.", Duration::ZERO);
        assert_eq!(
            call.next().expect("request").client_turn,
            "What about support?"
        );
    }

    #[test]
    fn stopping_cancels_a_waiting_request_and_forgets_the_call() {
        let call = Call::new();
        call.turn(Speaker::Client, "What about support?", Duration::ZERO);
        call.auto.reset();
        assert_eq!(call.next(), None);
        call.turn(Speaker::Client, "Next call.", Duration::ZERO);
        assert_eq!(
            call.next().expect("request").transcript,
            "Client: Next call."
        );
    }

    #[test]
    fn speech_holds_the_request_back() {
        let call = Call::new();
        let start = Instant::now();
        call.turn(Speaker::Client, "What about support?", Duration::ZERO);
        for _ in 0..4 {
            std::thread::sleep(STEP / 2);
            call.auto.on_caption(Speaker::Client);
        }
        assert!(call.next().is_some());
        assert!(start.elapsed() >= STEP * 5 / 2, "{:?}", start.elapsed());
    }

    /// Sends one small request through the Claude Code sign-in on this PC.
    #[tokio::test]
    #[ignore = "needs Claude Code installed and signed in"]
    async fn live_card_from_claude_code() {
        let dir = TempKb::new();
        let settings = AppSettings {
            sales_kb_dir: dir.0.to_string_lossy().to_string(),
            routes: vec![ProviderRoute {
                provider: LlmProviderId::ClaudeCode,
                model: "haiku".to_string(),
                base_url: None,
                enabled: true,
            }],
            ..Default::default()
        };
        let question = Question {
            seq: 1,
            transcript: "Client: How much is the Pro package per month?".to_string(),
            client_turn: "How much is the Pro package per month?".to_string(),
        };
        let started = Instant::now();
        let made = make_card(&reqwest::Client::new(), &settings, &question)
            .await
            .expect("a card");
        println!("{:?} in {:?}", made.card, started.elapsed());
        assert_eq!(made.card.bullets.len(), 3);
        assert!(
            made.card
                .sources
                .contains(&"shared/pricing.yaml#pro".to_string())
        );
    }
}
