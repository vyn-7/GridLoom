<p align="center">
  <img src="assets/icon.svg" alt="GridLoom" width="96" />
</p>

<h1 align="center">GridLoom</h1>

<p align="center">
  <img alt="platform" src="https://img.shields.io/badge/platform-Linux%20%7C%20Windows%20%7C%20macOS-informational">
  <img alt="tests" src="https://img.shields.io/badge/tests-136%20passing-success">
  <img alt="rust" src="https://img.shields.io/badge/Rust-1.100-orange?logo=rust">
  <img alt="ui" src="https://img.shields.io/badge/UI-egui%200.33-blue">
  <img alt="license" src="https://img.shields.io/badge/license-proprietary-red">
  <img alt="status" src="https://img.shields.io/badge/status-CS50x%20final%20project-8a63d2">
</p>

<p align="center">
  <strong>Static workbook inspection for folders of Excel files.</strong><br />
  A closed-source desktop application that inventories supported workbooks,
  maps formula dependencies, and produces an evidence-backed rescue report
  without running or changing anything inside the files.
</p>

## Download

- **Desktop (Linux, Windows, macOS):** [Coming soon]
- **Mobile (Android, iOS):** responsive touch layout ships in the shell (drawer library, 40px targets, stacked headers, compact tables and editor); signed native packages await the Android NDK / Xcode toolchains.

## What it does

GridLoom answers the questions that come before repairing or migrating a
workbook folder:

- What files are present, and which ones could not be parsed?
- Which sheets, formulas, defined names, external references, and VBA modules
  are present?
- What do formulas depend on, and which references are resolved, ambiguous, or
  unresolved?
- What could the scanner not inspect, and why?

Then work on them: a live copy-only editor, package repair for damaged
files, and "Open with default app" to hand a file to your own spreadsheet
application (Excel, LibreOffice - whatever the OS default is; Google Sheets
works through an export you upload yourself, the app stays offline).

It never executes workbook content, never modifies source workbooks, and makes
no network requests.

## Product boundaries

- **Read-only analysis.** `.xlsx` and `.xlsm` files are opened read-only and
  fingerprinted with SHA-256 before and after inspection.
- **No execution.** VBA, macros, formulas, external connections, and linked
  workbooks are never run, evaluated, or opened.
- **No network access.** No telemetry, update checks, cloud sync, remote
  models, or URL fetching from the scanning engine or UI.
- **No unsupported certainty.** A missing finding is not proof of safety.
  Reports separate outcomes, evidence, confidence, limitations, and coverage
  gaps.
- **No raw-value harvesting by default.** Cell values, raw formula text,
  defined-name definitions, and VBA source are not stored or displayed.
- **No automatic overwrite.** CSV exports are previewed, written only to a
  chosen destination, and require in-app confirmation before replacing an
  existing file.

The full security contract is in [SECURITY.md](SECURITY.md). The visual and
interaction contract is in [DESIGN.md](DESIGN.md). The feature roadmap is in
[PROJECTPLAN.md](PROJECTPLAN.md).

## Capabilities

- **Bounded scanning** of `.xlsx` / `.xlsm` folders with sorted traversal,
  archive preflight caps, per-file failure isolation, and honest `partial`
  status when a limit is reached.
- **Workbook inventory** with sheet visibility, formula counts, formula
  coverage, defined-name and module names, sizes, and fingerprints.
- **Static formula dependency mapping** with a deterministic bounded graph and
  explicit `resolved` / `ambiguous` / `unresolved` classification.
- **Evidence-backed findings** with plain-language explanations shown with the
  workbook they belong to, severity, and cell location.
- **Live copy-only editor** shaped like Excel's: ribbon (clipboard, font,
  fills, alignment, number formats, AutoSum, fill, sort, find & replace,
  rows/columns, sheets, functions, freeze panes, zoom), Name Box, full
  keyboard model, undo/redo, and formatting that persists into saved
  copies (fonts, fills, borders, number formats, widths, merges, freeze
  panes). Formulas are never evaluated by GridLoom; your spreadsheet app
  recalculates copies on open. Saves new copies, never the source.
- **Repair by rebuild** for damaged packages into a validated working copy,
  one file or a whole folder at a time.
