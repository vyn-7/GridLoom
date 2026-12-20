# UI/UX and Visual Design Specification

## 1. Design intent

The interface should feel like a serious desktop utility for inspecting business-critical files: precise, quiet, information-dense, and easy to audit. It should not look like a generic AI SaaS dashboard. Findings and evidence matter more than decorative charts.

## 2. Visual system

- Start with a neutral light theme and provide a coherent dark theme through CSS variables if time permits. Theme switching must not change data or application behavior.
- Use a readable system font stack or one bundled, permissively licensed font only if it improves the product materially. Do not add a font download or runtime network dependency.
- Use a consistent spacing scale (4/8/12/16/24/32 px), restrained radii, thin borders, and clear typographic hierarchy.
- Use one restrained accent color for active navigation and primary actions.
- Severity colors: red for high-priority risk, amber for caution, blue/gray for informational status. Always pair color with a label/icon/text.
- Use icons consistently; every icon-only button needs a tooltip and accessible name.
- Do not use gradients as a substitute for hierarchy, animated metric counters, decorative fake data, AI chat panels, or unsubstantiated “health scores.”
- Tables must prioritize legibility, stable alignment, searchable/filterable rows, and helpful empty states.

## 3. Overall shell

Recommended desktop layout:

- Left navigation rail/sidebar, approximately 220–250 px when expanded.
- Main workspace with page title, project context, and one primary action.
- Optional right detail panel for a selected finding or graph node on wide windows.
- Responsive behavior for smaller windows: collapse sidebar and move detail panel to a drawer or stacked section.
- Minimum functional window size should be tested; do not assume the user's screen is large.

Navigation sections:

1. Projects
2. Current project: Overview
3. Workbooks
4. Findings
5. Dependencies
6. Reports
7. Settings / Privacy

Do not show unimplemented sections as if they work. P1/P2 features may be omitted or visibly marked as planned only in developer/demo builds.

## 4. Screen specifications

### A. First launch / Projects

- Explain the local-first model in plain language: files remain on this computer during the scan; macros are not executed; original files are not changed.
- Primary action: `Create project` or `Scan a folder`.
- Recent projects list shows name, last scan time, scan status, workbook count, and finding count.
- Clearly distinguish an empty state from a scan with zero findings.

### B. Create project / choose folder

- Project name field with validation.
- Use native folder dialog to choose root.
- Show selected root and a compact summary if accessible: candidate file count can be estimated by a bounded lightweight walk, or shown only after scan starts.
- Explain that symlinks are skipped and there are resource limits.
- Do not begin parsing until the user explicitly starts the scan.

### C. Scan progress

- Show named stages: discovering files, reading workbook metadata, parsing formulas, building dependencies, evaluating rules, saving results.
- Show actual file counts where available.
- Show an indeterminate spinner until total work is known; never invent percentages.
- Provide cancel control and clear cancellation status.
- Do not show workbook contents, formulas, or VBA source in progress notifications.

### D. Project overview

Display:

- scan status and timestamp;
- number of supported workbooks, unsupported files, parse failures, and unresolved references;
- findings count by severity;
- coverage/limitations panel;
- recently changed workbook files compared with previous scan, if available;
- one clear next action: inspect high-priority findings or export report.

Do not display a single risk score or percentage that implies comprehensive safety.

### E. Workbook inventory

Table columns: relative file path, format, size, last modified, sheet count, formula count, VBA presence, parse status, last scanned. Sort and filter by format/status/name. Show truncated paths with copy/full-path affordance only when needed; do not leak absolute paths in reports by default.

Workbook details should group information into: overview, sheets, formulas/defined names, external references, VBA metadata, analysis coverage, parse warnings.

### F. Findings

Table columns: severity, rule/category, workbook, location, confidence, status/acknowledgement. Filters: severity, category, workbook, confidence, acknowledged state. Search should match safe metadata, not scan raw source strings by default.

Finding detail view must answer:

- What was detected?
- Where was it detected?
- What evidence supports it?
- Why might it matter?
- What could make this finding incomplete or false?
- What manual follow-up is recommended?

Include “Not a guarantee” copy in the global report context, not as a wall of warning text on every row.

### G. Dependencies

- Offer both graph and table views.
- Default to workbook/sheet level to avoid overwhelming users.
- Cell-level graph is available only when references parse confidently.
- Unresolved references have a distinct visual style and explanation.
- Graph nodes show labels on hover/focus, and the same edges are accessible in a table.
- Include search, zoom-to-fit, zoom controls, reset, and readable keyboard navigation where supported.
- Never imply missing edges are proof of no dependency.

### H. Report export

- Preview report sections before export.
- Default to relative paths.
- Exclude raw formulas and VBA source by default.
- Provide explicit opt-in checkboxes for sensitive optional data if supported; explain what will be included.
- Show output path selected in the native dialog and confirm successful creation.
- On errors, preserve the project and explain what action failed.

### I. Settings / privacy

- Database path and local data size, if measurable.
- Statement of network policy.
- Delete-project data action with clear confirmation and error reporting.
- Resource limits, if tunable, with safe defaults and explanations.
- Do not add complex settings until the associated feature exists.

## 5. Interaction principles

- A click has a predictable consequence and visible feedback.
- Destructive or irreversible actions require a clear confirmation.
- Use confirm dialogs for overwrites, project-data deletion, or exporting sensitive source details.
- Avoid modal overload; use inline panels for routine information.
- Empty state, no findings, no supported files, partial scan, parse error, and cancelled scan are distinct states.
- Preserve scroll position and filters when returning from detail views where practical.
- Keyboard support: tab navigation, visible focus, Enter/Space activation, Escape to close dialogs, and useful shortcuts only when they are documented.

