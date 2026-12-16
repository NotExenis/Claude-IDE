---
name: lang-shell
description: Safe, portable Bash and POSIX shell scripting. Use when writing, reviewing or debugging shell scripts, one-liners, CI steps, or Makefile recipes.
---

# Shell (Bash / POSIX sh)

## Script header
- Start Bash scripts with `#!/usr/bin/env bash` and `set -euo pipefail`. Use `#!/bin/sh` only for genuinely POSIX scripts (no arrays, no `[[ ]]`).
- Run `shellcheck` on scripts and fix what it reports; format with `shfmt` if the repo uses it.

## Quoting and expansion
- Quote every expansion: `"$var"`, `"$@"`, `"$(cmd)"`. Unquoted variables split on whitespace and glob.
- Use `$(...)`, not backticks. Use `[[ ... ]]` in Bash, `[ ... ]` in POSIX. Use arrays for lists of arguments instead of building strings.
- Provide defaults and require values explicitly: `${VAR:-default}`, `${VAR:?message}`.

## Robustness
- Use `trap 'cleanup' EXIT` for temp files; create them with `mktemp`. Check commands exist with `command -v tool >/dev/null`.
- Prefer `printf` over `echo` for anything with escapes or user data. Read files line by line with `while IFS= read -r line`.
- Be careful with destructive commands: never `rm -rf "$dir/"` when `$dir` might be empty (use `${dir:?}`). Prefer `--` to end options when handling arbitrary filenames.
- Use `find -print0 | xargs -0` or `find -exec` for filenames with spaces/newlines.

## Pitfalls
- A pipeline's status is the last command's unless `pipefail` is set; `set -e` does not trigger inside `if`/`&&` conditions.
- `local` declarations mask exit codes (`local x=$(cmd)`): declare, then assign.
- Word splitting/globbing on unquoted variables; `cd` failing silently (`cd dir || exit 1`).
- Portability differences: GNU vs BSD `sed`, `date`, `readlink`; check before relying on flags.

## When not to use shell
If the script needs data structures, JSON handling, or grows past ~100 lines, consider Python or another real language.
