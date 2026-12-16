# Phase 0 Preflight Report

- **Date:** 2026-12-16
- **Task:** Phase 0 (environment and repository preflight) and Phase 1 (workbook/parser spike) from `docs/09_IMPLEMENTATION_PLAN.md`.
- **Status:** Phase 0 complete. Rust analysis core builds and passes tests; the minimal Tauri 2 desktop shell compiles, bundles, launches, and reaches the IPC boundary after the required Linux development packages were installed. Phase 1 parser spike is complete with passing tests.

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

| Package | Status before | Status now |
|---|---|---|
| build-essential | installed | installed |
| curl / wget / file | installed | installed |
| libssl-dev | installed | installed |
| pkg-config | installed | installed |
| libwebkit2gtk-4.1-dev | missing | **installed 2.52.6-0ubuntu0.24.04.2** |
| libgtk-3-dev | missing | **installed 3.24.41-4ubuntu1.3** |
| libayatana-appindicator3-dev | missing | **installed 0.5.93-1build3** |
| librsvg2-dev | missing | **installed 2.58.0+dfsg-1ubuntu0.1** |
| libxdo-dev | missing | **installed** |

Initially the `-dev` packages providing headers and `pkg-config` files were
absent even though the runtime libraries were present, so Tauri's Rust crates
could not compile. After the user approved the OS-level change, the following
was run (sudo authenticated once via the session's secret prompt; the password
file was deleted immediately afterwards):

```sh
sudo apt-get update
sudo apt-get install -y libwebkit2gtk-4.1-dev libgtk-3-dev \
  libayatana-appindicator3-dev librsvg2-dev libxdo-dev \
  build-essential curl wget file libssl-dev pkg-config
```

Verified afterwards:

```text
$ pkg-config --modversion webkit2gtk-4.1 glib-2.0 gtk+-3.0
2.52.6
2.80.0
3.24.41
```

The original blocker failure is kept here for the record:

```text
pkg-config exited with status code 1
> PKG_CONFIG_ALLOW_SYSTEM_CFLAGS=1 pkg-config --libs --cflags glib-2.0 'glib-2.0 >= 2.70'
Package 'glib-2.0', required by 'virtual:world', not found
The system library `glib-2.0` required by crate `glib-sys` was not found.
```

No system packages other than the Tauri prerequisites above were changed.

## 4. Verified upstream versions (2026-12-16)

| Dependency | Version | License | MSRV | Verification |
|---|---|---|---|---|
| Tauri | 2.13.1 | Apache-2.0 OR MIT | 1.92 | crates.io metadata; current stable at time of check |
| tauri-build | 2.8.1 | Apache-2.0 OR MIT | — | crates.io metadata; `tauri-build` is versioned on a different line than `tauri` and has no 2.13.x release |
| tauri-cli | 2.13.1 | Apache-2.0 OR MIT | — | crates.io metadata |
| @tauri-apps/api | 2.13.0 | Apache-2.0 OR MIT | — | npm registry |
| @tauri-apps/cli | 2.13.1 | Apache-2.0 OR MIT | — | npm registry |
| Vite | 8.4.4 | MIT | Node ^20.19.0 or >=22.12.0 | npm registry; Node 24.22.3 satisfies |
| React | 19.3.1 | MIT | — | npm registry |
| TypeScript | 7.0.2 | Apache-2.0 | Node >=16.20.0 | npm registry |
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
Cargo.toml                      workspace (lwrk-core + lwrk-desktop)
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
src-tauri/                      minimal Tauri 2 shell
  src/lib.rs                    app_info IPC command, no product logic
  src/main.rs
  tauri.conf.json               strict CSP, dev CSP for Vite HMR
  capabilities/default.json     core:default only; no fs/shell/dialog grants
  icons/                        generated flat PNG icons
src/                            minimal React 19 skeleton (one status page)
  main.tsx, App.tsx, styles.css
