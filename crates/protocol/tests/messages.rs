//! Behavioural tests for limits, encoding, and negotiation helpers.

use xshare_protocol::message::{
    Capabilities, Hello, ManifestEntry, Platform, TransferError, TransferRef, TransferRequest,
};
use xshare_protocol::{
    Envelope, ErrorCode, FileId, MessageBody, MessageId, ProtocolError, ProtocolVersion, SessionId,
    TransferId, decode_message, decode_message_frame, encode_message, encode_message_frame, limits,
};

fn ids() -> (MessageId, SessionId, TransferId) {
    (
        MessageId::parse("6f1c3c1e-8a4b-4c2d-9e7f-000000000001").unwrap(),
        SessionId::parse("0b7e2f4a-1c3d-4e5f-8a9b-0c1d2e3f4a5b").unwrap(),
        TransferId::parse("3d5e7f9a-2b4c-4d6e-8f0a-1b2c3d4e5f60").unwrap(),
    )
}

fn envelope(body: MessageBody) -> Envelope {
    let (message_id, session_id, _) = ids();
    Envelope {
        message_id,
        session_id,
        body,
    }
}

fn file_id(n: u32) -> FileId {
    FileId::parse(&format!("a1000000-0000-4000-8000-{n:012x}")).unwrap()
}

#[test]
fn golden_encoding_is_stable() {
    let (_, _, transfer_id) = ids();
    let bytes = encode_message(&envelope(MessageBody::TransferStart(TransferRef {
        transfer_id,
    })))
    .unwrap();
    assert_eq!(
        std::str::from_utf8(&bytes).unwrap(),
        r#"{"version":1,"messageId":"6f1c3c1e-8a4b-4c2d-9e7f-000000000001","type":"TRANSFER_START","sessionId":"0b7e2f4a-1c3d-4e5f-8a9b-0c1d2e3f4a5b","payload":{"transferId":"3d5e7f9a-2b4c-4d6e-8f0a-1b2c3d4e5f60"}}"#
    );
}

#[test]
fn framed_round_trip() {
    let hello = envelope(MessageBody::Hello(Hello {
        device_id: "dev_1".into(),
        display_name: "Desk".into(),
        platform: Platform::Linux,
        app_version: "0.0.0".into(),
        supported_versions: vec![ProtocolVersion::CURRENT],
    }));
    let frame = encode_message_frame(&hello).unwrap();
    let (decoded, used) = decode_message_frame(&frame).unwrap().unwrap();
    assert_eq!(decoded, hello);
    assert_eq!(used, frame.len());
}

#[test]
fn oversized_messages_are_rejected_by_type() {
    let (_, _, transfer_id) = ids();
    // A non-manifest message padded past the control limit (padding goes in an
    // ignored unknown field) must fail even though it is under the manifest limit.
    let pad = "x".repeat(limits::MAX_CONTROL_MESSAGE_BYTES);
    let json = format!(
        r#"{{"version":1,"messageId":"6f1c3c1e-8a4b-4c2d-9e7f-000000000001","type":"TRANSFER_START","sessionId":"0b7e2f4a-1c3d-4e5f-8a9b-0c1d2e3f4a5b","payload":{{"transferId":"{transfer_id}","pad":"{pad}"}}}}"#
    );
    let err = decode_message(json.as_bytes()).unwrap_err();
    assert_eq!(err.code(), ErrorCode::MessageTooLarge);

    let huge = vec![b' '; limits::MAX_MANIFEST_MESSAGE_BYTES + 1];
    assert_eq!(
        decode_message(&huge).unwrap_err().code(),
        ErrorCode::MessageTooLarge
    );
}

#[test]
fn deep_nesting_is_rejected_before_parsing() {
    let depth = limits::MAX_JSON_NESTING_DEPTH + 1;
    let json = format!("{}{}", "[".repeat(depth), "]".repeat(depth));
    assert!(matches!(
        decode_message(json.as_bytes()),
        Err(ProtocolError::NestingTooDeep { .. })
    ));
    // Brackets inside strings do not count.
    let inside = format!(r#"{{"a":"{}"}}"#, "[".repeat(depth));
    assert_ne!(
        decode_message(inside.as_bytes()).unwrap_err().code(),
        ErrorCode::LimitExceeded
    );
}

#[test]
fn manifest_entry_limit_is_enforced() {
    let (_, _, transfer_id) = ids();
    let entries: Vec<ManifestEntry> = (0..=u32::try_from(limits::MAX_MANIFEST_ENTRIES).unwrap())
        .map(|n| ManifestEntry {
            file_id: file_id(n + 1),
            relative_path: format!("f{n}"),
            size: 0,
            media_type: None,
            sha256: None,
        })
        .collect();
    let body = MessageBody::TransferRequest(TransferRequest {
        transfer_id,
        total_size: 0,
        entries,
    });
    assert_eq!(
        body.validate().unwrap_err().code(),
        ErrorCode::LimitExceeded
    );
}

#[test]
fn encode_refuses_invalid_messages() {
    let (_, _, transfer_id) = ids();
    let unsafe_path = MessageBody::TransferRequest(TransferRequest {
        transfer_id,
        total_size: 1,
        entries: vec![ManifestEntry {
            file_id: file_id(1),
            relative_path: "../escape".into(),
            size: 1,
            media_type: None,
            sha256: None,
        }],
    });
    assert_eq!(
        encode_message(&envelope(unsafe_path)).unwrap_err().code(),
        ErrorCode::PathUnsafe
    );

    let unrecognized = MessageBody::TransferError(TransferError {
        transfer_id: None,
        code: ErrorCode::Unrecognized,
        message: None,
    });
    assert!(encode_message(&envelope(unrecognized)).is_err());
}

#[test]
fn unmet_required_features_are_reported() {
    let caps = Capabilities {
        protocol: ProtocolVersion::CURRENT,
        features: vec!["folders".into(), "sha256".into()],
        required: vec!["sha256".into()],
    };
    assert_eq!(caps.unmet_required(&["folders"]), vec!["sha256"]);
    assert!(caps.unmet_required(&["sha256"]).is_empty());
}

#[test]
fn retryability_follows_registry() {
    assert!(ErrorCode::ConnectionLost.is_retryable());
    assert!(!ErrorCode::IntegrityMismatch.is_retryable());
    assert!(!ErrorCode::Unrecognized.is_retryable());
}
