# GridLoom Design System

This file is the visual and interaction contract for the GridLoom desktop app. It applies to every page, dialog, state, and future surface. The companion rules live in `SECURITY.md` (safety and privacy) and `AI_USAGE.md` (authorship disclosure).

## 1. Design read

GridLoom is a working instrument for people who inherit folders of business-critical spreadsheets. The interface should feel calm, exact, and inspectable: a dark ink workspace with green accent highlights where the workbook mark, status dots, and honest state panels do most of the explaining. Information density is medium: show the signal as numbers, bars, and buttons; let the user open the evidence.

Dials:

| Dial | Setting | Meaning |
|---|---|---|
| Visual ambition | 7/10 | Brand-led shell, workbook mark, purposeful data visuals |
| Text density | 4/10 | Short labels, numbers, visual states; long copy only inside evidence details |
| Motion | 3/10 | Short state transitions and one live-scan indicator, never decorative loops |
| Ornament | 2/10 | Hairline borders, flat panels, no glows, gradients, or left stripes |
| Radius | Subtle | 8px panels, 6px controls and chips; no pill-everything |
| Theme | Fixed dark | Deep ink workspace, green accent highlights; no theme toggle |

## 2. Identity from `assets/icon.svg`

The app icon is a rounded Excel-green tile holding a white workbook sheet with a folded corner and a green spreadsheet table. That mark supplies the whole palette and visual vocabulary.

- **Dark ink:** the workspace. `#10141A` canvas, `#161C24` panels, `#0B0E13` inset areas and tracks, `#1B222C` hover.
- **Workbook green:** the single accent. `#2E7D4F` fills and active states, `#266A43` hover, `#1B2B20` selected surfaces, `#2E5538` accent borders, `#7CCF9B` accent text on dark.
- **Rail:** near-black `#0C0F14` with `#1F623D` selected item and `#EDF2F7` text.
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
| `canvas` | `#10141A` | Workspace background | `#E6ECF3` on canvas 15.5:1 |
| `surface` | `#161C24` | Panels, dialogs, inputs | `#E6ECF3` on surface 14.4:1 |
| `surface-alt` | `#1B222C` | Hover fill, raised rows | decorative |
| `surface-sunken` | `#0B0E13` | Tracks, dividers, bar tracks | decorative |
| `border` | `#2A3340` | Hairline panel and row borders | decorative |
| `border-strong` | `#3B4655` | Input and secondary button borders | decorative |
| `ink` | `#E6ECF3` | Headings and body text | 14.4:1 on surface |
| `ink-muted` | `#8FA3B8` | Secondary copy and captions | 6.6:1 on surface, 7.1:1 on canvas |
| `ink-soft` | `#7C8EA2` | Disabled-adjacent labels, non-critical metadata | 5.1:1 on surface |
| `rail` | `#0C0F14` | Navigation rail | text `#EDF2F7` on rail >15:1 |
| `rail-raised` | `#151A22` | Rail hover and brand tile backing | decorative |
| `rail-active` | `#1F623D` | Selected navigation item | `#EDF2F7` 6.5:1 |
| `rail-ink` | `#EDF2F7` | Rail primary text | >15:1 on rail |
| `rail-muted` | `#8FA3B8` | Rail secondary text | 6.6:1 on rail |
| `accent` | `#2E7D4F` | Primary button fill, active accents, bar green | `#FFFFFF` on accent 5.0:1 |
| `accent-hover` | `#266A43` | Primary hover | `#FFFFFF` >5:1 |
| `accent-ink` | `#7CCF9B` | Accent text on dark surfaces and on accent-soft | 9.2:1 on surface, 8.0:1 on `#1B2B20` |
| `accent-soft` | `#1B2B20` | Selected row, active chip, success ribbon | `#7CCF9B` 8.0:1 |
| `accent-border` | `#2E5538` | Accent panel borders | decorative |
| `running` | `#7EB3E8` | Running status and in-process indicators | >6:1 on surface |
| `focus` | `#6FBFE0` | Focus outline on dark surfaces | >3:1 against surface |
| `danger` | `#C73840` | Destructive button fill | `#FFFFFF` 5.2:1 |
| `danger-text` | `#FFB3B6` | Error text on dark | 10.2:1 on `#2B1416` |
| `danger-bg` | `#2B1416` | Error ribbon | `#FFB3B6` 10.2:1 |
| `warning-text` | `#FFE08B` | Warning text | 12.2:1 on `#2B220E` |
| `warning-bg` | `#2B220E` | Partial or caution ribbon | `#FFE08B` 12.2:1 |
| `ok-text` | `#7CCF9B` | Success text | 8.0:1 on `#1B2B20` |
| `ok-bg` | `#1B2B20` | Completed or resolved ribbon | `#7CCF9B` 8.0:1 |

