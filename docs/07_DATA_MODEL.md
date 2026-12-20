# Data Model and Persistence

## 1. Data principles

- Persist only what is useful to reopen a project and compare scans.
- Keep raw workbook values out of the database by default.
- Store paths relative to the project root for result display; store the root path only when needed to rescan and disclose that fact.
- Store stable rule identifiers and analyzer versions so reports can be interpreted later.
- Distinguish scan facts, user annotations, and derived findings.
- Use migrations from the first persistent version.

## 2. Suggested entities

### `projects`

- `id`: primary key (UUID or integer; choose one and use consistently).
- `name`: user-facing project name.
- `root_path`: selected canonical root, if required for rescan.
- `created_at`, `updated_at`.
- `last_scan_id`: nullable reference or derive from scan history.

### `scan_runs`

- `id`, `project_id`.
- `started_at`, `finished_at`.
- `status`: `running`, `completed`, `partial`, `cancelled`, `failed`.
- `app_version`, `analyzer_version`, `rule_catalog_version`.
- aggregate counts: discovered, supported, completed, unsupported, parse failures, findings.
- `error_summary`: sanitized summary only; do not store raw payloads.

### `scanned_files`

- `id`, `scan_id`, `relative_path`.
- `extension`, `detected_format`, `size_bytes`, `modified_at`.
- `sha256`.
- `parse_status`: `parsed`, `partial`, `unsupported`, `failed`, `skipped`.
- optional sanitized error code/message.
- unique constraint on `(scan_id, relative_path)`.

### `workbooks`

- `id`, `scanned_file_id`.
- sheet count, formula count, defined-name count, VBA presence/module count, and other aggregate metadata.
- A workbook row should not duplicate full raw workbook contents.

### `sheets`

- `id`, `workbook_id`, `name`, `visibility`, `formula_count`, optional dimension metadata.
- unique constraint on `(workbook_id, name)`.

### `dependencies`

- `id`, `scan_id`.
- source node type and stable source reference.
- target node type and stable target reference.
- edge type, resolution status, evidence location, parser/normalization version.
- unresolved references must be representable without inventing a target.

### `findings`

- `id`, `scan_id`, optional `scanned_file_id`.
- `rule_id`, `rule_version`, `category`, `severity`, `confidence`.
- location (relative path, sheet/cell/module when known).
- concise evidence summary, explanation, limitations, suggested follow-up.
- optional stable related dependency/node key.
- No raw formula or source string unless the user explicitly opted into persistence for that feature.

### `finding_annotations` (optional P1)

- `id`, `finding_id`, `status` (`open`, `acknowledged`, `resolved_by_user`, etc.), user note, timestamps.
- Keep status clearly user-authored; do not rewrite analyzer findings based on acknowledgement.

### `golden_master_cases` (later phase)

- `id`, `project_id`, `name`, description, created timestamp.
- serialized input/output schema or file reference using an explicit, validated format.
- Keep raw values optional and disclose they may be sensitive.

### `golden_master_runs` (later phase)

- `id`, `case_id`, run timestamp, imported result set, comparison outcome, diff summary.
- The app compares user-supplied results; it does not run Excel or calculate formulas.

## 3. Relationship sketch

```text
projects 1──N scan_runs
scan_runs 1──N scanned_files
scanned_files 1──0..1 workbooks
workbooks 1──N sheets
scan_runs 1──N dependencies
scan_runs 1──N findings
findings 1──N finding_annotations   (optional)
projects 1──N golden_master_cases   (later)
golden_master_cases 1──N golden_master_runs (later)
```

## 4. Schema and migrations

- Keep SQL migrations in versioned files.
- The initial schema (version 1) is implemented in
  `crates/gridloom-core/migrations/0001_initial.sql`; opening a database whose
  `user_version` is newer than the supported version is rejected with
  `UnsupportedSchema`.
- Each migration must be tested from an empty database and from the immediately previous schema.
- Enable foreign keys explicitly and verify that they are active.
- Use parameterized statements.
- Use transactions around each coherent result batch; avoid one enormous transaction for a long scan if it blocks cancellation or grows the journal excessively.
- On scan cancellation/failure, update `scan_runs.status` accurately and keep already committed per-file outcomes.
- Keep the schema normalized enough to avoid repeated workbook facts per finding, but do not prematurely normalize every parser detail into dozens of tables.

**Phase 5 slice 1 note (2026-12-18):** the workbook/sheet-level dependency
table is derived on demand from the stored graph (`gridloom-core::dependencies`
through `get_dependency_table`); it is not stored as a separate table. Stored
`graph_nodes`/`graph_edges` remain the source of record. See
`docs/21_PHASE5_EVIDENCE.md`.

**Phase 3/4 implementation note (2026-12-17):** completed and partial reports
are written in one transaction at the end of a scan. Cancelled and failed runs
update only `scan_runs.status` and `error_summary` and store no file rows or
report; per-file outcomes completed in memory before cancellation are
discarded rather than committed incrementally. This differs from the
"keep already committed per-file outcomes" expectation above because no
incremental per-file commits exist in this implementation. See D-010 in
`docs/12_DECISIONS_AND_OPEN_QUESTIONS.md`. The desktop app opens
`gridloom.sqlite3` under Tauri's `app_data_dir()` with best-effort Unix
`0700` directory / `0600` file permissions; it is not encrypted at rest.

## 5. IDs and determinism

Use stable domain identifiers for files, sheets, and graph nodes within a scan. Do not rely on `petgraph` node indices as persistent IDs; graph indices are an internal representation. A file can be identified within a scan by normalized relative path plus hash, with care around case sensitivity and renames. Cross-scan identity needs an explicit strategy; do not infer identity solely from filename.

## 6. Retention and deletion

Deleting a project should delete associated scan runs, findings, dependencies, annotations, and golden-master data in a transaction or a documented multi-step process. It should not automatically delete original workbooks. Exported reports are independent files and remain the user's responsibility unless an explicit export-management feature is added.

Show a confirmation dialog summarizing that deleting the project removes the app's stored analysis data but does not delete source workbooks or separately exported reports.

Phase 4 implements this confirmation as an accessible modal in Settings /
Privacy; deletion is rejected while a scan for that project is active and
cascades to all stored rows including the saved root path. Source workbooks
are never touched.

## 7. Report manifest

Each report should have a manifest or header containing:

- project label;
- scan date/time and status;
- application/analyzer/rule-catalog version;
- supported file types and the scope actually examined;
- counts of parsed, partial, failed, unsupported, and skipped files;
- known limitations and unresolved-feature counts;
- whether formula snippets, VBA source, absolute paths, or other sensitive fields were included.

## 8. Avoid these schema shortcuts

- Do not store all findings as one opaque JSON blob.
- Do not store raw formulas and VBA by default just because they are easy to serialize.
- Do not make finding severity a text field with arbitrary strings; use validated enums.
- Do not delete scan history whenever a rescan starts.
- Do not label a cancelled scan as completed.
- Do not serialize internal parser errors with potentially sensitive source strings into user-facing reports.
