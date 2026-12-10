// SPDX-License-Identifier: MIT OR Apache-2.0
//! The tests of the seal that need the test constructor of a key pair: the vectors of 11.16
//! (`tests/vectors/seal/vectors.json`, a key id that is a label), X25519 against RFC 7748 and
//! against `ring`, and the form of the AAD (11.11).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use pupitre_core::folder::model::RelPath;
use pupitre_core::json::{self, Json, ReadLimits};
use pupitre_core::run::{KeyType, Place, RecordKey, RunMode, RunRecord, RunVarValue};
use pupitre_store::conformance::harness::run_record_in;
use ring::agreement::{self, UnparsedPublicKey, X25519};
use ring::rand::SystemRandom;
use sha2::{Digest, Sha256};

use super::{SealError, SealKeyPair, Sealed, aad, key_id_of, x25519_public, x25519_shared};

const VECTORS: &str = include_str!("../../../../tests/vectors/seal/vectors.json");

fn hex(text: &str) -> Vec<u8> {
    (0..text.len() / 2).map(|i| u8::from_str_radix(&text[2 * i..2 * i + 2], 16).unwrap()).collect()
}

fn hex32(text: &str) -> [u8; 32] {
    hex(text).try_into().unwrap()
}

/// Standard base64 with padding (RFC 4648). The page decoder of the vectors is strict, so is this one.
fn base64_decode(text: &str) -> Vec<u8> {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    assert_eq!(text.len() % 4, 0, "{text}");
    let mut out = Vec::new();
    for chunk in text.as_bytes().chunks(4) {
        let pad = chunk.iter().filter(|b| **b == b'=').count();
        let mut n = 0u32;
        for b in chunk {
            let v = if *b == b'=' { 0 } else { ALPHABET.iter().position(|a| a == b).expect("a base64 character") };
            n = (n << 6) | u32::try_from(v).unwrap();
        }
        let bytes = n.to_be_bytes();
        out.extend_from_slice(&bytes[1..4 - pad]);
    }
    out
}

fn vectors() -> Json {
    json::parse(VECTORS.as_bytes(), ReadLimits::bytes(1 << 20)).expect("the vector file is valid JSON")
}

fn field<'a>(value: &'a Json, name: &str) -> &'a Json {
    value.as_object().and_then(|o| o.get(name)).unwrap_or_else(|| panic!("the member {name}"))
}

fn text<'a>(value: &'a Json, name: &str) -> &'a str {
    field(value, name).as_str().unwrap_or_else(|| panic!("the text {name}"))
}

/// The run record of the members of one vector row.
fn record_of(run: &Json) -> RunRecord {
    let o = run.as_object().unwrap();
    let hosts: Vec<&str> = field(run, "hosts").as_array().unwrap().iter().map(|h| h.as_str().unwrap()).collect();
    let mut record = run_record_in(1, text(run, "inventory"), &hosts);
    record.mode = RunMode::from_name(text(run, "mode")).expect("a mode");
    record.playbook = RelPath::parse(text(run, "playbook"), 12).expect("a playbook path");
    record.vars = field(run, "vars")
        .as_array()
        .unwrap()
        .iter()
        .map(|v| RunVarValue { name: text(v, "name").to_string(), value: field(v, "value").clone() })
        .collect();
    record.channel_hash = o.get("channel_hash").map(|c| c.as_str().unwrap().to_string());
    record.key = o.get("key").map(|k| RecordKey {
        key_type: KeyType::from_name(text(k, "type")).expect("a key type"),
        public_key: text(k, "public_key").to_string(),
        // The fingerprint is a member of the record, not of the AAD.
        fingerprint: "SHA256:not-in-the-aad".to_string(),
        place: Place::from_name(text(k, "place")).expect("a place"),
    });
    record
}

fn sealed_of(row: &Json) -> Sealed {
    let s = field(row, "sealed");
    Sealed {
        key_id: text(s, "key_id").to_string(),
        epk: base64_decode(text(s, "epk")).try_into().unwrap(),
        nonce: base64_decode(text(s, "nonce")).try_into().unwrap(),
        ciphertext: base64_decode(text(s, "ciphertext")),
    }
}

