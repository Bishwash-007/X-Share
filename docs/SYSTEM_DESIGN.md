# System Design

**Status:** Proposed architecture

## 1. High-level architecture

```mermaid
flowchart TB
  subgraph Desktop
    DUI[React + TypeScript UI]
    Tauri[Tauri 2 shell and platform adapter]
    DUI --> Tauri
  end

  subgraph Mobile
    MUI[React Native UI]
    Native[Native platform adapter]
    MUI --> Native
  end

  Tauri --> Core
  Native --> Bridge
  Bridge --> Core

  subgraph Shared Rust Core
    Core[Core API and transfer lifecycle]
    Discovery[Discovery service]
    Identity[Identity and pairing]
    Protocol[Versioned protocol]
    Transport[Transport and TLS]
    Transfer[Streaming transfer engine]
    Storage[Temporary files and safe writes]
    Core --> Discovery
    Core --> Identity
    Core --> Protocol
    Protocol --> Transport
    Transport --> Transfer
    Transfer --> Storage
  end

  Transport <--> Peer[Remote XShare device]
```

## 2. Components and responsibilities

- **UI applications:** present state and collect user actions; do not implement the transfer protocol independently.
- **Platform adapters:** permissions, file pickers, share sheets, destination access, notifications, lifecycle, and native networking integration.
- **Core API:** coordinates discovery, pairing, transfer sessions, and events.
- **Discovery:** announces and finds compatible services; discovery data is untrusted.
- **Identity:** creates and stores device identity, manages pairing and trust.
- **Protocol:** versioned control messages and transfer metadata.
- **Transport:** establishes authenticated encrypted connections.
- **Transfer engine:** streams data, handles progress, cancellation, concurrency, and integrity.
- **Storage:** validates paths, writes temporary data, finalizes files, and manages partial transfers.

## 3. Key flows

### Discovery
1. Start discovery only when app state and platform permissions allow.
2. Browse/advertise XShare service over mDNS/DNS-SD.
3. Validate announcement shape and protocol compatibility.
4. Display discovered devices as untrusted until authenticated.

### Connection and transfer
1. Select peer and create transfer request.
2. Establish connection to advertised endpoint.
3. Authenticate peer and negotiate protocol/features.
4. Send transfer manifest.
5. Receiver accepts or rejects.
6. Stream file data with bounded buffers and progress events.
7. Verify file integrity.
8. Finalize safe destination writes and report completion.

## 4. Shared core API concept

The Rust core should expose platform-neutral operations and events, for example:

- `start_discovery`
- `stop_discovery`
- `get_discovered_devices`
- `create_transfer`
- `accept_transfer`
- `reject_transfer`
- `cancel_transfer`
- `get_transfer_status`
- `pair_device`
- `forget_device`

Exact API and bridge mechanics must be finalized in an ADR and validated with a prototype.

## 5. Runtime constraints

- Desktop may run a receiver service while minimized, subject to user settings.
- iOS and Android background execution is constrained by OS policies.
- Mobile file access should use platform document/content APIs rather than assuming arbitrary filesystem paths.
- Discovery may fail on guest Wi-Fi, client-isolated networks, VPNs, or networks that block multicast.
- Manual connection and QR pairing should be considered fallback paths.

## 6. Architectural rules

- UI must not duplicate protocol or transfer logic.
- Platform-specific behavior belongs in adapters.
- Protocol messages must be versioned and schema-validated.
- Security-sensitive decisions must not depend solely on UI state.
- All file writes must pass through safe storage logic.
- No feature is considered cross-platform until tested on each target OS.
