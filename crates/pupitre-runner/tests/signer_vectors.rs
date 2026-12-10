// SPDX-License-Identifier: MIT OR Apache-2.0
//! The vectors of the SSH signature (11.9, 11.16, 4.23): `tests/vectors/ssh-sig/vectors.json`. The page made each
//! valid row with its own key, for each key type. The signer verifies the signature with `ring`. The refused rows are
//! the data that the page refuses: the checks of the signer refuse the same data, with the reason `auth`. One row is
//! the exception: 4.23 asks the signer for no check of the length of H, and 11.9 asks it of the page (H has 32, 48 or 64
//! bytes). The test shows that case, so a change of the rule shows in a test.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use pupitre_core::json::{self, Json, ReadLimits};
use pupitre_runner::broker::known_hosts::base64_decode;
use pupitre_runner::signer::engine::{Engine, Limits, REASON_AUTH, Verdict};
use pupitre_runner::signer::keys::PublicKey;
use pupitre_runner::signer::protocol::{PinnedHost, SignRequest, SignerInput};
use pupitre_runner::signer::wire::{Reader, Writer};
use ring::rand::SystemRandom;
use ring::signature::{Ed25519KeyPair, KeyPair};

fn vectors() -> Json {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/vectors/ssh-sig/vectors.json");
    let bytes = std::fs::read(path).expect("the vector file");
    json::parse(&bytes, ReadLimits::bytes(1 << 20)).expect("the vector file is JSON")
}

fn text(row: &Json, name: &str) -> String {
    row.as_object().unwrap().get(name).unwrap_or_else(|| panic!("no {name}")).as_str().unwrap().to_string()
}

fn b64(row: &Json, name: &str) -> Vec<u8> {
    base64_decode(text(row, name).as_bytes()).unwrap_or_else(|| panic!("{name} is not base64"))
}

fn rows(name: &str) -> Vec<Json> {
    vectors().as_object().unwrap()[name].as_array().unwrap().to_vec()
}

/// The blob of the line `<type> <base64>` of an OpenSSH public key.
fn blob_of(line: &str) -> Vec<u8> {
    base64_decode(line.split(' ').nth(1).expect("two fields").as_bytes()).expect("base64")
}

/// 11.16: the encoding of a signature for each key type verifies with the code of the signer.
#[test]
fn p11_16_the_signature_of_each_key_type_verifies() {
    let valid = rows("valid");
    let types: Vec<String> = valid.iter().map(|r| text(r, "key_type")).collect();
    for expected in ["ed25519", "ecdsa-p256", "ecdsa-p384", "rsa"] {
        assert!(types.iter().any(|t| t == expected), "the file has no row for {expected}: {types:?}");
    }
    let algorithms: Vec<String> = valid.iter().map(|r| text(r, "algorithm")).collect();
    for expected in ["rsa-sha2-256", "rsa-sha2-512"] {
        assert!(algorithms.iter().any(|a| a == expected), "{algorithms:?}");
    }
    for row in valid {
        let name = text(&row, "name");
        let key = PublicKey::parse(&blob_of(&text(&row, "public_key"))).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        let (data, signature) = (b64(&row, "data_b64"), b64(&row, "signature_b64"));
        // The signature names the algorithm of the row.
        let mut r = Reader::new(&signature);
        assert_eq!(r.text().unwrap(), text(&row, "algorithm"), "{name}");
        key.verify(&signature, &data).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        // A change of one byte of the data, of the signature, or of the algorithm fails.
        for i in 0..data.len() {
            let mut other = data.clone();
            other[i] ^= 1;
            assert!(key.verify(&signature, &other).is_err(), "{name}: byte {i} of the data");
        }
        let body_start = 4 + text(&row, "algorithm").len() + 4;
        for i in body_start..signature.len() {
            let mut other = signature.clone();
            other[i] ^= 1;
            assert!(key.verify(&other, &data).is_err(), "{name}: byte {i} of the signature");
        }
        let mut other = signature.clone();
        other.push(0);
        assert!(key.verify(&other, &data).is_err(), "{name}: a byte after the signature");
        // Another key never verifies it.
        let stranger = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
        let stranger = Ed25519KeyPair::from_pkcs8(stranger.as_ref()).unwrap();
        let mut w = Writer::new();
        w.text("ssh-ed25519").string(stranger.public_key().as_ref());
        let other_key = PublicKey::parse(&w.into_bytes()).unwrap();
        assert!(other_key.verify(&signature, &data).is_err(), "{name}: another key");
    }
}

