# GridLoom Design System

This file is the visual and interaction contract for the GridLoom desktop app. It applies to every screen, dialog, state, and future surface. Companion rules live in `SECURITY.md` (safety and privacy) and `AI_USAGE.md` (authorship disclosure). Product context lives in `PRODUCT.md`.

## 1. Design read

Reading this as: a desktop Operate tool for one person inheriting a folder of business-critical spreadsheets, built as a calm instrument in the workbook-green identity, dial ENERGY 2 / RHYTHM 2 / MOTION 2.

The interface is a master-detail shell, not a tabbed site:

- **Project library (left, default 192px, resizable 168–280px).** Brand, New project, project search (placeholder text one step dimmer than secondary copy), the project list, and a quiet footer (Settings, How it works, About). This is the only global navigation. Multiple projects are managed here: search filters by name or path, each row shows scan status and finding count, and deletion lives on the row. The workspace beside it always keeps the majority of the width.
- **Window and titlebar.** The window is borderless with the app-drawn titlebar band (38px, exact height, no flow layout inside it: brand, drag region and controls get explicit rects so nothing clips). It opens at the compact default (1024×700 logical, capped to stay clearly smaller than the desktop at any display scale) and un-maximizing always returns to that same default; maximize fills the monitor. The minimum window is 360×560 so the compact/touch layouts below 760px (see the compact-shell bullet in section 7) are reachable on desktop and on phones. The band keeps 8px side breathing room; the three window controls are 26px **circles** with round hover and press fills, the close control turns red on hover, 4px apart, 8px from the right edge - the same inset family as the vertical padding, so corners are balanced. The wordmark reads **Grid** in accent green, **Loom** in rail text; no project or folder name repeats there.
- **Overview evidence bars** are the single summary: the run-status line, the partial-scan ribbon, and the stat tiles above the bars are removed (the bars carry their own actions). Severity legends list every severity at zero as a counted indicator, dimmed, never hidden; file-outcome bars keep skipping zero-width segments.
- **Section header actions** (filter, Repair damaged files) live in the row above the table, never inside it, so action buttons can never disturb the table layout.
- **Workspace (main).** Exists only inside an open project. A header (project name, path, status, Refresh, Run scan) and a **segmented control** (Overview, Workbooks) that belongs to the project, not the app — plain labels, no count chips, no badges. There is no global tab bar and no blocked or dimmed navigation: sections that need a project simply do not exist until one is open.
- **Results live with the file.** The separate Findings and Links tabs are gone. Each workbook's detail card carries everything about that file in one place: status, sheets, coverage, **Issues found here** (severity dot, rule id, sheet · cell, the plain explanation and why it matters), **Links** (uses / used by, one line each with resolution), then the actions (Open in editor, Save a copy, Repair a copy). A file with no findings says so, with the reminder that a missing finding is not proof of safety.
- **Launch flow.** No splash delay and no welcome gate. Launch opens the most recently used project on its Overview. With no projects on disk, the workspace shows the first-run panel (findings of the flow in one visual, one primary action). Onboarding is taught by empty states in context, never by a tour that points at controls or narrates clicks. Help is user-opened from the library footer.

Why each choice, in one line:

- Sidebar library: managing several folders is the recurring job, so it stays visible while evidence is read.
- Segmented control inside the project: the four sections are one project's views, not four apps.
- No launch animation: the app is opened daily; delay reads as slowness, not polish.
- Help dialog on demand: guidance the user asks for beats guidance imposed at them.

## 2. Identity from `assets/icon.svg`

The app icon is a rounded Excel-green tile holding a white workbook sheet with a folded corner and a green spreadsheet table. That mark supplies the palette and the one recurring motif: **the sheet and its segmented rows**.

- **Dark ink workspace.** Canvas `#10141A`, panels `#161C24`, sunken tracks `#0B0E13`, library rail `#0A0D12` (one step darker than canvas so the shell has depth without shadows).
- **Workbook green, the single accent.** `#2E7D4F` fills, `#266A43` hover, `#1B2B20` selected surfaces, `#2E5538` accent borders, `#7CCF9B` accent text on dark. Green appears at the key moment only: primary action, selection, resolved/completed state.
- **Status tones** are bright dots plus matching text on dark, listed in section 3. Never color alone.

