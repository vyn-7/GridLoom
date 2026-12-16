# Agent Operating Contract

This file governs all AI coding agents and automated contributors working on Legacy Workbook Rescue Kit (LWRK). Read it before modifying anything.

## 1. Mission

Build a trustworthy, local-first desktop application that inventories and analyses supported Excel workbook structures without executing their code or modifying the source files. The primary product value is a usable, evidence-backed rescue report—not a large number of features.

## 2. Required reading order

Before implementing a task, read:

1. `README.md`
2. `docs/00_PROJECT_BRIEF.md`
3. The relevant domain specification(s), especially `docs/03_ANALYSIS_ENGINE.md` and `docs/04_SECURITY_AND_PRIVACY.md`
4. `docs/09_IMPLEMENTATION_PLAN.md`
5. `docs/12_DECISIONS_AND_OPEN_QUESTIONS.md`

For a security-sensitive task, also read `docs/05_THREAT_MODEL.md`. For a UI task, read `docs/06_UI_UX_SPEC.md`. Do not treat this list as a substitute for inspecting the current code.

## 3. Work discipline

- Inspect the repository, current branch, recent changes, and relevant files before editing.
- Identify the smallest end-to-end slice that advances the active phase.
- Before a large change, state the objective, likely files to change, and the tests that will verify it.
- Do not rewrite unrelated files, reformat the whole repository, replace libraries, or restructure modules as incidental cleanup.
- Do not add a new dependency without explaining the need, checking its maintenance and license, and documenting the decision.
- Do not invent APIs, package commands, capabilities, crate features, file-format support, or test results. Read upstream docs or source when uncertain.
- Keep code changes scoped. Prefer a few verifiable commits or small coherent patches over a massive generated implementation.
- Run relevant formatting, lint, type-check, unit, and integration tests after changes. Report the exact commands run and the outcome; do not claim a test passed unless it ran.
- If a test cannot run because the environment lacks a dependency, name the blocker and provide the least-invasive next action. Do not silently skip it.
- Do not ask the user questions that can be resolved by the repository, the documentation, or a safe small experiment. If an irreversible or system-wide decision is genuinely required, stop and ask.
- Do not perform background work or claim work will finish later. Complete the current agreed task or provide a concrete, honest partial result.

## 4. Source-of-truth rules

- Specifications in `docs/` define the intended product behavior. If implementation reality disagrees, document the discrepancy and propose an amendment; do not quietly rewrite the intent to fit the code.
- The code and passing tests define what currently works. Documentation must not claim future features are implemented.
- `Cargo.lock` and the frontend lockfile define resolved versions. Commit both when the project has become an application.
- If documentation is stale, update it in the same change that alters the decision or behavior.
- The original research report described the commercial opportunity as provisional and did not verify live demand. Never call novelty, demand, or willingness to pay “proven” without new evidence.

## 5. Product invariants — do not violate

1. **Never execute workbook content.** No VBA execution, formula evaluation, embedded script execution, macro-enabled automation, workbook auto-open, or external connection activation.
2. **Never modify original workbook files.** The analyzer gets read-only access by design. Any future repair feature requires a separate proposal, copy-on-write design, and explicit approval.
3. **No network access from the scanning engine.** No telemetry, crash uploads, remote model calls, URL fetching from workbook links, automatic update calls, or remote file access in the MVP.
4. **No generic shell command bridge.** Never expose arbitrary shell execution or unrestricted path read/write commands to the webview.
5. **No unsupported certainty.** A missing finding does not mean a workbook is safe. Findings must distinguish confirmed facts, heuristics, unresolved references, and uninspected features.
6. **No raw-value harvesting by default.** Store the minimum information needed. Do not persist entire cell values, VBA bodies, or formula text unless the user explicitly opts in to a specific feature.
7. **No automatic overwrite.** Exports must be written to a user-selected destination; existing files must trigger an explicit overwrite confirmation.
8. **No cloud account or paid service dependency for core use.**
9. **No fake progress.** Progress UI must report actual scan stages/counts or indeterminate progress, not invented percentages.
10. **No fabricated market or technical claims.** Do not claim a finding is “novel,” a rule is comprehensive, or a format is supported without a source, test, or qualified statement.

