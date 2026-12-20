# Phase 5 Evidence — Graph and Report Export (Slice 1)

- **Date:** 2026-12-18
- **Task:** Phase 5, task 1 from `docs/09_IMPLEMENTATION_PLAN.md`: workbook/sheet-level dependency table from the stored scan report.
- **Status:** slice 1 complete on Linux against synthetic fixtures. Graph visualization (task 2), standalone HTML/CSV export and preview (tasks 3–4), CSV formula-injection defense (task 5), and the full export manifest (task 6) remain unimplemented; Phase 5 is **not** complete.
- **Environment:** same as Phase 4 (Linux x86_64, user-local Rust/Cargo 1.100.1, Node 26.12.1 / npm 11.20.0, Tauri 2.13.1). No dependency or migration was added.

## 1. What was built

```text
crates/gridloom-core/src/graph.rs          NodeIdentity, decode_component,
                                           parse_node_id + unit test
crates/gridloom-core/src/dependencies.rs   DependencyTargetKind, DependencyRow,
                                           DependencySummary, summarize_dependencies
                                           + 4 unit tests
crates/gridloom-core/tests/dependencies.rs 2 integration tests over fixtures
src-tauri/src/lib.rs                       get_dependency_table command,
                                           state method, desktop test (now 5 tests)
src/types.ts                               graph node/edge + dependency DTOs
src/api.ts                                 getDependencyTable wrapper
src/format.ts                              target-kind and resolution labels
src/components/Badges.tsx                  ResolutionBadge (text + title)
src/components/DependenciesView.tsx        dependency table screen
src/App.tsx                                Dependencies nav entry and report gating
src/styles.css                             resolved/ambiguous/unresolved badge styles
```

### Core summarization (`gridloom-core::dependencies`)

`summarize_dependencies(&DependencyGraph) -> DependencySummary` folds the stored
cell-level formula-reference edges into deterministic rows grouped by:

- source workbook (`edge.evidence.relative_path`);
- source sheet (`edge.evidence.sheet`);
- target kind: `sheet` (cell/range on a sheet), `sheet_range` (3-D range),
  `defined_name`, `external_workbook`, `table`, or `unresolved`;
- target label (sheet name for cell/range targets, otherwise the stored graph
  node label, e.g. `Budget2024.xlsx`, `[1]`, `TaxRate`, `Table1`,
  `Unparseable formula cell`);
- resolution (`resolved`, `ambiguous`, `unresolved`).

Rules and bounds:

- `contains_sheet` edges are structural and excluded (count reported as
  `containment_edges_skipped`).
- Target sheet names are recovered from the stable, percent-encoded node ID
  (`parse_node_id` / `decode_component`) rather than parsed from labels, because
  sheet names may contain punctuation such as `!` or `:`.
- Unresolved and ambiguous targets keep their own rows; no target is inferred
  for dangling or unclassifiable edges (counted as `unclassified_edges_skipped`
  and disclosed in coverage notes).
- Rows are sorted by source workbook, source sheet, target kind, target label,
  and resolution order (resolved → ambiguous → unresolved). Output is
  deterministic for the same stored graph.
- At most `MAX_DEPENDENCY_ROWS` (500) rows and `MAX_SAMPLE_CELLS` (5) source
  cell labels per row are retained; dropping data sets `truncated` and/or
  reports it in `coverage`.
- `graph_truncated` is copied from the stored graph so an edge-limited scan is
  visibly incomplete.
- No formula text, cell values, VBA source, or absolute paths appear in the
  summary; sample cells are A1 labels from edge evidence.

No schema change or migration was needed: the summary is derived on demand from
the existing stored graph tables. The stored report is unchanged.

### IPC boundary

One new typed command: `get_dependency_table(scan_id)` (snake_case arguments).
It validates the scan id, reuses the stored-report load path
(`get_scan_report`; rejects running/cancelled/failed/missing runs with
`not_found`), runs on `spawn_blocking`, and returns a `DependencySummary`. It
opens no workbook file, writes nothing, makes no network call, and exposes no
generic path, shell, or event-emit capability. The capability set and CSP are
unchanged from Phase 4.

### UI (`Dependencies` screen)

- Navigation item appears for the selected project after Findings; gated by the
  same report states as Workbooks/Findings (no project, no scan, scan running,
  cancelled/failed, report loading, report error and retry).
- Shows the not-a-guarantee callout, partial-scan warning, scan summary
  (formula edges folded, aggregated rows, containment links excluded),
  plain-language resolution legend, and coverage notes.
