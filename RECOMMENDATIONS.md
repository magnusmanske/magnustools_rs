# Recommendations

Code review from 2026-12-08. Clippy (`--all-targets`) is clean. Purely cosmetic issues are left out.
Each section is roughly sorted by impact, most important first. Line numbers refer to commit `6c793f1`.

## P1 — Security and unbounded public requests

### Security
- `src/tools/logger.rs:62-105`: the public, CORS-`*` endpoint creates `logging_tools` rows for any tool name, so the table can be grown without limit. Fix: accept known tools only.

### Unbounded work per public request
- `uploader_distribution.rs:71,79`: uncapped `select_in`/`pages_in_tree` truncate only after loading everything. Fix: use `some_pages_in_tree(.., Some(MAX + 1))`, as `usualsuspects.rs:197` and `redirector.rs:118` already do.

## P3 — Performance

### Repeated work that should be cached or skipped
- `random_out_of_sight.rs:93-100`: `ORDER BY RAND()` over the full set on every request.

### Sequential I/O that should be concurrent (bounded)
- `missingtopics.rs:318-322, 489-497`: `template_links_of` ignores `QUERY_BUDGET`.

