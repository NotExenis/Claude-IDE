---
name: git-commit
description: Git commit and branch hygiene, and how to write clear commit messages. Use when asked to commit changes, write a commit message, split work into commits, or prepare a branch for review.
---

# Git commits

## Before committing
- Run `git status` and `git diff` (and `git diff --staged`). Read what you are about to commit.
- Stage deliberately (`git add -p` or named files), not `git add -A` blindly. Never commit secrets, credentials, `.env` files, build output or large generated files; check `.gitignore`.
- Run the project's tests/linters first.

## One logical change per commit
- Split unrelated changes (refactor, formatting, feature, fix) into separate commits so each builds and tests on its own.

## Message format
- Subject line: imperative mood, about 50 characters, no trailing period (`Fix crash when config is empty`). Follow the repo's convention if it uses prefixes (e.g. Conventional Commits: `fix(parser): ...`).
- Blank line, then a body wrapped at ~72 columns explaining **why** the change was made and any trade-offs, not a line-by-line restatement of the diff.
- Reference issues or tickets in the footer (`Fixes #123`).

## Safety
- Do not rewrite shared history: no force-push to shared branches, no `reset --hard` or `clean -fd` without being sure nothing is lost. Prefer new commits (`git revert`) over rewriting published ones.
- Do not skip hooks (`--no-verify`) unless explicitly told to.
- Only commit or push when the user asks.

## Branches and review
- Keep branches focused and rebased or merged per team practice. Write a PR description with what changed, why, how it was tested, and anything reviewers should look at first.
