---
id: DASH-EFF-001
type: effort
domain: diagnostics
status: closing
owner: Jared
base: e2fee1c2cafe333ae85f1eaf6446fffe15e3f355
review: yes
members: [DASH-PLAN-001]
---
# Shared vehicle decoding

## Outcome
Both dash clients interpret the same vehicle responses through core.
Jared, 2026-12-17: "It seems that decoding should happen in core" followed by "GO" on the cross-repository review recommendation.

## Done When
1. Both dashboard paths use the same interpretation and distinguish failures per DASH-REQ-001.

## Members
- DASH-PLAN-001 — Core decoding and dashboard integration — coded (ba4fae6)

## Closure
- Review: gpt-6.3-astra, 2026-12-17. The reviewer advised against merging before fixes for data loss and false empty results.
- Local evidence: docs/evidence/decoding-review.md (untracked)
- Remediation: obd2-core 65330c2 and obd2-dash d1ab2d1. One round addressed both critical, three important and both efficiency findings.
- Remaining findings: None left open. Physical vehicle, module clear and native GUI reconnect acceptance are pending. The branches are local and the core revision must be published before a fresh remote build.
- Local evidence: docs/evidence/decoding-checks.md (untracked)
