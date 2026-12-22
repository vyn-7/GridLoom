# GridLoom Project Plan

Where the product is going and what is done. One step at a time; each step
ships behind the existing gates (fmt, clippy, tests, live run). This file is
the tracking surface for feature work — update the checkboxes as steps land,
never batch several shipped features into one untracked leap.

## Product direction (agreed with the owner)

GridLoom is an **IDE for spreadsheets**: scan a folder of workbooks, see what
is wrong with each file in plain language, repair damaged files into working
copies, edit them live, and hand them to the user's own spreadsheet app
(Excel, LibreOffice, Google Sheets via the OS default - the user decides, the
app does not hard-code a vendor). The scanner never executes workbook content;
the editor edits copies; the source folder is never written.

## Done

- [x] Bounded scan pipeline with honest totals (parsed / partial / failed /
      skipped / unsupported) and findings with severity, location, plain
      explanation, and why-it-matters.
- [x] Encrypted local database (SQLCipher, key file beside the database in
      the platform app-data dir); no network access anywhere.
- [x] Desktop shell: titlebar band, library sidebar, two in-project sections
      (Overview, Workbooks), compact dark theme, Plex fonts.
- [x] Overview evidence bars as the single summary; zero-count severities
      stay visible as indicators.
- [x] Workbook detail card: status, sheets, coverage, "Issues found here"
      (plain one-line findings), "Connections" (points at / pointed at by,
      found / NOT FOUND), actions.
- [x] Live editor: sheet tabs, formula bar, cell selection, keyboard
      navigation (arrows, Enter commits and steps down, Escape discards),
      dirty tracking, Save a copy with overwrite confirmation, discard
      confirmation, copy-limitation disclosures.
- [x] Repair: package rebuild for damaged workbooks into a NEW validated
      copy; single-file and batch actions; destination guard rejects writes
      inside the project root.
- [x] Open with default spreadsheet app (user-initiated, spawned directly,
      confirmation for damaged/macro-bearing files).
- [x] Scan-result dialog (centered, plain language) instead of bottom popups;
      toasts moved to the top-right.
- [x] Window handling: compact default size, WM-native maximize (respects
      the desktop panel), restore to the same compact size, no UI under the
      OS bottom bar.
- [x] **Editor: undo/redo, auto column widths, full sheet canvas.** Every
      mutation (cell edits, formula-bar commits, sheet add/rename/remove)
      snapshots the grid first: Ctrl+Z restores, Ctrl+Y or Ctrl+Shift+Z
      reapplies (50 steps, unit tested). Columns size to their content
      (clamped 64-220px) and every sheet renders a minimum 40x16 cell
      canvas around its data, so a small sheet still reads as a worksheet.
      After Enter, focus returns to the grid the way Excel does it.
- [x] **Editor: worksheet canvas and range statistics.** Every cell now
      paints a fill and a hairline (the grid reads as a grid even when the
      cells are empty), the selected cell's column letter and row number
      light up, and drag or Shift-click selects a range with a live status
      bar: the address plus Sum, Avg, and Numeric count over the range
      (formula cells count through their cached values).
- [x] **Editor: find in sheet.** A find box over the grid (Find button in
      the tab row): case-insensitive match against displayed values and
      formula sources, "match N of M" counter, Enter cycles matches with
      scroll-to-match, amber highlight on every matching cell, Escape closes.
- [x] **Editor: sheet management and in-cell editing.** Add sheet (unique
      auto-names), double-click a tab to rename inline (empty and duplicate
      names rejected), remove via the tab's x with a confirmation when the
      sheet holds rows (min one sheet), all copy-only and dirty-tracked.
      Double-click a cell to type in place: the cell becomes the editor,
      Enter commits and steps down, Escape discards.
- [x] **Editor: value view for formulas.** `GridValue::Formula` now carries
      the file's cached result; the grid defaults to values view (cached
      results, formula cells tinted), a "Showing formulas / Showing values"
      toggle switches views, and the formula bar always shows the raw text.
      No recalculation engine: cached values are exactly what the file
      stored, and the copy's `<f>` is written without a stale `<v>`. The
      detail card's actions moved into its header so they are never below
      the fold.

