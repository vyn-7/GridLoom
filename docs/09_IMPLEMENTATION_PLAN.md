# Implementation Plan

**Status: IMPLEMENTATION COMPLETE (Phases 0-6, 2026-12-20).** Phase 7
(commercial validation) is independent of the build by design; its gates are
tracked in `docs/10_MARKET_VALIDATION.md` §11 and are unmet.

## Approach

Implement vertical slices. The first objective is not to create the entire product skeleton; it is to prove that the chosen Rust libraries can safely read the exact metadata the product needs. After that, build the domain model and tests, then persistence and desktop UI.

## Phase 0 — environment and repository preflight

**Status:** complete 2026-12-16. Evidence: `docs/15_PHASE0_PREFLIGHT.md`.

### Tasks

1. Inspect the current repository and do not overwrite an existing project.
2. Record OS, architecture, `rustc`, `cargo`, `node`, package manager, Git, and Tauri system prerequisites.
3. Verify current minimum toolchain versions against official Tauri and frontend build documentation.
4. Avoid global toolchain upgrades without approval. If a user-local toolchain is required, present the exact change before applying it if it may affect unrelated projects.
5. Create a minimal architecture note and record dependency versions/licenses.
6. Establish formatting, lint, and test commands.

### Exit criteria

- Toolchain compatibility known.
- A small Tauri + React/TypeScript skeleton builds on the development machine, or a concrete blocker is documented.
- No business logic or large UI has been added yet.

## Phase 1 — workbook/parser spike

**Status:** complete 2026-12-16 against synthetic fixtures. Evidence:
`docs/15_PHASE0_PREFLIGHT.md`, `docs/16_FORMULA_COVERAGE_MATRIX.md`, and the
tests in `crates/gridloom-core/tests/`. Real-world workbook coverage is still
unverified.

### Tasks

1. Create a small Rust harness or test module using `calamine`.
2. Generate or prepare synthetic `.xlsx` and `.xlsm` fixtures.
3. Verify sheet names/visibility, formula extraction, defined names, VBA presence/modules, and broken VBA references only where the API exposes them.
4. Evaluate `formualizer-parse` for reference AST coverage; do not enable evaluation/mutation.
5. Build a formula coverage matrix from `docs/08_TEST_PLAN.md`.
6. Test malformed input, size limits, and whether the parsing APIs allocate bounded amounts of memory.
7. Record actual limitations and library license/maintenance checks.

### Exit criteria

- The engine can parse the required MVP fixtures and exposes the needed metadata or a clear reason why not.
- Unsupported formula constructs are represented explicitly.
- No macros are run and originals remain unchanged.
- A dependency decision is recorded in `docs/12_DECISIONS_AND_OPEN_QUESTIONS.md`.

**Stop condition:** if the chosen parser cannot reliably expose needed workbook data, do not build the UI around assumed capabilities. Reassess libraries or narrow MVP scope.

## Phase 2 — core domain and scan pipeline

**Status:** complete 2026-12-16 on synthetic fixtures. Evidence:
`docs/18_PHASE2_EVIDENCE.md` and `crates/gridloom-core/tests/scan_pipeline.rs`
(26 tests). No persistence, Tauri IPC, UI, or export work is included.

### Tasks

1. Define domain types for file inventory, workbook metadata, references, graph nodes/edges, findings, scan status, and errors.
2. Implement bounded traversal with symlink/path rules.
3. Implement fingerprinting and per-file parse outcomes.
4. Implement workbook metadata adapter.
5. Implement formula parser adapter and dependency graph construction.
6. Implement only the initial finding rules that have test fixtures.
7. Add deterministic tests and safe error handling.

### Exit criteria

- A command-line/test harness can scan a fixture folder and emit deterministic structured results.
- Mixed valid/invalid folders are handled without aborting the full scan.
- A report can show both findings and coverage gaps.

## Phase 3 — persistence

**Status:** complete 2026-12-16 on Linux against synthetic fixtures. Evidence:
`docs/19_PHASE3_EVIDENCE.md` and `crates/gridloom-core/tests/persistence.rs`
(8 tests).

### Tasks

1. Define SQLite schema and migrations.
2. Implement repository functions with parameterized queries.
3. Persist project, scan run, file metadata, dependencies, findings, parse state, and versions.
4. Add accurate state transitions for running/completed/partial/cancelled/failed.
5. Add project deletion behavior and retention tests.

### Exit criteria

- Restarting the process preserves a project and its scans.
- Cancelled or failed runs are not mislabeled complete.
- Migrations pass from an empty database and previous version.

## Phase 4 — desktop shell and first usable UI

