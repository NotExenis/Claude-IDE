---
name: lang-python
description: Modern Python conventions, project layout, typing and tooling. Use when writing, reviewing, debugging or refactoring Python code, or when working in a Python project.
---

# Python

## Workflow
- Use a virtual environment per project (`python -m venv .venv`, or `uv`/`poetry` if the project already does). Never install into the system interpreter.
- Run tests with `pytest`; lint/format with `ruff` (`ruff check`, `ruff format`) or whatever the project configures. Match the repo's existing tools.
- Pin dependencies in `pyproject.toml` (and a lock file if the tool provides one).

## Style
- Follow PEP 8 and the project's formatter. Type-hint public functions and data structures; run `mypy` or `pyright` if configured.
- Prefer `pathlib.Path` over string paths, f-strings over `%`/`format`, `dataclasses` (or `pydantic` if used) over ad-hoc dicts, and `enum.Enum` over magic strings.
- Use context managers (`with`) for files, locks and connections. Use comprehensions and generators, but keep them readable.
- Raise specific exceptions; catch the narrowest type; never use a bare `except:`. Do not swallow errors silently.

## Layout
- `src/<package>/` with `__init__.py`, tests in `tests/`, config in `pyproject.toml`. Entry points via `[project.scripts]`, and `if __name__ == "__main__":` for small scripts.

## Pitfalls
- Mutable default arguments (`def f(x=[])`): use `None` and create inside.
- Late-binding closures in loops; shadowing built-ins (`list`, `id`, `type`).
- Blocking calls inside `async def`; forgetting to `await`.
- Naive datetimes: use timezone-aware `datetime` and UTC for storage.
- Comparing floats with `==`; modifying a list while iterating over it.

## Before finishing
Run the tests and the linter/formatter; make sure new public functions have type hints and docstrings.
