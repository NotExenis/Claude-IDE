//! Claude Code CLI helpers. Each account is an isolated `CLAUDE_CONFIG_DIR`.
//! We only launch the CLI; credential files are never read.
use crate::backend::{AgentBackend, Run};
use crate::event::{AgentEvent, FileChange, Hunk, RunRequest, Usage};
use crate::process::spawn_cli;
use serde_json::Value;
use std::path::Path;
use tokio::process::Command;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("could not run `claude`: {0}")]
    Spawn(#[from] std::io::Error),
    #[error("login did not complete")]
    LoginFailed,
}

/// Runs `claude auth login` for the account dir. Opens the browser; resolves
/// when the CLI exits.
pub async fn login(dir: &Path) -> Result<(), Error> {
    std::fs::create_dir_all(dir)?;
    let mut cmd = Command::new(crate::exe::program("claude"));
    cmd.args(["auth", "login"])
        .env("CLAUDE_CONFIG_DIR", dir)
        .kill_on_drop(true);
    let status = crate::exe::quiet(&mut cmd).status().await?;
    if status.success() {
        Ok(())
    } else {
        Err(Error::LoginFailed)
    }
}

/// Whether the account dir currently holds a signed-in session.
pub async fn is_logged_in(dir: &Path) -> Result<bool, Error> {
    let mut cmd = Command::new(crate::exe::program("claude"));
    cmd.args(["auth", "status", "--json"])
        .env("CLAUDE_CONFIG_DIR", dir);
    let out = crate::exe::quiet(&mut cmd).output().await?;
    Ok(parse_logged_in(&String::from_utf8_lossy(&out.stdout)))
}

fn parse_logged_in(json: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(json)
        .ok()
        .and_then(|v| v["loggedIn"].as_bool())
        .unwrap_or(false)
}

/// Account usage exactly as the CLI's own `/usage` command reports it (the same numbers the
/// vendor shows for the account). Percentages are 0 to 100.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct UsageReport {
    /// The current session (5-hour) window.
    pub session_percent: Option<f64>,
    /// The current week, all models.
    pub week_percent: Option<f64>,
    /// When each window resets, as the CLI prints it (a local-time sentence, not parsed).
    pub session_resets: Option<String>,
    pub week_resets: Option<String>,
}

/// Reads the text `claude -p /usage` prints. Unknown lines are ignored.
pub fn parse_usage_text(text: &str) -> UsageReport {
    let mut r = UsageReport::default();
    for line in text.lines() {
        let line = line.trim();
        let slot = if line.starts_with("Current session:") {
            (&mut r.session_percent, &mut r.session_resets)
        } else if line.starts_with("Current week (all models):") {
            (&mut r.week_percent, &mut r.week_resets)
        } else {
            continue;
        };
        let rest = line.split_once(':').map_or("", |(_, v)| v);
        *slot.0 = rest
            .split("% used")
            .next()
            .and_then(|n| n.trim().parse::<f64>().ok())
            .filter(|n| (0.0..=100.0).contains(n));
        *slot.1 = rest
            .split_once("resets ")
            .map(|(_, t)| t.trim().to_string())
            .filter(|t| !t.is_empty());
    }
    r
}

/// Asks the CLI for the account's current usage (`claude -p /usage`; costs no tokens).
pub async fn fetch_usage(dir: &Path) -> Result<UsageReport, Error> {
    let mut cmd = Command::new(crate::exe::program("claude"));
    cmd.args(["-p", "/usage", "--output-format", "text"])
        .env("CLAUDE_CONFIG_DIR", dir)
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true);
    let out = tokio::time::timeout(
        std::time::Duration::from_secs(30),
        crate::exe::quiet(&mut cmd).output(),
    )
    .await
    .map_err(|_| Error::Spawn(std::io::Error::other("timed out")))??;
    let report = parse_usage_text(&String::from_utf8_lossy(&out.stdout));
    if report.session_percent.is_none() && report.week_percent.is_none() {
        return Err(Error::Spawn(std::io::Error::other(
            "the CLI did not report usage (is the account signed in?)",
        )));
    }
    Ok(report)
}

