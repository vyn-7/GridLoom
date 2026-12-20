# AI Usage Log

This log records substantial AI-assisted work on the project. It is maintained
for CS50x disclosure and for the author's own review. Entries describe what the
tool produced and what was accepted, modified, or rejected. The student remains
responsible for understanding and defending every part of the code.

## 2026-12-18 — Phase 5 slice 1 dependency table

- **Tool/model:** OpenCode coding agent, DeepSeek V4.1 Flash 1214 Free
  (provider `opencode`), continuing after earlier rate-limit/provider outages.
- **Task:** recover the uncommitted Phase 4 state, verify the baseline, then
  implement the first Phase 5 slice from `docs/09_IMPLEMENTATION_PLAN.md`: the
  workbook/sheet-level dependency table from the stored scan report.
- **Output produced by the agent:**
  - Core: `graph.rs` gained `NodeIdentity`, `decode_component`, and
    `parse_node_id` with a round-trip/malformed-ID test; new
    `dependencies.rs` defines `DependencySummary`, `DependencyRow`,
    `DependencyTargetKind`, `summarize_dependencies` (deterministic grouping,
    500-row cap, 5-sample-cell cap, containment exclusion, unclassified-edge
    accounting, coverage notes) with 4 unit tests; new
    `tests/dependencies.rs` adds 2 fixture integration tests.
  - Desktop: `get_dependency_table(scan_id)` command and state method derived
    from the stored report graph, plus 1 desktop test (5 total).
  - Frontend: DTOs in `types.ts` (including typed graph nodes), `api.ts`
    wrapper, target-kind/resolution labels in `format.ts`, `ResolutionBadge` in
    `Badges.tsx`, new `components/DependenciesView.tsx`, Dependencies nav item
    and report gating in `App.tsx`, and resolution badge CSS in `styles.css`.
  - Documentation: new `docs/21_PHASE5_EVIDENCE.md`; updated `README.md`,
    `docs/02`, `docs/06`, `docs/07`, `docs/09`, `docs/12` (D-012), and this log.
- **Accepted after review/verification:** derived-only summary with no schema
  change, migration, dependency, capability, or CSP change; separate
  resolved/ambiguous/unresolved rows; sheet names decoded from IDs instead of
  labels; explicit truncation/unclassified coverage notes; and React text-node
  rendering of all workbook-derived labels.
- **Modified during the session:**
  - Fixed unit-test assertion ordering to match the documented target-kind sort
    order and fixture sample-cell expectation after observing real scan output.
  - Clippy flagged a collapsible nested `if`; combined it with let-chain syntax
    and ran `cargo fmt --all`.
  - Wrote and removed a temporary integration test to dump the core-generated
    summary JSON for the local browser smoke; it was not committed.
- **Rejected / not done:**
  - Graph visualization, standalone HTML/CSV export, report preview, CSV
    formula-injection defense, cell-level dependency detail UI, and finding
    acknowledgement.
  - No new frontend unit runner or native interactive E2E automation.
- **Commands actually run (all passed unless noted):**
  - `cargo fmt --all -- --check` (clean after formatting),
    `cargo clippy --workspace --all-targets -- -D warnings` (0 warnings),
    `cargo test --workspace` (107 tests: 102 core + 5 desktop).
  - `npm run check` (`tsc --noEmit`), `npm run build` (32 modules; CSS
    22.12 kB, JS 309.16 kB / 89.09 kB gzip).
  - `cargo run -q -p gridloom-core --bin gridloom-scan -- fixtures` (unchanged
    80 nodes / 54 edges).
  - Scripted Playwright/Chromium smoke against the Vite dev server with a
    temporary stubbed Tauri IPC bridge serving the real fixture report and the
    core-generated dependency summary: 19 rows, resolution badge counts,
    unresolved filter (4 rows), `budget2024` search (1 row), references sort,
    800×560 viewport without page-level overflow (`scrollWidth 800`), stub log
    showing `get_dependency_table` with `scan_id` 7, and no console/page errors.
- **Known AI-introduced risks to review:** the browser smoke used a stubbed
  bridge and dev strict-mode effects, not native WebView click-through; the
  dependency table is a second stored-report read whose cost grows with report
  size; summary rows are capped (500 rows / 5 sample cells) and truncated
  output is disclosed rather than complete; `contains_sheet` edges and
  cell-level detail are not shown in the UI; prior Phase 1–4 parser memory,
  persistence, and CSP residuals remain.

