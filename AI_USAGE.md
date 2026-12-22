# AI Usage Disclosure

This file records substantial AI assistance on GridLoom for CS50x disclosure and for the author's own review. The student remains responsible for understanding and defending every part of the code, and for confirming that this record matches what was actually submitted. Nothing here claims manual work that the student did not do.

## Tools used

- OpenCode coding agent with model DeepSeek V4.1 Flash 1214 Free (provider `opencode`), used for the sessions summarized below.
- AI-drafted code and text were reviewed, built, tested, and modified during each session before being accepted.

## Chronological summary

### 2026-12-16: Phase 0 and 1, core adapters and fixtures

- **AI-produced:** workspace scaffold, `gridloom-core` workbook adapter (`calamine`) and formula parser adapter (`formualizer-parse`), synthetic fixture generator `tools/generate_fixtures.py`, initial tests, and early documentation.
- **Corrections during the session:** fixed a formula adapter import path after a compiler error, removed an unused variable warning in the workbook adapter, reformatted with `cargo fmt`.
- **Not done:** persistence, product UI, export, or dependency graph yet. No live or customer workbook data was used.
- **Recorded checks:** `cargo fmt --all`, `cargo clippy --all-targets -- -D warnings`, `cargo test` (26 formula tests and 16 workbook tests), and an initial desktop shell launch check.

### 2026-12-16: Phase 2, scan pipeline and dependency graph

- **AI-produced:** `archive.rs`, `text.rs`, `fingerprint.rs`, `traverse.rs`, `graph.rs`, `findings.rs`, `domain.rs`, `scan.rs`, CLI binary `gridloom-scan`, integration tests in `scan_pipeline.rs`, deterministic fixtures, and documentation updates.
- **Review changes:** replaced an eight-argument helper with a `FailureInfo` struct after clippy feedback; changed VBA entry matching to inspect raw bytes so non-UTF-8 prefixes cannot hide `vbaProject.bin`; aligned test expectations with actual scan output.
- **Rejected:** adding findings that calamine cannot support with evidence; persisting or reporting raw formula text, defined-name definitions, VBA source, cell values, or absolute paths.
- **Recorded checks:** fmt, clippy with no warnings, 82 tests passing, fixture regeneration producing identical bytes where expected, and a CLI scan of `fixtures/`.

### 2026-12-16: branding rename and Phase 3 persistence

- **AI-produced:** rename from the provisional project name to GridLoom across crates, identifiers, fixtures, and UI text; SQLite persistence, migrations, parameterized repositories, cascade deletion, and persistence integration tests.
- **Recorded checks:** fmt, clippy, 82 tests after the rename; later Phase 3 checks covered 91 core tests and a clean workspace check.
- **Not done in Phase 3:** scan UI, report export, and HTML or CSV injection defenses.

### 2026-12-17: Phase 4 desktop shell

- **AI-produced:** progress and cancellation boundary in the scan core, a Tauri-based desktop shell with typed commands and background scan worker, a React first-pass UI with project creation, progress, overview, workbook list, findings, and privacy settings, plus tests and documentation.
- **Review fixes:** narrowed the Tauri capability to event listen/unlisten and folder-open only; added scan ID guards; fixed active scan reconciliation; added a modal focus trap; accurate Unix permission wording; scan outcome boxing; and several copy corrections.
- **Known risks recorded then:** browser smoke used a stubbed bridge rather than a native click-through; database and WebView cache were not encrypted at rest at that time; parser memory residuals remained.
- **Superseded:** the Tauri and React shell was later replaced by the native Rust and Slint shell described below.

### 2026-12-18: Phase 5 dependency table

- **AI-produced:** core dependency summary module (`dependencies.rs`) with deterministic grouping, row cap, containment exclusion, and coverage notes; graph node identity parsing; dependency table UI; tests.
- **Session changes:** fixed test ordering, applied clippy let-chain cleanup, ran fmt, and used a temporary dump test for a browser smoke check without committing it.
- **Not done:** graph visualization, export, finding acknowledgement, and native end-to-end automation.
- **Recorded checks at the time:** 107 tests passed (102 core and 5 desktop), clippy and fmt clean, headless scan on fixtures, and a Playwright smoke check against a stubbed bridge.

### 2026-12-20: Slint migration and Phase 6

- **AI-produced:** extracted toolkit-agnostic `gridloom-app`; replaced the Tauri/React webview shell with native Rust and Slint (`gridloom-desktop`); implemented presenter-driven UI state and callbacks; added the dependency graph layout and bounded graph view; added CSV findings export with preview and injection defenses; removed the earlier HTML export; added the benchmark harness `gridloom-bench`; wrote phase evidence notes and demo notes.
- **Recorded verification:** commands and numbers were run during the session (test suite, clippy, fmt, release benchmark on fixtures, cross-compile checks, desktop launch smoke). Cross-compiled Windows, macOS, iOS, and Android targets were compile checks only and were not runtime tested.
- **Known risks:** parser allocation bounds and archive preflight residual risks; mobile shells not implemented; graph layout capped at 120 nodes and 400 edges; generated benchmark timings are machine-specific.

