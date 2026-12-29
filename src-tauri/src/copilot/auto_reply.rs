//! Collects what is said on the call and makes reply cards from it.
//!
//! By default the client's words collect, through every pause, until you click "Answer it".
//!
//! With automatic cards on, a card also fires when the client finishes a turn. A turn waits a short moment first, because people pause in the middle of a question. A new
//! client turn stops the request that is waiting or running and asks again with both turns.
//!
//! When the client talks without a break, that would cancel every request. So after `MAX_WAIT`
//! a request goes out anyway and may finish, and what was said meanwhile gets the next card.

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
/// A client turn that got no card is not answered any more after this time.
const UNANSWERED_WINDOW: Duration = Duration::from_secs(90);
/// Each request holds the whole call. When nobody said anything for this long, the next words
/// belong to a new call, which must not see what another client said.
const NEW_CALL_AFTER: Duration = Duration::from_secs(10 * 60);
/// About 2 hours of talk. The oldest turns of a longer call are left out.
const MAX_TRANSCRIPT_CHARS: usize = 100_000;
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
    /// What the client is saying right now, before the turn ends.
    caption: String,
    /// The unfinished turn that "Answer it" already sent.
    asked_caption: Option<String>,
    /// Client turns that have no card yet.
    unanswered: Vec<(Instant, String)>,
    /// Number of the newest card. Results of older ones are dropped.
    seq: u64,
    task: Option<tauri::async_runtime::JoinHandle<()>>,
    /// True from the client's turn end until its card is ready or has failed.
    busy: bool,
    fire_at: Option<Instant>,
    /// Set by the first turn without a card, and kept while more turns join it.
    latest_fire_at: Option<Instant>,
    /// The running request went out while the client kept talking, so new turns wait for it.
    must_finish: bool,
    /// How many of `unanswered` the waiting or running request holds.
    asked: usize,
    /// Starts the next request once the running one ends.
    next: Option<StartNext>,
}

type StartNext = Box<dyn FnOnce(&Arc<AutoReply>, &mut Inner) + Send>;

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
    max_wait: Duration,
}

impl Default for AutoReply {
    fn default() -> Self {
        Self::with_waits(DEBOUNCE, MAX_WAIT)
    }
}

