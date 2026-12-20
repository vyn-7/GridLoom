# Decisions and Open Questions

This is the authoritative record for technical/product assumptions. Update it when a decision changes; link major decisions to an ADR if useful.

## Accepted direction (provisional until the proof-of-concept)

### D-001 — Desktop, not hosted web app

**Decision:** build a local desktop application.  
**Reason:** direct local file workflow, privacy posture, no server/database hosting expense, and an installable product.  
**Trade-off:** cross-platform packaging, native dependencies, and updates are more complicated than a simple web app.  
**Reversal condition:** target users strongly prefer a controlled central deployment, or the desktop build cannot support safe/usable parsing.

### D-002 — Rust analysis core, Slint desktop shell

**Decision:** use Rust for file/graph/domain logic and Slint for a native desktop shell, with a native mobile application as a first-class target (not a web app).  
**Reason:** full-Rust desktop and mobile applications; no TypeScript/web frontend and no HTML artifacts. The toolkit-agnostic application layer (`crates/gridloom-app`) is the shared core that the Slint desktop shell uses today and a Slint mobile shell (Android/iOS) reuses later. The toolkit-agnostic application layer (`crates/gridloom-app`) and the Slint UI (`crates/gridloom-desktop`) replace the Tauri 2 + React/TypeScript webview shell.  
**Trade-off:** leaving the Tauri webview ecosystem; Slint's dual GPL/commercial licensing implies an open question for possible future commercial releases.  
**Validation:** `crates/gridloom-app` with unit tests; `crates/gridloom-desktop` Slint UI authored and release binary launch-smoked; cross-compile checks pass for windows-msvc and darwin (all crates) and for iOS/Android (core+app; desktop shell blocked only by desktop-only `rfd`) — see `docs/22_PHASE6_EVIDENCE.md` §4.  
**Reversal condition:** target users strongly prefer a controlled central deployment, or the desktop build cannot support safe/usable parsing, or the mobile target strategy changes.

### D-003 — React + TypeScript UI (superseded)

**Decision:** use React, TypeScript, and Vite for the interface *(superseded by the 2026-12 pivot to a full-Rust desktop application)*.  
**Reason:** productive desktop UI development with reusable components and type-checked IPC contracts, but the product pivoted to a native Rust/Slint desktop shell.  
**Trade-off:** Node frontend tooling is an additional toolchain, and the UI layer was replaced by Slint .slint files + `main.rs` glue.  
**Validation:** pinned package manager/toolchain kept for reference.  
**Superseded by:** D-002 (Rust analysis core, Slint desktop shell) and the pivot decision in `docs/12_DECISIONS_AND_OPEN_QUESTIONS.md`.

### D-004 — Static-only workbook analysis

**Decision:** inspect workbook structures without executing macros or formulas.  
**Reason:** safety and predictable local behavior.  
**Trade-off:** some runtime dependencies/behaviors cannot be discovered.  
**Reversal condition:** none for the MVP; execution would require a separate product and threat-model decision, not a small feature addition.

### D-005 — `calamine` as first workbook-reader candidate

**Decision:** test `calamine` first.  
**Reason:** pure-Rust workbook reader with formula and VBA-project-related APIs documented upstream.  
**Trade-off:** API/format details may not cover all real workbooks.  
**Validation:** fixture spike and compatibility matrix before committing to the API surface.

### D-006 — Formula parser behind an adapter

**Decision:** evaluate `formualizer-parse` for formula AST/reference extraction, but isolate it behind an internal adapter and avoid formula evaluation.  
**Reason:** a real parser is preferable to regex-only reference extraction.  
**Trade-off:** parser support and maturity may not match all Excel syntax.  
**Validation:** test structured references, names, external links, dynamic references, quoted sheets, and malformed formulas; record exact limits.

### D-007 — SQLite local persistence

**Decision:** use SQLite with migrations, subject to testing.  
**Reason:** persistent project history with no service to operate.  
**Trade-off:** sensitive data remains on local storage and backup/deletion behavior must be documented.

### D-008 — MVP reports are CSV (HTML removed)

