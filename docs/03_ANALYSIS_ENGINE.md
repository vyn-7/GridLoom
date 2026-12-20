# Analysis Engine Specification

## 1. Purpose and limits

The engine reads supported workbook structures and produces evidence-backed inventory and review findings. It does not execute workbook behavior or calculate the workbook's formulas. Its report is a map of what was detected, not a correctness certification.

## 2. Supported-format policy

### MVP target

- `.xlsx`
- `.xlsm`

These are intended targets, not a promise that every file using these extensions can be fully parsed. The engine must report unsupported subfeatures, malformed files, password protection, unsupported encryption, and parser errors explicitly.

### Future candidates

- `.xlsb` only after dedicated parser support tests and customer-value validation.
- Older `.xls` only if a maintained reader is selected and tested.
- OpenDocument and CSV are not part of the initial workbook rescue target unless a later requirement justifies them.

A file's extension alone is not proof of its format. Use safe type checks consistent with the parser, but do not build an elaborate file-type detector unless tests demonstrate the need.

## 3. Analysis pipeline

### Stage A — bounded inventory

For each candidate file record relative path, extension, size, modification timestamp, fingerprint, and parse state. Skip symlinks by default. Do not follow paths outside the selected root. Enforce maximum file count, path depth, individual file size, and scan duration or cancellation controls.

### Stage B — workbook structure

Extract fields exposed reliably by the chosen reader, such as sheet names, visibility, formula counts, defined names, external-link metadata when available, and presence of a VBA project/modules. Record extraction coverage by feature. Do not infer that absent metadata means the workbook has no such feature if the parser does not expose it.

### Stage C — formula parsing

Use a formula parser that produces a structured representation/AST, not a pile of regex rules. Evaluate a candidate such as `formualizer-parse` during an early spike. Wrap it behind an internal adapter so a library change does not force a rewrite of the rest of the application.

The adapter must:

- accept formula text only from the parsed workbook;
- identify references only for syntax that the parser explicitly supports;
- normalize sheet names and cell/range coordinates;
- preserve workbook path context for external references;
- classify parse errors, unknown syntax, dynamic/indirect references, names, and structured references;
- never evaluate formulas or mutate workbook contents;
- return unresolved/unsupported states rather than inventing dependencies.

### Stage D — dependency graph

Potential graph node types:

- `Workbook`
- `Worksheet`
- `CellOrRange` (only when a reliable cell-level reference is available)
- `DefinedName`
- `ExternalWorkbookOrFile`
- `UnresolvedReference`

Phase 2 implements concrete node kinds `workbook`, `sheet`, `cell`, `range`,
`range3_d`, `defined_name`, `external_workbook`, `table`, and `unresolved`,
and edge kinds `contains_sheet` and `formula_reference` with explicit
`resolved` / `ambiguous` / `unresolved` resolutions. See
`docs/18_PHASE2_EVIDENCE.md`.

Potential edge types:

- workbook contains worksheet;
- formula references cell/range;
- formula references defined name;
- workbook references external workbook/file;
- VBA project has a declared reference (only if the parser exposes it).

Graph nodes must have stable domain IDs within a scan, while library-internal graph indices remain implementation details. Avoid inventing edges for formulas involving `INDIRECT`, dynamically constructed address strings, external data sources, or unsupported syntax.

### Stage E — finding rules

Findings are deterministic rules over parsed facts. Each finding includes:

- `rule_id` and `rule_version`;
- category and severity;
- confidence (`confirmed`, `high`, `medium`, `low`, or an equivalent precisely documented enum);
- source location;
- concise evidence statement;
- plain-language explanation;
- why it matters;
- limitations/false-positive notes;
- recommended manual follow-up;
- related graph-node IDs when available.

### Stage F — outputs

The engine returns a normalized analysis result. Persistence and report rendering consume that result. The analysis core should not create HTML by concatenating unescaped workbook text.

## 4. Initial finding catalogue

Implement only rules that can be tested and explained. Proposed initial rules:

| Rule ID | Meaning | Confidence guidance |
|---|---|---|
| `FILE.UNSUPPORTED_FORMAT` | File is outside the supported format scope. | Confirmed for the current build's scope. |
| `FILE.PARSE_FAILED` | Reader failed to parse the file. | Confirmed failure; cause may be unknown. |
| `FILE.RESOURCE_LIMIT` | File exceeded a configured size/count/complexity limit. | Confirmed limit trigger. |
| `SHEET.HIDDEN` | Worksheet visibility is hidden or very hidden. | Confirmed if exposed by the parser. |
| `FORMULA.PARSE_UNRESOLVED` | Formula text could not be mapped confidently into dependencies. | Confirmed parse limitation, not workbook defect. |
| `LINK.EXTERNAL_REFERENCE` | An external workbook/file reference was detected. | Confirmed only when reference is parsed. |
| `LINK.TARGET_MISSING` | The resolved target was checked and missing/inaccessible. | High only if target resolution is unambiguous and permission permits checking. Otherwise unresolved. |
| `VBA.PRESENT` | Workbook contains a VBA project. | Confirmed if detected. Presence is not itself malicious or erroneous. |
| `VBA.MISSING_REFERENCE` | VBA project declares a missing/inaccessible reference according to parser output. | Confirmed parser finding; runtime impact depends on host environment. |
| `ANALYSIS.FEATURE_UNINSPECTED` | The scan encountered a feature it could not inspect. | Confirmed as a coverage limitation. |

