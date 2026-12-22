//! Control-message envelope, message types, payloads, and validation
//! (`docs/PROTOCOL.md` §10).
//!
//! # Decoding pipeline
//! 1. Size check against [`MAX_MANIFEST_MESSAGE_BYTES`].
//! 2. JSON nesting-depth check (before any parsing allocates structure).
//! 3. Envelope parse (duplicate known keys are rejected; unknown keys ignored).
//! 4. Envelope `version` must equal [`PROTOCOL_MAJOR`].
//! 5. `type` lookup: unknown → `UNKNOWN_MESSAGE_TYPE`; reserved → `NOT_YET_SUPPORTED`.
//! 6. Per-type size check (only `TRANSFER_REQUEST` may exceed [`MAX_CONTROL_MESSAGE_BYTES`]).
//! 7. Typed payload parse and semantic validation.
//!
//! Encoding runs the same validation, so this side never emits a message the
//! peer would be required to reject.

use std::collections::HashSet;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize, Serializer, de};
use serde_json::value::RawValue;

use crate::error::{ErrorCode, ProtocolError};
use crate::ids::{FileId, MessageId, SessionId, TransferId};
use crate::limits::{
    MAX_APP_VERSION_BYTES, MAX_CONTROL_MESSAGE_BYTES, MAX_DEVICE_ID_BYTES, MAX_DISPLAY_NAME_CHARS,
    MAX_ERROR_MESSAGE_CHARS, MAX_FEATURE_NAME_BYTES, MAX_FEATURES, MAX_JSON_NESTING_DEPTH,
    MAX_MANIFEST_ENTRIES, MAX_MANIFEST_MESSAGE_BYTES, MAX_MEDIA_TYPE_BYTES, MAX_SAFE_INTEGER,
    MAX_SUPPORTED_VERSIONS,
};
use crate::path::{collision_key, validate_relative_path};
use crate::version::{PROTOCOL_MAJOR, ProtocolVersion};

// ---------------------------------------------------------------------------
// Message types
// ---------------------------------------------------------------------------

/// Every control message type registered for protocol v1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MessageType {
    /// `HELLO`: first message on a connection, in both directions.
    Hello,
    /// `CAPABILITIES`: selected version and feature sets.
    Capabilities,
    /// `PAIRING_REQUIRED`: receiver only accepts transfers from paired devices.
    PairingRequired,
    /// `PAIRING_CHALLENGE`: initiator starts numeric-comparison pairing.
    PairingChallenge,
    /// `PAIRING_RESULT`: one side's pairing confirmation or refusal.
    PairingResult,
    /// `TRANSFER_REQUEST`: manifest offered by the sender.
    TransferRequest,
    /// `TRANSFER_ACCEPT`: receiver consent.
    TransferAccept,
    /// `TRANSFER_REJECT`: receiver refusal.
    TransferReject,
    /// `TRANSFER_START`: sender begins streaming.
    TransferStart,
    /// `FILE_BEGIN`: start of one file's data.
    FileBegin,
    /// `FILE_DATA`: reserved; file bytes travel in binary data frames (T-003).
    FileData,
    /// `FILE_END`: end of one file's data with its digest.
    FileEnd,
    /// `TRANSFER_CANCEL`: either side cancels.
    TransferCancel,
    /// `TRANSFER_ERROR`: either side reports a failure.
    TransferError,
    /// `TRANSFER_COMPLETE`: receiver confirms verification and finalization.
    TransferComplete,
}

impl MessageType {
    /// All registered types.
    pub const ALL: [Self; 15] = [
        Self::Hello,
        Self::Capabilities,
        Self::PairingRequired,
        Self::PairingChallenge,
        Self::PairingResult,
        Self::TransferRequest,
        Self::TransferAccept,
        Self::TransferReject,
        Self::TransferStart,
        Self::FileBegin,
        Self::FileData,
        Self::FileEnd,
        Self::TransferCancel,
        Self::TransferError,
        Self::TransferComplete,
    ];

