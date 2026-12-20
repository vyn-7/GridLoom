# Security and Privacy Requirements

These requirements are mandatory. A workbook analyzer receives untrusted files that can contain confidential business logic, malformed archives, crafted metadata, and executable macro code. Its security boundary must be defined before feature work.

## 1. Security goals

1. Never execute the workbook's embedded code or connections.
2. Never modify the original workbook.
3. Prevent a crafted file or directory tree from exhausting memory/disk or crashing the whole app.
4. Prevent workbook-controlled strings from executing as HTML/JavaScript in the report or UI.
5. Keep analyzed content local and minimize persistence.
6. Keep the Tauri frontend's OS permissions narrow.
7. Make scan scope, errors, and limits visible to the user.

## 2. Trust boundaries

- **User-selected local files:** untrusted input, even if supplied by a customer or colleague.
- **Rust parser:** processes untrusted inputs; it must have resource limits and tests.
- **WebView frontend:** trusted only for presentation, not for authorization or path validation.
- **Tauri IPC:** a trust boundary. Validate request DTOs and authorize each action in Rust.
- **SQLite database:** local but may contain confidential paths, metadata, formula relationships, and findings.
- **Export files:** can reveal workbook names and structure; HTML output can also be opened outside the app and must be escaped.
- **Third-party libraries:** potential supply-chain and parser risk; pin versions through lockfiles and review updates.

## 3. File access and path policy

- Folder selection uses a native dialog.
- Rust canonicalizes and validates the chosen root before scanning.
- Skip symlinks and special files by default.
- Do not follow symlinks to paths outside the selected root.
- Apply directory depth, entry count, supported file count, and file-size limits.
- Validate that every candidate path belongs to the approved scan scope after canonicalization.
- Store relative paths for display where possible. If the absolute root is stored for rescanning, disclose it and provide project deletion.
- Never accept an arbitrary output path from an untrusted frontend payload without validation and a user-selected destination.
- Do not overwrite an existing report without an explicit confirmation.

Phase 2 implementation (`crates/gridloom-core/src/traverse.rs`): discovery canonicalizes
the root, walks entries in sorted order, skips symlinks and special files
without following them, verifies candidate canonical paths stay under the
canonical root, enforces entry/file/depth/skip-record limits, and reports every
skip or limit as a coverage note with partial scan status. Report paths are
relative with forward slashes; non-UTF-8 paths are lossily rendered and counted
as a coverage gap. Absolute paths never enter report DTOs.

Phase 4 desktop boundary (`src-tauri/src/lib.rs`): creating a project accepts
a path from the native folder dialog (or from the frontend payload), rejects
empty, relative, or NUL-containing paths, canonicalizes it, requires an
existing directory, and stores only a UTF-8 canonical path. Every scan
re-reads the saved project root and runs the same validation again. Rust never
accepts an output path or arbitrary filesystem read/write request from the
frontend, and the frontend has no filesystem plugin permission.

## 4. Archive and parser safety

Modern Excel formats are container packages. Treat their archives and XML as attacker-controlled.

- Enforce compressed file size, declared/uncompressed total size where obtainable, entry count, per-entry size, XML/text length, formula length, module length, and aggregate cell/row limits.
- Avoid unbounded `read_to_string` or whole-archive decompression for unknown-sized members.
- Reject path traversal entries and never extract workbook archive members to arbitrary filesystem locations. Prefer reading needed members in memory under limits.
- Use checked arithmetic for counts and allocation sizing.
- Handle parser panics as defects to fix; where feasible, contain per-file errors so one bad workbook does not end the project scan.
- Do not automatically retry a maliciously large file with higher limits.
- Make limits explicit in documentation and errors. Limits can be tuned after tests and real-workbook trials, but never removed without an alternative resource model.

Phase 2 implementation (`crates/gridloom-core/src/archive.rs`, `fingerprint.rs`,
`workbook.rs`, `scan.rs`):

- Supported workbook files are fingerprinted with streaming SHA-256 under the
  64 MiB file cap before inspection; the fingerprint is rechecked afterwards
  and a changed source becomes `partial` with `source_changed_during_scan`.
- Before calamine opens a package, the ZIP central directory is checked for
  entry count (20,000), checked sum of declared uncompressed bytes (512 MiB),
  and per-entry compression ratio (1,000). Errors are short, sanitized, and
  contain no member names or workbook content.
- `vbaProject.bin` entries are located by raw entry-name bytes (case-insensitive
  basename, so non-UTF-8 path prefixes cannot bypass preflight) and decompressed
  once to `io::sink()` through a `cap + 1` reader (16 MiB cap). Oversized or
  unreadable VBA entries are skipped and reported; they are not handed to
  `calamine::vba_project()`.
- Adapter limits cover sheets (512), formula cells (200,000), formula length
  (8,192 chars), defined names (65,536), and VBA module list (512). Truncation
  and limit hits are explicit warnings/findings, never silent.
