//! The example extension from `extensions-sdk/` (a real Rust program compiled to WebAssembly),
//! checked, installed and run through the same code the app uses.
use extensions::{
    apply_writes, inspect_dir, install, list, CallContext, CallError, CompletionRequest,
    Permission, Runtime,
};
use std::path::PathBuf;

fn example_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../extensions-sdk/examples/hello")
}

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("ext-e2e-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn runtime(perms: &[Permission]) -> Runtime {
    let wasm = std::fs::read(example_dir().join("ext.wasm"))
        .expect("build it with extensions-sdk/build-example.sh");
    let mut rt = Runtime::new();
    rt.load("example.hello", &wasm, perms).unwrap();
    rt
}

const ALL: [Permission; 5] = [
    Permission::UiNotify,
    Permission::EditorEdit,
    Permission::WorkspaceWrite,
    Permission::Completions,
    Permission::Commands,
];

fn req(prefix: &str) -> CompletionRequest {
    CompletionRequest {
        language: "rust".into(),
        prefix: prefix.into(),
        line_text: prefix.into(),
        line: 0,
        column: prefix.len() as u32,
        path: None,
    }
}

#[test]
fn the_example_passes_every_install_check_and_installs() {
    let report = inspect_dir(&example_dir());
    assert!(report.errors.is_empty(), "{:?}", report.errors);
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    let pkg = report.package.unwrap();
    let module = pkg.module.clone().unwrap();
    assert!(module.has_completions && module.has_command);
    // notify, insert_text, write_file, and `log` (which needs no permission).
    let mut imports = module.imports.clone();
    imports.sort_unstable();
    assert_eq!(imports, ["insert_text", "log", "notify", "write_file"]);
    assert_eq!(pkg.theme_names, ["Hello Dark"]);
    assert_eq!(pkg.snippet_count, 4);
    assert!(pkg.total_size < 200 * 1024, "{} bytes", pkg.total_size);

    let root = tmp("install");
    let inst = install(&pkg, &root, None).unwrap();
    assert!(inst.runnable());
    assert_eq!(list(&root).len(), 1);
    assert_eq!(inst.granted.len(), 5);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn completions_come_from_the_real_module() {
    let rt = runtime(&ALL);
    let (items, _) = rt
        .completions("example.hello", &req("hello_w"), CallContext::default())
        .unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].label, "hello_world");
    assert!(items[0]
        .insert_text
        .as_deref()
        .unwrap()
        .starts_with("fn hello_world()"));
    let (none, _) = rt
        .completions("example.hello", &req("zzz"), CallContext::default())
        .unwrap();
    assert!(none.is_empty());
    let mut other = req("hello");
    other.language = "python".into();
    assert!(rt
        .completions("example.hello", &other, CallContext::default())
        .unwrap()
        .0
        .is_empty());
}

#[test]
fn commands_do_only_what_was_granted() {
    let ws = tmp("ws");
    let ctx = CallContext {
        workspace_root: Some(ws.clone()),
        ..Default::default()
    };
    let rt = runtime(&ALL);

    let fx = rt
        .command("example.hello", "example.hello.say", "", ctx.clone())
        .unwrap();
    assert_eq!(fx.notifications, ["Hello from the example extension!"]);
    let fx = rt
        .command("example.hello", "example.hello.stamp", "", ctx.clone())
        .unwrap();
    assert_eq!(fx.inserts, ["// reviewed with example.hello\n"]);

    // The explorer command writes a file in the clicked folder; the app applies it.
    let fx = rt
        .command(
            "example.hello",
            "example.hello.note",
            "docs/api",
            ctx.clone(),
        )
        .unwrap();
    assert_eq!(fx.writes.len(), 1);
    assert_eq!(fx.writes[0].path, "docs/api/HELLO.txt");
    assert!(apply_writes(&ws, &fx.writes).is_empty());
    assert!(ws.join("docs/api/HELLO.txt").is_file());

    // A path that climbs out of the folder is refused by the host, so the command fails.
    let err = rt
        .command(
            "example.hello",
            "example.hello.note",
            "../outside",
            ctx.clone(),
        )
        .unwrap_err();
    assert!(matches!(err, CallError::Failed(1)), "{err:?}");
    assert!(!ws.parent().unwrap().join("outside/HELLO.txt").exists());

    assert!(matches!(
        rt.command("example.hello", "no.such.command", "", ctx),
        Err(CallError::Failed(1))
    ));
    let _ = std::fs::remove_dir_all(&ws);
}

#[test]
fn withheld_permissions_make_the_host_refuse() {
    let ws = tmp("ws2");
    let ctx = CallContext {
        workspace_root: Some(ws.clone()),
        ..Default::default()
    };
    // Only the two entry-point permissions: notify, insert and write are all refused.
    let rt = runtime(&[Permission::Completions, Permission::Commands]);
    let say = rt
        .command("example.hello", "example.hello.say", "", ctx.clone())
        .unwrap();
    assert!(say.notifications.is_empty(), "no ui.notify, so no message");
    assert!(matches!(
        rt.command("example.hello", "example.hello.stamp", "", ctx.clone()),
        Err(CallError::Failed(1))
    ));
    assert!(matches!(
        rt.command("example.hello", "example.hello.note", "x", ctx),
        Err(CallError::Failed(1))
    ));
    assert!(!ws.join("x").exists());
    let _ = std::fs::remove_dir_all(&ws);
}
