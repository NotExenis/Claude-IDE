//! Extensions: packages anyone can write, checked before they are installed, and sandboxed
//! WebAssembly code that can only do what the user approved. No UI code here.
//!
//! An extension is a folder with `extension.toml`, optional theme and snippet JSON files and
//! an optional `.wasm` module. See `docs/EXTENSIONS.md` for the author's guide.
mod install;
mod manifest;
mod package;
mod runtime;
mod snippets;
mod theme;
mod wasm;

pub use install::{install, list, set_enabled, uninstall, Installed, Integrity};
pub use manifest::{
    valid_id, CommandContribution, Contributes, Manifest, Permission, Risk, SUPPORTED_API,
};
pub use package::{hash_dir, inspect_dir, FileEntry, Package, Report};
pub use runtime::{
    apply_writes, CallContext, CallError, CompletionItem, CompletionRequest, Effects, FileWrite,
    Runtime,
};
pub use snippets::{expand as expand_snippet, parse as parse_snippets, Snippet};
pub use theme::validate as validate_theme;
pub use wasm::{ModuleInfo, HOST_FUNCS};