- Table columns: source workbook, source sheet, target (kind + label),
  resolution badge, reference count, sample source cells. Search matches
  workbook, sheet, target kind/label, resolution, and sample cells. Filters for
  source workbook, target kind, and resolution. Sortable source, target,
  resolution, and references columns.
- Explicit empty state ("No formula dependencies were recorded") with the
  caveat that missing edges do not prove independence.
- Truncation/edge-limit callouts appear when `graph_truncated` or `truncated`.
- All workbook-derived strings render through React text nodes; resolution
  badges use text plus color and include a description title.
- The view fetches `get_dependency_table` when opened rather than during report
  load, so other screens do not pay for the second stored-report read.

## 2. Verification actually run

| Command | Result |
|---|---|
| `cargo fmt --all -- --check` | clean |
| `cargo clippy --workspace --all-targets -- -D warnings` | pass |
| `cargo test --workspace` | 107 passed, 0 failed: 102 core (20 unit + 2 dependencies + 26 formula + 8 persistence + 26 scan pipeline + 4 scan progress + 16 extraction) + 5 desktop |
| `npm run check` | pass (`tsc --noEmit`) |
| `npm run build` | pass (32 modules; CSS 22.12 kB, JS 309.16 kB / 89.09 kB gzip) |
| `cargo run -q -p gridloom-core --bin gridloom-scan -- fixtures` | unchanged 80 nodes / 54 edges; used to capture the fixture report for the UI smoke |

Tests added:

| Test | Verifies |
|---|---|
| `graph::tests::node_ids_round_trip_through_decoding` | round-trip of all node ID kinds with punctuation/spaces, rejection of malformed IDs |
| `dependencies::tests::aggregates_same_sheet_targets_and_bounds_samples` | folding multiple formula cells per sheet target, sample cap and order, containment exclusion |
| `dependencies::tests::keeps_resolutions_and_target_kinds_separate` | all target kinds and resolution classes stay in distinct rows in deterministic order |
| `dependencies::tests::reports_row_cap_and_missing_target_nodes` | 500-row cap sets `truncated`, dangling targets are unclassified, coverage notes, deterministic repeat |
| `dependencies::tests::propagates_graph_truncation_disclosure` | `graph_truncated` reaches summary and coverage notes |
| `tests/dependencies.rs::fixture_scan_dependency_summary_is_consistent_and_explicit` | row counts sum to stored formula edges, known fixture targets/resolutions (`Budget2024.xlsx`, `[1]`, `[2]`, `TaxRate`, `Table1`, `Inputs`, `Inputs:Summary!A1`, unresolved cells/dynamic refs), source workbooks exist in report, deterministic repeat |
| `tests/dependencies.rs::summary_does_not_infer_targets_from_dangling_edges` | a dangling target edge produces no row and is disclosed as unclassified |
| desktop `dependency_table_is_derived_from_stored_report` | command result equals core summary of the stored report, invalid/unknown ids rejected, cancelled run has no table |

Fixture summary observed: 35 stored formula-reference edges fold into 19 rows
(9 resolved, 6 ambiguous, 4 unresolved); 19 containment edges are excluded; 0
unclassified edges; no truncation.

UI smoke (scripted Playwright/Chromium against the Vite dev server with a
temporary stub of the Tauri IPC bridge serving the real fixture report and a
core-generated dependency summary; stub and screenshot were local-only under
`/tmp/opencode`):

- opened the project, navigated to Dependencies, saw 19 rows including
  `Budget2024.xlsx`, `[1]`, `Table1`, `TaxRate`, `Unparseable formula cell`,
  `INDIRECT: reference target cannot be fully resolved statically`,
  `Inputs:Summary!A1`, and `My Data`;
- resolution badge counts matched rows plus the 3-item legend (10 resolved,
  7 ambiguous, 5 unresolved);
- filtering to unresolved showed 4 rows; searching `budget2024` showed 1 row;
  sorting by references ascending kept all rows;
- 800×560 viewport: `documentElement.scrollWidth == clientWidth == 800`;
- the stub recorded `get_dependency_table` invoked with `scan_id` 7; no console
  or page errors.

**Verification limits:** as in Phase 4, the browser smoke used a stubbed Tauri
bridge and dev-mode React effects (strict-mode double invocation was visible in
the stub call log); no native interactive WebView click-through, no frontend
unit runner, and no `tauri build` rerun were performed for this slice (cargo
check/clippy/test exercise the Tauri command registration).

## 3. Security and privacy notes

- No new dependency, no schema migration, no new capability, no CSP change, and
  no new persistence: the table is derived from already-stored graph data.