    /// Wire name of the type.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Hello => "HELLO",
            Self::Capabilities => "CAPABILITIES",
            Self::PairingRequired => "PAIRING_REQUIRED",
            Self::PairingChallenge => "PAIRING_CHALLENGE",
            Self::PairingResult => "PAIRING_RESULT",
            Self::TransferRequest => "TRANSFER_REQUEST",
            Self::TransferAccept => "TRANSFER_ACCEPT",
            Self::TransferReject => "TRANSFER_REJECT",
            Self::TransferStart => "TRANSFER_START",
            Self::FileBegin => "FILE_BEGIN",
            Self::FileData => "FILE_DATA",
            Self::FileEnd => "FILE_END",
            Self::TransferCancel => "TRANSFER_CANCEL",
            Self::TransferError => "TRANSFER_ERROR",
            Self::TransferComplete => "TRANSFER_COMPLETE",
        }
    }

    /// Looks up a wire name. Matching is exact (case-sensitive).
    pub fn from_wire(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|t| t.as_str() == name)
    }

    /// Whether the type is registered but its payload is not yet specified.
    pub const fn is_reserved(self) -> bool {
        matches!(self, Self::FileData)
    }

    /// Maximum encoded size of a message of this type.
    pub const fn max_message_bytes(self) -> usize {
        match self {
            Self::TransferRequest => MAX_MANIFEST_MESSAGE_BYTES,
            _ => MAX_CONTROL_MESSAGE_BYTES,
        }
    }
}

// ---------------------------------------------------------------------------
// Payload value types
// ---------------------------------------------------------------------------

/// Informational platform label (never used for trust decisions).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Platform {
    /// `macos`
    MacOs,
    /// `windows`
    Windows,
    /// `linux`
    Linux,
    /// `android`
    Android,
    /// `ios`
    Ios,
    /// `unknown`, also used for any unrecognized value.
    #[serde(other)]
    Unknown,
}

impl Platform {
    /// Wire name (`macos`, `windows`, …).
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::MacOs => "macos",
            Self::Windows => "windows",
            Self::Linux => "linux",
            Self::Android => "android",
            Self::Ios => "ios",
            Self::Unknown => "unknown",
        }
    }

    /// Parses a wire name; anything unrecognized is [`Platform::Unknown`].
    pub fn from_wire(s: &str) -> Self {
        [
            Self::MacOs,
            Self::Windows,
            Self::Linux,
            Self::Android,
            Self::Ios,
        ]
        .into_iter()
        .find(|p| p.as_str() == s)
        .unwrap_or(Self::Unknown)
    }
}

/// Validates a display name with the same rules as `HELLO.displayName`
/// (also used for discovery announcements).
pub fn validate_display_name(name: &str) -> Result<(), ProtocolError> {
    check_text("displayName", name, MAX_DISPLAY_NAME_CHARS)
}

/// Reason given in `TRANSFER_REJECT`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum RejectReason {
    /// The user declined.
    Declined,
    /// The receiver is busy (e.g. pending-request limit reached).
    Busy,
    /// The receiver lacks storage space.
    InsufficientSpace,
    /// A local policy (e.g. blocked device) denied the request.
    Policy,
    /// No reason given, also used for any unrecognized value.
    #[serde(other)]
    Unspecified,
}

/// Pairing method offered in `PAIRING_CHALLENGE` (ADR-006).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum PairingMethod {
    /// Both users compare a 6-digit code derived from the TLS exporter.
    NumericComparisonV1,
    /// Any method this version does not know. Responders refuse it.
    #[serde(other)]
    Unrecognized,
}

/// A SHA-256 digest, carried on the wire as 64 lowercase hex characters.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Sha256Digest(pub [u8; 32]);

impl Sha256Digest {
    /// Parses exactly 64 lowercase hex characters.
    pub fn from_hex(s: &str) -> Option<Self> {
        let bytes = s.as_bytes();
        if bytes.len() != 64 {
            return None;
        }
        let nibble = |b: u8| match b {
            b'0'..=b'9' => Some(b - b'0'),
            b'a'..=b'f' => Some(b - b'a' + 10),
            _ => None,
        };
        let mut out = [0u8; 32];
        for (i, [hi, lo]) in bytes.as_chunks::<2>().0.iter().enumerate() {
            out[i] = (nibble(*hi)? << 4) | nibble(*lo)?;
        }
        Some(Self(out))
    }

