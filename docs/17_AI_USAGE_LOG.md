# AI Usage Log

This log records substantial AI-assisted work on the project. It is maintained
for CS50x disclosure and for the author's own review. Entries describe what the
tool produced and what was accepted, modified, or rejected. The student remains
responsible for understanding and defending every part of the code.

## 2026-12-16 — GridLoom branding rename

- **Tool/model:** OpenCode coding agent, DeepSeek V4.1 Flash 1214 Free
  (provider `opencode`).
- **Task:** apply the user-specified product branding **GridLoom** across the
  repository instead of the provisional "Legacy Workbook Rescue Kit (LWRK)"
  name.
- **Changes:**
  - Renamed crates/CLI/desktop identifiers: `gridloom-core`,
    `gridloom-desktop`, `gridloom_desktop_lib`, bin `gridloom-scan`, npm
    package `gridloom-desktop`, Tauri product/title `GridLoom`, identifier
    `com.gridloom.desktop`.
  - Updated all user-facing docs, README, Tauri/React status page, HTML title,
    and fixture generator placeholder text.
  - Regenerated fixtures: only `fixtures/legacy.xls` changed (synthetic
    placeholder string; 73 → 77 bytes); all other fixture bytes unchanged.
  - Updated test expectation for the new placeholder size and regenerated
    `Cargo.lock`, `package-lock.json`, and `MANIFEST.json`.
- **Commands actually run (all passed):** `cargo fmt --all`,
  `cargo clippy --all-targets -- -D warnings`, `cargo test` (82 tests),
  `npm run build`, `python3 tools/generate_fixtures.py` (only `legacy.xls`
  changed), and `cargo run -q -p gridloom-core --bin gridloom-scan -- fixtures`.

## 2026-12-16 — Phase 2 core domain and scan pipeline

- **Tool/model:** OpenCode coding agent, DeepSeek V4.1 Flash 1214 Free
  (provider `opencode`).
- **Task:** implement Phase 2 from `docs/09_IMPLEMENTATION_PLAN.md`: bounded
  traversal, streaming fingerprints, ZIP preflight/VBA cap for Q-008,
  deterministic dependency graph, initial finding catalogue, report DTOs,
  scan pipeline, CLI harness, integration tests, and documentation updates.
- **Output produced by the agent:**
  - New `gridloom-core` modules `archive.rs`, `text.rs`, `fingerprint.rs`,
    `traverse.rs`, `graph.rs`, `findings.rs`, `domain.rs`, `scan.rs`, and
    `bin/gridloom-scan.rs`; changes wiring limits/preflight into `workbook.rs` and
    exports in `lib.rs`.
  - Added Rust dependencies `serde` (derive), `serde_json`, `sha2`, `zip`
    (pinned in workspace `Cargo.toml` and `Cargo.lock`).
  - New deterministic fixtures `unresolved_formula.xlsx` and placeholder
    `legacy.xls`; fixed ZIP timestamps/metadata in `tools/generate_fixtures.py`
    so reruns are byte-identical; updated `fixtures/NOTICE.md`.
  - `crates/gridloom-core/tests/scan_pipeline.rs` with 26 integration tests covering
    mixed folders, determinism, privacy, CLI, traversal/archive limits,
    symlink/non-UTF-8/unreadable paths, graph resolution, source preservation,
    and rescans.
  - Updated docs `03`, `04`, `05`, `09`, `12` (Q-008/Q-009 resolved, Phase 2
    evidence), `13` (dependency table), `15` (status pointers), and new
    `18_PHASE2_EVIDENCE.md`; regenerated `MANIFEST.json` and README status.
- **Modified during the session:**
  - Clippy flagged an 8-argument helper in `scan.rs`; replaced loose arguments
    with a `FailureInfo` struct.
  - ZIP VBA entry matching was changed to inspect raw name bytes after
    reviewing `zip`'s UTF-8 `name()` error path, so a non-UTF-8 prefix cannot
    hide `vbaProject.bin`.
  - Fixture docs and test expectations were aligned with actual scan output
    after running the CLI on `fixtures/`.
