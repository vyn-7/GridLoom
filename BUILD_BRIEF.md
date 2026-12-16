# AI Coding Agent — Initial Build Brief

Use this as the opening task when giving this repository to a coding agent. `AGENTS.md` is the standing contract; this file defines the first assignment.

## Product

Build Legacy Workbook Rescue Kit, a local-first desktop application that statically inspects supported Excel workbooks and exports an evidence-based rescue report. The intended stack is Tauri 2 + Rust + React/TypeScript + SQLite, but the first task is to verify that the dependency plan is viable. Do not treat intended architecture as permission to assume an API exists.

## Required reading

Read `AGENTS.md`, `README.md`, `docs/00_PROJECT_BRIEF.md`, `docs/02_ARCHITECTURE.md`, `docs/03_ANALYSIS_ENGINE.md`, `docs/04_SECURITY_AND_PRIVACY.md`, `docs/08_TEST_PLAN.md`, `docs/09_IMPLEMENTATION_PLAN.md`, `docs/12_DECISIONS_AND_OPEN_QUESTIONS.md`, and `docs/13_DEPENDENCY_AND_RESEARCH_NOTES.md` before making changes.

## Scope of the first assignment

Complete **Phase 0 and Phase 1 only** from `docs/09_IMPLEMENTATION_PLAN.md`:

1. Inspect the repository and machine state. Do not overwrite existing files or alter global toolchains without approval.
2. Report OS/architecture and exact versions of Rust, Cargo, Node, package manager, Git, and relevant desktop build prerequisites.
3. Check the current official Tauri prerequisites and the verified minimum toolchain versions for the selected frontend toolchain.
4. Prove a minimal Tauri + React/TypeScript desktop skeleton can build on the current development system, or document the concrete blocker. Do not add product UI beyond the minimum skeleton necessary to validate the toolchain.
5. Make a small Rust workbook-reading harness or test module using `calamine` and synthetic fixtures. Confirm exactly what the chosen version can read for `.xlsx` and `.xlsm`.
6. Evaluate `formualizer-parse` for formula AST/reference extraction with no formula evaluation or workbook mutation. Validate the API and license from upstream sources and compile a real test.
7. Build a formula coverage table covering simple A1 references, ranges, quoted sheet names, cross-sheet references, defined names, external workbook references, structured references, `INDIRECT`/dynamic references, and malformed formulas. Mark every case supported, partial, unresolved, or unsupported based on actual tests.
8. Add or generate safe synthetic fixtures only. Never use a private or customer workbook in the public repo.
9. Verify that no workbook macros/formulas are executed and the fixture files' hashes remain unchanged.
10. Record exact versions, licenses, parser limitations, commands, outputs, and the dependency decision in the docs. Update open questions rather than silently assuming features.

## Do not do yet

- Do not implement the full application.
- Do not add SQLite schema, a large dashboard, a graph visualization, account system, cloud service, or updater.
- Do not add AI/model API functionality.
- Do not execute VBA, evaluate formulas, open an Office application, or fetch external links.
- Do not add a new dependency simply because it is listed as a candidate in the spec; validate it first.
- Do not claim broad Excel compatibility based on a couple of sample files.

## Expected deliverables

- A short preflight report with environment versions and any build prerequisites.
- A minimal working desktop shell if the environment supports it, with no extra product features.
- A small Rust parser/read test suite and synthetic fixtures, or a clearly documented blocker with a reproducible error.
- A formula coverage matrix based on actual test results.
- An updated dependency/license note and a decision record for the chosen workbook reader and formula parser.
- Exact commands run, pass/fail results, known failures, and the smallest next implementation task.

## Definition of done

Phase 0/1 is complete only when the critical library assumptions have been tested or explicitly rejected. A successful scaffold alone is not success. A passing parser prototype is not proof that all legacy workbooks are supported. Report findings honestly and stop at the phase boundary; Phase 2 should be a separate task after the evidence is reviewed.