### 2026-12-20: product UI redesign and documentation consolidation

- **AI-produced:** the visual identity and interaction contract in `DESIGN.md`; consolidation of the specification set into `DESIGN.md`, `SECURITY.md`, `README.md`, and this disclosure; removal of superseded planning, evidence, and root process files; redesign of the Slint shell and pages with the `assets/icon.svg` identity, custom accessible controls, first-run setup wizard, getting-started strip, Guide dialog, visual scan progress, segmented report bars, workbook formula mix, and explicit export overwrite confirmation.
- **Wiring changes:** onboarding, guide, and overwrite-confirmation state and callbacks added to `ui/state.slint` and `crates/gridloom-desktop/src/main.rs`; scan cancellation disabled during the non-cancellable saving stage; workbook and dependency visual summary fields computed in Rust.
- **Verification claimed only from actual runs:** the build, formatting, automated tests, desktop launch, and click-through captures recorded in the session handoff. Linux was the only runtime platform available; reduced-motion reporting by the Linux winit backend is an upstream limitation.
- **Student responsibility:** review every AI-generated file, be able to explain the architecture, privacy boundaries, and UI state flow, and modify the implementation as needed for the final submission.

### 2026-12-20: egui port and design alignment

- **AI-produced (agent session 1):** replaced the Slint shell with an eframe/egui 0.33 desktop app wired to the same `gridloom-app` layer; deleted the Slint UI files, build script, and dependency graph view. This port dropped the setup wizard, Guide dialog, and CSV export surface from the shell.
- **AI-produced (agent session 2):** new workbook-file app mark (`assets/icon.svg` plus `assets/icon.png`, window icon from the PNG); realigned the shell with `DESIGN.md`: fixed light paper theme with navy rail and workbook-green accent, compact density (28px controls, 22px table rows), working path, severity, and resolution filters, aligned table headers and rows, shortened copy, and removal of an em dash from UI text; documentation updated to describe the egui build.
- **Recorded verification:** `cargo fmt`, `cargo clippy`, workspace tests, a desktop launch on Linux, and per-view screenshots with a scripted mouse/keyboard click-through of the controls named in the delivery notes.

### 2026-12-21: dark theme round, loading screen, merged severity bar, About and Guide dialogs

- **AI-produced:** flipped the shell to the fixed dark theme the author requested (dark ink surfaces with workbook-green accents), replaced the five severity rows with one merged proportional bar sized by real counts plus a dot-label-count legend and an explicit zero track, added a startup loading view (animated workbook mark that reveals bottom-up, wordmark, caption, and one indeterminate track for about 1.8 seconds before the shell appears), and added About and four-page Guide dialogs reachable from the rail.
- **Review fixes during the session:** loading dismissal originally cleared its flag and returned without scheduling a repaint, freezing the window on the loading frame; fixed so the dismissing frame renders the shell. Removed an unused severity-description helper, raised `ink-soft` to `#7C8EA2` after it failed the AA contrast check on the dark surface, and matched the modal scrim to `DESIGN.md`.
- **Recorded verification:** `cargo fmt`, `cargo clippy` with no warnings, 122 workspace tests passing, a desktop launch on Linux with scripted click-through of the loading-to-shell transition, the merged bar segment proportions, Guide page navigation (Next through Finish), and About open and close.

### 2026-12-21: top command bar replaces the sidebar, layout hardening, interactive tiles

- **AI-produced:** replaced the left navigation rail with a 46px top command bar (brand, six view tabs with live count badges and an animated accent underline, Guide and About on the right) at the author's request to drop sidebars; added number-key view switching (1-6, ignored while a text field or dialog holds focus) and clickable stat tiles that navigate with a pointing-hand cursor and hover veil.
- **Layout hardening:** capped every in-card table scroll area at 320px so detail panels stay on screen; wrapped the tiles and bar legends so narrow windows wrap instead of overflowing; subtracted card inner margins from tile widths so the fifth tile stays inside the window; replaced painter-drawn status dots that did not advance the cursor (labels rendered on top of them) with a cursor-advancing `status_dot` helper on the project rows, overview status line, and bar legends.
- **Review fixes during the session:** an initial keyboard shortcut guarded with `ctx.memory` inside `ctx.input` self-deadlocked (egui `input()` takes a write lock); split into separate reads. A two-column overview experiment built on `allocate_ui`/`new_child` clipped its own content and was reverted to a single stacked column with wrapped rows.
- **Recorded verification:** `cargo fmt`, `cargo clippy` with no warnings, 122 workspace tests passing, and a scripted desktop click-through covering the top bar tabs, number-key navigation, tile click navigation, merged severity and file-outcome bars staying inside the window, and the collision fix.

