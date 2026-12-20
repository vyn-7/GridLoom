# Technical Architecture

## 1. Architectural decision

Use a native desktop application with a Rust analysis core and a React/TypeScript UI in a Tauri 2 shell. The analysis core should be independent of Tauri so it can be tested without opening a window and potentially reused by a future CLI.

This is a local desktop product, not a Flask web application. The earlier research report suggested Flask for an initial web UI; this plan supersedes that choice because the selected direction is a packaged desktop scanner with direct local file access and no local HTTP server to manage.

## 2. Logical components

```text
┌─────────────────────────────────────────────────────┐
│ Desktop WebView: React + TypeScript                  │
│ Screens, tables, graph rendering, accessible forms  │
└───────────────────────┬─────────────────────────────┘
                        │ typed Tauri IPC
┌───────────────────────▼─────────────────────────────┐
│ Tauri command boundary                              │
│ Validate DTOs, authorize paths, start/cancel jobs    │
└───────────────────────┬─────────────────────────────┘
                        │ typed domain API
┌───────────────────────▼─────────────────────────────┐
│ Rust analysis core                                  │
│ Inventory → Parse → References → Graph → Findings   │
└────────────┬───────────────────────┬────────────────┘
             │                       │
┌────────────▼──────────┐  ┌─────────▼────────────────┐
│ SQLite persistence    │  │ Export/report generation │
│ projects + scan data  │  │ escaped HTML + CSV       │
└───────────────────────┘  └──────────────────────────┘
```

No network service or model API is part of this architecture.

## 3. Frontend

- React + TypeScript + Vite.
- Use typed request/response schemas that match Rust DTOs.
- Use a small, consistent UI component system and CSS variables. Avoid UI state that duplicates persistent domain state without a clear reason.
- Prefer native Tauri file dialogs for directory selection and export destination selection.
- The frontend must not access arbitrary local file paths directly through an unrestricted filesystem plugin. File scanning and file operations occur in Rust after validating the selected path.
- Render workbook-derived strings as text. Never inject workbook-derived HTML.
- The graph visualization is an optional view over the same graph data shown in tables; graph layout must not become the only way to inspect relationships.

## 4. Tauri shell and IPC

Use Tauri 2 and the official dialog plugin if it passes current platform requirements. Configure capabilities narrowly. The UI needs only the minimum necessary operations: show a folder picker, show an output file/save dialog, receive scan progress, cancel a scan, and invoke named analysis/report commands.

Do not expose generic `read_file`, `write_file`, `run_shell`, arbitrary process execution, or unrestricted URL-opening commands. Commands must express product actions (for example `start_scan`, `cancel_scan`, `get_scan_summary`, `export_report`) and enforce all validation in Rust.

Use explicit DTOs such as:

- `StartScanRequest { project_id, selected_root }`
- `ScanStarted { scan_id }`
- `ScanProgress { scan_id, stage, files_seen, files_completed, findings_count, current_relative_path }`
- `ScanSummary { scan_id, status, totals, unsupported_count, errors_count }`
- `FindingDetail { id, rule_id, rule_version, category, severity, confidence, location, evidence, explanation, limitations, recommendation }`

Do not make these exact field names immutable if implementation research suggests a better schema. Keep the contract explicit and versionable.

**Phase 4 implementation note (2026-12-17):** the actual commands are
`app_info`, `list_projects`, `get_project`, `create_project`,
`delete_project`, `start_scan`, `cancel_scan`, and `get_scan_report`.
`start_scan` takes `project_id` only and re-reads/revalidates the stored root
rather than accepting a frontend-selected root; `get_scan_report` loads the
stored report asynchronously via `spawn_blocking`. Progress/finished events
carry `scan_id`, `project_id`, stage, actual file counts, current relative
path, terminal status, and sanitized summary; there is no running
`findings_count` field. See `docs/20_PHASE4_EVIDENCE.md`.

**Phase 5 slice 1 note (2026-12-18):** `get_dependency_table(scan_id)` derives a
bounded workbook/sheet-level dependency summary from the stored report graph in
`gridloom-core::dependencies` (no new persistence or schema change). The rest
of Phase 5 — exports, graph visualization, preview — is not yet implemented.

## 5. Rust core boundaries

Keep the analysis core in a Tauri-independent library crate or clearly separated module. Core responsibilities:

- bounded directory traversal;
- file fingerprinting;
- supported-format recognition;
- workbook metadata extraction;
- formula parsing and reference extraction;
- graph construction;
- deterministic rule evaluation;
- per-file parse/error reporting;
- report-data construction;
- stable domain errors.

