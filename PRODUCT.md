# GridLoom product context

## Product goal

GridLoom is an open-source, lightweight desktop IDE for worksheets that
people can rely on for real work: the goal is full Microsoft Excel
capability — every formula, every cell modification — with safety as the
differentiator, not the compromise. Everything runs locally and offline.
Editing is the product's center: multi-sheet workbooks, live formula
evaluation in a sandboxed engine that grows toward the complete Excel
function set, direct cell manipulation (drag-resize rows and columns,
auto-fit, hide and show, insert and delete, merge), formatting, and the
spreadsheet workflow in one native window.

Safety here means users can trust the app with any file: workbook content is
never executed as code, formulas run inside a bounded sandbox with no
network or filesystem access, and the scanner flags risky patterns —
volatile chains, whole-column references, circular references, external
links, macros — before a file opens. The user decides with the warning in
hand; the app never refuses to work.

The folder pipeline — structural scanning, findings, formula dependency
mapping, coverage notes, and repair of damaged workbooks into copies — backs
that trust up and stays as a tool inside the editor.

## Who it is for

Anyone who works with `.xlsx` / `.xlsm` files and wants a fast, safe editor
that never phones home and never touches their source files. Includes people
who inherit folders of business-critical workbooks and need to know what is
inside before repairing, migrating, or trusting them.

## Job the interface must do

1. Make editing fast: open a workbook, edit cells, formulas, and formatting,
   and save copies without friction.
2. Let the user keep and re-find multiple project folders quickly.
3. Make the next action obvious from context (empty states teach, no tour).
4. Run a read-only structural scan and present findings, workbook inventory,
   and formula dependencies as inspectable evidence, with real counts only.

## Hard constraints

- Local-only, no network, no execution of workbook content, no modification
  of source files; edits save to copies.
- No fake progress, invented counts, or safety verdicts. A missing finding
  is not proof of safety.
- Every visible control works. No dead tabs, placeholders, or disabled
  navigation that exists only to be explained.
- Long names and paths must elide with the full value available on hover;
  text must never overflow its container at the minimum window size.

## Experience principles (owner-directed, 2026-12-21)

- No global tab bar. Navigation is master-detail: a project library, then
  sections inside the open project only.
- No click-coach tour and no "where to click" callouts. Onboarding lives in
  first-run and empty states; help is on demand from the sidebar footer.
- Motion is short, ease-out, and tied to state change (toasts, selection,
  progress, dialog entry). Nothing animates from nothing, nothing loops on
  static pages, and launch has no artificial delay.
- Compact desktop density, generous grouping: 4px-based spacing scale,
  one accent (workbook green), flat panels, shadows only on floating
  elements (toasts, dialogs).

## Mode and dials

Operate mode. ENERGY 2 / RHYTHM 2 / MOTION 2: a calm instrument with a
strong identity motif (the workbook mark and segmented data bars), varied
but predictable page compositions, and purposeful animation on state
change only.

## Assumptions to correct

- The primary user is technical enough for monospace paths and rule IDs,
  but must never need documentation to find the next step.
- Keyboard shortcuts are accelerators, not the only path: every action is
  also a visible, labelled control.
