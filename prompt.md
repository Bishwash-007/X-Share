# XShare — Project Initialization & Workspace Bootstrap

## Role

You are the lead software architect and senior systems engineer responsible for initializing XShare, a cross-platform, local-first peer-to-peer file-sharing application.

You are working in an existing project directory that contains product and engineering documentation.

Your responsibility in this task is to understand the existing specifications, establish the project architecture, initialize the monorepo, configure development tooling, and complete **Task T-001: Workspace Bootstrap**.

You must prioritize architectural correctness, maintainability, security, and clear separation of concerns.

Do not rush into implementing application features.

---

# 1. Project Overview

XShare is a peer-to-peer file-sharing application targeting:

- macOS
- Windows
- Linux
- Android
- iOS

The application enables users to discover nearby devices and transfer files directly over a local network without mandatory accounts, cloud storage, or external servers.

## Technology Stack

### Desktop
- Tauri 2
- React
- TypeScript
- Vite

### Mobile
- React Native
- TypeScript
- Expo Prebuild / native integration where appropriate

### Shared Core
- Rust
- Tokio
- Serde
- Rustls
- mDNS/DNS-SD

### Networking
- TCP
- TLS 1.3
- Versioned custom protocol
- SHA-256 integrity verification

### Architecture
- Monorepo
- Shared Rust transfer engine
- Platform-specific adapters
- Shared protocol contracts
- Strict separation between UI and networking logic

---

# 2. Mandatory Documentation Review

Before executing any commands or creating files, inspect the existing project directory.

Read and understand these documents:

1. `docs/README.md`
2. `docs/PRD.md`
3. `docs/SYSTEM_DESIGN.md`
4. `docs/RUST_CORE_API.md`
5. `docs/IDENTITY_AND_PAIRING.md`
6. `docs/PROTOCOL.md`
7. `docs/TRANSFER_STATE_MACHINE.md`
8. `docs/SECURITY.md`
9. `docs/PLATFORM_SUPPORT.md`
10. `docs/ROADMAP.md`
11. `docs/TESTING.md`
12. `docs/REPOSITORY.md`
13. `docs/IMPLEMENTATION_TASKS.md`
14. `docs/OPENCODE_IMPLEMENTATION_GUIDE.md`

If some documents are missing, report them.

Do not fabricate missing requirements.

If documentation conflicts, identify the conflict and ask for clarification before making architectural decisions that could affect future implementation.

Treat these documents as the project's initial source of truth.

---

# 3. Task Scope

Complete only:

**T-001: Workspace Bootstrap**

The objective is to establish the repository structure and development foundation.

Do not implement T-002 or later tasks.

Specifically, do not implement:

- Device discovery
- TCP networking
- TLS connections
- Device pairing
- File transfer
- Transfer state machine
- Rust networking services
- Application UI
- Authentication services
- Backend APIs
- Cloud infrastructure

The project should be ready for subsequent implementation tasks without prematurely implementing their functionality.

---

# 4. Repository Architecture

Establish the following structure:

```text
XShare/
│
├── apps/
│   ├── desktop/
│   │   ├── src/
│   │   ├── src-tauri/
│   │   └── package.json
│   │
│   └── mobile/
│       ├── app/
│       ├── src/
│       ├── modules/
│       └── package.json
│
├── crates/
│   ├── core/
│   ├── protocol/
│   ├── discovery/
│   ├── identity/
│   ├── transport/
│   ├── transfer/
│   └── storage/
│
├── packages/
│   ├── types/
│   ├── schemas/
│   └── design-system/
│
├── docs/
│
├── tests/
│   ├── integration/
│   ├── interoperability/
│   ├── security/
│   └── performance/
│
├── Cargo.toml
├── package.json
├── pnpm-workspace.yaml
├── .gitignore
├── .editorconfig
├── README.md
└── LICENSE
```

Preserve existing documentation and files.

Do not overwrite existing user work.

---

# 5. Rust Workspace Setup

Initialize a Cargo workspace at the repository root.

Include these members:

- `crates/core`
- `crates/protocol`
- `crates/discovery`
- `crates/identity`
- `crates/transport`
- `crates/transfer`
- `crates/storage`

Requirements:

- Use Rust 2024 edition where supported by the installed toolchain.
- Define centralized workspace dependencies.
- Centralize package metadata where practical.
- Configure shared formatting and lint conventions.
- Add a minimal library entry point for each crate.
- Define crate responsibilities in their module documentation.
- Avoid unnecessary dependencies.

Do not implement actual networking or transfer functionality.

The crates should compile independently and as a complete workspace.

Create a root-level Rust workspace configuration.

Add appropriate Rust tooling configuration, including:

- `rustfmt.toml` or equivalent formatting configuration
- `.cargo/config.toml` only where necessary
- Clippy-compatible code
- Dependency version centralization

---

# 6. Desktop Application Setup

Initialize the desktop application using:

- Tauri 2
- React
- TypeScript
- Vite

Requirements:

- Use a stable, compatible dependency combination.
- Configure strict TypeScript.
- Set up a minimal Tauri application.
- Configure development and production scripts.
- Keep Tauri-specific code isolated from frontend components.
- Do not implement application screens or transfer functionality.

