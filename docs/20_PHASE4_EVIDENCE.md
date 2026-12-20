# Phase 4 Evidence — Desktop Shell and First Usable UI

- **Date:** 2026-12-17
- **Task:** Phase 4 from `docs/09_IMPLEMENTATION_PLAN.md`: narrow typed Tauri commands, least-privilege capability and CSP, first-launch/project creation with native folder picker, honest scan progress/cancellation/partial/failure states, workbook inventory, findings list/detail, and accessible responsive desktop UI.
- **Status:** implementation complete on Linux against synthetic fixtures. Report export, dependency graph/table views, and finding acknowledgement are **not** implemented (Phase 5 or later); see deviations below.
- **Environment:** Linux x86_64; Rust/Cargo 1.100.1 (`~/.cargo/bin`); Node 26.12.1 / npm 11.20.0 from the user-local toolchain (system Node 18 is too old for Vite 8/rolldown); Tauri 2.13.1; `tauri-plugin-dialog` 2.9.0; `@tauri-apps/plugin-dialog` 2.9.0; `@tauri-apps/api` 2.13.0. The desktop crate's `rust-version` is now 1.94 to match the dialog plugin's declared MSRV; the core crate remains 1.89.

## 1. Modules added or changed

```text
crates/gridloom-core/src/
  scan.rs              ScanStage/ScanProgress/ScanCancellation/ScanOutcome,
                       scan_directory_with_progress
  traverse.rs          discover_with_cancel and cancellation boundaries
crates/gridloom-core/tests/
  scan_progress.rs     4 progress/cancellation tests
src-tauri/src/
  lib.rs               app state, 8 typed commands, background scans,
                       progress/finished events, DB setup, 4 tests
src-tauri/
  Cargo.toml           tauri-plugin-dialog 2.9.0, gridloom-core dependency
  capabilities/default.json
                       core:event:allow-listen, core:event:allow-unlisten,
                       dialog:allow-open only
  tauri.conf.json      window size/min size and production/dev CSP
  gen/schemas/         regenerated capability/ACL schemas
src/
  App.tsx              app shell, navigation, IPC subscriptions, races/retry
  types.ts             typed DTOs matching core and desktop serde shapes
  api.ts               explicit command/listener wrappers and error parsing
  format.ts            labels, counts, byte/time/severity formatting
  styles.css           light/dark theme tokens, responsive layout, focus states
  components/
    Badges.tsx         severity/status/confidence badges (text + color)
    Modal.tsx          accessible dialog with focus trap/Escape/focus restore
    ProjectsView.tsx   first-launch explanation, create project, folder picker
    OverviewView.tsx   status states, report summary, coverage/limitations
    ScanProgressPanel.tsx
                       real stages/counts, indeterminate/determinate states
    SeveritySummary.tsx
    WorkbooksView.tsx  inventory table, filters/sort, detail panel
    FindingsView.tsx   findings table/filters, six-question detail panel
    SettingsView.tsx   DB path/size, privacy policy, limits, delete flow
package.json / package-lock.json
                       @tauri-apps/plugin-dialog 2.9.0
```

## 2. Tauri IPC and scan lifecycle

Commands exposed (all arguments snake_case via `rename_all = "snake_case"`; all return typed DTOs; errors serialize as `{ code, message }` with short sanitized messages):

- `app_info` — app/limits facts, database path, `database_ready`, sanitized `database_error`, measured database file size.
- `list_projects` — at most 200 recent projects with latest scan run summary.
- `get_project` — one project summary; positive-id validation.
- `create_project` — trims/validates name in `gridloom-core`, requires an absolute NUL-free UTF-8 folder path that canonicalizes to an existing directory.
- `delete_project` — positive-id validation; rejects while a scan for that project is active; deletes stored rows via the Phase 3 cascade.
- `start_scan` — validates project/root, rejects duplicate active scan, creates a `running` run and registers an active-scan cancellation flag under the state mutex, then spawns the scan on a blocking worker.
- `cancel_scan` — sets the shared atomic cancellation flag for an active scan; returns `{ cancellation_requested }`.
- `get_scan_report` — async command running `load_scan_report` via `spawn_blocking`; returns `not_found` for cancelled/failed/running or missing reports.

Events emitted by Rust:

- `scan-progress`: `scan_id`, `project_id`, `stage`, `files_seen`, `files_completed`, `current_relative_path`. Stage labels are `discovering_files`, `inspecting_workbooks`, `finalizing_report` from core, plus `saving_results` emitted before database persistence. No workbook content, formula text, VBA source, or absolute paths are sent.
- `scan-finished`: `scan_id`, `project_id`, `status`, `error_summary`, `files_seen`, `files_completed`.

Lifecycle details:

