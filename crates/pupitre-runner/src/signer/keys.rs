// SPDX-License-Identifier: MIT OR Apache-2.0
//! The public host keys of SSH that the broker and the signer use (4.13a), and the check of their
//! signatures.
//!
//! - Host keys: `ssh-ed25519` (RFC 8709), `ecdsa-sha2-nistp256` and `ecdsa-sha2-nistp384`
//!   (RFC 5656), and `ssh-rsa` keys of 2048 to 8192 bits with the signatures `rsa-sha2-256` and
//!   `rsa-sha2-512` (RFC 8332). A signature `ssh-rsa` (SHA-1) is refused.
//!
//! The cryptography is `ring` (8.9).

use std::fmt;

use ring::signature::{self, UnparsedPublicKey};

use super::wire::Reader;

/// A key or a signature that is not valid. The text names the cause and never a key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyError(pub &'static str);

impl fmt::Display for KeyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for KeyError {}

/// The curve of an ECDSA host key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyKind {
    /// `ecdsa-sha2-nistp256`
    EcdsaP256,
    /// `ecdsa-sha2-nistp384`
    EcdsaP384,
}

impl KeyKind {
    /// The name of the type of the public key in the SSH wire form (RFC 4253, 6.6).
    pub fn key_type(self) -> &'static str {
        match self {
            KeyKind::EcdsaP256 => "ecdsa-sha2-nistp256",
            KeyKind::EcdsaP384 => "ecdsa-sha2-nistp384",
        }
    }
}

/// The count of bits of a big-endian number.
fn bit_length(n: &[u8]) -> usize {
    let first = n.iter().position(|b| *b != 0).unwrap_or(n.len());
    let n = &n[first..];
    match n.first() {
        None => 0,
        Some(b) => (n.len() - 1) * 8 + (8 - b.leading_zeros() as usize),
    }
}

/// The smallest RSA host key, in bits.
const RSA_HOST_MIN_BITS: usize = 2048;
/// The largest RSA host key that `ring` verifies, in bits.
const RSA_HOST_MAX_BITS: usize = 8192;

/// A public key of a host, read from its SSH wire form.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PublicKey {
    /// `ssh-ed25519`
    Ed25519([u8; 32]),
    /// `ecdsa-sha2-nistp256` or `ecdsa-sha2-nistp384`, with the uncompressed point.
    Ecdsa {
        /// P-256 or P-384.
        kind: KeyKind,
        /// `04 || X || Y`
        point: Vec<u8>,
    },
    /// `ssh-rsa`
    Rsa {
        /// The modulus.
        n: Vec<u8>,
        /// The public exponent.
        e: Vec<u8>,
    },
}

impl PublicKey {
    /// Read a public key from its SSH wire form. Each byte must belong to the key.
    pub fn parse(blob: &[u8]) -> Result<PublicKey, KeyError> {
        let bad = KeyError(
            "expected a public key of the types ssh-ed25519, ecdsa-sha2-nistp256, ecdsa-sha2-nistp384 or ssh-rsa",
        );
        let mut r = Reader::new(blob);
        let name = r.string().map_err(|_| bad.clone())?;
        let key = match name {
            b"ssh-ed25519" => {
                let k: [u8; 32] = r.string().ok().and_then(|k| k.try_into().ok()).ok_or(bad.clone())?;
                PublicKey::Ed25519(k)
            }
            b"ecdsa-sha2-nistp256" | b"ecdsa-sha2-nistp384" => {
                let (kind, curve, len) = if name == b"ecdsa-sha2-nistp256" {
                    (KeyKind::EcdsaP256, &b"nistp256"[..], 65)
                } else {
                    (KeyKind::EcdsaP384, &b"nistp384"[..], 97)
                };
                if r.string().map_err(|_| bad.clone())? != curve {
                    return Err(bad);
                }
                let point = r.string().map_err(|_| bad.clone())?;
                if point.len() != len || point[0] != 4 {
                    return Err(bad);
                }
                PublicKey::Ecdsa { kind, point: point.to_vec() }
            }
            b"ssh-rsa" => {
                let e = r.mpint_positive().map_err(|_| bad.clone())?;
                let n = r.mpint_positive().map_err(|_| bad.clone())?;
                let bits = bit_length(n);
                if !(RSA_HOST_MIN_BITS..=RSA_HOST_MAX_BITS).contains(&bits) {
                    return Err(KeyError("expected an RSA host key of 2048 to 8192 bits"));
                }
                PublicKey::Rsa { n: n.to_vec(), e: e.to_vec() }
            }
            _ => return Err(bad),
        };
        r.finish().map_err(|_| KeyError("expected no byte after the public key"))?;
        Ok(key)
    }

