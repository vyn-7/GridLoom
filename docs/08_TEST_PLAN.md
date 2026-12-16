# Test and Verification Plan

## 1. Testing philosophy

The parser and findings rules are the product's trust foundation. Tests must validate real extracted facts and failure behavior, not merely confirm that screens render. Every shipped rule needs a fixture showing a positive case, a negative case, and relevant ambiguity cases.

## 2. Test layers

### Unit tests

- Path normalization and root-boundary checks.
- Resource-limit arithmetic.
- Hashing and unchanged-file verification.
- Formula adapter parsing and reference normalization.
- Graph node/edge identity and unresolved-reference behavior.
- Finding rule logic and severity/confidence mapping.
- HTML escaping and CSV formula-injection handling.
- Database repository operations, migrations, and status transitions.
- Golden-master equality/diff semantics when implemented.

### Integration tests

- Scan a fixture directory containing several workbooks and an unsupported file.
- Mixed scan results: good file, malformed file, encrypted/unreadable file, oversized file.
- External reference detection with target present, missing, ambiguous, and outside scope.
- VBA module/reference extraction from a fixture workbook that contains macros, without running them.
- Re-scan after a file change and confirm the hash/status updates.
- Export HTML/CSV and verify key counts, metadata, escaping, and privacy defaults.
- Cancel a scan and verify partial status/results.

### End-to-end/UI tests

- First launch and empty project state.
- Create a project via native folder dialog.
- Start scan, observe progress, cancel, and resume/re-scan if supported.
- Inspect workbook and finding detail.
- Filter and search findings.
- Export report to a selected location and handle overwrite confirmation.
- Delete app-stored project data without deleting source files.
- Open a prior project after restarting the app.

### Security and adversarial tests

- Zip bomb / unusually large archive metadata.
- Excessive archive entries and deeply nested folders.
- Symlink pointing outside the selected root.
- Paths containing Unicode, spaces, quotes, control characters, and `..` sequences.
- Workbook/sheet/module names containing `<script>`, HTML tags, quotes, and bidi control characters.
- Formula and VBA strings with very large lengths.
- CSV fields beginning with `=`, `+`, `-`, or `@`.
- Malformed OOXML, truncated ZIP, invalid UTF-8 where relevant, invalid relationship targets, duplicate sheet names where allowed by malformed data, and corrupt shared strings.
- Verify no original file hash changes after scanning.
- Verify that external links never trigger a network request.

## 3. Fixture strategy

Build a committed, small synthetic fixture set whose contents are safe for public release. Do not include customer files or copyrighted commercial workbooks. Generate fixtures programmatically where appropriate and keep expected-result files beside them.

Required fixture cases:

1. Simple `.xlsx` with one sheet and formulas.
2. Multiple sheets with cross-sheet formula references.
3. Quoted sheet names and spaces in names.
4. Absolute/relative/mixed cell references.
5. Defined names and named formulas.
6. External workbook references.
7. Hidden and very-hidden sheets where fixture generation can produce them.
8. `.xlsm` with harmless sample VBA source, used only for static extraction.
9. Broken/missing VBA reference if constructible and supported by the parser.
10. Dynamic/indirect references that must remain unresolved.
11. Large but within-limit workbook.
12. Oversized or malformed workbook that should be gracefully rejected.
13. Workbook with malicious-looking display strings for escaping tests.

Never execute the sample VBA to create expected behavior.

## 4. Formula coverage matrix

Maintain a coverage file or test table with columns:

- formula syntax/features;
- fixture and test ID;
- parser version;
- expected AST/reference extraction;
- actual result;
- status (`supported`, `partial`, `unresolved`, `unsupported`);
- known caveat.

At minimum test sheet references, quoted sheet names, range references, names, external workbook links, table/structured references, `INDIRECT`, `OFFSET`, named formulas, and syntax that the selected parser does not support. It is acceptable to report unresolved for unsupported cases; it is not acceptable to guess silently.

## 5. Performance tests

Use synthetic workbooks at several sizes (for example, small, medium, and stress fixtures) and record wall time, peak memory if measurable, file count, formulas processed, and parser errors. Do not state numeric performance guarantees until benchmarks are repeatable on named hardware and build settings.

Test that the UI remains responsive and cancellation is handled for larger scans. Resource limits should be tested at boundary−1, boundary, and boundary+1.

## 6. CI / local command policy

Once scaffolding exists, define a single documented validation sequence. Likely commands will include Rust formatting, Clippy, Rust unit/integration tests, frontend lint/type-check/build, and Tauri build. The actual commands must match the scripts and dependencies that the repository uses.

The agent must report exact commands and results. “Looks good” or “tests should pass” is not a test result.

## 7. Release gates

MVP cannot be tagged release-ready until:

- all unit and integration tests pass;
- no known source-write or execution path exists;
- malicious display strings remain inert in UI and exported HTML;
- source hashes are unchanged across scans;
- partial scan status and parser errors are visible;
- resource limits are enforced;
- privacy defaults are tested;
- the report says what was not inspected;
- Linux packaging has been tested and a Windows build has been attempted/verified before commercial pilot use.
