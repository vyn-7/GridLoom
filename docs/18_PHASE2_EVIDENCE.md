# Phase 2 Evidence — Core Domain and Scan Pipeline

- **Date:** 2026-12-16
- **Task:** Phase 2 from `docs/09_IMPLEMENTATION_PLAN.md` (core domain types,
  bounded scan pipeline, fingerprinting, per-file outcomes, dependency graph,
  initial finding rules, deterministic CLI/test harness).
- **Status:** complete on Linux against synthetic fixtures. No Tauri IPC,
  product UI, or report export exists yet (Phases 4–5); Phase 3 SQLite
  persistence has since landed (see `docs/19_PHASE3_EVIDENCE.md`).
- **Environment:** same user-local Rust 1.100.1 toolchain recorded in
  `docs/15_PHASE0_PREFLIGHT.md`.

## 1. Modules added or changed

```text
crates/gridloom-core/src/
  limits.rs       AnalysisLimits + ScanLimits defaults (table below)
  text.rs         reason sanitizing and relative path rendering
  archive.rs      ZIP central-directory preflight and VBA entry cap
  fingerprint.rs  streaming SHA-256 with a hard byte cap
  traverse.rs     sorted bounded discovery, symlink/root-escape guards
  workbook.rs     calamine 0.40 adapter wired to archive preflight
  formula.rs      unchanged Phase 1 formualizer-parse adapter
  graph.rs        deterministic graph IDs, edge resolution, dedupe/cap
  findings.rs     8 versioned rule constants and finding constructors
  domain.rs       serializable scan report and graph DTOs
  scan.rs         per-file pipeline, totals, coverage, status, findings
  bin/gridloom-scan.rs  CLI harness printing deterministic pretty JSON
```

The analysis logic remains in `gridloom-core` with no Tauri, network, shell, or
persistence dependency. Raw formula text, VBA source, defined-name
definitions, cell values, and absolute paths are excluded from the report DTOs.

## 2. Default limits (`limits.rs`)

| Limit | Default |
|---|---|
| `max_file_bytes` | 64 MiB |
| `max_sheets` | 512 |
| `max_formulas` | 200,000 |
| `max_formula_chars` | 8,192 |
| `max_defined_names` | 65,536 |
| `max_vba_modules` | 512 |
| `max_archive_entries` | 20,000 |
| `max_archive_uncompressed_bytes` | 512 MiB declared total |
| `max_compression_ratio` | 1,000 (uncompressed / compressed per non-empty entry) |
| `max_vba_project_bytes` | 16 MiB verified by capped decompression |
| `max_entries` (folder) | 100,000 directory entries |
| `max_files` (folder) | 10,000 supported workbooks |
| `max_depth` (folder) | 32 levels below root |
| `max_recorded_skips` | 200 unsupported/skipped records |
| `max_graph_edges` | 100,000 edges |

Limit hits are reported explicitly through coverage notes and, where relevant,
`FILE.RESOURCE_LIMIT` or `ANALYSIS.FEATURE_UNINSPECTED` findings. A file that
trips a size, archive, or entry limit fails without aborting the folder scan.

## 3. Q-008 archive preflight and residual risk

`archive.rs` opens each candidate read-only and runs before
`calamine::open_workbook_auto`:

1. Parses the ZIP central directory with `zip` 9.9.0.
2. Rejects containers above `max_archive_entries`.
3. Sums declared uncompressed sizes with checked arithmetic and rejects totals
   above `max_archive_uncompressed_bytes`.
4. Rejects a non-empty entry whose declared uncompressed/compressed ratio
   exceeds `max_compression_ratio`.
5. Finds candidate VBA entries by raw entry-name bytes (case-insensitive
   basename `vbaProject.bin`, so a non-UTF-8 path prefix cannot hide one).
6. Decompresses each VBA entry to `io::sink()` through `Read::take(cap + 1)`.
   If actual decompressed bytes or their total exceed `max_vba_project_bytes`,
   the workbook adapter skips `vba_project()` and records
   `ExtractionWarning::VbaProjectTooLarge`; a decompression/read error skips
   it with `VbaProjectReadFailed`. The bytes are never retained.