Logo usage: 28px in the library brand row, 72px on the first-run panel, 48px in About, rasterized `assets/icon.png` for the window icon. Never recolored, rotated, or given a glow.

Motifs (each carries information, none is decoration):

- **Segmented strip:** one bar showing real proportions (severity mix, file outcomes), segments separated by 3px gaps, always with a dot, label, and count legend.
- **Stage rail:** connected nodes for the four scan stages; done, current, and upcoming are three shapes, not three colors.
- **Sheet illustration in empty states:** a drawn workbook sheet with table rows, sized to the state. It says "workbook" in the product's own vocabulary.
- **Status dot plus label:** dot, word, and count travel together everywhere.

## 3. Color tokens

All text meets WCAG AA on its stated surface. Body text is never below 4.5:1.

| Token | Value | Use |
|---|---|---|
| `canvas` | `#10141A` | Workspace background |
| `surface` | `#161C24` | Panels, dialogs, inputs |
| `surface-raised` | `#1B222C` | Hover fill, selected segment, floating toast fill |
| `surface-sunken` | `#0B0E13` | Tracks, segmented control trough, table headers |
| `border` | `#2A3340` | Hairline panel and row borders |
| `border-strong` | `#3B4655` | Input and secondary button borders |
| `ink` | `#E6ECF3` | Headings and body text (14.4:1 on surface) |
| `ink-muted` | `#8FA3B8` | Secondary copy and captions (6.6:1 on surface) |
| `ink-soft` | `#7C8EA2` | Metadata, paths (5.1:1 on surface) |
| `rail` | `#0A0D12` | Library sidebar |
| `rail-hover` | `#151C25` | Library row hover |
| `accent` | `#2E7D4F` | Primary fill, active accents (white text 5.0:1) |
| `accent-hover` | `#266A43` | Primary hover |
| `accent-ink` | `#7CCF9B` | Accent text on dark (9.2:1 on surface) |
| `accent-soft` | `#1B2B20` | Selected row, selected chip (accent-ink 8.0:1) |
| `accent-border` | `#2E5538` | Accent panel borders |
| `running` | `#7EB3E8` | Running state (>6:1 on surface) |
| `focus` | `#6FBFE0` | 2px focus ring on every control |
| `danger` | `#C73840` | Destructive fill (white text 5.2:1) |
| `danger-text` / `danger-bg` | `#FFB3B6` / `#2B1416` | Error text on error ribbon (10.2:1) |
| `warning-text` / `warning-bg` | `#FFE08B` / `#2B220E` | Partial scan ribbon (12.2:1) |

Severity and status tones (dot plus text, always paired): critical `#F2666B`, high `#F78D3A`, medium `#E3B34D`, low and running `#7EB3E8`, info and pending `#8FA3B8`, completed and resolved `#7CCF9B`, partial and ambiguous `#E3B34D`, failed and unresolved `#F2666B`.

## 4. Typography, spacing, shape

Font: the egui system sans; monospace only for paths, rule IDs, and locations (data, not costume). Sentence case everywhere. No tracked-out uppercase labels.

| Role | Size | Weight | Use |
|---|---|---|---|
| `caption` | 10.5px | 400 | Table headers, meta lines |
| `small` | 11.5px | 400 | Supporting facts, table cells, chips |
| `body` | 12.5px | 400 | Copy, controls |
| `section` | 13px | 700 | Card titles |
| `title` | 18px | 700 | Project name, page headings |
| `first-run` | 22px | 700 | First-run headline only |
| `metric` | 20px | 700 | Stat numerals |

Spacing scale: 4, 8, 12, 16, 20, 24px. More space above a heading than below it. Content padding 24px; card padding 16px (table cards 8px vertical); section gaps 16px; control rows on a 4px rhythm. Buttons 32px tall (30px segmented and chip rows), 12px horizontal padding, icon 16px with 6px gap when present. Table rows 30px.