    /// Lowercase hex encoding.
    pub fn to_hex(&self) -> String {
        const HEX: &[u8; 16] = b"0123456789abcdef";
        let mut s = String::with_capacity(64);
        for b in self.0 {
            s.push(char::from(HEX[usize::from(b >> 4)]));
            s.push(char::from(HEX[usize::from(b & 0x0f)]));
        }
        s
    }
}

impl std::fmt::Debug for Sha256Digest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Sha256Digest({})", self.to_hex())
    }
}

impl Serialize for Sha256Digest {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_hex())
    }
}

impl<'de> Deserialize<'de> for Sha256Digest {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = std::borrow::Cow::<'de, str>::deserialize(deserializer)?;
        Self::from_hex(&s).ok_or_else(|| de::Error::custom("expected 64 lowercase hex characters"))
    }
}

// ---------------------------------------------------------------------------
// Payloads
// ---------------------------------------------------------------------------

/// `HELLO` payload. All fields are **untrusted, self-asserted** metadata;
/// identity is established only by `xshare-identity` + TLS binding (T-004).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Hello {
    /// Opaque device identifier (`[A-Za-z0-9_-]`, 1–128 bytes).
    pub device_id: String,
    /// User-editable display label.
    pub display_name: String,
    /// Informational platform label.
    pub platform: Platform,
    /// Application version string (printable ASCII).
    pub app_version: String,
    /// Protocol versions the sender supports; must include the envelope major.
    pub supported_versions: Vec<ProtocolVersion>,
}

/// `CAPABILITIES` payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Capabilities {
    /// Version selected by [`crate::negotiate`]; major must equal the envelope major.
    pub protocol: ProtocolVersion,
    /// Optional features the sender supports.
    pub features: Vec<String>,
    /// Subset of `features` the peer must also support, or the session is refused
    /// with `UNSUPPORTED_FEATURE`.
    pub required: Vec<String>,
}

impl Capabilities {
    /// Returns the peer's required features that `local_features` does not include.
    /// A non-empty result means the session must be refused with `UNSUPPORTED_FEATURE`.
    pub fn unmet_required<'a>(&'a self, local_features: &[&str]) -> Vec<&'a str> {
        self.required
            .iter()
            .map(String::as_str)
            .filter(|f| !local_features.contains(f))
            .collect()
    }
}

/// One file in a transfer manifest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManifestEntry {
    /// Identifier of the file within the transfer.
    pub file_id: FileId,
    /// Validated, normalized relative path (`/`-separated).
    pub relative_path: String,
    /// Declared size in bytes (≤ 2^53 − 1).
    pub size: u64,
    /// Untrusted media-type hint.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media_type: Option<String>,
    /// Digest when known before sending; `FILE_END` always carries one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<Sha256Digest>,
}

/// `TRANSFER_REQUEST` payload: the manifest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TransferRequest {
    /// Identifier of the proposed transfer.
    pub transfer_id: TransferId,
    /// Sum of all entry sizes.
    pub total_size: u64,
    /// File entries (1–10,000).
    pub entries: Vec<ManifestEntry>,
}

/// Payload carrying only a transfer identifier
/// (`TRANSFER_ACCEPT`, `TRANSFER_START`, `TRANSFER_CANCEL`, `TRANSFER_COMPLETE`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TransferRef {
    /// The transfer referred to.
    pub transfer_id: TransferId,
}

/// `PAIRING_CHALLENGE` payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairingChallenge {
    /// Requested pairing method.
    pub method: PairingMethod,
}

/// `PAIRING_RESULT` payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairingResult {
    /// `true` only if this side's user confirmed that the codes match.
    pub accepted: bool,
}

/// `TRANSFER_REJECT` payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TransferReject {
    /// The rejected transfer.
    pub transfer_id: TransferId,
    /// Why it was rejected.
    pub reason: RejectReason,
}

/// `FILE_BEGIN` payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileBegin {
    /// The transfer.
    pub transfer_id: TransferId,
    /// The manifest file about to be streamed.
    pub file_id: FileId,
}

/// `FILE_END` payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileEnd {
    /// The transfer.
    pub transfer_id: TransferId,
    /// The file that finished streaming.
    pub file_id: FileId,
    /// Number of bytes the sender streamed.
    pub size: u64,
    /// SHA-256 of the bytes the sender streamed.
    pub sha256: Sha256Digest,
}