## 6. Technical rules

- Keep analysis logic in a Rust library/module independent of Tauri commands and UI state.
- Treat Tauri commands as a narrow IPC/API layer. Validate every command argument on the Rust side.
- Use typed request/response DTOs. Do not pass arbitrary serialized Rust internals to the frontend.
- Keep long scans off the UI thread. Support cancellation at clear boundaries and make cancellation safe.
- Use SQLite migrations. Never rely on an ad hoc in-memory schema that changes between runs.
- Do not use regular expressions as the primary formula parser. Use an AST parser behind an adapter and test syntax coverage; use regex only for narrowly scoped heuristic indicators.
- Keep graph node identity stable within a scan. Represent unresolved or ambiguous edges explicitly.
- Treat workbook names, sheet names, VBA source, formulas, paths, and report text as untrusted input.
- Store a rule ID and rule version on findings so later rule changes are auditable.
- Use deterministic outputs for the same file bytes and same analyzer version, except timestamps and explicitly nondeterministic OS metadata.

## 7. Dependency/toolchain rules

Before scaffolding or upgrading:

1. Inspect `rustc --version`, `cargo --version`, `node --version`, and the package-manager version.
2. Check Tauri's current OS prerequisites and minimum supported Rust/Node versions.
3. Avoid changing the system-wide Node, Rust, or package-manager installation without approval. Prefer project-scoped or user-local toolchains where necessary.
4. Verify crate/npm maintenance, licenses, feature flags, build requirements, and platform support.
5. Use the least-capable feature set. In particular, do not enable formula evaluation/mutation features in the analyzer.
6. Commit lockfiles and document any known upstream limitations.

## 8. Security review required for these changes

A dedicated security review is required for any change touching: file traversal, archive parsing, workbook parsers, Tauri capabilities, IPC commands, report HTML, SQL queries, export paths, external links, persistence of formulas/VBA, or dependency updates that affect parsing.

For those changes, update `docs/04_SECURITY_AND_PRIVACY.md` or `docs/05_THREAT_MODEL.md` if the threat boundary changes.

## 9. UI and design rules

- Follow `docs/06_UI_UX_SPEC.md`.
- Design for desktop use with dense technical information, not a generic marketing dashboard.
- Every severity badge must be explained in plain language; color must not be the only signal.
- Provide empty, loading, partial, failure, cancelled, and unsupported states.
- Do not display fake sample findings in a real user's project. Demo data must be visibly marked as demo data.
- No decorative gradients, AI chat panel, animated metrics, fake “AI score,” or unsubstantiated safety score.

## 10. CS50x and authorship

The student must understand and be able to explain the code. For substantial AI-generated code, include accurate comments identifying AI assistance and then review, test, and modify as needed. Maintain a concise AI usage log for the eventual CS50x disclosure. Do not fabricate the student's design choices, debugging story, or claimed manual work in `DESIGN.md`; fill those sections from actual experience.

## 11. Definition of done for an implementation task

A task is complete only when all relevant items are true:

- [ ] Behavior matches the product spec or an explicitly approved decision.
- [ ] Tests cover normal, boundary, malformed, and relevant adversarial inputs.
- [ ] Errors are actionable and do not leak sensitive payloads by default.
- [ ] Source workbooks remain unchanged.
- [ ] Unsupported features are labelled honestly.
- [ ] UI states and accessibility are addressed when UI is affected.
- [ ] Formatting, lint/type-check, and applicable tests have actually run.
- [ ] Documentation is updated.
- [ ] The handoff describes changed files, tests, known limitations, and next smallest step.
