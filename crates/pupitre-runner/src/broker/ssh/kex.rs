// SPDX-License-Identifier: MIT OR Apache-2.0
//! The key exchange of the broker (RFC 4253 7 and 8, RFC 5656, RFC 8731), with the strict mode
//! of OpenSSH (`kex-strict-c-v00@openssh.com`, `PROTOCOL` of OpenSSH 1.10).
//!
//! The methods are `mlkem768x25519-sha256` (`hybrid.rs`), `curve25519-sha256` (and its old name
//! `curve25519-sha256@libssh.org`), `ecdh-sha2-nistp256` and `ecdh-sha2-nistp384`. The policy
//! `runner.ssh_kex_policy` decides which of them the broker offers (4.22 item 8). The host key
//! algorithms are the algorithms of the pinned keys of the host only, so a host can choose no
//! other key (4.22 connection rule 2).

use pupitre_core::run::KexMethod;
use ring::agreement;
use ring::digest;
use ring::rand::{SecureRandom, SystemRandom};
use zeroize::{Zeroize, Zeroizing};

use super::cipher;
use crate::seal::{x25519_public, x25519_shared};
use crate::settings::KexPolicy;
use crate::signer::keys::PublicKey;
use crate::signer::wire::{Reader, WireError, Writer};

mod hybrid;

/// `SSH_MSG_KEXINIT`
pub const MSG_KEXINIT: u8 = 20;
/// `SSH_MSG_NEWKEYS`
pub const MSG_NEWKEYS: u8 = 21;
/// `SSH_MSG_KEX_ECDH_INIT`
pub const MSG_KEX_ECDH_INIT: u8 = 30;
/// `SSH_MSG_KEX_ECDH_REPLY`
pub const MSG_KEX_ECDH_REPLY: u8 = 31;

/// The name of the strict mode in the list of the client.
pub const STRICT_CLIENT: &str = "kex-strict-c-v00@openssh.com";
/// The name of the strict mode in the list of the server.
pub const STRICT_SERVER: &str = "kex-strict-s-v00@openssh.com";

/// The key exchange methods that the broker offers with a policy, in the order of preference
/// (4.22 item 8). `require` offers only the post-quantum method.
pub fn methods(policy: KexPolicy) -> &'static [KexMethod] {
    match policy {
        KexPolicy::Prefer => KexMethod::ALL,
        KexPolicy::Require => &[KexMethod::Mlkem768X25519Sha256],
    }
}

/// The MAC names of the list. The ciphers of the broker are AEAD ciphers, so no MAC applies
/// (OpenSSH skips the MAC choice for them). The list must not be empty (RFC 4253, 7.1).
const MACS: [&str; 1] = ["hmac-sha2-256-etm@openssh.com"];

/// A failure of the key exchange. The broker gives the client the reason `kex`, `host_key` or
/// `connect`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KexError {
    /// The host offers no host key algorithm of a pinned key, or its key is not pinned, or its
    /// signature does not verify.
    HostKey(&'static str),
    /// The host has no key exchange method of the list of the broker (reason `kex`).
    NoMethod(&'static str),
    /// Any other failure: no strict mode, no cipher, a message of another form, a length that
    /// the method does not allow.
    Protocol(&'static str),
}

impl From<WireError> for KexError {
    fn from(_: WireError) -> KexError {
        KexError::Protocol("a message of the key exchange does not have its form")
    }
}

/// The list `SSH_MSG_KEXINIT` of the broker. `host_key_algorithms` comes from the pinned keys.
pub fn client_kexinit(host_key_algorithms: &[&str], first: bool, policy: KexPolicy) -> Vec<u8> {
    let mut cookie = [0u8; 16];
    // A failure of the random source leaves a zero cookie: the cookie is not a secret.
    let _ = SystemRandom::new().fill(&mut cookie);
    let mut kex: Vec<&str> = methods(policy).iter().map(|m| m.name()).collect();
    if first {
        kex.push(STRICT_CLIENT);
    }
    let mut w = Writer::new();
    w.u8(MSG_KEXINIT).raw(&cookie);
    w.name_list(&kex).name_list(host_key_algorithms);
    w.name_list(&cipher::CIPHERS).name_list(&cipher::CIPHERS);
    w.name_list(&MACS).name_list(&MACS);
    w.name_list(&["none"]).name_list(&["none"]);
    w.name_list(&[]).name_list(&[]);
    w.bool(false).u32(0);
    w.into_bytes()
}

/// The algorithms of a key exchange.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chosen {
    /// The key exchange method.
    pub kex: KexMethod,
    /// The host key algorithm.
    pub host_key: String,
    /// The cipher from the client to the server.
    pub cipher_out: String,
    /// The cipher from the server to the client.
    pub cipher_in: String,
    /// True when both sides give the strict mode.
    pub strict: bool,
}

/// The first algorithm of the client that the server also gives (RFC 4253, 7.1).
fn choose<'a>(client: &[&'a str], server: &[&str]) -> Option<&'a str> {
    client.iter().find(|c| server.contains(c)).copied()
}

