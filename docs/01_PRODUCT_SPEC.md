# Product Requirements Specification

## 1. Product goal

Help a user answer four questions about a selected folder of legacy workbooks:

1. What supported workbook files and structures are here?
2. What dependencies can the analyzer detect between workbooks, sheets, formulas, and external files?
3. What deserves human review, and what evidence supports each finding?
4. What did the tool fail to inspect or resolve?

## 2. Primary jobs to be done

- “I inherited this workbook and need an inventory before I change it.”
- “The person who maintained this model left, and I need to understand the structure.”
- “I need a handoff package for a consultant, reviewer, or future maintainer.”
- “I need to understand what may break if an input workbook or external file moves.”
- “I need to record known output behavior before a controlled change.” The final job is a later-phase feature and does not imply that GridLoom recalculates Excel.

## 3. User personas

### Finance/operations owner

- Needs clear findings and a report that can be shared with a colleague.
- May not understand formula-parser terminology.
- Needs confidence that the tool did not change or upload files.

### Excel/VBA contractor

- Needs a rapid pre-engagement inventory and a list of unknowns.
- Can interpret technical evidence.
- May use the report as a starting point, not a substitute for inspection.

### Technical reviewer

- Needs stable rule IDs, file/sheet/cell locations, parse status, and limitations.
- Must be able to distinguish high-confidence structural facts from heuristic warnings.

## 4. MVP features

### P0 — required

1. **Create project:** a named local project tied to a user-selected root folder.
2. **Scan folder:** recursively discover supported `.xlsx` and `.xlsm` files within bounded traversal limits.
3. **Read-only handling:** source files remain byte-identical before and after a scan.
4. **File inventory:** path relative to selected root, size, modification time, hash, recognized format, parse outcome.
5. **Workbook inventory:** sheet names and visibility states; formula counts; defined-name inventory where the parser exposes it; presence of VBA project and available module names.
6. **Reference extraction:** extract supported formula references using a parser and build explicit graph edges. Unresolved references remain visible as unresolved nodes or findings.
7. **External dependency inventory:** report detected external workbook/file references. Only mark a target missing if the reference can be resolved safely and the target was actually checked.
8. **Findings interface:** filter/search findings; view rule ID, severity, location, evidence summary, explanation, confidence, limitations, and suggested manual follow-up.
9. **Reports:** export an HTML report and CSV findings file to a user-selected destination.
10. **Scan summary:** display scan counts and a clear “not analyzed / unsupported” section.
11. **Failure handling:** malformed, encrypted, unsupported, oversized, or unreadable files produce per-file errors and do not crash the entire scan.
12. **Project history:** preserve scan metadata and results locally; detect when file bytes have changed since the previous scan.

### P1 — only after P0 is reliable

- Formula/cell-level graph drilldown for syntax the parser supports.
- Heuristic review candidates for selected VBA side effects, always with source location and low/medium confidence label.
- Manual acknowledgement and notes on findings.
- Report redaction controls and optional inclusion of formula snippets.
- Golden-master output comparison using user-supplied snapshots (CSV or another explicit, documented format).
- Project export/import bundle with clear privacy warnings.

### P2 — research-gated

- Additional formats such as `.xlsb` after parser coverage is tested against fixtures.
- A first-class CLI for automation.
- Cross-workbook project workspaces beyond a single root directory.
- Windows-focused workflow improvements or integration with Excel, only if security and platform assumptions remain clear.

## 5. Explicit non-goals

- Run, sandbox, or debug VBA macros.
- Calculate Excel formulas or claim equivalence with Excel's calculation engine.
- Automatically repair or rewrite workbook files.
- Guarantee that a workbook is correct, safe, complete, or free of defects.
- Replace Excel, LibreOffice, financial-model audit professionals, or VBA consultants.
- Connect to external databases, SharePoint, OneDrive, Google Drive, SaaS APIs, or the internet to resolve links.
- Fetch external URLs listed in workbooks.
- Provide a compliance certification or legal/accounting advice.
- Require a login, account, server, paid service, AI provider, analytics, or cloud storage.
- Persist every cell value, formula string, or VBA source by default.

## 6. User-visible terminology

- **Detected:** directly observed from parsed file content or a verified file check.
- **Heuristic:** suspected pattern based on a rule that may have false positives/negatives.
- **Unresolved:** an item exists, but the analyzer could not resolve its target or semantics.
- **Not inspected:** feature was outside the supported analysis scope or parsing failed.
- **Unsupported:** file format or feature is not currently handled reliably.
- **Finding:** an item that merits attention; not necessarily a defect.
- **Severity:** priority for manual review, not a claim of financial damage or exploitability.
- **Confidence:** strength of evidence for the specific finding, not confidence that the workbook is safe.

## 7. Quality attributes

### Privacy

- Files never leave the machine through the MVP.
- No network calls during scans.
- Minimal local persistence.
- Clear deletion path for project metadata and extracted data.

### Reliability

- A single unreadable workbook does not terminate the entire project scan.
- Repeated scans of identical bytes and analyzer version produce the same structural findings, apart from timestamps and OS metadata.
- Findings have stable rule IDs and a rule version.

### Performance

- Scans must not freeze the UI.
- Progress reflects actual files/stages; otherwise use an indeterminate progress indicator.
- The app must use limits and degrade gracefully for pathological files.
- Benchmark on synthetic cases at several sizes before making numeric speed claims.

### Accessibility and usability

- Keyboard-operable core actions.
- Visible focus, sufficient contrast, and no color-only status indicators.
- Tables have clear headers; important information remains available without a graph visualization.
- Error messages tell users what happened and what they can do next.

## 8. Acceptance criteria for MVP

The MVP is acceptable when a user can select a fixture folder, scan all supported files without modifying them, review workbook inventory and findings, understand parsing failures, export an HTML and CSV report, reopen the app and find the local project, and run the full test suite successfully. No feature may be marked complete solely because the UI renders sample data.

## 9. Product success signals

Engineering success: parser tests pass, outputs are repeatable, failures are contained, and reports disclose limitations.

User value signal: a real user says the report exposed a meaningful dependency or uncertainty that changed what they would do next.

Commercial signal: a target buyer agrees to a paid pilot or commits budget after seeing a sample deliverable. Stars, downloads, likes, or polite compliments alone are not willingness-to-pay evidence.
