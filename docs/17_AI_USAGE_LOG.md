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
  - No Tauri desktop build: system `-dev` packages are missing and installing
    them requires the user's sudo password, so no build success is claimed.
  - No SQLite, UI, report export, graph, or scan pipeline yet (Phase 2+).
  - No live workbook or customer data was used.
- **Tests actually run:** `cargo fmt --all`, `cargo clippy --all-targets -- -D
  warnings`, `cargo test` (26 formula tests, 16 workbook tests; all passed),
  `npm install`, `npm run build` (TypeScript + Vite passed),
  `cargo check -p lwrk-desktop` (failed at `glib-sys` because system `-dev`
  packages are absent).
- **Desktop scaffold added after the first commit:** minimal Tauri 2 shell
  (`src-tauri/`), one typed `app_info` command, strict CSP plus a dev CSP,
  `core:default`-only capability, generated PNG icons, and a one-page React
  skeleton. The native build remains unverified until the user installs the
  documented apt packages.
- **Environment changes:** user-local rustup toolchain at `~/.rustup` and
  `~/.cargo`; `rustfmt` and `clippy` components added. No system packages were
  installed by the agent.
- **Known AI-introduced risks to review:** recursive AST walk depth (bounded by
  the parser's default 256-node height); reliance on calamine's internal shared
  formula translation; resource limits that do not yet bound calamine's own
  allocations.