## 2026-12-17 — Phase 4 desktop shell and first usable UI

- **Tool/model:** OpenCode coding agent, DeepSeek V4.1 Flash 1214 Free
  (provider `opencode`).
- **Task:** continue Phase 4 from `docs/09_IMPLEMENTATION_PLAN.md`: review the
  uncommitted Phase 3/4 work, add the core progress/cancellation boundary,
  narrow Tauri IPC/capability/CSP, build the first usable React UI, verify
  everything actually runnable, and complete the Phase 4 security/documentation
  review.
- **Output produced by the agent:**
  - Core: `ScanStage`, `ScanProgress`, `ScanCancellation`, `ScanOutcome`,
    `scan_directory_with_progress` and cancellable discovery in
    `crates/gridloom-core/src/scan.rs` / `traverse.rs`; existing
    `scan_directory` wrapper keeps deterministic output.
    `crates/gridloom-core/tests/scan_progress.rs` adds four progress and
    cancellation tests.
  - Desktop shell: `src-tauri/src/lib.rs` adds app state, database setup at
    Tauri `app_data_dir()/gridloom.sqlite3`, eight typed commands
    (`app_info`, `list_projects`, `get_project`, `create_project`,
    `delete_project`, `start_scan`, `cancel_scan`, `get_scan_report`),
    detached background scan worker, `scan-progress`/`scan-finished` events,
    active-scan/cancellation/delete guards, and four desktop tests.
  - Tauri config: `tauri-plugin-dialog` 2.9.0 and
    `@tauri-apps/plugin-dialog` 2.9.0; capability `default.json` grants only
    `core:event:allow-listen`, `core:event:allow-unlisten`, and
    `dialog:allow-open`; production/dev CSP; desktop crate `rust-version`
    raised to 1.94 to match the dialog plugin's declared MSRV (core remains
    1.89); generated ACL/capability schemas refreshed.
  - Frontend: `src/App.tsx`, `types.ts`, `api.ts`, `format.ts`, `styles.css`,
    and `components/` (`Badges`, `Modal`, `ProjectsView`, `OverviewView`,
    `ScanProgressPanel`, `SeveritySummary`, `WorkbooksView`, `FindingsView`,
    `SettingsView`) implementing first-launch explanation, folder-picker
    project creation, explicit scans, honest stages/counts, cancellation,
    partial/failed/cancelled states, workbook inventory/detail, findings
    filters/detail, settings/privacy, and confirmed project deletion.
  - Documentation: new `docs/20_PHASE4_EVIDENCE.md`; updates to `README.md`
    and `docs/02`, `03`, `04`, `05`, `06`, `07`, `09`, `12`, `13`, and this
    log.
- **Modified during review/session:**
  - Capability narrowed from `core:default` + dialog to explicit event
    listen/unlisten + `dialog:allow-open` after reviewing generated ACL
    permissions and plugin behavior.
  - Frontend fixes: removed premature cleanup of finished scan IDs; added
    scan-ID guards and an honest fallback `latest_run` if post-finish refresh
    fails; separated backend-unavailable from project-list-load errors;
    reconciled active scans only on matching terminal run; added persistent
    event-subscription error banner/retry and disabled scan start until
    subscribed; used report version fields in the overview footer; unique keys
    for coverage notes; unknown-stage fallback; modal Tab focus trap; accurate
    Unix permission wording; selected workbook/finding detail derived from
    filtered rows; Unicode code-point project-name length validation.
  - Rust/clippy fixes: boxed `ScanOutcome::Report`; replaced an ignored
    detached `spawn_blocking` result with an explicit `drop(...)` and comment.
  - Documentation corrections: overview changed-files comparison is omitted
    rather than claimed as displayed; four actual progress stages are
    documented instead of six conceptual stages; whole-report persistence
    (no per-file rows for cancelled/failed runs) is documented as a
    discrepancy from earlier suggestions in `docs/02`/`docs/07`.
- **Rejected / not done:**
  - Report export (HTML/CSV), dependency table/graph views, finding
    acknowledgement/status, CSV formula-injection defense, a frontend
    unit/component test runner, native interactive E2E automation
    (`tauri-driver`/WebKitWebDriver), and per-file persistence for
    cancelled/failed scans.
  - No raw formula text, VBA source, defined-name definitions, or cell values
    are persisted or sent in progress events.