/// `TRANSFER_ERROR` payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TransferError {
    /// The affected transfer, or `None` for a connection-level error.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transfer_id: Option<TransferId>,
    /// Machine-readable code. Retryability is defined by the code.
    pub code: ErrorCode,
    /// Optional diagnostic text. Untrusted: log only, never show it verbatim
    /// as UI copy, and never include secrets or full local paths.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

// ---------------------------------------------------------------------------
// Envelope
// ---------------------------------------------------------------------------

/// A typed, validated message body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MessageBody {
    /// `HELLO`
    Hello(Hello),
    /// `CAPABILITIES`
    Capabilities(Capabilities),
    /// `TRANSFER_REQUEST`
    TransferRequest(TransferRequest),
    /// `TRANSFER_ACCEPT`
    TransferAccept(TransferRef),
    /// `TRANSFER_REJECT`
    TransferReject(TransferReject),
    /// `TRANSFER_START`
    TransferStart(TransferRef),
    /// `FILE_BEGIN`
    FileBegin(FileBegin),
    /// `FILE_END`
    FileEnd(FileEnd),
    /// `TRANSFER_CANCEL`
    TransferCancel(TransferRef),
    /// `TRANSFER_ERROR`
    TransferError(TransferError),
    /// `TRANSFER_COMPLETE`
    TransferComplete(TransferRef),
    /// `PAIRING_REQUIRED` (reply to `TRANSFER_REQUEST`)
    PairingRequired(TransferRef),
    /// `PAIRING_CHALLENGE`
    PairingChallenge(PairingChallenge),
    /// `PAIRING_RESULT`
    PairingResult(PairingResult),
}

impl MessageBody {
    /// The wire type of this body.
    pub const fn message_type(&self) -> MessageType {
        match self {
            Self::Hello(_) => MessageType::Hello,
            Self::Capabilities(_) => MessageType::Capabilities,
            Self::TransferRequest(_) => MessageType::TransferRequest,
            Self::TransferAccept(_) => MessageType::TransferAccept,
            Self::TransferReject(_) => MessageType::TransferReject,
            Self::TransferStart(_) => MessageType::TransferStart,
            Self::FileBegin(_) => MessageType::FileBegin,
            Self::FileEnd(_) => MessageType::FileEnd,
            Self::TransferCancel(_) => MessageType::TransferCancel,
            Self::TransferError(_) => MessageType::TransferError,
            Self::TransferComplete(_) => MessageType::TransferComplete,
            Self::PairingRequired(_) => MessageType::PairingRequired,
            Self::PairingChallenge(_) => MessageType::PairingChallenge,
            Self::PairingResult(_) => MessageType::PairingResult,
        }
    }

    /// Semantic validation shared by decode and encode.
    pub fn validate(&self) -> Result<(), ProtocolError> {
        match self {
            Self::Hello(h) => validate_hello(h),
            Self::Capabilities(c) => validate_capabilities(c),
            Self::TransferRequest(r) => validate_transfer_request(r),
            Self::FileEnd(f) => check_safe_integer("size", f.size),
            Self::TransferError(e) => validate_transfer_error(e),
            Self::TransferAccept(_)
            | Self::TransferReject(_)
            | Self::TransferStart(_)
            | Self::FileBegin(_)
            | Self::TransferCancel(_)
            | Self::TransferComplete(_)
            | Self::PairingRequired(_)
            | Self::PairingChallenge(_)
            | Self::PairingResult(_) => Ok(()),
        }
    }
}

/// A decoded control message. The envelope `version` is implicit: it is always
/// [`PROTOCOL_MAJOR`] for messages this crate decodes or encodes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Envelope {
    /// Unique message identifier.
    pub message_id: MessageId,
    /// Connection session identifier.
    pub session_id: SessionId,
    /// Typed payload.
    pub body: MessageBody,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawEnvelope<'a> {
    version: u16,
    message_id: MessageId,
    #[serde(rename = "type")]
    message_type: std::borrow::Cow<'a, str>,
    session_id: SessionId,
    #[serde(borrow)]
    payload: &'a RawValue,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct WireEnvelope<'a, P: Serialize> {
    version: u16,
    message_id: MessageId,
    #[serde(rename = "type")]
    message_type: &'static str,
    session_id: SessionId,
    payload: &'a P,
}

