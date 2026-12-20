<p align="center">
  <img src="assets/icon.svg" alt="GridLoom" width="96" />
</p>

<h1 align="center">GridLoom</h1>

<p align="center">
  <strong>Know what is in your legacy Excel workbooks — before you rely on them.</strong><br />
  A local-first desktop application that statically inventories supported Excel
  workbooks, maps their dependencies, and produces an evidence-based rescue report.
</p>

---

## Why GridLoom exists

Handing over, auditing, or migrating a folder of legacy workbooks is guesswork:
which files are broken? Which formulas reach into other files? Which sheets are
hidden? Which files could not be inspected at all?

Spreadsheet "repair" tools answer a different question — *how do I recover this
one corrupted file?* — by silently dropping what they cannot salvage, and often
by uploading your data. GridLoom answers the question that comes **before** any
repair:

- What is actually in this folder of workbooks?
- What do the formulas depend on, and what is unresolved or external?
- What could the scanner **not** inspect — and exactly why?

It never executes workbook code, never modifies the original files, and never
sends data anywhere.

## Capabilities

- **Bounded, read-only scanning** of `.xlsx` / `.xlsm` folders with per-file
  failure isolation, resource limits, and honest `partial` status on any limit hit.
- **Workbook inventory**: sheets and visibility, formula counts, defined-name
  names, VBA module names, sizes, SHA-256 fingerprints.
- **Static formula dependency mapping** (parse-only, no evaluation) with a
  deterministic graph, defined names resolved through their definitions, and
  explicit `resolved` / `ambiguous` / `unresolved` classification.
- **Evidence-based findings** with rule IDs and versions, plain-language
  explanations, limitations, and recommendations — including `FILE.PARSE_FAILED`
  (High) for unreadable files and `LINK.TARGET_MISSING` when a linked workbook
  is absent from the scanned folder.
- **Dependency views**: an aggregated sheet-level table plus a bounded graph
  overview; the table remains the complete, accessible alternative.
- **CSV export** with an in-app preview, a version/scope manifest, RFC 4180
  quoting, and spreadsheet formula-injection defusal.
- **Encrypted local storage**: SQLCipher at rest, with an honest threat-model
  statement in the app (protects against casual copying, not a compromised account).
- **Desktop-native UI** (Rust + Slint): restrained, information-dense, with
  keyboard focus support, real progress, safe cancellation, and genuine
  empty / partial / failure states.

## What GridLoom deliberately does not do

- No macro or formula execution — nothing in a workbook ever runs.
- No file modification — originals are opened read-only and hash-verified.
- No network access — no telemetry, uploads, or remote fetching.
- No certainty claims — **a missing finding is not proof of safety.** Every
  view and export states what was and was not inspected.

## Quick start

Requires Rust 1.85+ (built and verified with 1.100 on Linux).

```sh
git clone https://github.com/vyn-7/GridLoom.git
cd GridLoom
cargo build --release --workspace

# the desktop application
./target/release/gridloom-desktop

# or the headless scanner (deterministic JSON report on stdout)
./target/release/gridloom-scan ./your-workbook-folder

# benchmark harness over a folder (includes a built-in determinism check)
./target/release/gridloom-bench ./your-workbook-folder
```

Try it immediately on the synthetic fixture set:

```sh
./target/release/gridloom-scan fixtures
```

Regenerate the fixtures byte-identically with `python3 tools/generate_fixtures.py`.

## Quality and verification

- **124 automated tests** across the workspace: archive-bomb and traversal
  guards, privacy-scoping checks, schema/migration tests, determinism checks,
  export injection-defusal tests, app lifecycle tests.
- `cargo clippy --workspace --all-targets -- -D warnings` and `cargo fmt` clean.
- Release benchmarks on the fixture set: ~4–6 ms per scan, with results
  verified identical across iterations (timings are machine-specific — see
  [docs/22](docs/22_PHASE6_EVIDENCE.md) §2).
- Cross-compile checks pass for Windows (`x86_64-pc-windows-msvc`) and macOS
  (`aarch64-apple-darwin`) across all crates, and for the core/application
  layers on iOS and Android. Runtime behavior on those platforms is honestly
  recorded as untested ([details](docs/22_PHASE6_EVIDENCE.md) §4).

## Architecture

Three-crate layering, strict dependency direction downward:

| Crate | Role |
|---|---|
| `gridloom-core` | analysis engine, privacy-scoped domain model, SQLite persistence, exports — zero UI dependencies |
| `gridloom-app` | toolkit-agnostic application layer: actions, state, scan workers, events |
| `gridloom-desktop` | native Slint desktop shell |

This keeps everything below the UI testable headlessly and leaves the
application layer ready for a future mobile shell (core + app already
cross-compile for iOS/Android).

## Documentation

| Document | Contents |
|---|---|
| [Technical design](docs/23_TECHNICAL_DESIGN.md) | the system as actually implemented |
| [Security & privacy](docs/04_SECURITY_AND_PRIVACY.md) | threat boundaries, privacy model, acceptance checklist |
| [Phase evidence](docs/22_PHASE6_EVIDENCE.md) | test matrix, benchmarks, cross-platform record |
| [Release notes](RELEASE_NOTES.md) | version 0.1.0 capabilities, limitations, known issues |
| [Demo script](docs/24_DEMO_SCRIPT.md) | three-minute guided walkthrough |
| [Decisions & open questions](docs/12_DECISIONS_AND_OPEN_QUESTIONS.md) | recorded product/engineering decisions |
| [Implementation plan](docs/09_IMPLEMENTATION_PLAN.md) | phase-by-phase plan and status |
| [AI usage log](docs/17_AI_USAGE_LOG.md) | CS50x AI-assistance disclosure |

## License and status

Built as a CS50x final project; the full operating contract for contributors
and agents lives in [AGENTS.md](AGENTS.md). The commercial opportunity remains
**provisional** by the project's own honesty rules: demand has not been
validated (see [docs/10](docs/10_MARKET_VALIDATION.md) §11 for the current
gate status). Code and documentation in this repository are provided for
educational review.