- The command is read-only and validates the scan id; it returns the same class
  of workbook-derived strings already returned by `get_scan_report` (sheet
  names, defined names, external workbook labels, unresolved descriptors, A1
  cells). These remain untrusted display text rendered via React.
- No raw formula text, defined-name definitions, VBA source, cell values, or
  absolute paths are added to commands, events, or stored rows.
- Coverage notes and truncation flags are returned with the data so the UI can
  disclose incompleteness instead of implying missing edges mean independence.

## 4. Deviations, limitations, and next step

- **Graph visualization** is not built; the table is the table alternative the
  UI spec requires and is the only Dependencies view for now.
- **HTML/CSV export, report preview, CSV formula-injection defense** are not
  built; no export claims are made.
- **Cell-level detail** is intentionally folded into sheet-level rows with up
  to five sample formula cells; the full cell-level edges remain in the stored
  report (`get_scan_report`) but have no dedicated UI yet.
- **Second stored-report read:** opening Dependencies loads and summarizes the
  stored report again rather than adding the summary to `get_scan_report` or
  report persistence. That keeps the report schema and DTO unchanged at the
  cost of one extra read on a screen that is opened explicitly.
- **Finding acknowledgement/status** remains omitted.

**Next smallest step:** Phase 5 slice 2 — either a bounded dependency graph
visualization built from the same rows/edges with keyboard/table fallback, or
the standalone escaped HTML export of the stored report (with relative paths,
privacy defaults, and version/scope/limitations manifest). The export path
needs a dependency decision (no new crate required if hand-rolled escaping is
used and tested) and a security review before merging.


## Phase 5 slice 2 — escaped HTML/CSV exports with formula-injection defense (2026-12-20)

### What was built

```text
crates/gridloom-core/src/export.rs     csv_cell (defuse+quote), html_escape,
                                        csv_findings_export, html_report_export
crates/gridloom-core/tests/export.rs   5 integration tests
crates/gridloom-desktop/ui/state.slint UiActions: export-html(), export-csv()
crates/gridloom-desktop/ui/overview.slint  export buttons + disclosure text
crates/gridloom-desktop/src/main.rs    export handlers (rfd save dialog,
                                        user-selected destination, sanitized
                                        file stem, notice on outcome)
```

### Behavior

- **CSV** (`csv_findings_export`): manifest rows (schema version, analyzer
  version, rule-catalog version, scan status, scope flags for raw formula
  text / VBA source / absolute paths, findings totals by severity, per-report
  limitations, honest disclaimer), then one row per finding. Cells are
  defused when they begin (after whitespace) with `=`, `+`, `-`, or `@` by
  prefixing `'` (OWASP spreadsheet-injection defense, documented and
  reversible); fields containing commas, quotes, or newlines are RFC 4180
  quoted.
- **HTML** (`html_report_export`): standalone `<!DOCTYPE html>` document, no
  scripts, no external resources, no URLs; all workbook-derived strings
  (paths, sheet names, evidence, labels, project label) pass through
  `html_escape`. Sections: manifest table, limitations, findings table,
  workbook inventory, and the honest "missing finding is not proof of safety"
  callout.
- **File writing** stays in the UI layer per product invariant 7: the save
  destination is chosen through the native save dialog (which confirms
  overwrite of an existing file), and the file stem is sanitized.

### Verification (all on Linux, Rust 1.100.1)

| Command | Result |
|---|---|
| `cargo test -p gridloom-core --test export` | 5 passed: injection defusal, RFC 4180 quoting + embedded newline, manifest disclosure (versions/scope/counts/limitations), HTML escaping of `<script>`/`<img>`/project label, manifest + disclaimer + no scripts/URLs |
| `cargo test --workspace` | 114 passed, 0 failed |
| `cargo clippy --workspace --all-targets -- -D warnings` | clean |
| `cargo fmt --all -- --check` | clean |
| `cargo check -p gridloom-desktop` | pass (desktop wiring compiles) |

### Slice 2b — in-app export preview (2026-12-20)

`PreviewDialog` in `app.slint` plus `preview-open(string)` / `preview-close()` /
`preview-save()` callbacks: the Overview export card gains "Preview" actions
that generate the exact export content, show it in a scrollable monospace
modal (Escape/overlay close, focus-trapped), and only then open the native
save dialog. The saved bytes are the previewed bytes; the save destination is
user-selected and overwrite is confirmed by the native dialog. Property state
lives in `AppUi` (`preview-visible/title/kind/text`); pending export content
is held in the view model (`pending_export`).

### Residual limitations

