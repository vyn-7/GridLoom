# Security and Privacy Requirements

These requirements are mandatory. A workbook analyzer receives untrusted files that can contain confidential business logic, malformed archives, crafted metadata, and executable macro code. Its security boundary must be defined before feature work.

## 1. Security goals

1. Never execute the workbook's embedded code or connections.
2. Never modify the original workbook.
3. Prevent a crafted file or directory tree from exhausting memory/disk or crashing the whole app.
4. Prevent workbook-controlled strings from executing as HTML/JavaScript in the report or UI.
5. Keep analyzed content local and minimize persistence.
6. Keep the Tauri frontend's OS permissions narrow.
7. Make scan scope, errors, and limits visible to the user.

## 2. Trust boundaries

- **User-selected local files:** untrusted input, even if supplied by a customer or colleague.
- **Rust parser:** processes untrusted inputs; it must have resource limits and tests.
- **WebView frontend:** trusted only for presentation, not for authorization or path validation.
- **Tauri IPC:** a trust boundary. Validate request DTOs and authorize each action in Rust.
- **SQLite database:** local but may contain confidential paths, metadata, formula relationships, and findings.
- **Export files:** can reveal workbook names and structure; HTML output can also be opened outside the app and must be escaped.
- **Third-party libraries:** potential supply-chain and parser risk; pin versions through lockfiles and review updates.

## 3. File access and path policy

- Folder selection uses a native dialog.
- Rust canonicalizes and validates the chosen root before scanning.
- Skip symlinks and special files by default.
- Do not follow symlinks to paths outside the selected root.
- Apply directory depth, entry count, supported file count, and file-size limits.
- Validate that every candidate path belongs to the approved scan scope after canonicalization.
- Store relative paths for display where possible. If the absolute root is stored for rescanning, disclose it and provide project deletion.
- Never accept an arbitrary output path from an untrusted frontend payload without validation and a user-selected destination.
- Do not overwrite an existing report without an explicit confirmation.

## 4. Archive and parser safety

Modern Excel formats are container packages. Treat their archives and XML as attacker-controlled.

- Enforce compressed file size, declared/uncompressed total size where obtainable, entry count, per-entry size, XML/text length, formula length, module length, and aggregate cell/row limits.
- Avoid unbounded `read_to_string` or whole-archive decompression for unknown-sized members.
- Reject path traversal entries and never extract workbook archive members to arbitrary filesystem locations. Prefer reading needed members in memory under limits.
- Use checked arithmetic for counts and allocation sizing.
- Handle parser panics as defects to fix; where feasible, contain per-file errors so one bad workbook does not end the project scan.
- Do not automatically retry a maliciously large file with higher limits.
- Make limits explicit in documentation and errors. Limits can be tuned after tests and real-workbook trials, but never removed without an alternative resource model.

## 5. Code-execution prohibition

Never:

- invoke Microsoft Excel, LibreOffice, Wine, or another office application to execute macros as part of a scan;
- call `Shell`, `Command`, PowerShell, bash, JavaScript, Python, or any other execution facility based on workbook content;
- evaluate formulas using a third-party spreadsheet engine in the analyzer;
- open external workbook URLs or external data connections;
- auto-open source workbooks or launch embedded objects;
- execute VBA to “test” whether it works.

Static source inspection is permitted, but all extracted content remains data. A warning about a possible side effect is not a behavioral guarantee.

## 6. Data minimization and retention

Default persistent data may include:

- user-created project name;
- chosen root path if rescanning requires it;
- relative file paths, size, timestamp, SHA-256 fingerprint;
- sheet names/visibility, formula counts, references, graph edges, findings, parse errors, scan status, version numbers;
- user notes and acknowledgements if implemented.

Do not persist by default:

- all cell values;
- raw formula text;
- full VBA module source;
- credentials, connection passwords, tokens, or embedded data extracts;
- entire workbook packages;
- workbook data in logs or telemetry.

Because paths, formula references, names, and findings can still reveal business structure, treat SQLite and reports as confidential user data. Do not claim at-rest encryption. Use OS file permissions and document where the database lives. Provide a clear “delete project and its stored scan data” action. Explain that exported reports are separate files and must be deleted by the user if needed.

## 7. Network policy

The scanner core makes no network calls. The MVP must not include analytics, usage telemetry, remote error reporting, remote model calls, URL fetching, external link checking over the network, cloud sync, or automatic updates. Package managers may access the network during developer installation/build, but runtime scanning must work offline.

If a later feature proposes network access, it requires a written decision in `docs/12_DECISIONS_AND_OPEN_QUESTIONS.md`, a threat-model update, a clear consent UI, and proof that the core analyzer still works without it.

## 8. Tauri hardening

- Use the least-privilege capability set; define a named capability rather than enabling a broad default.
- Only grant the permissions required for native dialogs and chosen export workflow.
- Avoid granting broad filesystem access to the frontend.
- Do not expose generic shell/process plugins.
- Keep remote origins disabled; load only bundled assets in the shipped app.
- Configure a restrictive Content Security Policy appropriate for the build. Do not add `unsafe-eval` or broad remote `connect-src` allowances merely to silence errors.
- Avoid multiple windows unless required; do not create privileged windows from frontend-controlled content.
- Validate all Rust commands independently of frontend validation.
- Keep third-party plugins to a minimum and audit their permissions.

## 9. Frontend and report injection

- Workbook content is untrusted text.
- Never use `dangerouslySetInnerHTML` for workbook-derived content.
- HTML report templates must escape all workbook names, formulas, sheet names, source excerpts, paths, and notes.
- Do not embed scripts sourced from workbook data.
- Use a restrictive CSP for generated reports where practical; ensure the report remains usable offline.
- CSV exports must neutralize spreadsheet formula injection for fields beginning with values such as `=`, `+`, `-`, or `@` when opened in spreadsheet software. Document any reversible escaping applied.
- Avoid leaking full absolute paths in exported reports by default; allow relative paths with optional explicit path inclusion.

## 10. Database safety

- Use parameterized SQL statements.
- Apply foreign keys and schema migrations.
- Bound database result sets and text sizes.
- Do not trust imported/exported project bundles; if bundle import is later added, treat it as untrusted archive input and add separate limits/tests.
- Make deletion transactional where appropriate and handle partial deletion errors clearly.
- Do not log sensitive SQL payloads or raw data.

## 11. Cancellation, crash, and errors

- Cancellation must not leave the UI showing “complete.”
- A partially scanned project must be marked partial/cancelled and distinguish completed files from skipped/failed files.
- Error messages should include a safe relative path and short cause, not raw memory dumps or complete source strings.
- Internal diagnostic logs, if implemented, must be opt-in/local and redact sensitive values by default.

## 12. Security acceptance checklist

- [ ] Scan source hashes before/after and verify originals unchanged.
- [ ] Test traversal and symlink escape.
- [ ] Test archive bombs, huge entry counts, oversized formula/module text, malformed XML, invalid paths, and truncated files.
- [ ] Test workbook names and cells containing HTML/script payloads in the UI and HTML export.
- [ ] Test CSV formula injection cases.
- [ ] Test cancellation and interrupted scans.
- [ ] Confirm no network requests are made during scanning.
- [ ] Review Tauri capabilities, CSP, and IPC command list.
- [ ] Confirm raw formulas/VBA are not persisted or exported without explicit opt-in.
- [ ] Confirm a user can delete local project data.