- **Commands actually run (all passed unless noted):**
  - `cargo fmt --all -- --check` (clean), `cargo clippy --workspace
    --all-targets -- -D warnings` (0 warnings), `cargo test --workspace`
    (99 tests: 95 core + 4 desktop).
  - `npm run check` (`tsc --noEmit`), `npm run build` (31 modules; production
    CSS 21.78 kB, JS 298.04 kB / 86.95 kB gzip), with Node 26.12.1 from the
    user-local toolchain.
  - `npm run tauri build -- --debug` (built `target/debug/gridloom-desktop`
    and four Linux bundles); `timeout 5s ./target/debug/gridloom-desktop`
    stayed running until timeout (exit 124, expected) and created
    `~/.local/share/com.gridloom.desktop/` (`0700`) with
    `gridloom.sqlite3` (`0600`).
  - `cargo run -q -p gridloom-core --bin gridloom-scan -- fixtures` (58,692-byte
    partial report: 13 candidates / 8 parsed / 3 partial / 2 failed,
    1 unsupported, 26 formulas, 80 nodes/54 edges, 13 findings).
  - Playwright scripted Chromium smoke against the Vite dev server with a
    temporary stubbed Tauri IPC bridge serving that fixture report: project
    creation/folder picker flow, actual progress transitions (4/13 inspected
    then 13/13), overview totals, 13 findings rows and search filter
    (external references → 3 rows), 14 workbook rows, workbook detail,
    literal rendering of `<script>alert(1)</script>` sheet name with no
    script element/alerts, second scan cancellation, delete modal focus
    trap/Escape/restore and confirmed deletion, and 800×560 layout without
    page-level horizontal overflow (`scrollWidth 785`).
- **Known AI-introduced risks to review:** browser smoke used a stubbed
  bridge rather than native WebView click-through; no frontend unit tests;
  custom Tauri commands are accessible from the bundled main window by
  default; `style-src 'unsafe-inline'` remains for one progress-bar inline
  width style; SQLite/WebView cache are not encrypted at rest; earlier parser
  memory-bound residual risks remain; cancelled/failed scans do not preserve
  per-file outcomes.

## 2026-12-16 — Phase 3 SQLite persistence

- **Tool/model:** OpenCode coding agent, DeepSeek V4.1 Flash 1214 Free
  (provider `opencode`); this entry summarizes the prior uncommitted session
  from `docs/19_PHASE3_EVIDENCE.md` and the code, and was added when the log
  was reviewed during Phase 4.
- **Task:** implement Phase 3 from `docs/09_IMPLEMENTATION_PLAN.md`: SQLite
  schema and migrations, parameterized repositories, persistence of projects,
  scan runs, files, graph, findings and versions, state transitions, deletion,
  and restart survival.
- **Output produced by the agent (as recorded):**
  - `crates/gridloom-core/src/persistence.rs`, workspace `rusqlite` 0.44.0
    (bundled) dependency, and `crates/gridloom-core/migrations/0001_initial.sql`
    (schema version 1 with foreign-key cascades).
  - `crates/gridloom-core/tests/persistence.rs` with eight integration tests
    covering migrations, schema privacy assertions, interrupted-run recovery,
    project validation/restart, report round-trip without raw content, state
    transitions, rollback on invalid report/constraint failure, and cascade
    deletion.
  - Documentation `docs/19_PHASE3_EVIDENCE.md` and supporting updates to
    `README.md` and docs `04`, `05`, `07`, `12`, `18`.
- **Commands recorded in `docs/19_PHASE3_EVIDENCE.md` (all passed):**
  `cargo test -p gridloom-core` (91 tests: 15 unit + 8 persistence + 26
  formula + 26 scan-pipeline + 16 extraction), `cargo check --workspace
  --all-targets`, `cargo clippy --workspace --all-targets`, `cargo fmt --all
  -- --check`, `npm run check`, and `npm run build` (Node 26.12.1).
- **Rejected / not done:** Tauri scan IPC, product UI, report export, and
  HTML/CSV injection defenses (Phases 4–5); no raw formula text, defined-name
  definitions, VBA source, or cell values in the schema or database bytes.

## 2026-12-16 — GridLoom branding rename

- **Tool/model:** OpenCode coding agent, DeepSeek V4.1 Flash 1214 Free
  (provider `opencode`).
- **Task:** apply the user-specified product branding **GridLoom** across the
  repository instead of the provisional "Legacy Workbook Rescue Kit (LWRK)"
  name.
