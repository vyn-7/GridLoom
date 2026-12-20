# GridLoom Design System

This file is the visual and interaction contract for the GridLoom desktop app. It applies to every page, dialog, state, and future surface. The companion rules live in `SECURITY.md` (safety and privacy) and `AI_USAGE.md` (authorship disclosure).

## 1. Design read

GridLoom is a working instrument for people who inherit folders of business-critical spreadsheets. The interface should feel calm, exact, and inspectable: a dark navy navigation rail holding a bright, paper-like workspace where a woven mark, a traced thread, and honest state panels do most of the explaining. Information density is medium-low: show the signal, let the user open the evidence.

Dials:

| Dial | Setting | Meaning |
|---|---|---|
| Visual ambition | 7/10 | Brand-led shell, woven-grid motif, purposeful data visuals |
| Text density | 4/10 | Short labels, numbers, visual states; long copy only inside evidence details |
| Motion | 3/10 | Short state transitions and one live-scan indicator, never decorative loops |
| Ornament | 2/10 | Hairline borders, flat panels, no glows, gradients, or left stripes |
| Radius | Subtle | 12px panels, 8px controls, 5px tags; no pill-everything |
| Theme | Fixed light | Deep ink rail plus cool paper workspace; no theme toggle |

## 2. Identity from `assets/icon.svg`

The app icon is a rounded deep-navy tile with a woven grid and one light-blue thread ending at a single endpoint cell. That mark supplies the whole palette and visual vocabulary.

- **Navy ink:** the rail, brand tiles, and modal scrims. `#12202F` rail, `#0E1A26` deepest, `#13202D` body ink.
- **Thread blue:** active navigation, primary buttons, progress, focus rings, and the traced thread in diagrams. `#5EA5DD` on dark, `#1F6299` on light, `#A8CDF0` for dark-surface highlights.
- **Paper mist:** the workspace. `#F1F4F7` canvas, `#FFFFFF` panels, `#F6F8FB` inset areas.
- **Endpoint dark:** `#0E1622` for the thread endpoint, scrims, and debug-excluded chrome.

Logo usage:

- Sidebar brand tile: 42px square, `assets/icon.svg` unmodified.
- Onboarding hero: 84px tile, anchored to a woven diagram built from grid cells and a thread path.
- About dialog: 56px tile.
- Loading, error, and empty states: small 48px to 64px tile as the visual anchor.
- Never recolor, rotate, add glow, or place the icon on a busy photograph.

Motifs:

- **Loom strip:** a single horizontal segmented bar showing real proportions (file outcomes, formula coverage, resolution mix), always paired with labels and counts.
- **Thread rail:** connected stage nodes for scan progress and onboarding steps, drawn with 2px lines and filled nodes for completed or active states.
- **Woven grid:** a faint cell grid behind graph and onboarding illustrations, never behind body text.
- **Woven mark in empty states:** a small geometric icon tile, not emoji or stock illustrations.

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
| `thread` | `#5EA5DD` | Thread lines, active markers on dark | 7.4:1 on rail |
| `thread-light` | `#A8CDF0` | Icons and highlight text on dark | 9.9:1 on rail |
| `accent` | `#1F6299` | Primary button fill, active accents | `#FFFFFF` on accent 6.4:1 |
| `accent-hover` | `#1A5587` | Primary hover | `#FFFFFF` 7.8:1 |
| `accent-ink` | `#164E7D` | Links and accent text on light | 7.4:1 on `#E4EFF8` |
| `accent-soft` | `#E4EFF8` | Selected row, info ribbon, accent tile | `#164E7D` 7.4:1 |
| `accent-border` | `#B9D3E8` | Accent panel borders | decorative |
| `focus` | `#1F6FB2` | Focus outline on light surfaces | >3:1 against white |
| `focus-dark` | `#A8CDF0` | Focus outline on rail | 9.9:1 on rail |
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
- `running`: thread blue ink on pale blue
- `completed`, `parsed`, `resolved`: green ink on pale green
- `partial`, `ambiguous`: brown ink on pale straw
- `failed`, `unresolved`: red ink on pale red
- `cancelled`, `unsupported`, `skipped`, `pending`: slate ink on pale slate