**Residual risk (documented, not eliminated):** `ZipArchive::new` parses the
central directory after only the 64 MiB source-file cap. A crafted file within
that cap could still force central-directory allocation in `zip`/calamine.
The preflight does not decompress or validate arbitrary non-VBA members, and
calamine's own XML/cell allocations remain bounded only by the file-size cap
plus adapter iteration limits. This is not a proof of bounded parser memory
for hostile archives.

## 4. Verified fixture-scan outcome

Command:

```sh
export PATH="$HOME/.cargo/bin:$PATH"
cargo run -q -p gridloom-core --bin gridloom-scan -- fixtures
```

Observed structured output for `fixtures/` (deterministic across runs):

| Field | Value |
|---|---|
| `status` | `partial` |
| candidate files | 13 (8 parsed, 3 partial, 2 failed) |
| unsupported files | 1 (`legacy.xls`, synthetic placeholder) |
| formulas | 26 total: 20 supported, 4 partial, 2 unresolved |
| graph | 80 nodes, 54 edges, not truncated |
| findings | 13 total: 0 critical, 0 high, 4 medium, 7 low, 2 info |

Findings by rule:

| Rule | Count | Severity |
|---|---|---|
| `FILE.PARSE_FAILED` | 2 (`malformed.xlsx`, `truncated.xlsx`) | Medium |
| `FORMULA.PARSE_UNRESOLVED` | 2 (`unresolved_formula.xlsx` cells A1, A2) | Medium |
| `LINK.EXTERNAL_REFERENCE` | 3 (`external_refs.xlsx`) | Low |
| `SHEET.HIDDEN` | 2 (`multi_sheet.xlsx`) | Low |
| `ANALYSIS.FEATURE_UNINSPECTED` | 2 (`defined_names.xlsx`, `dynamic.xlsx`) | Low |
| `FILE.UNSUPPORTED_FORMAT` | 1 (`legacy.xls`) | Info |
| `VBA.PRESENT` | 1 (`vba.xlsm`, 5 modules listed) | Info |

Coverage notes in the fixture report: `SCOPE_SUPPORTED_FORMATS`,
`LIMITATION_FORMULA_EXECUTION`, `LIMITATION_CELL_VALUES`,
`LIMITATION_EXTERNAL_LINK_METADATA`, `LIMITATION_VBA_INSPECTION`,
`LIMITATION_DEFINED_NAME_SCOPE`, `LIMITATION_STRUCTURED_TABLES`, and
`DISCOVERY_UNSUPPORTED_FILES` (`count: 1`).

The CLI exits 0 on a valid scan, 2 on bad arguments, and 1 on a root-level
error, with JSON on stdout and no logging/network side effects.

## 5. Finding-rule inventory (catalogue version 1)

Implemented and fixture-tested:

| Rule | Severity | Confidence |
|---|---|---|
| `FILE.UNSUPPORTED_FORMAT` | Info | Confirmed |
| `FILE.PARSE_FAILED` | Medium | Confirmed |
| `FILE.RESOURCE_LIMIT` | Medium | Confirmed |
| `SHEET.HIDDEN` | Low | Confirmed |
| `FORMULA.PARSE_UNRESOLVED` | Medium | Confirmed |
| `LINK.EXTERNAL_REFERENCE` | Low | Confirmed |
| `VBA.PRESENT` | Info | Confirmed |
| `ANALYSIS.FEATURE_UNINSPECTED` | Low | Confirmed |

Each finding carries `rule_id`, `rule_version` (1), category, severity,
confidence, safe location/relative path, evidence, explanation, plain-language
`why_it_matters`, limitations, recommendation, and related graph node IDs
where applicable.

Not implemented in this phase (no parser evidence/fixture yet):

- `LINK.TARGET_MISSING` — external targets are never opened or resolved on
  disk; only parsed formula references are reported.
- `VBA.MISSING_REFERENCE` — calamine exposes module names only, not VBA
  project references.

## 6. Graph and identity policy

- Node IDs are deterministic ASCII strings with percent-encoded untrusted
  path/sheet/cell components, stable for identical file bytes and analyzer
  version.
- Node kinds: workbook, sheet, cell, range, 3D range, defined name, external
  workbook, table, unresolved.
