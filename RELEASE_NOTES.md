# Release Notes — GridLoom 0.1.0 (CS50x milestone, 2026-12-20)

Internal milestone release of a local-first desktop application that
statically inventories supported Excel workbooks and produces an
evidence-backed rescue report. This is a **demonstration release**: it ships
source-level verification, not installers.

## Version and supported OS/builds

- Version 0.1.0 (workspace `version`, shown in-app and in exports).
- **Tested:** Linux x86_64 (development machine), debug + release builds;
  release desktop launch smoke and CLI run verified.
- **Compile-verified, runtime-untested:** Windows `x86_64-pc-windows-msvc`,
  macOS `aarch64-apple-darwin` (all crates); iOS/Android (core + app only;
  the desktop shell's `rfd` dialogs are desktop-only). See
  `docs/22_PHASE6_EVIDENCE.md` §4.

## Major capabilities

- Bounded, read-only folder scanning of `.xlsx`/`.xlsm` with per-file failure
  isolation, resource limits, and honest `partial` status on any limit hit.
- Workbook inventory: sheets/visibility, formula counts, defined-name names,
  VBA module names (names only), fingerprints, parse status.
- Formula reference parsing (no evaluation) with a deterministic dependency
  graph and explicit `resolved`/`ambiguous`/`unresolved` edges.
- Defined-name resolution: name references resolve through their definitions
  (read from the workbook, parsed with the same static parser, definition text
  never persisted). Unreadable files report `FILE.PARSE_FAILED` at High.
- Findings with rule IDs + versions, evidence, limitations, and
  recommendations; severity/confidence badges explained in plain language.
- Sheet-level dependency table plus a bounded graph overview (table remains
  the complete accessible alternative).
- Local SQLite persistence (schema v1): projects, scan runs, reports;
  restart survival; interrupted-run recovery; cascade deletion.
- CSV findings export: manifest (versions, scope, counts, limitations),
  RFC 4180 quoting, spreadsheet formula-injection defusal; in-app preview of
  the exact saved bytes.

## Improvements over the phase goals

- Full-Rust native Slint shell (Tauri/React shell removed; D-002).
- CSV-only reports (HTML output removed before any release; D-008).

## Tested formats

- `.xlsx` and `.xlsm` via calamine 0.40 (structure only). Other formats are
  recorded as unsupported, not guessed.

## Known limitations

- Static analysis only: **a missing finding is not proof of safety.**
- ZIP central-directory parsing is bounded only by the 64 MiB file cap
  (documented residual risk, `docs/18` §3).
- At-rest encryption (SQLCipher) protects against casual copying; the key file lives beside the database, so it does not protect against a compromised user account. Unix permission hardening is best-effort (0700/0600).
- Graph overview renders a bounded slice (≤120 nodes / ≤400 edges) with
  disclosure; cell-level edges have no dedicated UI.
- `LINK.TARGET_MISSING` and `VBA.MISSING_REFERENCE` rules are unimplemented
  (calamine does not expose the needed evidence).
- Finding acknowledgement (user statuses/notes) is deferred (optional P1).
- No Windows/macOS/mobile runtime verification, installers, or update
  mechanism (update mechanism intentionally omitted).

## Security and privacy

- No network access from the analysis engine; no telemetry; no accounts.
- Workbook code is never executed; source workbooks are opened read-only and
  hash-checked before/after inspection.
- Raw formula text, cell values, VBA source, and defined-name definitions are
  never stored, displayed, or exported; absolute paths are never stored
  (relative paths only; the chosen project root is stored for rescanning and
  disclosed).
- CSV injection defense is tested; the `'` defusal prefix is documented and
  visible by design.

## Migration notes

- None (first release). The database schema is version 1; newer schemas are
  rejected with a clear error rather than migrated blindly.

## Known issues affecting report interpretation

- Partial scans mean the counts describe only what was actually scanned.
- Unresolved/ambiguous dependency rows require manual review; they are
  listed, never guessed.