## 4. Typography, spacing, and shape

Font: Slint default system sans, with monospace reserved for paths, rule IDs, hashes, and code-like values. Minimum text size is 12px. Body copy is 14px. Headings use weight 700; actions use weight 600.

| Role | Size | Weight | Use |
|---|---|---|---|
| `caption` | 12px | 600 | Overlines, metadata labels, table headers |
| `small` | 13px | 400 | Supporting sentences, facts, filter labels |
| `body` | 14px | 400 | Standard copy and button labels |
| `lede` | 15px | 400 | One-line page subtitle only |
| `section` | 18px | 700 | Panel and section titles |
| `title` | 26px | 700 | Page titles |
| `display` | 36px | 700 | Onboarding headline and hero metrics |
| `metric` | 30px | 700 | Summary numerals |

Spacing scale: 4, 8, 12, 16, 24, 32, 40px. Panels use 20px padding (16px in compact rows) and 16px gaps between sections. Controls are at least 44px tall so pointer and touch targets meet the 44px minimum. Icon glyphs are 18px to 20px inside 44px targets.

Radii: 12px for panels and dialogs, 10px for ribbons, 8px for buttons, inputs, and list rows, 5px for badges and chips, 999px only for step dots and the endpoint of a drawn thread (not for text containers).

Shadows: none on standard panels. A single soft shadow (`drop-shadow-blur: 28px`, low alpha) is reserved for modal dialogs. No glows, inner shadows, or colored shadows.

## 5. Motion

Motion explains state change; it never performs fake activity.

- Duration: 120ms for hover and press color changes, 180ms for selected navigation and panel entrance fades, 240ms for progress width and stage transitions, 900ms for the single live-scan pulse.
- Easing: `ease-out` for entrances and width changes, `ease-in-out` for the live-scan pulse.
- Allowed loops: only the indeterminate scan indicator and the active scan stage pulse, and only while a scan is actually running. Nothing idles on static pages.
- No animated counters, no parallax, no infinite ambient motion on onboarding, no marquee text.
- Slint automatically gates `animate` declarations through the platform reduced-motion setting when the backend reports it. The Timer-driven scan pulse is gated by the active scan state. Linux winit does not currently report the OS motion preference to Slint; this is a known upstream limitation recorded in the handoff, not hidden.

## 6. Component contracts

- `ActionButton`: FocusScope-backed custom button with `primary`, `secondary` (default), `quiet`, and `danger` variants. Minimum height 44px, 16px horizontal padding, visible 2px focus ring, hover and pressed fills, disabled fill with readable text. Accessible role button, label from text, Enter and Space activation, default accessibility action.
- `NavButton`: 44px high navigation row on the rail with a drawn line glyph, text, optional count badge, selected fill, hover fill, and focus ring. Accessible button with selected state expressed by fill plus a small endpoint dot, not by color alone (text weight and fill change as well).
- `Panel`: flat white surface, 1px border, 12px radius, 20px padding, no drop shadow. Used for grouped content, never as a wall of identical tiles.
- `Ribbon`: tinted state band for partial scans, errors, warnings, cancellation, and storage notices. Icon disc at left, short heading and body, optional actions. No left border stripe.
- `Badge`: compact rectangular tag with tone dot and label. Accessible text label includes the tone word when it would otherwise be ambiguous.
- `MixBar`: horizontal segmented bar with real proportions and an adjacent legend. Zero-count segments are omitted. If every count is zero, a neutral empty track is shown with an explicit zero label.
- `ThreadSteps`: horizontal or vertical step rail with numbered or filled nodes connected by a thread line. Each step exposes its text state, not just its color.
- `Modal`: scrim `#0E1622CC`, centered surface, 28px shadow, Escape closes, focus forwards to the safest control (Cancel for destructive dialogs, Close for informational dialogs), and click-outside closes non-destructive dialogs.
- Inputs: native Slint `LineEdit` and `ComboBox` restyled through shared sizing (44px height) and surrounding visible labels; read-only paths use a bordered monospace field. All inputs have visible labels or accessible-label, and disabled states are real.
- Tables and lists: hairline separators, 44px row actions, left-aligned text, right-aligned counts, monospace paths, explicit empty and filtered-empty rows.