- **Changes:**
  - Renamed crates/CLI/desktop identifiers: `gridloom-core`,
    `gridloom-desktop`, `gridloom_desktop_lib`, bin `gridloom-scan`, npm
    package `gridloom-desktop`, Tauri product/title `GridLoom`, identifier
    `com.gridloom.desktop`.
  - Updated all user-facing docs, README, Tauri/React status page, HTML title,
    and fixture generator placeholder text.
  - Regenerated fixtures: only `fixtures/legacy.xls` changed (synthetic
    placeholder string; 73 → 77 bytes); all other fixture bytes unchanged.
  - Updated test expectation for the new placeholder size and regenerated
    `Cargo.lock`, `package-lock.json`, and `MANIFEST.json`.
- **Commands actually run (all passed):** `cargo fmt --all`,
  `cargo clippy --all-targets -- -D warnings`, `cargo test` (82 tests),
  `npm run build`, `python3 tools/generate_fixtures.py` (only `legacy.xls`
  changed), and `cargo run -q -p gridloom-core --bin gridloom-scan -- fixtures`.

## 2026-12-16 — Phase 2 core domain and scan pipeline

- **Tool/model:** OpenCode coding agent, DeepSeek V4.1 Flash 1214 Free
  (provider `opencode`).
- **Task:** implement Phase 2 from `docs/09_IMPLEMENTATION_PLAN.md`: bounded
  traversal, streaming fingerprints, ZIP preflight/VBA cap for Q-008,
  deterministic dependency graph, initial finding catalogue, report DTOs,
  scan pipeline, CLI harness, integration tests, and documentation updates.
- **Output produced by the agent:**
  - New `gridloom-core` modules `archive.rs`, `text.rs`, `fingerprint.rs`,
    `traverse.rs`, `graph.rs`, `findings.rs`, `domain.rs`, `scan.rs`, and
    `bin/gridloom-scan.rs`; changes wiring limits/preflight into `workbook.rs` and
    exports in `lib.rs`.
  - Added Rust dependencies `serde` (derive), `serde_json`, `sha2`, `zip`
    (pinned in workspace `Cargo.toml` and `Cargo.lock`).
  - New deterministic fixtures `unresolved_formula.xlsx` and placeholder
    `legacy.xls`; fixed ZIP timestamps/metadata in `tools/generate_fixtures.py`
    so reruns are byte-identical; updated `fixtures/NOTICE.md`.
  - `crates/gridloom-core/tests/scan_pipeline.rs` with 26 integration tests covering
    mixed folders, determinism, privacy, CLI, traversal/archive limits,
    symlink/non-UTF-8/unreadable paths, graph resolution, source preservation,
    and rescans.
  - Updated docs `03`, `04`, `05`, `09`, `12` (Q-008/Q-009 resolved, Phase 2
    evidence), `13` (dependency table), `15` (status pointers), and new
    `18_PHASE2_EVIDENCE.md`; regenerated `MANIFEST.json` and README status.

- Pivot 2026-12-18: extracted crates/gridloom-app from the former Tauri shell logic, authored the Slint UI, and removed the TypeScript webview shell. Parent agent wiring main.rs in progress.
- **Modified during the session:**
  - Clippy flagged an 8-argument helper in `scan.rs`; replaced loose arguments
    with a `FailureInfo` struct.
  - ZIP VBA entry matching was changed to inspect raw name bytes after
    reviewing `zip`'s UTF-8 `name()` error path, so a non-UTF-8 prefix cannot
    hide `vbaProject.bin`.
  - Fixture docs and test expectations were aligned with actual scan output
    after running the CLI on `fixtures/`.
- **Rejected / not done:**
  - Adding `LINK.TARGET_MISSING` or `VBA.MISSING_REFERENCE` findings: calamine
    exposes no target-checking or VBA-reference evidence.
  - Persisting or reporting raw formula text, defined-name definitions, VBA
    source, cell values, or absolute paths; tests assert they are absent.
  - SQLite persistence, Tauri commands, product UI, and report export (Phases
    3–5).
- **Commands actually run (all passed):** `cargo fmt --all`,
  `cargo clippy --all-targets -- -D warnings` (0 warnings), `cargo test`
  (82 tests: 14 unit + 26 formula + 26 scan pipeline + 16 extraction),
  `python3 tools/generate_fixtures.py` followed by fixture SHA-256 comparison
  (byte-identical), and
  `cargo run -q -p gridloom-core --bin gridloom-scan -- fixtures` (exit 0, report
  summarized in `docs/18_PHASE2_EVIDENCE.md`).
