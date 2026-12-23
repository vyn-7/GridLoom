# Contributing to GridLoom

Start with [the product scope](PRODUCT.md) and [the security model](SECURITY.md).
For a bug, include the OS and CPU architecture, GridLoom version, steps to
reproduce, expected result and actual result. Use a synthetic workbook.
Keep real workbooks, exports, databases, keys and private paths out of issues
and pull requests.

## Development setup

Install stable Rust (1.95 or newer), Cargo, rustfmt and Clippy. The build
compiles SQLCipher and OpenSSL locally.

- **Ubuntu 24.04 x86-64** — install the build tools and desktop headers below.
- **Windows x64** — use the MSVC Rust toolchain, Visual Studio C++ Build Tools
  with the Windows SDK, and Strawberry Perl. Build in an x64 developer shell
  with NMake and Perl on PATH.
- **macOS on Apple silicon** — install Xcode Command Line Tools and use the
  native arm64 Rust toolchain. Check that Perl and Make are on PATH.

```sh
sudo apt-get update
sudo apt-get install build-essential perl pkg-config libgtk-3-dev libxcb1-dev libxkbcommon-dev libwayland-dev
```

From the repository root, run `cargo run --locked -p gridloom-desktop`.
The workspace defaults to the core crate. Use the explicit workspace flag
to include application and desktop tests.

## Before opening a pull request

1. Work on a topic branch and keep the change scoped to one behavior.
2. Add a regression test for a bug or changed behavior. Use the synthetic
   files under `fixtures/`. Regenerate them with
   `python3 tools/generate_fixtures.py` only when changing fixture inputs.
3. Run the checks below. Describe any platform you could not test.
4. Explain the user-visible effect, reproduction steps and verification in
   the pull request. For UI changes, include keyboard and pointer behavior.

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

Keep workbook parsing and editing in `gridloom-core`, application actions
and state in `gridloom-app`, and egui views in `gridloom-desktop`. Preserve
read-only source handling. Test saves against a separate destination.

## Building installers

Run `cargo build --release --locked -p gridloom-desktop` on each target host.
The scripts read the workspace version and use the default Cargo target
directory. Outputs go to `target/dist/`.

| Host | Additional tools | Command |
| --- | --- | --- |
| Ubuntu 24.04 x86-64 | dpkg-dev, desktop-file-utils, jq | `bash tools/package-linux.sh` |
| Windows x64 | PowerShell 7, ImageMagick 7, Inno Setup 6.3+ | `./tools/package-windows.ps1` |
| macOS arm64 | jq, Apple command line tools | `bash tools/package-macos.sh` |

## Recovering from a macOS runner shortage

[macOS desktop](https://github.com/vyn-7/GridLoom/actions/workflows/macos.yml)
runs independently of Windows and Linux. On pushes and manual runs, the
retry workflow checks for a cancelled job with a GitHub runner allocation
annotation and a current branch or tag. It allows up to two retries.
Test failures and ordinary cancellations require investigation. For a pull
request or an exhausted retry budget, open the affected macOS run and choose
**Re-run all jobs** to retry only macOS.

## Maintainer release checklist

1. Confirm the workspace version and lockfile match the intended release.
   Run [CI](https://github.com/vyn-7/GridLoom/actions/workflows/ci.yml) and [macOS desktop](https://github.com/vyn-7/GridLoom/actions/workflows/macos.yml) for
   the release commit. A push of a version tag such as `v0.1.0` also runs CI.
2. Require lint and all three native jobs to pass on that commit. Download
   all three artifacts from runs with the same commit SHA and extract the installers.
3. Test each package on a clean desktop. Launch from the app menu, open
   `fixtures/simple.xlsx`, edit a cell, save a new copy, reopen it and check
   the original is unchanged. Restart, check stored projects, then uninstall.
4. Check signing status before distribution. Windows packages are unsigned
   and macOS uses ad hoc signing without notarization. Arrange trusted signing
   and notarization for public distribution and retest the final files.
5. Attach the three final packages and their SHA-256 checksums to the matching
   GitHub release. Document platform requirements, known limitations and
   workbook compatibility. Update the README links and verify the downloads before announcing the release.

CI creates build artifacts only. Publishing a release is a separate maintainer action.
