// SPDX-License-Identifier: MIT OR Apache-2.0
//! The binary packet protocol (RFC 4253, 6) with the ciphers of the broker (4.22):
//! `chacha20-poly1305@openssh.com` (`PROTOCOL.chacha20poly1305` of OpenSSH) and
//! `aes256-gcm@openssh.com`, `aes128-gcm@openssh.com` (RFC 5647). The three are AEAD ciphers, so
//! no MAC algorithm applies. Before the first `SSH_MSG_NEWKEYS` the packets are in clear.

use ring::aead::{self, Aad, LessSafeKey, Nonce, UnboundKey, chacha20_poly1305_openssh as chacha};

/// The largest packet that the broker reads or writes, as OpenSSH (`PACKET_MAX_SIZE`).
pub const MAX_PACKET: usize = 256 * 1024;

/// The length of the tag of each AEAD cipher.
pub const TAG_LEN: usize = 16;

/// A cipher that the key exchange can choose, in the order of preference of the broker.
pub const CIPHERS: [&str; 3] = ["chacha20-poly1305@openssh.com", "aes256-gcm@openssh.com", "aes128-gcm@openssh.com"];

/// The lengths of the key and of the IV of a cipher, from its name.
pub fn key_lengths(name: &str) -> Option<(usize, usize)> {
    match name {
        "chacha20-poly1305@openssh.com" => Some((chacha::KEY_LEN, 0)),
        "aes256-gcm@openssh.com" => Some((32, 12)),
        "aes128-gcm@openssh.com" => Some((16, 12)),
        _ => None,
    }
}

/// An error of the packet layer: the connection ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PacketError {
    /// A length outside the bounds, or a padding that is not valid.
    Length,
    /// The tag does not verify.
    Tag,
}

/// The IV of AES-GCM: a fixed field of 4 bytes and a counter of 8 bytes that grows by one for
/// each packet (RFC 5647, 7.1).
#[derive(Debug, Clone, Copy)]
struct GcmIv([u8; 12]);

impl GcmIv {
    fn next(&mut self) -> Nonce {
        let nonce = Nonce::assume_unique_for_key(self.0);
        let mut counter = u64::from_be_bytes([
            self.0[4], self.0[5], self.0[6], self.0[7], self.0[8], self.0[9], self.0[10], self.0[11],
        ]);
        counter = counter.wrapping_add(1);
        self.0[4..].copy_from_slice(&counter.to_be_bytes());
        nonce
    }
}

enum Mode {
    Clear,
    ChaCha(Box<chacha::SealingKey>, Box<chacha::OpeningKey>),
    Gcm(Box<LessSafeKey>, GcmIv),
}

/// The key of one direction of a connection.
pub struct DirectionKey {
    mode: Mode,
}

impl std::fmt::Debug for DirectionKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let name = match self.mode {
            Mode::Clear => "clear",
            Mode::ChaCha(..) => "chacha20-poly1305",
            Mode::Gcm(..) => "aes-gcm",
        };
        write!(f, "DirectionKey({name})")
    }
}

impl DirectionKey {
    /// The packets in clear, before the first key exchange.
    pub fn clear() -> DirectionKey {
        DirectionKey { mode: Mode::Clear }
    }

    /// A key from the name of the cipher, the key and the IV of the key derivation (RFC 4253, 7.2).
    pub fn new(name: &str, key: &[u8], iv: &[u8]) -> Option<DirectionKey> {
        let mode = match name {
            "chacha20-poly1305@openssh.com" => {
                let material: &[u8; chacha::KEY_LEN] = key.try_into().ok()?;
                Mode::ChaCha(Box::new(chacha::SealingKey::new(material)), Box::new(chacha::OpeningKey::new(material)))
            }
            "aes256-gcm@openssh.com" | "aes128-gcm@openssh.com" => {
                let alg = if name.starts_with("aes256") { &aead::AES_256_GCM } else { &aead::AES_128_GCM };
                let key = LessSafeKey::new(UnboundKey::new(alg, key).ok()?);
                Mode::Gcm(Box::new(key), GcmIv(iv.try_into().ok()?))
            }
            _ => return None,
        };
        Some(DirectionKey { mode })
    }