- Parsing failures are isolated per file. The report's generic parse-failure
  message intentionally does not echo parser XML/error payloads.
- Archive members are never extracted to disk. Source files are opened
  read-only and before/after tests confirm fixture bytes do not change.
- **Residual risk:** `ZipArchive::new` parses the central directory after only
  the source-file size cap; calamine's XML/cell allocations are not proven
  memory-bounded for hostile archives within that cap. Non-VBA archive members
  are not individually decompressed by our preflight. See
  `docs/18_PHASE2_EVIDENCE.md`.

## 5. Code-execution prohibition

Never:

- invoke Microsoft Excel, LibreOffice, Wine, or another office application to execute macros as part of a scan;
- call `Shell`, `Command`, PowerShell, bash, JavaScript, Python, or any other execution facility based on workbook content;
- evaluate formulas using a third-party spreadsheet engine in the analyzer;
- open external workbook URLs or external data connections;
- auto-open source workbooks or launch embedded objects;
- execute VBA to “test” whether it works.

Static source inspection is permitted, but all extracted content remains data. A warning about a possible side effect is not a behavioral guarantee.

## 6. Data minimization and retention

Default persistent data may include:

- user-created project name;
- chosen root path if rescanning requires it;
- relative file paths, size, timestamp, SHA-256 fingerprint;
- sheet names/visibility, formula counts, references, graph edges, findings, parse errors, scan status, version numbers;
- user notes and acknowledgements if implemented.

Do not persist by default:

- all cell values;
- raw formula text;
- full VBA module source;
- credentials, connection passwords, tokens, or embedded data extracts;
- entire workbook packages;
- workbook data in logs or telemetry.

Phase 2 report privacy (`crates/gridloom-core/src/domain.rs`, `scan.rs`): the scan
report DTO includes relative paths, sizes, modification times, SHA-256,
sheet/module/defined-name names, counts, graph node IDs/labels derived from
workbook and reference text, findings with safe evidence text, and coverage
notes. It excludes cell values, raw formula text, defined-name definitions,
VBA source, and absolute paths, and its `scope` object explicitly sets
`raw_formula_text_included`, `vba_source_included`, and
`absolute_paths_included` to `false`. Workbook-controlled sheet names, module
names, and normalized external book tokens are still present as untrusted
display strings and must be escaped by any renderer. The Phase 2 test suite
asserts that raw formula strings, defined-name definitions, VBA source, and
absolute paths do not appear in serialized report JSON.

Because paths, formula references, names, and findings can still reveal business structure, treat SQLite and reports as confidential user data. Do not claim at-rest encryption. Use OS file permissions and document where the database lives. Provide a clear “delete project and its stored scan data” action. Explain that exported reports are separate files and must be deleted by the user if needed.

Phase 3 persistence (`crates/gridloom-core/src/persistence.rs`,
`crates/gridloom-core/migrations/0001_initial.sql`): the schema version 1
migration creates `projects`, `scan_runs` (with per-run aggregate counts,
scope flags, version stamps, and a sanitized `error_summary`), and child
tables for files, workbooks, sheets, defined-name names, VBA module names,
graph nodes/edges, findings, limitations, related nodes, and coverage notes.
All statements are parameterized; foreign keys are enforced and
`trusted_schema` is off; write batches run in transactions; a database with
a `user_version` newer than the supported version is rejected. Opening a
database recovers `running` runs as `failed` with a sanitized summary. The
schema contains no raw formula, defined-name definition, VBA source, or cell
value columns (asserted by tests), and the selected project root is stored
only on the `projects` table and disclosed for rescanning.

Phase 4 privacy boundary (`src-tauri/src/lib.rs`, `src/App.tsx`,
`src/components/SettingsView.tsx`): the local database is opened at Tauri's
`app_data_dir()/gridloom.sqlite3`. On Unix the app data directory is
best-effort `0700` and the database file best-effort `0600`; permission calls
are ignored if they fail. SQLite may create transient journal/WAL files beside
the database; the `0700` directory is the main best-effort protection for those
sibling files. The same app data directory also holds WebView cache/state
files created by the system WebView. The database is encrypted at rest with SQLCipher
(key file beside the database, first-run generated, legacy plaintext databases are
migrated in place on first keyed open via `sqlcipher_export`); the key file's presence
means the protection covers casual copying, not a compromised user account.
Scan events contain only IDs, stage labels, counts, the current
relative path, terminal status, and the sanitized error summary. The selected
project root path and database path are displayed in the UI and disclosed in
Settings; reports continue to exclude absolute paths. Raw cell values, formula
text, defined-name definitions, and VBA source remain absent from persisted
data and events. The UI provides a confirmed project-deletion action that
removes stored rows (and the saved root path) through the Phase 3 cascade
without touching source workbooks.

