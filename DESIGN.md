# GridLoom Design System

This file is the visual and interaction contract for the GridLoom desktop app. It applies to every page, dialog, state, and future surface. The companion rules live in `SECURITY.md` (safety and privacy) and `AI_USAGE.md` (authorship disclosure).

## 1. Design read

GridLoom is a working instrument for people who inherit folders of business-critical spreadsheets. The interface should feel calm, exact, and inspectable: a dark navy navigation rail holding a bright, paper-like workspace where the workbook mark, status dots, and honest state panels do most of the explaining. Information density is medium: show the signal as numbers, bars, and buttons; let the user open the evidence.

Dials:

| Dial | Setting | Meaning |
|---|---|---|
| Visual ambition | 7/10 | Brand-led shell, workbook mark, purposeful data visuals |
| Text density | 4/10 | Short labels, numbers, visual states; long copy only inside evidence details |
| Motion | 3/10 | Short state transitions and one live-scan indicator, never decorative loops |
| Ornament | 2/10 | Hairline borders, flat panels, no glows, gradients, or left stripes |
| Radius | Subtle | 8px panels, 6px controls and chips; no pill-everything |
| Theme | Fixed light | Deep ink rail plus cool paper workspace; no theme toggle |

## 2. Identity from `assets/icon.svg`

The app icon is a rounded Excel-green tile holding a white workbook sheet with a folded corner and a green spreadsheet table. That mark supplies the whole palette and visual vocabulary.

- **Navy ink:** the rail and body ink. `#12202F` rail, `#23405A` selected rail item, `#13202D` body ink.
- **Workbook green:** the single accent. `#217346` fills and active states, `#1B5E3A` hover, `#E7F3EA` selected surfaces, `#C6E0D2` accent borders, `#164A2E` accent text.
- **Paper mist:** the workspace. `#F1F4F7` canvas, `#FFFFFF` panels, `#E9EEF3` inset areas and tracks.
- **Status tones** keep the tinted-background plus dark-ink pairs defined in section 3.

Logo usage:

- Sidebar brand row: 28px mark drawn with painter primitives next to the wordmark.
- Onboarding hero: 64px mark.
- Window and taskbar icon: rasterized from `assets/icon.png` (512px, generated from the same geometry as the SVG).
- Never recolor, rotate, add glow, or place the icon on a busy photograph.

Motifs:

- **Segmented strip:** a single horizontal bar showing real proportions (file outcomes, severity mix), always paired with labels and counts.
- **Thread rail:** connected stage nodes for scan progress, drawn with 2px lines and filled nodes for completed or active states.
- **Workbook mark in empty states:** the 28px to 64px workbook tile, not emoji or stock illustrations.
- **Status dots:** small colored dots beside statuses, always paired with a text label.

## 3. Color tokens

All text and meaningful indicator colors meet WCAG AA contrast on their stated surfaces. Ratios below were checked with the antislop contrast script.

| Token | Value | Use | Contrast check |
|---|---|---|---|
| `canvas` | `#F1F4F7` | Workspace background | `#13202D` on canvas 14.9:1 |
| `surface` | `#FFFFFF` | Panels, dialogs, inputs | `#13202D` on surface 16.5:1 |
| `surface-alt` | `#F6F8FB` | Inset rows, detail blocks | `#4C5D6E` on alt 6.3:1 |
| `surface-sunken` | `#E9EEF3` | Tracks, dividers, skeleton strips | decorative |
| `border` | `#D6DFE8` | Hairline panel and row borders | decorative |
| `border-strong` | `#B8C5D3` | Input and secondary button borders | decorative |
| `ink` | `#13202D` | Headings and body text | 16.5:1 on white |
| `ink-muted` | `#4C5D6E` | Secondary copy and captions | 6.8:1 on white, 6.1:1 on canvas |
| `ink-soft` | `#5C6C7C` | Disabled-adjacent labels, non-critical metadata | 5.3:1 on white |
| `rail` | `#12202F` | Navigation rail | text `#F2F7FC` 15.3:1 |
| `rail-raised` | `#1B2E41` | Rail hover and brand tile backing | `#A9BCCF` 7.1:1 |
| `rail-active` | `#23405A` | Selected navigation item | `#FFFFFF` 10.8:1 |
| `rail-ink` | `#F2F7FC` | Rail primary text | 15.3:1 on rail |
| `rail-muted` | `#A9BCCF` | Rail secondary text | 8.5:1 on rail |
| `accent` | `#217346` | Primary button fill, active accents, mark green | `#FFFFFF` on accent 5.8:1 |
| `accent-hover` | `#1B5E3A` | Primary hover | `#FFFFFF` 7.7:1 |
| `accent-ink` | `#164A2E` | Accent text on light surfaces and on accent-soft | 10.2:1 on white, 9.0:1 on `#E7F3EA` |
| `accent-soft` | `#E7F3EA` | Selected row, active chip, success ribbon | `#164A2E` 9.0:1 |
| `accent-border` | `#C6E0D2` | Accent panel borders | decorative |
| `running` | `#35618F` | Running status and in-process indicators | 6.4:1 on white |
| `focus` | `#1F6FB2` | Focus outline on light surfaces | >3:1 against white |
| `danger` | `#9E2626` | Destructive button fill | `#FFFFFF` 7.6:1 |
| `danger-text` | `#7A1515` | Error text on light | 10.8:1 on `#FBEAEA` |
| `danger-bg` | `#FBEAEA` | Error ribbon | `#7A1515` 9.3:1 |
| `warning-text` | `#5A4700` | Warning text | 8.1:1 on `#FBF3D9` |
| `warning-bg` | `#FBF3D9` | Partial or caution ribbon | `#5A4700` 8.1:1 |
| `ok-text` | `#1F4E2D` | Success text | 8.4:1 on `#E7F3EA` |
| `ok-bg` | `#E7F3EA` | Completed or resolved ribbon | `#1F4E2D` 8.4:1 |

