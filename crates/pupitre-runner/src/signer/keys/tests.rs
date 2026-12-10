// SPDX-License-Identifier: MIT OR Apache-2.0
//! The host keys (4.13a). The tests make their keys with `ring`: no key is in a file of the
//! repository.

use ring::rand::SystemRandom;
use ring::signature::{self, KeyPair as _};

use super::*;
use crate::signer::wire::Writer;

/// A host key: the pair and its public blob.
pub(crate) struct HostPair {
    pair: signature::Ed25519KeyPair,
}

impl HostPair {
    pub(crate) fn new() -> HostPair {
        let doc = signature::Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
        HostPair { pair: signature::Ed25519KeyPair::from_pkcs8(doc.as_ref()).unwrap() }
    }

    pub(crate) fn blob(&self) -> Vec<u8> {
        let mut w = Writer::new();
        w.text("ssh-ed25519").string(self.pair.public_key().as_ref());
        w.into_bytes()
    }

    /// The signature blob of the host over data.
    pub(crate) fn sign(&self, data: &[u8]) -> Vec<u8> {
        let mut w = Writer::new();
        w.text("ssh-ed25519").string(self.pair.sign(data).as_ref());
        w.into_bytes()
    }
}

#[test]
fn a_host_signature_of_another_algorithm_or_data_fails() {
    let host = HostPair::new();
    let public = PublicKey::parse(&host.blob()).unwrap();
    let sig = host.sign(b"exchange hash");
    public.verify(&sig, b"exchange hash").unwrap();
    assert!(public.verify(&sig, b"exchange hasH").is_err());
    // The same bytes with the name of another algorithm.
    let mut r = Reader::new(&sig);
    r.text().unwrap();
    let raw = r.string().unwrap();
    let mut w = Writer::new();
    w.text("ssh-rsa").string(raw);
    assert!(public.verify(&w.0, b"exchange hash").is_err());
    // A byte after the signature.
    let mut long = sig.clone();
    long.push(0);
    assert!(public.verify(&long, b"exchange hash").is_err());
}

#[test]
fn rsa_with_sha1_and_small_keys_are_refused() {
    // An RSA host key of 1024 bits.
    let mut w = Writer::new();
    let mut n = vec![0xc5u8; 128];
    n[127] |= 1;
    w.text("ssh-rsa").mpint_positive(&[1, 0, 1]).mpint_positive(&n);
    assert!(PublicKey::parse(&w.0).is_err());
    // A key of 2048 bits gives only the algorithms with SHA-2.
    let mut w = Writer::new();
    let mut n = vec![0xc5u8; 256];
    n[255] |= 1;
    w.text("ssh-rsa").mpint_positive(&[1, 0, 1]).mpint_positive(&n);
    let key = PublicKey::parse(&w.0).unwrap();
    assert_eq!(key.algorithms(), &["rsa-sha2-512", "rsa-sha2-256"]);
    let mut sig = Writer::new();
    sig.text("ssh-rsa").string(&[0u8; 256]);
    let err = key.verify(&sig.0, b"x").unwrap_err();
    assert!(err.0.contains("never ssh-rsa"), "{err}");
    // DSA and a certificate are not host keys of 4.13a.
    let mut w = Writer::new();
    w.text("ssh-dss").string(&[1; 20]);
    assert!(PublicKey::parse(&w.0).is_err());
    let mut w = Writer::new();
    w.text("ssh-ed25519-cert-v01@openssh.com").string(&[1; 32]);
    assert!(PublicKey::parse(&w.0).is_err());
}

#[test]
fn the_ecdsa_signature_of_ssh_has_no_extra_zero() {
    // `mpint r` = 0x0081 (the zero keeps the number positive), `mpint s` = 0x0102.
    let ssh = [0, 0, 0, 2, 0, 0x81, 0, 0, 0, 2, 1, 2];
    let fixed = ecdsa_fixed(&ssh, 32).unwrap();
    assert_eq!(fixed.len(), 64);
    assert_eq!(fixed[31], 0x81);
    assert_eq!(&fixed[62..], &[1, 2]);
    assert!(ecdsa_fixed(&ssh[..11], 32).is_none());
}
