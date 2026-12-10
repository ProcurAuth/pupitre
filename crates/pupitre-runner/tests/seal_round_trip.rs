// SPDX-License-Identifier: MIT OR Apache-2.0
//! The seal from the page to the runner node (4.9, 11.11, 8.12 row Sealed inputs): the round trip, a wrong AAD, a wrong
//! key id, a swapped blob, a blob that a run opens a second time, a password that is too short, and the bounds of a
//! blob. The page side is `ring`. The vectors of 11.16 run in the unit tests of the module `seal`.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod seal_support;

use pupitre_core::folder::model::{HostName, InventoryName, RelPath};
use pupitre_core::json::Json;
use pupitre_core::run::{KeyType, Place, RunMode, RunRecord, RunVarValue};
use pupitre_runner::seal::{MAX_CIPHERTEXT_BYTES, MIN_SECRET_BYTES, SealError, SealKeyPair};
use pupitre_runner::vault::VaultPassword;
use seal_support::{page_seal, record};

const PASSWORD: &[u8] = b"correct horse battery staple";

/// A change of one member of a run record.
type Change = Box<dyn Fn(&mut RunRecord)>;

/// 8.12: the page seals, the runner node opens the same password.
#[test]
fn p8_12_the_seal_round_trip_gives_the_password() {
    let mut key = SealKeyPair::generate();
    let run = record(1);
    let sealed = page_seal(&key.public(), &run, PASSWORD);
    assert_eq!(sealed.ciphertext.len(), PASSWORD.len() + 16, "the tag is at the end");
    assert_eq!(key.open(&sealed, &run), Ok(VaultPassword::from(PASSWORD.to_vec())));
}

/// 8.12: a password with non-ASCII characters keeps its UTF-8 bytes.
#[test]
fn p8_12_the_seal_round_trip_keeps_utf8_bytes() {
    let mut key = SealKeyPair::generate();
    let run = record(1);
    let password = "pässwörd ✓ 12345".as_bytes();
    assert_eq!(key.open(&page_seal(&key.public(), &run, password), &run), Ok(VaultPassword::from(password.to_vec())));
}

/// 8.12, 11.11: a run with no key and no channel gets the AAD with no such member, on both sides.
#[test]
fn p8_12_a_run_with_no_key_and_no_channel_round_trips() {
    let mut key = SealKeyPair::generate();
    let mut run = record(2);
    run.key = None;
    run.channel_hash = None;
    assert_eq!(key.open(&page_seal(&key.public(), &run, PASSWORD), &run), Ok(VaultPassword::from(PASSWORD.to_vec())));
}

/// 8.12, 4.9 step 1: a blob does not open for a run with another member in the AAD.
#[test]
fn p8_12_a_wrong_aad_gives_unreadable_for_each_member() {
    let run = record(1);
    let changes: Vec<(&str, Change)> = vec![
        ("inventory", Box::new(|r| r.inventory = InventoryName::parse("staging").unwrap())),
        ("playbook", Box::new(|r| r.playbook = RelPath::parse("playbooks/other.yml", 12).unwrap())),
        ("mode", Box::new(|r| r.mode = RunMode::Check)),
        ("hosts", Box::new(|r| r.hosts.reverse())),
        ("hosts count", Box::new(|r| r.hosts.push(HostName::parse("app-01").unwrap()))),
        ("vars value", Box::new(|r| r.vars[0].value = Json::Int(8081))),
        ("vars name", Box::new(|r| r.vars[0].name = "app_name".to_string())),
        ("vars extra", Box::new(|r| r.vars.push(RunVarValue { name: "x".to_string(), value: Json::str("y") }))),
        ("channel hash", Box::new(|r| r.channel_hash = Some("cd".repeat(32)))),
        ("no channel hash", Box::new(|r| r.channel_hash = None)),
        ("no key", Box::new(|r| r.key = None)),
        ("key type", Box::new(|r| r.key.as_mut().unwrap().key_type = KeyType::Rsa)),
        ("key public key", Box::new(|r| r.key.as_mut().unwrap().public_key.push('x'))),
        ("key place", Box::new(|r| r.key.as_mut().unwrap().place = Place::Server)),
    ];
    for (name, change) in changes {
        let mut key = SealKeyPair::generate();
        let sealed = page_seal(&key.public(), &run, PASSWORD);
        let mut other = run.clone();
        change(&mut other);
        assert_eq!(key.open(&sealed, &other), Err(SealError::Unreadable), "{name}");
        // A failed open does not burn the blob: the right run still opens it.
        assert_eq!(key.open(&sealed, &run), Ok(VaultPassword::from(PASSWORD.to_vec())), "{name}");
    }
}