Status and severity tones use bright dots and matching text on dark surfaces, always paired with a text label. The severity bar and legend use the same tones:

- `critical`: bright red `#F2666B`
- `high`: orange `#F78D3A`
- `medium`: ochre `#E3B34D`
- `low`: steel blue `#7EB3E8`
- `info`: slate `#8FA3B8`
- `running`: steel blue `#7EB3E8`
- `completed`, `parsed`, `resolved`: green `#7CCF9B`
- `partial`, `ambiguous`: ochre `#E3B34D`
- `failed`, `unresolved`: bright red `#F2666B`
- `cancelled`, `unsupported`, `skipped`, `pending`: slate `#8FA3B8`

## 4. Typography, spacing, and shape

Font: the egui system sans, with monospace reserved for paths, rule IDs, hashes, and code-like values. Minimum text size is 10px (tile sublines only); body copy is 12.5px. Headings use weight 700; actions use weight 600.

| Role | Size | Weight | Use |
|---|---|---|---|
| `caption` | 10.5px | 400 | Tile labels, table headers, metadata |
| `small` | 11.5px | 400 | Supporting facts, status lines, table cells |
| `body` | 12.5px | 400 | Standard copy and button labels |
| `section` | 12.5px | 700 | Panel and card titles |
| `title` | 15px | 700 | Page titles |
| `hero` | 17px | 700 | First-launch headline |
| `metric` | 16px | 700 | Stat tile numerals |

Spacing scale: 4, 6, 8, 10, 12, 16px. Cards use 12px padding (10px in table cards) and 8 to 10px gaps between sections. Controls are 28px tall and chips 24px tall: a compact desktop density, user-directed; table rows are 22px.

Radii: 8px for cards and panels, 6px for buttons, inputs, and filter chips, full-round only for status dots.

Shadows: none. Panels sit flat on the canvas; the modal scrim, not a shadow, separates dialogs. No glows, inner shadows, or colored shadows.

## 5. Motion

Motion explains state change; it never performs fake activity.

- Duration: 120ms for hover and press color changes, 180ms for selected navigation and panel entrance fades, 240ms for progress width and stage transitions, 900ms for the single live-scan pulse.
- Easing: `ease-out` for entrances and width changes, `ease-in-out` for the live-scan pulse.
- Startup loading: the first ~1.1s of launch draws the workbook mark revealing bottom-up with a scale-in, then a gentle breathing pulse while a wordmark, a short caption, and one indeterminate track show; the shell appears at ~1.8s. The loading view is a real state gate, not a fake progress bar.
- Allowed loops: only the startup loading animation, the indeterminate scan indicator, and the active scan stage pulse, and only while the app is opening or a scan is actually running. One exception: the "click here" guidance ring pulses around the Projects tab and the first-project button while no project is open, or during an active guided tour step; it is a pointer, not decoration, and stops the moment a project opens or the tour ends. Nothing idles on static pages.
- No animated counters, no parallax, no infinite ambient motion on onboarding, no marquee text.
- egui animations run through `animate_bool_with_time` and are gated by their state (hover, selection, live scan). egui does not currently gate on the OS reduced-motion preference; this upstream limitation is recorded in `README.md`, not hidden.

## 6. Component contracts

