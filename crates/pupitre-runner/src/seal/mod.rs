// SPDX-License-Identifier: MIT OR Apache-2.0
//! The seal of the vault password of a run (4.9, 11.11): the X25519 key pair of the runner node,
//! the AAD that both sides make from the run, and the opening of a sealed blob.
//!
//! The page seals the password to the seal public key. It makes an ephemeral X25519 pair, derives
//! the key with HKDF-SHA256 (salt `epk || seal public key`, info [`HKDF_INFO`]) and encrypts with
//! AES-256-GCM. The AAD is the SHA-256 of the canonical form of the run request members (2.9).
//! The runner node makes the same AAD from the run record, never from the store (4.9).

use std::collections::HashSet;

use curve25519_dalek::montgomery::MontgomeryPoint;
use pupitre_core::json::{self, Json};
use pupitre_core::run::RunRecord;
use pupitre_store::types::SealKey;
use ring::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use ring::hkdf::{HKDF_SHA256, Salt};
use ring::rand::{SecureRandom, SystemRandom};
use sha2::{Digest, Sha256};
use zeroize::{Zeroize, Zeroizing};

use crate::vault::VaultPassword;

#[cfg(test)]
mod tests;

/// The public key of an X25519 private key (RFC 7748): the clamped private key times the base point.
pub(crate) fn x25519_public(secret: &[u8; 32]) -> [u8; 32] {
    MontgomeryPoint::mul_base_clamped(*secret).to_bytes()
}

/// The X25519 shared secret of a private key and a public key (RFC 7748). `None` for the all-zero
/// value, which a point of small order gives (RFC 7748 section 6.1, 4.9).
pub(crate) fn x25519_shared(secret: &[u8; 32], point: &[u8; 32]) -> Option<[u8; 32]> {
    let shared = MontgomeryPoint(*point).mul_clamped(*secret).to_bytes();
    shared.iter().any(|b| *b != 0).then_some(shared)
}

/// The `info` of the HKDF step of 11.11.
pub const HKDF_INFO: &[u8] = b"pupitre-seal-v1";

/// The shortest vault password (4.9, 11.11).
pub const MIN_SECRET_BYTES: usize = 8;

/// The most bytes of `ciphertext`: the password, then the tag of 16 bytes (5.21).
pub const MAX_CIPHERTEXT_BYTES: usize = 8148;

/// The size of the tag of AES-256-GCM.
const TAG_BYTES: usize = 16;

/// The most `epk` values that one seal key remembers (4.9). At this count, the key opens no
/// other blob and the run ends `sealed_unreadable`. A new seal key (4.7) starts a new list.
pub const MAX_OPENED_EPKS: usize = 1 << 20;

/// A sealed blob as the run request carries it (5.21): `{key_id, epk, nonce, ciphertext}`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sealed {
    /// The id of the seal key that the page used.
    pub key_id: String,
    /// The ephemeral X25519 public key of the page.
    pub epk: [u8; 32],
    /// The nonce of AES-256-GCM, 12 bytes.
    pub nonce: [u8; 12],
    /// The ciphertext and the tag.
    pub ciphertext: Vec<u8>,
}

/// Why a blob is not opened (4.9). Each value gives one end reason of 4.28.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SealError {
    /// Another seal key id, an AAD that does not match, a blob opened before, or a bad blob:
    /// `sealed_unreadable`.
    Unreadable,
    /// The password has fewer than 8 bytes: `secret_too_short`.
    TooShort,
}

/// The seal key of a runner node: the key pair, in memory only (4.7).
pub struct SealKeyPair {
    secret: [u8; 32],
    public: [u8; 32],
    key_id: String,
    /// The `epk` of each blob that this key opened (4.9).
    opened: HashSet<[u8; 32]>,
}

impl std::fmt::Debug for SealKeyPair {
    /// The private key never appears in a log or in a panic message.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SealKeyPair").field("key_id", &self.key_id).finish_non_exhaustive()
    }
}

impl Drop for SealKeyPair {
    /// Overwrite the private key (7.13 item 17).
    fn drop(&mut self) {
        self.secret.zeroize();
    }
}

/// The key id of 4.7: the SHA-256 of the seal public key, as 64 lower-case hexadecimal characters.
fn key_id_of(public: &[u8; 32]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut id = String::with_capacity(64);
    for byte in Sha256::digest(public) {
        id.push(char::from(HEX[usize::from(byte >> 4)]));
        id.push(char::from(HEX[usize::from(byte & 15)]));
    }
    id
}

impl SealKeyPair {
    /// Make a new key pair and its id (4.7).
    ///
    /// The random source of the system must work. If it fails, the process cannot make a key:
    /// the function stops with a panic, as the node cannot run without a seal key.
    pub fn generate() -> SealKeyPair {
        let mut secret = [0u8; 32];
        // A failed system generator leaves no safe choice: the runner node cannot serve a key.
        SystemRandom::new().fill(&mut secret).expect("the system random source gives 32 bytes");
        let pair = SealKeyPair::from_secret(secret, None);
        // The array is `Copy`: the local copy is overwritten too.
        secret.zeroize();
        pair
    }

    /// A key pair from a private key. `key_id` is the id of 4.7 when it is `None`.
    fn from_secret(secret: [u8; 32], key_id: Option<String>) -> SealKeyPair {
        let public = x25519_public(&secret);
        let key_id = key_id.unwrap_or_else(|| key_id_of(&public));
        SealKeyPair { secret, public, key_id, opened: HashSet::new() }
    }

