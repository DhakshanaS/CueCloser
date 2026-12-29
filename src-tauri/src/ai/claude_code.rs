//! The Claude Code route: runs the `claude` program in print mode with the user's own sign-in,
//! so it needs no API key here. It has no tools and does not load the user's settings, so it can
//! only answer.

use crate::ai::providers::InferenceRequest;
use crate::ai::request_log::RequestLog;
use serde_json::Value;
use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;
use tokio::io::AsyncWriteExt;

/// Aliases that always name the newest model of each family.
pub const MODELS: &[&str] = &["haiku", "sonnet", "opus"];
const TIMEOUT: Duration = Duration::from_secs(90);
const SYSTEM_PROMPT: &str = "Follow the text inside the instructions tags of the message. Reply with only what it asks for.";

fn find_program() -> Option<PathBuf> {
    let names: &[&str] = if cfg!(windows) {
        &["claude.exe", "claude.cmd"]
    } else {
        &["claude"]
    };
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|path| std::env::split_paths(&path).collect())
        .unwrap_or_default();
    // The installer's folder, which may be missing from the PATH of a program that was already
    // running.
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" });
    if let Some(home) = home {
        dirs.push(PathBuf::from(home).join(".local").join("bin"));
    }
    names
        .iter()
        .flat_map(|name| dirs.iter().map(move |dir| dir.join(name)))
        .find(|path| path.is_file())
}

fn command() -> Result<tokio::process::Command, String> {
    let program = find_program().ok_or(
        "Claude Code is not installed on this PC. Install it, run `claude` once to sign in, then test again.",
    )?;
    let mut command = tokio::process::Command::new(program);
    command
        // A folder without project files. Dropping the request ends the program.
        .current_dir(std::env::temp_dir())
        .kill_on_drop(true)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    Ok(command)
}

pub async fn version() -> Result<String, String> {
    let output = tokio::time::timeout(TIMEOUT, command()?.arg("--version").output())
        .await
        .map_err(|_| "Claude Code did not answer".to_string())?
        .map_err(|e| format!("Claude Code did not start: {e}"))?;
    let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if output.status.success() && !text.is_empty() {
        Ok(format!("Found {text}"))
    } else {
        Err("Claude Code did not report its version".to_string())
    }
}

/// Everything goes in through stdin: a knowledge base is too long for a Windows command line.
fn message_for(req: &InferenceRequest) -> String {
    let mut out = format!("<instructions>\n{}\n</instructions>\n\n", req.system_prompt);
    for msg in &req.history {
        let who = if msg.role == "assistant" {
            "Assistant"
        } else {
            "User"
        };
        out.push_str(&format!("{who}: {}\n\n", msg.text));
    }
    out.push_str(&req.user_prompt);
    out
}

pub async fn ask(
    model: &str,
    req: &InferenceRequest,
    log: &mut RequestLog,
) -> Result<String, String> {
    if req.image_jpeg.is_some() {
        log.note_error("no_image_support");
        return Err("The Claude Code route can't read screenshots. Use another route.".to_string());
    }
    // An option here would change how the program runs.
    if model.starts_with('-') || model.trim().is_empty() {
        return Err("Pick a Claude Code model, such as haiku".to_string());
    }
    let mut child = command()?
        .args(["--print", "--output-format", "json", "--model", model])
        .args(["--effort", "low", "--tools", "", "--safe-mode"])
        .args(["--no-session-persistence", "--system-prompt", SYSTEM_PROMPT])
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|e| {
            log.note_error("not_started");
            format!("Claude Code did not start: {e}")
        })?;
    let mut stdin = child.stdin.take().ok_or("Claude Code has no input")?;
    let message = message_for(req);
    let run = async move {
        // If the program ends early, its output says why, so a failed write is not the error.
        let _ = stdin.write_all(message.as_bytes()).await;
        drop(stdin);
        child.wait_with_output().await
    };
    let output = tokio::time::timeout(TIMEOUT, run)
        .await
        .map_err(|_| {
            log.note_error("timeout");
            format!("Claude Code gave no reply within {} s", TIMEOUT.as_secs())
        })?
        .map_err(|e| format!("Claude Code stopped: {e}"))?;
    read_reply(&String::from_utf8_lossy(&output.stdout), log).unwrap_or_else(|| {
        log.note_error("no_reply");
        let stderr = String::from_utf8_lossy(&output.stderr);
        let snippet: String = stderr.trim().chars().take(180).collect();
        Err(format!("Claude Code failed: {snippet}"))
    })
}

/// Reads the JSON result. `None` when the output is not one.
fn read_reply(stdout: &str, log: &mut RequestLog) -> Option<Result<String, String>> {
    let value: Value = serde_json::from_str(stdout.trim()).ok()?;
    if let Some(id) = value.get("session_id").and_then(Value::as_str) {
        log.set_provider_request_id(id);
    }
    if let Some(status) = value.get("api_error_status").and_then(Value::as_u64) {
        log.set_status(status as u16);
    }
    let text = value
        .get("result")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let failed = value
        .get("is_error")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    Some(if failed || text.trim().is_empty() {
        log.note_error("claude_code_error");
        let snippet: String = text.chars().take(180).collect();
        Err(format!(
            "Claude Code error: {}",
            if snippet.is_empty() {
                "no answer text"
            } else {
                &snippet
            }
        ))
    } else {
        Ok(text.to_string())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::providers::ChatMessage;

    fn log() -> RequestLog {
        RequestLog::start("test", "claude_code", "haiku", None)
    }

    #[test]
    fn reads_the_answer_and_the_error_of_a_result() {
        let ok = r#"{"type":"result","is_error":false,"result":"OK","session_id":"s-1","api_error_status":null}"#;
        assert_eq!(read_reply(ok, &mut log()), Some(Ok("OK".to_string())));
        let failed =
            r#"{"type":"result","is_error":true,"result":"Please run /login","session_id":"s-1"}"#;
        let err = read_reply(failed, &mut log()).unwrap().unwrap_err();
        assert!(err.contains("/login"), "{err}");
        assert_eq!(read_reply("not json", &mut log()), None);
    }

    #[test]
    fn the_message_holds_instructions_history_and_question() {
        let text = message_for(&InferenceRequest {
            system_prompt: "Be brief.".into(),
            history: vec![ChatMessage {
                role: "assistant".into(),
                text: "Earlier answer".into(),
            }],
            user_prompt: "Next question".into(),
            ..Default::default()
        });
        assert!(text.starts_with("<instructions>\nBe brief."));
        assert!(text.contains("Assistant: Earlier answer"));
        assert!(text.ends_with("Next question"));
    }

    #[tokio::test]
    async fn an_option_is_not_a_model() {
        let req = InferenceRequest::default();
        assert!(
            ask("--dangerously-skip-permissions", &req, &mut log())
                .await
                .is_err()
        );
    }
}
