---
name: review-code
description: A structured code review checklist covering correctness, security, tests and maintainability. Use when asked to review a diff, pull request, file or change, or to check code before merging.
---

# Code review

Review the change as it is, not as you would have written it. Read the whole diff first, then go through these in order and report only things that matter.

## 1. Correctness
- Does it do what the description or task says? Check edge cases: empty input, null/None, zero, huge values, duplicates, unicode, concurrency, time zones.
- Error paths: are failures handled, propagated or logged sensibly? Are resources released on every path?
- Off-by-one errors, wrong comparison operators, shadowed variables, copy-paste mistakes.

## 2. Security
- Untrusted input: validation, escaping, parameterized queries, path traversal, command injection.
- Secrets in code or logs, overly broad permissions, missing authorization checks, unsafe deserialization.

## 3. Tests
- Is new behavior covered, including failure cases? Do the tests actually assert something? Could they pass if the code were broken?

## 4. Design and maintainability
- Right place and right abstraction? Duplication, needless complexity, unclear names, dead code, misleading comments.
- Public API changes: backwards compatibility, documentation, migration notes.

## 5. Performance (only if relevant)
- Hot paths, N+1 queries, unbounded memory, accidental quadratic behavior.

## How to report
- Group findings by severity: **must fix** (bugs, security), **should fix**, **nit**. Point to the file and line, explain the problem and a concrete fix. Say what is good too. If you are unsure, say so rather than guessing.
