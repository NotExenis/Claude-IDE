---
name: lang-cpp
description: C and C++ conventions, build workflow and safety pitfalls. Use when writing, reviewing, debugging or refactoring C or C++ code, or when working with CMake, Make or Meson projects.
---

# C / C++

## Workflow
- Detect the build system (`CMakeLists.txt`, `Makefile`, `meson.build`). CMake: `cmake -S . -B build -DCMAKE_BUILD_TYPE=Debug && cmake --build build && ctest --test-dir build`.
- Compile with warnings on (`-Wall -Wextra -Wpedantic`) and fix them. Use sanitizers while testing (`-fsanitize=address,undefined`); run `clang-tidy`/`clang-format` if the repo configures them.
- Match the project's language standard (`-std=c++17/20/23`, `-std=c11/c17`).

## Modern C++ idioms
- RAII for every resource; no raw `new`/`delete`: use `std::unique_ptr`/`std::make_unique`, containers, and `std::string`/`std::string_view`.
- Pass by `const&` (or by value for small/moved types); mark things `const`, `constexpr`, `noexcept`, `[[nodiscard]]` where appropriate.
- Prefer `std::span`, `std::optional`, `std::variant`, algorithms and ranges over hand-written loops and sentinel values.
- Follow the rule of zero; if you define one special member, think about all five.

## C specifics
- Check every return value and allocation. Pair each `malloc` with one `free`; set pointers to `NULL` after free. Use `snprintf`, `strncpy`-style bounded functions carefully (ensure termination).

## Pitfalls
- Undefined behavior: out-of-bounds access, use-after-free, signed overflow, uninitialized reads, data races.
- Dangling references to temporaries; iterator invalidation after container modification.
- Slicing polymorphic objects by value; missing `virtual` destructors on bases.
- Header hygiene: include guards/`#pragma once`, no `using namespace` in headers.

## Before finishing
Build clean with warnings enabled, run tests (ideally under sanitizers).
