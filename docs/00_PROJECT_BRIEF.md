# Project Brief

## Working name

**Legacy Workbook Rescue Kit (LWRK)**. The name is provisional and may change after real-user interviews and competitor verification.

## One-sentence definition

A local desktop application that helps a person inventory and understand a folder of important, poorly documented Excel workbooks before repairing, handing off, auditing, or migrating them.

## The problem hypothesis

Many organizations use spreadsheets as lightweight business systems: databases, calculators, reporting engines, workflow tools, and integrations. Over time, workbook logic can outlive its author. Users may not know which sheets feed important figures, which external files are required, what VBA modules exist, or whether a change will alter a critical output.

The problem hypothesis is credible but the commercial evidence is not yet established. The project must test whether users value a structured rescue package enough to pay for it, rather than wanting repair labor alone.

## Proposed product unit

A **rescue package** containing:

- an inventory of supported workbook files and their structure;
- a map of detectable workbook/sheet/formula dependencies;
- findings with evidence, locations, severity, and limitations;
- an inventory of VBA modules and detectable missing references, without running the code;
- a record of unsupported or unresolved features;
- portable HTML and CSV exports;
- later, optional golden-master snapshots to compare user-supplied baseline outputs against later outputs.

## Core principle

The product should make hidden workbook structure more visible without pretending that static inspection reveals all runtime behavior. It must be useful even when it cannot fully understand a workbook, because its report will explain what it could inspect and what remains unknown.

## Hard constraints

- Desktop app, local-first, offline-capable after installation.
- Rust analysis engine with a React/TypeScript desktop UI through Tauri 2, subject to a small technical proof-of-concept.
- No mandatory paid APIs, model APIs, hosting, subscription, or online account.
- Original files are never edited.
- Macros and formulas are never executed by the analyzer.
- No analytics or telemetry by default; no hidden network calls.
- Support `.xlsx` and `.xlsm` first. Other file formats require measured support and dedicated tests.
- All findings are explainable, versioned, and evidence-linked.
- The app must work with synthetic fixtures for demo and grading; real client files are not included in public releases.

## Main stakeholders

- **Primary operator:** accountant, finance/operations professional, analyst, or business owner who inherited a workbook.
- **Possible buyer:** owner, finance lead, accounting practice, consultant, or fractional CFO responsible for a business-critical workbook.
- **Secondary user:** Excel/VBA consultant who needs a repeatable pre-engagement inventory or client handoff report.
- **Developer/student:** builds and explains the software as a CS50x final project and potential portfolio artifact.

## Product posture

Do not market the MVP as a scanner that “certifies safety,” “finds every bug,” “fully understands Excel,” or “guarantees correct results.” Use language such as “detected,” “unresolved,” “review candidate,” and “not inspected.” A report must make uncertainty legible.

## Commercial posture

The engineering prototype and CS50x submission can proceed as a portfolio project. Commercial productization must be gated on user evidence: consenting workbook samples, useful findings that users did not already know, and at least one paid pilot or similarly concrete commitment. See `10_MARKET_VALIDATION.md`.
