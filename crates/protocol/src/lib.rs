//! # xshare-protocol
//!
//! Versioned XShare wire protocol, v1 (see `docs/PROTOCOL.md` §10–§12).
//!
//! ## Provides (T-002)
//! - [`frame`]: length-prefixed frame codec over byte buffers.
//! - [`message`]: control-message envelope, the 15 registered message types,
//!   typed payloads, and validation ([`decode_message`] / [`encode_message`]).
//! - [`path`]: portable relative-path safety rules for manifests.
//! - [`limits`]: hard size/count limits (Proposed values).
//! - [`ErrorCode`]: the stable error-code registry.
//! - [`negotiate`]: protocol version negotiation.
//!
//! ## Boundaries
//! - Pure data and validation: no sockets, no file I/O, no async runtime.
//! - File contents are streamed as binary frames, never embedded in JSON.
//! - Pairing payloads (T-004) are reserved:
//!   decoding them fails with `NOT_YET_SUPPORTED`.
//! - Everything decoded here is **untrusted peer input**; validation proves
//!   shape and safety, not identity or authorization.
//! - New message types, fields, or error codes are added only together with
//!   `docs/PROTOCOL.md`.

pub mod add_code;
pub mod error;
pub mod frame;
pub mod ids;
pub mod limits;
pub mod message;
pub mod path;
pub mod version;

pub use add_code::{AddCode, AddCodeError};
pub use error::{ErrorCode, ProtocolError};
pub use frame::{
    Frame, data_frame_header, decode_frame, decode_message_frame, encode_control_frame,
    encode_data_frame, encode_message_frame,
};
pub use ids::{FileId, InvalidId, MessageId, SessionId, TransferId};
pub use message::{Envelope, MessageBody, MessageType, decode_message, encode_message};
pub use path::{PathError, validate_relative_path};
pub use version::{PROTOCOL_MAJOR, PROTOCOL_MINOR, ProtocolVersion, negotiate};
