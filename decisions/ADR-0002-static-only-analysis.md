# ADR-0002: Static-Only Workbook Analysis

- **Status:** Accepted; this is an MVP invariant.
- **Date:** 2026-12-16

## Context

Macro execution and formula recalculation could expose the host to malicious code, trigger external actions, require proprietary/OS-specific software, and create misleading assumptions about behavior. The product's first value is a safe inventory and review package.

## Decision

Read supported workbook structures and source text as data only. Do not execute VBA, evaluate formulas, activate external links/connections, or launch office software as part of a scan.

## Consequences

The tool can map only dependencies visible in static structure and supported syntax. It cannot claim that a workbook's outputs are correct or that all runtime dependencies were found. Reports must state unresolved constructs and unsupported features.

## Revisit policy

A request for macro execution, workbook repair, or live calculation is not a normal feature request. It requires a new ADR, threat model, product scope, and explicit evaluation of safe isolation and platform behavior. It cannot be slipped into the MVP.