### 2026-12-21: flow gating, guided pulse callouts, compact type

- **AI-produced:** the app now reads as a flow: with no project open, the Overview, Workbooks, Findings, and Dependencies tabs are dimmed, ignore clicks and number keys, and say "Open a project first" on hover, while a pulsing "click here" ring points at the Projects tab (and the first-project button on the hero). The Guide dialog grew to four six-step pages with a "Where to click" line and a Show me button that re-arms the pulse ring for twelve seconds. Every text size dropped one step (body 13 to 12.5px, page titles 17 to 15px, hero 21 to 17px, tile numerals 20 to 16px, buttons 13 to 12.5px) per the author's compactness request; `DESIGN.md` typography and the flow/motion contracts were updated to match.
- **Recorded verification:** `cargo fmt`, `cargo clippy` with no warnings, 122 workspace tests passing, and a scripted desktop check of the dimmed blocked tabs, the pulse ring pixels around the Projects tab, and the compact type scale.

### 2026-12-21: welcome screen and click-driven guided tour

- **AI-produced:** first launch now shows a welcome screen (animated mark reveal, headline, Take the guided tour / Skip to projects). The tour is a floating card over the live UI: each step pulses a ring around its exact target (Projects tab, New project, Create project, Run scan, Findings tab), names it, and auto-advances when that element is actually clicked; Back, Next step, and Close still work manually. The Overview tab is gone from the top bar: opening a project lands on its overview, keeping the flow linear. Until a project opens, the bar shows only Projects and Settings; the Workbooks, Findings, and Dependencies tabs appear once a project exists, with number keys renumbered to the visible tabs.
- **Recorded verification:** `cargo fmt`, `cargo clippy` with no warnings, 122 workspace tests passing, and a scripted desktop run of the welcome-to-tour path including the Projects-tab click that advances the tour card.

### 2026-12-21: master-detail reconstruction, animated toasts, no tour

- **AI-produced:** the shell was rebuilt from DESIGN.md v2 and the antislop/impeccable rules. The top tab bar, the welcome gate, the artificial launch delay, and the click-coach tour with pulsing rings are gone. The app is now master-detail: a permanent project library sidebar (search, status, finding counts, row delete, Settings/Help/About footer) managing multiple projects, and a workspace that belongs to the open project with a segmented control (Overview, Workbooks, Findings, Links). Launch opens the most recently used project. Onboarding lives in the first-run panel and contextual empty states; help is an on-demand dialog. Project creation is a modal with inline validation. Toasts animate in from bottom-right (280ms ease-out), exit in the same direction, and show a countdown hairline. Findings use master-detail (340px detail pane when wide, stacked with page scroll when narrow). All tables share one column-width solver and elide long text with hover tooltips, and `PRODUCT.md` was added from the repository brief.
- **Recorded verification:** `cargo fmt`, `cargo clippy` with no warnings, 122 workspace tests passing, and a scripted X11 click-through with screenshots covering overview, workbooks, findings and detail scroll, links, settings, help modal, create-modal validation, the GTK folder picker, project creation, the no-scan empty state, a 6,000-workbook scan (progress card, completion toast enter and exit), the delete flow, the first-run panel, and a narrow 1080px window. Bugs found live and fixed during the pass: `horizontal_centered` consuming the full sidebar height, frame content inheriting a horizontal layout inside stat tiles, ribbon text running under its button at narrow widths, and the finding detail being unreachable in stacked mode.

### 2026-12-21: master-detail shell, library sidebar, workbook editor and repair

