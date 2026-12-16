# Phase 0 Preflight Report

- **Date:** 2026-12-16
- **Task:** Phase 0 (environment and repository preflight) and Phase 1 (workbook/parser spike) from `docs/09_IMPLEMENTATION_PLAN.md`.
- **Status:** Phase 0 environment checks complete; Rust analysis core builds; **desktop shell build is blocked on missing Linux development headers that require root access.** Phase 1 parser spike is complete with passing tests.

## 1. Machine and OS

| Item | Value |
|---|---|
| OS | Linux Mint 22.3 (Zena), Ubuntu 24.04 base |
| Kernel | 7.0.0-44-generic |
| Architecture | x86_64 |
| CPU | 4 logical cores |
| Memory | 11 GiB |
| Free disk | ~150 GiB on `/` |

## 2. Toolchain discovered

| Tool | Version | Notes |
|---|---|---|
| rustc | 1.100.1 (20ddd0171, 2026-11-25) | Not installed before this task; installed user-local with rustup |
| cargo | 1.100.1 (3acc79c0c, 2026-11-05) | User-local at `~/.cargo/bin` |
| rustup | 1.29.3 (edbc831ce, 2026-11-02) | User-local at `~/.rustup` |
| rustfmt | installed for stable toolchain | Component added during this task |
| clippy | installed for stable toolchain | Component added during this task |
| node | 24.22.3 | Pre-existing, managed by nvm at `~/.nvm` |
| npm | 11.19.1 | Pre-existing |
| pnpm | not installed | npm will be used for the frontend unless a project-scoped change is approved |
| git | 2.43.0 | Pre-existing |
| Python | 3.12.3 | Used only for fixture generation |
| LibreOffice | installed at `/usr/bin/libreoffice` | Not used; the scanner must never invoke it |

### Rust installation performed

Rust was absent from `PATH`. A user-local toolchain was installed to avoid
changing system packages:

```sh
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs -o /tmp/opencode/rustup-init.sh
sh /tmp/opencode/rustup-init.sh -y --default-toolchain stable --profile minimal --no-modify-path
rustup component add rustfmt clippy
```

`~/.cargo/bin` is not on the default `PATH`; commands in this repository use
that prefix explicitly or expect the developer to add it to their shell.

## 3. Tauri system prerequisites

Checked against the official Tauri 2 prerequisites (Linux / Debian-Ubuntu)
documented at <https://v2.tauri.app/start/prerequisites/>.

| Package | Status |
|---|---|
| build-essential | installed |
| curl / wget / file | installed |
| libssl-dev | installed |
| pkg-config | installed |
| libwebkit2gtk-4.1-dev | **missing** |
| libgtk-3-dev | **missing** |
| libayatana-appindicator3-dev | **missing** |
| librsvg2-dev | **missing** |
| libxdo-dev | **missing** |

Runtime libraries such as `libwebkit2gtk-4.1-0` are present, but the `-dev`
packages providing headers and `pkg-config` files are not. `pkg-config
--modversion webkit2gtk-4.1` fails. Therefore Tauri's Rust crates cannot compile
on this machine yet.

The documented command to unblock the desktop shell (requires the user's sudo
password; no agent ran it):

```sh
sudo apt update
sudo apt install libwebkit2gtk-4.1-dev libgtk-3-dev \
  libayatana-appindicator3-dev librsvg2-dev libxdo-dev
```

This is an OS-level change and was **not** applied automatically. Until it is
applied, the `src-tauri` desktop shell remains unbuilt and no Tauri build is
claimed.

## 4. Verified upstream versions (2026-12-16)

| Dependency | Version | License | MSRV | Verification |
|---|---|---|---|---|
| Tauri | 2.13.1 | Apache-2.0 OR MIT | 1.92 | crates.io metadata; current version at time of check |
| tauri-cli | 2.13.1 | Apache-2.0 OR MIT | — | crates.io metadata |
| @tauri-apps/api | 2.13.0 | Apache-2.0 OR MIT | — | npm registry |
| Vite | 8.4.4 | MIT | Node ^20.19.0 or >=22.12.0 | npm registry; Node 24.22.3 satisfies |
| React | 19.3.1 | MIT | — | npm registry |
| calamine | 0.40.0 | MIT | 1.89 | crates.io metadata; released 2026-12-07 |
| formualizer-parse | 4.4.1 | MIT OR Apache-2.0 | not declared | crates.io metadata; released 2026-12-10 |

