//! Async framing over a byte stream (`docs/PROTOCOL.md` §10.1).

use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, ReadHalf, WriteHalf};
use tokio::time::timeout;
use xshare_protocol::{
    Envelope, Frame, data_frame_header, decode_frame, decode_message, encode_message_frame,
};

use crate::{DEFAULT_IDLE_TIMEOUT, TransportError};

/// Size of each socket read. The receive buffer never holds more than one
/// maximum-size frame plus one read.
const READ_CHUNK: usize = 64 * 1024;

/// One decoded incoming frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Incoming {
    /// A validated control message.
    Message(Envelope),
    /// A chunk of file data (≤ 256 KiB).
    Data(Vec<u8>),
}

/// Splits a stream into a frame reader and writer using [`DEFAULT_IDLE_TIMEOUT`].
pub fn framed<S: AsyncRead + AsyncWrite>(
    stream: S,
) -> (FrameReader<ReadHalf<S>>, FrameWriter<WriteHalf<S>>) {
    let (r, w) = tokio::io::split(stream);
    (
        FrameReader::new(r, DEFAULT_IDLE_TIMEOUT),
        FrameWriter::new(w, DEFAULT_IDLE_TIMEOUT),
    )
}

/// Reads frames with bounded buffering.
#[derive(Debug)]
pub struct FrameReader<R> {
    inner: R,
    buf: Vec<u8>,
    scratch: Box<[u8]>,
    idle_timeout: Duration,
}

impl<R: AsyncRead + Unpin> FrameReader<R> {
    /// Wraps a reader. `idle_timeout` applies to [`Self::next`].
    pub fn new(inner: R, idle_timeout: Duration) -> Self {
        Self {
            inner,
            buf: Vec::new(),
            scratch: vec![0; READ_CHUNK].into_boxed_slice(),
            idle_timeout,
        }
    }

    /// Reads the next frame, failing if the peer sends nothing for the idle timeout.
    pub async fn next(&mut self) -> Result<Incoming, TransportError> {
        self.next_within(Some(self.idle_timeout)).await
    }

    /// Reads the next frame. `per_read` bounds each wait for bytes; `None`
    /// waits indefinitely (use only when another mechanism ensures liveness).
    ///
    /// Cancel-safe: if the future is dropped, no received bytes are lost.
    pub async fn next_within(
        &mut self,
        per_read: Option<Duration>,
    ) -> Result<Incoming, TransportError> {
        loop {
            if let Some((frame, used)) = decode_frame(&self.buf)? {
                let incoming = match frame {
                    Frame::Control(payload) => Incoming::Message(decode_message(payload)?),
                    Frame::Data(chunk) => Incoming::Data(chunk.to_vec()),
                };
                self.buf.drain(..used);
                return Ok(incoming);
            }
            let read = self.inner.read(&mut self.scratch);
            let n = match per_read {
                Some(limit) => timeout(limit, read)
                    .await
                    .map_err(|_| TransportError::Timeout(limit))??,
                None => read.await?,
            };
            if n == 0 {
                return Err(if self.buf.is_empty() {
                    TransportError::Closed
                } else {
                    TransportError::Io(std::io::ErrorKind::UnexpectedEof.into())
                });
            }
            self.buf.extend_from_slice(&self.scratch[..n]);
        }
    }
}

/// Writes frames; every write is bounded by the write timeout.
#[derive(Debug)]
pub struct FrameWriter<W> {
    inner: W,
    write_timeout: Duration,
}

impl<W: AsyncWrite + Unpin> FrameWriter<W> {
    /// Wraps a writer.
    pub fn new(inner: W, write_timeout: Duration) -> Self {
        Self {
            inner,
            write_timeout,
        }
    }

    async fn write_all(&mut self, bytes: &[u8]) -> Result<(), TransportError> {
        let limit = self.write_timeout;
        timeout(limit, self.inner.write_all(bytes))
            .await
            .map_err(|_| TransportError::Timeout(limit))??;
        Ok(())
    }