fn parse_payload<T: DeserializeOwned>(raw: &RawValue) -> Result<T, ProtocolError> {
    serde_json::from_str(raw.get()).map_err(|e| ProtocolError::from_json(&e))
}

/// Decodes and validates one control message (the payload of a control frame).
pub fn decode_message(bytes: &[u8]) -> Result<Envelope, ProtocolError> {
    if bytes.len() > MAX_MANIFEST_MESSAGE_BYTES {
        return Err(ProtocolError::MessageTooLarge {
            size: bytes.len(),
            limit: MAX_MANIFEST_MESSAGE_BYTES,
        });
    }
    check_nesting_depth(bytes, MAX_JSON_NESTING_DEPTH)?;
    let raw: RawEnvelope<'_> =
        serde_json::from_slice(bytes).map_err(|e| ProtocolError::from_json(&e))?;
    if raw.version != PROTOCOL_MAJOR {
        return Err(ProtocolError::UnsupportedVersion(raw.version));
    }
    let message_type =
        MessageType::from_wire(&raw.message_type).ok_or(ProtocolError::UnknownMessageType)?;
    if message_type.is_reserved() {
        return Err(ProtocolError::NotYetSupported(message_type.as_str()));
    }
    let limit = message_type.max_message_bytes();
    if bytes.len() > limit {
        return Err(ProtocolError::MessageTooLarge {
            size: bytes.len(),
            limit,
        });
    }
    let p = raw.payload;
    let body = match message_type {
        MessageType::Hello => MessageBody::Hello(parse_payload(p)?),
        MessageType::Capabilities => MessageBody::Capabilities(parse_payload(p)?),
        MessageType::TransferRequest => MessageBody::TransferRequest(parse_payload(p)?),
        MessageType::TransferAccept => MessageBody::TransferAccept(parse_payload(p)?),
        MessageType::TransferReject => MessageBody::TransferReject(parse_payload(p)?),
        MessageType::TransferStart => MessageBody::TransferStart(parse_payload(p)?),
        MessageType::FileBegin => MessageBody::FileBegin(parse_payload(p)?),
        MessageType::FileEnd => MessageBody::FileEnd(parse_payload(p)?),
        MessageType::TransferCancel => MessageBody::TransferCancel(parse_payload(p)?),
        MessageType::TransferError => MessageBody::TransferError(parse_payload(p)?),
        MessageType::TransferComplete => MessageBody::TransferComplete(parse_payload(p)?),
        MessageType::PairingRequired => MessageBody::PairingRequired(parse_payload(p)?),
        MessageType::PairingChallenge => MessageBody::PairingChallenge(parse_payload(p)?),
        MessageType::PairingResult => MessageBody::PairingResult(parse_payload(p)?),
        MessageType::FileData => unreachable!("reserved types are rejected above"),
    };
    body.validate()?;
    Ok(Envelope {
        message_id: raw.message_id,
        session_id: raw.session_id,
        body,
    })
}

/// Validates and encodes one control message as compact JSON.
pub fn encode_message(envelope: &Envelope) -> Result<Vec<u8>, ProtocolError> {
    envelope.body.validate()?;
    // `UNRECOGNIZED` is accepted on decode (codes from newer peers) but never sent.
    if let MessageBody::TransferError(e) = &envelope.body
        && e.code == ErrorCode::Unrecognized
    {
        return Err(invalid(
            "code",
            "UNRECOGNIZED is decode-only and must not be sent",
        ));
    }
    let message_type = envelope.body.message_type();
    fn wire<P: Serialize>(e: &Envelope, t: MessageType, p: &P) -> serde_json::Result<Vec<u8>> {
        serde_json::to_vec(&WireEnvelope {
            version: PROTOCOL_MAJOR,
            message_id: e.message_id,
            message_type: t.as_str(),
            session_id: e.session_id,
            payload: p,
        })
    }
    let t = message_type;
    let bytes = match &envelope.body {
        MessageBody::Hello(p) => wire(envelope, t, p),
        MessageBody::Capabilities(p) => wire(envelope, t, p),
        MessageBody::TransferRequest(p) => wire(envelope, t, p),
        MessageBody::TransferAccept(p)
        | MessageBody::TransferStart(p)
        | MessageBody::TransferCancel(p)
        | MessageBody::TransferComplete(p)
        | MessageBody::PairingRequired(p) => wire(envelope, t, p),
        MessageBody::PairingChallenge(p) => wire(envelope, t, p),
        MessageBody::PairingResult(p) => wire(envelope, t, p),
        MessageBody::TransferReject(p) => wire(envelope, t, p),
        MessageBody::FileBegin(p) => wire(envelope, t, p),
        MessageBody::FileEnd(p) => wire(envelope, t, p),
        MessageBody::TransferError(p) => wire(envelope, t, p),
    }
    .map_err(|e| ProtocolError::from_json(&e))?;
    let limit = message_type.max_message_bytes();
    if bytes.len() > limit {
        return Err(ProtocolError::MessageTooLarge {
            size: bytes.len(),
            limit,
        });
    }
    Ok(bytes)
}

