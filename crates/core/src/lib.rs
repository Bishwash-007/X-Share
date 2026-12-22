//! # xshare-core
//!
//! Platform-neutral API over the XShare Rust crates
//! (`docs/RUST_CORE_API.md`). Desktop (Tauri) and mobile (native bridge)
//! adapters call [`XShareCore`] commands and render [`CoreEvent`]s and
//! snapshots; they never open sockets or hold protocol state.
//!
//! ```text
//! adapter ──commands──▶ XShareCore ──▶ discovery / identity / transport / transfer
//!         ◀──events────            ◀── registry (authoritative transfer state)
//! ```
//!
//! ## Boundaries
//! - Independent of React, Tauri, JNI and Swift; API types serialize to
//!   camelCase JSON for bridges.
//! - Platform capabilities are injected through [`PlatformServices`]: the
//!   identity key's [`SecretStore`], an
//!   app-private data directory, and an optional app storage directory.
//! - No auto-accept: every incoming transfer waits for
//!   [`XShareCore::accept_transfer`] or [`XShareCore::reject_transfer`], and
//!   expires otherwise.
//! - Discovery results are never identity: every connection checks that the
//!   TLS key matches the device ID it claims.

mod core;
mod error;
mod history;
mod rate;
mod types;

pub use crate::core::{
    DEFAULT_LISTEN, IDENTITY_KEY_NAME, PlatformServices, TRUST_STORE_FILE, XShareCore,
};
pub use crate::error::{CoreError, CoreErrorCode};
pub use crate::types::*;
pub use xshare_identity::{MemorySecretStore, SecretStore};
