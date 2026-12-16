//! Provider adapters that drive the official CLIs. No UI code here.
mod backend;
pub mod claude;
pub mod cursor;
mod event;
mod exe;
mod process;
pub mod transcript;

pub use backend::{AgentBackend, Run};
pub use event::{AgentEvent, FileChange, RunRequest, Usage};
pub use exe::{find_program, program};
