# GridLoom Security and Privacy Rules

This file is the security contract for GridLoom, an open-source, local-first desktop workbook editor. It applies to every change to workbook parsing and editing, persistence, the desktop UI, exports, and dependencies.

## 1. Non-negotiable product invariants

1. **Never execute workbook content.** No VBA, macros, scripts, embedded objects, or external connections are run by the scanner or the app. The scanner never evaluates formulas; it classifies formula risk statically and warns before the file opens (`FORMULA.VOLATILE`, `FORMULA.UNBOUNDED_RANGE`, `FORMULA.CIRCULAR`, alongside `VBA.PRESENT` and `LINK.EXTERNAL_REFERENCE`). The editor interprets formulas with the sandboxed evaluator (`gridloom-core::calculate`: arithmetic, comparisons, concatenation, aggregates, IF-family logic, INDEX/MATCH/VLOOKUP, text functions, math helpers, date serials, criteria functions, same-workbook cross-sheet refs), with per-sheet work, depth, and formula-length caps, no external-workbook references (never followed), no network or filesystem access, and cycles reported as `#CYCLE!`. Evaluation is in-memory display state only: it is never persisted, never written to a saved copy (copies keep stored formulas and caches and carry `fullCalcOnLoad`), and never reaches scan reports. The function library grows toward full Excel coverage; every function lands inside the same sandbox caps, and widening it stays under this section's review trigger. The one place preview text enters the document is merge: merging several cells joins the displayed text into the anchor as literal text, exactly as Excel merges displayed values; a lone formula being merged keeps its formula and file cache. The app itself never launches an office application; a user-initiated **Open in Excel** hands the existing file to the operating system's default handler, spawned directly with no shell. What the OS or Excel does with the file afterwards is the user's own action outside the app boundary, and the UI warns before opening damaged or macro-bearing files.
2. **Never modify source workbooks.** Source files are opened read-only and fingerprinted before and after inspection. Any write attempted against a project's source folder is a defect.
3. **No network access from the scanning engine or UI.** No telemetry, crash uploads, remote models, URL fetching, update checks, cloud sync, or external link checking.
4. **No generic shell or filesystem bridge.** The desktop UI invokes a fixed set of named actions in `gridloom-app`. There is no arbitrary command, path read, path write, or shell execution callable from the view layer.
5. **No unsupported certainty.** A missing finding does not mean a workbook is safe. Separate confirmed structure, parsed references, heuristics, unresolved references, and uninspected features in every report and export.
6. **No raw-value harvesting by default.** Cell values, raw formula text, defined-name definitions, and VBA source are not persisted or displayed. Only metadata, counts, names, normalized references, findings, and coverage notes are kept.
7. **No automatic overwrite.** Exports go only to a destination chosen by the user. If the chosen file exists, GridLoom shows its own confirmation dialog before replacing it.
8. **No cloud account or paid service dependency for core use.**
9. **No fake progress.** Progress reflects actual stages and counts from the scan worker, with indeterminate display until totals are known.
10. **No fabricated technical or market claims.** Documentation and UI copy describe tested behavior only.

## 2. Trust boundaries

| Boundary | Trusted? | Rule |
|---|---|---|
| Workbook contents (ZIP, XML, cell data, formulas, names, VBA metadata) | Untrusted | Parse statically under caps; treat every extracted string as display data |
| Filesystem traversal | Untrusted input paths | Canonicalize root, reject relative or NUL paths, skip symlinks and special files, verify every candidate stays under the canonical root |
| Native egui UI | Presentation only | Renders display-ready state and calls typed methods on `AppState`; never validates paths or authorizes actions |
| UI calls to `gridloom-app` | Trust boundary | Every action is a typed Rust method on the validated app layer; only fixed views and actions exist |
| Local database | Confidential | SQLCipher-encrypted database plus key file in the platform app-data directory; least-privilege permissions where supported |
| Export files | User-controlled output | Written only to a user-chosen location after explicit overwrite confirmation; CSV formula injection is defused |
| Third-party crates | Supply-chain risk | Versions pinned in `Cargo.lock`; review parser, archive, database, and UI dependency updates |

## 3. Current architecture and UI boundary

- `gridloom-core`: analysis engine, domain model, persistence, and exports. It has no UI, network, or shell dependency.
- `gridloom-app`: toolkit-agnostic application layer. Owns projects, scan workers, validation, events, and state transitions.
- `gridloom-desktop`: native Rust and eframe/egui shell. It renders the display models owned in Rust and calls typed `AppState` methods. There is no WebView, HTML shell, JavaScript bridge, CSP, or Tauri IPC.

Rules for the egui shell (`crates/gridloom-desktop`):

