//! The host interface a WebAssembly extension may use, and the checks that a module
//! uses nothing else.
//!
//! A module imports functions from the module name `ide`. There is no WASI, no network,
//! no process and no file access except through these functions, each of which needs a
//! permission the user approved.
use crate::manifest::Permission;
use wasmi::{Engine, ExternType, Module, ValType};

/// Largest module accepted.
pub const MAX_MODULE_BYTES: usize = 4 * 1024 * 1024;
/// Most pages (64 KiB) of linear memory a module may start with.
const MAX_INITIAL_PAGES: u64 = 256;

/// The module name host functions are imported from.
pub const HOST_MODULE: &str = "ide";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ty {
    I32,
    I64,
}

/// One host function: its signature and the permission that gates it.
#[derive(Debug, Clone, Copy)]
pub struct HostFn {
    pub name: &'static str,
    pub params: &'static [Ty],
    pub results: &'static [Ty],
    pub perm: Option<Permission>,
}

use Ty::I32;

/// Every function an extension can import. Strings are UTF-8 in the module's memory,
/// passed as pointer and length.
pub const HOST_FUNCS: &[HostFn] = &[
    // log(ptr, len): a line for the extension's log (always allowed, size limited).
    HostFn {
        name: "log",
        params: &[I32, I32],
        results: &[],
        perm: None,
    },
    // notify(ptr, len): show a short message.
    HostFn {
        name: "notify",
        params: &[I32, I32],
        results: &[],
        perm: Some(Permission::UiNotify),
    },
    // doc_text(dst, cap) -> total length, or -1: copy the document text.
    HostFn {
        name: "doc_text",
        params: &[I32, I32],
        results: &[I32],
        perm: Some(Permission::EditorRead),
    },
    // doc_path(dst, cap) -> total length, or -1: copy the document's path.
    HostFn {
        name: "doc_path",
        params: &[I32, I32],
        results: &[I32],
        perm: Some(Permission::EditorRead),
    },
    // insert_text(ptr, len) -> 0 or -1: insert at the cursor after the call returns.
    HostFn {
        name: "insert_text",
        params: &[I32, I32],
        results: &[I32],
        perm: Some(Permission::EditorEdit),
    },
    // read_file(path_ptr, path_len, dst, cap) -> length or a negative error.
    HostFn {
        name: "read_file",
        params: &[I32, I32, I32, I32],
        results: &[I32],
        perm: Some(Permission::WorkspaceRead),
    },
    // write_file(path_ptr, path_len, data_ptr, data_len) -> 0 or a negative error.
    HostFn {
        name: "write_file",
        params: &[I32, I32, I32, I32],
        results: &[I32],
        perm: Some(Permission::WorkspaceWrite),
    },
];

/// What a module turned out to contain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleInfo {
    /// Host functions it imports.
    pub imports: Vec<&'static str>,
    pub has_completions: bool,
    pub has_command: bool,
}

fn ty_of(v: &ValType) -> Option<Ty> {
    match v {
        ValType::I32 => Some(Ty::I32),
        ValType::I64 => Some(Ty::I64),
        _ => None,
    }
}

fn same(sig: &[ValType], want: &[Ty]) -> bool {
    sig.len() == want.len() && sig.iter().zip(want).all(|(a, b)| ty_of(a) == Some(*b))
}

/// Validates a module against the host interface and the declared permissions.
/// All problems are returned together.
pub fn inspect(
    engine: &Engine,
    bytes: &[u8],
    declared: &[Permission],
) -> Result<ModuleInfo, Vec<String>> {
    if bytes.len() > MAX_MODULE_BYTES {
        return Err(vec![format!(
            "the module is larger than {} MB",
            MAX_MODULE_BYTES / 1024 / 1024
        )]);
    }
    let module = Module::new(engine, bytes)
        .map_err(|e| vec![format!("not a valid WebAssembly module: {e}")])?;
    let mut errors = Vec::new();
    let mut imports = Vec::new();
    for imp in module.imports() {
        if imp.module() != HOST_MODULE {
            errors.push(format!(
                "imports `{}.{}`, but only the `{HOST_MODULE}` module is available (no WASI, no network, no files)",
                imp.module(),
                imp.name()
            ));
            continue;
        }
        let Some(host) = HOST_FUNCS.iter().find(|h| h.name == imp.name()) else {
            errors.push(format!(
                "imports unknown host function `{HOST_MODULE}.{}`",
                imp.name()
            ));
            continue;
        };
        match imp.ty() {
            ExternType::Func(ft) => {
                if !same(ft.params(), host.params) || !same(ft.results(), host.results) {
                    errors.push(format!(
                        "`{}` is imported with the wrong signature",
                        host.name
                    ));
                }
            }
            _ => errors.push(format!("`{}` must be imported as a function", host.name)),
        }
        if let Some(p) = host.perm {
            if !declared.contains(&p) {
                errors.push(format!(
                    "uses `{}` but the manifest does not declare the `{}` permission",
                    host.name,
                    p.name()
                ));
            }
        }
        imports.push(host.name);
    }
    let mut has_memory = false;
    let (mut has_alloc, mut has_completions, mut has_command) = (false, false, false);
    for exp in module.exports() {
        match (exp.name(), exp.ty()) {
            ("memory", ExternType::Memory(mt)) => {
                has_memory = true;
                if mt.minimum() > MAX_INITIAL_PAGES {
                    errors.push(format!(
                        "memory starts at {} pages (max {MAX_INITIAL_PAGES})",
                        mt.minimum()
                    ));
                }
            }
            ("ide_alloc", ExternType::Func(ft)) => {
                has_alloc = true;
                if !same(ft.params(), &[I32]) || !same(ft.results(), &[I32]) {
                    errors.push("`ide_alloc` must be (i32) -> i32".into());
                }
            }
            ("ide_completions", ExternType::Func(ft)) => {
                has_completions = true;
                if !same(ft.params(), &[I32, I32]) || !same(ft.results(), &[Ty::I64]) {
                    errors.push("`ide_completions` must be (i32, i32) -> i64".into());
                }
            }
            ("ide_command", ExternType::Func(ft)) => {
                has_command = true;
                if !same(ft.params(), &[I32, I32, I32, I32]) || !same(ft.results(), &[I32]) {
                    errors.push("`ide_command` must be (i32, i32, i32, i32) -> i32".into());
                }
            }
            _ => {}
        }
    }
    if !has_memory {
        errors.push("the module must export its `memory`".into());
    }
    if (has_completions || has_command) && !has_alloc {
        errors.push(
            "the module must export `ide_alloc(size) -> ptr` so the host can pass it data".into(),
        );
    }
    if has_completions && !declared.contains(&Permission::Completions) {
        errors.push(
            "exports `ide_completions` but the manifest does not declare `completions`".into(),
        );
    }
    if has_command && !declared.contains(&Permission::Commands) {
        errors.push("exports `ide_command` but the manifest does not declare `commands`".into());
    }
    if errors.is_empty() {
        Ok(ModuleInfo {
            imports,
            has_completions,
            has_command,
        })
    } else {
        Err(errors)
    }
}