- **AI-produced:** rebuilt the shell as a master-detail layout: a slim library sidebar (project search, project count, per-project rows) beside a workspace with a segmented section control and a custom titlebar; IBM Plex Sans and Plex Mono fonts loaded from `assets/fonts` with bold, italic, semibold, and monospace roles wired through font helpers; animated toasts (slide-in with a progress line instead of popping); a workbooks table rebuilt with proportional column solving, hover and click-to-select, and a workbook detail card (status pill, size, modified date, sha256 prefix, sheets with visibility and formula counts, defined names, VBA modules, coverage notes, and error ribbons).
- **AI-produced (copy-only workbook tooling):** `gridloom-core/src/edit.rs` reads a workbook into a capped grid (500 rows x 64 columns) and writes an edited grid to a brand-new `.xlsx` copy; `gridloom-core/src/repair.rs` rebuilds damaged packages into a new file from readable ZIP entries, dropping stale calcChain parts, and validates the copy before it is placed. The service layer exposes open-grid, save-copy, and repair-copy actions that resolve project files with traversal rejection and never touch source workbooks.
- **AI-produced (editor UI):** a dedicated editor screen with sheet tabs, a formula bar (cell address plus edit buffer, Enter or focus-loss commits, unchanged buffers skipped), dirty tracking, per-sheet grid with selection highlight, Save-a-copy through a save dialog with an overwrite confirmation modal, a discard-edits confirmation, and truncation and macro-copy disclosures.
- **Review fixes while continuing the interrupted session:** the workbook and dependencies row loops indexed a filtered index list as if it were a row list (compile errors left by the rate-limited session); fixed to index back into the row list. A five-tile row and the detail-panel table height now yield space to each other so the detail card stays on screen; editor Enter handling now follows the egui documented pattern (lost focus plus Enter) and skips no-op commits.
- **Recorded verification:** `cargo build --workspace`, `cargo fmt`, `cargo clippy` with no warnings, 130 workspace tests passing (the editor and repair modules add tests), and a scripted desktop run: section switching, workbook row selection, the detail card, and the editor opening with the grid and selection highlight.

### 2026-12-21: window sizing, titlebar controls, compact scale

- **AI-produced:** the borderless window now opens at a compact default (1024x700 logical, capped against the real monitor size so display scaling can never make it larger than the screen), and because window managers ignore maximize hints for borderless windows the app drives its own maximize (fills the monitor) and restore (returns to the compact default at the previous position). The three titlebar controls are 34x30 with 2px gaps and an 8px inset from the window edge; the drag region sits between context and controls.
- **AI-produced:** a second compact pass moved every text size down one step (body 11, secondary 10, mono paths 9.5), shrank the library sidebar default to 192px (resizable 168-280), dimmed input placeholder text through egui's weak text color, and set the copy-limitation disclosures in italic so passive explanatory lines read differently from instructions.
- **Recorded verification:** `cargo build --workspace`, `cargo fmt`, `cargo clippy` with no warnings, 130 workspace tests passing, and a scripted desktop run confirming the window opens smaller than the desktop, maximize fills the monitor, restore returns exactly to the compact default at the same position, and all six sections render with no content pushed into the status bar.

### 2026-12-21: batch repair action

- **AI-produced:** the workbooks section now shows a "Repair N damaged files" action whenever a scan recorded damaged `.xlsx`/`.xlsm` packages. It opens one folder picker and rebuilds a repaired copy for each, using unique names so existing files are never overwritten, then reports the count of repaired and unrebuildable copies in a toast. Originals stay byte-identical; the service path reuses the existing traversal rejection and destination validation.
- **Security note (`SECURITY.md` trigger "desktop UI boundary callbacks, presenter state"):** the batch repair adds presenter state (`batch_repair_folder`, `batch_repair_paths`), uses the standard file-dialog callback, and writes only new files into the user-chosen folder. No overwrite paths, no network or shell capability; the repair tests in `gridloom-core` and the service-layer tests cover the write path.

### 2026-12-21: titlebar padding, round window controls, hint color

- **AI-produced:** the titlebar now pads its content 14px from the sides and 9px from the top/bottom (the panel sizes itself from content plus margin, so the padding cannot be clipped), and the minimize/maximize/close controls are 30px circles with round hover and press fills, 4px gaps, and a red close on hover. Window-control icons render at full size inside the circles.
- **AI-produced:** input placeholder text was raised back to the secondary ink color after an earlier pass made it too faint, and the batch-repair action moved from inside the workbooks table into the section header row, where it cannot disturb the table header or rows.
- **Recorded verification:** `cargo fmt`, `cargo clippy` with no warnings, 130 workspace tests passing, and a scripted desktop run confirming the padded titlebar, working round-control hover, and the workbooks header rendering without the button when no damaged files exist.

### 2026-12-21: duplicate-summary removal, hover-state fixes, titlebar hardening