- Rust in `main.rs` owns filtering, sorting, formatting, and all state transitions. egui widgets and painters render values; they do not compute trust decisions.
- The view set is fixed: `projects`, `overview`, `workbooks`, `findings`, `dependencies`, and `settings`. No view or action exists outside that set.
- Project creation accepts a name and root path, sends them to `AppState::create_project`, and shows errors from the validated layer. Folder selection uses the native `rfd` dialog, and the path is revalidated in Rust before scanning.
- Workbook-derived text is rendered as literal text labels. egui does not interpret it as markup.
- The CSV export capability is implemented and tested in `gridloom-core::export` and exposed by the desktop shell's workspace header: it shows the exact bytes generated by `gridloom-core` in a preview modal, saves through a native dialog, and handles existing files with an explicit in-app confirmation modal. Editor mutations (formatting, merges, row/column edits, text-only replace) are pure grid operations in `gridloom-core::edit` that flow through the same validated copy-destination guard as value edits; the editor writes basic formatting (fonts, fills, borders, number formats, widths, row heights, merges, freeze panes) into copies. Formula cells display a bounded preview from `gridloom-core::calculate` covering arithmetic, comparisons, concatenation, aggregates, IF-family logic, and INDEX/MATCH/VLOOKUP within the same workbook (display only; the scanner never evaluates, copies keep stored formulas/caches with `fullCalcOnLoad`, and only a multi-cell merge bakes displayed text into the anchor, like Excel). Find & Replace rewrites text values only and never formula sources.
- Every destructive or irreversible action (delete project data, overwrite export) requires explicit confirmation, is disabled while its worker is busy, and reports errors in place.
- Scan cancellation is disabled during `saving_results` because that stage writes the completed report in a closed boundary.

## 4. File access and path policy

- The project root is chosen through the native folder picker or supplied to the validated app layer. Rust rejects empty paths, relative paths, paths containing NUL, and non-directories, then canonicalizes the root.
- Traversal walks entries in sorted order within caps. Symlinks are never followed. Special files are skipped.
- Every candidate file's canonical path must remain under the canonical root.
- Depth, entry count, supported file count, and per-file byte limits are enforced and disclosed in Settings. Limit hits produce partial status and coverage notes.
- Report DTOs store relative paths only. The absolute project root is stored once on the project record for rescanning and is displayed alongside instructions for deleting project data.
- Source workbooks are fingerprinted with streaming SHA-256 before inspection and rechecked after. A changed source yields a `partial` result with `source_changed_during_scan`.
- Archive members are read into memory under caps. Nothing is extracted to disk. Archive path traversal entries are rejected.
- The scanner never opens external targets referenced by workbooks, whether paths or URLs.

## 5. Parser and archive safety

Supported workbook formats in this build are `.xlsx` and `.xlsm`. Every other spreadsheet extension is inventoried as unsupported and is not parsed.

Limits enforced in `gridloom-core` (`limits.rs`, `archive.rs`, `workbook.rs`, `formula.rs`) include:

- 64 MiB maximum source file size
- ZIP central directory preflight: 20,000 entries, 512 MiB declared uncompressed total, 1,000x per-entry compression ratio
- `vbaProject.bin` decompressed to a sink with a 16 MiB cap before calamine sees it
- workbook adapter caps: 512 sheets, 200,000 formula cells, 8,192 characters per formula, 65,536 defined names, 512 VBA module names
- dependency graph edge cap and bounded graph layout (120 nodes and 400 edges drawn)
- discovery caps for entries, depth, and supported files

Requirements for parser changes:

- Use checked arithmetic for counts and allocation sizing.
- Bound compressed and uncompressed sizes, entry counts, XML lengths, and row or column iteration.
- Isolate per-file failures so one malformed workbook does not terminate the whole scan.
- Return sanitized error codes and messages that do not echo parser XML or raw workbook content.
- The scanner must not evaluate formulas; it classifies formula risk statically (`FORMULA.VOLATILE`, `FORMULA.UNBOUNDED_RANGE`, `FORMULA.CIRCULAR`). The editor's evaluator in `gridloom-core::calculate` must stay within the same workbook (external-workbook references are omitted, never followed), sandboxed (no network, no filesystem, work budget, AST/depth limits, formula length, grid bounds), display-only apart from merge joining displayed text, and capped. It must never write preview values into a formula cell's stored cache, a saved copy's formulas, the database, or a report. Any widening of the evaluated function set is a security-review trigger (section 10).
- Keep integration tests proving raw formula text, defined-name definitions, VBA source, cell values, and absolute paths do not appear in report JSON or persisted data.

Known residual risk: `ZipArchive::new` parses the central directory after only the source size cap, and calamine's internal XML and cell allocations are not proven memory-bounded for hostile archives within the cap. Non-VBA archive members are not individually decompressed during preflight.

## 6. Data minimization, persistence, and privacy

Stored locally by default:

- Project name, selected root folder path, created and updated timestamps
- Scan runs: status, timestamps, versions, counts, scope flags, sanitized error summary
- Relative workbook paths, size, modification time, SHA-256 fingerprint
- Sheet names and visibility, module names, defined-name names, counts
- Dependency graph nodes and edges built from normalized references
- Findings, evidence text generated by GridLoom rules, limitations, recommendations, related nodes
- Coverage notes and discovery statistics

