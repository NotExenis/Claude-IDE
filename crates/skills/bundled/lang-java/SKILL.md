---
name: lang-java
description: Java conventions, build tooling (Maven and Gradle) and common pitfalls. Use when writing, reviewing, debugging or refactoring Java code, or when working in a Maven or Gradle project.
---

# Java

## Workflow
- Detect the build tool (`pom.xml` -> Maven, `build.gradle(.kts)` -> Gradle) and prefer the wrapper (`./mvnw`, `./gradlew`).
- Maven: `./mvnw -q test`, `./mvnw verify`. Gradle: `./gradlew test`, `./gradlew build`.
- Match the project's Java version (check `maven.compiler.release` / toolchain); use language features that version supports.

## Style
- Follow the project's formatter (Google style or existing). Classes are `UpperCamelCase`, methods and fields `lowerCamelCase`, constants `UPPER_SNAKE_CASE`.
- Prefer immutability: `final` fields, records (Java 16+) for data carriers, `List.of`/`Map.of`. Use `Optional` for return values, not fields or parameters.
- Use try-with-resources for anything `AutoCloseable`. Catch specific exceptions; never swallow them; wrap with context and keep the cause.
- Use `equals`/`hashCode` together; compare strings with `equals`, never `==`.

## Layout
- Standard layout: `src/main/java`, `src/main/resources`, `src/test/java`; package names mirror directories. Tests with JUnit 5; mocks with Mockito only where a real collaborator is impractical.

## Pitfalls
- `NullPointerException`s from unchecked nulls: validate at boundaries (`Objects.requireNonNull`).
- Mutating collections while iterating (`ConcurrentModificationException`); unbounded caches/leaks via static collections.
- `SimpleDateFormat` is not thread-safe: use `java.time`.
- Blocking calls on shared pools; forgetting to close streams/connections; integer overflow on `int` arithmetic.

## Before finishing
Run the build's test task and make sure it compiles without new warnings.