- **Known AI-introduced risks to review:** `ZipArchive::new` still parses the
  central directory after only the 64 MiB file cap; calamine's internal XML/cell
  allocations are not proven memory-bounded; graph edge limit and scan
  cancellation/progress boundaries remain to be exercised in later phases.

## 2026-12-16 — Phase 0/1 initial build

- **Tool/model:** OpenCode coding agent, DeepSeek V4.1 Flash 1214 Free
  (provider `opencode`).
- **Task:** read the specification pack; perform Phase 0 environment preflight;
  install a user-local Rust toolchain; scaffold the workspace; implement the
  calamine and formualizer-parse adapters; generate synthetic fixtures; write
  and run tests; record results in the docs.
- **Accepted after review/verification:**
  - Workspace layout (`crates/gridloom-core`, Tauri-independent analysis core).
  - `workbook.rs` and `formula.rs` adapters, with explicit partial/unresolved
    states for dynamic references.
  - Synthetic fixture generator (`tools/generate_fixtures.py`).
  - Test suites (formula coverage and workbook extraction).
  - Documentation updates (`docs/15`–`docs/17`, decisions and dependency
    notes).
- **Modified during the session:**
  - Initial formula adapter compiled against a wrong import path; corrected to
    `formualizer_parse::parser::ReferenceType` after the compiler rejected it.
  - Initial workbook adapter produced an unused-variable warning; simplified.
  - `cargo fmt` reformatted the new code before the final test run.
- **Rejected / not done:**
  - No SQLite, product UI, report export, graph, or scan pipeline yet (Phase 2+).
  - No live workbook or customer data was used.
- **Tests actually run:** `cargo fmt --all`, `cargo clippy --all-targets -- -D
  warnings`, `cargo test` (26 formula tests, 16 workbook tests; all passed),
  `npm install`, `npm run build` (TypeScript + Vite passed),
  `cargo check -p gridloom-desktop` (passed after prerequisites were installed),
  `npm run tauri build -- --debug` (passed, 4 Linux bundles), and an 8-second
  launch smoke test with a screenshot check.
- **Desktop scaffold added after the first commit:** minimal Tauri 2 shell
  (`src-tauri/`), one typed `app_info` command, strict CSP plus a dev CSP,
  `core:default`-only capability, generated PNG icons, and a one-page React
  skeleton.
- **System prerequisite install (user-approved):** after the user chose to
  install the Tauri prerequisites, sudo was authenticated through a one-time
  secret prompt (password file deleted immediately after use). The agent ran
  `apt-get install` for the documented packages and changed nothing else.
- **Native build verified afterwards:** `cargo check -p gridloom-desktop` passed;
  `npm run tauri build -- --debug` produced `.deb`, `.rpm`, AppImage, and
  pacman bundles; the binary ran for the 8-second smoke test and a screenshot
  confirmed the window rendered with "IPC reachable. Static analysis only:
  yes." The screenshot was kept in `/tmp/opencode/` only, not committed,
  because it captured the user's desktop.
- **Environment changes:** user-local rustup toolchain at `~/.rustup` and
  `~/.cargo`; `rustfmt` and `clippy` components added. With explicit user
  approval, the Tauri Linux prerequisite packages were installed via `apt-get`;
  no other system packages were touched.
- **Known AI-introduced risks to review:** recursive AST walk depth (bounded by
  the parser's default 256-node height); reliance on calamine's internal shared
  formula translation; resource limits that do not yet bound calamine's own
  allocations.


## Phase 6 session (2026-12-20)

AI assistance in this phase, disclosed per the project convention:

- `crates/gridloom-core/src/bin/gridloom-bench.rs` (benchmark harness with a
  built-in determinism check and unit-tested percentile helper) was
  AI-authored and reviewed by the operator; numbers were produced by running
  it, not asserted.
- `docs/22_PHASE6_EVIDENCE.md`, `docs/23_TECHNICAL_DESIGN.md` (written from
  the actual code), and `docs/24_DEMO_SCRIPT.md` were AI-drafted; every
  command and number in the evidence doc was executed in the session.
- Phase 5 slice 3 (`graph_layout.rs` + Slint graph view) and the HTML-export
  removal were also AI-executed in the same session; see the Phase 5 entry
  above and `docs/21_PHASE5_EVIDENCE.md`.
- The student remains responsible for understanding and being able to explain
  all of it (CS50x requirement).