Never stored by default:

- Cell values or cell text
- Raw formula strings or defined-name definitions
- VBA source code, declared references, or macro behavior
- Credentials, connection strings, or embedded object payloads
- Whole workbook packages or extracted archive files
- Telemetry or usage analytics

Current storage boundary (`crates/gridloom-app/src/paths.rs`, `crates/gridloom-core/src/persistence.rs`):

- Data lives in the platform app-data directory (`$XDG_DATA_HOME/com.gridloom.desktop` or `~/.local/share/com.gridloom.desktop` on Linux; platform equivalents elsewhere) as `gridloom.sqlite3`.
- The database is encrypted at rest with SQLCipher. A generated key is stored in `db.key` beside the database. On first keyed open, legacy plaintext databases are migrated in place with `sqlcipher_export`.
- The key file sits beside the database, so this protects against casual copying or backup leakage, not against someone with access to the user account. Treat the database and exports as confidential.
- On Unix-like systems, GridLoom makes a best-effort attempt to set the app-data directory to `0700` and the database and key files to `0600`. Permission failures are ignored.
- SQLite may create transient journal or WAL files beside the database. The `0700` directory is the main protection for those siblings.
- Schema changes require a migration and parameterized queries. Foreign keys are enabled, `trusted_schema` is off, writes are transactional, and newer schema versions are rejected.
- Project deletion removes the project row and cascades to all stored runs, reports, findings, and saved paths without touching source workbooks.
- Scan progress events carry only scan and project IDs, stage labels, counts, the current relative path, and terminal status. They never carry workbook contents.
- Exported CSV files are separate user-owned files. The UI tells the user where a file was saved; deleting it is the user's responsibility.

## 7. Export safety

`gridloom-core::export::csv_findings_export` is the only report export path in this build.

- Output includes report version fields, scan scope, coverage limitations, and findings. It never includes raw formulas, cell values, or VBA source.
- All workbook-derived fields pass through RFC 4180 quoting and formula-injection defusal (leading `=`, `+`, `-`, `@`, tab, and carriage return are neutralized) before writing.
- The preview dialog displays the exact generated bytes.
- Saving always opens a native save dialog for a user-selected destination. If the destination already exists, GridLoom opens an explicit confirmation modal with the path and Cancel / Replace file actions. It never writes without that confirmation.
- Write errors leave the project and stored report intact and show an actionable message in the UI.
- CSV findings export is the only export format. Any future export format must keep the same overwrite confirmation, path handling, preview, and injection defenses where relevant.

## 8. Network policy

The scanner core and desktop shell make no network requests. They contain no HTTP client, no analytics, no update checker, and no remote error reporting. External workbook links and connection targets are never opened or checked.

If a future feature proposes network access, it requires:

1. A written product decision and threat model update in `SECURITY.md`.
2. Explicit user consent for the specific action.
3. Proof that core scanning, persistence, and review still work fully offline.
4. Security review of the new endpoint, data sent, and failure handling.

## 9. Threat model summary

| Threat | Mitigation |
|---|---|
| Malicious workbook triggers code execution | Static parsing in the scanner plus pre-open risk findings (volatile, unbounded, circular, external links, VBA); the editor's only evaluation is the capped same-workbook sandbox evaluator (no macros, no external links, no network or filesystem, no persistence; only a multi-cell merge bakes displayed text, like Excel); no office launcher, macro runtime, or shell |
| Archive bomb or huge workbook exhausts resources | File, entry, ratio, uncompressed, sheet, formula, name, and VBA caps; per-file failure isolation; partial status disclosed |
| Zip slip or path escape | Archive members never extracted to disk; canonical root check for every candidate; symlinks skipped |
| Crafted strings exploit UI or report | Native egui text labels only; no HTML or scripting; literal rendering; static rule-generated evidence |
| Sensitive workbook contents persist | Data minimization; no cell values, raw formulas, defined-name definitions, or VBA source in schema or events |
| Local database copied from disk | SQLCipher with key file beside it; `0700`/`0600` best effort on Unix; limitation disclosed in Settings and here |
| Export overwrites user files | Native save dialog plus explicit in-app overwrite confirmation |
| Export formula injection | Formula-start neutralization and RFC 4180 quoting, covered by tests |
| Project data leaks to network | No network client linked in core or shell; no telemetry or update calls |
| Untrusted UI arguments escalate privileges | No generic bridge; allowlisted callbacks and validation in `gridloom-app` |

## 10. Security review triggers

A dedicated security review and a `SECURITY.md` update are required for any change touching:

- File traversal, archive parsing, workbook parsers, formula parsing, or findings rules
- Persistence schema, database encryption, or data deletion
- Desktop UI boundary callbacks, presenter state, or modal confirmation flows
- Report or CSV export paths, preview content, or overwrite handling
- External links, URL handling, or any new dependency that affects parsing, crypto, or networking

Before merging such a change, run the security-relevant tests, verify source workbooks remain byte-identical, and confirm that no new network or shell capability was introduced.
