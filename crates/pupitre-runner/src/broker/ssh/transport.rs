// SPDX-License-Identifier: MIT OR Apache-2.0
//! The two directions of one TCP connection of the broker: the version lines (RFC 4253, 4.2)
//! and the packets with their sequence numbers (RFC 4253, 6.4).

use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};

use super::cipher::{DirectionKey, PacketError};

/// The version line of the broker, with no line end. It names no version of Pupitre.
pub const CLIENT_VERSION: &[u8] = b"SSH-2.0-Pupitre";

/// The most lines that a host can send before its version line, as OpenSSH.
const MAX_LINES: usize = 1024;

/// The longest line before the version line, and the longest version line (RFC 4253: 255).
const MAX_LINE: usize = 8192;

/// A failure of the packet layer. The connection ends.
#[derive(Debug)]
pub enum TransportError {
    /// The socket failed or closed.
    Io(std::io::Error),
    /// A packet or a version line is not valid.
    Packet(&'static str),
}

impl std::fmt::Display for TransportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TransportError::Io(e) => write!(f, "{e}"),
            TransportError::Packet(t) => f.write_str(t),
        }
    }
}

impl From<std::io::Error> for TransportError {
    fn from(e: std::io::Error) -> TransportError {
        TransportError::Io(e)
    }
}

impl From<PacketError> for TransportError {
    fn from(e: PacketError) -> TransportError {
        TransportError::Packet(match e {
            PacketError::Length => "a packet has a length or a padding that is not valid",
            PacketError::Tag => "a packet does not verify",
        })
    }
}

/// The receiving direction.
pub struct PacketReader {
    stream: BufReader<OwnedReadHalf>,
    key: DirectionKey,
    /// The sequence number of the next packet.
    pub seq: u32,
    /// The bytes of the packets since the last key exchange.
    pub bytes: u64,
}

impl PacketReader {
    /// The reader of a TCP connection, in clear.
    pub fn new(half: OwnedReadHalf) -> PacketReader {
        PacketReader { stream: BufReader::new(half), key: DirectionKey::clear(), seq: 0, bytes: 0 }
    }

    /// The version line of the host: the lines before it are skipped (RFC 4253, 4.2). The line
    /// starts with `SSH-2.0-` and ends with CR LF or LF. The answer has no line end.
    pub async fn read_version(&mut self) -> Result<Vec<u8>, TransportError> {
        for _ in 0..MAX_LINES {
            let mut line = Vec::new();
            let n = (&mut self.stream).take(MAX_LINE as u64 + 1).read_until(b'\n', &mut line).await?;
            if n == 0 {
                return Err(TransportError::Packet("the host closed the connection before its version line"));
            }
            if line.last() != Some(&b'\n') {
                return Err(TransportError::Packet("a line before the version of the host is too long"));
            }
            line.pop();
            if line.last() == Some(&b'\r') {
                line.pop();
            }
            if line.starts_with(b"SSH-") {
                if !line.starts_with(b"SSH-2.0-") || line.len() > 253 {
                    return Err(TransportError::Packet("the host does not give the protocol version 2.0"));
                }
                if line.iter().any(|b| !(0x20..=0x7e).contains(b)) {
                    return Err(TransportError::Packet("the version line of the host is not printable ASCII"));
                }
                return Ok(line);
            }
        }
        Err(TransportError::Packet("the host sent too many lines before its version"))
    }

    /// Read one packet: the payload.
    pub async fn read_packet(&mut self) -> Result<Vec<u8>, TransportError> {
        let mut first = [0u8; 4];
        self.stream.read_exact(&mut first).await?;
        let rest = self.key.rest_len(self.seq, first)?;
        let mut packet = vec![0u8; 4 + rest];
        packet[..4].copy_from_slice(&first);
        self.stream.read_exact(&mut packet[4..]).await?;
        let payload = self.key.open(self.seq, &mut packet)?;
        // A wrap of the sequence number breaks the keys of the direction: the connection ends (4.22 item 9).
        self.seq = self.seq.checked_add(1).ok_or(TransportError::Packet("the sequence number of the host wrapped"))?;
        self.bytes += packet.len() as u64;
        if payload.is_empty() {
            return Err(TransportError::Packet("a packet has no message"));
        }
        Ok(payload)
    }

    /// The new key after `SSH_MSG_NEWKEYS`. The strict mode resets the sequence number.
    pub fn new_key(&mut self, key: DirectionKey) {
        self.key = key;
        self.seq = 0;
        self.bytes = 0;
    }
}

/// The sending direction.
pub struct PacketWriter {
    stream: OwnedWriteHalf,
    key: DirectionKey,
    /// The sequence number of the next packet.
    pub seq: u32,
    /// The bytes of the packets since the last key exchange.
    pub bytes: u64,
}

impl PacketWriter {
    /// The writer of a TCP connection, in clear.
    pub fn new(half: OwnedWriteHalf) -> PacketWriter {
        PacketWriter { stream: half, key: DirectionKey::clear(), seq: 0, bytes: 0 }
    }

    /// Write the version line of the broker.
    pub async fn write_version(&mut self) -> Result<(), TransportError> {
        let mut line = CLIENT_VERSION.to_vec();
        line.extend_from_slice(b"\r\n");
        self.stream.write_all(&line).await?;
        Ok(())
    }

    /// Write one packet.
    pub async fn write_packet(&mut self, payload: &[u8]) -> Result<(), TransportError> {
        let bytes = self.key.seal(self.seq, payload);
        if bytes.is_empty() {
            return Err(TransportError::Packet("a packet cannot be sealed"));
        }
        self.stream.write_all(&bytes).await?;
        self.seq =
            self.seq.checked_add(1).ok_or(TransportError::Packet("the sequence number of the broker wrapped"))?;
        self.bytes += bytes.len() as u64;
        Ok(())
    }

    /// The new key after the `SSH_MSG_NEWKEYS` of the broker. The strict mode resets the
    /// sequence number.
    pub fn new_key(&mut self, key: DirectionKey) {
        self.key = key;
        self.seq = 0;
        self.bytes = 0;
    }

    /// Close the sending direction.
    pub async fn shutdown(&mut self) {
        let _ = self.stream.shutdown().await;
    }
}

#[cfg(test)]
mod tests {
    use tokio::net::{TcpListener, TcpStream};

    use super::*;

    /// 4.22 item 9: a sequence number that would wrap ends the connection, in each direction.
    #[tokio::test]
    async fn p4_22_a_wrap_of_a_sequence_number_is_fatal() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (client, accepted) = tokio::join!(TcpStream::connect(addr), listener.accept());
        let (client_read, client_write) = client.unwrap().into_split();
        let (server_read, server_write) = accepted.unwrap().0.into_split();
        let mut writer = PacketWriter::new(server_write);
        let mut reader = PacketReader::new(client_read);
        // One packet in clear: the sequence number of the sender is the last one that exists.
        writer.seq = u32::MAX;
        assert!(writer.write_packet(&[2, 0, 0]).await.is_err(), "the writer does not wrap");
        writer.seq = 5;
        writer.write_packet(&[2, 0, 0]).await.unwrap();
        reader.seq = u32::MAX;
        assert!(reader.read_packet().await.is_err(), "the reader does not wrap");
        // The packets below the end go through.
        writer.write_packet(&[2, 0, 0]).await.unwrap();
        reader.seq = 0;
        assert_eq!(reader.read_packet().await.unwrap(), vec![2, 0, 0]);
        drop((client_write, server_read));
    }
}
