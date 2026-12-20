# Phase 6 Evidence — Hardening and Student Demonstration

- **Date:** 2026-12-20
- **Task:** Phase 6 from `docs/09_IMPLEMENTATION_PLAN.md`: full test matrix,
  benchmarks on named synthetic fixtures, Linux installation/normal use,
  Windows packaging (recorded honestly), README + technical design document,
  and a three-minute demo script.
- **Environment:** Linux x86_64, user-local Rust/Cargo 1.100.1
  (`~/.cargo/bin`), 13 synthetic fixtures in `fixtures/`. All numbers below
  are from this machine and are **not** portable performance claims.

## 1. Full test matrix

`cargo test --workspace` — **120 passed, 0 failed** (fmt and
`clippy --workspace --all-targets -- -D warnings` clean):

| Suite | Tests | Covers |
|---|---|---|
| `gridloom-core` unit tests | 24 | archive preflight, fingerprinting, graph model, findings rules, text sanitizing, persistence pragmas, dependencies summarizer, bench percentile helper |
| `gridloom-bench` unit tests | 2 | percentile interpolation and rejection of empty samples |
| `dependencies.rs` | 2 | sheet-level dependency table over fixtures (consistency, dangling edges) |
| `export.rs` | 3 | CSV export: formula-injection defusal (`=`,`+`,`-`,`@`), RFC 4180 quoting with embedded newlines, manifest disclosure |
| `formula_coverage.rs` | 26 | the Phase 1 formula coverage matrix |
| `persistence.rs` | 8 | migrations, schema privacy, restart survival, state transitions, rollback, deletion cascades |
| `scan_pipeline.rs` | 26 (fixture totals updated 2026-12-20 for defined-name resolution + High parse-failure severity) | traversal limits, symlink/escape guards, archive bombs, VBA cap, determinism, privacy scoping, CLI contract |
| `scan_progress.rs` | 4 | real stage/counts reporting and cancellation boundaries |
| `workbook_extraction.rs` | 16 | calamine adapter: sheets, formulas, defined names, VBA names, malformed packages, source immutability |
| `gridloom-app` unit tests | 7 | app info, data-dir init and permissions, project lifecycle, scan lifecycle, honest terminal states, dependency table, worker events |
| `gridloom-desktop` unit tests | 2 | bounded graph layout determinism/grouping, caps and edge-endpoint integrity |

Security-case coverage (also tracked in `docs/04` §12): archive
entry-count/uncompressed-total/compression-ratio bombs, oversized VBA
decompression cap, malformed and truncated packages, symlink and root-escape
traversal, non-UTF-8 paths, unreadable entries, workbook-controlled strings
kept as plain data (no execution, no HTML/CSV injection), raw content absent
from persisted data (schema- and byte-level tests), and read-only source
handling (before/after hash checks).

## 2. Benchmarks on named synthetic fixtures

Harness: `cargo run -p gridloom-core --bin gridloom-bench -- fixtures N`
(`crates/gridloom-core/src/bin/gridloom-bench.rs`). The harness enforces a
determinism check: the structured result must be identical across all
iterations, otherwise it exits non-zero.

Fixture set: the 13 synthetic workbooks in `fixtures/` (8 parsed, 3 partial,
2 failed, 1 unsupported; 26 formulas; 80-node/54-edge graph; 13 findings).

| Build | Iterations | Min | Median | p95 | Max |
|---|---|---|---|---|---|
| debug | 7 | 22.7 ms | 24.1 ms | 27.4 ms | 28.4 ms |
| release | 11 | 4.4 ms | 4.4 ms | 5.5 ms | 5.6 ms |

Determinism held across every iteration in both runs. These are timings of
one developer machine on small synthetic fixtures; they are recorded to show
the pipeline is fast enough for interactive use on such sets and to catch
gross regressions. **No claim is made about production-scale folder sizes.**

## 3. Linux installation and normal use (development system)

