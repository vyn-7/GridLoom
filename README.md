<p align="center">
  <img src="assets/icon.svg" alt="GridLoom" width="96" />
</p>

<h1 align="center">GridLoom</h1>

<p align="center">
  <a href="LICENSE.md"><img alt="license" src="https://img.shields.io/badge/license-MIT-blue.svg"></a>
  <img alt="rust" src="https://img.shields.io/badge/Rust-1.95%2B-orange?logo=rust">
  <img alt="ui" src="https://img.shields.io/badge/UI-egui%200.33-blue">
  <img alt="Build checked on Linux" src="https://img.shields.io/badge/build%20checked-Linux-informational">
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
modified. It never runs macros or scripts and makes no network requests.
Formulas are evaluated live by a sandboxed in-app evaluator (see below),
never as code and never touching the filesystem or network.

The editor currently covers **A1:BL500** on each sheet. A saved copy of a
larger workbook can omit cells outside that range. Keep the original for
macros, drawings and other features that the copy writer does not preserve.

## Features

### Workbook editing

- Multiple sheets per workbook: add, rename, duplicate, reorder, hide, and
  delete sheets, with per-sheet tab colors.
- Formula bar with function suggestions for a built-in catalog (SUM, AVERAGE,
  IF, VLOOKUP, INDEX/MATCH, and more). The grid previews a bounded subset of
  formulas live, including text and logical results: arithmetic and
  comparisons, concatenation with `&`, SUM/AVERAGE/MIN/MAX/COUNT,
  IF/IFERROR/AND/OR/NOT, INDEX/MATCH/VLOOKUP over bounded ranges, text
  functions (LEN, LEFT, RIGHT, MID, CONCAT), math helpers (ROUND, ABS),
  date serials (TODAY, NOW, UTC), criteria functions (COUNTIF, SUMIF,
  AVERAGEIF, COUNTA), and references to other sheets in the same
  workbook. Cycles and errors show
  as `#CYCLE!`, `#DIV/0!`, `#VALUE!`, or `#N/A!`. The function library
  grows toward full Excel coverage function by function; anything not
  yet implemented (array formulas, TEXT number-format codes) keeps
  showing the file's cached result until its function lands. Saved copies
  keep formulas unchanged and carry a recalculate-on-load flag.
- Type to replace a selected cell or press F2 to edit its current value.
  Enter commits, Escape cancels, and undo/redo restores workbook snapshots.
- Cut, copy, paste, and paste special: values only, formats only, or
  transposed.
- Sort A to Z / Z to A, and Text to Columns on a delimiter.
- Select a nonempty cell below the header and choose **Data → By cell value**
  to show matching rows. **Clear filter** restores rows in the filter range.
- Right-click a range and choose **Merge cells**. A single value keeps its
  type (a lone formula stays a formula). Multiple values become one
  space-separated string in row order, using the values as displayed
  (live preview included). **Unmerge** keeps the combined value. Use
  Undo to recover the original cells.

### Formatting

- Font family and size, bold, italic, underline, strikethrough.
- Fill and text colors, with per-worksheet recent colors.
- Number formats, alignment, merged cells and frozen rows.
- Hidden rows and columns. Drag a column or row header's edge (resize
  cursor, lit grip and a live size readout while dragging) to set its
  width or height; double-click the edge to auto-fit. The ribbon's Size
  group also has AutoFit and Reset for rows and columns.
- Data validation and conditional formatting.

### Folder tools

- Project library: point GridLoom at a folder of workbooks to scan them for a
  structural inventory, findings, formula dependencies, and coverage notes.
- Repair of damaged workbooks into a validated working copy, one file or a
  whole folder at a time.
- CSV export of findings with an in-app preview.

### Interface

- Find and replace, zoom, gridlines toggle.
- Drag range selection, right-click cell menu and keyboard shortcuts
  (Ctrl+Z/Ctrl+Y undo/redo, Ctrl+C/X/V, Ctrl+F find, Ctrl+H replace,
  Ctrl+S save a copy, Ctrl+A, Ctrl+B/I/U, Ctrl+D fill down, Ctrl+R fill
  right). Use Command on macOS.

## Safety

- **Local-first and offline.** No network access, no cloud, no telemetry, no
  update checks.
- **Workbook content is never executed as code.** No macros, no scripts:
  VBA is flagged by the scanner and never runs. Formulas are data the
  editor interprets with a sandboxed evaluator — work caps per edit,
  no network, no filesystem, no external-link resolution; cycles report
  `#CYCLE!` instead of hanging. Risky patterns (volatile chains,
  whole-column references, circular references, external links, macros)
  are reported by the **scanner before you open the file**, so nothing
  surprises you mid-edit. Evaluation happens in memory only and is never
  written to a copy or the database.
- **Source files are never modified.** Workbooks open read-only; every save
  writes a new copy at a destination you choose.
- The full contract — trust boundaries, parser caps, storage and export
  rules — is in [SECURITY.md](SECURITY.md).

## Build and run

Use Rust 1.95 or newer with Cargo. The bundled SQLCipher and OpenSSL
builds also need a target C compiler, Perl and Make (NMake on Windows).

| Platform | Build and runtime status |
|---|---|
| Linux x86-64 | `cargo check -p gridloom-desktop` passes. Install GTK 3 development headers and `pkg-config` for native dialogs. |
| Windows x86-64 | Native build and runtime unverified. Use the MSVC toolchain with Windows Perl. |
| macOS Apple silicon | Native build and runtime unverified. Use the Xcode Command Line Tools and macOS SDK. |
| Android arm64 | Requires the Android NDK. The app lacks an Activity backend and entry point. |
| iOS arm64 | Requires Xcode with the iOS SDK. There is no iOS app bundle. |

Neither mobile target has an installable app, native document pickers or
integration with the device's private application storage.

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