- **Graph visualization (task 2)** remains unbuilt; the dependency table is
  the required table alternative.
- **Report preview in the UI** (task 4) is now the slice-2b preview modal;
  a rendered-HTML preview inside the app is not built (the preview shows the
  exact file text, which is the honest contract).
- The CSV `'` defusal prefix is visible text in spreadsheet applications; it
  is the standard documented defense and is called out in this file and in
  `export.rs`.
- The HTML export ships inline CSS only; a future theming pass must keep the
  no-external-resources contract.


## Supersession (2026-12-20, same day): HTML export removed

The slice 2 HTML report export documented above was removed on the owner's
direction: the product is a native desktop and mobile application with no
HTML artifacts (D-008 amended). Deleted: `html_report_export`, `html_escape`,
the two HTML export tests, the `export-html` callback, and the HTML preview
mode. The CSV export, its injection defense, its tests, the preview modal,
and the manifest remain unchanged. If HTML output is ever reintroduced it
requires escaping, no scripts/external resources, and a security review
(`docs/04` section 9).


## Phase 5 slice 3 — bounded dependency graph overview (2026-12-20)

Phase 5 task 2 ("graph visualization with table alternative") is complete; with
slices 1-2 this closes Phase 5.

### What was built

```text
crates/gridloom-desktop/src/graph_layout.rs
    layout_graph: deterministic bounded layout (columns grouped by workbook,
    alphabetical; sheets stacked; non-workbook targets in a trailing column)
    with caps MAX_LAYOUT_NODES=120, MAX_LAYOUT_EDGES=400 and honest
    nodes_truncated/edges_truncated flags; 2 unit tests
crates/gridloom-desktop/ui/state.slint
    GraphNodeVis/GraphEdgeVis structs; graph-visible/nodes/edges/note in AppUi;
    graph-view-toggled() in UiActions
crates/gridloom-desktop/ui/dependencies.slint
    "Show graph"/"Show table" toggle; 1600x900 canvas with Path edges colored
    by resolution (resolved/ambiguous/unresolved) and labeled node rects;
    the table view remains the default and the complete accessible alternative
crates/gridloom-desktop/src/main.rs
    present_graph fills the models from the stored report graph; the toggle
    re-renders from the same single view-model source
```

### Honesty contract

- The layout renders a bounded slice; anything cut by the caps is disclosed in
  the canvas note (`Bounded layout: N of M nodes placed; ...`) together with
  the stored graph's own truncation flag.
- Node coordinates are in a fixed virtual canvas; the same stored report always
  produces the same layout (unit-tested).
- Every drawn edge endpoint matches a placed node center (unit-tested).
- The table alternative shows the complete aggregated rows regardless of the
  render caps.

### Verification (Linux, Rust 1.100.1)

| Command | Result |
|---|---|
| `cargo test -p gridloom-desktop` | 2 layout tests pass (determinism/grouping; caps + endpoint integrity) |
| `cargo test --workspace` | 114 passed, 0 failed |
| `cargo clippy --workspace --all-targets -- -D warnings` | clean |
| `cargo fmt --all -- --check` | clean |
| `cargo check -p gridloom-desktop` | pass |

### Residual limitations

- No pan/zoom and no node interaction on the canvas; the table is the
  interaction surface.
- Labels elide at 20 chars; full labels remain available in the table and in
  the stored report.


## Post-Phase-6 product slice (2026-12-20): defined-name resolution + severity escalation

Owner direction: shrink removable limitations. Two changes:

1. **Defined names resolve through their definitions.** Calamine already
   exposes `name -> definition`; `graph.rs` now parses each definition with the
   same static formula adapter (`resolve_definition`) and classifies it as a
   cell target, a range target, a constant, or unmappable (dynamic/unparseable).
   `NamedReference` edges follow: cell/range targets become `Resolved` edges to
   the actual node; constant names become `Resolved` edges to the defined-name
   node; dynamic definitions stay honestly `Ambiguous`. The definition text is
   never persisted (privacy scope unchanged).
2. **`FILE.PARSE_FAILED` escalated Medium -> High** per owner expectation for
   unreadable files.

Fixture effects (verified): `defined_names.xlsx` partial -> parsed; totals now
9 parsed / 2 partial / 2 failed; findings 13 -> 12; severity high 2 / medium 2 /
low 6 / info 2; the remaining partial files are the irreducible ones
(`dynamic.xlsx` INDIRECT, `unresolved_formula.xlsx`). Tests: 4 new graph unit
tests; fixture expectations updated to verified actuals; 120 workspace tests
passing, clippy `-D warnings` clean.
