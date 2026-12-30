use crate::AppState;
use crate::ai::providers::{ChatMessage, InferenceRequest};
use crate::ai::router::{StreamDelta, run_with_failover};
use crate::config::settings::{AppSettings, AudioSourceMode};
use crate::copilot::auto_reply;
use crate::copilot::clients::CallRecord;
use crate::platform::traits::{
    AudioCapture, AudioChunk, AudioSourceKind, CaptureRect, CapturedFrame, OcrEngine, ScreenGrabber,
};
use crate::stt::asr::models::{TINYASR_EN_RU_UK, is_installed};
use crate::stt::asr::worker::{Emit, Lanes, WorkerConfig, WorkerOutput, load_engine};
use crate::stt::asr::{AsrEngine, Speaker, TurnConfig};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, Manager};
use tokio::sync::mpsc;
use tracing::warn;

use crate::platform::capture_common::{encode_frame_jpeg, frame_fingerprint};
#[cfg(target_os = "macos")]
use crate::platform::macos::{
    audio::MacosAudioCapture as PlatformAudioCapture,
    capture::MacosScreenGrabber as PlatformScreenGrabber, ocr::MacosOcrEngine as PlatformOcrEngine,
};
#[cfg(target_os = "windows")]
use crate::platform::windows::{
    audio::WindowsAudioCapture as PlatformAudioCapture,
    capture::WindowsScreenGrabber as PlatformScreenGrabber,
    ocr::WindowsOcrEngine as PlatformOcrEngine,
};

const MAX_HISTORY_MESSAGES: usize = 30;
/// System prompt of the chat: typed questions, screen captures and dropped files. Reply cards
/// have their own, built from the knowledge base.
const CHAT_PROMPT: &str = "You help a salesperson during a live sales call.\n\
    Answer typed questions, call transcripts and screen content directly and briefly, in \
    Markdown, so the answer can be read at a glance while talking.\n\
    When asked what to say, give the words to say.\n\
    Never make up a price, a feature, a date or a promise. When you do not know, say so.";

const MAX_DROPPED_TEXT_BYTES: u64 = 512 * 1024;
const MAX_DROPPED_IMAGE_BYTES: u64 = 10 * 1024 * 1024;

static NEXT_TRANSCRIPT_TURN: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DroppedFileKind {
    Text,
    Image,
}

#[derive(Debug, Clone)]
pub struct PreparedDropPrompt {
    pub preview: String,
    pub prompt: String,
    pub ocr_elapsed_ms: Option<u64>,
    pub image_jpeg: Option<Vec<u8>>,
}

/// Validates and classifies an OS-dropped file path by canonical lowercase extension.
pub fn classify_dropped_file(path: &Path) -> Result<DroppedFileKind, String> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    match ext.as_str() {
        "txt" | "md" | "markdown" | "json" | "csv" | "log" | "rs" | "py" | "ts" | "js" | "jsx"
        | "tsx" | "cpp" | "cc" | "c" | "h" | "hpp" | "java" | "go" | "cs" | "sql" | "yaml"
        | "yml" | "toml" | "sh" => Ok(DroppedFileKind::Text),
        "png" | "jpg" | "jpeg" | "webp" => Ok(DroppedFileKind::Image),
        "" => Err(
            "Dropped file has no extension; drop a .txt/.md file or PNG/JPEG/WEBP image"
                .to_string(),
        ),
        other => Err(format!(
            "Unsupported dropped file `.{other}` (supported: text files and PNG/JPEG/WEBP images)"
        )),
    }
}