## 7. Network policy

The scanner core makes no network calls. The MVP must not include analytics, usage telemetry, remote error reporting, remote model calls, URL fetching, external link checking over the network, cloud sync, or automatic updates. Package managers may access the network during developer installation/build, but runtime scanning must work offline.

If a later feature proposes network access, it requires a written decision in `docs/12_DECISIONS_AND_OPEN_QUESTIONS.md`, a threat-model update, a clear consent UI, and proof that the core analyzer still works without it.

Phase 4: the Tauri capability grants no network, filesystem, shell, or HTTP
plugin permissions. The production CSP allows `connect-src` only for Tauri IPC
(`ipc:` and `http://ipc.localhost`); the dev CSP adds only the local Vite dev
server endpoints. The frontend makes no external requests, and no runtime
update or telemetry code exists.

## 8. Tauri hardening

- Use the least-privilege capability set; define a named capability rather than enabling a broad default.
- Only grant the permissions required for native dialogs and chosen export workflow.
- Avoid granting broad filesystem access to the frontend.
- Do not expose generic shell/process plugins.
- Keep remote origins disabled; load only bundled assets in the shipped app.
- Configure a restrictive Content Security Policy appropriate for the build. Do not add `unsafe-eval` or broad remote `connect-src` allowances merely to silence errors.
- Avoid multiple windows unless required; do not create privileged windows from frontend-controlled content.
- Validate all Rust commands independently of frontend validation.
- Keep third-party plugins to a minimum and audit their permissions.

Phase 4 implementation and security review (2026-12-17; details in
`docs/20_PHASE4_EVIDENCE.md`):

- The main-window capability `src-tauri/capabilities/default.json` grants only
  `core:event:allow-listen`, `core:event:allow-unlisten`, and
  `dialog:allow-open`. The Phase 0 `core:default` set was removed during this
  review. No filesystem, shell, HTTP, updater, path, window, webview, app,
  resource, menu, tray, image, frontend event-emit, or save-dialog permission
  is granted. Regenerated `src-tauri/gen/schemas/` files were reviewed and
  reflect this capability plus the dialog plugin.
- The folder picker uses `tauri-plugin-dialog` 2.9.0 with its default
  features; only `tauri_plugin_dialog::init()` is registered. The dialog crate
  pulls `tauri-plugin-fs` as a compile dependency for scope types, but this
  app does not initialize the fs plugin, grant any fs permission, or configure
  an asset protocol, so the WebView has no filesystem read/write command. The
  path returned by the picker is revalidated and canonicalized by Rust before
  storage or scanning.
- Production CSP:
  `default-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; font-src 'self'; connect-src ipc: http://ipc.localhost`.
  `devCsp` additionally allows only the local Vite WebSocket/HTTP endpoints on
  `localhost:5173`. No `unsafe-eval`, inline script, `blob:`, `data:` script,
  or remote origin is allowed. `style-src 'unsafe-inline'` is a scoped
  exception for the single React inline width style used in
  `src/components/ScanProgressPanel.tsx`; remove it if that style is replaced.
- Eight typed commands are registered in `src-tauri/src/lib.rs`; each takes
  no arguments, a positive numeric ID, or validated strings/paths on the Rust
  side and returns finite typed DTOs. Errors use a `{ code, message }` shape
  with short, fixed, or sanitized messages. The WebView is not trusted for
  authorization. Tauri's custom
  `invoke_handler` commands are callable from the bundled local main window by
  default; if multiple windows, remote origins, or untrusted pages are ever
  introduced, restrict command access explicitly and re-review this boundary.
- Background scan workers run outside the state mutex; database access and
  active-scan registration share the mutex. Deleting a project or starting a
  duplicate scan is rejected while a scan for that project is active.
  Cancellation stops scheduling new work and is rechecked under the state
  mutex before saving; cancelled and failed runs store no report. Interrupted
  `running` runs are recovered as `failed` on database open (Phase 3).
- The frontend listens only to `scan-progress` and `scan-finished` and cannot
  emit events. UI state is guarded by scan ID and report loading state so stale
  reports or out-of-order events are not shown as current results.

## 9. Frontend and report injection

- Workbook content is untrusted text.
- Never use `dangerouslySetInnerHTML` for workbook-derived content.
- Do not embed scripts sourced from workbook data.
- The product exports CSV only (D-008, amended 2026-12-20: no HTML artifacts).
  If HTML output is ever reintroduced, report templates must escape all
  workbook names, formulas, sheet names, source excerpts, paths, and notes,
  ship no scripts or external resources, and pass a security review first.
- CSV exports must neutralize spreadsheet formula injection for fields beginning with values such as `=`, `+`, `-`, or `@` when opened in spreadsheet software. Document any reversible escaping applied.
- Avoid leaking full absolute paths in exported reports by default; allow relative paths with optional explicit path inclusion.