/// One plain question and answer: no tools, no saved session, run outside any project so
/// nothing but `prompt` is sent. Used for small helpers such as writing a commit message.
pub async fn complete(dir: &Path, prompt: String) -> Result<String, Error> {
    use tokio::io::AsyncWriteExt;
    let mut cmd = Command::new(crate::exe::program("claude"));
    cmd.args([
        "-p",
        "--output-format",
        "text",
        "--no-session-persistence",
        "--tools",
        "",
    ])
    .env("CLAUDE_CONFIG_DIR", dir)
    .current_dir(std::env::temp_dir())
    .stdin(std::process::Stdio::piped())
    .stdout(std::process::Stdio::piped())
    .stderr(std::process::Stdio::piped())
    .kill_on_drop(true);
    let mut child = crate::exe::quiet(&mut cmd).spawn()?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(prompt.as_bytes()).await?;
    }
    let out = tokio::time::timeout(
        std::time::Duration::from_secs(120),
        child.wait_with_output(),
    )
    .await
    .map_err(|_| Error::Spawn(std::io::Error::other("timed out")))??;
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if out.status.success() && !text.is_empty() {
        Ok(text)
    } else {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        Err(Error::Spawn(std::io::Error::other(if err.is_empty() {
            "the assistant gave no answer".to_string()
        } else {
            err
        })))
    }
}

/// Runs prompts through `claude -p` with stream-json output.
pub struct ClaudeBackend;

impl AgentBackend for ClaudeBackend {
    fn start(&self, req: RunRequest) -> std::io::Result<Run> {
        let mut cmd = Command::new(crate::exe::program("claude"));
        cmd.args([
            "-p",
            "--output-format",
            "stream-json",
            "--include-partial-messages",
            "--verbose",
        ]);
        if req.allow_edits {
            cmd.args(["--permission-mode", "acceptEdits"]);
        }
        if let Some(id) = &req.resume {
            cmd.args(["--resume", id]);
        }
        if !req.instructions.trim().is_empty() {
            // `=` form: text that starts with a dash is still taken as the value.
            cmd.arg(format!(
                "--append-system-prompt={}",
                req.instructions.trim()
            ));
        }
        if !req.allow_removals {
            // Removals are always asked about, even when every other command is allowed.
            cmd.arg("--disallowedTools")
                .args(crate::permissions::removal_rules());
        }
        if let Some(path) = &req.mcp_config {
            // `=` form: the flag is variadic and must not swallow what follows.
            let mut arg = std::ffi::OsString::from("--mcp-config=");
            arg.push(path);
            cmd.arg(arg);
        }
        let allowed: Vec<&String> = req
            .allowed_tools
            .iter()
            .filter(|t| req.allow_removals || !crate::permissions::is_removal_rule(t))
            .collect();
        if !allowed.is_empty() {
            // Variadic flag: keep it last so nothing else is read as a tool.
            cmd.arg("--allowedTools").args(allowed);
        }
        if let Some(cwd) = &req.cwd {
            cmd.current_dir(cwd);
        }
        cmd.env("CLAUDE_CONFIG_DIR", &req.config_dir);
        spawn_cli(cmd, "claude", req.prompt, parse_line)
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
        Some("stream_event") => {
            let e = &v["event"];
            if e["type"] == "content_block_delta" && e["delta"]["type"] == "text_delta" {
                str_of(&e["delta"]["text"])
                    .filter(|t| !t.is_empty())
                    .map(AgentEvent::TextDelta)
                    .into_iter()
                    .collect()
            } else {
                vec![]
            }
        }
        Some("rate_limit_event") => {
            let info = &v["rate_limit_info"];
            let win = |k: &str| info["unifiedWindows"][k]["utilization"].as_f64();
            let resets = |k: &str| info["unifiedWindows"][k]["resetsAt"].as_i64();
            vec![AgentEvent::Usage(Usage {
                five_hour: win("five_hour"),
                seven_day: win("seven_day"),
                five_hour_resets_at: resets("five_hour"),
                seven_day_resets_at: resets("seven_day"),
                status: str_of(&info["status"]).unwrap_or_default(),
            })]
        }
        Some("assistant") => v["message"]["content"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|b| b["type"] == "tool_use")
            .filter_map(|b| {
                let name = str_of(&b["name"])?;
                Some(AgentEvent::ToolUse {
                    id: str_of(&b["id"])?,
                    summary: tool_summary(&name, &b["input"]),
                    name,
                })
            })
            .collect(),
        Some("user") => {
            let change = file_change(&v["tool_use_result"]);
            let mut results: Vec<AgentEvent> = v["message"]["content"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|b| b["type"] == "tool_result")
                .filter_map(|b| {
                    Some(AgentEvent::ToolResult {
                        id: str_of(&b["tool_use_id"])?,
                        is_error: b["is_error"].as_bool().unwrap_or(false),
                        change: None,
                    })
                })
                .collect();
            // A result's structured payload belongs to the (single) tool it answers.
            if let (Some(AgentEvent::ToolResult { change: slot, .. }), Some(c)) =
                (results.first_mut(), change)
            {
                *slot = Some(c);
            }
            results
        }
        Some("result") => {
            let mut out = Vec::new();
            let denied = crate::permissions::parse_denials(&v);
            if !denied.is_empty() {
                out.push(AgentEvent::Denied(denied));
            }
            out.push(AgentEvent::Done {
                text: str_of(&v["result"]).unwrap_or_default(),
                is_error: v["is_error"].as_bool().unwrap_or(false),
                session_id: str_of(&v["session_id"]),
                cost_usd: v["total_cost_usd"].as_f64(),
            });
            out
        }
        _ => vec![],
    }
}