fn test_key(seal_key_id: &str) -> SealKeyPair {
    let v = vectors();
    let secret = hex32(text(field(&v, "test_only"), "private_key_hex"));
    SealKeyPair::for_test(secret, seal_key_id)
}

fn rows(name: &str) -> Vec<Json> {
    field(&vectors(), name).as_array().unwrap().to_vec()
}

// ---------------------------------------------------------------------------------------------
// X25519.

/// The base point: the u-coordinate 9 (RFC 7748 section 4.1).
const BASE_POINT: [u8; 32] = {
    let mut p = [0u8; 32];
    p[0] = 9;
    p
};

#[test]
fn p11_11_x25519_gives_the_vectors_of_rfc_7748_section_5_2() {
    let one = x25519_shared(
        &hex32("a546e36bf0527c9d3b16154b82465edd62144c0ac1fc5a18506a2244ba449ac4"),
        &hex32("e6db6867583030db3594c1a424b15f7c726624ec26b3353b10a903a6d0ab1c4c"),
    );
    assert_eq!(one, Some(hex32("c3da55379de9c6908e94ea4df28d084f32eccf03491c71f754b4075577a28552")));
    let two = x25519_shared(
        &hex32("4b66e9d4d1b4673c5ad22691957d6af5c11b6421e0ea01d42ca4169e7918ba0d"),
        &hex32("e5210f12786811d3f4b7959d0538ae2c31dbe7106fc03c3efc4cd549c715a493"),
    );
    assert_eq!(two, Some(hex32("95cbde9476e8907d7aade45cb4b873f88b595a68799fa152e6f8f7647aac7957")));
}

#[test]
fn p11_11_x25519_gives_the_iterated_vector_of_rfc_7748_section_5_2() {
    // One iteration with k = u = 9, then 1,000 iterations.
    let mut k = BASE_POINT;
    let mut u = BASE_POINT;
    for round in 1..=1000 {
        let next = x25519_shared(&k, &u).expect("a non-zero product");
        u = k;
        k = next;
        if round == 1 {
            assert_eq!(k, hex32("422c8e7a6227d7bca1350b3e2bb7279f7897b87bb6854b783c60e80311ae3079"));
        }
    }
    assert_eq!(k, hex32("684cf59ba83309552800ef566f2f4d3c1c3887c49360e3875f2eb94d99532c51"));
}

#[test]
fn p11_11_x25519_gives_the_diffie_hellman_of_rfc_7748_section_6_1() {
    let alice = hex32("77076d0a7318a57d3c16c17251b26645df4c2f87ebc0992ab177fba51db92c2a");
    let bob = hex32("5dab087e624a8a4b79e17f8b83800ee66f3bb1292618b6fd1c2f8b27ff88e0eb");
    let alice_public = x25519_public(&alice);
    let bob_public = x25519_public(&bob);
    assert_eq!(alice_public, hex32("8520f0098930a754748b7ddcb43ef75a0dbf3a0d26381af4eba4a98eaa9b4e6a"));
    assert_eq!(bob_public, hex32("de9edb7d7b7dc1b4d35b61c2ece435373f8343c85b78674dadfc7e146f882b4f"));
    let shared = hex32("4a5d9d5ba4ce2de1728e3bf480350f25e07e21c947d19e3376f09b3c1e161742");
    assert_eq!(x25519_shared(&alice, &bob_public), Some(shared));
    assert_eq!(x25519_shared(&bob, &alice_public), Some(shared));
}

#[test]
fn p11_11_x25519_refuses_a_point_of_small_order() {
    let secret = hex32("77076d0a7318a57d3c16c17251b26645df4c2f87ebc0992ab177fba51db92c2a");
    // The point 0 and the point 1 have a small order and give the all-zero value.
    assert_eq!(x25519_shared(&secret, &[0; 32]), None);
    let mut one = [0u8; 32];
    one[0] = 1;
    assert_eq!(x25519_shared(&secret, &one), None);
}

