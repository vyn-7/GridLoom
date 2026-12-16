# Decisions and Open Questions

This is the authoritative record for technical/product assumptions. Update it when a decision changes; link major decisions to an ADR if useful.

## Accepted direction (provisional until the proof-of-concept)

### D-001 — Desktop, not hosted web app

**Decision:** build a local desktop application.  
**Reason:** direct local file workflow, privacy posture, no server/database hosting expense, and an installable product.  
**Trade-off:** cross-platform packaging, native dependencies, and updates are more complicated than a simple web app.  
**Reversal condition:** target users strongly prefer a controlled central deployment, or the desktop build cannot support safe/usable parsing.

### D-002 — Rust analysis core, Tauri 2 shell

**Decision:** use Rust for file/graph/domain logic and Tauri 2 for a desktop shell.  
**Reason:** native core, explicit control over filesystem boundaries, and separation between analysis and UI.  
**Trade-off:** more learning and toolchain complexity than a Python/Flask prototype.  
**Validation:** compile a minimal app on the current Linux environment before adding domain complexity.

### D-003 — React + TypeScript UI

**Decision:** use React, TypeScript, and Vite for the interface.  
**Reason:** productive desktop UI development with reusable components and type-checked IPC contracts.  
**Trade-off:** Node frontend tooling is an additional toolchain.  
**Validation:** pin package manager/toolchain and keep frontend code limited to UI behavior.

### D-004 — Static-only workbook analysis

**Decision:** inspect workbook structures without executing macros or formulas.  
**Reason:** safety and predictable local behavior.  
**Trade-off:** some runtime dependencies/behaviors cannot be discovered.  
**Reversal condition:** none for the MVP; execution would require a separate product and threat-model decision, not a small feature addition.

### D-005 — `calamine` as first workbook-reader candidate

**Decision:** test `calamine` first.  
**Reason:** pure-Rust workbook reader with formula and VBA-project-related APIs documented upstream.  
**Trade-off:** API/format details may not cover all real workbooks.  
**Validation:** fixture spike and compatibility matrix before committing to the API surface.

### D-006 — Formula parser behind an adapter

**Decision:** evaluate `formualizer-parse` for formula AST/reference extraction, but isolate it behind an internal adapter and avoid formula evaluation.  
**Reason:** a real parser is preferable to regex-only reference extraction.  
**Trade-off:** parser support and maturity may not match all Excel syntax.  
**Validation:** test structured references, names, external links, dynamic references, quoted sheets, and malformed formulas; record exact limits.

### D-007 — SQLite local persistence

**Decision:** use SQLite with migrations, subject to testing.  
**Reason:** persistent project history with no service to operate.  
**Trade-off:** sensitive data remains on local storage and backup/deletion behavior must be documented.

### D-008 — MVP reports are HTML + CSV

**Decision:** provide standalone HTML and CSV findings exports.  
**Reason:** portable and easy to inspect.  
**Trade-off:** HTML/CSV escaping and spreadsheet formula injection require deliberate protections.

## Phase 1 evidence (2026-12-16)

These entries record what the spike actually verified. They do not upgrade the
product claims beyond the tests in `crates/gridloom-core/tests/`.

### D-005 validation — calamine 0.40.0 accepted for the adapter (with caveats)

**Evidence:** `cargo test -p gridloom-core` reads synthetic `.xlsx` and `.xlsm`
fixtures and extracts sheet names/visibility, formula cells, defined names, and
VBA module names. Exact versions, commands, and outputs are in
`docs/15_PHASE0_PREFLIGHT.md`; the formula matrix is in
`docs/16_FORMULA_COVERAGE_MATRIX.md`.

**Verified facts:**

- formula text is returned without the leading `=`;
- `worksheet_formula` returns shared formulas already translated per cell;
- sheet visibility includes `Hidden` and `VeryHidden`;
- defined names are exposed as `(name, definition)` without `localSheetId`;
- VBA module names are exposed through `vba_project()`/`get_module_names()`;
- VBA source is never extracted or stored by the adapter;
- malformed and truncated packages fail with a per-file error, not a panic.