- **AI-produced:** the Overview now has one summary. The partial-scan ribbon, the run-status line, and the four clickable stat tiles were removed because the two evidence bar cards below already carry the same counts with their own actions. Severity legends keep zero-count severities visible ("Critical 0" dimmed) so absence reads as a counted state, never a missing row.
- **AI-produced (hover collisions):** the library row hover state no longer includes pixels owned by the delete control (one pointer, one highlight), the hover fill is inset 3px from the sidebar edges so it cannot touch the panel border, the row tooltip is registered every frame instead of only on click frames, and sidebar text dropped a step (name 11.5, path and meta 9.5 mono/proportional) with line positions kept collision-free inside the 56px row.
- **AI-produced (titlebar):** the band is an exact 38px with content placed by explicit rects (flow layout inside the panel clipped the 26px controls; the brand, drag region and three circle controls are positioned absolutely). Controls sit 8px from the right edge, matching the vertical padding family. The wordmark colors "Grid" in accent green. The titlebar no longer repeats the project or section name shown in the workspace.
- **AI-produced (navigation):** double-clicking an editable workbooks row opens the live editor directly; the row tooltip says so.
- **AI-produced (copy destination guard, SECURITY.md trigger):** save-copy and repair-copy destinations are rejected when they resolve inside the project root - a stray repaired copy had been written into the fixture corpus during testing and polluted the scan counts, which is exactly the "project folder is never written" defect. The two repair choices stay: a fresh named copy, or replacing a previously created repaired copy after the overwrite confirmation. Overwriting the source workbook itself is not offered; the security contract forbids modifying sources.
- **Recorded verification:** `cargo fmt`, `cargo clippy` with no warnings, 130 workspace tests passing, and scripted desktop runs of the padded titlebar (brand centered, circles at the balanced inset), the bars-only Overview with the zero-count legend, and the workbooks header rendering without the repair button when nothing is damaged.

### 2026-12-21: results merged into the workbook, duplicates actually removed

- **AI-produced (correction):** a previous removal script had crashed before writing, leaving the stat tiles, the partial-scan ribbon, and the run-status line in place while reporting them removed. They are now actually deleted; the two evidence bar cards are the Overview's only summary.
- **AI-produced (information architecture):** the Findings and Links sections are gone. Everything about a workbook now lives in its detail card: status, sheets, coverage, "Issues found here" (severity, rule id, sheet and cell, plain explanation, why it matters - or the honest empty line), "Links" (uses / used by with resolution), and the actions. Rationale: a user working on a file should not hunt through a separate global table to learn what was flagged in the file they have open. Keyboard shortcuts are now 1 and 2, and the segmented control lost its count chips.
- **AI-produced (titlebar):** window controls reordered to minimize, maximize, close (left to right, matching every mainstream desktop), and the outline around the titlebar band is removed - the band separates from the workspace with a single quiet bottom hairline.
- **Recorded verification:** `cargo fmt`, `cargo clippy` with no warnings, 130 workspace tests passing, and scripted desktop runs confirming the bars-only Overview, the two-tab segmented control without chips, the workbook detail carrying issues and links inline, and the control order.

### 2026-12-21: sidebar selection shift, human-readable detail, maximized audit

- **AI-produced (sidebar):** the hover/selection fill was inset 3px while the row content sat on the full row rect, so highlighting a row looked like the content gained a sudden padding; the fill also shrank on press. The fill now covers the full row rect (the panel margin already keeps it off the window edge) and press feedback is color only.
- **AI-produced (detail card copy):** the expanded workbook card speaks plainly. The sha256 prefix is gone (a developer detail); findings read as one actionable line each - "Sheet1!B2 - <what is wrong>" with the why-it-matters line under it only when it adds something; links are "Connections" with a one-sentence explanation, directions "Points at / Pointed at by", and states "found / found, more than one match / NOT FOUND" instead of resolution jargon.
- **AI-produced (maximized audit):** with the window maximized to the desktop size, the Overview, Workbooks table, and the expanded detail card were pixel-scanned for right-edge and bottom-edge overflow - none. The side-by-side bar-card math leaves 16px slack at full width.
- **Not implemented (deliberate):** launching Microsoft Excel inside the app. SECURITY.md forbids launching office applications or executing workbook content; opening an untrusted workbook in Excel runs its macros. The built-in editor is the safe path: it edits a copy, never the source, and never runs macros. Changing that policy is a product decision that rewrites SECURITY.md, not a UI tweak.

### 2026-12-21: stable sidebar ids, footer/scroll fixes, Open in Excel

- **AI-produced (sidebar):** project rows and their delete controls used egui auto-generated ids, which shifted whenever the selected row's delete control appeared or disappeared - hover and selection animation states then attached to the wrong rows, so the list seemed to jump and hover conflicts appeared. Rows now carry explicit ids (`project-row`, `project-del` keyed by project id), making every hover/selection state stable. Verified live: row positions before select, after selecting the row below, and after hovering the row above are identical.
- **AI-produced (overflow at maximized):** the library footer reserve was 122px against a ~129px footer, clipping the About row at shorter logical heights; reserved 132px. The Workbooks section now scrolls as one page (header, table, and the expanded detail card), so nothing falls off the bottom at maximized height - verified by scrolling to the page bottom with the detail open, right edge clean.
- **AI-produced (Open in Excel, SECURITY.md amended):** the workbook detail card has an "Open in Excel" action that hands the file to the operating system's default spreadsheet app (xdg-open / open / explorer, spawned directly with no shell). Damaged or macro-bearing files ask for confirmation first, stating that Excel may run macros and that saving there modifies the source - something GridLoom itself never does. SECURITY.md invariant 1 now draws the boundary precisely: the scanner and app never execute workbook content and never launch office apps themselves; a user-initiated open hands an existing file to the OS.
- **Recorded verification:** `cargo fmt`, `cargo clippy` with no warnings, 130 workspace tests passing, and scripted desktop runs of the sidebar id stability, the maximized footer visibility, the scrollable workbooks page, and the restore-to-default behavior.