**Decision:** provide a standalone CSV findings export; no HTML output. Amended
2026-12-20 from the original "HTML + CSV" decision: the product is a native
desktop and mobile application with no web artifacts, so the HTML report was
removed (`crates/gridloom-core/src/export.rs` now ships CSV only; the Phase 5
slice 2 HTML implementation and its tests were deleted the same day).  
**Reason:** portable, easy to diff, and consistent with the no-HTML-artifacts
direction; spreadsheet formula injection requires and receives a documented
defense (leading-quote defusal for `=`, `+`, `-`, `@`, RFC 4180 quoting).  
**Trade-off:** a CSV file is less presentable than a styled HTML report;
presentation belongs to the native UI instead.  
**Reversal condition:** reintroduce HTML output only with escaping, no
scripts/external resources, and a security review (`docs/04` section 9).

## Phase 1 evidence (2026-12-16)

These entries record what the spike actually verified. They do not upgrade the
product claims beyond the tests in `crates/gridloom-core/tests/`.

### D-005 validation — calamine 0.40.0 accepted for the adapter (with caveats)

**Evidence:** `cargo test -p gridloom-core` reads synthetic `.xlsx` and `.xlsm`
fixtures and extracts sheet names/visibility, formula cells, defined names, and
VBA module names. Exact versions, commands, and outputs are in
`docs/15_PHASE0_PREFLIGHT.md`; the formula matrix is in
`docs/16_FORMULA_COVERAGE_MATRIX.md`.

**Verified facts:**

- formula text is returned without the leading `=`;
- `worksheet_formula` returns shared formulas already translated per cell;
- sheet visibility includes `Hidden` and `VeryHidden`;
- defined names are exposed as `(name, definition)` without `localSheetId`;
- VBA module names are exposed through `vba_project()`/`get_module_names()`;
- VBA source is never extracted or stored by the adapter;
- malformed and truncated packages fail with a per-file error, not a panic.

**Caveats carried into Phase 2:**

- `vba_project()` reads the whole `vbaProject.bin` entry without an
  adapter-visible decompression limit;
- workbook-level external-link parts are not exposed;
- defined-name scope is lost;
- parser memory is not proven bounded for hostile archives.

### D-006 validation — formualizer-parse 4.4.1 accepted for parsing only

**Evidence:** 26 executable formula tests cover A1 references, ranges, quoted
sheets, cross-sheet and 3D references, defined names, external references,
structured references, `INDIRECT`/`OFFSET`/`CHOOSE`, `LET`/`LAMBDA`, spill,
malformed formulas, array constants, and unsupported separators. The adapter
uses only `formualizer_parse::parse`; no evaluation or mutation API is linked.

**Caveats:** `INDIRECT` targets are never resolved; `LET`/`LAMBDA` local names
are reported as named references with a partial status; locale-separated
formulas are unresolved. These are explicit limitations, not guessed
dependencies.

## Open questions — resolve by evidence, not preference

### Q-001 — Exact format coverage

Which `.xlsx` and `.xlsm` metadata does the chosen reader return reliably? Does it expose necessary external-link relationships, hidden/very-hidden states, defined names, VBA module/source, and broken VBA references across representative files?

**Status:** partially answered on synthetic fixtures (2026-12-16). calamine
0.40.0 exposes hidden/very-hidden states, defined names (without scope), VBA
module names (without source by default), and formula text. It does **not**
expose workbook-level external-link relationships or a broken-VBA-reference
API, so those remain unverified and must not be claimed. See
`docs/15_PHASE0_PREFLIGHT.md`.

### Q-002 — Formula parser quality

Which Excel formula constructs can be parsed into correct references? How are named ranges, structured table references, external workbook references, dynamic arrays, `INDIRECT`, `OFFSET`, locale-specific separators, and malformed formulas represented?

**Status:** answered by executable tests for the MVP syntax set (2026-12-16).
Supported: A1 refs, ranges, whole rows/columns, 3D refs, quoted sheets,
defined names (as named references), filename/numeric external refs, structured
table refs, unions/intersections, array constants, `_xlfn` functions. Partial:
`INDIRECT`, `OFFSET`, `CHOOSE`, `LET`/`LAMBDA`, spill. Unresolved: malformed
input and semicolon-separated arguments. See
`docs/16_FORMULA_COVERAGE_MATRIX.md`.


### Q-003 — Graph granularity

Is workbook/sheet-level mapping enough for MVP? Cell-level graphs are more useful but can become huge and are only valid where references are correctly parsed. Start with tested precision, not visual complexity.

### Q-004 — Real customer confidentiality

Will a target user run the tool locally on their own computer, or do they need a consultant to perform the scan? What report content can safely be shared? Test a privacy-preserving service workflow.

### Q-005 — Commercial value