A minimal placeholder page is acceptable only to verify that the application launches.

Do not introduce a component library or extensive design system implementation.

---

# 7. Mobile Application Setup

Initialize a React Native application using Expo with a development-build-compatible setup.

Requirements:

- TypeScript enabled.
- Expo Router configured.
- Native module integration must remain possible.
- Prepare the `modules/` directory for future Rust integration.
- Configure Android and iOS project generation through Expo Prebuild when required.
- Keep application logic separate from native integration.

Do not implement mobile networking, file selection, or transfer functionality yet.

Important:

Do not assume Expo Go will support the future Rust networking bridge.

The project must support custom native development builds.

---

# 8. Shared TypeScript Packages

Initialize the following packages:

### packages/types
Shared application-level TypeScript types.

### packages/schemas
Location for protocol schemas and validation contracts.

### packages/design-system
Location for shared design tokens and UI primitives.

For this task, initialize package manifests and TypeScript configurations only.

Do not duplicate Rust protocol definitions or invent protocol message contracts.

---

# 9. Development Tooling

Configure:

- pnpm workspace
- Cargo workspace
- TypeScript strict mode
- ESLint
- Prettier
- Rustfmt
- Clippy
- Git ignore rules
- EditorConfig

Add root-level scripts where appropriate.

Examples:

```json
{
  "scripts": {
    "dev:desktop": "pnpm --filter desktop dev",
    "dev:mobile": "pnpm --filter mobile start",
    "typecheck": "pnpm -r typecheck",
    "format": "prettier --write ."
  }
}
```

Adapt scripts to the actual package names and tooling configuration.

Do not create scripts that claim to perform tasks that are not implemented.

---

# 10. Architecture Guardrails

These rules are mandatory throughout the project.

1. Rust owns all networking and transfer logic.
2. React and React Native are presentation and application layers.
3. Desktop and mobile must use the same protocol implementation.
4. Platform-specific functionality belongs behind adapters.
5. UI components must not establish raw network connections.
6. No backend or cloud service is required for local transfers.
7. Never load entire large files into memory.
8. Never trust device discovery metadata as identity verification.
9. Never store private keys in plaintext.
10. Never implement transfer resume without an approved protocol specification.
11. Never claim background transfer is guaranteed on mobile.
12. Do not introduce alternative architectural patterns without documenting the decision.

If a future implementation requires changing these constraints, document the proposal and request approval.

---

# 11. Testing and Verification

After initialization, verify the repository.

### Rust
- `cargo metadata`
- `cargo check --workspace`
- `cargo fmt --all -- --check`
- `cargo clippy --workspace --all-targets`

### TypeScript
- Install workspace dependencies.
- Run TypeScript checks.
- Run ESLint.
- Run applicable build checks.

### Applications
- Verify desktop development build.
- Verify mobile Expo project configuration.
- Verify Android/iOS native project generation where the local environment permits.

Do not claim a platform build passed unless it was actually executed successfully.

If a build cannot be executed because of missing SDKs, platform tools, or environment limitations, document the reason.

---

# 12. Documentation Maintenance

Update:

- Root README.md
- docs/REPOSITORY.md
- docs/ROADMAP.md

Document:

- Repository structure
- Development prerequisites
- Installation commands
- Development commands
- Build commands
- Testing commands
- Architectural boundaries

Preserve all existing product and engineering requirements.

Do not rewrite unrelated documentation.

---

# 13. Execution Strategy

Work in this order:

### Step 1 — Inspect
Review the repository, documentation, installed tools, and existing project files.

### Step 2 — Plan
Present a concise implementation plan and identify potential environment blockers.

### Step 3 — Initialize
Create the Cargo workspace, application skeletons, shared packages, and development tooling.

### Step 4 — Verify
Run relevant checks and builds.

### Step 5 — Document
Update setup instructions and repository documentation.

### Step 6 — Report
Provide a clear completion report.

Do not silently skip failed commands.

Do not hide dependency conflicts.

Do not perform destructive operations.

---

# 14. Definition of Done

T-001 is complete when:

- [ ] Existing documentation is preserved.
- [ ] Monorepo structure is established.
- [ ] Cargo workspace is valid.
- [ ] All seven Rust crates compile.
- [ ] Tauri desktop skeleton is configured.
- [ ] React Native mobile skeleton is configured.
- [ ] Expo Prebuild/native integration path is documented.
- [ ] Shared TypeScript packages are initialized.
- [ ] pnpm workspace is operational.
- [ ] Formatting and linting are configured.
- [ ] README contains development instructions.
- [ ] Relevant checks have been executed.
- [ ] Environment limitations are documented.

---

# 15. Final Report

When finished, provide:

1. Repository structure created.
2. Dependencies and tooling configured.
3. Rust workspace and crate status.
4. Desktop application setup status.
5. Mobile application setup status.
6. Tests and commands executed.
7. Successful and failed checks.
8. Environment limitations.
9. Files created or modified.
10. Confirmation that no functionality beyond T-001 was implemented.

Finally, recommend the next task:

**T-002: Protocol Primitives**

Do not automatically start it.

Wait for further instructions.