- Database opens at Tauri `app_data_dir()/gridloom.sqlite3` during `.setup()`; `recover_interrupted_runs` runs on open (Phase 3). On Unix the app data directory is best-effort `chmod 0700` and the database file best-effort `chmod 0600`.
- Active scans live in the same mutex as database access; the worker runs outside the lock. `complete_scan_run` rechecks the cancel flag under the state lock before saving, so a cancellation requested before save wins and leaves no report. `saving_results` is non-cancellable and the UI says so.
- Cancelled and failed runs record terminal status and a sanitized summary; no partial in-memory report is stored or displayed as completed.
- The frontend subscribes to both events before enabling scan controls, guards against out-of-order progress/finished events by scan id, keeps the latest-run summary honest if a post-finish refresh fails, and offers a retry banner if event subscription fails.

## 3. UI behavior and states

- **Projects / first launch:** local-first explanation (files stay local, workbooks never executed, originals unchanged), create-project form with native folder picker, validation, disclosed fixed limits, recent project table with status/counts, and distinct empty state.
- **Overview:** scan status and timestamp; explicit ready-to-scan, running, cancelled, failed, partial-report callout, report-loading, and report-error/retry states; totals, severity summary with plain-language labels, coverage/limitations, discovery stats, scope/privacy defaults, and next-step link to findings.
- **Scan progress:** shows only actual stage names and counts; indeterminate bar while discovery totals are unknown; determinate count bar only during inspection/finalization/saving when `files_seen > 0`; current relative path; cancellation requested state; no fake percentages or placeholder findings.
- **Workbooks:** all candidate and unsupported files (14 fixture rows: 13 candidates + 1 unsupported); columns for path, format, size, modified time, sheets, formulas, VBA, parse status, last scanned; path/format/status filters, sortable columns, detail panel grouping overview, sheets, formulas/defined names, external references, VBA metadata, coverage, and parse warnings.
- **Findings:** severity labels with explanations, partial-scan caveat, table with severity/rule/category/workbook/location/confidence, filters (search, severity, category, workbook, confidence), six-question detail panel (what, where, evidence, why it matters, limitations, recommended follow-up) and related node chips. Search scans stored finding text only.
- **Settings / Privacy:** local database path/size, not-encrypted-at-rest and best-effort permission disclosure, stored vs excluded data lists, network policy, fixed limits, and delete-project flow with modal confirmation. Delete removes stored project data and the saved root path; source workbooks are untouched.
- **Accessibility/layout:** semantic headings/labels/tables, `aria-current` nav, `aria-pressed` row selectors, live status text, focus-visible outlines, modal initial focus/focus trap/Escape/focus restore, reduced-motion CSS handling, light/dark tokens, and split list/detail layout with stacking at smaller widths. Compact window tested at 800×560 (min window size) with no page-level horizontal overflow (`scrollWidth 785 <= 800`).

## 4. Verification actually run

| Command | Result |
|---|---|
| `cargo fmt --all -- --check` | clean |
| `cargo clippy --workspace --all-targets -- -D warnings` | pass, 0 warnings |
| `cargo test --workspace` | 99 passed, 0 failed: 95 core (15 unit + 26 formula coverage + 8 persistence + 26 scan pipeline + 4 scan progress + 16 workbook extraction) + 4 desktop tests |
| `npm run check` | pass (`tsc --noEmit`) |
| `npm run build` | pass (31 modules; production CSS 21.78 kB, JS 298.04 kB / 86.95 kB gzip) |
| `npm run tauri build -- --debug` | pass; built `target/debug/gridloom-desktop` and 4 Linux bundles under `target/debug/bundle/` (debug build leaves JS unminified with sourcemap) |
| `timeout 5s ./target/debug/gridloom-desktop` | stayed running until timeout (exit 124, expected); created `~/.local/share/com.gridloom.desktop/` (`0700`) and `gridloom.sqlite3` (`0600`) |
| `cargo run -q -p gridloom-core --bin gridloom-scan -- fixtures` | 58,692-byte partial report used for the UI smoke test (13 candidate workbooks, 8 parsed, 3 partial, 2 failed, 1 unsupported; 26 formulas; 80 nodes/54 edges; 13 findings) |

Core and desktop tests added:

| Test | Verifies |
|---|---|
| `progress_reports_actual_stages_and_counts` | stage order/labels, actual counts, current relative path values, finalization counts, baseline report equality |
| `cancellation_before_scan_stops_immediately` | pre-cancelled scan returns cancellation before discovery |
| `cancellation_during_discovery_discards_partial_discovery` | cancellation during traversal returns cancellation and does not produce a report |
| `cancellation_between_files_stops_scheduling_new_work` | cancel probe stops scheduling further work and reports seen/completed counts |
| `app_info_reports_limits_and_database_state` | limits, DB path/size, database-unavailable state |
| `create_project_validates_root_and_persists_summary` | relative/missing/file roots rejected, trimming, creation/listing/get/delete |
| `scan_lifecycle_persists_report_and_blocks_deletion_while_active` | duplicate-scan and delete guards, cancel-before-save wins, no stored report for cancelled run, stored report reload |
| `cancelled_failed_and_missing_root_scans_are_recorded_honestly` | terminal cancelled/failed/missing-root summaries and statuses |

Additional UI smoke verification (scripted Chromium/Playwright against the Vite dev server with a temporary stub of the Tauri IPC bridge serving the real fixture scan report; the stub and screenshots were local-only and removed afterward):