Will users pay for a diagnostic/rescue package, or do they only pay for immediate repair? See `docs/10_MARKET_VALIDATION.md`.

### Q-006 — Windows release

What minimum Windows version and distribution format should be supported first? Test signing/distribution costs and trust warnings before commercial release. Do not promise a signed installer until the signing workflow is established.

### Q-007 — License and dependency risk

Verify exact licenses for selected crates/npm packages and their transitive obligations before release. Maintain an inventory; do not assume a package's current license based on an old blog post.

**Status:** initial inventory recorded 2026-12-16 in
`docs/15_PHASE0_PREFLIGHT.md` section 4 and
`docs/13_DEPENDENCY_AND_RESEARCH_NOTES.md`. Re-run before commercial
distribution.

### Q-008 — VBA entry decompression limit

`calamine::vba_project()` reads the whole `vbaProject.bin` ZIP entry into memory
with no adapter-visible limit. Without mitigation, file-size limits alone are
not a sufficient answer for hostile `.xlsm` files.

**Status:** mitigated in Phase 2 (2026-12-16). `archive.rs` runs a read-only
ZIP preflight before calamine opens a workbook: entry count, checked declared
uncompressed total, per-entry compression ratio, and a capped decompression of
`vbaProject.bin` entries to `io::sink()` (`max_vba_project_bytes` default
16 MiB). Oversized or unreadable VBA entries are not handed to
`vba_project()`; the workbook is marked partial with an explicit coverage note
and `FILE.RESOURCE_LIMIT`/`ANALYSIS.FEATURE_UNINSPECTED` finding. Tests cover
the VBA cap boundary, lying/oversized replacement entries, archive entry limit,
declared-uncompressed boundary, and compression-ratio rejection. Residual risk:
`ZipArchive::new` still parses the central directory after only the 64 MiB
source-file cap, and non-VBA XML decompression is bounded by file-size and
adapter iteration limits rather than a full streaming archive validator. See
`docs/18_PHASE2_EVIDENCE.md`.

### Q-009 — Defined-name and local-name resolution

calamine drops `localSheetId`, and formualizer-parse reports `LET`/`LAMBDA`
locals as named references. Phase 2 needs an explicit resolution policy that
distinguishes workbook names, sheet-scoped names, local bindings, and unknown
identifiers; unresolved names must stay unresolved rather than becoming graph
edges.

**Status:** policy implemented in Phase 2 (2026-12-16). A named reference that
matches a defined name becomes an edge to a `defined_name` graph node marked
**ambiguous** because its scope (workbook vs sheet or local binding) cannot be
verified. A named reference with no matching defined name remains
**unresolved** against an unresolved node (or partial-formula limitation), not
a guessed cell. `LET`/`LAMBDA` local names keep the Phase 1 partial status and
are aggregated into `ANALYSIS.FEATURE_UNINSPECTED`. Defined-name definitions
are omitted from report JSON.

## Phase 2 evidence (2026-12-16)

Full details, limits, graph policy, and command results are recorded in
`docs/18_PHASE2_EVIDENCE.md`.

- Bounded folder traversal skips symlinks, enforces root containment, depth,
  entry, file-count, skip-record, and graph-edge limits, and marks the scan
  partial on any limit or skipped entry.
- Per-file fingerprinting (streaming SHA-256 with a hard byte cap), read-only
  calamine inspection, formula parsing, graph construction, findings, coverage
  notes, and JSON report serialization are implemented in `gridloom-core`.
- `gridloom-scan <folder>` emits deterministic pretty JSON; scanning `fixtures/`
  produces `status: partial`, 13 candidate files (8 parsed, 3 partial, 2
  failed), 1 unsupported file, 26 formulas (20 supported, 4 partial, 2
  unresolved), an 80-node/54-edge graph, and 13 findings.
- Report DTOs exclude raw formula text, VBA source, defined-name definitions,
  absolute paths, and cell values; `scope` flags disclose this.
- Finding rules implemented: `FILE.UNSUPPORTED_FORMAT`, `FILE.PARSE_FAILED`,
  `FILE.RESOURCE_LIMIT`, `SHEET.HIDDEN`, `FORMULA.PARSE_UNRESOLVED`,
  `LINK.EXTERNAL_REFERENCE`, `VBA.PRESENT`, `ANALYSIS.FEATURE_UNINSPECTED`.
  `LINK.TARGET_MISSING` and `VBA.MISSING_REFERENCE` remain unimplemented
  because calamine does not expose the needed evidence.