/// One short line describing a tool call, for the chat's tool cards.
fn tool_summary(name: &str, input: &Value) -> String {
    let field = |k: &str| input[k].as_str().map(str::to_owned);
    let detail = match name {
        "Read" | "Edit" | "Write" | "MultiEdit" | "NotebookEdit" => field("file_path"),
        "Bash" => field("command"),
        "Grep" | "Glob" => field("pattern"),
        "WebFetch" => field("url"),
        "WebSearch" => field("query"),
        _ => None,
    };
    match detail {
        Some(d) => {
            let d: String = d.split_whitespace().collect::<Vec<_>>().join(" ");
            let short: String = d.chars().take(120).collect();
            format!("{name} {short}")
        }
        None => name.to_string(),
    }
}

/// Extracts a file change from a tool result's structured payload (Edit/Write).
fn file_change(r: &Value) -> Option<FileChange> {
    let path = r["filePath"].as_str()?;
    let original = r["originalFile"].as_str().map(str::to_owned);
    let mut diff: Vec<String> = r["structuredPatch"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|h| h["lines"].as_array().into_iter().flatten())
        .filter_map(|l| l.as_str().map(str::to_owned))
        .collect();
    if diff.is_empty() && original.is_none() {
        // A newly created file has no patch: show its content as all additions.
        diff = r["content"]
            .as_str()
            .unwrap_or("")
            .lines()
            .map(|l| format!("+{l}"))
            .collect();
    }
    let mut hunks: Vec<Hunk> = r["structuredPatch"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|h| Hunk {
            lines: h["lines"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|l| l.as_str().map(str::to_owned))
                .collect(),
        })
        .filter(|h| !h.lines.is_empty())
        .collect();
    if hunks.is_empty() && original.is_none() && !diff.is_empty() {
        hunks.push(Hunk {
            lines: diff.clone(),
        });
    }
    Some(FileChange {
        path: path.into(),
        original,
        diff,
        hunks,
    })
}

#[cfg(test)]
mod tests {
    use super::{parse_line, parse_logged_in, parse_usage_text, UsageReport};
    use crate::event::AgentEvent;

