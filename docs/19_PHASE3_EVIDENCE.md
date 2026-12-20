# Phase 3 Evidence — SQLite Persistence

- **Date:** 2026-12-16
- **Task:** Phase 3 from `docs/09_IMPLEMENTATION_PLAN.md` (SQLite schema and
  migrations, repository functions with parameterized queries, persistence of
  project, scan run, file metadata, dependencies, findings, parse state, and
  versions, state transitions, project deletion behavior, restart survival).
- **Status:** complete on Linux against synthetic fixtures. At Phase 3
  completion there was no Tauri scan IPC, product UI, or report export
  (Phases 4–5); Phase 4 has since landed (see `docs/20_PHASE4_EVIDENCE.md`).
  Report export remains unimplemented.
- **Environment:** same user-local Rust 1.100.1 toolchain recorded in
  `docs/15_PHASE0_PREFLIGHT.md`; rusqlite 0.44.0 with the `bundled` feature
  (libsqlite3-sys 0.41.0 built from source via `cc`).

## 1. Modules added or changed

```text
crates/gridloom-core/src/
  persistence.rs       Database, migrations, project/scan-run repositories,
                        state transitions, report persistence and reload
crates/gridloom-core/migrations/
  0001_initial.sql     schema version 1
crates/gridloom-core/tests/
  persistence.rs       8 integration tests
Cargo.toml / crates/gridloom-core/Cargo.toml   rusqlite workspace dependency
crates/gridloom-core/src/lib.rs              `pub mod persistence;`
```

## 2. Migration and schema summary

- `SCHEMA_VERSION` is 1; migrations run in a transaction and set
  `PRAGMA user_version`.
- A database whose `user_version` is newer than the supported version is
  rejected with `UnsupportedSchema` (forward-incompatible schema is refused).
- Connection setup: `busy_timeout` 5 seconds, `PRAGMA foreign_keys = ON`,
  `PRAGMA trusted_schema = OFF`; foreign-key enforcement is verified after
  setup.
- Tables: `projects`, `scan_runs` (aggregate counts, scope flags,
  version stamps, `error_summary`), `scan_scope_formats`, `scan_discovery`,
  `discovery_limit_hits`, `scanned_files`, `workbooks`, `sheets`,
  `workbook_defined_names` (names only), `workbook_vba_modules` (names only),
  `graph_nodes`, `dependencies`, `findings`, `finding_limitations`,
  `finding_related_nodes`, `scan_coverage_notes`, `scanned_file_coverage_notes`.
- Every child table hangs off `projects`/`scan_runs` through
  `ON DELETE CASCADE`.

## 3. Repository API

- `Database::open(path)` / `open_in_memory()`: open or create, configure, and
  migrate. `open` also recovers leftover `running` scan runs as `failed`
  with a sanitized summary and a `finished_at`.
- Projects: `create_project` (name trimmed, 1–200 chars, no control
  characters; root must be a non-empty absolute UTF-8 path without NUL,
  at most 4096 chars), `get_project`, `list_projects` (limit 1–1000),
  `delete_project` (cascades to all stored scan data).
- Scan runs: `start_scan_run` (requires an existing project; version fields
  validated as non-blank, at most 128 chars, without control characters;
  run starts
  `running`), `get_scan_run`, `list_scan_runs`.
- `finish_scan_run` accepts only a run that is `running` and only a
  completed/partial report. It validates report invariants (totals match
  graph/findings/files/unsupported counts and severity counts) and stores the
  report and all child rows in one transaction; any failure leaves the run
  untouched.
- Terminal transitions: `mark_scan_cancelled` and `mark_scan_failed` only
  work on `running` runs; failure/cancel summaries are sanitized (control
  characters stripped, at most 300 chars).
- `load_scan_report` reconstructs a completed/partial report exactly and
  returns `None` for missing, running, cancelled, or failed runs.

## 4. Privacy boundary

- No raw formula text, defined-name definitions, VBA source, or cell values
  are stored: the schema has no such columns and a test asserts the absence
  of forbidden column names; a byte-level test asserts raw formula strings,
  defined-name definitions, and cell values do not appear in the database
  file.
- The selected project root is stored only on the `projects` table and is
  disclosed for rescanning.
- Only relative file paths, sizes, timestamps, SHA-256 fingerprints,
  sanitized names, counts, graph evidence, and finding text are stored.
- Original workbooks are never modified.

## 5. Tests and commands

```sh
export PATH="$HOME/.cargo/bin:$PATH"
cargo test -p gridloom-core
cargo check --workspace --all-targets
cargo clippy --workspace --all-targets
cargo fmt --all -- --check
npm run check
npm run build
```

Observed results (all on Linux):

| Command | Result |
|---|---|
| `cargo test -p gridloom-core` | 15 unit + 8 persistence + 26 formula + 26 scan-pipeline + 16 workbook-extraction = 91 passed, 0 failed |
| `cargo check --workspace --all-targets` | pass |
| `cargo clippy --workspace --all-targets` | no warnings |
| `cargo fmt --all -- --check` | clean |
| `npm run check` | pass |
| `npm run build` | pass (with Node 26.12.1; Vite 8/rolldown requires Node ≥ 20.12) |

Persistence tests (`crates/gridloom-core/tests/persistence.rs`):

| Test | Verifies |
|---|---|
| `migrations_apply_from_empty_and_preserve_schema_on_restart` | migration from empty DB, reopen stability, pre-existing unrelated tables, and `UnsupportedSchema` for a future `user_version` |
| `schema_contains_no_raw_workbook_content_columns` | no forbidden raw-content columns in any table |
| `interrupted_running_scan_is_recorded_as_failed_on_reopen` | leftover `running` run recovered as `failed` with a sanitized summary; completed runs survive |
| `project_repository_validates_input_and_survives_restart` | input validation, SQL-injection-style project names, restart survival, delete idempotency |
| `finish_scan_run_persists_report_across_restart_and_excludes_raw_content` | report round-trip equality after restart; raw content absent from the database file |
| `state_transitions_keep_cancelled_failed_and_completed_runs_distinct` | terminal transitions, transition errors, sanitized summaries, blank failure rejected |
| `invalid_report_or_constraint_failure_rolls_back_without_partial_data` | invalid reports and constraint failures roll back without partial rows |
| `deleting_project_cascades_all_stored_scan_data_and_keeps_other_projects` | cascade deletes child rows and preserves other projects |

## 6. Residual risks and limitations

- SQLite is a local file; there is no at-rest encryption (documented in
  `docs/04_SECURITY_AND_PRIVACY.md`). Use OS file permissions for the
  database location.
- A database with a newer `user_version` is rejected rather than migrated
  forward; older migrations are never rewritten.
- The selected project root path is stored for rescanning and must be
  disclosed to the user.
- The bundled SQLite build requires a C compiler (`cc`) at build time; no
  system libsqlite3 is required.