    /// A key pair from a private key and a label for the id. The seal vectors (11.16) use a
    /// label for `key_id`, which is not the form of 4.7.
    #[cfg(test)]
    pub(crate) fn for_test(secret: [u8; 32], key_id: &str) -> SealKeyPair {
        SealKeyPair::from_secret(secret, Some(key_id.to_string()))
    }

    /// The public part, as the lease row and `GET /api/seal-key` give it (2.21, 5.24).
    pub fn public(&self) -> SealKey {
        SealKey { key_id: self.key_id.clone(), public_key: self.public }
    }

    /// Open a blob (4.9): check the key id and the `epk`, make the AAD from the record, decrypt,
    /// and remember the `epk` for the life of the key. The password has 8 bytes or more.
    pub fn open(&mut self, sealed: &Sealed, record: &RunRecord) -> Result<VaultPassword, SealError> {
        // Step 1 of 4.9: a blob for another seal key never opens.
        if sealed.key_id != self.key_id {
            return Err(SealError::Unreadable);
        }
        // Step 3 of 4.9: a known `epk` ends the run. The list has a bound, and it fails closed.
        if self.opened.contains(&sealed.epk) || self.opened.len() >= MAX_OPENED_EPKS {
            return Err(SealError::Unreadable);
        }
        let size = sealed.ciphertext.len();
        if !(TAG_BYTES..=MAX_CIPHERTEXT_BYTES).contains(&size) {
            return Err(SealError::Unreadable);
        }
        // Step 2 of 4.9: the key of 11.11 and the decryption with the AAD of the record.
        // The shared secret and the plain text are overwritten when they go out of scope (7.13 item 17).
        let shared = Zeroizing::new(x25519_shared(&self.secret, &sealed.epk).ok_or(SealError::Unreadable)?);
        let key = derive_key(&shared, &sealed.epk, &self.public)?;
        let aad = aad(record, &self.key_id);
        let mut buffer = Zeroizing::new(sealed.ciphertext.clone());
        let nonce = Nonce::try_assume_unique_for_key(&sealed.nonce).map_err(|_| SealError::Unreadable)?;
        let plain = key.open_in_place(nonce, Aad::from(aad), &mut buffer).map_err(|_| SealError::Unreadable)?;
        let password = VaultPassword::from(plain.to_vec());
        // The blob opened: the `epk` is now used for the life of this key.
        self.opened.insert(sealed.epk);
        if password.as_bytes().len() < MIN_SECRET_BYTES {
            return Err(SealError::TooShort);
        }
        Ok(password)
    }
}

/// The key of AES-256-GCM: HKDF-SHA256 with the salt `epk || seal public key` and the info of
/// 11.11, 32 bytes.
fn derive_key(shared: &[u8; 32], epk: &[u8; 32], public: &[u8; 32]) -> Result<LessSafeKey, SealError> {
    let mut salt = [0u8; 64];
    salt[..32].copy_from_slice(epk);
    salt[32..].copy_from_slice(public);
    // The HKDF key is overwritten when the function returns. The key of `ring` keeps its own copy.
    let mut key = Zeroizing::new([0u8; 32]);
    Salt::new(HKDF_SHA256, &salt)
        .extract(shared)
        .expand(&[HKDF_INFO], Hkdf32)
        .and_then(|okm| okm.fill(&mut *key))
        .map_err(|_| SealError::Unreadable)?;
    let unbound = UnboundKey::new(&AES_256_GCM, &*key).map_err(|_| SealError::Unreadable)?;
    Ok(LessSafeKey::new(unbound))
}

/// The length of the HKDF output of 11.11.
struct Hkdf32;

impl ring::hkdf::KeyType for Hkdf32 {
    fn len(&self) -> usize {
        32
    }
}

/// The AAD of 11.11: the SHA-256 of the canonical form of the object with the members
/// `channel_hash`, `hosts`, `inventory`, `key`, `mode`, `playbook`, `seal_key_id` and `vars`.
///
/// The values come from the run record. `key` holds `type`, `public_key` and `place` only: the
/// fingerprint is not a member. A member that the record does not have stays absent.
pub fn aad(record: &RunRecord, seal_key_id: &str) -> [u8; 32] {
    let mut members: Vec<(&str, Json)> = vec![
        ("hosts", Json::Arr(record.hosts.iter().map(|h| Json::str(h.as_str())).collect())),
        ("inventory", Json::str(record.inventory.as_str())),
        ("mode", Json::str(record.mode.name())),
        ("playbook", Json::str(record.playbook.as_str())),
        ("seal_key_id", Json::str(seal_key_id)),
        (
            "vars",
            Json::Arr(
                record
                    .vars
                    .iter()
                    .map(|v| Json::object([("name", Json::str(&v.name)), ("value", v.value.clone())]))
                    .collect(),
            ),
        ),
    ];
    if let Some(hash) = &record.channel_hash {
        members.push(("channel_hash", Json::str(hash)));
    }
    if let Some(key) = &record.key {
        members.push((
            "key",
            Json::object([
                ("place", Json::str(key.place.name())),
                ("public_key", Json::str(&key.public_key)),
                ("type", Json::str(key.key_type.name())),
            ]),
        ));
    }
    let canonical = json::to_canonical(&Json::object(members));
    Sha256::digest(&canonical).into()
}