Status and severity tones use a tinted background, a darker border, a dark ink, and a small colored dot. Text labels always accompany color. Tone keys map to both badges and bars:

- `critical`: deep red ink on pale red
- `high`: burnt orange ink on pale cream
- `medium`: ochre ink on pale straw
- `low`: steel blue ink on pale blue
- `info`: slate ink on pale slate
- `running`: steel blue ink on pale blue
- `completed`, `parsed`, `resolved`: green ink on pale green
- `partial`, `ambiguous`: brown ink on pale straw
- `failed`, `unresolved`: red ink on pale red
- `cancelled`, `unsupported`, `skipped`, `pending`: slate ink on pale slate

## 4. Typography, spacing, and shape

Font: the egui system sans, with monospace reserved for paths, rule IDs, hashes, and code-like values. Minimum text size is 10.5px (tile sublines only); body copy is 13px. Headings use weight 700; actions use weight 600.

| Role | Size | Weight | Use |
|---|---|---|---|
| `caption` | 11px | 400 | Tile labels, table headers, metadata |
| `small` | 12px | 400 | Supporting facts, status lines, table cells |
| `body` | 13px | 400 | Standard copy and button labels |
| `section` | 13.5px | 700 | Panel and card titles |
| `title` | 17px | 700 | Page titles |
| `hero` | 21px | 700 | First-launch headline |
| `metric` | 20px | 700 | Stat tile numerals |

Spacing scale: 4, 6, 8, 10, 12, 16px. Cards use 12px padding (10px in table cards) and 8 to 10px gaps between sections. Controls are 28px tall and chips 24px tall: a compact desktop density, user-directed; table rows are 22px.

Radii: 8px for cards and panels, 6px for buttons, inputs, and filter chips, full-round only for status dots.

Shadows: none. Panels sit flat on the canvas; the modal scrim, not a shadow, separates dialogs. No glows, inner shadows, or colored shadows.

## 5. Motion

Motion explains state change; it never performs fake activity.

- Duration: 120ms for hover and press color changes, 180ms for selected navigation and panel entrance fades, 240ms for progress width and stage transitions, 900ms for the single live-scan pulse.
- Easing: `ease-out` for entrances and width changes, `ease-in-out` for the live-scan pulse.
- Allowed loops: only the indeterminate scan indicator and the active scan stage pulse, and only while a scan is actually running. Nothing idles on static pages.
- No animated counters, no parallax, no infinite ambient motion on onboarding, no marquee text.
- egui animations run through `animate_bool_with_time` and are gated by their state (hover, selection, live scan). egui does not currently gate on the OS reduced-motion preference; this upstream limitation is recorded in `README.md`, not hidden.

## 6. Component contracts

- `Button`: egui custom button with `primary`, `secondary`, `quiet`, and `danger` variants plus quiet-danger for row-level delete. Height 28px, 12px horizontal padding, 6px radius, animated hover and pressed fills, visible 2px focus ring, disabled fill with readable text. Label from text; Enter and Space activate a focused button.
- `NavButton`: 30px navigation row on the rail with a drawn glyph, label, optional live count badge, selected fill (`rail-active`), hover fill (`rail-raised`), and focus ring. Selected state is expressed by fill plus a small endpoint dot and lighter text, not by color alone.
- `Panel`: flat white surface, 1px `border` stroke, 8px radius, 12px padding, no shadow. Used for grouped content, never as a wall of identical tiles.
- `Ribbon`: tinted state band for partial scans and failures: pale tone background, tone border, short heading and body, no left border stripe.
- `Chip`: 24px toggleable filter with a real count; selected state uses `accent-soft` fill, `accent-border` stroke, and `accent-ink` text.
- `StatTile`: white tile with a 20px numeral, optional 10.5px qualifier line, and an 11px label. Numbers come from real scan totals only.
- `MixBar`: horizontal bar with real proportions. Zero-count rows stay dim; if every count is zero, an explicit zero note is shown.
- `ThreadSteps`: horizontal stage rail with filled nodes for completed or active stages, hollow nodes for upcoming ones, and a text label per stage.
- `Modal`: dark scrim (`#0E1622` at 190 alpha), centered surface, Escape closes, destructive dialog forwards focus to Cancel.
- Inputs: egui `TextEdit` with a visible label beside or above it and hint text when empty; read-only paths render as monospace text. Disabled states are real.
- Tables and lists: hairline separators, 22px rows, painter-drawn headers sharing the row x offsets, status dots with text labels, explicit filtered-empty rows.