- **CSV findings export** with an in-app preview, manifest, RFC 4180 quoting,
  and spreadsheet formula-injection defusal.
- **Local encrypted storage.** The SQLCipher database and key file are stored
  in the platform application-data directory. The key file sits beside the
  database, so this protects against casual copying rather than a compromised
  user account.
- **Native desktop UI** built with Rust and eframe/egui, including keyboard
  focus, accessible controls, a first-run panel with on-demand help, live scan progress, safe
  cancellation, path and severity filters, and explicit empty, partial,
  failure, and unsupported states.

## Architecture

| Crate | Responsibility |
|---|---|
| `gridloom-core` | Analysis engine, privacy-scoped domain model, persistence, exports. No UI dependencies. |
| `gridloom-app` | Toolkit-agnostic application layer: validated actions, scan workers, events, and state. |
| `gridloom-desktop` | Native eframe/egui desktop shell and presenter. |

Dependencies point downward only: `gridloom-desktop` depends on
`gridloom-app` and `gridloom-core`; `gridloom-app` depends on `gridloom-core`.
The core and application layers are testable without a GUI.

## Build and run

Requirements:

- Rust 1.95 or newer with Cargo (verified on Linux with Rust 1.100.1).
- Linux desktop builds need the GTK 3 development headers and a C compiler for
  the bundled SQLCipher/OpenSSL build.
- Desktop runtime support is verified on Linux only. Windows and macOS use
  the same shell but are not verified at runtime in this workspace. The
  responsive compact shell (below 760px: drawer library, touch targets,
  stacked headers, compact tables/editor) is implemented and exercised by
  resizing the desktop window; native Android/iOS packages are not built
  yet because this environment has no Android NDK or Xcode toolchain
  (verified: `aarch64-linux-android-clang` and `xcrun` are absent, and
  `rfd` file dialogs are cfg-gated out on those targets until the system
  picker is wired during packaging).

```sh
# Build the workspace (core, app layer, desktop shell, and CLI tools)
cargo build --release --workspace

# Launch the desktop application
./target/release/gridloom-desktop

# Headless deterministic JSON report
./target/release/gridloom-scan fixtures

# Benchmark harness over a folder (includes a determinism check)
./target/release/gridloom-bench fixtures
```

The crate workspace keeps `gridloom-core` as its default member so headless
tests do not require GUI headers. Target the shell explicitly when needed:

```sh
cargo check -p gridloom-desktop
cargo test -p gridloom-core -p gridloom-app
```

Synthetic workbooks for local testing live in `fixtures/`. Regenerate them
byte-identically with:

```sh
python3 tools/generate_fixtures.py
```

## Data locations

GridLoom stores its SQLCipher-encrypted database and `db.key` in the platform
application-data directory for the `GridLoom` application identifier. The
Settings and privacy page shows the exact database path and size on the
current machine. Deleting a project removes its stored runs, reports, findings,
and saved root path; it never deletes or changes source workbooks.

## Documentation

| Document | Purpose |
|---|---|
| [DESIGN.md](DESIGN.md) | Visual identity, layout rules, component contracts, motion, and accessibility for the desktop app. |
| [SECURITY.md](SECURITY.md) | Product invariants, trust boundaries, parser caps, storage rules, export rules, and review requirements. |
| [AI_USAGE.md](AI_USAGE.md) | Disclosure of AI assistance and the checks performed during development. |
| [LICENSE.md](LICENSE.md) | Proprietary license terms for this private project. |

## Status and limitations

- Verified runtime platform: Linux (`x86_64-unknown-linux-gnu`).
- Supported workbook formats: `.xlsx` and `.xlsm`. Other spreadsheet formats
  are inventoried as unsupported and are not parsed.
- The dependency graph is bounded by scan limits; truncation is surfaced in the
  UI totals, and the table view is the complete alternative within the stored
  row cap.
- Mobile shells for Android and iOS: the responsive layout and touch model
  are done in the shared egui shell; native packaging (library target,
  activity/manifest, system file picker, on-device runs) is the remaining
  step and needs the NDK/Xcode toolchains. See PROJECTPLAN.md.
- egui animations do not currently gate on the OS reduced-motion preference in
  this build; animations are short and state-driven, and the indeterminate scan
  indicator only runs while a scan is active.
