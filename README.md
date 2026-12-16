# Legacy Workbook Rescue Kit

**Project status:** Phase 0 environment/build shell, Phase 1 parser spike, and
Phase 2 core domain + bounded scan pipeline are complete and verified on Linux
against synthetic fixtures. SQLite persistence, Tauri scan commands, product
screens, and report export are **not** built yet. See
[`docs/18_PHASE2_EVIDENCE.md`](docs/18_PHASE2_EVIDENCE.md) for Phase 2 results
and [`docs/15_PHASE0_PREFLIGHT.md`](docs/15_PHASE0_PREFLIGHT.md) for
environment details and earlier limitations.
**Product type:** local-first desktop application.
**Primary users:** people responsible for important, poorly documented Excel workbooks.
**Working principle:** inspect the workbook, expose evidence, preserve the original, and clearly state what could not be inspected.

## What it is

Legacy Workbook Rescue Kit (LWRK) is intended to help a user understand a folder of legacy Excel workbooks before attempting a repair, handoff, audit, or migration. It inventories workbook structure, extracts supported formula and VBA metadata without executing macros, maps detectable dependencies, identifies review candidates, and exports a portable rescue report.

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

- Desktop shell and native command layer: Tauri 2 + Rust.
- UI: React + TypeScript + Vite; CSS variables and a restrained component system.
- Workbook reading: `calamine`, subject to a format/API spike.
- Formula syntax analysis: evaluate `formualizer-parse` behind an adapter; do not use its evaluation or mutation features.
- Dependency graph: `petgraph` only if it provides clear value; otherwise use a small, tested internal graph model.
- Local database: SQLite through `rusqlite` with a bundled SQLite build if confirmed suitable.
- Report export: generated HTML and CSV, with explicit privacy controls.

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
- [`docs/17_AI_USAGE_LOG.md`](docs/17_AI_USAGE_LOG.md) — AI assistance disclosure.

## MVP boundary

The MVP should scan `.xlsx` and `.xlsm` files from a user-selected folder, produce a workbook inventory, extract supported workbook/sheet/formula/VBA metadata, build a graph from references that can be parsed with known semantics, show findings with limitations, and export HTML/CSV reports. Unsupported or ambiguous cases must be counted and disclosed.

The initial scope does **not** include automatic workbook repair, macro execution, actual Excel recalculation, arbitrary database/Power Query introspection, cloud sync, accounts, payments, remote telemetry, or AI-generated assessments.

## Current repository state (2026-12-16)

Phase 2's Rust core scan pipeline and CLI harness exist. There is no SQLite
schema, Tauri scan IPC, report export, or product UI yet.

```text
Cargo.toml                  Rust workspace (committed Cargo.lock)
crates/lwrk-core/           Tauri-independent analysis core
  src/limits.rs             explicit scan and per-workbook limits
  src/archive.rs            ZIP preflight and capped VBA entry check
  src/fingerprint.rs        streaming SHA-256 with byte cap
  src/traverse.rs           bounded sorted discovery, symlink/root guards
  src/workbook.rs           read-only calamine 0.40 adapter
  src/formula.rs            formualizer-parse 4.4.1 adapter (parse only)
  src/graph.rs              deterministic dependency graph model
  src/findings.rs           versioned initial finding rules
  src/domain.rs             serializable report DTOs (privacy-scoped)
  src/scan.rs               folder scan pipeline, coverage, totals
  src/bin/lwrk-scan.rs      CLI harness emitting deterministic JSON
  tests/                    26 formula, 16 extraction, 26 scan-pipeline tests
fixtures/                   synthetic .xlsx/.xlsm test data + NOTICE
tools/generate_fixtures.py  reproducible fixture generator
src-tauri/                  minimal Tauri 2 shell (builds; one IPC command)
src/                        minimal React/Vite skeleton (builds)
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
cargo clippy --all-targets -- -D warnings
cargo test                             # default member: lwrk-core (82 tests)
cargo run -q -p lwrk-core --bin lwrk-scan -- fixtures
cargo check -p lwrk-desktop            # native shell
python3 tools/generate_fixtures.py     # regenerate synthetic fixtures (byte-identical)
npm install
npm run build                          # TypeScript + Vite frontend build
npm run tauri build -- --debug         # desktop binary + Linux bundles
```

Desktop shell verified: `cargo check -p lwrk-desktop` and `npm run tauri build
-- --debug` pass after installing the documented Tauri prerequisites. The debug
binary launches, renders the status page, and reaches the `app_info` IPC
command. Bundles are written under `target/debug/bundle/` (ignored by git).

## Development status and toolchain

Before creating or updating project scaffolding, inspect the actual environment. Record Rust, Cargo, Node, package-manager, Tauri system-dependency, and target-platform versions. Do not assume the current machine meets the latest framework prerequisites; do not globally alter the user's system toolchain without explicit approval. See `AGENTS.md` and `docs/09_IMPLEMENTATION_PLAN.md`.

## Official source starting points

- CS50x Final Project: <https://cs50.harvard.edu/x/project/>
- Tauri architecture: <https://v2.tauri.app/concept/architecture/>
- Tauri security: <https://v2.tauri.app/security/>
- Tauri capabilities: <https://v2.tauri.app/security/capabilities/>
- Tauri desktop prerequisites: <https://v2.tauri.app/start/prerequisites/>
- Calamine: <https://docs.rs/calamine/latest/calamine/>
- Formualizer repository: <https://github.com/McBorisson/Excel-formualizer>
- Petgraph: <https://docs.rs/petgraph/latest/petgraph/>
- Rusqlite: <https://docs.rs/rusqlite/latest/rusqlite/>

These are research entry points, not a claim that every listed dependency has already passed a proof-of-concept.