Phase 4 UI status (2026-12-17, updated for the native Slint shell): all project
names, paths, sheet/module/name data, findings, and error summaries are
rendered as plain Slint `Text` elements; the UI contains no HTML rendering,
no `eval`, and no remote URL. The Phase 4 fixture smoke test rendered the
fixture's `<script>alert(1)</script>` sheet name literally as text with no
executed content. Phase 5 CSV export (2026-12-20) implements the
formula-injection defense with tests (`crates/gridloom-core/tests/export.rs`);
HTML output was removed per D-008 before any HTML export shipped to users.

## 10. Database safety

- Use parameterized SQL statements.
- Apply foreign keys and schema migrations.
- Bound database result sets and text sizes.
- Do not trust imported/exported project bundles; if bundle import is later added, treat it as untrusted archive input and add separate limits/tests.
- Make deletion transactional where appropriate and handle partial deletion errors clearly.
- Do not log sensitive SQL payloads or raw data.

## 11. Cancellation, crash, and errors

- Cancellation must not leave the UI showing “complete.”
- A partially scanned project must be marked partial/cancelled and distinguish completed files from skipped/failed files.
- Error messages should include a safe relative path and short cause, not raw memory dumps or complete source strings.
- Internal diagnostic logs, if implemented, must be opt-in/local and redact sensitive values by default.

Phase 4 scan cancellation and recovery (`crates/gridloom-core/src/scan.rs`,
`crates/gridloom-core/src/traverse.rs`, `src-tauri/src/lib.rs`,
`crates/gridloom-core/tests/scan_progress.rs`): cancellation is checked before
discovery, during traversal, between workbooks, and before saving.
Cancellation during discovery discards partial discovery; cancellation between
files stops scheduling and reports seen/completed counts; cancellation
requested before saving wins under the state mutex over persistence. Cancelled
and failed runs record terminal status and a sanitized summary and never store
or display a report as complete. A missing or inaccessible saved root becomes
a failed run with a short summary. Interrupted `running` runs are marked
`failed` on the next database open (Phase 3). Completed and partial reports are
written in one transaction at the end of the scan; per-file results are not
persisted incrementally for cancelled or failed runs (documented in
`docs/07_DATA_MODEL.md` and D-010 in `docs/12_DECISIONS_AND_OPEN_QUESTIONS.md`).

## 12. Security acceptance checklist

- [x] Scan source hashes before/after and verify originals unchanged (Phase 2 tests).
- [x] Test traversal and symlink escape (Phase 2 tests).
- [x] Test archive bombs, huge entry counts, oversized formula/module text, malformed XML, invalid paths, and truncated files (Phase 2 `scan_pipeline.rs` / `workbook_extraction.rs`; hostile XML depth remains parser-limited).
- [x] Test workbook-derived names containing HTML/script payloads in the UI (core test `workbook_controlled_strings_remain_plain_data`; Phase 4 fixture report/browser smoke rendered the `<script>alert(1)</script>` sheet name as literal text with no script element or alert). Cell values are not stored or displayed by default.
- [x] No HTML export exists (removed 2026-12-20 per D-008 before release; the CSV export is the only artifact, tested for injection defense).
- [x] Test CSV formula injection cases (Phase 5 `export.rs`: `csv_defuses_formula_injection_prefixes` verifies `=`, `+`, `-`, `@` prefixes are defused with a leading quote; `csv_quotes_fields_containing_commas_quotes_and_newlines` verifies RFC 4180 quoting).
- [x] Test cancellation and interrupted scans (Phase 4 `scan_progress.rs` four tests; desktop scan-lifecycle/cancel tests; Phase 3 `interrupted_running_scan_is_recorded_as_failed_on_reopen`).
- [x] Confirm no network requests are made during scanning (no network client dependency in `gridloom-core`; no network capability granted; production CSP restricts `connect-src` to Tauri IPC; runtime network observation remains a release check).
- [x] Review Tauri capabilities, CSP, and IPC command list (reviewed 2026-12-17; capability narrowed to `core:event:allow-listen`, `core:event:allow-unlisten`, `dialog:allow-open`; eight validated commands; see section 8 and `docs/20_PHASE4_EVIDENCE.md`).
- [x] Confirm raw formulas/VBA are not persisted or exported without explicit opt-in (Phase 2 report DTO tests and Phase 3 persistence tests: `schema_contains_no_raw_workbook_content_columns` and `finish_scan_run_persists_report_across_restart_and_excludes_raw_content`; the CSV export stores no raw formulas/VBA by construction — it carries findings text, labels, and relative paths only).
- [x] Confirm a user can delete local project data (Phase 3 cascade test, Phase 4 desktop delete/active-scan guard tests, and browser smoke confirmation modal; source workbooks untouched).
