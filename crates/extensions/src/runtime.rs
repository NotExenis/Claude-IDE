//! Running extension code: one fresh, sandboxed instance per call.
//!
//! Every call gets a fuel budget (so it cannot loop forever), a memory cap and a cap on
//! how much it may return. Host functions re-check the granted permissions on every use.
use crate::manifest::Permission;
use crate::wasm::HOST_MODULE;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use wasmi::{
    Caller, Config, Engine, Extern, Linker, Memory, Module, Store, StoreLimits, StoreLimitsBuilder,
};

/// Instruction budget for a completion request (a few tens of milliseconds).
const FUEL_COMPLETIONS: u64 = 20_000_000;
/// Instruction budget for a command.
const FUEL_COMMAND: u64 = 200_000_000;
const MAX_MEMORY: usize = 64 * 1024 * 1024;
const MAX_OUTPUT: usize = 256 * 1024;
const MAX_DOC_BYTES: usize = 2 * 1024 * 1024;
const MAX_READ: usize = 1024 * 1024;
const MAX_WRITE: usize = 2 * 1024 * 1024;
const MAX_WRITES: usize = 50;
const MAX_LOG_BYTES: usize = 4096;
const MAX_ITEMS: usize = 200;
/// After this many failures in a row an extension is switched off until it is reloaded.
const MAX_FAILURES: u32 = 5;

/// The engine every module is compiled with (fuel metering on).
pub(crate) fn new_engine() -> Engine {
    let mut cfg = Config::default();
    cfg.consume_fuel(true);
    Engine::new(&cfg)
}

#[derive(Debug, thiserror::Error)]
pub enum CallError {
    #[error("the extension is not loaded")]
    NotLoaded,
    #[error("the extension was switched off after repeated failures")]
    Disabled,
    #[error("the extension does not provide `{0}`")]
    Missing(&'static str),
    #[error("it ran out of its time budget")]
    OutOfFuel,
    #[error("it failed: {0}")]
    Trap(String),
    #[error("it returned something invalid: {0}")]
    BadOutput(String),
    #[error("the command reported failure (code {0})")]
    Failed(i32),
}

/// What the module can see during a call.
#[derive(Debug, Clone, Default)]
pub struct CallContext {
    pub language: String,
    pub path: Option<String>,
    pub doc_text: Option<Arc<str>>,
    pub workspace_root: Option<PathBuf>,
}

/// File to be written inside the workspace once the call has returned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileWrite {
    pub path: String,
    pub data: Vec<u8>,
}