#[test]
fn p11_11_x25519_agrees_with_ring_for_random_keys() {
    let rng = SystemRandom::new();
    for _ in 0..8 {
        let mine = SealKeyPair::generate();
        let theirs = agreement::EphemeralPrivateKey::generate(&X25519, &rng).unwrap();
        let their_public = theirs.compute_public_key().unwrap();
        let from_ring = agreement::agree_ephemeral(theirs, &UnparsedPublicKey::new(&X25519, mine.public), |s| {
            <[u8; 32]>::try_from(s).unwrap()
        })
        .unwrap();
        let their_bytes: [u8; 32] = their_public.as_ref().try_into().unwrap();
        assert_eq!(x25519_shared(&mine.secret, &their_bytes), Some(from_ring));
    }
}

// ---------------------------------------------------------------------------------------------
// The key id and the AAD.

#[test]
fn p4_7_the_key_id_is_the_sha256_of_the_public_key_in_lower_case_hex() {
    let pair = SealKeyPair::generate();
    let public = pair.public();
    assert_eq!(public.key_id.len(), 64);
    assert!(public.key_id.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)));
    assert_eq!(public.key_id, key_id_of(&public.public_key));
    let expected: String = Sha256::digest(public.public_key).iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(public.key_id, expected);
    assert_eq!(public.public_key, x25519_public(&pair.secret));
    // Two keys differ.
    assert_ne!(pair.public(), SealKeyPair::generate().public());
}

#[test]
fn p4_7_the_debug_form_of_a_key_pair_shows_no_private_key() {
    let pair = SealKeyPair::for_test([0x42; 32], "label");
    let shown = format!("{pair:?}");
    assert!(shown.contains("label"));
    assert!(!shown.contains("42, 42") && !shown.contains("secret"), "{shown}");
}

#[test]
fn p11_11_the_aad_of_each_vector_row_is_the_sha256_of_its_canonical_form() {
    let valid = rows("valid");
    assert_eq!(valid.len(), 3);
    for row in valid {
        let record = record_of(field(&row, "run"));
        let canonical = text(&row, "aad_canonical");
        assert_eq!(hex(text(&row, "aad_sha256_hex")), Sha256::digest(canonical.as_bytes()).to_vec());
        assert_eq!(aad(&record, text(&row, "seal_key_id")).to_vec(), hex(text(&row, "aad_sha256_hex")), "{row:?}");
    }
}

#[test]
fn p11_11_an_absent_member_stays_absent_and_members_outside_the_aad_do_not_count() {
    let mut record = run_record_in(1, "production", &["web-01"]);
    let bare = aad(&record, "id");
    record.channel_hash = Some("ab".repeat(32));
    assert_ne!(aad(&record, "id"), bare, "the channel hash is a member");
    record.channel_hash = None;
    assert_eq!(aad(&record, "id"), bare);
    // The AAD does not depend on members that the page does not seal: the id of the run, the volume.
    let mut other = run_record_in(9, "production", &["web-01"]);
    other.command = "another command".to_string();
    assert_eq!(aad(&other, "id"), bare);
}

#[test]
fn p11_11_the_aad_of_the_key_member_takes_type_public_key_and_place_but_not_the_fingerprint() {
    let key = |fingerprint: &str, place: Place| {
        let mut record = run_record_in(1, "production", &["web-01"]);
        record.key = Some(RecordKey {
            key_type: KeyType::Ed25519,
            public_key: "ssh-ed25519 AAAA".to_string(),
            fingerprint: fingerprint.to_string(),
            place,
        });
        aad(&record, "id")
    };
    assert_eq!(key("SHA256:one", Place::Page), key("SHA256:two", Place::Page));
    assert_ne!(key("SHA256:one", Place::Page), key("SHA256:one", Place::Server));
}

#[test]
fn p11_11_the_aad_changes_with_the_seal_key_id() {
    let record = run_record_in(1, "production", &["web-01"]);
    assert_ne!(aad(&record, "a"), aad(&record, "b"));
}

// ---------------------------------------------------------------------------------------------
// The vectors of 11.16.

#[test]
fn p11_16_each_valid_vector_row_opens_to_its_password() {
    for row in rows("valid") {
        let mut pair = test_key(text(&row, "seal_key_id"));
        let record = record_of(field(&row, "run"));
        let opened = pair.open(&sealed_of(&row), &record);
        assert_eq!(
            opened,
            Ok(crate::vault::VaultPassword::from(text(&row, "password").as_bytes().to_vec())),
            "{}",
            text(&row, "name")
        );
    }
}

