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

## Next steps (in order, one per PR-sized change)

1. [ ] **Editor: sheet add/rename/remove in the copy.** Copy-only mutations
       on the editor's grid: add a sheet, rename, delete (min one sheet).
       Same save-copy path; source untouched.
3. [ ] **Repair depth: keep more of the file.** Beyond entries-copy: carry
       styles.xml and shared strings so the repaired copy keeps formatting;
       validate by re-opening the copy with the read path. Disclose anything
       dropped in the toast.
5. [ ] **Repair confidence.** After repair, re-inspect the copy and report
       findings count for it, so the user sees "usable again" as a number,
       not a promise.
6. [ ] **Scan: scheduling.** A "Rescan" button per project header already
       exists; add auto-rescan on folder change detection (manual trigger
       first, no background daemons).
7. [ ] **Exports.** Findings list as CSV to a user-chosen destination
       (same destination guard as copies).
8. [ ] **Google Sheets path.** Only via the user's browser: export a copy as
       .xlsx to a user-chosen folder; the user uploads it themselves. The app
       stays offline; document why direct Sheets integration is a network
       boundary change.
9. [ ] **Performance pass.** Projects with 100+ workbooks: table virtuali-
       zation check, report load time, editor open time on 500x64 grids.

## Rules for this plan

- One step at a time. Land it, verify it, check the box, then start the next.
- Anything that touches the UI boundary, exports, persistence, or workbook
  parsing gets a SECURITY.md review in the same change.
- No feature lands without the gates: fmt, clippy 0 warnings, workspace
  tests, and a scripted desktop run of the changed screen.
- Copy stays plain: no marketing claims, no certainty the scan cannot
  support, no invented numbers.