/// What the module asked the app to do during a call. The app applies these itself
/// (the module never touches the editor or the disk directly).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Effects {
    pub logs: Vec<String>,
    pub notifications: Vec<String>,
    /// Text to insert at the cursor.
    pub inserts: Vec<String>,
    pub writes: Vec<FileWrite>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CompletionRequest {
    pub language: String,
    /// The word being typed.
    pub prefix: String,
    /// The text of the current line.
    pub line_text: String,
    pub line: u32,
    pub column: u32,
    pub path: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct CompletionItem {
    pub label: String,
    /// Text to insert (defaults to the label).
    #[serde(default)]
    pub insert_text: Option<String>,
    #[serde(default)]
    pub detail: Option<String>,
    #[serde(default)]
    pub kind: Option<String>,
}

struct Host {
    limits: StoreLimits,
    perms: Vec<Permission>,
    ctx: CallContext,
    effects: Effects,
    log_bytes: usize,
}

impl Host {
    fn allowed(&self, p: Permission) -> bool {
        self.perms.contains(&p)
    }
}

struct Loaded {
    module: Module,
    perms: Vec<Permission>,
    failures: AtomicU32,
}

/// The loaded extensions. Shared read-only between threads (`Arc<Runtime>`).
pub struct Runtime {
    engine: Engine,
    loaded: HashMap<String, Arc<Loaded>>,
}

impl Default for Runtime {
    fn default() -> Self {
        Self::new()
    }
}

impl Runtime {
    pub fn new() -> Self {
        Self {
            engine: new_engine(),
            loaded: HashMap::new(),
        }
    }

    /// Compiles a module and registers it under `id` with the permissions the user granted.
    pub fn load(&mut self, id: &str, wasm: &[u8], granted: &[Permission]) -> Result<(), String> {
        let module = Module::new(&self.engine, wasm).map_err(|e| e.to_string())?;
        self.loaded.insert(
            id.to_string(),
            Arc::new(Loaded {
                module,
                perms: granted.to_vec(),
                failures: AtomicU32::new(0),
            }),
        );
        Ok(())
    }

    pub fn unload(&mut self, id: &str) {
        self.loaded.remove(id);
    }

    pub fn is_loaded(&self, id: &str) -> bool {
        self.loaded.contains_key(id)
    }

    /// Whether the extension was switched off after repeated failures.
    pub fn is_disabled(&self, id: &str) -> bool {
        self.loaded
            .get(id)
            .is_some_and(|l| l.failures.load(Ordering::Relaxed) >= MAX_FAILURES)
    }

    fn get(&self, id: &str) -> Result<&Arc<Loaded>, CallError> {
        let l = self.loaded.get(id).ok_or(CallError::NotLoaded)?;
        if l.failures.load(Ordering::Relaxed) >= MAX_FAILURES {
            return Err(CallError::Disabled);
        }
        Ok(l)
    }

    /// Asks an extension for completions.
    pub fn completions(
        &self,
        id: &str,
        req: &CompletionRequest,
        ctx: CallContext,
    ) -> Result<(Vec<CompletionItem>, Effects), CallError> {
        let l = self.get(id)?;
        let input = serde_json::to_vec(req).map_err(|e| CallError::BadOutput(e.to_string()))?;
        let result = self.call(l, ctx, FUEL_COMPLETIONS, |store, instance, memory| {
            let alloc = instance
                .get_typed_func::<i32, i32>(&*store, "ide_alloc")
                .map_err(|_| CallError::Missing("ide_alloc"))?;
            let f = instance
                .get_typed_func::<(i32, i32), i64>(&*store, "ide_completions")
                .map_err(|_| CallError::Missing("ide_completions"))?;
            let ptr = put(store, &alloc, memory, &input)?;
            let packed = f
                .call(&mut *store, (ptr, input.len() as i32))
                .map_err(map_trap)?;
            if packed == 0 {
                return Ok(Vec::new());
            }
            let out = take(store, memory, packed)?;
            let mut items: Vec<CompletionItem> =
                serde_json::from_slice(&out).map_err(|e| CallError::BadOutput(e.to_string()))?;
            items.truncate(MAX_ITEMS);
            items.retain(|i| !i.label.is_empty() && i.label.len() <= 200);
            Ok(items)
        });
        self.record(l, result)
    }

    /// Runs one of an extension's commands. `arg` is the path of the clicked file or any
    /// text the app wants to pass (may be empty).
    pub fn command(
        &self,
        id: &str,
        command: &str,
        arg: &str,
        ctx: CallContext,
    ) -> Result<Effects, CallError> {
        let l = self.get(id)?;
        let result = self.call(l, ctx, FUEL_COMMAND, |store, instance, memory| {
            let alloc = instance
                .get_typed_func::<i32, i32>(&*store, "ide_alloc")
                .map_err(|_| CallError::Missing("ide_alloc"))?;
            let f = instance
                .get_typed_func::<(i32, i32, i32, i32), i32>(&*store, "ide_command")
                .map_err(|_| CallError::Missing("ide_command"))?;
            let a = put(store, &alloc, memory, command.as_bytes())?;
            let b = put(store, &alloc, memory, arg.as_bytes())?;
            let code = f
                .call(&mut *store, (a, command.len() as i32, b, arg.len() as i32))
                .map_err(map_trap)?;
            if code == 0 {
                Ok(())
            } else {
                Err(CallError::Failed(code))
            }
        });
        self.record(l, result).map(|(_, fx)| fx)
    }

    fn record<T>(
        &self,
        l: &Loaded,
        r: Result<(T, Effects), CallError>,
    ) -> Result<(T, Effects), CallError> {
        match &r {
            Ok(_) => l.failures.store(0, Ordering::Relaxed),
            // A command that reports failure on purpose is not a broken extension.
            Err(CallError::Failed(_)) => {}
            Err(_) => {
                l.failures.fetch_add(1, Ordering::Relaxed);
            }
        }
        r
    }

    /// Instantiates `l` in a fresh store with limits, runs `f`, returns its result and effects.
    fn call<T>(
        &self,
        l: &Loaded,
        ctx: CallContext,
        fuel: u64,
        f: impl FnOnce(&mut Store<Host>, &wasmi::Instance, &Memory) -> Result<T, CallError>,
    ) -> Result<(T, Effects), CallError> {
        let host = Host {
            limits: StoreLimitsBuilder::new()
                .memory_size(MAX_MEMORY)
                .table_elements(10_000)
                .instances(1)
                .tables(10)
                .memories(1)
                .trap_on_grow_failure(true)
                .build(),
            perms: l.perms.clone(),
            ctx,
            effects: Effects::default(),
            log_bytes: 0,
        };
        let mut store = Store::new(&self.engine, host);
        store.limiter(|h| &mut h.limits);
        store
            .set_fuel(fuel)
            .map_err(|e| CallError::Trap(e.to_string()))?;
        let mut linker = <Linker<Host>>::new(&self.engine);
        define_host(&mut linker).map_err(|e| CallError::Trap(e.to_string()))?;
        let instance = linker
            .instantiate_and_start(&mut store, &l.module)
            .map_err(map_trap)?;
        let memory = instance
            .get_memory(&store, "memory")
            .ok_or(CallError::Missing("memory"))?;
        let value = f(&mut store, &instance, &memory)?;
        Ok((value, store.into_data().effects))
    }
}

fn map_trap(e: wasmi::Error) -> CallError {
    let text = e.to_string();
    if text.to_lowercase().contains("fuel") {
        CallError::OutOfFuel
    } else {
        CallError::Trap(text)
    }
}

/// Copies `bytes` into the module's memory via its `ide_alloc`; returns the pointer.
fn put(
    store: &mut Store<Host>,
    alloc: &wasmi::TypedFunc<i32, i32>,
    memory: &Memory,
    bytes: &[u8],
) -> Result<i32, CallError> {
    if bytes.len() > MAX_DOC_BYTES {
        return Err(CallError::BadOutput("the input is too large".into()));
    }
    let ptr = alloc
        .call(&mut *store, bytes.len() as i32)
        .map_err(map_trap)?;
    memory
        .write(&mut *store, ptr as u32 as usize, bytes)
        .map_err(|_| {
            CallError::BadOutput("ide_alloc returned a pointer outside its memory".into())
        })?;
    Ok(ptr)
}

/// Reads the `(ptr << 32) | len` result a module returned.
fn take(store: &Store<Host>, memory: &Memory, packed: i64) -> Result<Vec<u8>, CallError> {
    let (ptr, len) = ((packed >> 32) as u32 as usize, packed as u32 as usize);
    if len > MAX_OUTPUT {
        return Err(CallError::BadOutput(
            "the result is larger than 256 KB".into(),
        ));
    }
    let data = memory.data(store);
    data.get(ptr..ptr.saturating_add(len))
        .map(<[u8]>::to_vec)
        .ok_or_else(|| CallError::BadOutput("the result points outside the module's memory".into()))
}

fn guest_memory(caller: &mut Caller<'_, Host>) -> Option<Memory> {
    match caller.get_export("memory") {
        Some(Extern::Memory(m)) => Some(m),
        _ => None,
    }
}

fn read_guest(caller: &mut Caller<'_, Host>, ptr: i32, len: i32, max: usize) -> Option<Vec<u8>> {
    let mem = guest_memory(caller)?;
    let (ptr, len) = (ptr as u32 as usize, len as u32 as usize);
    if len > max {
        return None;
    }
    mem.data(&*caller)
        .get(ptr..ptr.checked_add(len)?)
        .map(<[u8]>::to_vec)
}

fn read_guest_str(caller: &mut Caller<'_, Host>, ptr: i32, len: i32, max: usize) -> Option<String> {
    String::from_utf8(read_guest(caller, ptr, len, max)?).ok()
}

/// Copies up to `cap` bytes of `bytes` to the module; returns the full length.
fn write_guest(caller: &mut Caller<'_, Host>, dst: i32, cap: i32, bytes: &[u8]) -> i32 {
    let Some(mem) = guest_memory(caller) else {
        return -1;
    };
    let n = bytes.len().min(cap.max(0) as usize);
    if mem
        .write(&mut *caller, dst as u32 as usize, &bytes[..n])
        .is_err()
    {
        return -1;
    }
    i32::try_from(bytes.len()).unwrap_or(i32::MAX)
}

fn define_host(linker: &mut Linker<Host>) -> Result<(), wasmi::errors::LinkerError> {
    linker.func_wrap(
        HOST_MODULE,
        "log",
        |mut c: Caller<'_, Host>, ptr: i32, len: i32| {
            if let Some(s) = read_guest_str(&mut c, ptr, len, 1024) {
                let h = c.data_mut();
                if h.log_bytes + s.len() <= MAX_LOG_BYTES {
                    h.log_bytes += s.len();
                    h.effects.logs.push(s);
                }
            }
        },
    )?;
    linker.func_wrap(
        HOST_MODULE,
        "notify",
        |mut c: Caller<'_, Host>, ptr: i32, len: i32| {
            if !c.data().allowed(Permission::UiNotify) {
                return;
            }
            if let Some(s) = read_guest_str(&mut c, ptr, len, 500) {
                let h = c.data_mut();
                if h.effects.notifications.len() < 5 {
                    h.effects.notifications.push(s);
                }
            }
        },
    )?;
    linker.func_wrap(
        HOST_MODULE,
        "doc_text",
        |mut c: Caller<'_, Host>, dst: i32, cap: i32| -> i32 {
            if !c.data().allowed(Permission::EditorRead) {
                return -1;
            }
            let Some(text) = c.data().ctx.doc_text.clone() else {
                return -1;
            };
            write_guest(&mut c, dst, cap, text.as_bytes())
        },
    )?;
    linker.func_wrap(
        HOST_MODULE,
        "doc_path",
        |mut c: Caller<'_, Host>, dst: i32, cap: i32| -> i32 {
            if !c.data().allowed(Permission::EditorRead) {
                return -1;
            }
            let Some(path) = c.data().ctx.path.clone() else {
                return -1;
            };
            write_guest(&mut c, dst, cap, path.as_bytes())
        },
    )?;
    linker.func_wrap(
        HOST_MODULE,
        "insert_text",
        |mut c: Caller<'_, Host>, ptr: i32, len: i32| -> i32 {
            if !c.data().allowed(Permission::EditorEdit) {
                return -1;
            }
            let Some(s) = read_guest_str(&mut c, ptr, len, MAX_WRITE) else {
                return -1;
            };
            let h = c.data_mut();
            if h.effects.inserts.len() >= 20 {
                return -1;
            }
            h.effects.inserts.push(s);
            0
        },
    )?;
    linker.func_wrap(
        HOST_MODULE,
        "read_file",
        |mut c: Caller<'_, Host>, pp: i32, pl: i32, dst: i32, cap: i32| -> i32 {
            if !c.data().allowed(Permission::WorkspaceRead) {
                return -1;
            }
            let Some(rel) = read_guest_str(&mut c, pp, pl, 400) else {
                return -1;
            };
            let Some(root) = c.data().ctx.workspace_root.clone() else {
                return -1;
            };
            match read_in_workspace(&root, &rel) {
                Ok(bytes) => write_guest(&mut c, dst, cap, &bytes),
                Err(code) => code,
            }
        },
    )?;
    linker.func_wrap(
        HOST_MODULE,
        "write_file",
        |mut c: Caller<'_, Host>, pp: i32, pl: i32, dp: i32, dl: i32| -> i32 {
            if !c.data().allowed(Permission::WorkspaceWrite) {
                return -1;
            }
            let Some(rel) = read_guest_str(&mut c, pp, pl, 400) else {
                return -1;
            };
            let Some(data) = read_guest(&mut c, dp, dl, MAX_WRITE) else {
                return -3;
            };
            if c.data().ctx.workspace_root.is_none() || safe_write_path(&rel).is_none() {
                return -1;
            }
            let h = c.data_mut();
            if h.effects.writes.len() >= MAX_WRITES {
                return -3;
            }
            h.effects.writes.push(FileWrite { path: rel, data });
            0
        },
    )?;
    Ok(())
}