The core must not render UI, know about React components, write directly to arbitrary paths, execute macros, perform HTTP requests, or read user preferences from global mutable state.

Suggested module boundaries:

```text
src-tauri/src/
  main.rs                 # Tauri entry point only
  lib.rs                  # app setup and command registration
  commands/                # IPC commands and boundary validation
  domain/                  # IDs, DTOs, enums, typed errors
  scan/                    # job orchestration, traversal, cancellation
  workbook/                # format adapters, workbook metadata extraction
  formula/                 # parser adapter, supported reference conversion
  graph/                   # graph IDs, edge construction and queries
  findings/                # rule catalog, rules, confidence and evidence
  persistence/             # SQLite connection, migrations, repository layer
  reports/                 # HTML and CSV output model/exporter
  security/                # path validation, resource limits, redaction
  tests/                   # integration tests and fixture helpers
```

Adjust names to fit idiomatic Rust once the project is scaffolded; do not force a module layout if the actual code would become harder to understand.

## 6. Data flow for a scan

1. The user chooses a root folder through the native dialog.
2. Rust canonicalizes the root and validates that it is an accessible directory.
3. Rust creates a scan run and walks the tree using limits and symlink policy.
4. Candidate files are identified by extension and basic type validation.
5. Each file is size-checked and fingerprinted before parsing.
6. The supported workbook adapter extracts workbook structure, formula text transiently, and available VBA metadata without executing it.
7. The formula adapter parses formulas into references. Unrecognized syntax is recorded, not guessed.
8. References are normalized into graph nodes/edges when their semantics are known.
9. Deterministic findings rules evaluate the extracted facts.
10. Minimal project data and findings are persisted to SQLite.
11. UI receives progress and displays actual counts/states.
12. User chooses when and where to export a report. The report records scan time, analyzer/rule version, scope, errors, and limitations.

## 7. Persistence

SQLite is local-only. Use a repository layer and explicit migrations. Avoid storing raw formula strings, entire cell values, or full VBA modules by default. Store file fingerprints and relative paths, while keeping the canonical root path only if needed for rescanning and making that behavior clear to the user.

A crash or cancelled scan must not leave a project marked complete when it is incomplete. Scan status should explicitly represent running, completed, partial, cancelled, and failed.

## 8. Concurrency and cancellation

- Long-running scans execute outside the frontend event loop.
- Use bounded concurrency only after verifying parser behavior and memory limits. Initial implementation may be sequential; correctness comes first.
- Cancellation should stop scheduling new files, allow the active parser operation to finish or safely abort where supported, persist a cancelled status, and preserve already completed per-file results.
- UI must not report a completed percentage if total file discovery is not complete. Use stage labels or indeterminate progress until totals are known.
- Progress events must not emit raw workbook data or VBA source.

**Phase 4 implementation note (2026-12-17):** scans run sequentially on a
detached blocking worker outside the state mutex. Cancellation stops
scheduling and discards the in-memory partial report; the flag is rechecked
under the state mutex before saving, and cancelled/failed runs persist only
status plus a sanitized summary (no per-file rows or report). See D-010 in
`docs/12_DECISIONS_AND_OPEN_QUESTIONS.md` and `docs/20_PHASE4_EVIDENCE.md`.

## 9. Dependency plan

Candidate dependencies, subject to a proof-of-concept:

- `tauri` 2.x and official dialog plugin for desktop shell/file dialogs.
- `calamine` for workbook reading and exposed VBA/formula metadata.
- `formualizer-parse` for formula AST parsing, through an adapter; no evaluation/mutation use.
- `petgraph` for graph algorithms if justified; never serialize internal graph indices as durable IDs.
- `rusqlite` with bundled SQLite if suitable for target platforms.
- `serde`/`serde_json` for typed serialization.
- `sha2` for content fingerprints.
- `thiserror` or idiomatic equivalents for domain errors.
- `zip`/`quick-xml` only if a demonstrated metadata gap requires direct OOXML inspection; avoid duplicate parsers without a need.

Do not add all candidates blindly. Confirm actual API, feature flags, license, maintenance, support, build size, and test behavior before depending on them.

## 10. Target platforms

- Developer workstation and first packaged build: Linux Mint/Ubuntu-based Linux, after prerequisites are checked.
- Required next target for meaningful customer testing: Windows x64, because many Excel/VBA workflows are Windows-centered.
- macOS: later target, once Linux and Windows behavior are stable.

A compile on Linux does not prove that a Windows installer works. Maintain platform-specific CI or documented manual verification as the project matures.
