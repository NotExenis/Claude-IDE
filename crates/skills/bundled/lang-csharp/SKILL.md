---
name: lang-csharp
description: C# and .NET conventions, dotnet CLI workflow and pitfalls. Use when writing, reviewing, debugging or refactoring C# code, or when working in a .NET solution or project.
---

# C# / .NET

## Workflow
- Use the `dotnet` CLI: `dotnet build`, `dotnet test`, `dotnet run --project <proj>`, `dotnet format`. Check the target framework in the `.csproj` (`<TargetFramework>`) and use features it supports.
- Respect `.editorconfig` and analyzers; treat new warnings as work to fix. Nullable reference types (`<Nullable>enable</Nullable>`) should stay on: do not silence with `!` without a reason.

## Style
- `PascalCase` for types, methods and properties; `camelCase` for locals and parameters; `_camelCase` for private fields if the repo does that; interfaces start with `I`.
- Prefer records for immutable data, `async`/`await` end to end (suffix `Async`, return `Task`/`ValueTask`), LINQ for queries (but avoid multiple enumeration), and `using` declarations for `IDisposable`.
- Use dependency injection (constructor injection) rather than static state. Pass `CancellationToken` through async APIs.
- Validate arguments with `ArgumentNullException.ThrowIfNull` and friends. Throw specific exceptions; do not catch `Exception` unless you rethrow or log at a boundary.

## Pitfalls
- `async void` (except event handlers); blocking on tasks with `.Result`/`.Wait()` (deadlocks); fire-and-forget without error handling.
- Deferred LINQ execution surprises; modifying a collection while enumerating it.
- `DateTime` vs `DateTimeOffset` and time zones; culture-sensitive string comparison and formatting (use `StringComparison`, `CultureInfo.InvariantCulture`).
- EF Core: N+1 queries, tracking when not needed (`AsNoTracking`), migrations not committed.

## Before finishing
Run `dotnet build` and `dotnet test` with no new warnings.