    /// The block size of the padding.
    fn block(&self) -> usize {
        match self.mode {
            Mode::Gcm(..) => 16,
            _ => 8,
        }
    }

    fn tag_len(&self) -> usize {
        match self.mode {
            Mode::Clear => 0,
            _ => TAG_LEN,
        }
    }

    /// Seal a payload into the bytes of one packet, with the sequence number of the packet.
    pub fn seal(&mut self, seq: u32, payload: &[u8]) -> Vec<u8> {
        let block = self.block();
        // The AEAD ciphers align the packet with no length field; the clear packets align with it.
        let aligned = match self.mode {
            Mode::Clear => 4 + 1 + payload.len(),
            _ => 1 + payload.len(),
        };
        let mut pad = block - aligned % block;
        if pad < 4 {
            pad += block;
        }
        let packet_len = 1 + payload.len() + pad;
        let mut out = Vec::with_capacity(4 + packet_len + self.tag_len());
        out.extend_from_slice(&u32::try_from(packet_len).unwrap_or(u32::MAX).to_be_bytes());
        out.push(u8::try_from(pad).unwrap_or(4));
        out.extend_from_slice(payload);
        out.resize(4 + packet_len, 0);
        match &mut self.mode {
            Mode::Clear => {}
            Mode::ChaCha(sealing, _) => {
                let mut tag = [0u8; TAG_LEN];
                sealing.seal_in_place(seq, &mut out, &mut tag);
                out.extend_from_slice(&tag);
            }
            Mode::Gcm(key, iv) => {
                let nonce = iv.next();
                let (len, body) = out.split_at_mut(4);
                let aad = Aad::from(<[u8; 4]>::try_from(&*len).unwrap_or([0; 4]));
                let tag = match key.seal_in_place_separate_tag(nonce, aad, body) {
                    Ok(t) => t,
                    // The body is far below the bound of AES-GCM: this does not happen.
                    Err(_) => return Vec::new(),
                };
                out.extend_from_slice(tag.as_ref());
            }
        }
        out
    }

    /// The length of the rest of a packet after its first 4 bytes: the packet length and the
    /// tag. `first` is the first 4 bytes as read.
    pub fn rest_len(&self, seq: u32, first: [u8; 4]) -> Result<usize, PacketError> {
        let len = match &self.mode {
            Mode::ChaCha(_, opening) => u32::from_be_bytes(opening.decrypt_packet_length(seq, first)),
            _ => u32::from_be_bytes(first),
        };
        let len = usize::try_from(len).map_err(|_| PacketError::Length)?;
        let aligned = match self.mode {
            Mode::Clear => len + 4,
            _ => len,
        };
        if !(5..=MAX_PACKET).contains(&len) || aligned % self.block() != 0 {
            return Err(PacketError::Length);
        }
        Ok(len + self.tag_len())
    }