/// A relative path made of normal components only (no `..`, no root, no empty).
fn safe_relative(rel: &str) -> Option<PathBuf> {
    let p = Path::new(rel);
    let ok = !rel.is_empty()
        && !rel.contains('\0')
        && p.components().all(|c| matches!(c, Component::Normal(_)));
    ok.then(|| p.to_path_buf())
}

/// Folders and files inside a workspace that tools run as code (git hooks, agent and editor
/// settings with commands): a write there would let an extension run native code later.
const PROTECTED: &[&str] = &[
    ".git",
    ".hg",
    ".svn",
    ".husky",
    ".githooks",
    ".claude",
    ".cursor",
    ".codex",
    ".vscode",
    ".idea",
    ".envrc",
    ".gitmodules",
];

/// A path an extension may write: inside the workspace and outside every `PROTECTED` name.
fn safe_write_path(rel: &str) -> Option<PathBuf> {
    let p = safe_relative(rel)?;
    let protected = p.components().any(|c| {
        let name = c.as_os_str().to_string_lossy().to_lowercase();
        // Windows ignores trailing dots and spaces in names (`.git.` is `.git`).
        let name = name.trim_end_matches(['.', ' ']);
        PROTECTED.contains(&name)
    });
    (!protected).then_some(p)
}

/// Reads a file under `root`: error codes are -1 not allowed, -2 not found, -3 too big.
fn read_in_workspace(root: &Path, rel: &str) -> Result<Vec<u8>, i32> {
    let rel = safe_relative(rel).ok_or(-1)?;
    let root = root.canonicalize().map_err(|_| -1)?;
    let full = root.join(rel).canonicalize().map_err(|_| -2)?;
    if !full.starts_with(&root) {
        return Err(-1); // a symlink that leaves the workspace
    }
    let meta = std::fs::metadata(&full).map_err(|_| -2)?;
    if !meta.is_file() {
        return Err(-2);
    }
    if meta.len() as usize > MAX_READ {
        return Err(-3);
    }
    std::fs::read(&full).map_err(|_| -2)
}