#[test]
fn p11_16_each_negative_vector_row_gives_unreadable() {
    let negative = rows("negative");
    assert_eq!(negative.len(), 8);
    for row in negative {
        let mut pair = test_key(text(&row, "seal_key_id"));
        let record = record_of(field(&row, "run"));
        let opened = pair.open(&sealed_of(&row), &record);
        assert_eq!(opened, Err(SealError::Unreadable), "{}", text(&row, "name"));
    }
}

#[test]
fn p11_16_a_negative_row_with_the_matching_key_id_fails_on_the_aad_not_on_the_key_id() {
    // The rows of the file use the key id of the sealed member for each row except one. The AAD
    // then decides, so the check below proves that the AAD binds the run.
    let negative = rows("negative");
    let with_same_id: Vec<&Json> =
        negative.iter().filter(|r| text(r, "seal_key_id") == text(field(r, "sealed"), "key_id")).collect();
    assert_eq!(with_same_id.len(), negative.len() - 1);
    for row in with_same_id {
        let mut pair = test_key(text(row, "seal_key_id"));
        assert_eq!(pair.open(&sealed_of(row), &record_of(field(row, "run"))), Err(SealError::Unreadable));
    }
}

#[test]
fn p11_11_the_aad_binds_the_seal_key_id() {
    // The first valid row, opened by a key with another id and a sealed member that names it.
    let row = rows("valid").remove(0);
    let mut sealed = sealed_of(&row);
    sealed.key_id = "b3RoZXItc2VhbC1rZXk=".to_string();
    let mut pair = test_key("b3RoZXItc2VhbC1rZXk=");
    assert_eq!(pair.open(&sealed, &record_of(field(&row, "run"))), Err(SealError::Unreadable));
    // The same key with the right id opens it.
    let mut pair = test_key(text(&row, "seal_key_id"));
    assert!(pair.open(&sealed_of(&row), &record_of(field(&row, "run"))).is_ok());
}

#[test]
fn p11_16_each_canonical_row_equals_the_canonical_writer() {
    let canonical = rows("canonical");
    assert!(!canonical.is_empty());
    for row in canonical {
        let written = json::to_canonical(field(&row, "value"));
        assert_eq!(String::from_utf8(written).unwrap(), text(&row, "text"), "{}", text(&row, "name"));
    }
}

#[test]
fn p4_9_a_vector_blob_opens_one_time_only() {
    let row = rows("valid").remove(0);
    let mut pair = test_key(text(&row, "seal_key_id"));
    let record = record_of(field(&row, "run"));
    assert!(pair.open(&sealed_of(&row), &record).is_ok());
    assert_eq!(pair.open(&sealed_of(&row), &record), Err(SealError::Unreadable));
}

#[test]
fn p4_9_an_epk_of_small_order_gives_unreadable_and_is_not_remembered() {
    // The `epk` 0 gives the all-zero shared secret, which opens no blob (8.9).
    let row = rows("valid").remove(0);
    let mut pair = test_key(text(&row, "seal_key_id"));
    let mut sealed = sealed_of(&row);
    sealed.epk = [0; 32];
    assert_eq!(pair.open(&sealed, &record_of(field(&row, "run"))), Err(SealError::Unreadable));
    assert!(pair.open(&sealed_of(&row), &record_of(field(&row, "run"))).is_ok());
}

#[test]
fn p4_9_a_blob_that_fails_does_not_burn_its_epk() {
    // A wrong AAD does not remember the `epk`: the run with the right members still opens.
    let row = rows("valid").remove(0);
    let mut pair = test_key(text(&row, "seal_key_id"));
    let mut wrong = record_of(field(&row, "run"));
    wrong.inventory = pupitre_core::folder::model::InventoryName::parse("staging").unwrap();
    assert_eq!(pair.open(&sealed_of(&row), &wrong), Err(SealError::Unreadable));
    assert!(pair.open(&sealed_of(&row), &record_of(field(&row, "run"))).is_ok());
}