index.html, vite.config.ts, tsconfig.json, package.json
package-lock.json               committed npm lockfile
```

The core has no Tauri, SQLite, network, shell, or report dependencies. The
desktop shell currently exposes one typed command (`app_info`) so the IPC
boundary can be verified; it has no scan, file-dialog, or report features yet.

## 7. Commands run and results

```sh
cargo fmt --all
cargo clippy --all-targets -- -D warnings
cargo test
npm install
npm run build
cargo check -p lwrk-desktop
npm run tauri build -- --debug
```

| Command | Result |
|---|---|
| `cargo fmt --all` | passed (no output) |
| `cargo clippy --all-targets -- -D warnings` | passed, 0 warnings |
| `cargo test` | passed: 26 formula tests + 16 workbook tests, 0 failed |
| `npm install` | passed: 29 packages, 0 vulnerabilities reported |
| `npm run build` (`tsc --noEmit && vite build`) | passed: TypeScript check clean, 18 modules transformed, `dist/` produced |
| `cargo metadata --locked` | passed after lockfile update |
| `cargo check -p lwrk-desktop` | passed after prerequisites were installed (finished in 1m 56s) |
| `npm run tauri build -- --debug` | passed: debug binary built; 4 Linux bundles produced |
| launch check (`timeout 8s ./target/debug/lwrk-desktop`) | stayed running for the full timeout with no stderr output (exit 124), so the window opened |
| visual check (screenshot) | window rendered the status page and reported "IPC reachable. Static analysis only: yes." |

Bundle artifacts produced by the debug build (not committed; `target/` is
ignored):

- `target/debug/bundle/deb/Legacy Workbook Rescue Kit_0.1.0_amd64.deb`
- `target/debug/bundle/rpm/Legacy Workbook Rescue Kit-0.1.0-1.x86_64.rpm`
- `target/debug/bundle/appimage/Legacy Workbook Rescue Kit_0.1.0_amd64.AppImage`
- `target/debug/bundle/pacman/Legacy Workbook Rescue Kit_0.1.0_x86_64.tar.gz`

The AppImage bundling step downloaded `AppRun` and `linuxdeploy` helpers from
GitHub. That is a **build-time** action by the Tauri bundler, not runtime
network access by the application. The analysis core still performs no network
access.

The workspace sets `default-members = ["crates/lwrk-core"]`, so plain `cargo
test` and `cargo clippy` stay runnable without GUI system libraries. The
desktop crate is built explicitly with `-p lwrk-desktop`.

Fixture hashes were recorded before and after the test run. The
`source_bytes_are_unchanged_after_inspection` test also verifies byte equality
for every fixture except the intentionally invalid ones.

## 8. Known limitations recorded during the spike

1. **The desktop shell is a skeleton only.** It compiles, bundles, launches, and
   proves the typed IPC boundary, but it has no scan workflow, file picker,
   persistence, or report UI. Those remain later phases.
2. **`calamine::vba_project()` reads the whole `vbaProject.bin` entry into memory
   with no adapter-visible limit.** Our file-size limit bounds the compressed
   file, not decompressed growth. Phase 2 added a read-only ZIP preflight that
   enforces entry/declared-size/ratio limits and a capped VBA-entry
   decompression check before calamine opens the file; central-directory parse
   memory remains a documented residual risk (`docs/18_PHASE2_EVIDENCE.md`).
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

Phase 0 and Phase 1 are complete. Phase 2 (domain model and bounded scan
pipeline), including the ZIP pre-scan fix for item 2 above, was completed
2026-12-16 — see `docs/18_PHASE2_EVIDENCE.md` for the implemented preflight and
its residual central-directory risk. The next smallest task is Phase 3
(SQLite schema/migrations and repository functions). Do not begin Phase 4 UI
work before the Phase 2 core has deterministic fixture-folder results and
Phase 3 persistence tests pass.

Phase 0 exit evidence on this machine:

- the native binary `target/debug/lwrk-desktop` builds and launches;
- the status page reaches the `app_info` command and displays "IPC reachable";
- the Tauri bundler produced `.deb`, `.rpm`, AppImage, and pacman artifacts.