/// 8.12, 4.9: members that the AAD does not hold do not change it. The fingerprint is one of them.
#[test]
fn p8_12_members_outside_the_aad_do_not_change_it() {
    let mut key = SealKeyPair::generate();
    let run = record(1);
    let sealed = page_seal(&key.public(), &run, PASSWORD);
    let mut other = run.clone();
    other.key.as_mut().unwrap().fingerprint = "SHA256:another".to_string();
    other.command = "another command".to_string();
    other.created_at = pupitre_core::time::UtcMillis(1);
    assert_eq!(key.open(&sealed, &other), Ok(VaultPassword::from(PASSWORD.to_vec())));
}

/// 8.12, 4.9 step 1: a blob with another key id never opens, and a blob for an old key does not open after a restart.
#[test]
fn p8_12_a_wrong_key_id_gives_unreadable() {
    let run = record(1);
    let mut key = SealKeyPair::generate();
    let mut sealed = page_seal(&key.public(), &run, PASSWORD);
    sealed.key_id = "0".repeat(64);
    assert_eq!(key.open(&sealed, &run), Err(SealError::Unreadable));
    // A blob that the page sealed to an older key: the node made a new key (4.7).
    let old = SealKeyPair::generate();
    let sealed = page_seal(&old.public(), &run, PASSWORD);
    let mut new = SealKeyPair::generate();
    assert_eq!(new.open(&sealed, &run), Err(SealError::Unreadable));
    // Even when a writer changes the key id to the new one: the key agreement gives another key.
    let mut forged = sealed;
    forged.key_id = new.public().key_id;
    assert_eq!(new.open(&forged, &run), Err(SealError::Unreadable));
}

/// 8.12, 7.12: a blob of run A put in run B does not open, for the AAD of B holds the members of B.
#[test]
fn p8_12_a_swapped_blob_gives_unreadable() {
    let mut key = SealKeyPair::generate();
    let (a, mut b) = (record(1), record(2));
    b.hosts = vec![HostName::parse("web-09").unwrap()];
    let blob_a = page_seal(&key.public(), &a, PASSWORD);
    let blob_b = page_seal(&key.public(), &b, b"another password");
    assert_eq!(key.open(&blob_a, &b), Err(SealError::Unreadable));
    assert_eq!(key.open(&blob_b, &a), Err(SealError::Unreadable));
    // Each blob still opens for its own run.
    assert_eq!(key.open(&blob_a, &a), Ok(VaultPassword::from(PASSWORD.to_vec())));
    assert_eq!(key.open(&blob_b, &b), Ok(VaultPassword::from(b"another password".to_vec())));
}

/// 4.9 step 3: a blob opens one time. A copy of it, in the same run or in a run with the same members, does not.
#[test]
fn p4_9_a_blob_that_a_run_opens_a_second_time_gives_unreadable() {
    let mut key = SealKeyPair::generate();
    let run = record(1);
    let sealed = page_seal(&key.public(), &run, PASSWORD);
    assert_eq!(key.open(&sealed, &run), Ok(VaultPassword::from(PASSWORD.to_vec())));
    assert_eq!(key.open(&sealed, &run), Err(SealError::Unreadable));
    // Another run with the same members, and a copy of the blob (a writer of the store).
    assert_eq!(key.open(&sealed, &record(2)), Err(SealError::Unreadable));
    // A new blob, with a new `epk`, opens.
    assert_eq!(key.open(&page_seal(&key.public(), &run, PASSWORD), &run), Ok(VaultPassword::from(PASSWORD.to_vec())));
}

