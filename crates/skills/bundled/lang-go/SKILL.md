---
name: lang-go
description: Go conventions, project layout and the standard toolchain workflow. Use when writing, reviewing, debugging or refactoring Go code, or when working in a Go module.
---

# Go

## Workflow
- `go build ./...`, `go vet ./...`, `go test ./...` (add `-race` for concurrent code). Format with `gofmt`/`goimports`; use `golangci-lint` if the repo has it.
- Manage dependencies with `go mod tidy`; commit `go.mod` and `go.sum`.

## Idioms
- Accept interfaces, return concrete types; keep interfaces small and define them where they are used.
- Handle every error: `if err != nil { return fmt.Errorf("doing X: %w", err) }`. Wrap with `%w`; inspect with `errors.Is`/`errors.As`. No panics for ordinary failures.
- Pass `context.Context` as the first parameter of anything that does I/O or can block; honor cancellation.
- Make the zero value useful. Prefer composition over inheritance-like embedding tricks.
- Table-driven tests with subtests (`t.Run`); use `t.Helper()` in helpers.

## Layout
- Module at the repo root; `cmd/<app>/main.go` for binaries, `internal/` for private packages, packages named by what they provide (short, lowercase, no underscores).

## Concurrency
- Start goroutines only when you know how they end. Close channels from the sender; guard shared state with `sync.Mutex` or use channels deliberately. Use `errgroup` to run and wait on groups of goroutines.

## Pitfalls
- Loop-variable capture in goroutines (pre Go 1.22 semantics) and `defer` inside loops.
- Nil-map writes panic; nil interface vs interface holding a nil pointer.
- Slices share backing arrays: `append` can alias; copy when you need independence.
- Ignoring `rows.Close()` / `resp.Body.Close()`.

## Before finishing
Run `gofmt`, `go vet`, and `go test ./...`.