Potential later heuristics for file writes, network calls, email automation, shell calls, or database operations must be phrased as “possible behavior indicated by static source pattern,” with exact source location, limited confidence, and explicit evasion/false-positive caveats. Never state that a macro is dead merely because a static call graph did not find a caller.

**Phase 2 implementation status (2026-12-16):** catalogue version 1 implements
eight rules with fixtures/tests: `FILE.UNSUPPORTED_FORMAT`, `FILE.PARSE_FAILED`,
`FILE.RESOURCE_LIMIT`, `SHEET.HIDDEN`, `FORMULA.PARSE_UNRESOLVED` (Medium),
`LINK.EXTERNAL_REFERENCE` (Low), `VBA.PRESENT`, and
`ANALYSIS.FEATURE_UNINSPECTED` (Low). `LINK.TARGET_MISSING` and
`VBA.MISSING_REFERENCE` are deliberately not implemented because external
targets are never opened and calamine does not expose VBA project references.
Each finding also carries a plain-language `why_it_matters` field. See
`docs/18_PHASE2_EVIDENCE.md`.

## 5. Severity and confidence

Severity is a human review priority. It is not a probability of a bad outcome, cybersecurity score, or proof of business impact.

Suggested initial definitions:

- **Critical:** reserve for a confirmed condition that immediately prevents the tool from producing a trustworthy analysis; probably should not be used for ordinary workbook findings in MVP.
- **High:** likely important dependency or high-impact review item with strong evidence.
- **Medium:** meaningful uncertainty or risk that warrants planned inspection.
- **Low:** informational review item with limited expected impact.
- **Info:** structural fact or coverage note.

Confidence is separate from severity. A low-confidence concern can have potentially high impact; keep these as separate fields.

## 6. External references

- Detect and record references but never fetch a URL or activate a connection.
- Local path resolution must be read-only and must not traverse beyond allowed roots without an explicit, documented policy.
- For a reference to a file outside the scanned root, show its normalized reference and mark status as “not checked outside selected scope” unless the user explicitly authorizes a separate check.
- Do not label relative references as broken solely because the target is missing from the selected folder; first resolve the path according to documented workbook semantics and account for different machines/working directories.

## 7. VBA inspection

- Extract module names/source only as supported by the chosen reader.
- Do not execute, emulate, auto-open, or invoke macros.
- The first version may inventory module counts and references without displaying full source.
- If source is shown, render it as plain text and limit its size.
- Store source text in memory for the current analysis only by default; persistence/export requires a separate, explicit user action.
- Heuristic side-effect detection is not a sandbox or malware verdict.

## 8. Cached values and calculation behavior

Readers may expose cached formula results that are stale or inconsistent with the current formula. The MVP must not treat cached values as freshly recalculated outputs. If cached values are ever displayed, label them as stored/cached workbook values and do not rely on them to validate current formula behavior.

## 9. Golden-master comparison (later phase)

A golden-master case is a user-defined set of named inputs and expected outputs captured from the user's normal, trusted workbook environment. GridLoom stores/imports baseline outputs and compares them with a later user-supplied result set. It does not run the workbook or calculate Excel formulas.

The diff must report added/missing outputs, value/type differences, and exact comparisons used. Numeric tolerance, date formatting, blank versus zero, and error values must be explicit per test case or documented global defaults. Do not silently normalize meaningful distinctions.

## 10. Rule governance

- Rules are versioned and unit-tested.
- Changes that alter rule meaning increment rule version.
- Reports include app version, analyzer version, rule catalog version, date, formats examined, and coverage limitations.
- A rule should not ship solely because the agent can write code for it; ship it only after fixture-based tests establish expected behavior.

**Phase 2 report-date amendment (2026-12-16):** the deterministic core
`ScanReport` includes `schema_version`, `analyzer_version`,
`rule_catalog_version`, `scope.supported_formats`, and coverage limitations, but
intentionally omits a scan timestamp so identical inputs produce byte-identical
JSON. Scan date/time is owned by the persistence layer (Phase 3 scan run) and
report export layer (Phase 5), which can render it without changing analyzer
determinism. Tests assert the report JSON contains no timestamp key.

**Phase 4 progress and cancellation amendment (2026-12-17):**
`scan_directory_with_progress` accepts a progress observer and cancellation
probe and returns `ScanOutcome::Report(Box<ScanReport>)` or
`ScanOutcome::Cancelled(ScanCancellation)`; `ScanStage` exposes
`discovering_files`, `inspecting_workbooks`, and `finalizing_report`, and
`ScanProgress` carries only actual counts and the current relative path.
Cancellation is checked before discovery, during traversal, between
workbooks, and before saving; cancelled scans return no report so a partial
result is never persisted as completed. The existing `scan_directory` wrapper
returns the same deterministic report as before. The desktop shell adds a
non-cancellable `saving_results` stage before database persistence. See
`docs/20_PHASE4_EVIDENCE.md`.
