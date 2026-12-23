<p align="center">
  <img src="assets/icon.svg" alt="GridLoom" width="96" />
</p>

<h1 align="center">GridLoom</h1>

<p align="center">
  <a href="LICENSE.md"><img alt="license" src="https://img.shields.io/badge/license-MIT-blue.svg"></a>
  <img alt="rust" src="https://img.shields.io/badge/Rust-1.95%2B-orange?logo=rust">
  <img alt="ui" src="https://img.shields.io/badge/UI-egui%200.33-blue">
  <img alt="platform" src="https://img.shields.io/badge/platform-Linux%20%7C%20Windows%20%7C%20macOS-informational">
</p>

<p align="center">
  <strong>An open-source, lightweight, safe desktop IDE for worksheets.</strong><br />
  A local-first alternative to Microsoft Excel and Google Sheets for everyday
  workbook editing, with folder inspection and repair on top.
</p>

<!-- TODO: add a screenshot of the workbook editor (a sheet open in the desktop app) -->

GridLoom began as a CS50x final project and is now a standalone open-source application.

## What it is

GridLoom is a native Rust desktop app for editing spreadsheets on your own
machine. It opens `.xlsx` and `.xlsm` files read-only, edits happen in memory,
and saving writes a new `.xlsx` copy you choose — source files are never
modified. It never executes workbook content and makes no network requests.

## Features

### Workbook editing

- Multiple sheets per workbook: add, rename, duplicate, reorder, hide, and
  delete sheets, with per-sheet tab colors.
- Formula bar with function suggestions for a built-in catalog (SUM, AVERAGE,
  IF, VLOOKUP, INDEX/MATCH, and more). Formulas are stored, not evaluated;
  saved copies carry a recalculate-on-load flag for your own spreadsheet app.
- In-cell editing with full undo/redo.
- Cut, copy, paste, and paste special: values only, formats only, or
  transposed.
- Sort A to Z / Z to A, and Text to Columns on a delimiter.

### Formatting

- Font family and size, bold, italic, underline, strikethrough.
- Fill and text colors, with per-worksheet recent colors.
- Number formats, alignment, merged cells, freeze rows and columns.
- Hidden rows and columns, resizable columns.
- Data validation and conditional formatting.

### Folder tools

- Project library: point GridLoom at a folder of workbooks to scan them for a
  structural inventory, findings, formula dependencies, and coverage notes.
- Repair of damaged workbooks into a validated working copy, one file or a
  whole folder at a time.
- CSV export of findings with an in-app preview.

### Interface

- Find and replace, zoom, gridlines toggle.
- Drag range selection, right-click cell menu, and a full keyboard model
  (Ctrl+Z/Ctrl+Y undo/redo, Ctrl+C/X/V, Ctrl+F find, Ctrl+H replace,
  Ctrl+S save, Ctrl+A, Ctrl+B/I/U).

## Safety

- **Local-first and offline.** No network access, no cloud, no telemetry, no
  update checks.
- **Workbook content is never executed.** No macros, no scripts, no formula
  evaluation. GridLoom parses workbooks statically.
- **Source files are never modified.** Workbooks open read-only; every save
  writes a new copy at a destination you choose.
- The full contract — trust boundaries, parser caps, storage and export
  rules — is in [SECURITY.md](SECURITY.md).

## Build and run

Requirements:

- Rust 1.95 or newer with Cargo (workspace `rust-version` is 1.95).
- Linux: GTK 3 development headers (native file dialogs) and a C compiler
  (the build compiles bundled SQLCipher and OpenSSL).
- Windows and macOS build from the same code, but have not been
  runtime-verified in this workspace yet.

```sh
# Build the workspace
cargo build --release --workspace

# Launch the desktop application
./target/release/gridloom-desktop
```

`gridloom-core` is the default workspace member, so headless tests and checks
need no GUI headers:

```sh
cargo test -p gridloom-core -p gridloom-app
cargo check -p gridloom-desktop
```

Synthetic workbooks for local testing live in `fixtures/`. Regenerate them
byte-identically with:

```sh
python3 tools/generate_fixtures.py
```

## Architecture

| Crate | Responsibility |
|---|---|
| `gridloom-core` | Workbook parsing, editing engine, domain model, persistence, exports. No UI dependencies. |
| `gridloom-app` | Toolkit-agnostic application layer: validated actions, scan workers, events, and state. |
| `gridloom-desktop` | Native eframe/egui desktop shell. |

Dependencies point downward only: `gridloom-desktop` depends on
`gridloom-app` and `gridloom-core`; `gridloom-app` depends on
`gridloom-core`. The core and application layers are testable without a GUI.

## Data locations

GridLoom stores a SQLCipher-encrypted database and key file in the platform
application-data directory. Project deletion removes stored scan data without
touching source workbooks. Details in [SECURITY.md](SECURITY.md).

## Documentation

| Document | Purpose |
|---|---|
| [SECURITY.md](SECURITY.md) | Security and privacy rules: invariants, trust boundaries, parser caps, export rules. |
| [LICENSE.md](LICENSE.md) | MIT license. |

## Roadmap

Near-term extras, not yet implemented:

- Charts
- CSV import (CSV is export-only today)
- Pivot summary

## License

GridLoom is MIT-licensed. See [LICENSE.md](LICENSE.md).
