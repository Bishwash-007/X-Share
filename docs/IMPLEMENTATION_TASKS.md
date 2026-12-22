# Implementation Tasks

Tasks are ordered by dependency. Do not begin platform UI work before the Rust core API and protocol prototype are validated.

## T-001: Workspace bootstrap
**Goal:** Create monorepo and baseline tooling.  
**Deliverables:** Cargo workspace, desktop/mobile app skeletons, shared schema/package folders, CI basics, formatting/lint configuration.  
**Acceptance:** clean checkout builds each skeleton; no transfer behavior yet.

## T-002: Protocol primitives
**Goal:** Define versioned control envelope and validation.  
**Deliverables:** Rust protocol crate, message types, fixtures, size limits, error codes.  
**Acceptance:** valid fixtures parse; invalid/oversized/unknown mandatory messages fail safely.

## T-003: Streaming TCP prototype
**Goal:** Transfer a file between two Rust CLI peers.  
**Deliverables:** connection lifecycle, bounded streaming, progress, cancellation, temporary write, finalization, SHA-256 verification.  
**Acceptance:** small and large files transfer correctly; peak memory does not scale with whole file size; failure never reports success.

## T-004: TLS and peer identity spike
**Goal:** Validate cross-platform secure connection and identity binding.  
**Deliverables:** TLS 1.3 prototype, identity exchange, trusted key verification, design notes/ADR.  
**Acceptance:** trusted peer authenticates; unknown or changed identity is not silently trusted.

## T-005: Discovery prototype
**Goal:** Discover peers using mDNS/DNS-SD.  
**Deliverables:** service announce/browse, validated device summaries, interface change handling, manual connection fallback design.  
**Acceptance:** two devices discover on representative LAN; blocked multicast produces actionable behavior.

## T-006: Transfer state machine
**Goal:** Implement lifecycle from request through completion/failure/cancel.  
**Deliverables:** typed states, validated transitions, incoming approval, request expiry, snapshot and event APIs.  
**Acceptance:** tests cover legal/illegal transitions, cancellation idempotence, request timeout, and terminal states.

## T-007: Core API and event stream
**Goal:** Expose stable platform-neutral commands/events.  
**Deliverables:** API types, command layer, event stream, mock adapter tests.  
**Acceptance:** UI can start discovery, list peers, initiate/accept/reject/cancel transfer, and query state without direct socket access.

## T-008: Desktop adapter
**Goal:** Integrate core with Tauri desktop shell.  
**Deliverables:** Tauri commands/events, file picker, drag/drop, destination selection, desktop lifecycle.  
**Acceptance:** first desktop OS completes a UI-driven transfer; adapter contains no duplicate protocol logic.

## T-009: Desktop platform matrix
**Goal:** Validate macOS, Windows, and Linux behavior.  
**Deliverables:** firewall/permissions handling, packaging notes, platform tests.  
**Acceptance:** each desktop OS can send and receive; known environment limitations are documented.

## T-010: React Native bridge spike
**Goal:** Prove Rust core can be invoked reliably from React Native on Android and iOS.  
**Deliverables:** minimal bridge, command call, event subscription, lifecycle test.  
**Acceptance:** core initializes and emits events on both platforms; bridge limitations documented.

## T-011: Mobile file integration
**Goal:** Add file selection, share-in, receive destination, permissions, and foreground transfer UI.  
**Acceptance:** Android and iOS can send/receive in supported foreground scenarios; no unsupported background guarantees.

## T-012: Interoperability and hardening
**Goal:** Test all platform combinations and failure modes.  
**Deliverables:** interoperability matrix, large-file tests, malformed input tests, storage/network failure handling.  
**Acceptance:** every supported platform is tested as sender and receiver; integrity and failure reporting meet PRD.

## T-013: Beta packaging
**Goal:** Produce installable beta artifacts.  
**Deliverables:** signed/packaged builds where feasible, release notes, user guide, privacy/security review.  
**Acceptance:** install, permission onboarding, transfer, update, and uninstall paths documented and tested.