/// Reads a bounded UTF-8 text file after validating extension and size.
pub fn read_dropped_text_file(path: &Path) -> Result<String, String> {
    if classify_dropped_file(path)? != DroppedFileKind::Text {
        return Err("Drop a UTF-8 text or markdown file (.txt, .md)".to_string());
    }
    let meta = std::fs::metadata(path)
        .map_err(|e| format!("Failed inspecting dropped file {}: {e}", path.display()))?;
    if !meta.is_file() {
        return Err("Dropped item is not a regular file".to_string());
    }
    if meta.len() > MAX_DROPPED_TEXT_BYTES {
        return Err(format!(
            "Dropped text file exceeds {} KB limit",
            MAX_DROPPED_TEXT_BYTES / 1024
        ));
    }
    std::fs::read_to_string(path).map_err(|e| format!("Failed reading UTF-8 text file: {e}"))
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptEventPayload {
    pub id: String,
    pub speaker: &'static str,
    pub text: String,
    pub is_final: bool,
    pub timestamp: u64,
}

/// Sent when a speaker finishes a turn. A client turn end is what fires a reply card.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnEndPayload {
    pub id: String,
    pub speaker: &'static str,
    pub text: String,
    /// The engine's end-of-turn probability; 0.0 when the turn ended on silence alone.
    pub confidence: f32,
    pub timestamp: u64,
}

/// The loaded speech engine, kept between listening sessions.
type EngineCache = Arc<Mutex<Option<Arc<dyn AsrEngine>>>>;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureSummary {
    pub skipped_unchanged: bool,
    pub used_ocr_fast_path: bool,
    pub ocr_elapsed_ms: Option<u64>,
    pub ocr_preview: String,
}

pub struct PipelineRuntime {
    /// Short requests (model lists, key checks) with a 90 s total limit.
    pub http_client: reqwest::Client,
    /// Streamed AI answers: no total limit, only connect and idle limits.
    pub stream_client: reqwest::Client,
    pub download_client: reqwest::Client,
    asr_engine: EngineCache,
    pub models_dir: PathBuf,
    pub history: Mutex<Vec<ChatMessage>>,
    pub last_watch_hash: Mutex<Option<[u8; 32]>>,
    audio_worker: Mutex<Option<ActiveAudioPipeline>>,
}

struct ActiveAudioPipeline {
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    capture: PlatformAudioCapture,
    stop_tx: Option<tokio::sync::oneshot::Sender<()>>,
    task: tauri::async_runtime::JoinHandle<()>,
}

pub struct PromptRunInput {
    pub request_id: String,
    pub prompt: String,
    pub image_jpeg: Option<Vec<u8>>,
    pub history_override: Option<Vec<ChatMessage>>,
}

impl PipelineRuntime {
    pub fn new(models_dir: PathBuf) -> Self {
        let http_client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(90))
            .build()
            .expect("failed building reqwest HTTPS client");

        // A total timeout also covers the streamed body, so it cut long answers at 90 s. Only
        // fail when the connection cannot open or the stream stays silent for too long.
        let stream_client = reqwest::Client::builder()
            .connect_timeout(std::time::Duration::from_secs(20))
            .read_timeout(std::time::Duration::from_secs(120))
            .build()
            .expect("failed building reqwest AI streaming client");

        // Large model downloads must not hit a 90s whole-request cap mid-stream.
        let download_client = reqwest::Client::builder()
            .connect_timeout(std::time::Duration::from_secs(20))
            .read_timeout(std::time::Duration::from_secs(60))
            .build()
            .expect("failed building reqwest model download client");

