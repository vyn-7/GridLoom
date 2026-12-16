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
3. Rust backend ↔ WebView IPC boundary.
4. Local database and report-export boundary.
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
| Frontend command abuse | Compromised UI calls arbitrary read/write command. | Narrow commands, Tauri capabilities, Rust-side validation, no shell bridge. | A vulnerability in privileged Rust code can still compromise the host. |
| Stored XSS/report injection | Workbook sheet name contains HTML/JavaScript. | Render strings as text; escape HTML; no `dangerouslySetInnerHTML`; CSP. | Template mistakes may reintroduce issues. |
| CSV formula injection | A filename begins with `=HYPERLINK(...)` and executes on open. | Escape dangerous leading characters and test common spreadsheet applications. | Exact behavior varies by application and locale. |
| Privacy leakage | Report includes full paths, formula logic, or VBA source. | Minimize default fields, relative paths, explicit opt-ins, report preview/redaction. | User can intentionally export or share sensitive reports. |
| Source modification | Scanner opens workbook in write mode or “repairs” it. | Read-only architecture, no writer dependency in MVP, before/after hash tests. | OS/filesystem race or dependency bug must be tested. |
| False assurance | Empty report is interpreted as proof of safety. | Clear scope statement, limitations, unsupported-feature list, no safety score. | Users may still overinterpret the report. |
| Dependency compromise | Malicious or compromised crate/npm package. | Minimal dependencies, lockfiles, review changes, vulnerability checks where feasible. | Supply-chain risk cannot be eliminated. |
| DoS from huge folders | Millions of files or deeply nested path tree. | Count/depth/size limits, cancellation, progress reporting, safe partial result. | Limits may exclude unusual but legitimate customer folders. |
| Accidental data retention | Extracted VBA stored indefinitely. | Do not persist source by default; delete-project workflow; disclose DB location. | User-managed backups may retain copies. |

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

## Review cadence

Review this model before the first release and whenever any feature adds writing to workbooks, network access, project import, macro-related inspection beyond static parsing, cloud sync, or third-party integrations.
