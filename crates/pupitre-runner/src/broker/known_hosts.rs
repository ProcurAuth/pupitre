// SPDX-License-Identifier: MIT OR Apache-2.0
//! The pinned host keys of `runner.known_hosts_file` (4.12, 4.22 connection rule 2).
//!
//! A host key MUST be a key of a line with the exact host name. The broker
//! ignores a pattern, a hashed name, a line `@cert-authority` and a line `@revoked`. A line with a
//! negated name of the host (`!<host>`) gives no key. A line whose key is not a key
//! of the types of 4.22, or whose type field is not the type of its key, gives no key.

use crate::signer::keys::PublicKey;

/// The largest file of pinned keys that the runner and the broker read.
pub const MAX_FILE_BYTES: u64 = 16 << 20;

/// The pinned keys of one name, in the SSH wire form, in the order of the file, each one time.
pub fn pinned_keys(text: &[u8], name: &str) -> Vec<Vec<u8>> {
    let mut out: Vec<Vec<u8>> = Vec::new();
    for line in text.split(|b| *b == b'\n') {
        let Ok(line) = std::str::from_utf8(line) else { continue };
        let line = line.trim_matches(|c| c == ' ' || c == '\t' || c == '\r');
        if line.is_empty() || line.starts_with('#') || line.starts_with('@') {
            continue;
        }
        let mut fields = line.split([' ', '\t']).filter(|f| !f.is_empty());
        let (Some(names), Some(kind), Some(key)) = (fields.next(), fields.next(), fields.next()) else { continue };
        let entries: Vec<&str> = names.split(',').collect();
        if !entries.contains(&name) || entries.iter().any(|e| e.strip_prefix('!') == Some(name)) {
            continue;
        }
        let Some(blob) = base64_decode(key.as_bytes()) else { continue };
        let Ok(parsed) = PublicKey::parse(&blob) else { continue };
        if parsed.key_type() != kind {
            continue;
        }
        if !out.contains(&blob) {
            out.push(blob);
        }
    }
    out
}

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Standard base64 with its padding (RFC 4648, 4).
pub fn base64_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(char::from(ALPHABET[((n >> (18 - 6 * i)) & 63) as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Decode standard base64 with its padding. The bits after the last byte must be zero.
pub fn base64_decode(text: &[u8]) -> Option<Vec<u8>> {
    if text.is_empty() || !text.len().is_multiple_of(4) {
        return None;
    }
    let pad = text.iter().rev().take_while(|b| **b == b'=').count();
    if pad > 2 || text[..text.len() - pad].contains(&b'=') {
        return None;
    }
    let value = |b: u8| ALPHABET.iter().position(|a| *a == b).map(|p| p as u32);
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    for chunk in text.chunks(4) {
        let mut acc = 0u32;
        let mut count = 0;
        for &b in chunk.iter().take_while(|b| **b != b'=') {
            acc = (acc << 6) | value(b)?;
            count += 1;
        }
        match count {
            4 => out.extend_from_slice(&[(acc >> 16) as u8, (acc >> 8) as u8, acc as u8]),
            3 if acc & 0b11 == 0 => out.extend_from_slice(&[(acc >> 10) as u8, (acc >> 2) as u8]),
            2 if acc & 0b1111 == 0 => out.push((acc >> 4) as u8),
            _ => return None,
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::signer::keys::tests::HostPair;

    fn line(names: &str, blob: &[u8]) -> String {
        format!("{names} ssh-ed25519 {} comment\n", base64_encode(blob))
    }

    #[test]
    fn only_the_exact_name_gives_a_key() {
        let a = HostPair::new().blob();
        let b = HostPair::new().blob();
        let c = HostPair::new().blob();
        let mut text = String::new();
        text.push_str("# a comment\n\n");
        text.push_str(&line("production.host-a", &a));
        text.push_str(&line("staging.host-a,production.host-b", &b));
        text.push_str(&line("*.host-a", &c));
        text.push_str(&line("production.host-?", &c));
        text.push_str(&line("|1|c2FsdA==|aGFzaA==", &c));
        text.push_str(&format!("@cert-authority production.host-a ssh-ed25519 {}\n", base64_encode(&c)));
        text.push_str(&format!("@revoked production.host-a ssh-ed25519 {}\n", base64_encode(&c)));
        text.push_str(&line("[production.host-a]:2222", &c));
        text.push_str(&line("production.host-a.example", &c));
        assert_eq!(pinned_keys(text.as_bytes(), "production.host-a"), vec![a.clone()]);
        assert_eq!(pinned_keys(text.as_bytes(), "production.host-b"), vec![b.clone()]);
        assert_eq!(pinned_keys(text.as_bytes(), "staging.host-a"), vec![b]);
        assert!(pinned_keys(text.as_bytes(), "production.host-c").is_empty());
    }

    #[test]
    fn a_negated_name_a_wrong_type_or_a_bad_key_gives_no_key() {
        let a = HostPair::new().blob();
        let text = format!(
            "production.host-a,!production.host-a ssh-ed25519 {k}\nproduction.host-a ssh-rsa {k}\nproduction.host-a ssh-ed25519 AAAA\n",
            k = base64_encode(&a)
        );
        assert!(pinned_keys(text.as_bytes(), "production.host-a").is_empty());
        // Two lines of one key give it one time; a CR LF line end is read.
        let twice = format!("{}{}", line("production.host-a", &a), line("production.host-a", &a).replace('\n', "\r\n"));
        assert_eq!(pinned_keys(twice.as_bytes(), "production.host-a"), vec![a]);
    }

    #[test]
    fn base64_reads_back() {
        for n in 0..20u8 {
            let bytes: Vec<u8> = (0..n).collect();
            if bytes.is_empty() {
                continue;
            }
            assert_eq!(base64_decode(base64_encode(&bytes).as_bytes()).unwrap(), bytes);
        }
        assert!(base64_decode(b"AB=C").is_none());
        assert!(base64_decode(b"QR==").is_none());
        assert!(base64_decode(b"abc").is_none());
    }
}
