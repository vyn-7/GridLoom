# Dependency and Research Notes

## 1. Research standard

Use upstream documentation, source repositories, licenses, release notes, and issue trackers. A search snippet is not enough to verify an API or feature. Record the date checked, exact version, license, minimum toolchain, target support, feature flags, and the specific behavior verified in a test.

Do not let the coding agent invent crate APIs or choose a dependency solely because it appeared in an AI answer.

## 2. Starting dependency candidates

### Tauri 2

- Architecture docs: <https://v2.tauri.app/concept/architecture/>
- Security: <https://v2.tauri.app/security/>
- Capabilities: <https://v2.tauri.app/security/capabilities/>
- Prerequisites: <https://v2.tauri.app/start/prerequisites/>
- Dialog plugin: <https://github.com/tauri-apps/plugins-workspace/tree/v2/plugins/dialog>

Tauri combines Rust application logic with a system WebView. It does not remove the need to secure Rust commands, restrict capabilities, or test platform-specific builds. Check the current minimum Rust and platform prerequisite versions before scaffolding.

### Calamine

- Docs: <https://docs.rs/calamine/latest/calamine/>
- Repository: <https://github.com/tafia/calamine>

The current docs describe a pure-Rust reader for Excel/OpenDocument spreadsheet files and document formula and VBA-project-related APIs. The implementation must verify the exact features needed in fixtures. Reader support does not mean calculation or write support, and it does not imply complete semantic understanding of every workbook.

### Formualizer

- Repository: <https://github.com/McBorisson/Excel-formualizer>

The project advertises a formula parser/AST as well as a larger workbook/evaluation engine. The GridLoom analyzer should use only parsing/reference extraction if the crate's architecture and feature configuration permit a clean separation. Do not enable formula evaluation or workbook mutation for the MVP. Verify project maturity, package/version, license, and test coverage at the point of use.

### Petgraph

- Docs: <https://docs.rs/petgraph/latest/petgraph/>

Use for graph algorithms if needed. Its internal node indices must not become stable persisted identifiers. It is acceptable to begin with a smaller internal graph if it is simpler and sufficient.

### Rusqlite

- Docs: <https://docs.rs/rusqlite/latest/rusqlite/>
- Repository: <https://github.com/rusqlite/rusqlite>

Review the `bundled` feature and target platform behavior. Verify license and build requirements for the resolved version. Use parameterized queries and migrations regardless of driver choice.

## 2a. Verified dependency decisions (2026-12-16)

| Dependency | Resolved | License | Upstream / evidence | API verified in tests | Limitations carried forward |
|---|---|---|---|---|---|
| calamine | 0.40.0 | MIT | <https://github.com/tafia/calamine>, published 2026-12-07, MSRV 1.89 | Sheets, visibility, defined names, formula text (shared formulas translated), VBA module names | No external-link part API; no defined-name scope; VBA entry read is not size-capped (mitigated by our ZIP preflight in `archive.rs`, residual central-directory risk documented) |
| formualizer-parse | 4.4.1 | MIT OR Apache-2.0 | <https://github.com/McBorisson/Excel-formualizer>, published 2026-12-10 | Parse-only AST/reference extraction; no evaluation linked | `INDIRECT` unresolved; `LET`/`LAMBDA` scope absent; locale separators rejected |
| serde | 1.0.230 | MIT OR Apache-2.0 | crates.io metadata, MSRV 1.71 | `derive` serialization of report DTOs | Adds no runtime I/O; strings remain untrusted display data |
| serde_json | 1.0.157 | MIT OR Apache-2.0 | crates.io metadata, MSRV 1.71 | Pretty deterministic JSON output (`ScanReport::to_json_pretty`) | JSON escaping is not HTML escaping; UI/export must render text safely |
| sha2 | 0.11.3 | MIT OR Apache-2.0 | crates.io metadata, MSRV 1.88 | Streaming SHA-256 file fingerprints | Pure hash implementation; hashing is byte-capped |
| zip | 9.9.0 | MIT | crates.io metadata, MSRV 1.89 | Central-directory preflight and capped VBA-entry decompression in `archive.rs`; also pulled in by calamine | Already in dependency graph via calamine; own manifest pins default-features=false, features=["deflate"], matching calamine's feature set. Does not bound central-directory parse allocation itself |
| Tauri | 2.13.1 (built) | Apache-2.0 OR MIT | <https://crates.io/crates/tauri>, MSRV 1.92 | Debug build, 4 bundles, launch and IPC verified 2026-12-16 | Requires Linux `-dev` packages (now installed on this machine) |
| tauri-cli | 2.13.1 (used) | Apache-2.0 OR MIT | crates.io | `npm run tauri build -- --debug` succeeded | System prerequisites needed |
| @tauri-apps/api | 2.13.0 (built) | Apache-2.0 OR MIT | npm registry | `app_info` invoke succeeded in the running window | — |
| Vite | 8.4.4 (planned) | MIT | npm registry; Node ^20.19.0 or >=22.12.0 | — | Node 24.22.3 satisfies |
| React | 19.3.1 (planned) | MIT | npm registry | — | — |

