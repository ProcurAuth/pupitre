// SPDX-License-Identifier: MIT OR Apache-2.0
//! The page side of the seal for the tests (11.11): an ephemeral X25519 pair from `ring`, HKDF-SHA256, and
//! AES-256-GCM. It uses `ring` for the key agreement, so it is independent from the code of the runner node.

#![allow(dead_code, clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use pupitre_core::json::Json;
use pupitre_core::run::{KeyType, Place, RecordKey, RunRecord, RunVarValue};
use pupitre_runner::seal::{self, Sealed};
use pupitre_store::conformance::harness::run_record_in;
use pupitre_store::types::{SealKey, SealedInput};
use ring::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use ring::agreement::{EphemeralPrivateKey, UnparsedPublicKey, X25519, agree_ephemeral};
use ring::hkdf::{HKDF_SHA256, KeyType as HkdfKeyType, Salt};
use ring::rand::{SecureRandom, SystemRandom};

struct Len32;

impl HkdfKeyType for Len32 {
    fn len(&self) -> usize {
        32
    }
}

/// A run record with the members that the AAD reads: two hosts, one variable, a key and a channel hash.
pub fn record(n: u64) -> RunRecord {
    let mut record = run_record_in(n, "production", &["web-01", "db-01"]);
    record.vars = vec![RunVarValue { name: "app_port".to_string(), value: Json::Int(8080) }];
    record.channel_hash = Some("ab".repeat(32));
    record.key = Some(RecordKey {
        key_type: KeyType::Ed25519,
        public_key: "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIAABAgMEBQYHCAkKCwwNDg8QERITFBUWFxgZGhscHR4f".to_string(),
        fingerprint: "SHA256:test".to_string(),
        place: Place::Page,
    });
    record.vault = true;
    record
}

/// Seal `password` as the page does, to `public`, for the run `record`.
pub fn page_seal(public: &SealKey, record: &RunRecord, password: &[u8]) -> Sealed {
    let rng = SystemRandom::new();
    let esk = EphemeralPrivateKey::generate(&X25519, &rng).unwrap();
    let epk: [u8; 32] = esk.compute_public_key().unwrap().as_ref().try_into().unwrap();
    let shared = agree_ephemeral(esk, &UnparsedPublicKey::new(&X25519, public.public_key), |s| s.to_vec()).unwrap();
    let mut salt = [0u8; 64];
    salt[..32].copy_from_slice(&epk);
    salt[32..].copy_from_slice(&public.public_key);
    let mut key = [0u8; 32];
    Salt::new(HKDF_SHA256, &salt).extract(&shared).expand(&[seal::HKDF_INFO], Len32).unwrap().fill(&mut key).unwrap();
    let key = LessSafeKey::new(UnboundKey::new(&AES_256_GCM, &key).unwrap());
    let mut nonce = [0u8; 12];
    rng.fill(&mut nonce).unwrap();
    let mut buffer = password.to_vec();
    let aad = seal::aad(record, &public.key_id);
    key.seal_in_place_append_tag(Nonce::assume_unique_for_key(nonce), Aad::from(aad), &mut buffer).unwrap();
    Sealed { key_id: public.key_id.clone(), epk, nonce, ciphertext: buffer }
}

/// The stored blob of 2.25: `epk (32) || nonce (12) || ciphertext`, with the key id in its own column.
pub fn pack(sealed: &Sealed) -> SealedInput {
    let mut bytes = Vec::with_capacity(44 + sealed.ciphertext.len());
    bytes.extend_from_slice(&sealed.epk);
    bytes.extend_from_slice(&sealed.nonce);
    bytes.extend_from_slice(&sealed.ciphertext);
    SealedInput { key_id: sealed.key_id.clone(), sealed: bytes }
}
