//! Protocol v1 resource limits (`docs/PROTOCOL.md` §11).
//!
//! **Status: Proposed.** Values are conservative defaults and will be revisited
//! once prototypes have been measured (`docs/TESTING.md` §5). Every limit is
//! enforced on both decode (untrusted input) and encode (our own output).

/// Maximum size in bytes of any control message except `TRANSFER_REQUEST`.
pub const MAX_CONTROL_MESSAGE_BYTES: usize = 64 * 1024;

/// Maximum size in bytes of a `TRANSFER_REQUEST` (manifest) message.
pub const MAX_MANIFEST_MESSAGE_BYTES: usize = 1024 * 1024;

/// Maximum payload size in bytes of a single frame. Equal to the largest
/// control message, so oversize frames are rejected from the header alone.
pub const MAX_FRAME_PAYLOAD_BYTES: usize = MAX_MANIFEST_MESSAGE_BYTES;

/// Maximum payload size in bytes of one data frame (kind `0x02`).
/// Bounds per-connection buffering while streaming file contents.
pub const MAX_DATA_FRAME_PAYLOAD_BYTES: usize = 256 * 1024;

/// Maximum JSON nesting depth (objects + arrays) of a control message.
pub const MAX_JSON_NESTING_DEPTH: usize = 64;

/// Maximum number of file entries in one transfer manifest.
pub const MAX_MANIFEST_ENTRIES: usize = 10_000;

/// Maximum length in UTF-8 bytes of a manifest relative path.
pub const MAX_RELATIVE_PATH_BYTES: usize = 4096;

/// Maximum length in UTF-8 bytes of one path segment.
pub const MAX_PATH_SEGMENT_BYTES: usize = 255;

/// Maximum number of segments (directory depth + file name) in a relative path.
pub const MAX_PATH_SEGMENTS: usize = 64;

/// Maximum length in Unicode scalar values of a device display name.
pub const MAX_DISPLAY_NAME_CHARS: usize = 255;

/// Maximum length in bytes of an opaque device identifier.
pub const MAX_DEVICE_ID_BYTES: usize = 128;

/// Maximum length in bytes of an application version string.
pub const MAX_APP_VERSION_BYTES: usize = 64;

/// Maximum number of protocol versions a peer may advertise.
pub const MAX_SUPPORTED_VERSIONS: usize = 16;

/// Maximum number of capability feature names in one list.
pub const MAX_FEATURES: usize = 64;

/// Maximum length in bytes of one capability feature name.
pub const MAX_FEATURE_NAME_BYTES: usize = 64;

/// Maximum length in bytes of a manifest media type.
pub const MAX_MEDIA_TYPE_BYTES: usize = 255;

/// Maximum length in Unicode scalar values of a `TRANSFER_ERROR` message.
pub const MAX_ERROR_MESSAGE_CHARS: usize = 512;

/// Largest integer exactly representable in an IEEE-754 double (2^53 − 1).
/// Size fields must not exceed it so every JSON implementation reads them exactly.
pub const MAX_SAFE_INTEGER: u64 = (1 << 53) - 1;
