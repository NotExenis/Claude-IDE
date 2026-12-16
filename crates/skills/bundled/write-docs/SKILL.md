---
name: write-docs
description: How to write clear technical documentation: READMEs, how-to guides, API docs and code comments. Use when asked to document code, write or improve a README, explain a design, or review documentation quality.
---

# Writing documentation

## Before writing
1. Decide who reads it and what they want to do afterwards (use it, change it, operate it). Write for that person, not for yourself.
2. Read the code and run the commands you are about to document. Never describe behavior you have not checked.

## Structure
- Start with one or two sentences: what it is and who it is for. Then the quickest path to a working result (install, run, a minimal example).
- Put task-oriented steps in numbered lists, one action per step, each with the exact command and what the reader should see.
- Reference material (options, endpoints, environment variables) goes in tables or lists, in a stable order, each with type, default and an example.
- Explain the why of non-obvious decisions in a short "Design notes" section, not scattered through the steps.

## Style
- Short sentences, active voice, concrete nouns. Define a term once, then use it consistently.
- Examples must be copy-pasteable and correct. Prefer a small realistic example over an abstract one.
- State limits and failure modes honestly: what is not supported, what the common errors mean and how to fix them.
- No marketing language, no filler ("simply", "just", "obviously").

## Code comments
- Comment the reason, constraint or surprise, not what the line already says. Keep comments next to the code they describe and delete them when the code changes.
- Public items get a doc comment with purpose, inputs, outputs, errors and one example when it helps.

## Finish
Re-read as a newcomer: can they succeed using only this text? Fix broken links and stale commands, and say what you verified and what you did not.
