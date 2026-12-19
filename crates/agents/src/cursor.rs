//! Cursor Agent CLI adapter (`cursor-agent -p --output-format stream-json`).
//!
//! Auth caveat (verified): the CLI keeps its login in the system keyring, not
//! in the config dir. `CURSOR_CONFIG_DIR` only isolates settings, so every
//! Cursor account on this machine shares one login. We never read credentials.
use crate::backend::{AgentBackend, Run};
use crate::event::{AgentEvent, FileChange, RunRequest};
use crate::process::spawn_cli;
use serde_json::Value;
use std::path::{Path, PathBuf};
use tokio::process::Command;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("could not run `cursor-agent`: {0}")]
    Spawn(#[from] std::io::Error),
    #[error("login did not complete")]
    LoginFailed,
}

/// The CLI binary: `cursor-agent` from `PATH` or the installer's default folder.
fn program() -> PathBuf {
    crate::exe::program("cursor-agent")
}

/// Whether Cursor's CLI exists for this operating system (its installer supports Linux
/// and macOS only).
pub fn supported() -> bool {
    !cfg!(windows)
}

/// Whether the Cursor CLI is installed.
pub fn is_installed() -> bool {
    supported() && crate::exe::find_program("cursor-agent").is_some()
}

/// Runs `cursor-agent login` (opens the browser); resolves when the CLI exits.
pub async fn login(dir: &Path) -> Result<(), Error> {
    std::fs::create_dir_all(dir)?;
    let status = Command::new(program())
        .arg("login")
        .env("CURSOR_CONFIG_DIR", dir)
        .kill_on_drop(true)
        .status()
        .await?;
    if status.success() {
        Ok(())
    } else {
        Err(Error::LoginFailed)
    }
}

/// Whether the CLI is currently signed in (a machine-wide state, see module docs).
pub async fn is_logged_in(dir: &Path) -> Result<bool, Error> {
    let out = Command::new(program())
        .arg("status")
        .env("CURSOR_CONFIG_DIR", dir)
        .env("NO_COLOR", "1")
        .output()
        .await?;
    Ok(parse_logged_in(&String::from_utf8_lossy(&out.stdout)))
}

fn parse_logged_in(text: &str) -> bool {
    let t = text.to_lowercase();
    t.contains("logged in") && !t.contains("not logged in")
}

/// A model the signed-in account can use.
#[derive(Debug, Clone, PartialEq)]
pub struct Model {
    pub id: String,
    pub label: String,
}

/// Lists the models available to the signed-in account (`cursor-agent --list-models`).
pub async fn list_models() -> Result<Vec<Model>, Error> {
    let out = Command::new(program())
        .arg("--list-models")
        .env("NO_COLOR", "1")
        .output()
        .await?;
    Ok(parse_models(&String::from_utf8_lossy(&out.stdout)))
}

/// Parses `id - Label` lines; headers and anything else are skipped.
fn parse_models(text: &str) -> Vec<Model> {
    text.lines()
        .filter_map(|l| {
            let l: String = l
                .chars()
                .filter(|c| !c.is_control() && *c != '\u{200b}')
                .collect();
            let (id, label) = l.trim().split_once(" - ")?;
            let id = id.trim();
            if id.is_empty() || id.contains(' ') {
                return None;
            }
            let label = label
                .trim()
                .trim_end_matches("(current, default)")
                .trim_end_matches("(default)")
                .trim_end_matches("(current)")
                .trim();
            Some(Model {
                id: id.to_string(),
                label: label.to_string(),
            })
        })
        .collect()
}

/// Runs prompts through `cursor-agent -p` with stream-json output.
pub struct CursorBackend;

impl AgentBackend for CursorBackend {
    fn start(&self, req: RunRequest) -> std::io::Result<Run> {
        let mut cmd = Command::new(program());
        cmd.args([
            "-p",
            "--output-format",
            "stream-json",
            "--stream-partial-output",
            "--trust",
        ]);
        if !req.allow_edits {
            // Read-only Q&A mode; with edits allowed the default mode applies
            // (file edits run, shell commands are rejected without --force).
            cmd.args(["--mode", "ask"]);
        }
        if req.allow_edits && req.allow_shell {
            cmd.arg("--force");
        }
        if let Some(model) = &req.model {
            cmd.args(["--model", model]);
        }
        if let Some(id) = &req.resume {
            cmd.args(["--resume", id]);
        }
        if let Some(cwd) = &req.cwd {
            cmd.current_dir(cwd);
        }
        cmd.env("CURSOR_CONFIG_DIR", &req.config_dir);
        let prompt = if req.resume.is_none() && !req.instructions.trim().is_empty() {
            format!(
                "Standing instructions:\n{}\n\n{}",
                req.instructions.trim(),
                req.prompt
            )
        } else {
            req.prompt
        };
        spawn_cli(cmd, "cursor-agent", prompt, parse_line)
    }
}