Radii: 10px panels and cards, 8px rows, 7px controls and chips, full-round only for status dots. **No pill-everything.**

Elevation: panels sit flat. A shadow exists only on elements that float above the page (toasts, dialogs): offset `[0, 6]`, blur 18, black at ~35%. No glows, no gradients, no left-edge stripes, no background grid. The spreadsheet grid appears only as content (the sheet illustration and the mark's table), where it is the subject, not texture.

**Text fit rule:** every single-line text that can exceed its container (project names, paths, table cells, current file during scan) is elided to its column width with an ellipsis, and the full value is available by hover tooltip. Columns share one width solver between header and rows, so headers and cells align at every window width, including the 920px minimum.

## 5. Motion

Motion explains state change; it never performs fake activity and never loops on a static page. All entrances are ease-out from an already-visible state (never scale 0, never ease-in).

| Element | Motion | Duration |
|---|---|---|
| Button hover, press | Fill eases; pressed state scales the rect to 0.97 about its center | 100ms / 60ms |
| Library rows, segments, chips | Hover and selection fills ease; selection is fill plus border plus text weight | 150ms |
| Screen and section change | Content fades in rising 8px (opacity plus offset, simultaneous) | 220ms |
| Finding detail | Same 180ms fade-rise when a selection is made; cleared selections vanish with the state | 180ms |
| Toasts | Enter from bottom-right with 16px rise and fade; exit 200ms to the same edge; a hairline countdown shows remaining life; click or the close button dismisses with the exit motion | 280ms in, 200ms out |
| Scan progress | Bar width eases to the real count; the active stage node pulses only while a scan runs | 220ms ease |
| Dialogs | egui Modal fade | framework |

Allowed loops: the indeterminate scan indicator and the active stage pulse, only while a scan is actually running. Nothing pulses to attract attention. egui does not gate on the OS reduced-motion preference in this build; that limitation is recorded in `README.md`, not hidden.

Keyboard-initiated changes (number keys, Escape) get no entrance animation beyond the selection fill, because they are used too often to tolerate delay.

## 6. Component contracts

- `Button`: primary, secondary, quiet, danger, quiet-danger, each with optional 16px line icon. 32px tall, 7px radius, hover fill, 0.97 press scale, 2px focus ring, readable disabled state. Enter and Space activate.
- `IconButton`: 28px quiet square for row delete and dialog close. Icon color rises to the danger tone on hover for destructive actions. Always has a tooltip.
- `LibraryRow`: 58px row, status dot, name (strong, elided), path (mono, elided), meta line (status, time, findings count). Selected is fill plus border; hover is fill. Delete appears on hover or selection. The whole row is one click target; single click opens.
- `SegmentedControl`: sunken trough, 30px segments with icon, label, and live count badge where the count is decision-relevant (Workbooks, Findings). Selected segment is raised fill plus accent border plus full-strength text. Number keys 1 to 4 switch sections when no text field or dialog has focus.
- `Panel`: flat surface, 1px border, 10px radius, 16px padding. Grouped content only, never a wall of identical tiles. Tables sit in panels and scroll internally to the remaining window height; page content never exceeds the window.
- `StatTile`: label, 20px numeral, one qualifier line. Silent until hovered (border warms, chevron appears); tiles that navigate say so by cursor and chevron.
- `MixBar`: segments with 3px gaps sized by real counts; zero-count entries are omitted and the legend follows with dot, label, count. An all-zero scan shows the empty track and the honesty sentence.
- `StageRail`: four equal columns; node, connector, and centered label per stage. Done nodes carry a check, the current node pulses (scan running only), upcoming nodes are hollow.
- `Chip`: toggleable filter with a real count and a severity or resolution dot. Selected is accent-soft fill, accent border, accent-ink text.
- `Toast`: floating card, status icon in a filled disc, wrapped message, close button, countdown hairline. Maximum four stacked; oldest exits first.
- `Modal`: scrim, centered surface, Escape closes, focus starts in the first field, destructive dialogs focus Cancel. One primary action per dialog.
- `Table`: header row on the sunken fill, 30px rows, hairline separators, hover fill, numeric columns right-aligned, every text cell elided to its column. Filtered-empty rows are explicit and offer to clear the filter.
- `Ribbon`: tinted state band (partial, failed, cancelled) with an icon, one title line, one sentence, and the one action that resolves it. No left stripe.

## 7. Page patterns

- **First run (no projects):** library shows the empty list line. Workspace centers a 560px column: mark, one headline, one sentence, a three-stage flow rail (folder, scan, report) drawn as icon badges on a connector line, one primary action ("Add your first project"), one quiet action ("How scanning works"), one privacy line. No numbered steps, no click instructions.
- **Create project:** modal dialog, name field focused, folder picker with the chosen path in a sunken readout, inline validation error, Cancel and Create project. Success opens the new project's Overview and confirms with a toast.
- **Overview, never scanned:** one panel with the sheet illustration, "No scans yet for {name}", the read-only assurance in one line, primary "Run first scan", and three quiet fact chips (Read-only, Local only, Structure only). The empty state is the onboarding.
- **Overview, scanned:** ribbons first when partial or failed; four stat tiles; severity and file-outcome bars side by side (stacked under 980px); scan limits collapse to one caption line. The header keeps the one primary action (Run scan / Scan again).
- **Scanning:** progress panel with stage title, count or spinner, eased bar, current file (mono, elided), stage rail, Cancel. Switching sections during a scan is allowed; progress lives in the header status.
- **Workbooks / Findings / Dependencies:** count line and search on one toolbar row; filter chips where filters exist; table in a panel. Findings use master-detail: the table keeps 340px on its right for the selected finding's detail (evidence, explanation, why it matters, recommendation, limitations) when the window is wide enough, stacked below otherwise. No scan results yet renders the same honest empty panel as Overview with a Run scan action, not a dead table.
- **Settings:** storage facts (version, size, status, database path elided with tooltip), three short privacy lines with check icons, scan limits. Project deletion is not repeated here; it lives on the library row where the project is.
- **Workbook detail card:** selecting a workbooks row opens it below (the table yields half its height so the card stays on screen). Header: file name at 14px semibold, the status as a soft tone-filled pill, then one quiet fact line (format, size, modified). Actions sit directly under the header, above the fold. Sections follow in reading order, each a bold header with its count: Issues (count colored by the worst severity; one block per finding - severity word in its color, cell location in mono, the explanation, and why it matters), Sheets (chips with formula counts and hidden state), Scan notes (the coverage sentences without rule-code prefixes or file counts), Connections (a colored verdict line - all found / N not found - then the file list). A file with no findings says so calmly. The copy limitation is disclosed where the copy is made (the editor and the save flow), not repeated here.
- **Editor:** dedicated screen shaped like Excel's editing surface. Toolbar: Back, Quick Access Undo/Redo, file name (elided), an "edited" dot while changes exist, Save a copy (Ctrl+S opens the same dialog). Ribbon tabs (Home, Insert, Data, View) over one horizontally scrollable group row: Clipboard (Cut, Copy, Paste menu with Paste/Values/Formats/Transposed, Undo, Redo, Clear menu), Font (family and size dropdowns, B/I/U, Borders), Fill and Font color palettes, Alignment (Left/Center/Right, Wrap text, Merge/Unmerge), Number (format dropdown, % and $ quick buttons), Editing (AutoSum, Fill Down/Right, Sort A to Z / Z to A, Find, Replace); Insert (rows/columns insert and delete, sheet add/duplicate/move/hide/tab color, function insertion into the formula bar); Data (sort, remove duplicates, find and replace, clear contents, Text to Columns by delimiter); View (Formulas toggle, Gridlines toggle, zoom -, %, +, Freeze panes/Unfreeze, AutoFit/Reset column widths). Every ribbon control acts on the live grid or says why it cannot (selection required); formulas are never evaluated by the app. Name Box left of the formula bar accepts a typed reference (B2, A1:D5) and Enter jumps to it. Cells edit in place: double-click or F2 types into the cell, typing starts a fresh edit, Delete clears, Enter commits and steps down, Escape discards; the formula bar always shows the raw text, and the Formulas toggle switches the grid between the file's cached results and the raw formulas. Keyboard model mirrors Excel: arrows, Shift+arrows extend, Ctrl+arrows jump to the data edge, Tab/Shift+Tab commit-and-move, Home/End and Ctrl+Home/End, PageUp/PageDown, Ctrl+A selects the used range, Ctrl+C/X/V clipboard, Ctrl+B/I/U format toggles, Alt+= AutoSum, Ctrl+F find, Ctrl+H replace. Find shows match count and highlights; Replace rewrites text values only, never formula sources. Grid: column letters (click selects the column, drag resizes, double-click auto-fits), row numbers (click selects the row, double-click hides/shows), selection and range highlight, formatted fills/borders/alignment through each cell's number format, merges whose covered cells select their top-left anchor, frozen rows pinned above the scrolling body, hidden rows and columns collapsed, truncated-range warning. Automatic text color adapts to fill luminance (dark ink on light fills; explicit FF000000 fonts count as automatic) so styled cells from any writer stay readable on the dark canvas. Sheet tabs sit in a scrollable row (add sheet, double-click to rename inline, x to remove with a confirmation when the sheet holds rows - at least one sheet stays). Status bar: selection address with Sum, Average, Min, Max, and numeric count (or cell count), sheet name and count, and zoom controls. One disclosure line states the copy limitation (values, formulas, and basic formatting are kept; charts, images, macros, conditional formatting, and data validation are not carried; the .xlsm note is explicit) and that the source file is never modified. Leaving with unsaved edits asks Discard edits / Keep editing. Saving always goes through a save dialog and an overwrite confirmation.
- **Compact and touch shells (below 760px):** the library becomes a drawer opened from the titlebar toggle, the central margin shrinks to 10px, buttons grow to 40px targets, the workspace header stacks its actions under the title, the workbooks table shows Path/Status/Size only, and the editor uses taller grid rows with horizontally scrolling ribbon and sheet tabs. The window minimum is 360x560 so compact layouts are reachable and testable on desktop; tables keep one shared width solver and elide to their columns at every size. Native Android/iOS packages are packaging work (toolchains, system pickers), not separate layouts: the same shell serves every width.
- **How it works:** a short dialog with four icon rows (add a folder, run a scan, read findings, check links), each one line, opened from the library footer and first run. It teaches the model, not the mouse.

## 8. Accessibility and copy rules

- Every interactive control is keyboard reachable with a visible 2px focus ring, a role, a label, and an honest enabled state. Enter and Space activate; Escape closes dialogs; number keys switch sections inside a project.
- Icon-only controls carry tooltips. Status is never color alone: dot, word, and count travel together.
- Body text meets WCAG AA on its surface; placeholder text is never the only label.
- Sentence case. Short verb labels: "Run scan", "Scan again", "New project", "Choose folder". No exclamation marks, no hype, no em dash characters anywhere in UI copy, documentation, or code comments.
- Numbers come from real state only. Parallel truths stay parallel: findings are structural hints with confidence and limitations, never verdicts. Never call a scan safe, healthy, or clean.
- Say what happened and what to do next: "No scan results yet" plus the Run scan action, "No workbooks match the filter" plus Clear filter.
- Workbook-derived strings render as literal text, never markup.

## 9. Hard "never" list for future UI work

- No global tab bar, blocked or dimmed navigation, click-coach tours, pulsing "click here" rings, "where to click" copy, or artificial launch delays.
- No raw formula text, cell values, VBA source, or absolute report paths shown or stored by default.
- No command that executes workbook content or opens workbook targets.
- No network calls, update checks, telemetry, or remote assets.
- No fake progress, invented percentages, sample findings, or decorative data.
- No gradient buttons, glows, left-stripe callouts, pill-everything, or hero-metric templates.
- No dead controls or "coming soon" navigation. Every visible control works.
- No marketing or CS50x claims outside `AI_USAGE.md`.
- Any change to the UI boundary, exports, persistence, or workbook parsing is reviewed against `SECURITY.md`.
