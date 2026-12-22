//! Length-prefixed frame codec (`docs/PROTOCOL.md` §10.1).
//!
//! ```text
//! +----------------------+-----------+--------------------------+
//! | length: u32 (BE)     | kind: u8  | payload: `length` bytes  |
//! +----------------------+-----------+--------------------------+
//! ```
//!
//! `length` counts payload bytes only and must be at least 1.
//! - Kind `0x01` carries one UTF-8 JSON control message (≤ [`MAX_FRAME_PAYLOAD_BYTES`]).
//! - Kind `0x02` carries raw bytes of the file opened by the most recent
//!   `FILE_BEGIN` (≤ [`MAX_DATA_FRAME_PAYLOAD_BYTES`]); see §10.7.
//!
//! The codec works on byte buffers only; it performs no I/O. The header is
//! validated before any payload is buffered, so an oversized or unknown frame
//! is rejected after reading 5 bytes.

use crate::error::ProtocolError;
use crate::limits::{MAX_DATA_FRAME_PAYLOAD_BYTES, MAX_FRAME_PAYLOAD_BYTES};
use crate::message::{Envelope, decode_message, encode_message};

/// Size of the frame header in bytes.
pub const FRAME_HEADER_LEN: usize = 5;

/// Frame kind byte for a JSON control message.
pub const FRAME_KIND_CONTROL: u8 = 0x01;

/// Frame kind byte for binary file data.
pub const FRAME_KIND_DATA: u8 = 0x02;