- Report timestamps are intentionally omitted for deterministic output in
  Phase 2; date fields belong to Phase 3 persistence / Phase 5 export.

## Phase 3 evidence (2026-12-16)

Full details are recorded in `docs/19_PHASE3_EVIDENCE.md`.

- D-007 (SQLite with migrations) is implemented and tested: schema version 1
  in `crates/gridloom-core/migrations/0001_initial.sql`, parameterized
  repository queries, foreign keys enforced, future schema versions rejected,
  and interrupted `running` runs recovered as `failed` on open.
- Projects and scan runs persist across restart; completed/partial reports
  round-trip exactly through `load_scan_report`; cancelled/failed runs are
  terminal and never load a report.
- Project deletion cascades to all stored scan data; original workbooks are
  untouched.
- Raw formula text, defined-name definitions, VBA source, and cell values
  remain absent from the database (schema and byte-level tests).
- At Phase 3 completion there was no Tauri scan IPC, product UI, or report
  export (Phases 4–5); Phase 4 has since landed (below), while report export
  remains unimplemented.

## Phase 4 evidence (2026-12-17)

Full details are recorded in `docs/20_PHASE4_EVIDENCE.md`.

### D-009 — Native folder dialog with a minimal capability set

**Decision:** add `tauri-plugin-dialog` 2.9.0 and
`@tauri-apps/plugin-dialog` 2.9.0 for native folder selection, with the
single main-window capability granting only `core:event:allow-listen`,
`core:event:allow-unlisten`, and `dialog:allow-open`. The earlier Phase 0
`core:default` capability was removed.
**Reason:** the UI needs a native folder picker and scan-status events, but
not generic filesystem, shell, HTTP, window, dialog-save, or event-emit
permissions. Rust revalidates and canonicalizes every picked/saved path.
**Trade-off:** the dialog crate declares `rust-version = "1.94"`, so the
desktop crate's MSRV rose from 1.92 to 1.94 (the core crate remains 1.89);
the default `gtk3` feature is enabled on Linux. The dialog crate compiles
`tauri-plugin-fs` for scope types, but no fs plugin is initialized or
permissioned and no asset protocol is configured.
**Reversal condition:** replacing the dialog plugin or adding any filesystem,
save-dialog, or event-emit permission requires a security review and threat
model update.

### D-010 — Scan progress/cancellation model and report persistence granularity

**Decision:** core exposes `ScanStage` (`discovering_files`,
`inspecting_workbooks`, `finalizing_report`), `ScanProgress` (actual counts and
current relative path), `ScanCancellation`, and
`ScanOutcome::{Report(Box<ScanReport>), Cancelled}` through
`scan_directory_with_progress`; the existing `scan_directory` wrapper keeps
its deterministic output. The desktop shell adds a non-cancellable
`saving_results` stage before persistence. Cancellation stops scheduling,
discards the in-memory partial report, and is rechecked under the state mutex
before saving. Completed/partial reports are persisted in one transaction at
the end of a scan; cancelled/failed runs record terminal status plus a
sanitized summary and store no report.
**Reason:** honest stage/count reporting without fabricated percentages, a
cancel control that stops work promptly, and no cancelled or failed scan
mislabeled as complete.
**Trade-off / discrepancy:** this does not preserve already completed
per-file results for cancelled or failed scans, unlike the suggestion in
`docs/02_ARCHITECTURE.md` section 8 and `docs/07_DATA_MODEL.md` section 4;
those sections now carry implementation notes. Also, progress events do not
include a running `findings_count` (only actual file counts/stages) because
findings are finalized with the report. Adding per-file persistence or a live
finding count would require a separate persistence/event design decision.
**Reversal condition:** a demonstrated user need for partial cancelled-scan
reports; implement with an explicit transactional persistence design and
tests.

### D-011 — Scoped CSP inline-style exception

**Decision:** production CSP allows `style-src 'self' 'unsafe-inline'` while
keeping scripts restricted to `'self'` (no inline scripts, no
`unsafe-eval`) and `connect-src` restricted to Tauri IPC; dev CSP additionally
allows only the local Vite endpoints.
**Reason:** React sets one inline width style for the real scan progress bar
(`src/components/ScanProgressPanel.tsx`); without `'unsafe-inline'` that
dynamic width would be blocked.
**Trade-off:** inline styles are permitted, although workbook data is never
inserted into style attributes and all workbook-derived text renders through
React text nodes. No workbook HTML is injected.
**Reversal condition:** replace the inline width style with a non-inline
mechanism and remove `'unsafe-inline'` from `style-src`.

