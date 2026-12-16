# ADR-0001: Local Desktop Application with a Rust Core

- **Status:** Accepted provisionally; validate through Phase 0 and Phase 1.
- **Date:** 2026-12-16

## Context

The proposed tool scans confidential local Excel workbooks. It needs a trustworthy file-processing core, a usable visual interface, local persistence, and no mandatory hosted service. The developer also wants the project to demonstrate meaningful engineering work for CS50x and a software-engineering portfolio.

## Decision

Build a desktop application using Tauri 2, Rust for the analysis core and IPC command layer, React/TypeScript for the UI, and SQLite for local persistence. Keep analysis code testable outside the desktop shell.

## Alternatives considered

- **Flask/Python local web app:** faster for a small prototype and familiar within CS50, but requires a local server process and does not produce a straightforward native desktop package. Still viable if Rust parsing proves too costly.
- **Electron + TypeScript:** mature desktop ecosystem, but bundles a browser runtime and would place more core file parsing in JavaScript or a separate native bridge.
- **Pure Rust GUI (for example, a native Rust widget toolkit):** fewer languages, but may take longer to achieve the desired dense, polished interface.
- **CLI only:** excellent first parser spike and tests; insufficient as the intended user-facing product on its own.

## Consequences

Positive:

- Native analysis logic and strong type boundaries.
- Desktop packaging without a hosted backend.
- UI can use mature web UI patterns.
- Core can be tested independently.

Negative:

- More than one toolchain and language.
- Tauri permissions, WebView behavior, and platform packaging require care.
- React/Tauri IPC must have typed contracts and security review.

## Validation

- Minimal desktop skeleton builds on Linux.
- Workbook reader/formula parser spike passes fixtures.
- Windows package is built and tested before commercial pilot use.

## Reversal trigger

If the Rust parser ecosystem cannot safely expose the needed workbook metadata or the desktop toolchain creates disproportionate friction, revisit a Python parser/core while retaining the product invariants and local-first design.
