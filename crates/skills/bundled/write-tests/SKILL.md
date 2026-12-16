---
name: write-tests
description: How to write good automated tests that are focused, readable and reliable. Use when asked to add tests, improve coverage, reproduce a bug with a test, or review test quality.
---

# Writing tests

## Process
1. Find how the project runs tests (look at the build files, CI config, existing tests) and match its framework, naming and layout.
2. Read the code under test and list behaviors: the happy path, boundaries, error cases, and any bug being fixed.
3. For a bug fix, write the failing test first, see it fail for the right reason, then fix.

## Good tests
- One behavior per test, named for the behavior (`rejects_empty_name`, not `test1`). Structure as arrange, act, assert.
- Assert on outcomes, not implementation details. Prefer a few meaningful assertions over many trivial ones.
- Cover boundaries: empty, one, many, maximum, invalid, duplicate, unicode, negative numbers, time zones.
- Keep tests independent and deterministic: no shared mutable state, no reliance on ordering, wall-clock time, randomness without a seed, or the network. Inject clocks and random sources.
- Use real objects where cheap; use fakes/mocks at true boundaries (network, disk, time). Do not mock the thing under test.
- Table-driven/parameterized tests for many similar cases.

## Avoid
- Tests that pass when the code is broken (no assertion, over-broad `catch`, asserting on the mock itself).
- Snapshot or golden files nobody reviews; sleeping to wait for async work (wait on a condition instead).
- Editing production code just to make it testable without saying so.

## Finish
Run the whole relevant test suite, confirm the new tests fail when the behavior is broken (mutate the code briefly) and pass otherwise, and report what you covered and what you did not.