/// 4.9 table: a password of fewer than 8 bytes gives `secret_too_short`, and the blob counts as opened.
#[test]
fn p4_9_a_short_password_gives_too_short() {
    let mut key = SealKeyPair::generate();
    let run = record(1);
    for size in [0usize, 1, MIN_SECRET_BYTES - 1] {
        let sealed = page_seal(&key.public(), &run, &vec![b'x'; size]);
        assert_eq!(key.open(&sealed, &run), Err(SealError::TooShort), "{size} bytes");
        assert_eq!(key.open(&sealed, &run), Err(SealError::Unreadable), "{size} bytes, second time");
    }
    let eight = page_seal(&key.public(), &run, &[b'x'; MIN_SECRET_BYTES]);
    assert_eq!(key.open(&eight, &run), Ok(VaultPassword::from(vec![b'x'; MIN_SECRET_BYTES])));
}

/// 11.11, 5.21: each byte of the blob counts. A changed `epk`, nonce or ciphertext does not open.
#[test]
fn p11_11_a_changed_blob_gives_unreadable() {
    let mut key = SealKeyPair::generate();
    let run = record(1);
    let good = page_seal(&key.public(), &run, PASSWORD);
    let mut cases = Vec::new();
    for i in [0usize, 15, 31] {
        let mut s = good.clone();
        s.epk[i] ^= 1;
        cases.push((format!("epk byte {i}"), s));
    }
    for i in [0usize, 11] {
        let mut s = good.clone();
        s.nonce[i] ^= 1;
        cases.push((format!("nonce byte {i}"), s));
    }
    for i in [0, good.ciphertext.len() / 2, good.ciphertext.len() - 1] {
        let mut s = good.clone();
        s.ciphertext[i] ^= 1;
        cases.push((format!("ciphertext byte {i}"), s));
    }
    let mut cut = good.clone();
    cut.ciphertext.pop();
    cases.push(("ciphertext without its last byte".to_string(), cut));
    for (name, sealed) in cases {
        assert_eq!(key.open(&sealed, &run), Err(SealError::Unreadable), "{name}");
    }
    assert_eq!(key.open(&good, &run), Ok(VaultPassword::from(PASSWORD.to_vec())));
}

/// 5.21, 11.11: the ciphertext has 16 to 8148 bytes. Another size gives `Unreadable` with no decryption.
#[test]
fn p11_11_the_ciphertext_has_the_bounds_of_5_21() {
    let mut key = SealKeyPair::generate();
    let run = record(1);
    let largest = page_seal(&key.public(), &run, &vec![b'p'; MAX_CIPHERTEXT_BYTES - 16]);
    assert_eq!(largest.ciphertext.len(), MAX_CIPHERTEXT_BYTES);
    assert_eq!(key.open(&largest, &run).map(|p| p.as_bytes().len()), Ok(MAX_CIPHERTEXT_BYTES - 16));
    let too_large = page_seal(&key.public(), &run, &vec![b'p'; MAX_CIPHERTEXT_BYTES - 15]);
    assert_eq!(key.open(&too_large, &run), Err(SealError::Unreadable));
    let mut too_small = page_seal(&key.public(), &run, PASSWORD);
    too_small.ciphertext.truncate(15);
    assert_eq!(key.open(&too_small, &run), Err(SealError::Unreadable));
    too_small.ciphertext.clear();
    assert_eq!(key.open(&too_small, &run), Err(SealError::Unreadable));
}

/// 11.11: an `epk` of a small order gives the all-zero secret. The runner node refuses it.
#[test]
fn p11_11_an_epk_of_a_small_order_gives_unreadable() {
    let mut key = SealKeyPair::generate();
    let run = record(1);
    let mut sealed = page_seal(&key.public(), &run, PASSWORD);
    sealed.epk = [0; 32];
    assert_eq!(key.open(&sealed, &run), Err(SealError::Unreadable));
    let mut one = [0u8; 32];
    one[0] = 1;
    sealed.epk = one;
    assert_eq!(key.open(&sealed, &run), Err(SealError::Unreadable));
}

/// 4.7: the key id is the SHA-256 of the public key in 64 lower-case hexadecimal characters.
#[test]
fn p4_7_the_public_part_has_the_key_id_of_4_7() {
    let public = SealKeyPair::generate().public();
    assert_eq!(public.key_id.len(), 64);
    assert!(public.key_id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')));
    assert_eq!(public.public_key.len(), 32);
}
