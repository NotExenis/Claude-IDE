//! Provider-neutral events. The UI only ever sees these.
use std::path::PathBuf;

/// Utilization of one rate-limit window, as a fraction (0.0 to 1.0).
#[derive(Debug, Clone, PartialEq)]
pub struct Usage {
    pub five_hour: Option<f64>,
    pub seven_day: Option<f64>,
    /// Unix seconds when each window resets.
    pub five_hour_resets_at: Option<i64>,
    pub seven_day_resets_at: Option<i64>,
    pub status: String,
}

/// A change the agent made to one file, with what is needed to show and undo it.
#[derive(Debug, Clone, PartialEq)]
pub struct FileChange {
    pub path: PathBuf,
    /// File content before the change; `None` if the agent created the file.
    pub original: Option<String>,
    /// Unified-diff style lines, each prefixed with ' ', '+' or '-'.
    pub diff: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum AgentEvent {
    /// CLI session started; the id can be used to resume it on the same account.
    Started {
        session_id: String,
    },
    TextDelta(String),
    Usage(Usage),
    /// The agent started using a tool (`summary` is e.g. a file path or command).
    ToolUse {
        id: String,
        name: String,
        summary: String,
    },
    /// A tool finished. `change` is set when it modified a file.
    ToolResult {
        id: String,
        is_error: bool,
        change: Option<FileChange>,
    },
    /// Terminal event: the turn finished.
    Done {
        text: String,
        is_error: bool,
        session_id: Option<String>,
        cost_usd: Option<f64>,
    },
    /// Terminal event: the run failed before finishing.
    Error(String),
}

/// One turn to run on one account.
#[derive(Debug, Clone)]
pub struct RunRequest {
    /// The account's isolated CLI config directory.
    pub config_dir: PathBuf,
    pub prompt: String,
    /// Continue an existing CLI session (same account only).
    pub resume: Option<String>,
    pub cwd: Option<PathBuf>,
    /// Let the agent edit files in `cwd` without asking (`--permission-mode acceptEdits`).
    pub allow_edits: bool,
    /// Provider-specific model id; `None` uses the CLI's default. Claude ignores it.
    pub model: Option<String>,
    /// Tool patterns the agent may use without asking (Claude `--allowedTools`).
    pub allowed_tools: Vec<String>,
    /// Let the agent run shell commands (Cursor `--force`; only with `allow_edits`).
    pub allow_shell: bool,
    /// Standing instructions for the agent (empty = none). Claude gets them as an extra
    /// system prompt; Cursor gets them in front of the first prompt of a new session.
    pub instructions: String,
}