Rust 1.100.1 satisfies every declared minimum. Vite 8 requires Node
20.19+/22.12+; Node 24.22.3 satisfies it.

### Transitive license scan

`cargo metadata` was inspected for the `lwrk-core` dependency graph. All
resolved transitive crates use permissive licenses (MIT, Apache-2.0,
BSD-3-Clause, ISC-equivalent Unlicense/MIT, Zlib, CC0-1.0/MIT-0/Apache-2.0,
Unicode-3.0). No copyleft-only dependency was found. Notable entries:

- `zlib-rs` 0.6.10 — Zlib license (permissive).
- `r-efi` 7.2.0 — MIT OR Apache-2.0 OR LGPL-2.1-or-later; only relevant to UEFI
  targets and selectable under MIT/Apache-2.0.
- `encoding_rs` 0.8.44 — (Apache-2.0 OR MIT) AND BSD-3-Clause.
- `unicode-ident` 1.0.27 — (MIT OR Apache-2.0) AND Unicode-3.0.

This is a license inventory, not legal advice. Re-run before commercial
distribution.

## 5. Repository state before this task

- No source code, no git repository, no lockfiles. Documentation pack only, as
  declared by `MANIFEST.json`.
- Git identity exists globally (`vyn-7 <ervanecdos2@gmail.com>`); `git init` was
  performed for this work and lockfiles are committed.

## 6. What was built

```text
Cargo.toml                      workspace
Cargo.lock                      resolved Rust versions
crates/lwrk-core/               Tauri-independent analysis core
  src/lib.rs
  src/limits.rs
  src/formula.rs                formualizer-parse adapter, no evaluation
  src/workbook.rs               calamine adapter, read-only
  tests/formula_coverage.rs     26 formula coverage tests
  tests/workbook_extraction.rs  16 extraction tests
fixtures/                       synthetic workbooks + one vendored MIT fixture
tools/generate_fixtures.py      reproducible fixture generator (stdlib only)
```

The core has no Tauri, SQLite, network, shell, or report dependencies.

## 7. Commands run and results

```sh
cargo fmt --all
cargo clippy --all-targets -- -D warnings
cargo test
```

| Command | Result |
|---|---|
| `cargo fmt --all` | passed (no output) |
| `cargo clippy --all-targets -- -D warnings` | passed, 0 warnings |
| `cargo test` | passed: 26 formula tests + 16 workbook tests, 0 failed |

Fixture hashes were recorded before and after the test run. The
`source_bytes_are_unchanged_after_inspection` test also verifies byte equality
for every fixture except the intentionally invalid ones.

## 8. Known limitations recorded during the spike

1. **Tauri desktop shell not built.** Blocked by missing `-dev` packages (section 3).
2. **`calamine::vba_project()` reads the whole `vbaProject.bin` entry into memory
   with no adapter-visible limit.** Our file-size limit bounds the compressed
   file, not decompressed growth. Phase 2 must address this (pre-scan the ZIP
   central directory or add a size-capped reader) before scanning untrusted
   large files.
3. **Defined names lose sheet scope.** `calamine` exposes `(name, definition)`
   but not `localSheetId`; sheet-scoped and workbook-scoped names are
   indistinguishable in the adapter output.
4. **Workbook-level external-link parts are not exposed.** `calamine` 0.40 has
   no public API for `xl/externalLinks/*`; only formula text references are
   available. Reports must not claim a complete external-link inventory.
5. **`LET`/`LAMBDA` local names are reported as named references** and marked
   partial; name resolution requires scope tracking that the parser does not
   provide.
6. **Locale-separated formulas are rejected.** Stored OOXML formulas use commas;
   semicolon-separated input is reported unresolved rather than guessed.
7. Resource limits are guardrails at the adapter iteration layer, not a proof
   that calamine stays within bounded memory for hostile archives.

## 9. Next smallest task

Complete Phase 0's desktop-shell exit criterion after the system prerequisites
are installed: scaffold the minimal Tauri 2 + React/Vite shell, run
`npm run build` and `cargo build` (or `npm run tauri build -- --debug`), and
record the result. Then proceed to Phase 2 (domain model and bounded scan
pipeline), including the ZIP pre-scan fix for item 2 above.