/// Parses one stream-json line into zero or more events. Unknown or malformed
/// lines are ignored: the CLI output format is not a stable contract.
pub fn parse_line(line: &str) -> Vec<AgentEvent> {
    let Ok(v) = serde_json::from_str::<Value>(line) else {
        return vec![];
    };
    let str_of = |x: &Value| x.as_str().map(str::to_owned);
    match v["type"].as_str() {
        Some("system") if v["subtype"] == "init" => str_of(&v["session_id"])
            .map(|session_id| AgentEvent::Started { session_id })
            .into_iter()
            .collect(),
        // Streamed deltas have `timestamp_ms` and no `model_call_id`. Snapshots
        // (per text segment, with `model_call_id`; and the closing one, without
        // `timestamp_ms`) repeat text already streamed.
        Some("assistant") if !v["timestamp_ms"].is_null() && v["model_call_id"].is_null() => v
            ["message"]["content"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|b| b["type"] == "text")
            .filter_map(|b| str_of(&b["text"]))
            .filter(|t| !t.is_empty())
            .map(AgentEvent::TextDelta)
            .collect(),
        Some("tool_call") => parse_tool_call(&v),
        Some("result") => vec![AgentEvent::Done {
            text: str_of(&v["result"]).unwrap_or_default(),
            is_error: v["is_error"].as_bool().unwrap_or(false),
            session_id: str_of(&v["session_id"]),
            cost_usd: None,
        }],
        _ => vec![],
    }
}

fn parse_tool_call(v: &Value) -> Vec<AgentEvent> {
    let Some(id) = v["call_id"].as_str().map(str::to_owned) else {
        return vec![];
    };
    // The payload is `{ "<kind>ToolCall": { args, result } }`.
    let Some((key, body)) = v["tool_call"]
        .as_object()
        .and_then(|o| o.iter().find(|(k, _)| k.ends_with("ToolCall")))
    else {
        return vec![];
    };
    let kind = key.trim_end_matches("ToolCall");
    match v["subtype"].as_str() {
        Some("started") => vec![AgentEvent::ToolUse {
            id,
            name: tool_name(kind),
            summary: tool_summary(kind, &body["args"]),
        }],
        Some("completed") => {
            let ok = body["result"].get("success").is_some();
            let change = if kind == "edit" && ok {
                file_change(&body["result"]["success"])
            } else {
                None
            };
            vec![AgentEvent::ToolResult {
                id,
                is_error: !ok,
                change,
            }]
        }
        _ => vec![],
    }
}

/// `"readToolCall"` kind `read` -> `Read`; `glob`-style kinds likewise.
fn tool_name(kind: &str) -> String {
    let mut c = kind.chars();
    match c.next() {
        Some(f) => f.to_uppercase().chain(c).collect(),
        None => "Tool".to_string(),
    }
}

/// One short line describing a tool call, for the chat's tool cards.
fn tool_summary(kind: &str, args: &Value) -> String {
    let name = tool_name(kind);
    let field = |k: &str| args[k].as_str().map(str::to_owned);
    let detail = field("path")
        .or_else(|| field("command"))
        .or_else(|| field("pattern"))
        .or_else(|| field("globPattern"))
        .or_else(|| field("query"))
        .or_else(|| field("url"));
    match detail {
        Some(d) => {
            let d: String = d.split_whitespace().collect::<Vec<_>>().join(" ");
            let short: String = d.chars().take(120).collect();
            format!("{name} {short}")
        }
        None => name,
    }
}

/// Builds a file change from a successful edit result.
fn file_change(r: &Value) -> Option<FileChange> {
    let path = r["path"].as_str()?;
    let original = r["beforeFullFileContent"].as_str().map(str::to_owned);
    let diff_text = r["diffString"].as_str().unwrap_or("");
    // A new file's diff is against /dev/null; a missing "before" alone proves nothing.
    let created = original.is_none() && diff_text.lines().any(|l| l == "--- /dev/null");
    let mut diff = diff_lines(diff_text);
    if diff.is_empty() {
        // No hunks (e.g. a created file with no patch): show the content as additions.
        diff = r["afterFullFileContent"]
            .as_str()
            .unwrap_or("")
            .lines()
            .map(|l| format!("+{l}"))
            .collect();
    }
    let hunks = hunks_of(r["diffString"].as_str().unwrap_or(""));
    Some(FileChange {
        path: path.into(),
        original,
        created,
        diff,
        hunks,
    })
}

