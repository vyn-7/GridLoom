# GridLoom

**Project status:** IMPLEMENTATION COMPLETE (2026-12-20). Phases 0-6 of
`docs/09_IMPLEMENTATION_PLAN.md` are implemented and verified on Linux against
synthetic fixtures: environment/build shell, parser spike, core scan pipeline,
SQLite persistence, the native Slint desktop shell, the dependency table +
CSV export + graph overview, and hardening (116 tests, clippy/fmt clean,
fixture benchmarks with a determinism check). Verification limits and honest
untested items (Windows/macOS/Android/iOS runtime, packaging, native UI
end-to-end automation) are recorded in
[`docs/22_PHASE6_EVIDENCE.md`](docs/22_PHASE6_EVIDENCE.md). Deferred by
decision: finding acknowledgement (optional P1 in `docs/07`), a mobile shell
(core+app cross-compile for iOS/Android; shell pending), and commercial
validation (Phase 7 gates unmet, `docs/10` §11). See
[`docs/20_PHASE4_EVIDENCE.md`](docs/20_PHASE4_EVIDENCE.md) for Phase 4
results, [`docs/21_PHASE5_EVIDENCE.md`](docs/21_PHASE5_EVIDENCE.md) for Phase 5
slice 1 results, [`docs/19_PHASE3_EVIDENCE.md`](docs/19_PHASE3_EVIDENCE.md) for
Phase 3 results, [`docs/18_PHASE2_EVIDENCE.md`](docs/18_PHASE2_EVIDENCE.md) for
Phase 2 results, and [`docs/15_PHASE0_PREFLIGHT.md`](docs/15_PHASE0_PREFLIGHT.md)
for environment details and earlier limitations.
**Product type:** local-first desktop application.
**Primary users:** people responsible for important, poorly documented Excel workbooks.
**Working principle:** inspect the workbook, expose evidence, preserve the original, and clearly state what could not be inspected.

## What it is

GridLoom is intended to help a user understand a folder of legacy Excel workbooks before attempting a repair, handoff, audit, or migration. It inventories workbook structure, extracts supported formula and VBA metadata without executing macros, maps detectable dependencies, identifies review candidates, and exports a portable rescue report.

The app is not an Excel replacement, a calculation engine, a macro sandbox, a repair tool, a compliance certification, or an AI chatbot. It will not promise that a workbook is correct or safe merely because no findings were reported. Static analysis has blind spots; those blind spots must be visible in the product.

## Product constraints

- Local-first: scans and project data remain on the user's machine by default.
- No account, cloud backend, telemetry, model API, paid API, or hosted service is required by the MVP.
- Read-only: the scanner must never modify source workbooks.
- Non-executing: never execute workbook VBA, formulas, scripts, embedded objects, add-ins, or external connections.
- Evidence-led: every finding needs a location, explanation, rule identifier, and explicit limitations.
- Buildable in stages: prove parser behavior in a small test harness before building a large UI.
- CS50x-compatible: the final project must be understandable and explainable by the student; AI use must be disclosed in code comments where substantial generated code is used.

## Intended stack

- Desktop shell and native command layer: Slint 1.19.1 + Rust (native desktop)
- UI: Slint (.slint files in crates/gridloom-desktop/ui/), CSS variables and a restrained component system.
- Workbook reading: `calamine`, subject to a format/API spike.
- Formula syntax analysis: evaluate `formualizer-parse` behind an adapter; do not use its evaluation or mutation features.
- Dependency graph: `petgraph` only if it provides clear value; otherwise use a small, tested internal graph model.
- Local database: SQLite through `rusqlite` with a bundled SQLite build if confirmed suitable.
- Report export: generated CSV with an in-app preview, with explicit privacy controls.

Exact crate/npm versions are intentionally not frozen in prose. The implementation agent must verify current releases, licenses, minimum toolchain requirements, and platform support at implementation time, then commit lockfiles.

## Read these files before coding