The `gridloom-core` crate enables **no optional calamine features** (default
features are empty) and no formualizer features. `zip` uses
`default-features = false` with only `deflate`; no AES, bzip2, lzma, zstd,
ppmd, xz, or time features are enabled by our manifest. Note that `deflate`
enables `deflate-zopfli` and `deflate-flate2-zlib-rs` per zip 9.9.0's feature
definitions, which pulls in `zopfli`, `flate2`, and `zlib-rs`. No evaluation,
mutation, network, or shell dependency is linked.

Transitive license scan (cargo metadata, re-run 2026-12-16 after Phase 2
dependencies): 63 dependency crates resolved for `gridloom-core` under
`x86_64-unknown-linux-gnu`; all permissive (MIT, Apache-2.0, MIT OR Apache-2.0,
Apache-2.0 OR MIT with BSD-3-Clause or Unicode-3.0, Zlib, 0BSD/MIT/Apache-2.0,
CC0-1.0/MIT-0/Apache-2.0, Unlicense/MIT, and similar). No copyleft-only
dependency was found. Lockfile committed at the repository root.

Phase 2 dependency rationale: `serde`/`serde_json` provide typed, testable
report serialization without hand-rolled JSON escaping; `sha2` provides a
reviewed streaming hash instead of a custom digest; `zip` is already the
archive engine used by calamine, so using it directly for preflight adds no new
archive parser to the trust boundary and lets us enforce entry/size/ratio/VBA
caps before calamine reads the package.


### Frontend

- React: <https://react.dev/>
- TypeScript: <https://www.typescriptlang.org/docs/>
- Vite: <https://vite.dev/guide/>
- Tauri frontend guide: <https://v2.tauri.app/start/frontend/>

Check minimum Node versions for the current Vite/tooling release. Do not assume an older system Node is compatible. Prefer a project/user-scoped runtime instead of silently changing global tools.

## 3. Dependency acceptance checklist

Before adding or upgrading a package, record:

- package/crate and exact resolved version;
- upstream project and last meaningful release/activity;
- license and any transitive license concerns;
- minimum Rust/Node/OS version;
- platform support and native build requirements;
- feature flags enabled and excluded;
- parser/input attack surface;
- why the dependency is better than a standard-library or existing-dependency solution;
- API surface covered by tests;
- known limitations and fallback behavior.

## 4. License policy

Do not assume a project license is permissive based on a package name or marketing text. Review the actual license for the exact version, retain required notices, and confirm whether transitive components affect redistribution. A future commercial distribution may require stricter review than a student prototype.

## 5. Version policy

- Commit `Cargo.lock` for the application.
- Commit the frontend lockfile and use the package manager consistently.
- Avoid broad wildcard dependency versions.
- Upgrade dependencies in small batches with the test suite run before and after.
- Do not use an unmaintained fork without recording the reason and ownership risk.
- Do not auto-update dependencies during application runtime.

## 6. Research provenance

The product premise originated in a provisional concept report, not a completed live market study. Current feature claims and competitor comparisons must be rechecked during implementation and commercial validation. Documentation should say which facts were verified, what was inferred, and what remains a hypothesis.