### 2026-12-21: result dialog, panel-safe maximize, editor keyboard, plan file

- **AI-produced (dialog):** scan outcomes now open a centered result dialog with plain, detailed copy (what was read, what the counts cover, where to go next) instead of a bottom toast; minor notices moved to the top-right so nothing sits under the desktop panel. The dialog's action button navigates (Overview or Workbooks).
- **AI-produced (panel-safe maximize):** maximize now uses the window manager's own maximize state, which respects the desktop panel workarea (1366x740 on this desktop instead of 1366x768), so the status bar is never hidden under the OS bar. The restore path was missing its un-maximize command after the WM-native switch - added, and the full round trip verified live (compact -> workarea maximize -> same compact restore).
- **AI-produced (editor):** keyboard grid navigation: arrow keys move the selection, Enter commits the buffer and steps down, Escape discards an in-progress edit; all only while no text field holds focus.
- **AI-produced (open-with):** the action reads "Open with..." and hands the file to the operating system default spreadsheet app; dialog wording no longer names a vendor. The user picks Excel, LibreOffice, or anything else by setting the OS default.
- **Docs:** PROJECTPLAN.md added as the step-by-step feature tracker (product direction, done list, ordered next steps, landing rules). README refreshed: 130 tests, editor/repair capabilities, plan link. The Read-only / Local only / Structure only chips are removed from the first-scan panel.
- **Recorded verification:** `cargo fmt`, `cargo clippy` with no warnings, 130 workspace tests passing, live runs of the scan dialog, the maximize/restore round trip, and the workbooks page scroll at maximized.

### 2026-12-21: editor values view (plan step 1)

- **AI-produced:** `GridValue::Formula` became a struct carrying the formula source plus the workbook file's own cached result (`GridValue::Formula { src, cached }`); the reader keeps that cached value instead of discarding it, the writer emits the formula without a stale cached value (Excel recomputes on open), and a new "Showing values / Showing formulas" toggle in the editor switches the grid between the file's cached results and the raw formulas. The formula bar always shows the raw text. The app still never recalculates. The workbook detail card's action buttons moved into its header so they stay on screen now that the card carries findings and connections.
- **Recorded verification:** `cargo fmt`, `cargo clippy` with no warnings, 130 workspace tests passing, and a scripted desktop run: editor opens from the detail header, the toggle chip renders at the right of the sheet tabs and toggles state.

### 2026-12-21: sheet management and in-cell editing (plan step 2)

- **AI-produced:** the editor's sheet tabs gained add (unique auto-names), inline rename on double-click (empty and duplicate names rejected with a toast), and remove via an x on the active tab that asks for confirmation when the sheet holds rows - at least one sheet always remains. All sheet mutations are copy-only and mark the working copy dirty; the save path already writes every sheet of the edited grid.
- **AI-produced (in-cell editing):** double-clicking a cell opens a text field over the cell itself (auto-focused); Enter commits through the same parse path as the formula bar and steps the selection down; Escape discards. Single click keeps its select behavior; the keyboard navigation pauses while any text field holds focus.
- **Recorded verification:** `cargo fmt`, `cargo clippy` with no warnings, 130 workspace tests passing, and a scripted desktop run: add sheet created a second selected tab with the edited dot showing, and a double-click cell edit typed "hello world" and committed it into the grid.

### 2026-12-21: find in sheet (plan step 3)

- **AI-produced:** the editor gained find-in-sheet: a Find button in the tab row opens a query box; matching is case-insensitive against both the displayed value and a formula's source text; Enter jumps to the next match after the selection (wrapping), the grid scrolls the match into view, every matching cell carries a quiet amber highlight distinct from the selection, and a "match N of M" counter tracks the position. Escape closes the box and clears highlights.
- **Recorded verification:** `cargo fmt`, `cargo clippy` with no warnings, 130 workspace tests passing, and a scripted desktop run confirming the find box opens, accepts a query, and the counter/matches state updates.

### 2026-12-21: workbook detail card redesign