- `cargo build --release --workspace` succeeds; binaries at
  `target/release/gridloom-scan`, `gridloom-bench`, `gridloom-desktop`.
- CLI normal use: `./target/release/gridloom-scan fixtures` emits the
  deterministic pretty-JSON report (verified by parsing it: `status partial`,
  13 files, 13 findings).
- Desktop normal use: `./target/release/gridloom-desktop` launch smoke on the
  release binary — the process started and ran until it was killed by the
  4-second timeout (exit 124) with no error output; the window opened on the
  development session (`DISPLAY=:0`). Deeper UI click-through on the native
  binary remains manual (see `docs/20` §6 for the scripted-WebView smoke of
  the former shell and its limits).
- No system-wide installation (deb/rpm/AppImage) is claimed; `cargo build`
  from the repository is the supported install path on this machine.

## 4. Cross-platform verification (2026-12-20) — compile-level

Rust std for the target triples was added with `rustup target add`; every
check below is **compile-only** (`cargo check`). Nothing was linked or
executed for a non-host target, and no Windows/macOS/Android/iOS runtime
behavior has been verified.

**Build-script workaround (recorded):** `libsqlite3-sys` `bundled` needs a
C compiler for the target. For check-only runs we set
`LIBSQLITE3_SYS_USE_PKG_CONFIG=1`, which points the build script at the
host's pkg-config SQLite (3.45.1) and skips C compilation; the emitted link
flags are unused because `cargo check` does not link. Real builds for a
target require that target's C toolchain (MSVC or mingw for Windows, osxcross
or a Mac for macOS, NDK clang for Android).

| Target | gridloom-core | gridloom-app | gridloom-desktop | Notes |
|---|---|---|---|---|
| `x86_64-pc-windows-msvc` | ✓ | ✓ | ✓ | `%APPDATA%` path branch now compile-verified |
| `aarch64-apple-darwin` | ✓ | ✓ | ✓ | |
| `aarch64-apple-ios` | ✓ | ✓ | ✗ `rfd` build script fails | rfd is desktop-only; a mobile shell must not depend on it |
| `aarch64-linux-android` | ✓ | ✓ | ✗ `rfd` build script fails | same rfd cause |

Findings and next steps:

- The **application layer and analysis core are portable as-is** to Windows,
  macOS, iOS, and Android at the compile level.
- The **desktop shell's `rfd` dependency is the only mobile blocker**. A
  future `gridloom-mobile` crate would use Slint's Android backend
  (`backend-android-activity-06` exists in slint 1.19.1) plus per-platform
  folder-selection (Android SAF picker via JNI, iOS document picker), and
  would share `gridloom-app` unchanged.
- Still honestly untested: linking, packaging (MSI/MSIX, .app bundle, APK),
  and any runtime behavior on Windows, macOS, Android, or iOS. The Unix
  permission hardening is `#[cfg(unix)]` and does not apply on Windows;
  Windows ACL handling remains undesigned.

## 5. Documentation

- Root README: updated for the full-Rust pivot and Phase 5 completion.
- Technical design document: `docs/23_TECHNICAL_DESIGN.md` (written from the
  actual code: crate layering, scan pipeline flow, persistence, export,
  graph layout, security boundaries).
- Demo script: `docs/24_DEMO_SCRIPT.md` (three minutes, synthetic fixtures
  only).
- AI assistance disclosures: code comments reference `docs/17_AI_USAGE_LOG.md`;
  the log itself is updated with the Phase 6 session entry.

## 6. What Phase 6 does not claim

- No Windows/macOS/mobile runtime verification (recorded as untested).
- No performance claims beyond the fixture timings above.
- No installer/packaging artifacts (deb/rpm/AppImage/MSI) were produced.
- The native desktop UI has no automated end-to-end driver on this machine
  (tauri-driver/WebKitWebDriver style tooling was not set up; Slint's own
  test infrastructure was not adopted in this phase).