- **Rejected / not done:**
  - Adding `LINK.TARGET_MISSING` or `VBA.MISSING_REFERENCE` findings: calamine
    exposes no target-checking or VBA-reference evidence.
  - Persisting or reporting raw formula text, defined-name definitions, VBA
    source, cell values, or absolute paths; tests assert they are absent.
  - SQLite persistence, Tauri commands, product UI, and report export (Phases
    3–5).
- **Commands actually run (all passed):** `cargo fmt --all`,
  `cargo clippy --all-targets -- -D warnings` (0 warnings), `cargo test`
  (82 tests: 14 unit + 26 formula + 26 scan pipeline + 16 extraction),
  `python3 tools/generate_fixtures.py` followed by fixture SHA-256 comparison
  (byte-identical), and
  `cargo run -q -p gridloom-core --bin gridloom-scan -- fixtures` (exit 0, report
  summarized in `docs/18_PHASE2_EVIDENCE.md`).
- **Known AI-introduced risks to review:** `ZipArchive::new` still parses the
  central directory after only the 64 MiB file cap; calamine's internal XML/cell
  allocations are not proven memory-bounded; graph edge limit and scan
  cancellation/progress boundaries remain to be exercised in later phases.

## 2026-12-16 — Phase 0/1 initial build

- **Tool/model:** OpenCode coding agent, DeepSeek V4.1 Flash 1214 Free
  (provider `opencode`).
- **Task:** read the specification pack; perform Phase 0 environment preflight;
  install a user-local Rust toolchain; scaffold the workspace; implement the
  calamine and formualizer-parse adapters; generate synthetic fixtures; write
  and run tests; record results in the docs.
- **Accepted after review/verification:**
  - Workspace layout (`crates/gridloom-core`, Tauri-independent analysis core).
  - `workbook.rs` and `formula.rs` adapters, with explicit partial/unresolved
    states for dynamic references.
  - Synthetic fixture generator (`tools/generate_fixtures.py`).
  - Test suites (formula coverage and workbook extraction).
  - Documentation updates (`docs/15`–`docs/17`, decisions and dependency
    notes).
- **Modified during the session:**
  - Initial formula adapter compiled against a wrong import path; corrected to
    `formualizer_parse::parser::ReferenceType` after the compiler rejected it.
  - Initial workbook adapter produced an unused-variable warning; simplified.
  - `cargo fmt` reformatted the new code before the final test run.
- **Rejected / not done:**
  - No SQLite, product UI, report export, graph, or scan pipeline yet (Phase 2+).
  - No live workbook or customer data was used.
- **Tests actually run:** `cargo fmt --all`, `cargo clippy --all-targets -- -D
  warnings`, `cargo test` (26 formula tests, 16 workbook tests; all passed),
  `npm install`, `npm run build` (TypeScript + Vite passed),
  `cargo check -p gridloom-desktop` (passed after prerequisites were installed),
  `npm run tauri build -- --debug` (passed, 4 Linux bundles), and an 8-second
  launch smoke test with a screenshot check.
- **Desktop scaffold added after the first commit:** minimal Tauri 2 shell
  (`src-tauri/`), one typed `app_info` command, strict CSP plus a dev CSP,
  `core:default`-only capability, generated PNG icons, and a one-page React
  skeleton.
- **System prerequisite install (user-approved):** after the user chose to
  install the Tauri prerequisites, sudo was authenticated through a one-time
  secret prompt (password file deleted immediately after use). The agent ran
  `apt-get install` for the documented packages and changed nothing else.
- **Native build verified afterwards:** `cargo check -p gridloom-desktop` passed;
  `npm run tauri build -- --debug` produced `.deb`, `.rpm`, AppImage, and
  pacman bundles; the binary ran for the 8-second smoke test and a screenshot
  confirmed the window rendered with "IPC reachable. Static analysis only:
  yes." The screenshot was kept in `/tmp/opencode/` only, not committed,
  because it captured the user's desktop.
- **Environment changes:** user-local rustup toolchain at `~/.rustup` and
  `~/.cargo`; `rustfmt` and `clippy` components added. With explicit user
  approval, the Tauri Linux prerequisite packages were installed via `apt-get`;
  no other system packages were touched.
- **Known AI-introduced risks to review:** recursive AST walk depth (bounded by
  the parser's default 256-node height); reliance on calamine's internal shared
  formula translation; resource limits that do not yet bound calamine's own
  allocations.