        Self {
            http_client,
            stream_client,
            download_client,
            asr_engine: Arc::new(Mutex::new(None)),
            models_dir,
            history: Mutex::new(Vec::new()),
            last_watch_hash: Mutex::new(None),
            audio_worker: Mutex::new(None),
        }
    }

    /// Replaces the model history. This runs after every answer, so it must not touch the
    /// Auto-Watch baseline: clearing it here made Auto-Watch send the same screen forever.
    pub fn set_history(&self, messages: Vec<ChatMessage>) {
        if let Ok(mut guard) = self.history.lock() {
            *guard = messages;
            while guard.len() > MAX_HISTORY_MESSAGES {
                guard.remove(0);
            }
        }
    }

    /// Lets Auto-Watch send the current screen once more, for example to a newly selected chat.
    pub fn reset_watch_baseline(&self) {
        if let Ok(mut hash) = self.last_watch_hash.lock() {
            *hash = None;
        }
    }

    pub fn clear_history(&self) {
        self.set_history(Vec::new());
        self.reset_watch_baseline();
    }

    pub fn push_history_turn(&self, user: String, assistant: String) {
        if let Ok(mut guard) = self.history.lock() {
            guard.push(ChatMessage {
                role: "user".to_string(),
                text: user,
            });
            guard.push(ChatMessage {
                role: "assistant".to_string(),
                text: assistant,
            });
            while guard.len() > MAX_HISTORY_MESSAGES {
                guard.remove(0);
            }
        }
    }

    /// Frees the loaded speech model (panic wipe). The next listen loads it again.
    pub fn unload_asr(&self) {
        if let Ok(mut guard) = self.asr_engine.lock() {
            *guard = None;
        }
    }

    pub fn snapshot_history(&self) -> Vec<ChatMessage> {
        self.history.lock().map(|g| g.clone()).unwrap_or_default()
    }

    pub fn start_listening(&self, app: AppHandle, settings: AppSettings) -> Result<(), String> {
        self.stop_listening()?;

        // Checked first, so a missing model gives a message that says what to do.
        if !is_installed(&self.models_dir, &TINYASR_EN_RU_UK) {
            return Err(format!(
                "{} isn't downloaded yet. Open Settings -> Audio & Speech to download it.",
                TINYASR_EN_RU_UK.label
            ));
        }

        #[cfg(any(target_os = "windows", target_os = "macos"))]
        {
            let (tx, mut rx) = mpsc::unbounded_channel::<AudioChunk>();
            let (err_tx, mut err_rx) = mpsc::unbounded_channel::<(AudioSourceKind, String)>();
            let (stop_tx, mut stop_rx) = tokio::sync::oneshot::channel::<()>();
            let capture = PlatformAudioCapture::with_error_channel(tx, err_tx);
            let (mic_on, loopback_on) = match settings.audio_source_mode {
                AudioSourceMode::Mic => (true, false),
                AudioSourceMode::Loopback => (false, true),
                AudioSourceMode::Dual => (true, true),
            };
            capture.start(mic_on, loopback_on)?;

            let mut active_channels = usize::from(mic_on) + usize::from(loopback_on);

            let speakers: Vec<Speaker> = [(loopback_on, Speaker::Client), (mic_on, Speaker::Me)]
                .into_iter()
                .filter_map(|(on, speaker)| on.then_some(speaker))
                .collect();
            let cache = Arc::clone(&self.asr_engine);
            let models_dir = self.models_dir.clone();
            let record = app
                .try_state::<AppState>()
                .and_then(|state| state.call_notes.current());
            let task = tauri::async_runtime::spawn(async move {
                let loaded =
                    tokio::task::spawn_blocking(move || cached_engine(&cache, &models_dir))
                        .await
                        .map_err(|e| format!("speech engine load task failed: {e}"))
                        .and_then(|r| r);
                let engine = match loaded {
                    Ok(engine) => engine,
                    Err(err) => {
                        let _ = app.emit("hud:audio-error", &err);
                        let _ = app.emit("hud:listening-changed", false);
                        return;
                    }
                };
                let config = WorkerConfig {
                    lang: settings.asr_language.clone(),
                    turn: TurnConfig::from_pause_ms(settings.vad_silence_ms),
                    bias_terms: settings.asr_bias_terms.clone(),
                };
                let emit_app = app.clone();
                let live_captions = settings.live_captions;
                let emit: Emit = Arc::new(move |out| {
                    emit_worker_output(&emit_app, out, live_captions, record.as_deref());
                });
                let lanes = Lanes::start(engine, &speakers, config, emit);

                loop {
                    tokio::select! {
                        maybe_chunk = rx.recv() => {
                            let Some(chunk) = maybe_chunk else { break; };
                            lanes.push(Speaker::from_source(chunk.source), chunk.samples);
                        }
                        maybe_err = err_rx.recv() => {
                            if let Some((src, err)) = maybe_err {
                                active_channels = active_channels.saturating_sub(1);
                                let _ = app.emit("hud:audio-error", format!("{}: {err}", source_error_label(src)));
                                if active_channels == 0 {
                                    if let Some(state) = app.try_state::<AppState>() {
                                        state.call_notes.finish(&app);
                                    }
                                    let _ = app.emit("hud:listening-changed", false);
                                    break;
                                }
                            }
                        }
                        _ = &mut stop_rx => {
                            while let Ok(chunk) = rx.try_recv() {
                                lanes.push(Speaker::from_source(chunk.source), chunk.samples);
                            }
                            break;
                        }
                    }
                }
                // Lanes flush open turns as final turns, then their threads end.
                let _ = tokio::task::spawn_blocking(move || lanes.stop()).await;
            });
            if let Ok(mut guard) = self.audio_worker.lock() {
                *guard = Some(ActiveAudioPipeline {
                    capture,
                    stop_tx: Some(stop_tx),
                    task,
                });
            }
            Ok(())
        }

        #[cfg(not(any(target_os = "windows", target_os = "macos")))]
        {
            let _ = (app, settings);
            Err("Audio capture implemented on Windows and macOS".to_string())
        }
    }

    pub fn stop_listening(&self) -> Result<(), String> {
        let taken = self
            .audio_worker
            .lock()
            .map_err(|_| "audio worker lock poisoned".to_string())?
            .take();
        if let Some(mut worker) = taken {
            #[cfg(any(target_os = "windows", target_os = "macos"))]
            {
                let _ = worker.capture.stop();
            }
            if let Some(stop_tx) = worker.stop_tx.take() {
                // Signal worker to drain buffered speech via TurnDetector::drain() and exit cleanly.
                let _ = stop_tx.send(());
                let handle = worker.task;
                tauri::async_runtime::spawn(async move {
                    let _ = tokio::time::timeout(std::time::Duration::from_secs(6), handle).await;
                });
            } else {
                worker.task.abort();
            }
        }
        Ok(())
    }

    /// Panic stop: ends capture at once and drops queued audio without transcribing it.
    pub fn abort_listening(&self) -> Result<(), String> {
        let taken = self
            .audio_worker
            .lock()
            .map_err(|_| "audio worker lock poisoned".to_string())?
            .take();
        if let Some(worker) = taken {
            #[cfg(any(target_os = "windows", target_os = "macos"))]
            {
                let _ = worker.capture.stop();
            }
            worker.task.abort();
        }
        Ok(())
    }

    /// True while a voice listener runs (its worker has not ended on its own).
    pub fn is_listening(&self) -> bool {
        self.audio_worker
            .lock()
            .map(|guard| {
                guard
                    .as_ref()
                    .is_some_and(|worker| !worker.task.inner().is_finished())
            })
            .unwrap_or(false)
    }

    pub async fn run_prompt_with_stream<F>(
        &self,
        settings: &AppSettings,
        input: PromptRunInput,
        mut on_delta: F,
    ) -> Result<String, String>
    where
        F: FnMut(StreamDelta),
    {
        let using_override = input.history_override.is_some();
        let history = input
            .history_override
            .unwrap_or_else(|| self.snapshot_history());
        let req = InferenceRequest {
            request_id: input.request_id.clone(),
            system_prompt: CHAT_PROMPT.to_string(),
            history,
            user_prompt: input.prompt.clone(),
            image_jpeg: input.image_jpeg,
            ..Default::default()
        };

        let mut full_answer = String::new();
        run_with_failover(
            &self.stream_client,
            &settings.routes,
            &input.request_id,
            &req,
            |delta| {
                if delta.kind == "chunk"
                    && let Some(t) = &delta.text
                {
                    full_answer.push_str(t);
                }
                on_delta(delta);
            },
        )
        .await?;

        if !using_override && !full_answer.is_empty() {
            self.push_history_turn(input.prompt, full_answer.clone());
        }
        Ok(full_answer)
    }

    pub fn capture_screen_for_solve(
        &self,
        scale_factor: f64,
        rect: Option<CaptureRect>,
        origin_override: Option<(i32, i32)>,
        settings: &AppSettings,
        skip_if_unchanged: bool,
    ) -> Result<(CaptureSummary, String, Option<Vec<u8>>), String> {
        #[cfg(any(target_os = "windows", target_os = "macos"))]
        {
            let frame = PlatformScreenGrabber::with_scale_and_origin(scale_factor, origin_override)
                .capture_screen(rect)?;
            let hash = frame_fingerprint(&frame.rgba);

            if skip_if_unchanged
                && let Ok(guard) = self.last_watch_hash.lock()
                && guard.as_ref() == Some(&hash)
            {
                return Ok((
                    CaptureSummary {
                        skipped_unchanged: true,
                        used_ocr_fast_path: false,
                        ocr_elapsed_ms: None,
                        ocr_preview: String::new(),
                    },
                    String::new(),
                    None,
                ));
            }
            if let Ok(mut guard) = self.last_watch_hash.lock() {
                *guard = Some(hash);
            }

            analyze_captured_frame(&frame, settings, "captured screen")
        }

        #[cfg(not(any(target_os = "windows", target_os = "macos")))]
        {
            let _ = (
                scale_factor,
                rect,
                origin_override,
                settings,
                skip_if_unchanged,
            );
            Err("Screen capture implemented on Windows and macOS".to_string())
        }
    }

    /// Reads an OS-dropped image or text file and converts it into a structured AI prompt payload.
    pub fn prepare_dropped_file_for_solve(
        &self,
        path: &Path,
        settings: &AppSettings,
    ) -> Result<PreparedDropPrompt, String> {
        let file_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("dropped-file");

        match classify_dropped_file(path)? {
            DroppedFileKind::Text => {
                let text = read_dropped_text_file(path)?;
                let trimmed = text.trim();
                if trimmed.is_empty() {
                    return Err(format!("Dropped file `{file_name}` is empty"));
                }
                let snippet: String = trimmed.chars().take(120).collect();
                Ok(PreparedDropPrompt {
                    preview: format!("[File: {file_name}] {snippet}"),
                    prompt: format!(
                        "Analyze this dropped file (`{file_name}`) and provide a concise, actionable answer:\n\n{trimmed}"
                    ),
                    ocr_elapsed_ms: None,
                    image_jpeg: None,
                })
            }
            DroppedFileKind::Image => {
                let meta = std::fs::metadata(path)
                    .map_err(|e| format!("Failed inspecting dropped image `{file_name}`: {e}"))?;
                if !meta.is_file() {
                    return Err("Dropped item is not a regular file".to_string());
                }
                if meta.len() > MAX_DROPPED_IMAGE_BYTES {
                    return Err(format!(
                        "Dropped image `{file_name}` exceeds {} MB limit",
                        MAX_DROPPED_IMAGE_BYTES / (1024 * 1024)
                    ));
                }
                let bytes = std::fs::read(path)
                    .map_err(|e| format!("Failed reading dropped image `{file_name}`: {e}"))?;
                let decoded = image::load_from_memory(&bytes)
                    .map_err(|e| format!("Failed decoding dropped image `{file_name}`: {e}"))?
                    .to_rgba8();
                let frame = CapturedFrame {
                    width: decoded.width(),
                    height: decoded.height(),
                    scale_factor: 1.0,
                    rgba: decoded.into_raw(),
                };
                let (summary, prompt, image_jpeg) = analyze_captured_frame(
                    &frame,
                    settings,
                    &format!("dropped image `{file_name}`"),
                )?;
                let preview = if summary.ocr_preview.trim().is_empty() {
                    format!("[Image: {file_name}]")
                } else {
                    summary.ocr_preview
                };
                Ok(PreparedDropPrompt {
                    preview,
                    prompt,
                    ocr_elapsed_ms: summary.ocr_elapsed_ms,
                    image_jpeg,
                })
            }
        }
    }
}