**Caveats carried into Phase 2:**

- `vba_project()` reads the whole `vbaProject.bin` entry without an
  adapter-visible decompression limit;
- workbook-level external-link parts are not exposed;
- defined-name scope is lost;
- parser memory is not proven bounded for hostile archives.

### D-006 validation — formualizer-parse 4.4.1 accepted for parsing only

**Evidence:** 26 executable formula tests cover A1 references, ranges, quoted
sheets, cross-sheet and 3D references, defined names, external references,
structured references, `INDIRECT`/`OFFSET`/`CHOOSE`, `LET`/`LAMBDA`, spill,
malformed formulas, array constants, and unsupported separators. The adapter
uses only `formualizer_parse::parse`; no evaluation or mutation API is linked.

**Caveats:** `INDIRECT` targets are never resolved; `LET`/`LAMBDA` local names
are reported as named references with a partial status; locale-separated
formulas are unresolved. These are explicit limitations, not guessed
dependencies.

## Open questions — resolve by evidence, not preference

### Q-001 — Exact format coverage

Which `.xlsx` and `.xlsm` metadata does the chosen reader return reliably? Does it expose necessary external-link relationships, hidden/very-hidden states, defined names, VBA module/source, and broken VBA references across representative files?

**Status:** partially answered on synthetic fixtures (2026-12-16). calamine
0.40.0 exposes hidden/very-hidden states, defined names (without scope), VBA
module names (without source by default), and formula text. It does **not**
expose workbook-level external-link relationships or a broken-VBA-reference
API, so those remain unverified and must not be claimed. See
`docs/15_PHASE0_PREFLIGHT.md`.

### Q-002 — Formula parser quality

Which Excel formula constructs can be parsed into correct references? How are named ranges, structured table references, external workbook references, dynamic arrays, `INDIRECT`, `OFFSET`, locale-specific separators, and malformed formulas represented?

**Status:** answered by executable tests for the MVP syntax set (2026-12-16).
Supported: A1 refs, ranges, whole rows/columns, 3D refs, quoted sheets,
defined names (as named references), filename/numeric external refs, structured
table refs, unions/intersections, array constants, `_xlfn` functions. Partial:
`INDIRECT`, `OFFSET`, `CHOOSE`, `LET`/`LAMBDA`, spill. Unresolved: malformed
input and semicolon-separated arguments. See
`docs/16_FORMULA_COVERAGE_MATRIX.md`.


### Q-003 — Graph granularity

Is workbook/sheet-level mapping enough for MVP? Cell-level graphs are more useful but can become huge and are only valid where references are correctly parsed. Start with tested precision, not visual complexity.

### Q-004 — Real customer confidentiality

Will a target user run the tool locally on their own computer, or do they need a consultant to perform the scan? What report content can safely be shared? Test a privacy-preserving service workflow.

### Q-005 — Commercial value

Will users pay for a diagnostic/rescue package, or do they only pay for immediate repair? See `docs/10_MARKET_VALIDATION.md`.

### Q-006 — Windows release

What minimum Windows version and distribution format should be supported first? Test signing/distribution costs and trust warnings before commercial release. Do not promise a signed installer until the signing workflow is established.

### Q-007 — License and dependency risk

Verify exact licenses for selected crates/npm packages and their transitive obligations before release. Maintain an inventory; do not assume a package's current license based on an old blog post.

**Status:** initial inventory recorded 2026-12-16 in
`docs/15_PHASE0_PREFLIGHT.md` section 4 and
`docs/13_DEPENDENCY_AND_RESEARCH_NOTES.md`. Re-run before commercial
distribution.

### Q-008 — VBA entry decompression limit

`calamine::vba_project()` reads the whole `vbaProject.bin` ZIP entry into memory
with no adapter-visible limit. Without mitigation, file-size limits alone are
not a sufficient answer for hostile `.xlsm` files.

