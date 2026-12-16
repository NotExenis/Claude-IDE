---
name: lang-sql
description: SQL query, schema and migration guidance across PostgreSQL, MySQL and SQLite. Use when writing, reviewing or optimizing SQL, designing tables, writing migrations, or debugging slow queries.
---

# SQL

## Writing queries
- Name columns explicitly; avoid `SELECT *` outside ad-hoc exploration. Qualify columns with table aliases in joins.
- Use explicit `JOIN ... ON`; prefer `LEFT JOIN` only when missing rows are meaningful. Filter early; use `EXISTS` for existence checks instead of `COUNT(*) > 0`.
- Always use parameterized queries from application code. Never build SQL by string concatenation with user input.
- Be deliberate about `NULL`: `NULL = NULL` is not true; use `IS NULL`, `COALESCE`, and remember aggregates ignore nulls.
- Add a deterministic `ORDER BY` whenever order matters (and for pagination, order by a unique key).

## Schema design
- Every table gets a primary key. Use foreign keys, `NOT NULL`, `UNIQUE` and `CHECK` constraints to let the database enforce rules.
- Pick precise types: integers for ids, `numeric/decimal` for money (never float), timestamps with time zone for instants.
- Index columns used in `WHERE`, `JOIN` and `ORDER BY`; composite index column order should follow selectivity and query shape. Do not over-index write-heavy tables.

## Migrations
- Make migrations small, ordered and reversible when possible. Avoid long locks on big tables: add nullable columns first, backfill in batches, then add constraints. Never edit a migration that has shipped.

## Performance
- Look at the plan (`EXPLAIN` / `EXPLAIN ANALYZE`) before guessing. Watch for sequential scans on large tables, functions on indexed columns (defeats the index), implicit type casts, and N+1 query patterns in application code.

## Dialect notes
- Check which engine is in use: `LIMIT/OFFSET` vs `FETCH`, `ILIKE` (Postgres), `AUTO_INCREMENT` vs `SERIAL`/identity, upsert syntax (`ON CONFLICT` vs `ON DUPLICATE KEY`), and SQLite's loose typing.
