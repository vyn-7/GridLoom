# AI Usage Log

This log records substantial AI-assisted work on the project. It is maintained
for CS50x disclosure and for the author's own review. Entries describe what the
tool produced and what was accepted, modified, or rejected. The student remains
responsible for understanding and defending every part of the code.

## 2026-12-16 — Phase 0/1 initial build

- **Tool/model:** OpenCode coding agent, DeepSeek V4.1 Flash 1214 Free
  (provider `opencode`).
- **Task:** read the specification pack; perform Phase 0 environment preflight;
  install a user-local Rust toolchain; scaffold the workspace; implement the
  calamine and formualizer-parse adapters; generate synthetic fixtures; write
  and run tests; record results in the docs.
- **Accepted after review/verification:**
  - Workspace layout (`crates/lwrk-core`, Tauri-independent analysis core).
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
  `cargo check -p lwrk-desktop` (passed after prerequisites were installed),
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
- **Native build verified afterwards:** `cargo check -p lwrk-desktop` passed;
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
