# Architecture Decision Records

ADRs capture important technical decisions, context, alternatives, and consequences. Use one numbered file per decision.

## Template

```markdown
# ADR-NNN: Decision title

- Status: Proposed | Accepted | Superseded
- Date: YYYY-MM-DD

## Context
What problem or constraint requires a decision?

## Decision
What are we choosing?

## Alternatives
What else was considered?

## Consequences
Benefits, costs, risks, and follow-up work.

## Validation
How will we prove this decision works?
```

## Initial ADRs to write

- ADR-001: Desktop shell — Tauri 2 vs Electron vs Flutter
- ADR-002: Mobile UI — React Native vs Flutter
- [ADR-003: Shared Rust core and mobile bridge strategy](ADR-003-mobile-bridge.md) (Accepted for the T-010 spike, Android)
- ADR-004: Transport — TCP/TLS first vs QUIC
- [ADR-005: Discovery — mDNS/DNS-SD and fallback strategy](ADR-005-discovery.md) (Accepted for the T-005 prototype)
- [ADR-006: Device identity, pairing, and trust model](ADR-006-identity-pairing-and-trust.md) (Accepted for the T-004 spike; review required)
- [ADR-007: Protocol framing and version negotiation](ADR-007-protocol-framing-and-versioning.md) (Accepted)
- ADR-008: Transfer resume and persistence semantics
- ADR-009: Mobile background receive expectations
- ADR-010: Monorepo and shared schema strategy