1. [`BUILD_BRIEF.md`](BUILD_BRIEF.md) — exact scope and expected outputs for the first agent task.
2. [`AGENTS.md`](AGENTS.md) — operating contract for coding agents.
3. [`docs/00_PROJECT_BRIEF.md`](docs/00_PROJECT_BRIEF.md) — central summary and hard constraints.
4. [`docs/01_PRODUCT_SPEC.md`](docs/01_PRODUCT_SPEC.md) — user problem, requirements, acceptance criteria, and exclusions.
5. [`docs/02_ARCHITECTURE.md`](docs/02_ARCHITECTURE.md) — system boundaries and proposed repository layout.
6. [`docs/03_ANALYSIS_ENGINE.md`](docs/03_ANALYSIS_ENGINE.md) — supported workbook analysis and findings semantics.
7. [`docs/04_SECURITY_AND_PRIVACY.md`](docs/04_SECURITY_AND_PRIVACY.md) and [`docs/05_THREAT_MODEL.md`](docs/05_THREAT_MODEL.md) — mandatory security model.
8. [`docs/06_UI_UX_SPEC.md`](docs/06_UI_UX_SPEC.md) — screen architecture and design direction.
9. [`docs/07_DATA_MODEL.md`](docs/07_DATA_MODEL.md) — persistence rules and schema proposal.
10. [`docs/08_TEST_PLAN.md`](docs/08_TEST_PLAN.md) — test and verification requirements.
11. [`docs/09_IMPLEMENTATION_PLAN.md`](docs/09_IMPLEMENTATION_PLAN.md) — phases and definition of done.
12. [`docs/10_MARKET_VALIDATION.md`](docs/10_MARKET_VALIDATION.md) — commercial evidence gates; demand is not yet proven.
13. [`docs/11_CS50X_SUBMISSION.md`](docs/11_CS50X_SUBMISSION.md) — academic deliverables and disclosure.
14. [`docs/12_DECISIONS_AND_OPEN_QUESTIONS.md`](docs/12_DECISIONS_AND_OPEN_QUESTIONS.md) — settled choices and issues requiring experiments.
15. [`docs/13_DEPENDENCY_AND_RESEARCH_NOTES.md`](docs/13_DEPENDENCY_AND_RESEARCH_NOTES.md) — sources and dependency verification policy.
16. [`docs/14_RELEASE_CHECKLIST.md`](docs/14_RELEASE_CHECKLIST.md) — packaging and release gates.

Implementation evidence:

- [`docs/15_PHASE0_PREFLIGHT.md`](docs/15_PHASE0_PREFLIGHT.md) — environment, versions, native build results, commands run.
- [`docs/16_FORMULA_COVERAGE_MATRIX.md`](docs/16_FORMULA_COVERAGE_MATRIX.md) — tested formula coverage and limits.
- [`docs/18_PHASE2_EVIDENCE.md`](docs/18_PHASE2_EVIDENCE.md) — scan pipeline, limits, graph/finding policy, fixture results, and commands.
- [`docs/19_PHASE3_EVIDENCE.md`](docs/19_PHASE3_EVIDENCE.md) — Phase 3 SQLite persistence: schema, migrations, repository API, state transitions, report round-trip, and commands.
- [`docs/20_PHASE4_EVIDENCE.md`](docs/20_PHASE4_EVIDENCE.md) — Phase 4 desktop shell/UI: typed IPC, narrow capability/CSP, progress/cancellation, screens, verification, and deviations.
- [`docs/21_PHASE5_EVIDENCE.md`](docs/21_PHASE5_EVIDENCE.md) — Phase 5 slice 1 workbook/sheet dependency table: core summarizer, IPC command, Dependencies screen, verification, and remaining work.
- [`docs/22_PHASE6_EVIDENCE.md`](docs/22_PHASE6_EVIDENCE.md) — Phase 6: full test matrix, fixture benchmarks with determinism check, Linux release verification, honest packaging record.
- [`docs/23_TECHNICAL_DESIGN.md`](docs/23_TECHNICAL_DESIGN.md) — technical design document written from the actual code (crate layering, pipeline flow, privacy model, limitations).
- [`docs/24_DEMO_SCRIPT.md`](docs/24_DEMO_SCRIPT.md) — three-minute demo script using synthetic fixtures only.
- [`docs/17_AI_USAGE_LOG.md`](docs/17_AI_USAGE_LOG.md) — AI assistance disclosure.

## MVP boundary

The MVP should scan `.xlsx` and `.xlsm` files from a user-selected folder, produce a workbook inventory, extract supported workbook/sheet/formula/VBA metadata, build a graph from references that can be parsed with known semantics, show findings with limitations, and export CSV reports. Unsupported or ambiguous cases must be counted and disclosed.

The initial scope does **not** include automatic workbook repair, macro execution, actual Excel recalculation, arbitrary database/Power Query introspection, cloud sync, accounts, payments, remote telemetry, or AI-generated assessments.

## Current repository state (2026-12-18)

The Phase 2 scan pipeline and CLI harness, Phase 3 SQLite persistence layer,
Phase 4 desktop shell/first UI, and Phase 5 slice 1 dependency table exist.
Through the desktop UI a user can create a project with a native folder picker,
start/cancel scans with actual stage/count progress, inspect workbook inventory,
findings, and workbook/sheet-level dependencies derived from the stored graph,
and delete stored project data. Report export, graph visualization, and finding
acknowledgement are not built yet.