- created a project through the folder-picker flow and observed real stage/count transitions (`discovering_files` → `inspecting_workbooks` 4/13 → `finalizing_report` 13/13 → finished);
- verified partial overview totals/coverage, 13 findings rows, finding detail and search filter (external references → 3 rows), 14 workbook rows, and workbook detail;
- opened `evil_strings.xlsx` containing sheet name `<script>alert(1)</script>`: the literal text rendered inside `main`, no `<script>` element existed under `main`, no alert fired, and injection flags stayed false;
- started a second scan, cancelled it, and verified the cancelled state replaced the prior report view with no stale report shown;
- opened the delete confirmation modal, confirmed Tab did not escape the dialog, Escape closed it, focus returned to the trigger, and confirming deletion removed the project and returned to the first-launch empty state;
- checked 800×560 compact layout and modal/focus behavior.

**Verification limits:** no frontend unit/component test runner exists; TypeScript/Vite build and the scripted browser smoke are the UI checks. The browser smoke used a stubbed Tauri bridge, so it did not exercise the native WebView runtime click-through; the native debug binary was built and launch-smoke-tested only. See section 6.

## 5. Security and privacy notes

- Capability grants only `dialog:allow-open` and `core:event:allow-listen` / `core:event:allow-unlisten`. No `core:default`, filesystem, shell, HTTP, updater, or frontend event-emit permission is granted. The dialog plugin returns the chosen folder path; Rust canonicalizes and validates it before storing or scanning. The plugin internally references `tauri-plugin-fs` scope machinery, but no fs plugin commands/permissions or asset protocol are enabled, so the WebView cannot read files.
- Production CSP: `default-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; font-src 'self'; connect-src ipc: http://ipc.localhost`; dev CSP additionally allows localhost Vite ws/http only for development. No `unsafe-eval`, no inline scripts, no remote origins.
  `style-src 'unsafe-inline'` is a documented, scoped exception used for the React inline progress-bar width style; it should be removed if that rendering changes.
- All workbook/project-derived strings render through React text nodes; there is no `dangerouslySetInnerHTML`, `innerHTML`, `eval`, or remote URL use in `src/`. Core test `workbook_controlled_strings_remain_plain_data` and the fixture scan already keep the script-like sheet name as plain data, and the UI browser smoke verified literal rendering.
- The selected root path is stored for rescanning and disclosed in Projects/Settings. SQLite is not encrypted at rest; Unix permissions are best-effort and can fail silently. The app data directory also holds WebKit cache/state files created by the WebView under the same 0700 parent directory.
- Raw cell values, formula text, defined-name definitions, and VBA source remain absent from persisted data and progress events.
- The generated `src-tauri/gen/schemas/` files were reviewed: `acl-manifests.json` includes core plugins and `dialog` only (no `fs` entry), and `capabilities.json` reflects the three-permission capability. The generated desktop/Linux schema diffs are Tauri's regeneration for the dialog plugin/capability set, not additional grants.
- Backend events only flow from Rust; the frontend cannot emit events (no emit permission granted). Completed/partial reports are persisted in one transaction at scan end; cancelled/failed runs only update status/summary and store no report (documented in `docs/07_DATA_MODEL.md` and D-010 in `docs/12_DECISIONS_AND_OPEN_QUESTIONS.md`).

## 6. Deviations, limitations, and next step

- **Dependencies and Reports navigation** are omitted because dependency graph/table views and HTML/CSV exports are Phase 5 work; they are not shown as broken tabs.
- **Finding acknowledgement/status** is omitted because it is not implemented; the findings hint says so.
- **Progress stages:** the UI shows four actual stages (`discovering_files`, `inspecting_workbooks`, `finalizing_report`, `saving_results`) instead of the six conceptual stages in `docs/06_UI_UX_SPEC.md`; core does not expose separate reading/parsing/graph/rules boundaries, so none are invented.
- **Overview changed-files comparison** is not implemented and omitted from the overview (Phase 3 stores run history, but no comparison UI exists yet).
- **No frontend automated test runner** was added in this phase; adding one requires a dependency decision. Native interactive end-to-end automation (for example tauri-driver/WebKitWebDriver) is not set up on this machine.
- **Tauri custom commands** registered via `invoke_handler` are allowed to the single bundled main window by Tauri's default; every command validates inputs in Rust. If multiple windows or remote content are ever introduced, restrict commands through `AppManifest::commands` and re-review the capability.
- **Journal/temp file permissions:** SQLite may create transient journal/WAL files beside the database during writes; only the database file itself is best-effort `0600` under a `0700` directory, so the directory permission is the main protection for sibling files.
- **Residual risks from earlier phases remain:** calamine/XML memory bounds for hostile archives, ZIP central-directory parse risk, and the absence of at-rest encryption. No export/HTML-escape/CSV-injection work is claimed for Phase 5 yet.

**Next smallest step:** Phase 5 first slice — workbook/sheet-level dependency table from the stored report (using the existing graph evidence, including explicit ambiguous/unresolved rows) before the graph visualization and escaped standalone HTML/CSV export slices.