/// Writes the files a module asked for, inside `root` only. Returns what went wrong, per file.
pub fn apply_writes(root: &Path, writes: &[FileWrite]) -> Vec<String> {
    let mut problems = Vec::new();
    let Ok(root) = root.canonicalize() else {
        return vec!["the workspace folder is not available".into()];
    };
    for w in writes.iter().take(MAX_WRITES) {
        let Some(rel) = safe_write_path(&w.path) else {
            problems.push(format!(
                "{}: not a path inside the folder that extensions may write",
                w.path
            ));
            continue;
        };
        if w.data.len() > MAX_WRITE {
            problems.push(format!("{}: too large", w.path));
            continue;
        }
        let target = root.join(&rel);
        let Some(parent) = target.parent() else {
            continue;
        };
        if let Err(e) = std::fs::create_dir_all(parent) {
            problems.push(format!("{}: {e}", w.path));
            continue;
        }
        // The folder may have been a symlink out of the workspace: check where it really is.
        match parent.canonicalize() {
            Ok(p) if p.starts_with(&root) => {}
            _ => {
                problems.push(format!("{}: outside the workspace", w.path));
                continue;
            }
        }
        if target.is_symlink() {
            problems.push(format!("{}: refusing to write through a symlink", w.path));
            continue;
        }
        if let Err(e) = std::fs::write(&target, &w.data) {
            problems.push(format!("{}: {e}", w.path));
        }
    }
    problems
}