**Status:** mitigated in Phase 2 (2026-12-16). `archive.rs` runs a read-only
ZIP preflight before calamine opens a workbook: entry count, checked declared
uncompressed total, per-entry compression ratio, and a capped decompression of
`vbaProject.bin` entries to `io::sink()` (`max_vba_project_bytes` default
16 MiB). Oversized or unreadable VBA entries are not handed to
`vba_project()`; the workbook is marked partial with an explicit coverage note
and `FILE.RESOURCE_LIMIT`/`ANALYSIS.FEATURE_UNINSPECTED` finding. Tests cover
the VBA cap boundary, lying/oversized replacement entries, archive entry limit,
declared-uncompressed boundary, and compression-ratio rejection. Residual risk:
`ZipArchive::new` still parses the central directory after only the 64 MiB
source-file cap, and non-VBA XML decompression is bounded by file-size and
adapter iteration limits rather than a full streaming archive validator. See
`docs/18_PHASE2_EVIDENCE.md`.

### Q-009 — Defined-name and local-name resolution

calamine drops `localSheetId`, and formualizer-parse reports `LET`/`LAMBDA`
locals as named references. Phase 2 needs an explicit resolution policy that
distinguishes workbook names, sheet-scoped names, local bindings, and unknown
identifiers; unresolved names must stay unresolved rather than becoming graph
edges.

**Status:** policy implemented in Phase 2 (2026-12-16). A named reference that
matches a defined name becomes an edge to a `defined_name` graph node marked
**ambiguous** because its scope (workbook vs sheet or local binding) cannot be
verified. A named reference with no matching defined name remains
**unresolved** against an unresolved node (or partial-formula limitation), not
a guessed cell. `LET`/`LAMBDA` local names keep the Phase 1 partial status and
are aggregated into `ANALYSIS.FEATURE_UNINSPECTED`. Defined-name definitions
are omitted from report JSON.

## Phase 2 evidence (2026-12-16)

Full details, limits, graph policy, and command results are recorded in
`docs/18_PHASE2_EVIDENCE.md`.

- Bounded folder traversal skips symlinks, enforces root containment, depth,
  entry, file-count, skip-record, and graph-edge limits, and marks the scan
  partial on any limit or skipped entry.
- Per-file fingerprinting (streaming SHA-256 with a hard byte cap), read-only
  calamine inspection, formula parsing, graph construction, findings, coverage
  notes, and JSON report serialization are implemented in `gridloom-core`.
- `gridloom-scan <folder>` emits deterministic pretty JSON; scanning `fixtures/`
  produces `status: partial`, 13 candidate files (8 parsed, 3 partial, 2
  failed), 1 unsupported file, 26 formulas (20 supported, 4 partial, 2
  unresolved), an 80-node/54-edge graph, and 13 findings.
- Report DTOs exclude raw formula text, VBA source, defined-name definitions,
  absolute paths, and cell values; `scope` flags disclose this.
- Finding rules implemented: `FILE.UNSUPPORTED_FORMAT`, `FILE.PARSE_FAILED`,
  `FILE.RESOURCE_LIMIT`, `SHEET.HIDDEN`, `FORMULA.PARSE_UNRESOLVED`,
  `LINK.EXTERNAL_REFERENCE`, `VBA.PRESENT`, `ANALYSIS.FEATURE_UNINSPECTED`.
  `LINK.TARGET_MISSING` and `VBA.MISSING_REFERENCE` remain unimplemented
  because calamine does not expose the needed evidence.
- Report timestamps are intentionally omitted for deterministic output in
  Phase 2; date fields belong to Phase 3 persistence / Phase 5 export.

## Change protocol

Any decision that affects the language stack, file-format support, macro execution, network behavior, data persistence, licensing, or commercial claims must be updated here and in the relevant specification. Record reason, alternatives, trade-offs, evidence, and reversal conditions.
