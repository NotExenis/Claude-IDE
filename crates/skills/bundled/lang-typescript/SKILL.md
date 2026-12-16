---
name: lang-typescript
description: TypeScript and JavaScript conventions, tooling and pitfalls for Node and browser projects. Use when writing, reviewing, debugging or refactoring .ts, .tsx, .js or .jsx code, or when working in a package.json project.
---

# TypeScript / JavaScript

## Workflow
- Detect the package manager from the lockfile (`pnpm-lock.yaml`, `yarn.lock`, `package-lock.json`, `bun.lockb`) and use only that one.
- Read `package.json` scripts first; use them (`test`, `lint`, `build`, `typecheck`) instead of guessing commands.
- Type-check with `tsc --noEmit` (or the project's script) in addition to running tests.

## Style
- Prefer TypeScript with `strict` on. Avoid `any`: use `unknown` and narrow, or model the shape with `interface`/`type`. Use discriminated unions for variants and `as const` for literals.
- `const` by default, `let` when needed, never `var`. Use `===`. Prefer `async`/`await` over raw promise chains; always handle rejections.
- Prefer ES modules (`import`/`export`). Keep modules small; avoid circular imports.
- Validate untrusted data at the boundary (e.g. with `zod`); types do not exist at runtime.

## Layout
- `src/` for code, tests beside code (`*.test.ts`) or in `tests/`, config in `tsconfig.json`, linter config (`eslint`/`biome`) and formatter (`prettier`) as the repo defines them.

## Pitfalls
- `==` coercion surprises; `NaN !== NaN`; floating-point money (use integers or a decimal library).
- Mutating shared objects/arrays; forgetting that `Array.prototype.sort` mutates.
- Unhandled promise rejections and missing `await` in loops (`forEach` does not await).
- `this` binding in callbacks; stale closures in React hooks (check dependency arrays).
- Time zones and `Date` parsing: use ISO strings or a date library.

## Before finishing
Run type-check, lint and tests using the project's scripts.