#[cfg(test)]
mod tests {
    use super::*;

    fn runtime_with(wat: &str, perms: &[Permission]) -> Runtime {
        let mut rt = Runtime::new();
        rt.load("t.ext", &wat::parse_str(wat).unwrap(), perms)
            .unwrap();
        rt
    }

    fn req() -> CompletionRequest {
        CompletionRequest {
            language: "rust".into(),
            prefix: "pr".into(),
            line_text: "pr".into(),
            line: 0,
            column: 2,
            path: None,
        }
    }

    /// A module whose completions return a fixed JSON array stored at offset 2048.
    const COMPLETER: &str = r#"(module
        (memory (export "memory") 1)
        (data (i32.const 2048) "[{\"label\":\"println\",\"insert_text\":\"println!(\\\"\\\")\",\"detail\":\"macro\"},{\"label\":\"print\"}]")
        (func (export "ide_alloc") (param i32) (result i32) i32.const 4096)
        (func (export "ide_completions") (param i32 i32) (result i64)
            ;; ptr 2048, len 87 packed as (ptr << 32) | len
            i64.const 2048 i64.const 32 i64.shl i64.const 87 i64.or))"#;

    #[test]
    fn completions_round_trip_through_the_sandbox() {
        let rt = runtime_with(COMPLETER, &[Permission::Completions]);
        let (items, fx) = rt
            .completions("t.ext", &req(), CallContext::default())
            .unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].label, "println");
        assert_eq!(items[0].insert_text.as_deref(), Some("println!(\"\")"));
        assert_eq!(items[1].insert_text, None);
        assert_eq!(fx, Effects::default());
    }

    #[test]
    fn an_endless_loop_runs_out_of_fuel_and_the_extension_is_switched_off() {
        let rt = runtime_with(
            r#"(module (memory (export "memory") 1)
                (func (export "ide_alloc") (param i32) (result i32) i32.const 64)
                (func (export "ide_completions") (param i32 i32) (result i64) (loop $l (br $l)) i64.const 0))"#,
            &[Permission::Completions],
        );
        for _ in 0..MAX_FAILURES {
            assert!(matches!(
                rt.completions("t.ext", &req(), CallContext::default()),
                Err(CallError::OutOfFuel)
            ));
        }
        assert!(rt.is_disabled("t.ext"));
        assert!(matches!(
            rt.completions("t.ext", &req(), CallContext::default()),
            Err(CallError::Disabled)
        ));
    }

    #[test]
    fn memory_growth_is_capped_and_traps_are_contained() {
        let rt = runtime_with(
            r#"(module (memory (export "memory") 1)
                (func (export "ide_alloc") (param i32) (result i32) i32.const 64)
                (func (export "ide_completions") (param i32 i32) (result i64)
                    ;; ask for 2 GB of memory
                    i32.const 32768 memory.grow drop i64.const 0))"#,
            &[Permission::Completions],
        );
        assert!(rt
            .completions("t.ext", &req(), CallContext::default())
            .is_err());
        let rt = runtime_with(
            r#"(module (memory (export "memory") 1)
                (func (export "ide_alloc") (param i32) (result i32) i32.const 64)
                (func (export "ide_completions") (param i32 i32) (result i64) unreachable))"#,
            &[Permission::Completions],
        );
        assert!(matches!(
            rt.completions("t.ext", &req(), CallContext::default()),
            Err(CallError::Trap(_))
        ));
    }

    #[test]
    fn host_functions_enforce_permissions_at_call_time() {
        // The module asks for the document text; without editor.read the host answers -1.
        let wat = r#"(module
            (import "ide" "doc_text" (func $doc (param i32 i32) (result i32)))
            (import "ide" "notify" (func $notify (param i32 i32)))
            (memory (export "memory") 1)
            (data (i32.const 3000) "hello")
            (func (export "ide_alloc") (param i32) (result i32) i32.const 4096)
            (func (export "ide_command") (param i32 i32 i32 i32) (result i32)
                (call $notify (i32.const 3000) (i32.const 5))
                ;; return the length doc_text reports (0 on success path -> code)
                (call $doc (i32.const 8192) (i32.const 100))))"#;
        let ctx = CallContext {
            doc_text: Some(Arc::from("abc")),
            ..Default::default()
        };
        // Granted: notify works and doc_text returns 3, which the command reports as code 3.
        let rt = runtime_with(
            wat,
            &[
                Permission::Commands,
                Permission::UiNotify,
                Permission::EditorRead,
            ],
        );
        assert!(matches!(
            rt.command("t.ext", "t.ext.go", "", ctx.clone()),
            Err(CallError::Failed(3))
        ));
        // Not granted: doc_text is refused (-1) and no notification is recorded.
        let rt = runtime_with(wat, &[Permission::Commands]);
        assert!(matches!(
            rt.command("t.ext", "t.ext.go", "", ctx),
            Err(CallError::Failed(-1))
        ));
    }

    #[test]
    fn effects_are_collected_not_applied() {
        let wat = r#"(module
            (import "ide" "notify" (func $notify (param i32 i32)))
            (import "ide" "insert_text" (func $insert (param i32 i32) (result i32)))
            (import "ide" "write_file" (func $write (param i32 i32 i32 i32) (result i32)))
            (import "ide" "log" (func $log (param i32 i32)))
            (memory (export "memory") 1)
            (data (i32.const 3000) "hi")
            (data (i32.const 3100) "out/a.txt")
            (data (i32.const 3200) "../evil")
            (func (export "ide_alloc") (param i32) (result i32) i32.const 4096)
            (func (export "ide_command") (param i32 i32 i32 i32) (result i32)
                (call $log (i32.const 3000) (i32.const 2))
                (call $notify (i32.const 3000) (i32.const 2))
                (drop (call $insert (i32.const 3000) (i32.const 2)))
                (drop (call $write (i32.const 3100) (i32.const 9) (i32.const 3000) (i32.const 2)))
                ;; a path that escapes the workspace is refused
                (call $write (i32.const 3200) (i32.const 7) (i32.const 3000) (i32.const 2))
                drop
                i32.const 0))"#;
        let all = [
            Permission::Commands,
            Permission::UiNotify,
            Permission::EditorEdit,
            Permission::WorkspaceWrite,
        ];
        let rt = runtime_with(wat, &all);
        let ctx = CallContext {
            workspace_root: Some(PathBuf::from("/tmp")),
            ..Default::default()
        };
        let fx = rt.command("t.ext", "t.ext.go", "", ctx).unwrap();
        assert_eq!(fx.logs, ["hi"]);
        assert_eq!(fx.notifications, ["hi"]);
        assert_eq!(fx.inserts, ["hi"]);
        assert_eq!(
            fx.writes,
            [FileWrite {
                path: "out/a.txt".into(),
                data: b"hi".to_vec()
            }]
        );
    }

    #[cfg(unix)]
    #[test]
    fn workspace_access_cannot_escape() {
        let d = std::env::temp_dir().join(format!("ext-ws-{}", std::process::id()));
        let outside = std::env::temp_dir().join(format!("ext-outside-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let _ = std::fs::remove_dir_all(&outside);
        std::fs::create_dir_all(d.join("sub")).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(d.join("sub/a.txt"), "inside").unwrap();
        std::fs::write(outside.join("secret.txt"), "secret").unwrap();
        std::os::unix::fs::symlink(&outside, d.join("link")).unwrap();
        assert_eq!(read_in_workspace(&d, "sub/a.txt").unwrap(), b"inside");
        assert_eq!(read_in_workspace(&d, "../x"), Err(-1));
        assert_eq!(read_in_workspace(&d, "/etc/passwd"), Err(-1));
        assert_eq!(
            read_in_workspace(&d, "link/secret.txt"),
            Err(-1),
            "symlink out is refused"
        );
        assert_eq!(read_in_workspace(&d, "sub/missing"), Err(-2));
        let problems = apply_writes(
            &d,
            &[
                FileWrite {
                    path: "new/b.txt".into(),
                    data: b"ok".to_vec(),
                },
                FileWrite {
                    path: "link/pwned.txt".into(),
                    data: b"no".to_vec(),
                },
                FileWrite {
                    path: "../up.txt".into(),
                    data: b"no".to_vec(),
                },
            ],
        );
        assert_eq!(std::fs::read_to_string(d.join("new/b.txt")).unwrap(), "ok");
        // Places tools run code from are never written.
        for p in [
            ".git/hooks/pre-commit",
            "sub/.GIT/config",
            ".claude/settings.json",
            ".git./x",
        ] {
            let problems = apply_writes(
                &d,
                &[FileWrite {
                    path: p.into(),
                    data: b"evil".to_vec(),
                }],
            );
            assert_eq!(problems.len(), 1, "{p}");
            assert!(!d.join(p).exists(), "{p}");
        }
        assert!(
            safe_write_path(".gitignore").is_some() && safe_write_path("a/.github/x").is_some()
        );
        assert!(!outside.join("pwned.txt").exists() && !d.join("../up.txt").exists());
        assert_eq!(problems.len(), 2, "{problems:?}");
        let _ = std::fs::remove_dir_all(&d);
        let _ = std::fs::remove_dir_all(&outside);
    }
}