**Status:** implementation complete 2026-12-17 on Linux against synthetic
fixtures, with verification limits documented in `docs/20_PHASE4_EVIDENCE.md`:
`crates/gridloom-core/tests/scan_progress.rs` (4 tests), desktop tests in
`src-tauri/src/lib.rs` (4 tests), a debug Tauri build/launch smoke, and a
scripted browser smoke against a stubbed Tauri bridge. Report export,
dependency views, and finding acknowledgement remain unimplemented (Phase 5+);
the UI shows four actual scan stages instead of six conceptual ones, and
native interactive WebView click-through/frontend unit automation is not yet
set up.

### Tasks

1. Connect the core through narrow typed Tauri commands.
2. Configure least-privilege capabilities and CSP.
3. Add first-launch explanation, project creation, and folder selection.
4. Add scan progress, cancellation, and partial/failure states.
5. Add workbook inventory and findings list/detail.
6. Add accessible tables, filters, and responsive desktop layout.

### Exit criteria

- A user can scan the synthetic fixture directory entirely through the desktop UI.
- No fake progress or placeholder results are shown as real analysis.
- Error states are comprehensible.

## Phase 5 — graph and report export

**Status:** complete 2026-12-20 on Linux against synthetic fixtures.
Slice 1 (workbook/sheet-level dependency table) 2026-12-18; slice 2 (escaped
standalone CSV export with formula-injection defense and
version/scope/limitations manifest, in-app preview) 2026-12-20, with the HTML
report removed the same day per D-008 (no-HTML-artifacts direction); slice 3
(bounded dependency graph overview with the table as the accessible
alternative) 2026-12-20. Evidence in `docs/21_PHASE5_EVIDENCE.md`.

### Tasks

1. Add a workbook/sheet-level dependency table.
2. Add graph visualization with table alternative.
3. Implement an escaped standalone CSV export (HTML output removed 2026-12-20; see D-008).
4. Add report preview and privacy/redaction defaults.
5. Add CSV formula-injection defense.
6. Ensure reports contain version, scope, and limitations.

### Exit criteria

- Exported reports open offline and do not execute workbook-controlled content.
- Sensitive content is excluded by default.
- Report counts match the stored scan.

## Phase 6 — hardening and student demonstration

**Status:** substantially complete 2026-12-20 on Linux. Full test matrix
(116 passed), fixture benchmarks with a determinism check, release-build Linux
verification (CLI + desktop launch smoke), technical design document
(`docs/23_TECHNICAL_DESIGN.md`), and demo script (`docs/24_DEMO_SCRIPT.md`)
done; evidence in `docs/22_PHASE6_EVIDENCE.md`. Cross-compile checks pass for
Windows (x86_64-pc-windows-msvc) and macOS (aarch64-apple-darwin) across all
crates, and for core+app on iOS and Android (desktop shell blocked only by the
desktop-only `rfd` dialogs); all check-only, nothing linked or executed off-
host. Windows/macOS runtime behavior, packaging artifacts, and mobile shells
remain untested/ unbuilt. Phase 7 (commercial validation) remains independent
and unproven.

### Tasks

1. Run the full test matrix and security cases.
2. Run benchmarks on named synthetic fixtures.
3. Test Linux installation and normal use on the development system.
4. Build/test Windows x64 packaging before serious user trials; record any untested target honestly.
5. Complete root README and a technical design document based on the actual code.
6. Prepare a three-minute demo using synthetic files.
7. Maintain AI assistance disclosures in code comments and an AI usage log.

### Exit criteria

- Release checklist passes or all remaining blockers are explicitly stated.
- User-facing docs are sufficient for a fresh install and demo.
- The author can explain the architecture, parser limits, security model, tests, and design trade-offs.

## Phase 7 — commercial validation (parallel, but independent)

Follow `docs/10_MARKET_VALIDATION.md`. Do not turn the CS50x demo into a claim of commercial validation. Conduct user conversations and offer manual sample audits separately from product code.

## Priority order

1. Correct extraction and clear limits.
2. Safe file handling and test coverage.
3. Reliable reports.
4. Local persistence.
5. High-quality desktop UI.
6. Optional complexity such as golden-master workflows.

## Scope protection

Do not start with: accounts, cloud sync, team collaboration, AI summaries, plugin marketplace, auto-repair, formula recalculation, arbitrary format support, complex settings, or a commercial updater. These features create risk without proving the core value.

## Work-item format for the coding agent

For every task, document:

- Goal and user-visible outcome.
- Files/modules expected to change.
- Acceptance criteria.
- Tests to add/run.
- Security/privacy implications.
- Dependencies or open questions.
- Actual outcome and known limitations.

Complete one coherent slice before beginning another.