    #[test]
    fn parses_recorded_fixture() {
        let raw = include_str!("../tests/fixtures/claude_basic.jsonl");
        let events: Vec<_> = raw.lines().flat_map(parse_line).collect();
        assert!(matches!(events.first(), Some(AgentEvent::Started { .. })));
        let text: String = events
            .iter()
            .filter_map(|e| match e {
                AgentEvent::TextDelta(t) => Some(t.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(text, "Hello there, friend!");
        assert!(events
            .iter()
            .any(|e| matches!(e, AgentEvent::Usage(u) if u.five_hour.is_some())));
        match events.last() {
            Some(AgentEvent::Done { text, is_error, .. }) => {
                assert_eq!(text, "Hello there, friend!");
                assert!(!is_error);
            }
            other => panic!("expected Done, got {other:?}"),
        }
    }

    #[test]
    fn parses_tool_events_and_file_changes() {
        let raw = include_str!("../tests/fixtures/claude_tools.jsonl");
        let events: Vec<_> = raw.lines().flat_map(parse_line).collect();
        let uses: Vec<_> = events
            .iter()
            .filter_map(|e| match e {
                AgentEvent::ToolUse { name, summary, .. } => {
                    Some((name.as_str(), summary.as_str()))
                }
                _ => None,
            })
            .collect();
        assert_eq!(uses.len(), 3);
        assert_eq!(uses[0], ("Read", "Read /work/a.txt"));
        let changes: Vec<_> = events
            .iter()
            .filter_map(|e| match e {
                AgentEvent::ToolResult {
                    change: Some(c), ..
                } => Some(c),
                _ => None,
            })
            .collect();
        assert_eq!(changes.len(), 2, "Read has no change; Edit and Write do");
        let edit = changes[0];
        assert_eq!(edit.original.as_deref(), Some("hello world\n"));
        assert!(edit.diff.iter().any(|l| l == "-hello world"));
        assert!(edit.diff.iter().any(|l| l == "+hello rust"));
        let write = changes[1];
        assert_eq!(write.original, None, "created file has no original");
        assert_eq!(write.diff, vec!["+new".to_string()]);
    }

    #[test]
    fn tool_summaries_are_short_single_lines() {
        let line = r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"t1","name":"Bash","input":{"command":"echo a\n   echo b"}}]}}"#;
        match &parse_line(line)[0] {
            AgentEvent::ToolUse { summary, .. } => assert_eq!(summary, "Bash echo a echo b"),
            e => panic!("{e:?}"),
        }
    }

    #[test]
    fn ignores_garbage_and_unknown() {
        assert!(parse_line("not json").is_empty());
        assert!(parse_line(r#"{"type":"something_new","x":1}"#).is_empty());
        assert!(parse_line(r#"{"type":"stream_event","event":{"type":"weird"}}"#).is_empty());
    }

    #[test]
    fn parses_the_usage_command_output() {
        let text = "You are currently using your subscription to power your Claude Code usage\n\nCurrent session: 21% used · resets Dec 16, 4:50pm (Europe/Amsterdam)\nCurrent week (all models): 36% used · resets Dec 18, 9pm (Europe/Amsterdam)\n\nWhat's contributing to your usage?\n  88%  Start fresh\n";
        let r = parse_usage_text(text);
        assert_eq!(r.session_percent, Some(21.0));
        assert_eq!(r.week_percent, Some(36.0));
        assert_eq!(
            r.session_resets.as_deref(),
            Some("Dec 16, 4:50pm (Europe/Amsterdam)")
        );
        assert_eq!(
            r.week_resets.as_deref(),
            Some("Dec 18, 9pm (Europe/Amsterdam)")
        );
        assert_eq!(parse_usage_text("nothing useful"), UsageReport::default());
        assert_eq!(
            parse_usage_text("Current session: 140% used").session_percent,
            None
        );
    }

    #[test]
    fn parses_status() {
        assert!(parse_logged_in(r#"{"loggedIn": true}"#));
        assert!(!parse_logged_in(r#"{"loggedIn": false}"#));
        assert!(!parse_logged_in("garbage"));
    }
}