/// A complete decoded frame borrowing from the input buffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Frame<'a> {
    /// One JSON control message (decode it with [`decode_message`]).
    Control(&'a [u8]),
    /// A chunk of file data for the currently open file.
    Data(&'a [u8]),
}

fn encode_frame(kind: u8, payload: &[u8], limit: usize) -> Result<Vec<u8>, ProtocolError> {
    if payload.is_empty() {
        return Err(ProtocolError::EmptyFrame);
    }
    let too_large = || ProtocolError::MessageTooLarge {
        size: payload.len(),
        limit,
    };
    if payload.len() > limit {
        return Err(too_large());
    }
    let len = u32::try_from(payload.len()).map_err(|_| too_large())?;
    let mut out = Vec::with_capacity(FRAME_HEADER_LEN + payload.len());
    out.extend_from_slice(&len.to_be_bytes());
    out.push(kind);
    out.extend_from_slice(payload);
    Ok(out)
}

/// Encodes `payload` (one JSON control message) as a control frame.
pub fn encode_control_frame(payload: &[u8]) -> Result<Vec<u8>, ProtocolError> {
    encode_frame(FRAME_KIND_CONTROL, payload, MAX_FRAME_PAYLOAD_BYTES)
}

/// Encodes a chunk of file data as a data frame.
pub fn encode_data_frame(chunk: &[u8]) -> Result<Vec<u8>, ProtocolError> {
    encode_frame(FRAME_KIND_DATA, chunk, MAX_DATA_FRAME_PAYLOAD_BYTES)
}

/// Encodes only the 5-byte header of a data frame carrying `len` bytes, so a
/// writer can send the header and then the caller's buffer without copying.
pub fn data_frame_header(len: usize) -> Result<[u8; FRAME_HEADER_LEN], ProtocolError> {
    if len == 0 {
        return Err(ProtocolError::EmptyFrame);
    }
    let too_large = || ProtocolError::MessageTooLarge {
        size: len,
        limit: MAX_DATA_FRAME_PAYLOAD_BYTES,
    };
    if len > MAX_DATA_FRAME_PAYLOAD_BYTES {
        return Err(too_large());
    }
    let l = u32::try_from(len).map_err(|_| too_large())?.to_be_bytes();
    Ok([l[0], l[1], l[2], l[3], FRAME_KIND_DATA])
}

/// Attempts to decode one frame from the start of `buf`.
///
/// Returns `Ok(None)` when more bytes are needed, or `Ok(Some((frame, consumed)))`
/// where `consumed` is the number of bytes to drop from the buffer. Errors are
/// fatal for the connection: the stream cannot be resynchronized.
pub fn decode_frame(buf: &[u8]) -> Result<Option<(Frame<'_>, usize)>, ProtocolError> {
    let Some(header) = buf.get(..FRAME_HEADER_LEN) else {
        return Ok(None);
    };
    let declared = u32::from_be_bytes([header[0], header[1], header[2], header[3]]);
    // u32 always fits in usize on supported (32/64-bit) targets.
    let len = declared as usize;
    let kind = header[4];
    let limit = match kind {
        FRAME_KIND_CONTROL => MAX_FRAME_PAYLOAD_BYTES,
        FRAME_KIND_DATA => MAX_DATA_FRAME_PAYLOAD_BYTES,
        other => return Err(ProtocolError::UnknownFrameKind(other)),
    };
    if len == 0 {
        return Err(ProtocolError::EmptyFrame);
    }
    if len > limit {
        return Err(ProtocolError::MessageTooLarge { size: len, limit });
    }
    let end = FRAME_HEADER_LEN + len;
    Ok(buf.get(FRAME_HEADER_LEN..end).map(|payload| {
        let frame = if kind == FRAME_KIND_DATA {
            Frame::Data(payload)
        } else {
            Frame::Control(payload)
        };
        (frame, end)
    }))
}

/// Encodes a message and wraps it in a control frame.
pub fn encode_message_frame(envelope: &Envelope) -> Result<Vec<u8>, ProtocolError> {
    encode_control_frame(&encode_message(envelope)?)
}

/// Decodes one control frame and the message it carries from the start of `buf`.
/// Same buffering contract as [`decode_frame`]. A data frame here is a
/// protocol violation and fails with `MALFORMED_MESSAGE`.
pub fn decode_message_frame(buf: &[u8]) -> Result<Option<(Envelope, usize)>, ProtocolError> {
    match decode_frame(buf)? {
        None => Ok(None),
        Some((Frame::Control(payload), consumed)) => Ok(Some((decode_message(payload)?, consumed))),
        Some((Frame::Data(_), _)) => Err(ProtocolError::UnexpectedDataFrame),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_reports_consumed_bytes() {
        let mut stream = encode_control_frame(b"{}").unwrap();
        stream.extend_from_slice(&encode_data_frame(b"\x00\x01").unwrap());
        let (frame, used) = decode_frame(&stream).unwrap().unwrap();
        assert_eq!(frame, Frame::Control(b"{}"));
        assert_eq!(used, FRAME_HEADER_LEN + 2);
        let (frame, _) = decode_frame(&stream[used..]).unwrap().unwrap();
        assert_eq!(frame, Frame::Data(b"\x00\x01"));
        let mut manual = data_frame_header(2).unwrap().to_vec();
        manual.extend_from_slice(b"\x00\x01");
        assert_eq!(manual, encode_data_frame(b"\x00\x01").unwrap());
    }

    #[test]
    fn incomplete_input_needs_more_bytes() {
        let frame = encode_control_frame(b"{\"a\":1}").unwrap();
        for cut in 0..frame.len() {
            assert_eq!(decode_frame(&frame[..cut]), Ok(None), "cut at {cut}");
        }
    }

    #[test]
    fn rejects_bad_headers_before_payload_arrives() {
        let header = |len: usize, kind: u8| {
            let l = u32::try_from(len).unwrap().to_be_bytes();
            [l[0], l[1], l[2], l[3], kind]
        };
        assert!(matches!(
            decode_frame(&header(MAX_FRAME_PAYLOAD_BYTES + 1, FRAME_KIND_CONTROL)),
            Err(ProtocolError::MessageTooLarge { .. })
        ));
        assert!(matches!(
            decode_frame(&header(MAX_DATA_FRAME_PAYLOAD_BYTES + 1, FRAME_KIND_DATA)),
            Err(ProtocolError::MessageTooLarge { .. })
        ));
        assert_eq!(
            decode_frame(&header(0, FRAME_KIND_CONTROL)),
            Err(ProtocolError::EmptyFrame)
        );
        assert_eq!(
            decode_frame(&header(1, 0x7f)),
            Err(ProtocolError::UnknownFrameKind(0x7f))
        );
        assert_eq!(encode_control_frame(b""), Err(ProtocolError::EmptyFrame));
        assert!(encode_data_frame(&vec![0; MAX_DATA_FRAME_PAYLOAD_BYTES + 1]).is_err());
    }
}