### Phase 4 evidence summary

- Eight typed commands (`app_info`, `list_projects`, `get_project`,
  `create_project`, `delete_project`, `start_scan`, `cancel_scan`,
  `get_scan_report`) validate arguments in Rust and return typed DTOs with
  short `{ code, message }` errors.
- The desktop UI implements first-launch explanation, project creation with
  the native folder picker, explicit scan start, actual progress stages and
  counts, cancellation, partial/failed/cancelled states, workbook inventory
  and detail, findings list/filters/detail, settings/privacy, and confirmed
  project deletion.
- Progress/finished events carry only IDs, stages, counts, current relative
  path, status, and sanitized summary; no raw formula/VBA/cell content or
  absolute paths are emitted (the selected project root and database path are
  disclosed separately in project/settings DTOs).
- The scripted browser smoke with the real fixture report verified the flow,
  filters, progress transitions, cancellation, delete modal/focus behavior,
  800×560 layout, and literal rendering of the `<script>alert(1)</script>`
  sheet name.
- Not implemented in Phase 4: report export (HTML/CSV), dependency table and
  graph views, finding acknowledgement/status, CSV formula-injection defense,
  per-file partial persistence for cancelled/failed scans, frontend unit test
  runner, and native interactive E2E automation.

## Phase 5 evidence (2026-12-18, slice 1)

### D-012 — Dependency table derived on demand from the stored graph

**Decision:** `gridloom-core::dependencies::summarize_dependencies` folds the
stored cell-level graph edges into deterministic, bounded workbook/sheet-level
rows (source workbook/sheet, target kind, target label, resolution, reference
count, up to five sample source cells), capped at 500 rows. The desktop command
`get_dependency_table(scan_id)` loads the stored report through the existing
`get_scan_report` path and returns the summary; the Dependencies screen fetches
it when opened. No schema change, migration, persistence of derived rows,
dependency, or capability change was made.
**Reason:** the plan's first Phase 5 task needs a readable table from existing
graph evidence without introducing new stored data or inventing targets.
`contains_sheet` edges are excluded as structural; unresolved/ambiguous targets
keep separate rows; target sheet names are decoded from stable node IDs so
sheet names containing `!` or `:` are not misparsed; dangling/unclassifiable
edges are omitted and counted in coverage rather than guessed.
**Trade-off:** opening Dependencies reads the stored report a second time
instead of widening `get_scan_report` or persisting the summary; the 500-row
and 5-sample caps hide detail beyond their limits (flagged via `truncated`,
`graph_truncated`, and coverage notes). Cell-level detail has no dedicated UI.
**Reversal condition:** if reports grow enough that a second read is
noticeably slow, persist the summary with a migration or return it alongside
the report DTO; if users need full cell-level inspection, add a detail view
over stored edges before considering persistence changes.

### Phase 5 slice 1 evidence summary

- Core: `graph.rs` node-ID decode/parse helpers and `dependencies.rs`
  summarizer with 4 unit tests; 2 fixture integration tests in
  `tests/dependencies.rs`. The fixture graph's 35 formula edges fold into 19
  rows (9 resolved, 6 ambiguous, 4 unresolved), 19 containment edges skipped.
- Desktop: `get_dependency_table` command and 1 new desktop test (5 total).
- Frontend: `Dependencies` nav/screen with search, filters, sorting, legend,
  coverage notes, truncation callouts, and explicit empty state; ResolutionBadge
  and CSS variants.
- Verification: `cargo fmt --check`, `cargo clippy -D warnings`,
  `cargo test --workspace` (107 tests), `npm run check`, `npm run build`, and a
  scripted Chromium smoke against a stubbed Tauri bridge (19 rows, filters,
  search, sorting, 800×560 no page overflow, no console errors).
- Not implemented: graph visualization, standalone HTML/CSV export, report
  preview, CSV formula-injection defense, cell-level dependency view. The
  verification limits from earlier phases remain (stubbed bridge smoke, no
  frontend unit runner, no native interactive E2E).

## Change protocol

Any decision that affects the language stack, file-format support, macro execution, network behavior, data persistence, licensing, or commercial claims must be updated here and in the relevant specification. Record reason, alternatives, trade-offs, evidence, and reversal conditions.