- [x] **Editor: Excel ribbon and formatting.** Home/Insert/Data/View
      ribbon with working groups (clipboard incl. cut/copy/paste, font
      family/size/bold/italic/underline/borders, fill and font color
      palettes, alignment/wrap/merge, number formats, AutoSum, fill
      down/right, sort, find & replace for text values, insert/delete
      rows/columns, duplicate/move/hide sheets, function insertion,
      freeze panes, zoom, gridlines toggle). Formatting persists: the
      writer emits styles.xml (fonts/fills/borders/number formats) plus
      widths, hidden rows/columns, merges, freeze panes, sheet state,
      and tab colors, and the reader maps source styles back lossily
      (theme colors dropped). Full Excel keyboard model (Ctrl+C/X/V/A,
      Delete, F2, Tab, Shift/Ctrl/Home/End/Page navigation, Ctrl+B/I/U,
      Alt+=, Ctrl+S/F/H) and an editable Name Box. Formulas are still
      never evaluated; the user's spreadsheet app recalculates on open.
- [x] **Responsive/mobile shell.** Below 760px the library becomes a
      drawer (titlebar toggle), controls grow to 40px touch targets,
      the workspace header stacks, the workbooks table drops to
      Path/Status/Size, the editor grid uses taller rows, and ribbon +
      sheet tabs scroll horizontally. Window minimum is now 360x560 so
      compact layouts are reachable on desktop. Native Android/iOS
      packaging (NDK/Xcode toolchains, system file picker) is not done;
      this build environment has neither toolchain (verified:
      `aarch64-linux-android-clang` and `xcrun` are absent).
- [x] **Repair depth.** Entries-copy already carries styles.xml and
      shared strings verbatim; the report now says so per copy
      (`styles kept` in the toast) and validation re-opens the copy.
- [x] **Repair confidence.** The finished copy is re-scanned alone and
      the toast reports its findings count as a number.
- [x] **Scan: folder-change notice.** Manual fingerprint check on
      project open, Refresh, and scan finish (no background watcher):
      a banner offers Scan again or Dismiss when the folder changed
      since the baseline.
- [x] **Exports UI.** Findings CSV from the workspace header: exact-byte
      preview modal, native save dialog, overwrite confirmation.
- [x] **Google Sheets path.** Save-a-copy already writes .xlsx to a
      user-chosen folder for the user to upload themselves; the app
      stays offline (a direct Sheets integration would be a network
      boundary change per SECURITY.md section 8).
- [x] **Performance pass (measured).** Workbooks table and editor rows
      are virtualized (show_rows); editor columns are capped at 64.
      Bench over fixtures: 13 files, median 4.6ms per full scan,
      deterministic across 7 iterations (`gridloom-bench fixtures`).
      A 100+ workbook folder check remains a manual QA item.
- [x] **Grid visibility fix.** Files whose styles emit explicit black
      font colors (FF000000 default fonts) or light fills painted
      invisibly on the dark grid. Automatic text now treats explicit
      black as automatic and flips to dark ink on light fills
      (luminance-based), with headless egui frame tests proving cell
      text paints. The editor also opens on the first visible sheet.
- [x] **Paste Special + Text to Columns.** Paste menu (All / Values /
      Formats / Transposed) and Data > Text to Columns by delimiter.

## Next steps (in order, one per PR-sized change)

1. [ ] **Mobile packaging.** With an Android NDK and Xcode available:
       library target + activity/manifest for eframe, system storage
       access (SAF) / document picker behind the cfg-gated dialog
       helpers, then on-device smoke runs. Blocked here only on the
       toolchains, not on layout work.
2. [ ] **Editor: row heights and text wrapping polish.** Row heights
       are Excel-native data the writer does not model yet; wrapped
       text currently clips at the fixed row height.
3. [x] **Repair: per-part disclosure + package hygiene.** The repair
       report now names capped, sanitized skipped part paths and rewrites
       `[Content_Types].xml` overrides for worksheets, styles, and shared
       strings so salvaged copies open in Excel, not just calamine; the
       toast discloses both.

## Rules for this plan

- One step at a time. Land it, verify it, check the box, then start the next.
- Anything that touches the UI boundary, exports, persistence, or workbook
  parsing gets a SECURITY.md review in the same change.
- No feature lands without the gates: fmt, clippy 0 warnings, workspace
  tests, and a scripted desktop run of the changed screen.
- Copy stays plain: no marketing claims, no certainty the scan cannot
  support, no invented numbers.