- `Button`: egui custom button with `primary`, `secondary`, `quiet`, and `danger` variants plus quiet-danger for row-level delete. Height 28px, 12px horizontal padding, 6px radius, animated hover and pressed fills, visible 2px focus ring, disabled fill with readable text. Label from text; Enter and Space activate a focused button.
- `NavTab`: horizontal tab on the top command bar with a drawn glyph, label, optional live count badge, selected fill (`rail-active`), hover fill (`rail-raised`), an animated accent underline under the selected tab, and a focus ring. Selection is fill plus underline, never color alone. Number keys 1-6 switch views and are ignored while a text field or dialog holds focus.
- `Panel`: flat white surface, 1px `border` stroke, 8px radius, 12px padding, no shadow. Used for grouped content, never as a wall of identical tiles. In-card tables and lists scroll inside a capped height (320px) so everything below stays on screen; no page content may exceed the window, and wrapped rows (legend, tiles) are the fallback for narrow widths.
- `Ribbon`: tinted state band for partial scans and failures: pale tone background, tone border, short heading and body, no left border stripe.
- `Chip`: 24px toggleable filter with a real count; selected state uses `accent-soft` fill, `accent-border` stroke, and `accent-ink` text.
- `StatTile`: white tile with a 20px numeral, optional 10.5px qualifier line, and an 11px label. Numbers come from real scan totals only.
- `MixBar`: one horizontal bar with segments sized by real counts; zero-count severities are omitted, an adjacent dot-label-count legend follows, and an all-zero scan shows an explicit zero track with the safety note.
- `ThreadSteps`: horizontal stage rail with filled nodes for completed or active stages, hollow nodes for upcoming ones, and a text label per stage.
- `Modal`: dark scrim (`#0E1622` at 190 alpha), centered surface, Escape closes, destructive dialog forwards focus to Cancel.
- Inputs: egui `TextEdit` with a visible label beside or above it and hint text when empty; read-only paths render as monospace text. Disabled states are real.
- Tables and lists: hairline separators, 22px rows, painter-drawn headers sharing the row x offsets, status dots with text labels, explicit filtered-empty rows.

## 7. Flow and low-text page patterns

The app is a flow, not a free-for-all. First launch shows a welcome screen: the workbook mark reveals with the headline and two choices, "Take the guided tour" or "Skip to projects". The tour is a floating card that walks through the real UI while it happens: each step names where to click, pulses a ring around that exact element, and auto-advances when the element is clicked (Projects tab, then New project, then Create project, then Run scan, then Findings). The Overview is not a tab at all: it opens with its project, so the flow is linear. Until a project opens the top bar shows only Projects and Settings; the Workbooks, Findings, and Dependencies tabs appear once a project is open, and a pulsing "click here" ring points at the Projects tab while the folder is still empty.

- **Top command bar:** 46px rail-colored bar with the workbook mark, the wordmark, the view tabs (glyph, label, live count badge, keyboard shortcut via tooltip), and Guide and About on the right. No left sidebar; content uses the full window width. The Overview is not a tab: opening a project lands on its overview.
- **Page header:** title plus at most one short subtitle sentence. Actions sit on the right; a page has one primary action.
- **Overview:** visual report. Header carries the project name, path, Refresh, and Run scan. A completed scan shows a status dot line, five stat tiles (workbooks, parsed, findings, formulas, graph edges), a partial ribbon when applicable, and one severity bar card whose header holds the next-step button. Long explanations live behind finding details.
- **Scan progress:** one compact card: stage title with live count, determinate bar only when files seen is above zero, current relative path in monospace, the four-stage thread rail, and Cancel. Cancel turns into a disabled state while cancellation is requested.
- **Projects:** first run shows the compact hero (workbook mark, headline, three numbered steps, one CTA). With projects, rows carry a status dot, name, monospace path, meta line, and Open and Delete actions. Create project opens an inline panel.
- **Workbooks:** header with a path filter field, a count line, and a virtualized table (path, format, status dot, sheets, formulas, size). An explicit filtered-empty row when nothing matches.
- **Findings:** severity chips with counts plus a text filter, then a virtualized table (severity dot, rule, category, location, explanation) and a detail card with evidence, explanation, why it matters, recommendation, and limitations. Confidence label is part of the detail meta line.
- **Dependencies:** resolution chips with counts, a count and truncation line, and a virtualized table (source workbook, sheet, target kind, target, resolution dot, refs). An explicit filtered-empty row.
- **Settings / Privacy:** storage facts (version, size, status, database path), three short privacy lines with dots plus the limits sentence, and a danger zone with confirmed deletion.
- **Dialogs in the current shell:** delete confirmation with Escape close and accessible button roles, About (mark, version, local-only line, Close), and a four-page Guide with Back, Next, Finish, and page dots reachable from the rail. Any future dialog keeps one primary action and minimal copy. CSV preview dialogs are not yet part of the egui shell.

## 8. Onboarding and empty states

First launch (no projects on disk): the compact hero with the workbook mark, the headline "Inspect workbooks without running them", one subline, three numbered steps, the "Add your first project" CTA, and the local-only note. The inline create panel appears in place; creating a project opens its Overview. The four-page Guide dialog from the rail replaces the unported wizard; the hero and the privacy card carry its essential content. Do not reintroduce decorative steps without real content.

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
