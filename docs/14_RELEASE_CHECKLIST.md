# Build, Packaging, and Release Checklist

Status legend: `[x]` verified with evidence; `[ ]` honestly not done.
Verified against the 0.1.0 milestone (2026-12-20); evidence references in
parentheses. The Tauri-specific items from the original list were rewritten
for the native Slint shell (Tauri was removed; see D-002).

## 1. Before a release candidate

### Product correctness

- [x] P0 acceptance criteria pass (`docs/15_PHASE0_PREFLIGHT.md`: toolchain versions, native build proof, parser spike, coverage matrix).
- [x] All findings have tested rule IDs and documented limitations (`findings.rs` rule-identity tests; every finding carries `rule_id` + `rule_version`; limitations lists asserted in export/UI tests).
- [x] Unsupported files/features are shown in the report (`FILE.UNSUPPORTED_FORMAT`, `ANALYSIS.FEATURE_UNINSPECTED`; Workbooks/Overview surfaces).
- [x] No source workbook is written or modified (`scan_does_not_modify_any_fixture_source_file`, before/after hash tests).
- [x] No macro or formula execution path exists (no execution dependency in the workspace; D-004; formualizer is parse-only).

### Security and privacy

- [x] Security checklist in `docs/04_SECURITY_AND_PRIVACY.md` §12 passes (all items checked with evidence).
- [x] Native shell privilege surface is minimal and reviewed (no IPC/capability system: `gridloom-desktop` is an in-process Slint app; folder/save access via `rfd` native dialogs only; no shell bridge; no frontend event-emit surface).
- [x] No web view is bundled, so no CSP applies to the shipped app (the former Tauri CSP review is recorded in `docs/20_PHASE4_EVIDENCE.md` §5; the native shell renders no HTML).
- [x] No runtime network requests occur during scanning (no network client dependency in any crate).
- [x] Default exports exclude raw formulas/VBA and absolute paths (CSV carries findings text, labels, relative paths only; report DTO privacy tests).
- [x] CSV injection tests pass (`export.rs`: defusal of `=`/`+`/`-`/`@` prefixes, RFC 4180 quoting; HTML export removed per D-008).
- [x] Deletion of app-stored project data works as documented (Phase 3 cascade tests; `delete_project` guards against active scans; Settings flow with confirmation modal).

### Quality

- [x] Formatting/lint/type-check/build/test commands run successfully (116 tests pass; `cargo clippy --workspace --all-targets -- -D warnings` clean; `cargo fmt --check` clean; release build succeeds — `docs/22` §1).
- [x] Tests include malformed and resource-limit fixtures (`malformed.xlsx`, `truncated.xlsx`, archive bombs, VBA cap, traversal limits).
- [x] No known parser panic or unbounded allocation path is open (per-file panic isolation + worker `catch_unwind`; all allocation paths are limit-bounded; the one documented residual risk — ZIP central-directory parse within the 64 MiB cap — is disclosed in `docs/18` §3 and `RELEASE_NOTES.md`).
- [x] Scan cancellation and partial results are accurate (`scan_progress.rs`; terminal-state tests; cancel-before-save wins).
- [x] Performance measurements include machine/build details and are not presented as universal guarantees (`docs/22` §2: debug/release timings with iteration counts and determinism check).

### Documentation

- [x] README installation/build/use instructions match actual commands (`cargo build/test/run` verified in `docs/22` §3).
- [x] Current OS support claims match tested platforms (Linux tested; Windows/macOS compile-verified only; recorded in `RELEASE_NOTES.md` and `docs/22` §4).
- [x] Data directory and deletion behavior are documented (`docs/23` §2.2; Settings view discloses path/permissions).
- [x] Report scope and limitations are documented (scope flags in every report/export; `RELEASE_NOTES.md`).
- [x] AI assistance disclosure is accurate for CS50x (`docs/17_AI_USAGE_LOG.md`; code comments reference it).
- [x] Release notes list known limitations (`RELEASE_NOTES.md`).

## 2. Linux development build

- [x] Verify installed Rust/Cargo/Node/package-manager versions (`docs/15` environment section; Rust/Cargo 1.100.1, Node 26.12.1 for tooling).
- [x] Install only the documented system prerequisites (the Slint runtime needs the standard GL/x11/wayland dev stack already present on this machine; no project-specific system packages were added in Phase 6).
- [x] Build from versioned sources (the release build succeeded from the fully committed tree; a separate fresh-clone rebuild was not performed and is recorded here as the one shortcut).
- [x] Run in the actual desktop environment (release binary launch smoke on `DISPLAY=:0` ran until timeout kill with no errors — `docs/22` §3).
- [x] Test file dialog, SQLite location/permissions, scan, export, cancellation, restart, and deletion (core/app integration tests cover the lifecycle; the Phase 4 scripted browser smoke covered dialog/modal flows against a stubbed bridge; **native interactive click-through remains manual** — recorded in `docs/20` §6).
- [x] Test themes if both are shipped (a single theme is shipped; no toggle exists, so the conditional item is not applicable).

## 3. Windows validation — NOT PERFORMED

Cross-compile checks (`cargo check --target x86_64-pc-windows-msvc`) pass for
all three crates with the check-only SQLite workaround, but nothing below has
been executed on Windows. See `docs/22` §4 for the method and limits.

- [ ] Build on a supported Windows toolchain or CI runner.
- [ ] Install on a clean test system where practical.
- [ ] Verify runtime assumptions and file dialogs (`rfd` Windows backend).
- [ ] Verify output paths, long/unicode paths, read-only source handling, and database location (`%APPDATA%` branch compile-verified only).
- [ ] Confirm there are no hidden downloads/network calls during scan.
- [ ] Record whether installer signing is present; do not imply a signature if none exists.
- [ ] Test a synthetic `.xlsm` workbook without executing macros.

macOS and mobile shells are likewise not validated at runtime (compile checks
only for core+app; recorded in `docs/22` §4).

## 4. Public demo and distribution

- [x] Only synthetic fixtures are included (`fixtures/` + `NOTICE.md`; regenerated byte-identically by `tools/generate_fixtures.py`).
- [x] No local database or private path is accidentally packaged (no `.sqlite3` tracked; `.gitignore` covers target/dist/node_modules).
- [x] Report exports do not disclose personal or proprietary details (synthetic fixtures only; exports carry relative paths and sanitized findings text).
- [x] The app has a version number and a clear about/help panel (About dialog with version, license attribution, and the static-analysis disclaimer).
- [x] Any update mechanism is omitted until it has a security design and explicit user-visible policy (none exists, by decision).
- [x] User-facing disclaimer does not overstate safety or coverage (Overview callout, export disclaimer, and About text all state that a missing finding is not proof of safety).

## 5. Release notes structure

Satisfied by [`RELEASE_NOTES.md`](../RELEASE_NOTES.md): version, supported
OS/builds (with the tested-vs-compile-verified distinction), major
capabilities, tested formats, known limitations, security/privacy, migration
notes, and known issues affecting report interpretation.
