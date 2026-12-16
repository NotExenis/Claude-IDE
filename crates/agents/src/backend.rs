use crate::event::{AgentEvent, RunRequest};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

/// A running turn. Dropping it cancels the run and kills the CLI process.
pub struct Run {
    rx: mpsc::Receiver<AgentEvent>,
    task: JoinHandle<()>,
}

impl Run {
    pub(crate) fn new(rx: mpsc::Receiver<AgentEvent>, task: JoinHandle<()>) -> Self {
        Self { rx, task }
    }

    /// Next event, or `None` once the run has ended.
    pub async fn recv(&mut self) -> Option<AgentEvent> {
        self.rx.recv().await
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// A provider adapter. A run always ends with `Done` or `Error` unless cancelled.
/// Must be called inside a tokio runtime.
pub trait AgentBackend {
    fn start(&self, req: RunRequest) -> std::io::Result<Run>;
}
