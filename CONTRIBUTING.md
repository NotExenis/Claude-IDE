# Contributing

Thanks for helping. Contributions are accepted under the project's license
(`MIT OR Apache-2.0`): by submitting a change you agree it may be distributed under both.

## Setup

```sh
rustup show            # installs the pinned nightly from rust-toolchain.toml
cargo run -p ui
```

Before you open a pull request, these must pass:

```sh
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

CI runs the tests on Linux, Windows and macOS.

## Ground rules

The architecture rules in [CLAUDE.md](CLAUDE.md) are binding, in short:

- **No API keys and no direct calls to AI vendors' HTTP APIs.** All AI access goes through the
  vendors' official CLIs, each with its own isolated config folder.
- **Never read, log, copy or transmit credentials.** Never auto-rotate accounts to dodge limits.
- **The UI thread never blocks.** I/O is async or on worker threads.
- **`agents` and `store` never depend on a UI crate.** Parsers of CLI output are defensive, live in
  one module per provider, and are tested against recorded, scrubbed fixtures.
- **Extensions run only in the WebAssembly sandbox.** The install-time checks and the integrity
  re-check are security boundaries: keep them strict and tested.
- No `unwrap()`/`expect()` outside tests; public items in `store` and `agents` get doc comments;
  no hardcoded colors outside `theme.rs`; keep dependencies minimal and justify new ones.
- Code must stay portable: no `std::os::unix` or hardcoded `/tmp`, `$HOME`, `/bin/sh` outside a
  `cfg` guard; use `std::env::home_dir()` and `std::env::temp_dir()`; build paths with `Path`.

## Tests and fixtures

- UI logic goes in plain functions that can be tested; do not unit-test rendering. In `ui`
  tests write `#[core::prelude::v1::test]` (gpui-kit's glob import shadows `#[test]`).
- Fixtures of real CLI output go in `crates/agents/tests/fixtures/`. **Scrub personal data**
  (emails, paths, tokens, account names) first.
- Tests that need a real server or CLI are `#[ignore]`d and explain how to run them.

## Security

Please report vulnerabilities privately, see [SECURITY.md](SECURITY.md).
