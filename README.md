<p align="center">
  <img src="assets/icon.svg" alt="GridLoom" width="96" />
</p>

<h1 align="center">GridLoom</h1>

<p align="center">
  <a href="LICENSE.md"><img alt="license" src="https://img.shields.io/badge/license-MIT-blue.svg"></a>
  <img alt="rust" src="https://img.shields.io/badge/Rust-1.95%2B-orange?logo=rust">
  <img alt="ui" src="https://img.shields.io/badge/UI-egui%200.33-blue">
  <a href="https://github.com/vyn-7/GridLoom/actions/runs/51342971291"><img alt="Windows tests passed" src="https://img.shields.io/badge/Windows-passed-brightgreen"></a>
  <a href="https://github.com/vyn-7/GridLoom/actions/runs/51342971291"><img alt="macOS tests passed" src="https://img.shields.io/badge/macOS-passed-brightgreen"></a>
  <a href="https://github.com/vyn-7/GridLoom/actions/runs/51342971291"><img alt="Linux tests passed" src="https://img.shields.io/badge/Linux-passed-brightgreen"></a>
</p>

<p align="center">
  <strong>Local-first spreadsheet editor and Excel workbook inspector for Linux, macOS and Windows.</strong><br />
  <a href="#install">Install</a> · <a href="#features">Features</a> · <a href="CONTRIBUTING.md">Contribute</a> · <a href="SECURITY.md">Security</a>
</p>

GridLoom is a native Rust desktop app built with egui. Edit spreadsheets,
trace formula dependencies and scan folders for workbook issues offline.
It opens `.xlsx` and `.xlsm` files read-only. Edits happen in memory,
and saving writes a new `.xlsx` copy you choose — source files are never
modified. It never runs macros or scripts and makes no network requests.
Formulas are evaluated live by a sandboxed in-app evaluator (see below),
never as code and never touching the filesystem or network.

The editor currently covers **A1:BL500** on each sheet. A saved copy of a
larger workbook can omit cells outside that range. Keep the original for
macros, drawings and other features that the copy writer does not preserve.

## Video demo

[Watch the CS50x final project demonstration](https://youtu.be/XIeJnkIwPDE)

## Install

### GridLoom 0.1.0 Preview 1

**Tested successfully:** Windows x64, macOS Apple silicon, and Linux x64. [See the successful cross-platform test run](https://github.com/vyn-7/GridLoom/actions/runs/51342971291).

Download the installer directly. No GitHub account or Rust toolchain is required.

| Download | Installation |
| --- | --- |
| [Windows x64 (.exe)](https://github.com/vyn-7/GridLoom/releases/download/v0.1.0-preview.1/GridLoom-Windows-x64.exe) | Run setup, then open GridLoom from Start. |
| [macOS Apple silicon (.dmg)](https://github.com/vyn-7/GridLoom/releases/download/v0.1.0-preview.1/GridLoom-macOS-arm64.dmg) | Open the disk image and drag GridLoom into Applications. |
| [Ubuntu 24.04 x64 and compatible Linux distributions (.deb)](https://github.com/vyn-7/GridLoom/releases/download/v0.1.0-preview.1/GridLoom-Linux-amd64.deb) | Open with the system package installer or run `sudo apt install ./GridLoom-Linux-amd64.deb` in the download folder. |

**Preview signing** — Windows is unsigned. macOS uses ad hoc signing without
notarization. Your OS may block launch. If blocked, [build from source](#build-and-run)
or wait for a trusted release.

[Release notes](https://github.com/vyn-7/GridLoom/releases/tag/v0.1.0-preview.1) · [SHA-256 checksums](https://github.com/vyn-7/GridLoom/releases/download/v0.1.0-preview.1/SHA256SUMS)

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

Install Rust 1.95 or newer and the [native build prerequisites](CONTRIBUTING.md#development-setup)
for your operating system. From the repository root, run

```sh
cargo run --release --locked -p gridloom-desktop
```

See [Contributing](CONTRIBUTING.md) for tests, synthetic fixtures and packaging.
GridLoom began as a CS50x final project. Its current targets are desktop systems.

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
