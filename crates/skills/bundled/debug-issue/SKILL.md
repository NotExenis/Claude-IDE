---
name: debug-issue
description: A disciplined way to find and fix a bug: reproduce, narrow down, form and test hypotheses, fix the cause and prove it. Use when asked to debug, investigate a failure or crash, or explain why something behaves unexpectedly.
---

# Debugging

## Process
1. **Reproduce.** Get a reliable, minimal way to trigger the problem (a command, an input, a failing test). If you cannot reproduce it, say so and gather what you need (logs, versions, steps) before guessing.
2. **Read the evidence.** Read the full error, stack trace and recent log lines. Note the first failure, not just the last.
3. **Narrow down.** Bisect: which input, which commit, which layer, which component. Check that the assumptions in play are true by printing or inspecting values rather than assuming.
4. **Hypothesize and test.** State one specific hypothesis at a time and a check that would disprove it. Change one thing per experiment.
5. **Fix the cause.** Fix the underlying defect, not the symptom. Ask what other places share the same flaw.
6. **Prove it.** Add a regression test that fails without the fix and passes with it, then run the wider test suite.

## Habits
- Prefer the simplest explanation that fits all the evidence; recheck the "impossible" parts (config, environment, stale builds or caches).
- Keep a short list of what you tried and what each result ruled out, so you do not loop.
- Remove temporary logging and debug code before finishing.
- Do not make unrelated changes while debugging.

## Report
Say what the bug was, why it happened, what you changed, how you verified it, and any remaining risk or related issue you noticed but did not change.