```text
Cargo.toml                  Rust workspace (committed Cargo.lock)
crates/gridloom-core/           Tauri-independent analysis core
  src/limits.rs             explicit scan and per-workbook limits
  src/archive.rs            ZIP preflight and capped VBA entry check
  src/fingerprint.rs        streaming SHA-256 with byte cap
  src/traverse.rs           bounded sorted discovery, symlink/root guards,
                            cancellation probe
  src/workbook.rs           read-only calamine 0.40 adapter
  src/formula.rs            formualizer-parse 4.4.1 adapter (parse only)
  src/graph.rs              deterministic dependency graph model + node-ID parsing
  src/dependencies.rs       bounded workbook/sheet dependency summary
  src/findings.rs           versioned initial finding rules
  src/domain.rs             serializable report DTOs (privacy-scoped)
  src/scan.rs               folder scan pipeline, progress/cancellation, totals
  src/persistence.rs        SQLite migrations and repository (projects, runs, reports)
  src/bin/gridloom-scan.rs      CLI harness emitting deterministic JSON
  tests/                    20 unit, 2 dependency, 8 persistence, 26 formula,
                            16 extraction, 26 scan-pipeline, 4 scan-progress tests
fixtures/                   synthetic .xlsx/.xlsm test data + NOTICE
tools/generate_fixtures.py  reproducible fixture generator
src-tauri/                  Tauri 2 shell: 9 typed IPC commands, background
                            scans, narrow capability/CSP, dialog plugin + 5 tests
src/                        React/TypeScript UI: projects, overview, workbooks,
                            findings, dependencies, progress, settings/privacy
```

The Phase 2 pipeline scans a folder read-only, skips symlinks, enforces
traversal/archive/formula/VBA limits, fingerprints files, extracts workbook
metadata, builds a bounded graph with explicit ambiguous/unresolved edges,
emits findings and coverage gaps, and marks scans partial when work was skipped
or a file was incomplete. Report JSON excludes raw formula text, defined-name
definitions, VBA source, cell values, and absolute paths. Known residual risks
(notably ZIP central-directory parse memory) are listed in
`docs/18_PHASE2_EVIDENCE.md`.

Development commands:

```sh
export PATH="$HOME/.cargo/bin:$PATH"   # user-local rustup this machine
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace                 # 107 tests: 102 core + 5 desktop
cargo test                             # default member: gridloom-core (102 tests)
cargo run -q -p gridloom-core --bin gridloom-scan -- fixtures
cargo check -p gridloom-desktop            # native shell
python3 tools/generate_fixtures.py     # regenerate synthetic fixtures (byte-identical)
npm install
npm run check                          # TypeScript type-check
npm run build                          # TypeScript + Vite frontend build
# npm run tauri build -- --debug  (removed; desktop built with `cargo run -p gridloom-desktop`)
```

On this development machine, use Node 26.12.1 from the user-local toolchain
(`export PATH="$HOME/.hermes/tools/node-26.12.1-linux-x64/bin:$PATH"`); Vite 8
requires Node ≥ 20.12 and the system Node 18 is too old.

Desktop shell verified: `cargo check --workspace --all-targets` and `npm run
tauri build -- --debug` pass after installing the documented Tauri
prerequisites. The debug binary builds four Linux bundles under
`target/debug/bundle/` (ignored by git) and launches with an empty
`~/.local/share/com.gridloom.desktop/` database. The Phase 4 UI flow was
exercised in a scripted browser smoke test against a stubbed Tauri bridge,
not native interactive click-through; see `docs/20_PHASE4_EVIDENCE.md` and
`docs/21_PHASE5_EVIDENCE.md`. The desktop capability grants only event
listen/unlisten and the native folder-open dialog; no filesystem, shell, HTTP,
or event-emit permissions are enabled. The Phase 5 slice 1 dependency table is
derived on demand from the stored graph; no schema migration or new capability
was added.

## Development status and toolchain

Before creating or updating project scaffolding, inspect the actual environment. Record Rust, Cargo, Node, package-manager, Tauri system-dependency, and target-platform versions. Do not assume the current machine meets the latest framework prerequisites; do not globally alter the user's system toolchain without explicit approval. See `AGENTS.md` and `docs/09_IMPLEMENTATION_PLAN.md`.

## Official source starting points

- CS50x Final Project: <https://cs50.harvard.edu/x/project/>
- Slint docs: <https://docs.slint.dev/>
- Calamine: <https://docs.rs/calamine/latest/calamine/>
- Formualizer repository: <https://github.com/McBorisson/Excel-formualizer>
- Petgraph: <https://docs.rs/petgraph/latest/petgraph/>
- Rusqlite: <https://docs.rs/rusqlite/latest/rusqlite/>

These are research entry points, not a claim that every listed dependency has already passed a proof-of-concept.
