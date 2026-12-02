//! Per-connection framed transport: reusable buffers, the decoding state
//! and the optional AES/CFB8 stream on each half.
//!
//! Before PLAY one task owns the whole [`Transport`] and drives the
//! handshake/status/login handlers sequentially. After login it is split
//! into a [`ReadSide`] and a [`WriteSide`] that run as two tasks.

use std::net::SocketAddr;
use std::time::Duration;

use bytes::BytesMut;
use mc_core::crypto::SHARED_SECRET_LEN;
use mc_protocol::cipher::{StreamDecryptor, StreamEncryptor};
use mc_protocol::{
    Clientbound, ConnectionState, PacketSet, Serverbound, decode_frame, encode_packet,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};

use crate::error::ConnectionError;

const READ_CHUNK: usize = 8 * 1024;

/// Inbound half: socket, receive buffer, decoder state and decryptor.
#[derive(Debug)]
pub(crate) struct ReadSide {
    socket: OwnedReadHalf,
    buf: BytesMut,
    decryptor: Option<StreamDecryptor>,
    timeout: Duration,
    /// State used to decode serverbound packets.
    pub(crate) state: ConnectionState,
}

/// Outbound half: socket, send buffer, scratch buffer and encryptor.
#[derive(Debug)]
pub(crate) struct WriteSide {
    socket: OwnedWriteHalf,
    buf: BytesMut,
    scratch: BytesMut,
    encryptor: Option<StreamEncryptor>,
    /// A write that cannot complete within this long (peer not reading)
    /// ends the connection like a read timeout.
    timeout: Duration,
    /// State whose id table clientbound packets are encoded with.
    state: ConnectionState,
}

/// Both halves plus the peer address.
#[derive(Debug)]
pub(crate) struct Transport {
    pub(crate) read: ReadSide,
    pub(crate) write: WriteSide,
    pub(crate) addr: SocketAddr,
}

impl Transport {
    /// Wraps an accepted socket in `HANDSHAKING` state.
    pub(crate) fn new(stream: TcpStream, addr: SocketAddr, read_timeout: Duration) -> Self {
        let (r, w) = stream.into_split();
        Self {
            read: ReadSide {
                socket: r,
                buf: BytesMut::with_capacity(READ_CHUNK),
                decryptor: None,
                timeout: read_timeout,
                state: ConnectionState::Handshaking,
            },
            write: WriteSide {
                socket: w,
                buf: BytesMut::with_capacity(READ_CHUNK),
                scratch: BytesMut::with_capacity(READ_CHUNK),
                encryptor: None,
                timeout: read_timeout,
                state: ConnectionState::Handshaking,
            },
            addr,
        }
    }

    /// `NetworkManager.setConnectionState`: both directions switch tables.
    pub(crate) fn set_state(&mut self, state: ConnectionState) {
        self.read.state = state;
        self.write.state = state;
    }

    /// `NetworkManager.enableEncryption`. Pending output must already be
    /// flushed; bytes the client sent after its encryption response are
    /// already ciphertext and are decrypted in place.
    pub(crate) fn enable_encryption(&mut self, secret: &[u8; SHARED_SECRET_LEN]) {
        debug_assert!(
            self.write.buf.is_empty(),
            "flush before enabling encryption"
        );
        let mut decryptor = StreamDecryptor::new(secret);
        decryptor.decrypt(&mut self.read.buf);
        self.read.decryptor = Some(decryptor);
        self.write.encryptor = Some(StreamEncryptor::new(secret));
    }

    /// Queues `packet` and writes everything queued.
    pub(crate) async fn send(&mut self, packet: &Clientbound) -> Result<(), ConnectionError> {
        self.write.queue(packet)?;
        self.write.flush().await
    }

    /// Sends `packet`, then closes the connection (`closeChannel` after
    /// `scheduleOutboundPacket`): the packet is flushed before the FIN.
    pub(crate) async fn send_and_close(mut self, packet: &Clientbound) {
        if self.send(packet).await.is_ok() {
            self.write.shutdown().await;
        }
    }
}

impl ReadSide {
    /// The unread bytes received so far.
    pub(crate) fn buffered(&self) -> &[u8] {
        &self.buf
    }

    /// Reads once from the socket (respecting the read timeout) and
    /// decrypts what arrived. Cancel-safe: bytes are only appended when the
    /// read completes.
    pub(crate) async fn fill(&mut self) -> Result<(), ConnectionError> {
        self.buf.reserve(READ_CHUNK);
        let start = self.buf.len();
        let n = tokio::time::timeout(self.timeout, self.socket.read_buf(&mut self.buf))
            .await
            .map_err(|_| ConnectionError::Timeout)??;
        if n == 0 {
            return Err(ConnectionError::EndOfStream);
        }
        if let Some(d) = &mut self.decryptor {
            d.decrypt(&mut self.buf[start..]);
        }
        Ok(())
    }

    /// Decodes the next complete serverbound packet, reading as needed.
    /// Cancel-safe.
    pub(crate) async fn read_packet(&mut self) -> Result<Serverbound, ConnectionError> {
        loop {
            if let Some(packet) = decode_frame::<Serverbound>(self.state, &mut self.buf)? {
                return Ok(packet);
            }
            self.fill().await?;
        }
    }
}

impl WriteSide {
    /// Encodes `packet` into the send buffer. Like `NetworkManager.dispatchPacket`,
    /// a packet from another state switches the outbound table to that state.
    pub(crate) fn queue(&mut self, packet: &Clientbound) -> Result<(), ConnectionError> {
        self.state = packet.state();
        encode_packet(self.state, packet, &mut self.scratch, &mut self.buf)?;
        Ok(())
    }

    /// Encrypts and writes everything queued.
    pub(crate) async fn flush(&mut self) -> Result<(), ConnectionError> {
        if self.buf.is_empty() {
            return Ok(());
        }
        if let Some(e) = &mut self.encryptor {
            e.encrypt(&mut self.buf);
        }
        let result = tokio::time::timeout(self.timeout, self.socket.write_all(&self.buf)).await;
        self.buf.clear();
        result
            .map_err(|_| ConnectionError::Timeout)?
            .map_err(ConnectionError::from)
    }

    /// Bytes queued but not yet flushed.
    pub(crate) fn pending(&self) -> usize {
        self.buf.len()
    }

    /// Writes raw bytes (legacy ping reply), bypassing framing.
    pub(crate) async fn write_raw(&mut self, bytes: &[u8]) -> Result<(), ConnectionError> {
        self.socket
            .write_all(bytes)
            .await
            .map_err(ConnectionError::from)
    }

    /// Flushes the socket and sends FIN.
    pub(crate) async fn shutdown(&mut self) {
        let _ = self.socket.shutdown().await;
    }
}
