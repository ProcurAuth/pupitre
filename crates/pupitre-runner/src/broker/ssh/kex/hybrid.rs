// SPDX-License-Identifier: MIT OR Apache-2.0
//! The post-quantum method `mlkem768x25519-sha256` (4.22 "The post-quantum method").
//!
//! The method joins ML-KEM-768 (FIPS 203, the crate `ml-kem`) and X25519 (`curve25519-dalek`). The wire form
//! follows `kexmlkem768x25519.c` of OpenSSH 9.9 and the draft `mlkem768x25519-sha256` of the IETF:
//!
//! ```text
//! client to host  SSH_MSG_KEX_ECDH_INIT   string Q_C   Q_C = ML-KEM-768 encapsulation key (1184 bytes)
//!                                                           || X25519 public key (32 bytes)
//! host to client  SSH_MSG_KEX_ECDH_REPLY  string K_S, string Q_S, string signature
//!                                          Q_S = ML-KEM-768 cipher text (1088 bytes)
//!                                                || X25519 public key (32 bytes)
//! K = SHA-256(ML-KEM shared secret (32 bytes) || X25519 shared secret (32 bytes))
//! ```
//!
//! The exchange hash and the key derivation take K as an SSH `string` of 32 bytes, not as an
//! `mpint` (the classical methods use an `mpint`). The hash function of the exchange is SHA-256.

use ml_kem::{Decapsulate, DecapsulationKey, KeyExport, MlKem768};
use ring::rand::{SecureRandom, SystemRandom};
use sha2::{Digest, Sha256};
use zeroize::{Zeroize, Zeroizing};

use super::KexError;
use crate::seal::{x25519_public, x25519_shared};
use crate::signer::wire::Writer;

/// The length of an ML-KEM-768 encapsulation key.
pub const MLKEM_KEY_LEN: usize = 1184;

/// The length of an ML-KEM-768 cipher text.
pub const MLKEM_CIPHER_LEN: usize = 1088;

/// The length of an X25519 public key and of an X25519 secret.
pub const X25519_LEN: usize = 32;

/// The length of the string `Q_C` that the client sends.
pub const CLIENT_BLOB_LEN: usize = MLKEM_KEY_LEN + X25519_LEN;

/// The length of the string `Q_S` that the host sends.
pub const SERVER_BLOB_LEN: usize = MLKEM_CIPHER_LEN + X25519_LEN;

/// The key pairs of the client for one key exchange: ML-KEM-768 and X25519.
pub struct HybridKey {
    mlkem: DecapsulationKey<MlKem768>,
    /// The X25519 private key: a random scalar that is overwritten when the key is freed (7.13 item 17).
    x25519: Zeroizing<[u8; 32]>,
    public: Vec<u8>,
}

impl HybridKey {
    /// Make a new pair of each kind. The seed of ML-KEM comes from the random source of `ring`.
    pub fn generate() -> Result<HybridKey, KexError> {
        let random = SystemRandom::new();
        let mut seed = Zeroizing::new([0u8; 64]);
        random.fill(&mut *seed).map_err(|_| KexError::Protocol("the random source failed"))?;
        let mlkem = DecapsulationKey::<MlKem768>::from_seed((*seed).into());
        let mut x25519 = Zeroizing::new([0u8; 32]);
        random.fill(&mut *x25519).map_err(|_| KexError::Protocol("the random source failed"))?;
        let x_public = x25519_public(&x25519);
        let mut public = Vec::with_capacity(CLIENT_BLOB_LEN);
        public.extend_from_slice(mlkem.encapsulation_key().to_bytes().as_slice());
        public.extend_from_slice(&x_public);
        if public.len() != CLIENT_BLOB_LEN {
            return Err(KexError::Protocol("the ML-KEM key has another length"));
        }
        Ok(HybridKey { mlkem, x25519, public })
    }

    /// `Q_C`: the encapsulation key, then the X25519 public key.
    pub fn public(&self) -> &[u8] {
        &self.public
    }

    /// K as the bytes of an SSH `string`, from `Q_S`. The private keys and the two secrets are
    /// overwritten or dropped before the function returns (4.22 "The post-quantum method" item 5).
    pub fn shared(self, server_blob: &[u8]) -> Result<Vec<u8>, KexError> {
        if server_blob.len() != SERVER_BLOB_LEN {
            return Err(KexError::Protocol("the reply of the host has another length than 1120 bytes"));
        }
        let (cipher, x_public) = server_blob.split_at(MLKEM_CIPHER_LEN);
        let HybridKey { mlkem, x25519, .. } = self;
        // ML-KEM never fails on a cipher text of the right length: a wrong one gives a secret
        // that the host does not know (implicit rejection), so its signature over H fails.
        let mut mlkem_secret = mlkem
            .decapsulate_slice(cipher)
            .map_err(|_| KexError::Protocol("the cipher text of the host has another length than 1088 bytes"))?;
        let peer: [u8; 32] =
            x_public.try_into().map_err(|_| KexError::Protocol("the X25519 public key of the host is not valid"))?;
        // A point of low order gives the secret of zero bytes: `None` (RFC 8731 3).
        let result = match x25519_shared(&x25519, &peer).map(Zeroizing::new) {
            None => Err(KexError::Protocol("the X25519 shared secret is zero")),
            Some(x_secret) => Ok(string_of_secret(mlkem_secret.as_slice(), &*x_secret)),
        };
        mlkem_secret.as_mut_slice().zeroize();
        result
    }
}