/// 11.9: the data that the page refuses (`not_userauth`, `wrong_user`, `wrong_key`) is data that the checks of the
/// signer refuse with the reason `auth`. The host key of the connection is valid and pinned, and its signature over H
/// is good: only the data is wrong (4.23 checks 2 to 4). The valid rows of the same file reach the page.
#[test]
fn p4_23_the_data_that_the_page_refuses_is_refused_by_the_signer_with_auth() {
    let vectors = vectors();
    let run = vectors.as_object().unwrap()["run"].clone();
    let hosts: Vec<String> =
        run.as_object().unwrap()["hosts"].as_array().unwrap().iter().map(|h| h.as_str().unwrap().to_string()).collect();
    let users: Vec<(String, String)> = run.as_object().unwrap()["users"]
        .as_array()
        .unwrap()
        .iter()
        .map(|u| (text(u, "host"), text(u, "user")))
        .collect();
    let run_blob = blob_of(&text(&run, "run_key_public_key"));
    let host_pair = {
        let document = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
        Ed25519KeyPair::from_pkcs8(document.as_ref()).unwrap()
    };
    let host_blob = {
        let mut w = Writer::new();
        w.text("ssh-ed25519").string(host_pair.public_key().as_ref());
        w.into_bytes()
    };
    let host_sign = |hash: &[u8]| {
        let mut w = Writer::new();
        w.text("ssh-ed25519").string(host_pair.sign(hash).as_ref());
        w.into_bytes()
    };
    let input = SignerInput {
        run_key: run_blob.clone(),
        hosts: hosts
            .iter()
            .enumerate()
            .map(|(i, h)| PinnedHost {
                index: u32::try_from(i).unwrap(),
                user: users.iter().find(|(name, _)| name == h).unwrap().1.clone(),
                keys: vec![host_blob.clone()],
            })
            .collect(),
    };
    let refused = rows("refused");
    assert!(refused.len() >= 11, "{}", refused.len());
    let mut checked = 0;
    for row in &refused {
        let (name, host, expected) = (text(row, "name"), text(row, "host"), text(row, "expected"));
        let data = b64(row, "data_b64");
        let Some(index) = hosts.iter().position(|h| *h == host) else {
            // A host that the run does not have has no index: the runner node refuses the request of an unknown
            // index with `unknown_run`, before the page (the test `relay_node.rs`).
            assert_eq!(expected, "host_not_approved", "{name}");
            continue;
        };
        let hash = Reader::new(&data).string().expect("the data starts with a string").to_vec();
        let mut engine = Engine::new(&input, Limits { max_per_host: 16, max_open: 8 }).unwrap();
        let request = SignRequest {
            index: u32::try_from(index).unwrap(),
            host_key: host_blob.clone(),
            exchange_hash: hash.clone(),
            host_signature: host_sign(&hash),
            data,
        };
        let verdict = engine.request(&request);
        // The row "H of 16 bytes" is refused too: the signer accepts an exchange hash of 32, 48 or 64 bytes only (4.23).
        assert_eq!(verdict, Verdict::Refuse(REASON_AUTH), "{name} ({expected})");
        checked += 1;
    }
    assert_eq!(checked, refused.len() - 1, "every row but the unknown host");
    // The valid rows of the same run key give the form that the signer accepts: build the data of 11.9 for the run.
    let hash = vec![9u8; 32];
    let mut w = Writer::new();
    w.string(&hash).u8(50).text(&users[0].1).text("ssh-connection").text("publickey").bool(true);
    w.text("ssh-ed25519").string(&run_blob);
    let mut engine = Engine::new(&input, Limits { max_per_host: 16, max_open: 8 }).unwrap();
    let good = SignRequest {
        index: 0,
        host_key: host_blob.clone(),
        exchange_hash: hash.clone(),
        host_signature: host_sign(&hash),
        data: w.into_bytes(),
    };
    assert!(matches!(engine.request(&good), Verdict::Ask { n: 1, .. }));
}
