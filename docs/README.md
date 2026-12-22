# XShare — Project Documentation

XShare is a local-first, cross-platform peer-to-peer file transfer application for macOS, Windows, Linux, Android, and iOS.

## Documentation index

- [Product Requirements](PRD.md) — goals, personas, scope, and functional requirements
- [System Architecture](SYSTEM_DESIGN.md) — system components and runtime flows
- [Architecture Decisions](ADR/README.md) — decisions and trade-offs
- [Transfer Protocol](PROTOCOL.md) — discovery, pairing, negotiation, and transfer messages
- [Security](SECURITY.md) — threat model, trust, encryption, and secure file handling
- [Platform Support](PLATFORM_SUPPORT.md) — OS capabilities and restrictions
- [Implementation Roadmap](ROADMAP.md) — staged delivery plan
- [Testing Strategy](TESTING.md) — interoperability, reliability, and security test plan
- [Repository Guide](REPOSITORY.md) — intended monorepo organization and module boundaries

## Product principles

1. Local-first: routine transfers should not require cloud infrastructure.
2. Cross-platform: one versioned protocol and shared transfer core.
3. Privacy: transfer contents stay between sender and receiver unless the user explicitly chooses a future relay feature.
4. Explicit consent: unknown senders require receiver approval.
5. Reliability: streaming, integrity checks, clear errors, and safe partial-file handling.
6. Platform honesty: document OS limitations rather than promising impossible background behavior.

## Status

These documents are an initial specification. Mark decisions as **Proposed** until validated by a working prototype. Update docs alongside implementation; code and docs must not silently diverge.