- Edge kinds: `contains_sheet` and `formula_reference`.
- Resolutions: `resolved`, `ambiguous`, `unresolved`.
- Defined names resolve to defined-name nodes but are marked `ambiguous`
  because calamine drops `localSheetId` (Q-009 policy).
- Structured table references map to table nodes and are marked `ambiguous`.
- External labels are normalized to a basename. Named workbook tokens such as
  `Budget2024.xlsx` resolve; numeric relationship tokens like `[1]` are
  marked `ambiguous` because relationship metadata is not exposed.
- Unparseable formulas produce unresolved edges to an unresolved node rather
  than guessed targets.
- Duplicate edges are collapsed and the graph is capped at `max_graph_edges`;
  truncation sets `truncated` flags on the report/graph and adds a coverage note
  plus `ANALYSIS.FEATURE_UNINSPECTED` finding.

## 7. Commands run and results

| Command | Result |
|---|---|
| `cargo fmt --all` | passed |
| `cargo clippy --all-targets -- -D warnings` | passed, 0 warnings |
| `cargo test` | passed: 82 tests (14 unit + 26 formula coverage + 26 scan pipeline + 16 workbook extraction), 0 failed |
| `python3 tools/generate_fixtures.py` | passed; SHA-256 of every fixture byte-identical before/after |
| `cargo run -q -p gridloom-core --bin gridloom-scan -- fixtures` | exit 0; summary in section 4 |
| `cargo metadata --format-version 1 --locked` | passed; lockfile resolves all dependencies |

`scan_pipeline.rs` covers:

- full fixture inventory, findings, coverage, counts, and hidden/very-hidden
  reporting;
- deterministic repeated scans and byte-identical CLI JSON;
- privacy check: no absolute paths, raw formula strings, defined-name
  definitions, or VBA source in report JSON;
- mixed valid/invalid/oversize/unsupported/nested folders without aborting,
  plus before/after source byte equality;
- empty folder and valid-without-findings folder status;
- rescan after file replacement updates fingerprint and findings;
- formula-length, formula-count, and VBA-module truncation events;
- traversal entry, file, depth, skip-record, and graph-edge limits;
- invalid roots as startup errors;
- hostile/non-UTF-8 names kept as plain data with ASCII graph IDs;
- graph resolution for cross-sheet, range, 3D, external, defined-name,
  structured, and unresolved cases;
- VBA preflight, VBA byte-cap skip with `FILE.RESOURCE_LIMIT`, archive entry
  cap, declared uncompressed cap boundary, compression-ratio bomb rejection,
  malformed container read failure, and non-workbook ZIP parse failure without
  leaking member names;
- symlink skipping and root-escape prevention, non-UTF-8 path flagging, and
  unreadable file/directory reporting;
- source fixture hashes unchanged after a scan.

Earlier `formula_coverage.rs` (26 tests) and `workbook_extraction.rs` (16
tests) continue to pass.

## 8. Known limitations and deferred work

- **No report timestamp in Phase 2.** `ScanReport` intentionally omits scan
  time so repeated scans and CLI output are byte-identical. `docs/03` says
  reports should include a date; dates will be recorded by the Phase 3
  persistence layer and Phase 5 export layer (or injected as a separate wrapper
  field), keeping the analyzer report deterministic.
- **No cancellation/progress hook yet.** `scan_directory` runs synchronously
  with bounded limits; cancellation and progress belong to the Phase 3/4 job
  boundary and must not report fake completion.
- **Central-directory parsing residual risk** remains as described in
  section 3.
- **External-link parts and defined-name scope** are not exposed by
  calamine 0.40, so related limitations remain in every report.
- **Fingerprint is recomputed after inspection** to detect source changes
  during a scan; a changed file becomes `Partial` with
  `source_changed_during_scan`.
- **`modified_at_unix`** is OS metadata and is the only intentionally
  environment-dependent report field; determinism tests run on the same folder.
- **No persistence or UI integration** yet; `gridloom-core` is exercised through
  its library API and CLI harness only.

## 9. Next smallest step

Begin Phase 3: define the SQLite schema/migrations and repository functions
for projects and scan runs, persisting this report model without raw formula
text, VBA source, or absolute paths by default. Do not start Phase 4 UI work
before persistence and state transitions are tested.