- **AI-produced:** the card now reads as a designed summary instead of a log. The header pairs the 14px file name with a soft tone-filled status pill and one quiet fact line. Actions moved above the fold. Sections carry bold headers with counts - Issues (count colored by worst severity, findings as severity-word + mono location + explanation + why-it-matters), Sheets (chips with formula counts and hidden state), Scan notes (coverage sentences stripped of rule-code prefixes and project-wide file counts), Connections (a colored all-found/N-not-found verdict then the list). The copy-limitation sentence left the card: it is disclosed where the copy is actually made (editor toolbar and save flow). Defined names and macro modules folded into one quiet inventory line.
- **Recorded verification:** `cargo fmt`, `cargo clippy` with no warnings, 130 workspace tests passing, and a live run of the workbooks section with the card open.

### 2026-12-21: worksheet canvas, range selection, status bar

- **AI-produced:** the editor grid finally looks like a worksheet: every cell paints a card fill and a 0.5px hairline (before this, sparse data floated on a blank void and read as "no grid"), row and column headers get a sunk fill with the selected row and column highlighted in accent, and the selected cell's address plus live range statistics render in a monospace status bar under the grid - Sum, Avg, and Numeric count over the selected range, with formula cells counting through their cached values. Ranges extend by drag or Shift-click; the anchor stays on plain click.
- **Recorded verification:** `cargo fmt`, `cargo clippy` with no warnings, 130 workspace tests passing, and a scripted desktop run confirming the grid fills and hairlines render and the status bar draws under the grid.

### 2026-12-21: undo/redo, auto column widths, full sheet canvas

- **AI-produced:** the editor takes a grid snapshot before every mutation (cell edits, formula-bar commits, sheet add/rename/remove) and replays it on Ctrl+Z / Ctrl+Y (Shift swaps the direction), capped at 50 steps and covered by two unit tests. Columns auto-size to their content between 64 and 220 pixels so text is readable without resize handles, and every sheet draws a minimum 40x16 cell canvas around its data so a two-row sheet still looks like a worksheet instead of a few floating marks. After Enter in the formula bar or an in-cell editor, focus is surrendered back to the grid - the Excel behavior - so undo, redo, and navigation keys work immediately.
- **Recorded verification:** `cargo fmt`, `cargo clippy` with no warnings, 132 workspace tests passing (including the two new undo/redo tests), and a live run confirming the full 40x16 canvas renders.

### 2026-12-21: repair package hygiene, CF/DV painting, subagent cleanup

- **AI-produced:** finished the repair-depth work a failed subagent left half-done: `RepairReport` gained real `skipped_part_names`/`skipped_parts_total` (capped, sanitized package paths) and `ensure_content_type_overrides` now rewrites the copy's `[Content_Types].xml` with the overrides Excel requires for worksheet, styles, and shared-strings parts - salvaged packages that calamine tolerates but Excel rejects now open in Excel. The repair toast discloses the re-registered parts and any nameless skipped parts. On the editor side, conditional-formatting `cellIs` fills/fonts now overlay the stored format in the cell painter and data-validated cells carry a corner dot; `distinct_values` skips a configurable number of header rows so filter lists exclude headers. Fixed the subagent's three broken tests (they assumed `ensure` pads a full grid; it grows one cell) and gave the two clippy-complex types names.
- **Recorded verification:** `cargo fmt` clean, `cargo clippy` with no warnings, all workspace tests passing (49 core including the repaired autofilter/text-to-columns tests; desktop render tests proving black-font grids paint readable text).

### 2026-12-21: editor layout hardening - nothing may exceed the screen

- **AI-produced:** two layout defects behind the "cells invisible / elements exceed the screen" report are fixed at the root. First, the status bar rendered after a full-height grid scroll area, so egui pushed it below the window; the grid scroll now reserves 30px for it (`.max_height(available - 30)`, floored so the grid keeps at least 120px). Second, the copy-limitation paragraph sat permanently between the toolbar and the ribbon as a two-line wall; it is now a hover tooltip on the file name (which also carries the source path). A headless frame test at the smallest supported window (880x600) renders the real `draw_editor` and asserts text shapes paint in the grid band below y=380, so chrome can never squeeze the worksheet out of view again.
- **Recorded verification:** `cargo fmt` clean, `cargo clippy` with no warnings, all workspace tests passing including the new minimum-window visibility test.

### 2026-12-21: the real blank-grid root cause - horizontal scroll areas

