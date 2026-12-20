# Market Validation and Commercial Gates

## 1. Status of the idea

The selection of GridLoom was a provisional hypothesis in the source research report. That report expressly stated that live competitor research, current marketplace checks, and willingness-to-pay evidence had not been verified. This document preserves that uncertainty. A good prototype is not evidence of demand.

## 2. Target segment to test first

Start with Excel/VBA contractors, bookkeepers/accountants, fractional finance consultants, and small operations/finance teams who maintain workbooks they did not author. They are accessible potential users and may already have a reason to inspect, fix, document, or hand off a workbook.

Do not assume all spreadsheet users are potential customers. The target is a person who has responsibility for a consequential workbook and a trigger that makes inspection urgent.

## 3. Competing alternatives to investigate

Research actual current capabilities and pricing—not just product names—before asserting differentiation:

- Microsoft Excel's built-in tracing and formula-auditing tools.
- Rubberduck VBA and other open-source VBA development/testing tools.
- Financial-model audit tools such as Operis OASIS and other current alternatives.
- Independent Excel/VBA repair, audit, and documentation freelancers.
- Consulting teams that produce model documentation or migration packages.
- General workbook inspection, formula mapping, and dependency tools found through live search.

For every alternative record current source URL, access date, last release/version if available, target user, file-format support, folder-level analysis, external-link handling, graph features, report exports, testing/snapshot features, price/license, platform constraints, and verified gaps. Do not infer absence of a feature from a marketing page that omits it; test docs or demos when possible.

**Owner-raised alternatives (2026-12-20, first internal validation signal):**
Microsoft Excel's built-in repair (Open and Repair) and online workbook-repair
websites. Working differentiation hypothesis, subject to the live research
above: both are reactive, single-file *recovery* — Excel's tool silently drops
what it cannot salvage and keeps no inventory; online services require
uploading confidential workbooks. GridLoom is the step *before* repair:
read-only, local-only, whole-folder inventory + dependency map + evidence
report for scoping a handoff, audit, or migration. It does not compete on
repair and must never claim to. Per §7: if target users consistently want only
immediate repair, that is disconfirming evidence for the current framing.

## 4. Core commercial question

Will a customer pay for a structured rescue package (inventory + dependency/risk report + clear limits + optional regression baseline) when a human contractor can instead fix the workbook directly?

The value proposition may be strongest as:

- a repeatable pre-engagement diagnostic for a contractor;
- a handoff package before a workbook is rewritten;
- a change-risk discovery package;
- a first-pass inventory that scopes human repair labor.

These are hypotheses to test, not approved marketing claims.

## 5. First validation experiment

### Deliverable before product build

Create one thin prototype or manually prepared sample report from a safe synthetic workbook folder. The prototype may be a local script; do not build accounts, payment, cloud, or a full UI first.

### Outreach

- Find target users through permitted public professional communities, existing professional networks, and marketplace listings whose terms allow outreach.
- Do not spam or scrape private data.
- Ask about the last time a workbook broke, its consequences, what they tried, what information they lacked, how they currently document dependencies, and who paid for the work.
- Offer a bounded sample rescue audit, with source files staying local when possible.
- Never ask for unredacted confidential data unless the person voluntarily consents and a handling plan exists. Synthetic or redacted examples are preferred initially.

### Measure

Track counts for:

- target contacts approached;
- substantive conversations;
- real pain incidents described;
- workbook samples provided with consent;
- findings the user says were useful and previously unknown;
- follow-up requests;
- offers to pay, agreed price, and actual payment/commitment.

Likes, encouragement, free beta interest, or statements like “this could be useful” are not payment evidence.

## 6. Suggested gates

Proceed from a scanner prototype toward productization only when evidence supports the next step. Suggested initial gates:

- At least 5 substantive conversations with target users.
- At least 3 consenting workbook folders or sufficiently representative synthetic customer-like samples to test useful behavior.
- At least 2 users confirm a materially useful new finding or reduced scoping uncertainty.
- At least 1 paid pilot, deposit, or explicit budget-backed commitment before investing heavily in commercial packaging.

These gates are not statistically definitive, but they prevent feature work from becoming the only success metric.

## 7. Disconfirming evidence

Pause or pivot if:

- target users consistently want only immediate repair work and see no value in the report;
- equivalent active tooling already delivers the proposed full workflow at low cost;
- the parser cannot inspect representative workbooks without proprietary paid tools;
- customers will not permit local processing even when no upload occurs;
- the findings are mostly noisy or obvious;
- producing a trustworthy report requires more expert review than the customer would pay for;
- no target user commits time, data, referral, or money after a meaningful sample.

Do not respond to failed demand tests by adding AI, more dashboards, or unrelated features. First determine whether the problem, buyer, trigger, or delivery format was wrong.

## 8. First commercial offer hypothesis

“Workbook Rescue Audit” — a fixed-scope pre-repair diagnostic with a written inventory, a map of detectable dependencies, a review list, and a coverage/limitations statement. The product can support the service; it does not initially need to be a self-serve SaaS business.

Price is not fixed in this document. Interview target users and compare against existing contractor prices and the buyer's actual cost of uncertainty before setting one.

## 9. Privacy and trust as part of acquisition

The strongest differentiator may be that analysis runs locally, but validate this rather than assuming it sells. Demonstrate no network requests, source file hashes unchanged, and a transparent export process. The public demo uses synthetic workbooks only.

## 10. Research quality requirements

Every competitive claim must include a current source and access date. Separate product claims, observed behavior, user quotes, and hypotheses. If access to the web or a marketplace is unavailable, state that limitation and do not present the research as comprehensive.


## 11. Phase 7 status (2026-12-20) — engineering ready, gates unmet

Phase 7 is commercial validation; its gates (section 6) require **external
evidence that only real outreach can produce**. None of them are met, and none
may be claimed from engineering progress:

| Gate (section 6) | Status |
|---|---|
| ≥5 substantive conversations with target users | **0 — not started** |
| ≥3 consenting workbook folders or representative synthetic customer-like samples | **0 real folders; 13 synthetic fixtures only** |
| ≥2 users confirm a materially useful finding or reduced scoping uncertainty | **0** |
| ≥1 paid pilot, deposit, or budget-backed commitment | **0** |

What engineering has contributed (context, not demand evidence): a working
local-first scanner with 116 passing tests, deterministic reports, CSV export
with injection defense, and cross-compile checks for Windows/macOS/iOS/Android
(`docs/22_PHASE6_EVIDENCE.md` §4). A prototype is not evidence of demand.

The first validation experiment remains exactly as specified in section 5 of
this document (outreach to the section 2 segment, synthetic-sample demos using
`docs/24_DEMO_SCRIPT.md`, measure against section 6 gates). Until those gates
produce evidence, all product claims stay provisional and this file's
uncertainty statement in section 1 remains in force.