    /// Open a packet: `packet` holds the first 4 bytes and the rest of `rest_len`. The answer
    /// is the payload.
    pub fn open(&mut self, seq: u32, packet: &mut [u8]) -> Result<Vec<u8>, PacketError> {
        let tag_len = self.tag_len();
        let (body, tag) = packet.split_at_mut(packet.len() - tag_len);
        let plain: &[u8] = match &mut self.mode {
            Mode::Clear => &body[4..],
            Mode::ChaCha(_, opening) => {
                let tag: &[u8; TAG_LEN] = (&*tag).try_into().map_err(|_| PacketError::Tag)?;
                opening.open_in_place(seq, body, tag).map_err(|_| PacketError::Tag)?
            }
            Mode::Gcm(key, iv) => {
                let nonce = iv.next();
                let (len, rest) = body.split_at_mut(4);
                let aad = Aad::from(<[u8; 4]>::try_from(&*len).map_err(|_| PacketError::Length)?);
                let mut joined = rest.to_vec();
                joined.extend_from_slice(tag);
                let plain = key.open_in_place(nonce, aad, &mut joined).map_err(|_| PacketError::Tag)?;
                rest[..plain.len()].copy_from_slice(plain);
                &rest[..plain.len()]
            }
        };
        let (&pad, rest) = plain.split_first().ok_or(PacketError::Length)?;
        let pad = usize::from(pad);
        if pad < 4 || pad > rest.len() {
            return Err(PacketError::Length);
        }
        Ok(rest[..rest.len() - pad].to_vec())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair(name: &str) -> (DirectionKey, DirectionKey) {
        let (k, iv) = key_lengths(name).unwrap();
        let key: Vec<u8> = (0..k).map(|i| i as u8).collect();
        let ivb: Vec<u8> = (0..iv).map(|i| (i * 7) as u8).collect();
        (DirectionKey::new(name, &key, &ivb).unwrap(), DirectionKey::new(name, &key, &ivb).unwrap())
    }

    fn round_trip(sender: &mut DirectionKey, receiver: &mut DirectionKey, seq: u32, payload: &[u8]) -> Vec<u8> {
        let mut bytes = sender.seal(seq, payload);
        let first: [u8; 4] = bytes[..4].try_into().unwrap();
        let rest = receiver.rest_len(seq, first).unwrap();
        assert_eq!(bytes.len(), 4 + rest);
        receiver.open(seq, &mut bytes).unwrap()
    }

    #[test]
    fn each_cipher_seals_and_opens() {
        for name in CIPHERS {
            let (mut a, mut b) = pair(name);
            for (seq, size) in [(0u32, 0usize), (1, 1), (2, 15), (3, 16), (4, 32_768), (u32::MAX, 100)] {
                let payload: Vec<u8> = (0..size).map(|i| (i % 251) as u8).collect();
                assert_eq!(round_trip(&mut a, &mut b, seq, &payload), payload, "{name} {size}");
            }
        }
        let (mut a, mut b) = (DirectionKey::clear(), DirectionKey::clear());
        assert_eq!(round_trip(&mut a, &mut b, 0, b"\x14kexinit"), b"\x14kexinit");
    }

    #[test]
    fn the_padding_aligns_to_the_block_and_is_at_least_4() {
        for name in CIPHERS {
            let (mut a, _) = pair(name);
            for size in 0..40 {
                let bytes = a.seal(0, &vec![1; size]);
                let packet_len = bytes.len() - 4 - TAG_LEN;
                let block = if name.starts_with("aes") { 16 } else { 8 };
                assert_eq!(packet_len % block, 0, "{name} {size}");
                assert!(packet_len - 1 - size >= 4);
            }
        }
        let mut clear = DirectionKey::clear();
        for size in 0..20 {
            assert_eq!(clear.seal(0, &vec![1; size]).len() % 8, 0);
        }
    }

    #[test]
    fn a_changed_byte_or_a_wrong_sequence_number_fails() {
        for name in CIPHERS {
            let (mut a, mut b) = pair(name);
            let mut bytes = a.seal(7, b"hello");
            let n = bytes.len();
            bytes[n - 20] ^= 1;
            let first: [u8; 4] = bytes[..4].try_into().unwrap();
            let rest = b.rest_len(7, first).unwrap();
            assert_eq!(rest + 4, n);
            assert_eq!(b.open(7, &mut bytes), Err(PacketError::Tag), "{name}");
        }
        let (mut a, mut b) = pair("chacha20-poly1305@openssh.com");
        let mut bytes = a.seal(1, b"hello");
        let first: [u8; 4] = bytes[..4].try_into().unwrap();
        // The length decrypts to another value with another sequence number.
        match b.rest_len(2, first) {
            Ok(_) => assert_eq!(b.open(2, &mut bytes), Err(PacketError::Tag)),
            Err(e) => assert_eq!(e, PacketError::Length),
        }
    }

    #[test]
    fn a_length_outside_the_bounds_fails() {
        let b = DirectionKey::clear();
        assert_eq!(b.rest_len(0, (MAX_PACKET as u32 + 4).to_be_bytes()), Err(PacketError::Length));
        assert_eq!(b.rest_len(0, 4u32.to_be_bytes()), Err(PacketError::Length));
        assert_eq!(b.rest_len(0, 13u32.to_be_bytes()), Err(PacketError::Length));
        assert_eq!(b.rest_len(0, 12u32.to_be_bytes()), Ok(12));
    }
}