## 7. Low-text page patterns

- **Page header:** title plus at most one short subtitle sentence. No paragraph ledes. Actions sit on the right; a page has one primary action.
- **Overview:** visual report. The stored scan shows a status ribbon, a hero summary with metric readouts, a loom strip of file outcomes, a findings severity bar chart with counts and labels, a single next-step ribbon, and two compact panels for coverage and privacy scope. Long explanations live behind finding details or the Guide dialog.
- **Scan progress:** large stage title, actual count line, determinate bar only when files seen is above zero, thread rail of the four real stages, current relative path in a monospace pill, and one honest note when saving cannot be cancelled.
- **Projects:** first run uses a three-step visual setup wizard. With projects, the list is a clean row layout with woven project glyph, status badge, counts, and an Open action. Create project opens an inline panel, not a dense form page.
- **Workbooks:** filter toolbar, compact inventory rows, and an inspector panel below with structured sections (sheets, formulas, defined names, external references, VBA, coverage, parse warnings). Formula counts are paired with a mix bar.
- **Findings:** severity overview strip with plain-language definitions, filter toolbar, finding rows with severity badge and key metadata, and a detail sheet that answers what, where, evidence, why, limitations, and next manual step. Confidence label and explanation are separate.
- **Dependencies:** graph/table toggle. Graph has a woven grid canvas with legend and an explicit table alternative. Table rows read `source -> target` with resolution badge, counts, and sample cells. Resolution summary is a 3-segment mix bar with plain explanations.
- **Settings / Privacy:** visual privacy dashboard: local database facts, two-column "kept locally" and "never stored" lists with glyphs, one network policy ribbon, limit tiles, and a danger zone with confirmed deletion.
- **Dialogs:** About, Guide, CSV preview, overwrite confirmation, and delete confirmation. Every dialog has a clear title, minimal copy, one primary action, Escape close, and accessible button roles.

## 8. Onboarding, setup, and tutorial flows

First-run setup (no projects on launch, not yet dismissed):

1. **Welcome:** logo tile, woven diagram, headline "Inspect workbooks without running them", three short trust facts as icon rows (files stay on this computer, nothing executes, source files stay untouched), and actions "Set up a project" and "Skip".
2. **How a scan flows:** visual three-node thread diagram (Choose folder -> Static scan -> Evidence report) with a single caption per node, plus "Back" and "Continue".
3. **Create project:** name field, folder picker, limits strip, and note that scanning starts only on explicit action. Creating the project completes setup and opens the Overview.

Skipping setup keeps a compact empty state with a "Create project" action and a "How it works" link. Once any project exists, setup does not return.

Getting started on Overview with no runs yet:

- A three-step thread rail (Scan folder, Review findings, Trace dependencies) paired with the primary "Run scan" action. It disappears once a stored report is available.

Guide dialog (always reachable from the rail's "Guide" action and from the Projects header "How it works"):

1. **Scan without running anything:** shows the folder -> stages -> report flow and the safety invariants.
2. **Read the rescue report:** explains outcomes, findings severity, coverage notes, and the "not a guarantee" rule.
3. **Review findings with evidence:** explains confidence, limitations, and manual follow-up.
4. **Trace dependencies:** explains resolved, ambiguous, and unresolved edges plus the table alternative.

Guide navigation uses Back, Next, and Finish, with four step dots, Escape close, and a step count announced to assistive technology.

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
  - Sentence case for labels and headings. Short verbs for actions: "Run scan", "Open findings", "Preview CSV".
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
