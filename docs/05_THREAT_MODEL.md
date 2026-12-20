# Threat Model

## Scope

This model covers the MVP desktop app's local scan, persistence, UI, and report export. It is not a formal security certification; revise it as new capabilities are added.

## Assets

- Confidential workbook structure and business logic.
- Local filenames and directory structure.
- Formula references and external dependency paths.
- Extracted VBA metadata/source during analysis.
- Findings and notes that may reveal business operations.
- Integrity of original workbook files.
- Integrity of the user's machine and local project database.

## Trust boundaries

1. Workbook/archive/XML parser boundary.
2. Filesystem boundary between selected root and other local paths.
3. Rust backend ↔ WebView IPC boundary (commands, events, native dialog).
4. Local database, WebView cache, and future report-export boundary.
5. Third-party dependency/build supply-chain boundary.

## Threats and mitigations

| Threat | Example | Required mitigation | Residual risk |
|---|---|---|---|
| Malformed parser input | Crafted OOXML or VBA stream causes crash or oversized allocation. | Dependency audit, size/entry/text limits, malformed fixtures, per-file failure isolation. | Parser/library bugs remain possible. |
| Archive bomb | Small archive expands into enormous content. | Bound member count and decompressed bytes; avoid unbounded extraction. | Parser implementation may expose limited accounting. |
| Archive central-directory abuse | Crafted ZIP forces large central-directory allocation before member limits apply. | Source-file byte cap before opening; entry count check immediately after `ZipArchive::new`; per-file failure isolation. | `ZipArchive::new` still parses the central directory after only the 64 MiB file cap; not a proof of bounded memory. |
| Oversized VBA stream | `vbaProject.bin` decompresses to very large data inside `calamine::vba_project()`. | Read-only ZIP preflight; locate VBA entries by raw name bytes; decompress to `io::sink()` through `take(cap + 1)` (16 MiB cap) before letting calamine read it; skip and report oversized/unreadable VBA entries. | A race-modified file or parser behavior outside the checked path remains a risk; non-VBA XML is bounded by file size and adapter limits, not a full streaming validator. |
| Path traversal | Workbook package member includes `../../...`; symlink escapes root. | Do not extract archive to filesystem; skip symlinks; canonicalize and constrain paths. | Filesystem races require careful handling. |
| Code execution | Macro or formula is executed to “see what it does.” | Absolute prohibition on execution/evaluation; static-only workflow. | Users may choose to execute a workbook themselves outside GridLoom. |
| Frontend command abuse | Compromised UI calls arbitrary read/write command. | Narrow typed commands, least-privilege capability (`core:event:allow-listen`, `core:event:allow-unlisten`, `dialog:allow-open` only), Rust-side validation of IDs/strings/roots, no fs/shell/http bridge. | A vulnerability in privileged Rust code can still compromise the host; custom Tauri commands are callable from the bundled main window by default and must be restricted if more windows or remote content are added. |
| Dialog privilege creep | Picked folder automatically grants broad WebView filesystem access. | Grant only `dialog:allow-open`; do not initialize or permission the fs plugin or asset protocol; Rust revalidates and canonicalizes the returned path. | The dialog plugin compiles `tauri-plugin-fs` for scope types; no fs commands are reachable in this app. |
| Event spoofing or stale progress | Frontend emits a fake `scan-finished`, or old progress overwrites a newer scan. | Do not grant frontend event-emit permissions; emit events only from Rust; sanitize payload fields; guard UI updates by scan ID and report loading state. | A compromised bundled UI can still call permitted commands; event text remains untrusted display data. |
| Cancellation/save race | Cancel arrives while a report is being saved, leaving a completed status. | Recheck cancellation flag under the state mutex before persistence; cancelled/failed runs store status and sanitized summary only; UI never treats them as complete. | Process crash during a save is recovered as `failed` on next open; completed reports are persisted at the end of a scan rather than incrementally. |
| Stored XSS/report injection | Workbook sheet name contains HTML/JavaScript. | Render strings as text nodes; no `dangerouslySetInnerHTML`/`innerHTML`/`eval`; escape HTML in future export; restrictive CSP restricting scripts to `'self'`; fixture/browser smoke with script-like sheet name. | HTML/CSV export is not implemented yet (Phase 5); `style-src 'unsafe-inline'` is a scoped exception for the progress-bar width style and must be removed if possible. |
| CSV formula injection | A filename begins with `=HYPERLINK(...)` and executes on open. | Escape dangerous leading characters and test common spreadsheet applications. | Not implemented yet (Phase 5); no CSV export exists in this build. |
| Privacy leakage | Report includes full paths, formula logic, or VBA source. | Minimize default fields, relative paths, explicit opt-ins, report preview/redaction; disclose stored project root and database path; local SQLite not encrypted at rest. | User can intentionally export or share sensitive reports; WebView cache files share the app data directory with the database. |
| Source modification | Scanner opens workbook in write mode or “repairs” it. | Read-only architecture, no writer dependency in MVP, before/after hash tests. | OS/filesystem race or dependency bug must be tested. |
| False assurance | Empty report is interpreted as proof of safety. | Clear scope statement, limitations, unsupported-feature list, no safety score. | Users may still overinterpret the report. |
| Dependency compromise | Malicious or compromised crate/npm package. | Minimal dependencies, lockfiles, review changes, vulnerability checks where feasible. | Supply-chain risk cannot be eliminated. |
| DoS from huge folders | Millions of files or deeply nested path tree. | Count/depth/size limits, cancellation, progress reporting, safe partial result. | Limits may exclude unusual but legitimate customer folders. |
| Accidental data retention | Extracted VBA stored indefinitely. | Do not persist source by default; confirmed delete-project workflow (UI + cascade); disclose DB location and best-effort Unix `0700`/`0600` permissions. | User-managed backups may retain copies; database and WebView cache files are not encrypted at rest. |