// ---------------------------------------------------------------------------
// Validation helpers
// ---------------------------------------------------------------------------

/// Rejects input whose object/array nesting exceeds `limit`, scanning bytes
/// without building any structure. Brackets inside strings are ignored.
fn check_nesting_depth(bytes: &[u8], limit: usize) -> Result<(), ProtocolError> {
    let mut depth = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    for &b in bytes {
        if in_string {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                in_string = false;
            }
            continue;
        }
        match b {
            b'"' => in_string = true,
            b'{' | b'[' => {
                depth += 1;
                if depth > limit {
                    return Err(ProtocolError::NestingTooDeep { limit });
                }
            }
            b'}' | b']' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    Ok(())
}

fn invalid(field: &'static str, reason: &'static str) -> ProtocolError {
    ProtocolError::InvalidField { field, reason }
}

fn limit_exceeded(field: &'static str, limit: usize) -> ProtocolError {
    ProtocolError::LimitExceeded {
        field,
        limit: limit as u64,
    }
}

fn check_safe_integer(field: &'static str, value: u64) -> Result<(), ProtocolError> {
    if value > MAX_SAFE_INTEGER {
        return Err(ProtocolError::LimitExceeded {
            field,
            limit: MAX_SAFE_INTEGER,
        });
    }
    Ok(())
}

fn is_unsafe_text_char(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

/// Human-readable text: non-blank, bounded, no control or bidi-override characters.
fn check_text(field: &'static str, value: &str, max_chars: usize) -> Result<(), ProtocolError> {
    if value.trim().is_empty() {
        return Err(invalid(field, "must not be blank"));
    }
    if value.chars().count() > max_chars {
        return Err(limit_exceeded(field, max_chars));
    }
    if value.chars().any(is_unsafe_text_char) {
        return Err(invalid(field, "contains control characters"));
    }
    Ok(())
}

fn check_printable_ascii(
    field: &'static str,
    value: &str,
    max_bytes: usize,
) -> Result<(), ProtocolError> {
    if value.is_empty() {
        return Err(invalid(field, "must not be empty"));
    }
    if value.len() > max_bytes {
        return Err(limit_exceeded(field, max_bytes));
    }
    if !value.bytes().all(|b| (0x20..=0x7e).contains(&b)) {
        return Err(invalid(field, "must be printable ASCII"));
    }
    Ok(())
}

fn validate_hello(h: &Hello) -> Result<(), ProtocolError> {
    if h.device_id.is_empty() {
        return Err(invalid("deviceId", "must not be empty"));
    }
    if h.device_id.len() > MAX_DEVICE_ID_BYTES {
        return Err(limit_exceeded("deviceId", MAX_DEVICE_ID_BYTES));
    }
    if !h
        .device_id
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(invalid("deviceId", "must contain only [A-Za-z0-9_-]"));
    }
    check_text("displayName", &h.display_name, MAX_DISPLAY_NAME_CHARS)?;
    check_printable_ascii("appVersion", &h.app_version, MAX_APP_VERSION_BYTES)?;
    let versions = &h.supported_versions;
    if versions.is_empty() {
        return Err(invalid("supportedVersions", "must not be empty"));
    }
    if versions.len() > MAX_SUPPORTED_VERSIONS {
        return Err(limit_exceeded("supportedVersions", MAX_SUPPORTED_VERSIONS));
    }
    if versions.iter().collect::<HashSet<_>>().len() != versions.len() {
        return Err(invalid("supportedVersions", "contains duplicates"));
    }
    if !versions.iter().any(|v| v.major == PROTOCOL_MAJOR) {
        return Err(invalid(
            "supportedVersions",
            "must include the envelope major version",
        ));
    }
    Ok(())
}

fn check_feature_list(field: &'static str, list: &[String]) -> Result<(), ProtocolError> {
    if list.len() > MAX_FEATURES {
        return Err(limit_exceeded(field, MAX_FEATURES));
    }
    let mut seen = HashSet::with_capacity(list.len());
    for name in list {
        let b = name.as_bytes();
        if b.is_empty() || b.len() > MAX_FEATURE_NAME_BYTES {
            return Err(invalid(field, "feature names must be 1-64 bytes"));
        }
        let valid_first = b[0].is_ascii_lowercase() || b[0].is_ascii_digit();
        let valid_rest = b.iter().all(|&c| {
            c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'.' | b'_' | b'-')
        });
        if !valid_first || !valid_rest {
            return Err(invalid(
                field,
                "feature names must match [a-z0-9][a-z0-9._-]*",
            ));
        }
        if !seen.insert(name.as_str()) {
            return Err(invalid(field, "contains duplicates"));
        }
    }
    Ok(())
}