/// K from the two secrets, as the bytes of an SSH `string`.
pub fn string_of_secret(mlkem_secret: &[u8], x25519_secret: &[u8]) -> Vec<u8> {
    let mut input = Zeroizing::new(Vec::with_capacity(mlkem_secret.len() + x25519_secret.len()));
    input.extend_from_slice(mlkem_secret);
    input.extend_from_slice(x25519_secret);
    // The digest is K: it is overwritten after the copy into the string.
    let mut k = Sha256::digest(&*input);
    let mut w = Writer(Vec::with_capacity(4 + k.len()));
    w.string(k.as_slice());
    k.as_mut_slice().zeroize();
    w.into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[allow(deprecated)]
    use ml_kem::ExpandedKeyEncoding;
    use ml_kem::{EncapsulationKey, Key, KeyExport, Seed};
    use pupitre_core::json::{self, Json, ReadLimits};

    /// The folder of the vector files and their provenance record (8.12 "Post-quantum key
    /// exchange").
    fn vector_path(name: &str) -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/vectors/ml-kem").join(name)
    }

    fn read_vectors(name: &str) -> Vec<std::collections::BTreeMap<String, Json>> {
        let bytes = std::fs::read(vector_path(name)).unwrap();
        let doc = json::parse(&bytes, ReadLimits::bytes(1 << 20)).unwrap();
        let object = doc.as_object().unwrap();
        assert_eq!(object["standard"].as_str(), Some("FIPS 203"));
        assert_eq!(object["parameter_set"].as_str(), Some("ML-KEM-768"));
        object["tests"].as_array().unwrap().iter().map(|t| t.as_object().unwrap().clone()).collect()
    }

    fn hex(t: &std::collections::BTreeMap<String, Json>, name: &str) -> Vec<u8> {
        let text = t[name].as_str().unwrap();
        assert_eq!(text.len() % 2, 0);
        (0..text.len() / 2).map(|i| u8::from_str_radix(&text[2 * i..2 * i + 2], 16).unwrap()).collect()
    }

    fn passed(t: &std::collections::BTreeMap<String, Json>) -> bool {
        t["testPassed"].as_bool().unwrap()
    }

    /// 8.12: the vector files hold the groups of ML-KEM-768 of the NIST ACVP project, with the
    /// counts that the project gives. A smaller file would hide a vector.
    #[test]
    fn p8_12_the_vector_files_have_the_acvp_counts() {
        assert_eq!(read_vectors("keygen-768.json").len(), 25);
        assert_eq!(read_vectors("encap-768.json").len(), 25);
        assert_eq!(read_vectors("decap-768.json").len(), 10);
        assert_eq!(read_vectors("ek-check-768.json").len(), 10);
        assert_eq!(read_vectors("dk-check-768.json").len(), 10);
    }

    /// 8.12: the provenance record names the source, the commit and the SHA-256 of each file,
    /// and each file in the folder has the SHA-256 of the record.
    #[test]
    fn p8_12_the_provenance_record_matches_the_files() {
        let bytes = std::fs::read(vector_path("provenance.json")).unwrap();
        let doc = json::parse(&bytes, ReadLimits::bytes(1 << 16)).unwrap();
        let record = doc.as_object().unwrap();
        assert_eq!(record["source"].as_str(), Some("https://github.com/usnistgov/ACVP-Server"));
        let commit = record["commit"].as_str().unwrap();
        assert!(commit.len() == 40 && commit.bytes().all(|b| b.is_ascii_hexdigit()), "{commit}");
        for upstream in record["upstream_files"].as_object().unwrap().values() {
            let sha = upstream.as_object().unwrap()["sha256"].as_str().unwrap();
            assert!(sha.len() == 64 && sha.bytes().all(|b| b.is_ascii_hexdigit()), "{sha}");
        }
        let files = record["files"].as_object().unwrap();
        assert_eq!(files.len(), 5);
        for (name, entry) in files {
            let data = std::fs::read(vector_path(name)).unwrap();
            let sha = ring::digest::digest(&ring::digest::SHA256, &data);
            let text: String = sha.as_ref().iter().map(|b| format!("{b:02x}")).collect();
            assert_eq!(entry.as_object().unwrap()["sha256"].as_str(), Some(text.as_str()), "{name}");
        }
    }

    /// 8.12, FIPS 203 key generation: the seed d || z gives the encapsulation key and the expanded
    /// decapsulation key of the project ACVP.
    #[test]
    #[allow(deprecated)]
    fn p8_12_acvp_key_generation() {
        for t in read_vectors("keygen-768.json") {
            let mut seed = hex(&t, "d");
            seed.extend(hex(&t, "z"));
            let seed: [u8; 64] = seed.try_into().unwrap();
            let dk = DecapsulationKey::<MlKem768>::from_seed(Seed::from(seed));
            assert_eq!(
                dk.encapsulation_key().to_bytes().as_slice(),
                hex(&t, "ek"),
                "tcId {}",
                t["tcId"].as_int().unwrap()
            );
            assert_eq!(dk.to_expanded_bytes().as_slice(), hex(&t, "dk"), "tcId {}", t["tcId"].as_int().unwrap());
        }
    }

    /// 8.12, FIPS 203 encapsulation: the key and the message m give the cipher text and the shared
    /// secret of the project ACVP. The broker only decapsulates; this proves the other side, which
    /// the tests of the key exchange use.
    #[test]
    fn p8_12_acvp_encapsulation() {
        for t in read_vectors("encap-768.json") {
            let key: Key<EncapsulationKey<MlKem768>> = hex(&t, "ek").as_slice().try_into().unwrap();
            let ek = EncapsulationKey::<MlKem768>::new(&key).unwrap();
            let m: ml_kem::B32 = hex(&t, "m").as_slice().try_into().unwrap();
            let (c, k) = ek.encapsulate_deterministic(&m);
            assert_eq!(c.as_slice(), hex(&t, "c"), "tcId {}", t["tcId"].as_int().unwrap());
            assert_eq!(k.as_slice(), hex(&t, "k"), "tcId {}", t["tcId"].as_int().unwrap());
        }
    }

    /// 8.12, FIPS 203 decapsulation: the decapsulation key and the cipher text give the shared
    /// secret of the project ACVP. A modified cipher text is not valid: the secret is the value
    /// of the implicit rejection, and it differs from the secret of the cipher text before the
    /// change.
    #[test]
    #[allow(deprecated)]
    fn p8_12_acvp_decapsulation_and_a_cipher_text_that_is_not_valid() {
        let mut valid = 0;
        let mut modified = 0;
        for t in read_vectors("decap-768.json") {
            let dk: ml_kem::ml_kem_768::ExpandedDecapsulationKey = hex(&t, "dk").as_slice().try_into().unwrap();
            let dk = DecapsulationKey::<MlKem768>::from_expanded_bytes(&dk).unwrap();
            let secret = dk.decapsulate_slice(&hex(&t, "c")).unwrap();
            assert_eq!(secret.as_slice(), hex(&t, "k"), "tcId {}", t["tcId"].as_int().unwrap());
            // Re-encapsulation under the key of the vector gives a secret that the valid cipher
            // text shares, and the modified one does not.
            let (c2, k2) = dk.encapsulation_key().encapsulate_deterministic(&[7u8; 32].into());
            assert_eq!(dk.decapsulate_slice(c2.as_slice()).unwrap(), k2);
            if passed(&t) {
                valid += 1;
            } else {
                modified += 1;
                assert_eq!(t["reason"].as_str(), Some("modified ciphertext"));
            }
        }
        assert_eq!((valid, modified), (5, 5), "the group has valid and modified cipher texts");
    }

    /// 8.12: a cipher text of another length is an error, not a secret.
    #[test]
    fn p8_12_a_cipher_text_of_the_wrong_length_is_refused() {
        let dk = DecapsulationKey::<MlKem768>::from_seed(Seed::from([1u8; 64]));
        for len in [0, 1087, 1089, 1120, 2176] {
            assert!(dk.decapsulate_slice(&vec![0; len]).is_err(), "{len}");
        }
        assert!(dk.decapsulate_slice(&[0; MLKEM_CIPHER_LEN]).is_ok());
    }

    /// 8.12, FIPS 203 key checks: the encapsulation keys and the decapsulation keys that the
    /// project marks as not valid are not valid for the crate.
    #[test]
    #[allow(deprecated)]
    fn p8_12_acvp_key_checks() {
        for t in read_vectors("ek-check-768.json") {
            let key: Key<EncapsulationKey<MlKem768>> = hex(&t, "ek").as_slice().try_into().unwrap();
            assert_eq!(
                EncapsulationKey::<MlKem768>::new(&key).is_ok(),
                passed(&t),
                "tcId {}",
                t["tcId"].as_int().unwrap()
            );
        }
        for t in read_vectors("dk-check-768.json") {
            let dk: ml_kem::ml_kem_768::ExpandedDecapsulationKey = hex(&t, "dk").as_slice().try_into().unwrap();
            assert_eq!(
                DecapsulationKey::<MlKem768>::from_expanded_bytes(&dk).is_ok(),
                passed(&t),
                "tcId {}",
                t["tcId"].as_int().unwrap()
            );
        }
    }

    /// 4.22 "The post-quantum method" item 1: Q_C is the encapsulation key (1184 bytes), then the
    /// X25519 public key (32 bytes). A new key pair for each key exchange.
    #[test]
    fn p4_22_the_client_string_has_1216_bytes_and_each_exchange_has_new_keys() {
        let (a, b) = (HybridKey::generate().unwrap(), HybridKey::generate().unwrap());
        assert_eq!(a.public().len(), 1216);
        assert_eq!(CLIENT_BLOB_LEN, 1216);
        assert_ne!(a.public()[..MLKEM_KEY_LEN], b.public()[..MLKEM_KEY_LEN]);
        assert_ne!(a.public()[MLKEM_KEY_LEN..], b.public()[MLKEM_KEY_LEN..]);
        // The first part is a valid encapsulation key.
        let key: Key<EncapsulationKey<MlKem768>> = a.public()[..MLKEM_KEY_LEN].try_into().unwrap();
        assert!(EncapsulationKey::<MlKem768>::new(&key).is_ok());
    }

    /// 4.22 item 4: K is SHA-256 of the ML-KEM secret and the X25519 secret, as a `string`.
    #[test]
    fn p4_22_k_is_a_string_of_the_sha256_of_the_two_secrets() {
        let k = string_of_secret(&[1; 32], &[2; 32]);
        let expected = ring::digest::digest(&ring::digest::SHA256, &[[1u8; 32], [2u8; 32]].concat());
        assert_eq!(k.len(), 4 + 32);
        assert_eq!(k[..4], [0, 0, 0, 32], "a string, not an mpint: no sign byte, a length of 32");
        assert_eq!(&k[4..], expected.as_ref());
    }

    /// 4.22 item 2: another length of Q_S ends the key exchange, and so does an X25519 key that
    /// gives the secret of 32 zero bytes (item 3, RFC 8731).
    #[test]
    fn p4_22_wrong_lengths_and_an_all_zero_x25519_secret_are_refused() {
        for len in [0, 32, 1087, 1119, 1121, 1152, 2240] {
            let key = HybridKey::generate().unwrap();
            let error = key.shared(&vec![0x55; len]).unwrap_err();
            assert!(matches!(error, KexError::Protocol(_)), "{len}: {error:?}");
        }
        // A valid cipher text length with the X25519 public key of zeros: the secret is zero.
        let key = HybridKey::generate().unwrap();
        let blob = [vec![0x55u8; MLKEM_CIPHER_LEN], vec![0u8; X25519_LEN]].concat();
        let error = key.shared(&blob).unwrap_err();
        assert!(matches!(error, KexError::Protocol(_)), "{error:?}");
        // A point of low order (order 8) also gives zero or an error, never a secret.
        let mut low = [0u8; 32];
        low[0] = 1;
        let key = HybridKey::generate().unwrap();
        let blob = [vec![0x55u8; MLKEM_CIPHER_LEN], low.to_vec()].concat();
        assert!(matches!(key.shared(&blob), Err(KexError::Protocol(_))));
    }

    /// 4.22: with a good cipher text from a server, both sides find the same K.
    #[test]
    fn p4_22_both_sides_find_the_same_k() {
        let client = HybridKey::generate().unwrap();
        let ek_bytes: Key<EncapsulationKey<MlKem768>> = client.public()[..MLKEM_KEY_LEN].try_into().unwrap();
        let ek = EncapsulationKey::<MlKem768>::new(&ek_bytes).unwrap();
        let (cipher, mlkem_secret) = ek.encapsulate_deterministic(&[9u8; 32].into());
        let rng = SystemRandom::new();
        use ring::agreement;
        // The server side is `ring`: the exchange with the client of `curve25519-dalek` shows that the two agree.
        let server_x = agreement::EphemeralPrivateKey::generate(&agreement::X25519, &rng).unwrap();
        let server_x_public = server_x.compute_public_key().unwrap();
        let client_x_public = agreement::UnparsedPublicKey::new(&agreement::X25519, &client.public()[MLKEM_KEY_LEN..]);
        let x_secret = agreement::agree_ephemeral(server_x, &client_x_public, |k| k.to_vec()).unwrap();
        let blob = [cipher.as_slice(), server_x_public.as_ref()].concat();
        let k = client.shared(&blob).unwrap();
        assert_eq!(k, string_of_secret(mlkem_secret.as_slice(), &x_secret));
    }
}
