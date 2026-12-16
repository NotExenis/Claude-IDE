---
name: lang-rust
description: Rust conventions, project layout and the standard cargo workflow. Use when writing, reviewing, debugging or refactoring Rust code, or when working in a Cargo project.
---

# Rust

## Workflow
- `cargo check` for fast feedback while editing; `cargo test` (includes doc tests) before finishing.
- Keep the tree warning-free: `cargo clippy --all-targets -- -D warnings` and `cargo fmt`.
- Use `cargo add` / `cargo remove` for dependencies; commit `Cargo.lock` for binaries.

## Idioms
- Take borrowed parameters (`&str`, `&[T]`, `&Path`) and return owned values. Do not `clone()` to silence the borrow checker; restructure first.
- Errors: `Result` everywhere, `?` to propagate. Libraries use a typed error (`thiserror`); binaries may use `anyhow`. No `unwrap()`/`expect()` outside tests unless an invariant makes failure impossible, and say why in a comment.
- Prefer iterators and combinators over index loops. Match exhaustively; model states with enums; wrap raw IDs in newtypes.
- Derive `Debug`, `Clone`, `PartialEq`, `Default` where they make sense. Keep `pub` surface small and document it with `///`.
- Avoid `unsafe`. If unavoidable, isolate it in a small module and document the safety invariant.

## Layout
- `src/lib.rs` (library) and/or `src/main.rs` (binary); split by feature into modules. Unit tests in `#[cfg(test)] mod tests`, integration tests in `tests/`, runnable samples in `examples/`.
- Multi-crate repos use a workspace; share versions via `[workspace.dependencies]`.

## Async
- Never block inside async code: use `spawn_blocking` for blocking I/O or CPU work. Do not hold a `std::sync::Mutex` guard across an `.await`. Know which futures are cancel-safe before using `select!`.

## Pitfalls
- Strings index by bytes, not chars: slice only on char boundaries.
- Integer overflow panics in debug and wraps in release: use `checked_*`/`saturating_*` for untrusted math.
- Large `enum` variants bloat every value: box the big ones.
- Deadlocks from inconsistent lock order; prefer message passing for shared state.

## Before finishing
Run fmt, clippy and tests; confirm no new warnings and that public items have docs.