- **AI-produced:** the headless layout probe caught the true cause of the "cells are invisible" report: `egui::ScrollArea::horizontal().auto_shrink(false)` applies the flag to BOTH axes, so the ribbon strip and the sheet-tab strip each expanded vertically to swallow the panel's remaining height (~400px of dead space), pushing the worksheet's viewport past the bottom of the window - the paint output showed the grid's clip rect inverted (top 666, bottom 600) at every window size. Fix: horizontal strips use `.auto_shrink([false, true])` (fill width, hug content height), and the status bar moved into a real `TopBottomPanel::bottom` so the grid scroll can never take its space. A permanent guard test renders the real shell (titlebar + library + central margins + status panel) at 880x600, 1024x700, and 1366x740 and asserts: no inverted clip rects, no clip rects past the window, and the worksheet band starting in the upper 60% of the window. The probe remains as `--ignored` for manual measurement.
- **Convention:** every horizontal `ScrollArea` must use `[false, true]`; a bare `false` on a horizontal strip is a layout bug that hides everything below it.
- **Recorded verification:** `cargo fmt` clean, `cargo clippy` with no warnings, all workspace tests passing including the new three-size guard.

### 2026-12-21: project delete relocated, ribbon made compact and picky

- **AI-produced:** the per-row delete control on project rows is gone (a hover-revealed control on every row fought the row's own hover state and produced stray highlights on unselected projects); removal now lives on the Settings screen for the open project, confirmed by the existing dialog, and the rows regained their full-width text. The ribbon dropped its duplicate Undo/Redo (the toolbar owns them), gained a hand-drawn icon set for Cut and Copy (26x26 square buttons with tooltips - geometric strokes, no emojis), collapsed Fill Down/Right and Sort A-Z/Z-A into expanding Fill and Sort menus, replaced the five alignment buttons with one alignment picker (General/Left/Center/Right/Wrap) plus a single Merge toggle that reflects the anchor cell's merge state, and set the font-family and font-size pickers to matching widths in one row. Ribbon buttons slimmed from +20px padding/30px height to +12px/26px so the strip stays thin and nothing below it is crowded out; the three-size layout guard still passes.
- **Recorded verification:** `cargo fmt` clean, `cargo clippy` with no warnings, all workspace tests passing, and a live run showing the thin ribbon strip, the grid band, and the status bar all inside the window.

### 2026-12-21: sheet tab mechanics fixed, thin scroll bars, clipboard icons

- **AI-produced:** three long-standing editor bugs traced and fixed. Sheet rename never worked because the commit path read the frame-start clone of the rename buffer (always empty) instead of the live editor buffer - the text field wrote to one place and the commit read another. The close mark painted as a separate element beside the active tab (its own margin, easily missed); it now lives inside the tab's right edge - arming turns it red, a second click within the tab removes the sheet. The Add-sheet button sat inside the tab strip's scroll, so with enough tabs it scrolled out of reach; it now sits outside the scroll, always reachable, and the strip scrolls under it. The duplicate toolbar Find and the "Showing values/formulas" chip (duplicating the ribbon View > Formulas toggle) are removed. The Clipboard group gained a Paste icon (direct paste) with the special paste and clear modes collapsed into one compact More picker, and scroll bars app-wide are now floating hairlines (2px, widening to 8px under the pointer) via the theme's ScrollStyle.
- **Recorded verification:** `cargo fmt` clean, `cargo clippy` with no warnings, all workspace tests passing including the three-size layout guard; the unused small_close and chip helpers were removed.

### 2026-12-21: tab strip slimmed - add button and notice moved out

- **AI-produced:** the previous tab-strip restructure had left the Add-sheet button and the large-range warning inside the strip's horizontal scroll, so on large files the long warning text ballooned the strip over the worksheet. The strip now contains only the tabs; the Add-sheet button (icon-only with a tooltip) and a compact "Large range truncated" notice (full text on hover) sit outside the scroll in the same row. Pixel census of a live frame: the cell canvas runs continuously from y~400 to y~680 at a 1195x700 window, the strip is a ~20px band, and the layout guard at 880x600/1024x700/1366x740 reports the grid top moved up to y=260-287 with nothing past the window.
- **Recorded verification:** `cargo fmt` clean, `cargo clippy` with no warnings, all workspace tests passing, and the pixel census above from the running app.

## What the student should be able to explain

- Why workbook bytes are treated as untrusted and how the parser caps and isolation work.
- Why the UI cannot execute shell commands, write arbitrary files, or reach the network.
- What data is stored versus excluded, and the SQLCipher key-file limitation.
- How scan progress, cancellation, partial results, and error states are derived from real events.
- How findings, confidence levels, limitations, and dependency resolutions avoid overclaiming certainty.
- How the egui UI boundary keeps all validation in Rust: the shell renders display-ready state and calls typed `AppState` methods, and never validates paths or authorizes actions itself.
- Which parts of the code were AI-assisted and how they were tested or changed.