## 6. Accessibility

- Meet WCAG AA contrast as a target for text and meaningful UI indicators.
- Do not rely on severity color alone.
- Use semantic headings, labels, table headers, dialog roles, and accessible names.
- Respect OS/browser reduced-motion preferences.
- Graph features must have a table alternative.
- Long text and paths must wrap or truncate safely with a way to inspect the full value.
- Test with keyboard only before release.

## 7. Microcopy guidelines

Prefer specific, neutral phrasing.

Good: “3 formulas could not be mapped to dependencies. Their text was retained only for this scan and was not saved.”

Bad: “AI detected dangerous formulas!”

Good: “External workbook reference detected. Target was not checked because it is outside the selected folder.”

Bad: “Broken link” when the actual target was not resolved.

Good: “Scan completed with 2 files skipped.”

Bad: “Scan completed successfully” when some files failed.

## 8. Design quality gate

Before calling the interface complete, test at a compact window size, with a large findings table, long filenames, Unicode names, zero findings, hundreds of findings, partial scan results, and keyboard-only navigation. Compare all screens against the same spacing/type/color tokens.

## 9. Phase 4 implementation notes (2026-12-17)

Phase 4 implements Projects/first launch, current-project Overview, Workbooks,
Findings, and Settings / Privacy in the desktop shell, with these deviations
from the specifications above. Verification details are in
`docs/20_PHASE4_EVIDENCE.md`.

- **Navigation:** Reports is omitted rather than shown as a broken or
  placeholder tab; report export is still unimplemented Phase 5 work.
  Dependencies was added later (Phase 5 slice 1, see below) with a table view.
  No graph visualization exists yet.
- **Scan progress stages:** the UI reports the four actual stages produced by
  core and the desktop shell: `discovering_files`, `inspecting_workbooks`,
  `finalizing_report`, and `saving_results` (emitted immediately before
  database persistence and not cancellable). Core does not expose separate
  reading-workbook-metadata, parsing-formulas, building-dependencies, and
  evaluating-rules boundaries, so those six conceptual stages are not
  fabricated. The progress bar is determinate only during
  inspection/finalization/saving when `files_seen > 0`; otherwise it is
  indeterminate. Only actual stage/count/relative-path data is shown.
- **No pre-scan estimate:** after selecting a folder, Projects shows the
  selected root and disclosed fixed limits, but does not run a pre-scan walk
  to estimate candidate file count; counts appear after discovery starts.
- **Overview:** the overview shows scan status/timestamp, totals, severity
  summary, coverage/limitations, discovery counts, scope/privacy defaults, and
  a next action. A changed-files comparison with the previous scan is not
  implemented and is omitted. No safety/risk score is shown; partial reports
  carry a partial-scan callout.
- **Workbooks:** the inventory includes candidate and unsupported files with
  relative path, format, size, modified time, sheet count, formula count, VBA
  presence, parse status, and scan timestamp; path/format/status filters and
  sortable columns are provided. The detail panel groups overview, sheets,
  formulas/defined names, external references (from stored findings; external
  link parts are not inspected), VBA metadata, analysis coverage, and parse
  warnings. Full paths are not revealed beyond the disclosed project root.
- **Findings:** the table shows severity, rule, category, workbook, location,
  and confidence; the acknowledgement/status column and acknowledged-state
  filter are omitted because acknowledgement is not implemented (the UI says
  so). Search matches stored finding text/metadata only; raw formula or VBA
  source is not stored or searched. The detail panel answers the six required
  questions and shows related graph-node chips where present.
- **Settings / Privacy:** shows database path/size, no at-rest-encryption and
  best-effort permission disclosure, stored versus excluded data, network
  policy, and fixed limits. Limits are not tunable in this build. Delete
  project uses a modal confirmation; it removes stored analysis data and the
  saved root path but never source workbooks.
- **Theme and layout:** a neutral light theme and dark palette are provided
  through CSS tokens via `prefers-color-scheme` (no manual theme switch).
  No icon library is added; labels accompany severity/status colors. The
  layout stacks the list/detail panels at narrower widths, and the 800×560
  minimum window was checked without page-level horizontal overflow.
  Reduced-motion CSS is included.
- **Accessibility:** semantic headings/labels/tables, `aria-current`
  navigation, `aria-pressed` row selectors, live status text, visible focus,
  modal initial focus/focus trap/Escape/focus restore, and keyboard-operable
  filters are implemented. Automated frontend unit tests and native
  interactive end-to-end click-through are not yet set up; the Phase 4
  browser smoke test used a stubbed Tauri bridge.

## 10. Phase 5 implementation notes (2026-12-18)

Phase 5 slice 1 adds the Dependencies screen. Verification details are in
`docs/21_PHASE5_EVIDENCE.md`.

- **Dependencies table:** the screen defaults to workbook/sheet-level rows
  derived from the stored graph, with source workbook, source sheet, target
  kind/label, resolution badge, reference count, and up to five sample source
  cells. Search, source-workbook/target-kind/resolution filters, and sortable
  columns are provided.
- **Resolution semantics:** resolved, ambiguous, and unresolved rows are kept
  separate and labelled in text with plain-language descriptions. Unresolved
  references have a distinct badge style and explanation; coverage notes and
  truncation callouts disclose edge limit/graph truncation and unclassified
  edges.
- **Not implemented yet:** the graph visualization and cell-level dependency
  view (only sample cells per aggregated row exist), Reports navigation,
  report preview, and HTML/CSV export with injection defenses and privacy
  options.
