---
name: refactor-safely
description: How to restructure code without changing behavior, in small verified steps. Use when asked to refactor, clean up, rename, extract, simplify or reorganize code, or to pay down technical debt.
---

# Refactoring safely

## Before you start
1. Confirm what "same behavior" means here: find the existing tests, or write characterization tests that pin down the current behavior of the code you will touch.
2. Run the tests and the build first, so you know the baseline is green.
3. State the goal in one sentence (for example "split this 600-line function by responsibility"). Do not mix refactoring with feature work or bug fixes.

## Steps
- Work in small steps, each leaving the code compiling and the tests passing. Run them after every step.
- Prefer mechanical, well-understood moves: rename, extract function or module, inline, move, replace a magic value with a named constant, remove dead code.
- Change structure or behavior, never both in the same step. If you find a bug, note it and fix it separately.
- Keep public interfaces stable unless the task says otherwise; if you change one, update every caller and say so.
- Match the project's existing style and conventions instead of introducing new ones.

## Judgment
- Make it simpler, not just different: fewer concepts, clearer names, less duplication, shallower nesting. Stop when the next change would not clearly help the reader.
- Do not add abstractions for hypothetical future needs.

## Finish
Run the full tests, build and linters. Summarize what moved where and why, confirm that behavior is unchanged, and list anything you deliberately left alone.