#[cfg(test)]
pub(crate) fn test_engine() -> Engine {
    crate::runtime::new_engine()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wasm(wat: &str) -> Vec<u8> {
        wat::parse_str(wat).unwrap()
    }

    const OK: &str = r#"(module
        (import "ide" "notify" (func (param i32 i32)))
        (memory (export "memory") 1)
        (func (export "ide_alloc") (param i32) (result i32) i32.const 1024)
        (func (export "ide_command") (param i32 i32 i32 i32) (result i32) i32.const 0))"#;

    #[test]
    fn accepts_a_module_that_stays_within_its_permissions() {
        let info = inspect(
            &test_engine(),
            &wasm(OK),
            &[Permission::UiNotify, Permission::Commands],
        )
        .unwrap();
        assert_eq!(info.imports, ["notify"]);
        assert!(info.has_command && !info.has_completions);
    }

    #[test]
    fn rejects_imports_outside_the_host_interface() {
        let wasi = wasm(
            r#"(module (import "wasi_snapshot_preview1" "fd_write" (func (param i32 i32 i32 i32) (result i32))) (memory (export "memory") 1))"#,
        );
        let errs = inspect(&test_engine(), &wasi, &[]).unwrap_err();
        assert!(errs[0].contains("only the `ide` module"), "{errs:?}");
        let unknown =
            wasm(r#"(module (import "ide" "open_socket" (func)) (memory (export "memory") 1))"#);
        assert!(inspect(&test_engine(), &unknown, &[]).unwrap_err()[0]
            .contains("unknown host function"));
        let wrong_sig = wasm(
            r#"(module (import "ide" "log" (func (param i32))) (memory (export "memory") 1))"#,
        );
        assert!(
            inspect(&test_engine(), &wrong_sig, &[]).unwrap_err()[0].contains("wrong signature")
        );
        let mem_import = wasm(r#"(module (import "env" "memory" (memory 1)))"#);
        assert!(inspect(&test_engine(), &mem_import, &[]).is_err());
    }

    #[test]
    fn every_gated_import_needs_its_permission() {
        let errs = inspect(&test_engine(), &wasm(OK), &[Permission::Commands]).unwrap_err();
        assert!(errs.iter().any(|e| e.contains("`ui.notify`")), "{errs:?}");
        let errs = inspect(&test_engine(), &wasm(OK), &[Permission::UiNotify]).unwrap_err();
        assert!(errs.iter().any(|e| e.contains("`commands`")), "{errs:?}");
    }

    #[test]
    fn needs_memory_alloc_and_sane_limits() {
        let no_mem = wasm(
            r#"(module (func (export "ide_command") (param i32 i32 i32 i32) (result i32) i32.const 0))"#,
        );
        let errs = inspect(&test_engine(), &no_mem, &[Permission::Commands]).unwrap_err();
        assert!(
            errs.iter().any(|e| e.contains("memory"))
                && errs.iter().any(|e| e.contains("ide_alloc"))
        );
        let big = wasm(r#"(module (memory (export "memory") 300))"#);
        assert!(inspect(&test_engine(), &big, &[]).unwrap_err()[0].contains("pages"));
        assert!(inspect(&test_engine(), b"not wasm", &[]).is_err());
        assert!(inspect(&test_engine(), &vec![0u8; MAX_MODULE_BYTES + 1], &[]).is_err());
    }
}