impl AutoReply {
    fn with_waits(debounce: Duration, max_wait: Duration) -> Self {
        Self {
            inner: Mutex::new(Inner::default()),
            debounce,
            max_wait,
        }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Someone is speaking. When it is the client, a waiting request waits a little longer.
    pub fn on_caption(&self, speaker: Speaker, text: &str) {
        if speaker != Speaker::Client {
            return;
        }
        let mut inner = self.lock();
        inner.caption = text.trim().to_string();
        if let (Some(_), Some(latest)) = (inner.fire_at, inner.latest_fire_at) {
            let later = (Instant::now() + self.debounce).min(latest);
            inner.fire_at = inner.fire_at.max(Some(later));
        }
    }

    /// Notes a finished turn without starting a card. The client's words wait for "Answer it",
    /// however long the pauses are.
    pub fn on_heard(&self, speaker: Speaker, text: &str) {
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        let now = Instant::now();
        let mut inner = self.lock();
        let answered = inner.remember(now, speaker, text);
        if speaker == Speaker::Client && !answered {
            inner.unanswered.push((now, text.to_string()));
        }
    }

    /// Makes a card now for everything the client said since the last card, also when the client
    /// is still speaking. With nothing new, it answers the client's last words again.
    pub fn ask<S, R, Fut>(self: &Arc<Self>, started: S, run: R) -> Result<(), String>
    where
        S: FnOnce(u64, &str),
        R: FnOnce(Question) -> Fut + Send + 'static,
        Fut: Future<Output = ()> + Send + 'static,
    {
        let now = Instant::now();
        let mut inner = self.lock();
        let caption = inner.caption.clone();
        if !caption.is_empty() && inner.asked_caption.as_ref() != Some(&caption) {
            // An earlier click may have sent the start of this same turn.
            if let Some(earlier) = inner.asked_caption.take()
                && inner.unanswered.last().is_some_and(|(_, t)| *t == earlier)
            {
                inner.unanswered.pop();
            }
            inner.unanswered.push((now, caption.clone()));
            inner.asked_caption = Some(caption);
        }
        if inner.unanswered.is_empty() {
            let last = inner.last_client_words().ok_or(
                "The client has not said anything yet. The client is heard through the computer speaker, so use DUAL or SYS in the toolbar.",
            )?;
            inner.unanswered.push((now, last));
        }
        inner.next = None;
        inner.latest_fire_at = Some(now);
        self.start(&mut inner, started, run);
        Ok(())
    }

    /// The client's words that no card covers yet.
    fn pending(&self) -> String {
        let inner = self.lock();
        let asked = if inner.busy { inner.asked } else { 0 };
        let turns: Vec<&str> = inner
            .unanswered
            .iter()
            .skip(asked)
            .map(|(_, text)| text.as_str())
            .collect();
        turns.join(" ")
    }

    /// Notes a finished turn. A client turn that says something starts a new card: `started`
    /// runs at once, `run` after the wait.
    pub fn on_turn<S, R, Fut>(self: &Arc<Self>, speaker: Speaker, text: &str, started: S, run: R)
    where
        S: FnOnce(u64, &str) + Send + 'static,
        R: FnOnce(Question) -> Fut + Send + 'static,
        Fut: Future<Output = ()> + Send + 'static,
    {
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        let now = Instant::now();
        let mut inner = self.lock();
        if self.is_new_call(&inner, now) {
            inner.lines.clear();
            inner.unanswered.clear();
        }
        let answered = inner.remember(now, speaker, text);
        if answered || is_filler(text) {
            return;
        }
        if speaker == Speaker::Me {
            // You answered, so an earlier question without a card is over.
            if !inner.busy {
                inner.unanswered.clear();
            }
            return;
        }

        inner
            .unanswered
            .retain(|(at, _)| now.duration_since(*at) <= UNANSWERED_WINDOW);
        inner.unanswered.push((now, text.to_string()));
        if inner.busy && inner.must_finish {
            inner.next = Some(Box::new(move |this, inner| {
                this.start(inner, started, run);
            }));
        } else {
            self.start(&mut inner, started, run);
        }
    }

    /// Starts a card for all unanswered turns, instead of the one that waits or runs.
    fn start<S, R, Fut>(self: &Arc<Self>, inner: &mut Inner, started: S, run: R)
    where
        S: FnOnce(u64, &str),
        R: FnOnce(Question) -> Fut + Send + 'static,
        Fut: Future<Output = ()> + Send + 'static,
    {
        let now = Instant::now();
        if let Some(task) = inner.task.take() {
            task.abort();
        }
        inner.must_finish = false;
        inner.asked = inner.unanswered.len();
        inner.seq += 1;
        inner.busy = true;
        let latest = *inner.latest_fire_at.get_or_insert(now + self.max_wait);
        inner.fire_at = Some((now + self.debounce).min(latest));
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
                    inner.must_finish = inner.latest_fire_at.is_some_and(|at| Instant::now() >= at);
                    inner.asked = inner.unanswered.len();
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
    fn finish(self: &Arc<Self>, seq: u64, answered: bool, publish: impl FnOnce()) {
        let mut inner = self.lock();
        if inner.seq != seq {
            return;
        }
        inner.busy = false;
        // This is the running task itself. The next start must not abort it.
        inner.task = None;
        inner.latest_fire_at = None;
        if answered {
            let asked = inner.asked;
            inner.unanswered.drain(..asked);
        }
        publish();
        if let Some(next) = inner.next.take() {
            next(self, &mut inner);
        }
    }

    /// Nobody said anything for so long that the next words belong to another call.
    fn is_new_call(&self, inner: &Inner, now: Instant) -> bool {
        inner
            .lines
            .back()
            .is_some_and(|last| now.duration_since(last.at) > NEW_CALL_AFTER)
    }

    /// Stops the current request but keeps the call.
    fn cancel(&self) -> u64 {
        let mut inner = self.lock();
        if let Some(task) = inner.task.take() {
            task.abort();
        }
        inner.seq += 1;
        inner.busy = false;
        inner.must_finish = false;
        inner.next = None;
        inner.fire_at = None;
        inner.latest_fire_at = None;
        inner.seq
    }

    /// Automatic cards were switched off: ends the current one and tells the windows.
    pub fn cancel_card(&self, app: &AppHandle) {
        let seq = self.cancel();
        let _ = app.emit(CARD_EVENT, CardEvent::new(seq, "cancelled"));
        self.show_pending(app);
    }

    /// Shows the client's collected words in the answer window.
    fn show_pending(&self, app: &AppHandle) {
        let _ = app.emit(PENDING_EVENT, self.pending());
    }

    /// Runs `publish` only while this card is still the newest.
    fn if_newest(&self, seq: u64, publish: impl FnOnce()) {
        let inner = self.lock();
        if inner.seq == seq {
            publish();
        }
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
        self.show_pending(app);
    }
}

impl Inner {
    /// Adds a turn to the call. True when "Answer it" already sent all of this client turn.
    fn remember(&mut self, now: Instant, speaker: Speaker, text: &str) -> bool {
        let words = |text: &str| text.split_whitespace().count();
        let mut answered = false;
        if speaker == Speaker::Client {
            self.caption.clear();
            // The final text can differ a little from the last caption.
            answered = self
                .asked_caption
                .take()
                .is_some_and(|asked| words(text) <= words(&asked) + 1);
        }
        self.lines.push_back(Line {
            at: now,
            speaker,
            text: text.to_string(),
        });
        let mut chars: usize = self.lines.iter().map(|line| line.text.len()).sum();
        while chars > MAX_TRANSCRIPT_CHARS && self.lines.len() > 1 {
            chars -= self.lines.pop_front().map_or(0, |line| line.text.len());
        }
        answered
    }

    /// The client's newest words: the unfinished turn, or else all turns since you last spoke.
    fn last_client_words(&self) -> Option<String> {
        if !self.caption.is_empty() {
            return Some(self.caption.clone());
        }
        let mut turns: Vec<&str> = self
            .lines
            .iter()
            .rev()
            .skip_while(|line| line.speaker == Speaker::Me)
            .take_while(|line| line.speaker == Speaker::Client)
            .map(|line| line.text.as_str())
            .collect();
        turns.reverse();
        (!turns.is_empty()).then(|| turns.join(" "))
    }

    fn transcript(&self) -> String {
        let mut lines: Vec<String> = self
            .lines
            .iter()
            .map(|line| format!("{}: {}", line.speaker.label(), line.text))
            .collect();
        if !self.caption.is_empty() {
            lines.push(format!("{}: {}", Speaker::Client.label(), self.caption));
        }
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
const PENDING_EVENT: &str = "copilot:pending";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct CardEvent {
    seq: u64,
    /// "loading", "bullets" (the full answer still follows), "ready", "empty", "error" or
    /// "cancelled".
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

fn is_automatic(state: &AppState) -> bool {
    // A stopped listener still sends its last turn. No card for that one.
    state.pipeline.is_listening() && state.settings.lock().map(|s| s.auto_reply).unwrap_or(false)
}

/// Called for every caption of an unfinished turn.
pub fn caption(app: &AppHandle, speaker: Speaker, text: &str) {
    if let Some(state) = app.try_state::<AppState>() {
        state.auto_reply.on_caption(speaker, text);
    }
}

/// Called for every finished turn. It waits for "Answer it".
pub fn heard(app: &AppHandle, speaker: Speaker, text: &str) {
    if let Some(state) = app.try_state::<AppState>() {
        state.auto_reply.on_heard(speaker, text);
        state.auto_reply.show_pending(app);
    }
}

/// "Answer it": makes a card now.
pub fn answer_now(app: &AppHandle) -> Result<(), String> {
    let state = app.state::<AppState>();
    let task_app = app.clone();
    state.auto_reply.ask(show_loading(app), move |question| {
        answer(task_app, question)
    })?;
    state.auto_reply.show_pending(app);
    Ok(())
}

fn show_loading(app: &AppHandle) -> impl FnOnce(u64, &str) + Send + 'static {
    let app = app.clone();
    move |seq: u64, client_turn: &str| {
        let mut event = CardEvent::new(seq, "loading");
        event.client_text = Some(client_turn.to_string());
        let _ = app.emit(CARD_EVENT, event);
    }
}

/// Called for every finished turn of the streaming speech engine. Fires a card by itself only
/// when automatic cards are on.
pub fn turn_end(app: &AppHandle, speaker: Speaker, text: &str) {
    let Some(state) = app.try_state::<AppState>() else {
        return;
    };
    if !is_automatic(&state) {
        heard(app, speaker, text);
        return;
    }
    let task_app = app.clone();
    state
        .auto_reply
        .on_turn(speaker, text, show_loading(app), move |question| {
            answer(task_app, question)
        });
    state.auto_reply.show_pending(app);
}

async fn answer(app: AppHandle, question: Question) {
    let state = app.state::<AppState>();
    let settings = state.settings.lock().map(|s| s.clone()).unwrap_or_default();
    let asked = Instant::now();
    let mut event = CardEvent::new(question.seq, "ready");
    event.client_text = Some(question.client_turn.clone());
    let result = tokio::time::timeout(
        CARD_TIMEOUT,
        make_card(
            &state.pipeline.stream_client,
            &settings,
            &question,
            |card| {
                info!(
                    seq = question.seq,
                    ms = asked.elapsed().as_millis() as u64,
                    "reply bullets ready"
                );
                let mut event = CardEvent::new(question.seq, "bullets");
                event.card = Some(card);
                state.auto_reply.if_newest(question.seq, || {
                    let _ = app.emit(CARD_EVENT, event);
                });
            },
        ),
    )
    .await
    .unwrap_or_else(|_| Err(format!("No reply card within {} s", CARD_TIMEOUT.as_secs())));
    // Turns without a card stay open, so the next card covers them too.
    let answered = matches!(&result, Ok(made) if made.card.is_some());
    match result {
        Ok(MadeCard { card: None, .. }) => {
            info!(
                seq = question.seq,
                "no reply card: the AI had nothing to say"
            );
            event.status = "empty";
        }
        Ok(MadeCard {
            card: Some(card),
            warning,
            provider,
            model,
        }) => {
            let blocked = card.blocked.join("; ");
            info!(
                seq = question.seq,
                ms = asked.elapsed().as_millis() as u64,
                blocked = %blocked,
                "reply card ready"
            );
            event.card = Some(card);
            event.warning = warning;
            event.provider = Some(provider);
            event.model = Some(model);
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
    state.auto_reply.show_pending(&app);
}

#[derive(Debug)]
pub struct MadeCard {
    /// `None` when the AI had nothing to say.
    pub card: Option<ReplyCard>,
    pub warning: Option<String>,
    pub provider: String,
    pub model: String,
}

/// Loads the knowledge base, asks the AI, and checks its card. `on_bullets` gets the bullets
/// while the AI still writes the full answer.
pub async fn make_card(
    client: &reqwest::Client,
    settings: &AppSettings,
    question: &Question,
    on_bullets: impl Fn(ReplyCard),
) -> Result<MadeCard, String> {
    if let Some(err) = ai_routes_readiness_error(&settings.routes) {
        return Err(err);
    }
    let folder = settings.sales_kb_dir.clone();
    let client_file = settings.client_file.clone();
    let kb =
        tokio::task::spawn_blocking(move || kb::load_for(&kb::find_dir(&folder)?, &client_file))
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
    let mut bullets_sent = false;
    let (mut provider, mut model) = (String::new(), String::new());
    run_with_failover(
        client,
        &settings.routes,
        &request_id,
        &req,
        |delta| match delta.kind {
            "start" => {
                raw.clear();
                bullets_sent = false;
                provider = delta.provider.unwrap_or_default();
                model = delta.model.unwrap_or_default();
            }
            "chunk" => {
                raw.push_str(delta.text.as_deref().unwrap_or_default());
                if !bullets_sent
                    && let Some(card) = card::early_bullets(&raw, &kb, &question.transcript)
                {
                    bullets_sent = true;
                    on_bullets(card);
                }
            }
            _ => {}
        },
    )
    .await?;
    Ok(MadeCard {
        card: card::build(&raw, &kb, &question.transcript)?,
        warning: warning(&kb, &settings.client_file),
        provider,
        model,
    })
}

fn warning(kb: &kb::KnowledgeBase, client: &str) -> Option<String> {
    if !client.is_empty() && kb.client_path().is_none() {
        Some(format!(
            "clients/{client} was not found, so this card knows nothing about the client"
        ))
    } else if kb.pricing.packages.is_empty() {
        Some("pricing.yaml has no prices yet, so cards can't quote any".to_string())
    } else {
        None
    }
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
                auto: Arc::new(AutoReply::with_waits(STEP, STEP * 6)),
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
    fn the_whole_call_is_remembered_but_not_the_call_before() {
        let start = Instant::now();
        let mut call = Inner::default();
        for minute in 0..60 {
            let at = start + Duration::from_secs(minute * 60);
            call.remember(at, Speaker::Client, &format!("minute {minute}"));
        }
        let auto = AutoReply::default();
        assert!(call.transcript().starts_with("Client: minute 0\n"));
        assert!(call.transcript().ends_with("Client: minute 59"));

        let next = start + Duration::from_secs(59 * 60) + NEW_CALL_AFTER * 2;
        assert!(auto.is_new_call(&call, next));
        call.remember(next, Speaker::Client, "Hello?");
        assert!(!auto.is_new_call(&call, next));

        call.remember(next, Speaker::Me, &"a".repeat(MAX_TRANSCRIPT_CHARS));
        assert!(!call.transcript().contains("Hello?"));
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

    impl Call {
        fn click(&self, answered: bool) -> Result<(), String> {
            let auto = Arc::clone(&self.auto);
            let sender = self.sender.clone();
            self.auto.ask(
                |_, _| {},
                move |q| async move {
                    auto.finish(q.seq, answered, || {});
                    let _ = sender.send(q);
                },
            )
        }

        fn answer(&self) -> Question {
            self.click(true).unwrap();
            self.next().expect("a request")
        }
    }

    #[test]
    fn the_clients_words_collect_until_the_click() {
        let call = Call::new();
        assert!(call.click(true).is_err(), "nothing was said");
        call.auto
            .on_heard(Speaker::Client, "We have 12 recruiters.");
        call.auto.on_heard(Speaker::Me, "Okay.");
        call.auto.on_heard(Speaker::Client, "Yeah.");
        call.auto.on_heard(Speaker::Client, "What does it cost?");
        assert_eq!(call.next(), None, "a pause makes no card");
        let all = "We have 12 recruiters. Yeah. What does it cost?";
        assert_eq!(call.auto.pending(), all);

        // A failed card keeps the words for the next click.
        call.click(false).unwrap();
        assert_eq!(call.next().unwrap().client_turn, all);
        assert_eq!(call.auto.pending(), all);

        let q = call.answer();
        assert_eq!(q.client_turn, all);
        assert!(q.transcript.contains("Me: Okay."));
        assert_eq!(call.auto.pending(), "");

        // Nothing new: the last words again.
        assert_eq!(call.answer().client_turn, "Yeah. What does it cost?");
        call.auto.on_heard(Speaker::Client, "And who hosts it?");
        assert_eq!(call.answer().client_turn, "And who hosts it?");
    }

    #[test]
    fn a_click_in_the_middle_of_a_sentence_takes_what_was_said() {
        let call = Call::new();
        call.auto.on_heard(Speaker::Client, "Hi.");
        call.auto.on_caption(Speaker::Client, "how much is");
        let q = call.answer();
        assert_eq!(q.client_turn, "Hi. how much is");
        assert_eq!(q.transcript, "Client: Hi.\nClient: how much is");
        // The turn ends as it was sent: nothing is left to answer.
        call.auto.on_heard(Speaker::Client, "How much is it?");
        assert_eq!(call.auto.pending(), "");

        // Much more was said after the click: the whole sentence comes back.
        call.auto.on_caption(Speaker::Client, "can you");
        call.answer();
        call.auto
            .on_heard(Speaker::Client, "Can you start before the new year?");
        assert_eq!(call.auto.pending(), "Can you start before the new year?");
    }

    #[test]
    fn switching_automatic_cards_off_keeps_the_call() {
        let call = Call::new();
        call.turn(Speaker::Client, "What about support?", Duration::ZERO);
        call.auto.cancel();
        assert_eq!(call.next(), None);
        assert_eq!(call.answer().client_turn, "What about support?");
    }

    #[test]
    fn speech_holds_the_request_back() {
        let call = Call::new();
        let start = Instant::now();
        call.turn(Speaker::Client, "What about support?", Duration::ZERO);
        for _ in 0..4 {
            std::thread::sleep(STEP / 2);
            call.auto.on_caption(Speaker::Client, "and");
        }
        assert!(call.next().is_some());
        assert!(start.elapsed() >= STEP * 5 / 2, "{:?}", start.elapsed());
    }

    #[test]
    fn non_stop_speech_still_gets_cards() {
        let call = Call::new();
        // A turn every STEP/2, each request takes 4 steps, so no quiet moment ever comes.
        for i in 0..40 {
            call.turn(Speaker::Client, &format!("sentence {i}."), STEP * 4);
            std::thread::sleep(STEP / 2);
        }
        std::thread::sleep(STEP * 12);
        let asked: Vec<Question> = call.asked.try_iter().collect();
        assert!((2..=6).contains(&asked.len()), "{} requests", asked.len());
        // Every sentence is in exactly one card.
        let all: Vec<&str> = asked.iter().map(|q| q.client_turn.as_str()).collect();
        let all = all.join(" ");
        for i in 0..40 {
            assert_eq!(all.matches(&format!("sentence {i}.")).count(), 1, "{all}");
        }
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
        let made = make_card(&reqwest::Client::new(), &settings, &question, |_| {})
            .await
            .expect("a card");
        let card = made.card.expect("bullets");
        println!("{:?} in {:?}", card, started.elapsed());
        assert_eq!(card.bullets.len(), 3);
        assert!(
            card.sources
                .contains(&"shared/pricing.yaml#pro".to_string())
        );
    }

    /// Prints the cards a knowledge base gives, through the Claude Code sign-in on this PC. Set
    /// SALESCOPILOT_TEST_KB to its folder and SALESCOPILOT_TEST_CALLS to a text file with one
    /// call per line, its turns separated by " | ": `Me: How do you hire? | Client: Referrals.`
    #[tokio::test]
    #[ignore = "needs Claude Code installed and signed in"]
    async fn live_cards_from_a_folder() {
        let folder = std::env::var("SALESCOPILOT_TEST_KB").expect("SALESCOPILOT_TEST_KB");
        let calls = std::env::var("SALESCOPILOT_TEST_CALLS").expect("SALESCOPILOT_TEST_CALLS");
        let calls = std::fs::read_to_string(calls).expect("calls file");
        let settings = AppSettings {
            sales_kb_dir: folder,
            routes: vec![ProviderRoute {
                provider: LlmProviderId::ClaudeCode,
                model: "haiku".to_string(),
                base_url: None,
                enabled: true,
            }],
            ..Default::default()
        };
        let client = reqwest::Client::new();
        let cards = calls.lines().filter(|l| !l.trim().is_empty()).map(|call| {
            let (settings, client) = (&settings, &client);
            async move {
                let last = call.rsplit("Client: ").next().unwrap_or(call);
                let question = Question {
                    seq: 1,
                    transcript: call.replace(" | ", "\n"),
                    client_turn: last.trim().to_string(),
                };
                let started = Instant::now();
                let bullets_at = std::cell::Cell::new(None);
                let made = make_card(client, settings, &question, |_| {
                    bullets_at.set(Some(started.elapsed()));
                })
                .await;
                (call, made, bullets_at.get(), started.elapsed())
            }
        });
        use futures_util::StreamExt;
        let mut cards = futures_util::stream::iter(cards).buffered(3);
        let mut failed = 0;
        while let Some((call, made, bullets_at, all_at)) = cards.next().await {
            println!("\n> {call}\n  bullets after {bullets_at:?}, all after {all_at:?}");
            match made.map(|m| m.card) {
                Ok(Some(card)) => {
                    println!("  {:?} {:?} {:?}", card.card, card.sources, card.blocked);
                    for bullet in card.bullets {
                        println!("  {:>2} words: {bullet}", bullet.split_whitespace().count());
                    }
                    println!(
                        "  full, {} words: {}",
                        card.full.split_whitespace().count(),
                        card.full
                    );
                }
                other => {
                    failed += 1;
                    println!("  NO CARD {other:?}");
                }
            }
        }
        assert_eq!(failed, 0);
    }
}