/// Read the list of the server and choose the algorithms.
pub fn negotiate(client: &[u8], server: &[u8]) -> Result<Chosen, KexError> {
    let mut c = Reader::new(client);
    let mut s = Reader::new(server);
    if c.u8()? != MSG_KEXINIT || s.u8()? != MSG_KEXINIT {
        return Err(KexError::Protocol("expected SSH_MSG_KEXINIT"));
    }
    c.take(16)?;
    s.take(16)?;
    let mut lists = Vec::new();
    for _ in 0..10 {
        lists.push((c.name_list()?, s.name_list()?));
    }
    let _first_follows_c = c.bool()?;
    let first_follows = s.bool()?;
    s.u32()?;
    s.finish()?;
    // A guess of the server would need the skip of one packet. OpenSSH never sends one.
    if first_follows {
        return Err(KexError::Protocol("the host sent a guessed key exchange packet"));
    }
    let no_method = KexError::NoMethod("no common key exchange method");
    let name = choose(&lists[0].0, &lists[0].1).ok_or(no_method.clone())?;
    // Only the names of the strict mode in common is no method.
    let kex = KexMethod::from_name(name).ok_or(no_method)?;
    let host_key = choose(&lists[1].0, &lists[1].1)
        .ok_or(KexError::HostKey("the host offers no host key algorithm of a pinned key"))?;
    let cipher_out = choose(&lists[2].0, &lists[2].1).ok_or(KexError::Protocol("no common cipher"))?;
    let cipher_in = choose(&lists[3].0, &lists[3].1).ok_or(KexError::Protocol("no common cipher"))?;
    if choose(&lists[6].0, &lists[6].1).is_none() || choose(&lists[7].0, &lists[7].1).is_none() {
        return Err(KexError::Protocol("no common compression"));
    }
    let strict = lists[0].0.contains(&STRICT_CLIENT) && lists[0].1.contains(&STRICT_SERVER);
    Ok(Chosen {
        kex,
        host_key: host_key.to_string(),
        cipher_out: cipher_out.to_string(),
        cipher_in: cipher_in.to_string(),
        strict,
    })
}

/// The hash of a key exchange method.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hash {
    /// SHA-256
    Sha256,
    /// SHA-384
    Sha384,
}

impl Hash {
    fn algorithm(self) -> &'static digest::Algorithm {
        match self {
            Hash::Sha256 => &digest::SHA256,
            Hash::Sha384 => &digest::SHA384,
        }
    }

    /// The hash of bytes.
    pub fn of(self, bytes: &[u8]) -> Vec<u8> {
        digest::digest(self.algorithm(), bytes).as_ref().to_vec()
    }
}

/// The ephemeral keys of the client for one key exchange.
pub struct Ephemeral {
    method: KexMethod,
    keys: Keys,
    public: Vec<u8>,
}

enum Keys {
    /// X25519: a random scalar of 32 bytes, overwritten when the key is freed (7.13 item 17, `curve25519-dalek`).
    X25519(Zeroizing<[u8; 32]>),
    /// P-256 or P-384 (`ring`, which does not overwrite its keys).
    Classical(agreement::EphemeralPrivateKey, &'static agreement::Algorithm),
    /// ML-KEM-768 and X25519. The key is large, so it lives on the heap.
    Hybrid(Box<hybrid::HybridKey>),
}

impl std::fmt::Debug for Ephemeral {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Ephemeral").field("method", &self.method).finish_non_exhaustive()
    }
}

/// The hash of a method.
fn hash_of(method: KexMethod) -> Hash {
    match method {
        KexMethod::EcdhSha2Nistp384 => Hash::Sha384,
        _ => Hash::Sha256,
    }
}