fn analyze_captured_frame(
    frame: &CapturedFrame,
    settings: &AppSettings,
    source_label: &str,
) -> Result<(CaptureSummary, String, Option<Vec<u8>>), String> {
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    {
        if settings.ocr_prefer_text_fast_path {
            match PlatformOcrEngine.extract_text(frame) {
                Ok(ocr) if ocr.text.len() >= 24 => {
                    let preview = ocr.text.chars().take(120).collect::<String>();
                    let prompt = format!(
                        "Analyze this extracted {source_label} content ({} lines, {}ms local OCR) and answer it, or say what matters in it for the call:\n\n{}",
                        ocr.line_count, ocr.elapsed_ms, ocr.text
                    );
                    return Ok((
                        CaptureSummary {
                            skipped_unchanged: false,
                            used_ocr_fast_path: true,
                            ocr_elapsed_ms: Some(ocr.elapsed_ms),
                            ocr_preview: preview,
                        },
                        prompt,
                        None,
                    ));
                }
                Ok(ocr) => {
                    let jpeg = encode_frame_jpeg(frame, 1600, 84)?;
                    return Ok((
                        CaptureSummary {
                            skipped_unchanged: false,
                            used_ocr_fast_path: false,
                            ocr_elapsed_ms: Some(ocr.elapsed_ms),
                            ocr_preview: ocr.text,
                        },
                        format!(
                            "Analyze this {source_label} and answer it, or say what matters in it for the call."
                        ),
                        Some(jpeg),
                    ));
                }
                Err(err) => {
                    warn!(error = %err, "Local OCR fallback to JPEG vision");
                }
            }
        }

        let jpeg = encode_frame_jpeg(frame, 1600, 84)?;
        Ok((
            CaptureSummary {
                skipped_unchanged: false,
                used_ocr_fast_path: false,
                ocr_elapsed_ms: None,
                ocr_preview: String::new(),
            },
            format!(
                "Analyze this {source_label} and answer it, or say what matters in it for the call."
            ),
            Some(jpeg),
        ))
    }

    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let _ = (frame, settings, source_label);
        Err("Image OCR and capture encoding implemented on Windows and macOS".to_string())
    }
}

