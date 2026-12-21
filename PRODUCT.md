# GridLoom product context

Written from the repository brief for the impeccable redesign pass. Facts below
come from `README.md`, `SECURITY.md`, and the shipping code. Assumptions are
marked and should be corrected by the owner.

## Who it is for

One person who inherits a folder of business-critical Excel workbooks
(`.xlsx` / `.xlsm`) and needs to know what is inside before repairing,
migrating, or trusting them. Desktop app, used in focused sessions, often
with several project folders kept side by side.

## Job the interface must do

1. Let the user keep and re-find multiple project folders quickly.
2. Make the next action obvious from context (empty states teach, no tour).
3. Run a read-only structural scan and show progress honestly.
4. Present findings, workbook inventory, and formula dependencies as
   inspectable evidence, with real counts only.

## Hard constraints

- Read-only, local-only, no network, no execution of workbook content.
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
