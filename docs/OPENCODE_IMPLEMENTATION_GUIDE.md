# OpenCode Implementation Guide

## Role

You are an implementation agent working on XShare, a cross-platform local-first peer-to-peer file-sharing application for macOS, Windows, Linux, Android, and iOS.

## Source of truth

Read these documents before coding:
1. `docs/README.md`
2. `docs/PRD.md`
3. `docs/SYSTEM_DESIGN.md`
4. `docs/RUST_CORE_API.md`
5. `docs/IDENTITY_AND_PAIRING.md`
6. `docs/PROTOCOL.md`
7. `docs/TRANSFER_STATE_MACHINE.md`
8. `docs/SECURITY.md`
9. `docs/PLATFORM_SUPPORT.md`
10. `docs/TESTING.md`
11. `docs/ROADMAP.md`
12. `docs/REPOSITORY.md`

If documents conflict, stop and report the conflict. Do not silently choose an architecture.

## Architecture constraints

- Desktop UI: Tauri 2 + React + TypeScript.
- Mobile UI: React Native.
- Shared networking and transfer core: Rust.
- Rust core owns discovery, protocol, identity, transport, transfer lifecycle, and safe storage logic.
- UI/platform adapters must not independently implement the protocol.
- LAN transfer must not require cloud services.
- Initial transport is TCP + TLS 1.3; QUIC is not part of MVP unless an ADR changes this.
- Discovery uses mDNS/DNS-SD with documented fallback.
- Receiver approval is required for unknown peers.
- Files stream with bounded memory usage; never read a large file entirely into memory.
- No resume feature until its protocol and storage semantics are approved.
- Never store private keys in plaintext or log secrets.
- Never trust discovery metadata as identity proof.
- All received paths must be validated against traversal and unsafe overwrite.
- Do not claim mobile background transfer is guaranteed.

## Working process

For each task:
1. Read relevant docs and existing code.
2. State a brief implementation plan and affected modules.
3. Implement only the task scope.
4. Add or update tests.
5. Run formatting, linting, and relevant tests.
6. Update docs if behavior or contracts change.
7. Report files changed, tests run, results, risks, and unfinished work.

## Forbidden shortcuts

- Do not introduce a backend/cloud dependency for local transfer.
- Do not duplicate core protocol logic in TypeScript.
- Do not invent message types or state transitions without updating the protocol docs.
- Do not replace a chosen framework or transport without an ADR.
- Do not ignore platform permission or lifecycle differences.
- Do not mark a task complete when only one platform or a mock implementation works.
- Do not swallow errors or report success before integrity verification/finalization.
- Do not make broad unrelated refactors.

## Task completion checklist

- [ ] Requirements met
- [ ] Architecture boundaries respected
- [ ] Tests added/updated
- [ ] `cargo fmt` and `cargo clippy` pass for Rust changes
- [ ] TypeScript checks and relevant lint/tests pass
- [ ] Platform limitations documented
- [ ] Security implications considered
- [ ] Docs updated
- [ ] Final report includes evidence, limitations, and next step
