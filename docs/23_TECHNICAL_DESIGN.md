# Technical Design Document

This document describes GridLoom **as actually implemented** (2026-12-20,
Rust 1.100.1, Slint 1.19.1). Specifications in `docs/00`–`docs/09` state
intent; where reality differs, this document records the difference.

## 1. Product shape

GridLoom is a local-first desktop application (with a planned native mobile
application reusing the same application layer) that statically inventories
supported Excel workbooks (`.xlsx`, `.xlsm`) in a user-chosen folder and
produces an evidence-backed rescue report. It never executes workbook code,
never modifies source files, and makes no network requests from the analysis
engine.

## 2. Crate layering

```text
crates/gridloom-core     analysis + persistence, zero UI/toolkit dependencies
crates/gridloom-app      toolkit-agnostic application layer (actions, state, workers)
crates/gridloom-desktop  native Slint desktop shell (main.rs glue + ui/*.slint)
```

Dependency direction is strictly downward: desktop → app → core. The core
never links a UI toolkit, so the same `gridloom-app` behavior can later drive
a Slint mobile shell, and everything below the shell is testable headlessly.

### 2.1 `gridloom-core`

| Module | Responsibility |
|---|---|
| `limits.rs` | All resource limits in one struct (`ScanLimits`/`AnalysisLimits`); nothing in the pipeline hardcodes a cap |
| `text.rs` | Sanitizing (control chars, length bounds) and forward-slash relative paths |
| `traverse.rs` | Sorted bounded directory walk; canonicalizes the root, skips symlinks/special files, verifies containment, reports every skip as a coverage note |
| `archive.rs` | ZIP central-directory preflight before calamine: entry count, declared-uncompressed total, per-entry compression ratio, VBA entry location by raw bytes + capped decompression to `io::sink()` |
| `fingerprint.rs` | Streaming SHA-256 with a hard byte cap; rechecked after parsing (`source_changed_during_scan`) |
| `workbook.rs` | Read-only calamine 0.40 adapter: sheets/visibility, formula cells (shared formulas expanded), defined names (names only), VBA module names (names only) |
| `formula.rs` | `formualizer-parse` 4.4.1 adapter; parse-only, never evaluates |
| `graph.rs` | Deterministic node IDs (`kind:sheet:workbook:path:...`), edge dedupe/cap, explicit `resolved/ambiguous/unresolved` edges |
| `findings.rs` | Versioned rule constructors (`rule_id` + `rule_version` on every finding) |
| `domain.rs` | Serializable report DTOs; privacy-scoped (no raw formula text, no cell values, no VBA source, no absolute paths) |
| `scan.rs` | Per-file pipeline, totals, coverage notes, scan status, `scan_directory_with_progress` + cancellation |
| `persistence.rs` | rusqlite (bundled), schema version 1 via `user_version`, parameterized repositories, transactional writes, interrupted-run recovery, cascade deletion |
| `dependencies.rs` | Folds the stored cell-level graph into bounded sheet-level rows (≤500) with sample cells |
| `export.rs` | CSV findings export: manifest rows + defused/quoted cells (no HTML output; D-008) |
| `bin/gridloom-scan.rs` | CLI: deterministic pretty-JSON report to stdout |
| `bin/gridloom-bench.rs` | Phase 6 benchmark harness with a built-in determinism check |

### 2.2 `gridloom-app`

- `AppState`: one mutex guarding `Database` + active-scan registration; scan
  workers run outside the lock on dedicated threads.
- Actions validate inputs before touching the database or filesystem
  (`create_project` canonicalizes and requires an existing directory;
  `prepare_scan` re-validates the stored root on every scan).
- `EventSink` trait: scan workers emit `ScanProgress`/`ScanFinished` events;
  the UI host forwards them onto its event loop. Cancellation is an
  `AtomicBool` checked at safe boundaries; a cancel requested before the save
  wins and leaves no report.
- `paths.rs`: per-OS app-data resolution (`$XDG_DATA_HOME`/`~/.local/share` +
  `com.gridloom.desktop` on Linux), 0700/0600 best-effort permissions.

### 2.3 `gridloom-desktop`

- `ui/*.slint`: display-only components. `AppUi` (global) holds display-ready
  values; `UiActions` (global) exposes callbacks. Rust owns all filtering,
  sorting, formatting, and state transitions.
- `main.rs`: the view model (`Vm` behind `Arc<Mutex<_>>`) + presenter
  functions that push `Vm` state into `AppUi`. Scan events arrive from worker
  threads via `slint::invoke_from_event_loop` and re-present from the same
  source. Folder picking and save dialogs use `rfd` (GTK3 on Linux).
- `graph_layout.rs`: deterministic bounded graph layout (≤120 nodes, ≤400
  edges, workbook columns) with explicit truncation disclosure; the
  dependency table remains the complete accessible alternative.
- Export flow: preview modal shows the exact bytes, then a native save dialog
  (user-selected destination; native overwrite confirmation).

## 3. Scan pipeline flow

```text
user picks folder → AppState.prepare_scan (validates root, starts 'running' run)
  → worker thread: scan_directory_with_progress
      traverse (bounded, sorted) → per file:
        fingerprint → archive preflight → calamine read → formula parse
        → graph build → rules → FileRecord + findings + coverage
      → ScanReport (+ progress events per stage)
  → complete_scan_run: cancel re-check → finish_scan_run (one transaction)
  → ScanFinished event → UI refreshes from the database
```

Failure isolation is per file: one bad workbook becomes a `failed`/`partial`
record with a sanitized error, never a crashed scan. Any limit hit marks the
scan `partial` and is disclosed in coverage notes.

## 4. Privacy model

Persisted and exported data: project name, root path (disclosed), relative
paths, sizes, timestamps, SHA-256, sheet/module/defined-name names, counts,
graph node IDs/labels, findings with evidence text, coverage notes.
Excluded everywhere: raw formula text, cell values, VBA source, defined-name
definitions, absolute paths. Enforced by DTO design plus tests
(schema-column checks and byte-level absence in the database; export tests
cover injection defusal). The CSV export is the only file artifact (D-008).

## 5. Determinism and honesty

Same bytes + same analyzer version ⇒ identical report (no timestamps in the
report; run timestamps live only in the database). Missing findings are never
proof of safety: every view and export carries scope flags, coverage notes,
limitations, and the disclaimer. Unsupported features surface as explicit
findings (`ANALYSIS.FEATURE_UNINSPECTED`) rather than silence.

## 6. Key decisions

D-002 (native Slint shell, mobile target), D-004 (static-only analysis),
D-007 (SQLite with migrations), D-008 (CSV-only reports), Q-008 (archive
preflight residual risk) in `docs/12_DECISIONS_AND_OPEN_QUESTIONS.md`.

## 7. Known limitations

- ZIP central-directory parse memory is bounded only by the 64 MiB file cap
  (documented residual risk, `docs/18` §3).
- At-rest encryption uses SQLCipher with a locally generated key file; it covers casual copying, not a compromised user account. OS permissions are best-effort.
- Graph overview renders a bounded slice (≤120/≤400) with disclosure; the
  table shows complete aggregated rows.
- Windows/macOS/mobile are untested (recorded in `docs/22` §4).
- `LINK.TARGET_MISSING` and `VBA.MISSING_REFERENCE` rules are unimplemented
  (calamine does not expose the needed evidence).