    /// The name of the type of the key.
    pub fn key_type(&self) -> &'static str {
        match self {
            PublicKey::Ed25519(_) => "ssh-ed25519",
            PublicKey::Ecdsa { kind, .. } => kind.key_type(),
            PublicKey::Rsa { .. } => "ssh-rsa",
        }
    }

    /// The signature algorithms of host keys of this type, in the order of preference.
    pub fn algorithms(&self) -> &'static [&'static str] {
        match self {
            PublicKey::Ed25519(_) => &["ssh-ed25519"],
            PublicKey::Ecdsa { kind: KeyKind::EcdsaP384, .. } => &["ecdsa-sha2-nistp384"],
            PublicKey::Ecdsa { .. } => &["ecdsa-sha2-nistp256"],
            PublicKey::Rsa { .. } => &["rsa-sha2-512", "rsa-sha2-256"],
        }
    }

    /// Verify a signature blob (`string` algorithm, `string` signature) over data. The algorithm
    /// must be an algorithm of the type of the key; `ssh-rsa` (SHA-1) is refused.
    pub fn verify(&self, signature_blob: &[u8], data: &[u8]) -> Result<(), KeyError> {
        let bad = KeyError("expected a valid signature of the host key");
        let mut r = Reader::new(signature_blob);
        let algorithm = r.text().map_err(|_| bad.clone())?;
        let sig = r.string().map_err(|_| bad.clone())?;
        r.finish().map_err(|_| bad.clone())?;
        if !self.algorithms().contains(&algorithm) {
            return Err(KeyError(
                "expected a signature algorithm of the type of the host key, and never ssh-rsa with SHA-1",
            ));
        }
        let ok = match self {
            PublicKey::Ed25519(k) => UnparsedPublicKey::new(&signature::ED25519, k).verify(data, sig).is_ok(),
            PublicKey::Ecdsa { kind, point } => {
                let (alg, len) = match kind {
                    KeyKind::EcdsaP384 => (&signature::ECDSA_P384_SHA384_FIXED, 48),
                    _ => (&signature::ECDSA_P256_SHA256_FIXED, 32),
                };
                let fixed = ecdsa_fixed(sig, len).ok_or(bad.clone())?;
                UnparsedPublicKey::new(alg, point).verify(data, &fixed).is_ok()
            }
            PublicKey::Rsa { n, e } => {
                let alg = if algorithm == "rsa-sha2-512" {
                    &signature::RSA_PKCS1_2048_8192_SHA512
                } else {
                    &signature::RSA_PKCS1_2048_8192_SHA256
                };
                // OpenSSH accepts a signature shorter than the modulus, with the zeros removed.
                let len = n.len();
                if sig.len() > len {
                    return Err(bad);
                }
                let mut padded = vec![0u8; len - sig.len()];
                padded.extend_from_slice(sig);
                signature::RsaPublicKeyComponents { n: n.as_slice(), e: e.as_slice() }
                    .verify(alg, data, &padded)
                    .is_ok()
            }
        };
        if ok { Ok(()) } else { Err(bad) }
    }
}

/// An ECDSA signature of SSH (`mpint r`, `mpint s`, RFC 5656 3.1.2) in the fixed form `r || s`.
fn ecdsa_fixed(sig: &[u8], len: usize) -> Option<Vec<u8>> {
    let mut r = Reader::new(sig);
    let a = r.mpint_positive().ok()?;
    let b = r.mpint_positive().ok()?;
    r.finish().ok()?;
    if a.len() > len || b.len() > len {
        return None;
    }
    let mut out = vec![0u8; 2 * len];
    out[len - a.len()..len].copy_from_slice(a);
    out[2 * len - b.len()..].copy_from_slice(b);
    Some(out)
}

#[cfg(test)]
pub(crate) mod tests;