/// Returns the loaded speech engine, loading it on the first call.
fn cached_engine(cache: &EngineCache, models_dir: &Path) -> Result<Arc<dyn AsrEngine>, String> {
    let mut guard = cache
        .lock()
        .map_err(|_| "speech engine cache poisoned".to_string())?;
    if let Some(engine) = guard.as_ref() {
        return Ok(Arc::clone(engine));
    }
    let engine = load_engine(models_dir)?;
    *guard = Some(Arc::clone(&engine));
    Ok(engine)
}

/// Forwards what the streaming worker reports to the HUD.
fn emit_worker_output(
    app: &AppHandle,
    out: WorkerOutput,
    live_captions: bool,
    record: Option<&CallRecord>,
) {
    match out {
        WorkerOutput::Caption { speaker, text } => {
            auto_reply::caption(app, speaker, &text);
            if live_captions {
                let turn_seq = NEXT_TRANSCRIPT_TURN.load(Ordering::Acquire);
                let _ = app.emit(
                    "hud:transcript-line",
                    TranscriptEventPayload {
                        id: format!("live-{}-{turn_seq}", speaker_id(speaker)),
                        speaker: speaker_id(speaker),
                        text,
                        is_final: false,
                        timestamp: now_ms(),
                    },
                );
            }
        }
        WorkerOutput::TurnEnd {
            speaker,
            text,
            confidence,
        } => {
            let turn_seq = NEXT_TRANSCRIPT_TURN.fetch_add(1, Ordering::AcqRel) + 1;
            let id = format!("turn-{turn_seq}");
            let timestamp = now_ms();
            let _ = app.emit(
                "hud:transcript-line",
                TranscriptEventPayload {
                    id: id.clone(),
                    speaker: speaker_id(speaker),
                    text: text.clone(),
                    is_final: true,
                    timestamp,
                },
            );
            let _ = app.emit(
                "copilot:turn-end",
                TurnEndPayload {
                    id,
                    speaker: speaker_id(speaker),
                    text: text.clone(),
                    confidence,
                    timestamp,
                },
            );
            if let Some(record) = record {
                record.add(speaker, &text);
            }
            auto_reply::turn_end(app, speaker, &text);
        }
        WorkerOutput::Error { speaker, message } => {
            let _ = app.emit("hud:audio-error", format!("{}: {message}", speaker.label()));
        }
    }
}

