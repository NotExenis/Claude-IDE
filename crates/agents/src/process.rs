//! Shared plumbing for CLI adapters: spawn, feed the prompt over stdin, parse
//! stdout line by line into events.
use crate::backend::Run;
use crate::event::AgentEvent;
use std::process::Stdio;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;
use tokio::sync::mpsc;

/// Starts `cmd` (already configured with args, env and cwd) and streams the
/// events `parse` extracts from each stdout line. `name` is used in error text.
/// `parse` may keep state between lines (it is called in order, on one task).
pub(crate) fn spawn_cli(
    mut cmd: Command,
    name: &'static str,
    prompt: String,
    mut parse: impl FnMut(&str) -> Vec<AgentEvent> + Send + 'static,
) -> std::io::Result<Run> {
    crate::exe::quiet(&mut cmd);
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()?;

    let mut stdin = child.stdin.take();
    let stdout = child.stdout.take();
    let mut stderr = child.stderr.take();
    let (tx, rx) = mpsc::channel(256);

    let task = tokio::spawn(async move {
        // Prompt goes over stdin so long transcripts never hit argv limits.
        if let Some(mut stdin) = stdin.take() {
            if stdin.write_all(prompt.as_bytes()).await.is_err() {
                let _ = tx
                    .send(AgentEvent::Error("could not send prompt".into()))
                    .await;
                return;
            }
        }
        let mut finished = false;
        if let Some(stdout) = stdout {
            let mut lines = BufReader::new(stdout).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                for ev in parse(&line) {
                    finished |= matches!(ev, AgentEvent::Done { .. } | AgentEvent::Error(_));
                    if tx.send(ev).await.is_err() {
                        return;
                    }
                }
            }
        }
        let status = child.wait().await;
        if !finished {
            let mut err = String::new();
            if let Some(e) = stderr.as_mut() {
                let _ = e.read_to_string(&mut err).await;
            }
            let err = err.trim();
            let msg = if err.is_empty() {
                format!("{name} exited without a result ({status:?})")
            } else {
                err.to_string()
            };
            let _ = tx.send(AgentEvent::Error(msg)).await;
        }
    });
    Ok(Run::new(rx, task))
}