## 7. Low-text page patterns

- **Page header:** title plus at most one short subtitle sentence. Actions sit on the right; a page has one primary action.
- **Overview:** visual report. Header carries the project name, path, Refresh, and Run scan. A completed scan shows a status dot line, five stat tiles (workbooks, parsed, findings, formulas, graph edges), a partial ribbon when applicable, and one severity bar card whose header holds the next-step button. Long explanations live behind finding details.
- **Scan progress:** one compact card: stage title with live count, determinate bar only when files seen is above zero, current relative path in monospace, the four-stage thread rail, and Cancel. Cancel turns into a disabled state while cancellation is requested.
- **Projects:** first run shows the compact hero (workbook mark, headline, three numbered steps, one CTA). With projects, rows carry a status dot, name, monospace path, meta line, and Open and Delete actions. Create project opens an inline panel.
- **Workbooks:** header with a path filter field, a count line, and a virtualized table (path, format, status dot, sheets, formulas, size). An explicit filtered-empty row when nothing matches.
- **Findings:** severity chips with counts plus a text filter, then a virtualized table (severity dot, rule, category, location, explanation) and a detail card with evidence, explanation, why it matters, recommendation, and limitations. Confidence label is part of the detail meta line.
- **Dependencies:** resolution chips with counts, a count and truncation line, and a virtualized table (source workbook, sheet, target kind, target, resolution dot, refs). An explicit filtered-empty row.
- **Settings / Privacy:** storage facts (version, size, status, database path), three short privacy lines with dots plus the limits sentence, and a danger zone with confirmed deletion.
- **Dialogs in the current shell:** delete confirmation only, with Escape close and accessible button roles. About, Guide, and CSV preview dialogs are not yet part of the egui shell; any future dialog keeps one primary action and minimal copy.

## 8. Onboarding and empty states

First launch (no projects on disk): the compact hero with the workbook mark, the headline "Inspect workbooks without running them", one subline, three numbered steps, the "Add your first project" CTA, and the local-only note. The inline create panel appears in place; creating a project opens its Overview.

The multi-step setup wizard and the four-page Guide dialog from the Slint shell are not yet ported; the hero and the privacy card carry their essential content. Do not reintroduce them as decorative steps without real content.

Overview with no runs yet: a single card ("No scans yet") with the one-line read-only assurance. The header Run scan button is the primary action.

## 9. Accessibility and copy rules

- Contract:
  - Every interactive control is keyboard reachable with visible focus and has a role, label, and enabled state.
  - Enter and Space activate buttons; Escape closes dialogs.
  - Icon-only controls are avoided; where unavoidable they need an accessible label and tooltip.
  - Status never relies on color alone: labels, counts, and shapes always accompany tone colors.
  - Body text meets WCAG AA contrast on its surface. Placeholder text is not the only label.
  - Text wraps or elides with full evidence available in details; paths use word wrap.
  - Modals are FocusScopes and do not hide the window title or close path.
- Copy rules:
  - No em dash characters anywhere in UI copy, documentation, or code comments.
  - Sentence case for labels and headings. Short verbs for actions: "Run scan", "Open findings", "Add project".
  - Numbers and counts are rendered from real state. Never show invented counts, invented percentages, or fake progress.
  - Say what happened and what to do next: "No stored report yet" with "Go to overview", not "Something went wrong".
  - Do not call a scan safe, healthy, clean, or certified. A missing finding is not proof of safety.
  - Do not use exclamation marks, hype, or anthropomorphic assistant language.
  - Workbook-derived strings are rendered as literal text, never interpreted as markup.

## 10. Hard "never" list for future UI work

- No raw formula text, cell values, VBA source, or absolute report paths shown or stored by default.
- No command that executes workbook content or opens workbook targets.
- No network calls, update checks, telemetry, or remote assets in the scanning engine or UI.
- No fake progress, invented percentages, fake sample findings, or decorative data in a real project.
- No generic marketing dashboard layout, identical card grid, gradient buttons, glows, left-stripe callouts, or giant numbers without context.
- No dead controls, placeholder navigation items, or "coming soon" tabs. Every visible control works.
- No marketing or CS50x claims outside `AI_USAGE.md`. Product documentation describes only what the code does.
- Any change to the UI boundary, exports, persistence, or workbook parsing must be reviewed against `SECURITY.md`.