fn source_error_label(source: AudioSourceKind) -> &'static str {
    match source {
        AudioSourceKind::Microphone => "Microphone audio disconnected/unavailable",
        AudioSourceKind::Loopback => "Speaker loopback audio unavailable",
    }
}

/// The speaker id sent to the HUD: "client" (speaker loopback) or "me" (microphone).
fn speaker_id(speaker: Speaker) -> &'static str {
    match speaker {
        Speaker::Client => "client",
        Speaker::Me => "me",
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_updates_keep_the_auto_watch_baseline() {
        let runtime = PipelineRuntime::new(std::env::temp_dir().join("cuecloser-test-models"));
        let seen = Some([7u8; 32]);
        *runtime.last_watch_hash.lock().unwrap() = seen;

        // An answer finished: the history changes, but the unchanged screen must stay skipped.
        runtime.push_history_turn("question".into(), "answer".into());
        runtime.set_history(runtime.snapshot_history());
        assert_eq!(*runtime.last_watch_hash.lock().unwrap(), seen);

        // A chat switch or a clear lets the current screen go to the new chat once.
        runtime.reset_watch_baseline();
        assert_eq!(*runtime.last_watch_hash.lock().unwrap(), None);
        *runtime.last_watch_hash.lock().unwrap() = seen;
        runtime.clear_history();
        assert_eq!(*runtime.last_watch_hash.lock().unwrap(), None);
        assert!(runtime.snapshot_history().is_empty());
    }

    #[test]
    fn classify_dropped_file_accepts_text_and_images_case_insensitively() {
        assert_eq!(
            classify_dropped_file(Path::new("notes.MD")).unwrap(),
            DroppedFileKind::Text
        );
        assert_eq!(
            classify_dropped_file(Path::new("accounts.csv")).unwrap(),
            DroppedFileKind::Text
        );
        assert_eq!(
            classify_dropped_file(Path::new("screenshot.PNG")).unwrap(),
            DroppedFileKind::Image
        );
        assert!(classify_dropped_file(Path::new("archive.zip")).is_err());
        assert!(classify_dropped_file(Path::new("README")).is_err());
    }

    #[test]
    fn read_dropped_text_file_reads_valid_utf8_and_rejects_images() {
        let dir = std::env::temp_dir();
        let file = dir.join("cuecloser_drag_drop_test.txt");
        std::fs::write(&file, "Acme Inc, 40 seats").expect("write test fixture");
        let loaded = read_dropped_text_file(&file).expect("read dropped text");
        assert_eq!(loaded, "Acme Inc, 40 seats");
        let _ = std::fs::remove_file(&file);

        assert!(read_dropped_text_file(Path::new("photo.png")).is_err());
    }
}