impl Ephemeral {
    /// New keys for a method.
    pub fn new(method: KexMethod) -> Result<Ephemeral, KexError> {
        let curve = match method {
            KexMethod::Mlkem768X25519Sha256 => {
                let key = hybrid::HybridKey::generate()?;
                let public = key.public().to_vec();
                return Ok(Ephemeral { method, keys: Keys::Hybrid(Box::new(key)), public });
            }
            KexMethod::Curve25519Sha256 | KexMethod::Curve25519Sha256Libssh => {
                let mut scalar = Zeroizing::new([0u8; 32]);
                SystemRandom::new().fill(&mut *scalar).map_err(|_| KexError::Protocol("the random source failed"))?;
                let public = x25519_public(&scalar).to_vec();
                return Ok(Ephemeral { method, keys: Keys::X25519(scalar), public });
            }
            KexMethod::EcdhSha2Nistp256 => &agreement::ECDH_P256,
            KexMethod::EcdhSha2Nistp384 => &agreement::ECDH_P384,
        };
        let private = agreement::EphemeralPrivateKey::generate(curve, &SystemRandom::new())
            .map_err(|_| KexError::Protocol("the random source failed"))?;
        let public =
            private.compute_public_key().map_err(|_| KexError::Protocol("the random source failed"))?.as_ref().to_vec();
        Ok(Ephemeral { method, keys: Keys::Classical(private, curve), public })
    }

    /// The method.
    pub fn method(&self) -> KexMethod {
        self.method
    }

    /// The hash of the method.
    pub fn hash(&self) -> Hash {
        hash_of(self.method)
    }

    /// The message `SSH_MSG_KEX_ECDH_INIT` with the string Q_C.
    pub fn init_message(&self) -> Vec<u8> {
        let mut w = Writer::new();
        w.u8(MSG_KEX_ECDH_INIT).string(&self.public);
        w.into_bytes()
    }

    /// The shared secret K, from the string Q_S of the host, as the bytes that the hash and the
    /// key derivation use: an `mpint` for a classical method, a `string` for the hybrid method
    /// (4.22). A shared secret of zeros is refused (RFC 8731, 3).
    fn shared(self, server_public: &[u8]) -> Result<Vec<u8>, KexError> {
        match self.keys {
            Keys::Hybrid(key) => (*key).shared(server_public),
            Keys::X25519(scalar) => {
                let peer: [u8; 32] = server_public
                    .try_into()
                    .map_err(|_| KexError::Protocol("the public key of the host is not valid"))?;
                // A point of low order gives the secret of zero bytes: `None` (RFC 8731, 3).
                let secret = x25519_shared(&scalar, &peer)
                    .map(Zeroizing::new)
                    .ok_or(KexError::Protocol("the shared secret is zero"))?;
                let mut w = Writer(Vec::with_capacity(40));
                w.mpint_positive(&*secret);
                Ok(w.into_bytes())
            }
            Keys::Classical(private, curve) => {
                let peer = agreement::UnparsedPublicKey::new(curve, server_public);
                let mut secret = agreement::agree_ephemeral(private, &peer, |k| k.to_vec())
                    .map_err(|_| KexError::Protocol("the public key of the host is not valid"))?;
                if secret.iter().all(|b| *b == 0) {
                    return Err(KexError::Protocol("the shared secret is zero"));
                }
                let mut w = Writer(Vec::with_capacity(104));
                w.mpint_positive(&secret);
                secret.zeroize();
                Ok(w.into_bytes())
            }
        }
    }
}

/// The texts of one connection that the exchange hash covers.
#[derive(Debug, Clone)]
pub struct Transcript<'a> {
    /// V_C, with no line end.
    pub client_version: &'a [u8],
    /// V_S, with no line end.
    pub server_version: &'a [u8],
    /// I_C: the payload of the `SSH_MSG_KEXINIT` of the client.
    pub client_kexinit: &'a [u8],
    /// I_S: the payload of the `SSH_MSG_KEXINIT` of the server.
    pub server_kexinit: &'a [u8],
}

/// The result of a key exchange, before the check of the host key.
pub struct Exchange {
    /// K_S: the host key that the host sent.
    pub host_key: Vec<u8>,
    /// The signature of the host over H.
    pub signature: Vec<u8>,
    /// H
    pub exchange_hash: Vec<u8>,
    /// The method of the exchange.
    pub method: KexMethod,
    /// K, encoded as an `mpint` or, for the hybrid method, as a `string`. Overwritten when the value is freed.
    shared: Zeroizing<Vec<u8>>,
    hash: Hash,
}

impl std::fmt::Debug for Exchange {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Exchange").field("hash", &self.hash).finish_non_exhaustive()
    }
}