/// Splits a unified diff at its `@@` headers into hunks.
fn hunks_of(diff: &str) -> Vec<crate::event::Hunk> {
    let mut hunks: Vec<crate::event::Hunk> = Vec::new();
    for l in diff.lines().skip_while(|l| !l.starts_with("@@")) {
        if l.starts_with("@@") {
            hunks.push(crate::event::Hunk { lines: Vec::new() });
        } else if !l.starts_with('\\') {
            if let Some(h) = hunks.last_mut() {
                h.lines.push(l.to_owned());
            }
        }
    }
    hunks.retain(|h| !h.lines.is_empty());
    hunks
}

/// Keeps the hunk lines of a unified diff, dropping the file and `@@` headers.
fn diff_lines(diff: &str) -> Vec<String> {
    diff.lines()
        .skip_while(|l| !l.starts_with("@@"))
        .filter(|l| !l.starts_with("@@") && !l.starts_with('\\'))
        .map(str::to_owned)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{diff_lines, parse_line, parse_logged_in, parse_models};
    use crate::event::AgentEvent;

    fn events(raw: &str) -> Vec<AgentEvent> {
        raw.lines().flat_map(parse_line).collect()
    }

    fn text(events: &[AgentEvent]) -> String {
        events
            .iter()
            .filter_map(|e| match e {
                AgentEvent::TextDelta(t) => Some(t.as_str()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn parses_basic_run_without_duplicating_text() {
        let ev = events(include_str!("../tests/fixtures/cursor_basic.jsonl"));
        assert!(matches!(ev.first(), Some(AgentEvent::Started { .. })));
        assert_eq!(text(&ev), "Hello there, nice to meet.");
        match ev.last() {
            Some(AgentEvent::Done { text, is_error, .. }) => {
                assert_eq!(text, "Hello there, nice to meet.");
                assert!(!is_error);
            }
            other => panic!("expected Done, got {other:?}"),
        }
    }

    #[test]
    fn parses_tools_and_file_changes() {
        let ev = events(include_str!("../tests/fixtures/cursor_tools.jsonl"));
        let uses: Vec<_> = ev
            .iter()
            .filter_map(|e| match e {
                AgentEvent::ToolUse { name, summary, .. } => {
                    Some((name.as_str(), summary.as_str()))
                }
                _ => None,
            })
            .collect();
        assert_eq!(uses[0], ("Read", "Read /work/a.txt"));
        assert_eq!(uses.len(), 3);
        let changes: Vec<_> = ev
            .iter()
            .filter_map(|e| match e {
                AgentEvent::ToolResult {
                    change: Some(c), ..
                } => Some(c),
                _ => None,
            })
            .collect();
        assert_eq!(changes.len(), 2);
        assert_eq!(changes[0].original.as_deref(), Some("hello\n"));
        assert_eq!(changes[0].diff, vec!["-hello", "+hello world"]);
        assert!(!changes[0].created);
        assert_eq!(changes[1].original, None, "created file has no original");
        assert!(changes[1].created);
        assert_eq!(changes[1].diff, vec!["+second"]);
        // The streamed text equals the final result text.
        match ev.last() {
            Some(AgentEvent::Done { text: t, .. }) => assert_eq!(&text(&ev), t),
            other => panic!("expected Done, got {other:?}"),
        }
    }

    #[test]
    fn rejected_shell_call_is_an_error_result() {
        let ev = events(include_str!("../tests/fixtures/cursor_noforce.jsonl"));
        assert!(ev.iter().any(|e| matches!(
            e,
            AgentEvent::ToolResult {
                is_error: true,
                change: None,
                ..
            }
        )));
    }

    #[test]
    fn diff_lines_drop_headers_and_keep_dashes_in_content() {
        let d = "--- a//x\n+++ b//x\n@@ -1,2 +1,2 @@\n a\n--- note\n+b";
        assert_eq!(diff_lines(d), vec![" a", "--- note", "+b"]);
    }

    #[test]
    fn ignores_garbage_and_unknown() {
        assert!(parse_line("not json").is_empty());
        assert!(parse_line(r#"{"type":"something_new"}"#).is_empty());
        assert!(parse_line(r#"{"type":"tool_call","subtype":"started"}"#).is_empty());
        assert!(parse_line(r#"{"type":"thinking","subtype":"delta","text":"x"}"#).is_empty());
    }

    #[test]
    fn parses_model_list() {
        let m = parse_models(
            "Available models\n\nauto - Auto (current, default)\ngrok-4.7-low-fast - Grok 4.7 Low Fast\u{200b}\u{200b}\nTip: use --model\n",
        );
        assert_eq!(m.len(), 2);
        assert_eq!((m[0].id.as_str(), m[0].label.as_str()), ("auto", "Auto"));
        assert_eq!(m[1].label, "Grok 4.7 Low Fast");
    }

    #[test]
    fn parses_status() {
        assert!(parse_logged_in("✓ Logged in as a@b.c"));
        assert!(!parse_logged_in("Not logged in"));
        assert!(!parse_logged_in(""));
    }
}