    /// Validates, encodes, and sends one control message.
    pub async fn send_message(&mut self, envelope: &Envelope) -> Result<(), TransportError> {
        let frame = encode_message_frame(envelope)?;
        self.write_all(&frame).await?;
        self.flush().await
    }

    /// Sends one data frame carrying `chunk` (1 byte – 256 KiB).
    pub async fn send_data(&mut self, chunk: &[u8]) -> Result<(), TransportError> {
        let header = data_frame_header(chunk.len())?;
        self.write_all(&header).await?;
        self.write_all(chunk).await
    }

    /// Flushes buffered bytes.
    pub async fn flush(&mut self) -> Result<(), TransportError> {
        let limit = self.write_timeout;
        timeout(limit, self.inner.flush())
            .await
            .map_err(|_| TransportError::Timeout(limit))??;
        Ok(())
    }

    /// Flushes and closes the write direction.
    pub async fn shutdown(&mut self) -> Result<(), TransportError> {
        let limit = self.write_timeout;
        timeout(limit, self.inner.shutdown())
            .await
            .map_err(|_| TransportError::Timeout(limit))??;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::duplex;
    use xshare_protocol::message::{MessageBody, TransferRef};
    use xshare_protocol::{MessageId, SessionId, TransferId, encode_data_frame};

    fn start() -> Envelope {
        Envelope {
            message_id: MessageId::parse("6f1c3c1e-8a4b-4c2d-9e7f-000000000001").unwrap(),
            session_id: SessionId::parse("0b7e2f4a-1c3d-4e5f-8a9b-0c1d2e3f4a5b").unwrap(),
            body: MessageBody::TransferStart(TransferRef {
                transfer_id: TransferId::parse("3d5e7f9a-2b4c-4d6e-8f0a-1b2c3d4e5f60").unwrap(),
            }),
        }
    }

    #[tokio::test]
    async fn messages_and_data_cross_a_tiny_pipe() {
        // A 7-byte pipe forces every frame to arrive in many partial reads.
        let (a, b) = duplex(7);
        let (_ra, mut wa) = framed(a);
        let (mut rb, _wb) = framed(b);
        let msg = start();
        let sent = msg.clone();
        let writer = tokio::spawn(async move {
            wa.send_message(&sent).await.unwrap();
            wa.send_data(&[42; 1000]).await.unwrap();
            wa.shutdown().await.unwrap();
        });
        assert_eq!(rb.next().await.unwrap(), Incoming::Message(msg));
        assert_eq!(rb.next().await.unwrap(), Incoming::Data(vec![42; 1000]));
        assert!(matches!(rb.next().await, Err(TransportError::Closed)));
        writer.await.unwrap();
    }

    #[tokio::test]
    async fn oversized_header_fails_without_buffering() {
        let (mut a, b) = duplex(64);
        let (mut rb, _wb) = framed(b);
        a.write_all(&[0xff, 0xff, 0xff, 0xff, 0x01]).await.unwrap();
        assert!(matches!(rb.next().await, Err(TransportError::Protocol(_))));
    }

    #[tokio::test]
    async fn truncated_frame_is_an_error_not_a_clean_close() {
        let (mut a, b) = duplex(64);
        let (mut rb, _wb) = framed(b);
        let frame = encode_data_frame(&[1, 2, 3]).unwrap();
        a.write_all(&frame[..frame.len() - 1]).await.unwrap();
        drop(a);
        assert!(matches!(rb.next().await, Err(TransportError::Io(_))));
    }

    #[tokio::test]
    async fn silent_peer_times_out() {
        let (_a, b) = duplex(64);
        let (r, _w) = tokio::io::split(b);
        let mut rb = FrameReader::new(r, Duration::from_millis(50));
        assert!(matches!(rb.next().await, Err(TransportError::Timeout(_))));
    }
}