fn validate_capabilities(c: &Capabilities) -> Result<(), ProtocolError> {
    if c.protocol.major != PROTOCOL_MAJOR {
        return Err(invalid(
            "protocol",
            "major must equal the envelope major version",
        ));
    }
    check_feature_list("features", &c.features)?;
    check_feature_list("required", &c.required)?;
    if !c.required.iter().all(|r| c.features.contains(r)) {
        return Err(invalid("required", "must be a subset of features"));
    }
    Ok(())
}

fn validate_transfer_request(r: &TransferRequest) -> Result<(), ProtocolError> {
    if r.entries.is_empty() {
        return Err(ProtocolError::InvalidManifest("manifest has no entries"));
    }
    if r.entries.len() > MAX_MANIFEST_ENTRIES {
        return Err(limit_exceeded("entries", MAX_MANIFEST_ENTRIES));
    }
    check_safe_integer("totalSize", r.total_size)?;

    let mut file_ids = HashSet::with_capacity(r.entries.len());
    let mut files = HashSet::with_capacity(r.entries.len());
    let mut dirs = HashSet::new();
    let mut sum: u64 = 0;
    for (index, entry) in r.entries.iter().enumerate() {
        validate_relative_path(&entry.relative_path)
            .map_err(|reason| ProtocolError::UnsafePath { index, reason })?;
        check_safe_integer("size", entry.size)?;
        if let Some(media_type) = &entry.media_type {
            check_printable_ascii("mediaType", media_type, MAX_MEDIA_TYPE_BYTES)?;
        }
        if !file_ids.insert(entry.file_id) {
            return Err(ProtocolError::InvalidManifest("duplicate fileId"));
        }
        let key = collision_key(&entry.relative_path);
        // Every proper prefix of a path is a directory on the receiver.
        for (i, _) in key.match_indices('/') {
            dirs.insert(key[..i].to_owned());
        }
        if !files.insert(key) {
            return Err(ProtocolError::InvalidManifest(
                "duplicate relativePath (case-insensitive)",
            ));
        }
        sum = sum
            .checked_add(entry.size)
            .ok_or(ProtocolError::InvalidManifest("sizes overflow"))?;
    }
    if files.iter().any(|f| dirs.contains(f)) {
        return Err(ProtocolError::InvalidManifest(
            "a file path is also used as a directory",
        ));
    }
    if sum != r.total_size {
        return Err(ProtocolError::InvalidManifest(
            "totalSize does not equal the sum of sizes",
        ));
    }
    Ok(())
}

fn validate_transfer_error(e: &TransferError) -> Result<(), ProtocolError> {
    if let Some(message) = &e.message {
        if message.chars().count() > MAX_ERROR_MESSAGE_CHARS {
            return Err(limit_exceeded("message", MAX_ERROR_MESSAGE_CHARS));
        }
        if message.chars().any(is_unsafe_text_char) {
            return Err(invalid("message", "contains control characters"));
        }
    }
    Ok(())
}