/// Read `SSH_MSG_KEX_ECDH_REPLY` and compute H (RFC 5656 4, RFC 8731 3).
pub fn exchange(ephemeral: Ephemeral, reply: &[u8], t: &Transcript<'_>) -> Result<Exchange, KexError> {
    let mut r = Reader::new(reply);
    if r.u8()? != MSG_KEX_ECDH_REPLY {
        return Err(KexError::Protocol("expected SSH_MSG_KEX_ECDH_REPLY"));
    }
    let host_key = r.string()?.to_vec();
    let server_public = r.string()?.to_vec();
    let signature = r.string()?.to_vec();
    r.finish()?;
    let hash = ephemeral.hash();
    let method = ephemeral.method();
    let client_public = ephemeral.public.clone();
    let shared = Zeroizing::new(ephemeral.shared(&server_public)?);
    let mut w = Writer::new();
    w.string(t.client_version).string(t.server_version);
    w.string(t.client_kexinit).string(t.server_kexinit);
    w.string(&host_key).string(&client_public).string(&server_public);
    w.raw(&shared);
    let exchange_hash = hash.of(&w.0);
    // The buffer holds K: overwrite it.
    w.0.zeroize();
    Ok(Exchange { host_key, signature, exchange_hash, method, shared, hash })
}

impl Exchange {
    /// The check of the host key (4.22 connection rule 2): the key MUST be one of the pinned
    /// keys of the host, of the chosen algorithm, and its signature over H MUST verify.
    pub fn check_host(&self, pinned: &[Vec<u8>], algorithm: &str) -> Result<(), KexError> {
        if !pinned.contains(&self.host_key) {
            return Err(KexError::HostKey("the host key is not a pinned key of the host"));
        }
        let key = PublicKey::parse(&self.host_key).map_err(|_| KexError::HostKey("the host key is not valid"))?;
        if !key.algorithms().contains(&algorithm) {
            return Err(KexError::HostKey("the host key is not of the chosen algorithm"));
        }
        let mut r = Reader::new(&self.signature);
        if r.text().ok() != Some(algorithm) {
            return Err(KexError::HostKey("the signature of the host is not of the chosen algorithm"));
        }
        key.verify(&self.signature, &self.exchange_hash)
            .map_err(|_| KexError::HostKey("the signature of the host does not verify"))
    }

    /// The keys of the two directions (RFC 4253, 7.2), with the session identifier of the
    /// connection. Each key is `HASH(K || H || letter || session_id)`, extended as needed.
    pub fn keys(
        &self,
        session_id: &[u8],
        chosen: &Chosen,
    ) -> Result<(cipher::DirectionKey, cipher::DirectionKey), KexError> {
        // Each buffer holds K or a key that comes from it: it is overwritten when it goes out of scope. The buffers have
        // their final size at the start, so a growth leaves no old copy.
        let derive = |letter: u8, len: usize| -> Zeroizing<Vec<u8>> {
            let mut w = Writer(Vec::with_capacity(self.shared.len() + self.exchange_hash.len() + 1 + session_id.len()));
            w.raw(&self.shared).raw(&self.exchange_hash).u8(letter).raw(session_id);
            let input = Zeroizing::new(w.0);
            let mut out = Zeroizing::new(Vec::with_capacity(len + 2 * 64));
            out.extend_from_slice(&Zeroizing::new(self.hash.of(&input)));
            while out.len() < len {
                let mut more = Writer(Vec::with_capacity(self.shared.len() + self.exchange_hash.len() + out.len()));
                more.raw(&self.shared).raw(&self.exchange_hash).raw(&out);
                let more = Zeroizing::new(more.0);
                out.extend_from_slice(&Zeroizing::new(self.hash.of(&more)));
            }
            out.truncate(len);
            out
        };
        let unknown = KexError::Protocol("no common cipher");
        let (out_key_len, out_iv_len) = cipher::key_lengths(&chosen.cipher_out).ok_or(unknown.clone())?;
        let (in_key_len, in_iv_len) = cipher::key_lengths(&chosen.cipher_in).ok_or(unknown.clone())?;
        let (iv_out, iv_in) = (derive(b'A', out_iv_len), derive(b'B', in_iv_len));
        let (key_out, key_in) = (derive(b'C', out_key_len), derive(b'D', in_key_len));
        let sealing = cipher::DirectionKey::new(&chosen.cipher_out, &key_out, &iv_out).ok_or(unknown.clone())?;
        let opening = cipher::DirectionKey::new(&chosen.cipher_in, &key_in, &iv_in).ok_or(unknown)?;
        Ok((sealing, opening))
    }
}

#[cfg(test)]
mod tests;