## Attacker assumptions

Assume a workbook can be intentionally malicious even if it was sent by a known contact. Assume filenames and internal strings can be crafted. Assume local users may select the wrong directory. Assume the frontend can make unexpected requests due to a bug. Do not assume a workbook is safe because Office previously opened it successfully.

## Security invariants to verify in code review

- No executable path from workbook contents reaches a process API.
- No network request is triggered by external links or workbook metadata.
- No path outside the selected root is read unless an explicit later feature authorizes it.
- No arbitrary filesystem or shell operation is exposed to the WebView.
- No workbook-derived value is inserted into HTML without escaping.
- No source workbook write operation exists in the MVP analysis path.
- Per-file parser failure does not silently convert to a “clean” result.
- Every partial or unsupported scan is marked as such.

Phase 2 status (2026-12-16): static-only scanning has no process, shell, or
network API; traversal constrains paths to the canonical root and skips
symlinks; report DTOs exclude raw formulas/VBA/absolute paths; per-file
failures/limits are marked partial or failed and never converted to clean
results. UI/export escaping, IPC review, cancellation, and database deletion
remain for later phases. See `docs/18_PHASE2_EVIDENCE.md`.

Phase 3 status (2026-12-16): SQLite persistence uses parameterized
statements, enforced foreign keys, a schema version guard, transactional
write batches, and project deletion cascades. Raw formulas/VBA/defined-name
definitions/cell values remain unpersisted; the selected project root path
is stored on the project row and disclosed. UI/export escaping, IPC review,
cancellation, and UI-level deletion remain for later phases. See
`docs/19_PHASE3_EVIDENCE.md`.

Phase 4 status (2026-12-17): the main-window capability was narrowed to
`core:event:allow-listen`, `core:event:allow-unlisten`, and
`dialog:allow-open` (no `core:default`, filesystem, shell, HTTP, updater, or
event-emit permissions); generated ACL/capability schemas were reviewed.
Production CSP restricts scripts/styles/images/fonts to self (with the
documented `style-src 'unsafe-inline'` progress-bar exception) and
`connect-src` to Tauri IPC; dev CSP adds only the local Vite endpoints. Eight
typed commands validate IDs, names, and canonical folder paths in Rust; the
native folder picker returns a path that Rust revalidates before storage or
scanning. Progress/finished events carry only IDs, stage, actual counts,
current relative path, terminal status, and sanitized summary; the frontend
can only listen. All workbook/project strings render as React text nodes, and
the fixture's `<script>alert(1)</script>` sheet name rendered literally in
browser smoke testing. Cancellation is checked at discovery/workbook/save
boundaries and rechecked under the state mutex before saving; cancelled and
failed runs store no report, and interrupted runs recover as `failed` on open.
The UI exposes confirmed deletion of stored project data without touching
source workbooks. Residual risks: HTML/CSV export and CSV formula injection
are not implemented yet (Phase 5), no native interactive end-to-end automation
is set up, and ad hoc commands are available to the bundled main window by
default. See `docs/20_PHASE4_EVIDENCE.md`.

## Review cadence

Review this model before the first release and whenever any feature adds writing to workbooks, network access, project import, macro-related inspection beyond static parsing, cloud sync, or third-party integrations.
