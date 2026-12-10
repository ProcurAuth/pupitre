// SPDX-License-Identifier: MIT OR Apache-2.0
//! The key exchange: the choice of the algorithms, the strict mode, H and the check of the host
//! key. A test plays the server with `ring`. The exchange with a real OpenSSH server is a Real
//! test of `tests/ci/broker-real.sh`.

use super::*;
use crate::broker::ssh::testserver::{exchange_hash, reply_message, server_values};
use crate::signer::keys::tests::HostPair;
use pupitre_core::run::KexMethod::{
    Curve25519Sha256 as Curve, Curve25519Sha256Libssh as Libssh, EcdhSha2Nistp256 as P256, EcdhSha2Nistp384 as P384,
    Mlkem768X25519Sha256 as Mlkem,
};

const PREFER: KexPolicy = KexPolicy::Prefer;
const REQUIRE: KexPolicy = KexPolicy::Require;

fn server_kexinit(kex: &[&str], host_keys: &[&str], first_follows: bool) -> Vec<u8> {
    let mut w = Writer::new();
    w.u8(MSG_KEXINIT).raw(&[1; 16]);
    w.name_list(kex).name_list(host_keys);
    w.name_list(&["aes128-ctr", "aes256-gcm@openssh.com"]).name_list(&["chacha20-poly1305@openssh.com"]);
    w.name_list(&["hmac-sha2-256"]).name_list(&["hmac-sha2-256"]);
    w.name_list(&["none", "zlib@openssh.com"]).name_list(&["none"]);
    w.name_list(&[]).name_list(&[]);
    w.bool(first_follows).u32(0);
    w.into_bytes()
}

/// The names of the key exchange methods in a `SSH_MSG_KEXINIT` of the broker.
fn offered(kexinit: &[u8]) -> Vec<String> {
    let mut r = Reader::new(kexinit);
    r.u8().unwrap();
    r.take(16).unwrap();
    r.name_list().unwrap().into_iter().map(str::to_string).collect()
}

/// 4.22 item 8: the methods are a closed list in this order. `prefer` offers the whole list, and
/// the name of the strict mode comes after it at the first exchange only.
#[test]
fn p4_22_prefer_offers_the_list_of_item_8_in_order() {
    let first = offered(&client_kexinit(&["ssh-ed25519"], true, PREFER));
    assert_eq!(
        first,
        [
            "mlkem768x25519-sha256",
            "curve25519-sha256",
            "curve25519-sha256@libssh.org",
            "ecdh-sha2-nistp256",
            "ecdh-sha2-nistp384",
            STRICT_CLIENT
        ]
    );
    let again = offered(&client_kexinit(&["ssh-ed25519"], false, PREFER));
    assert_eq!(again, first[..5]);
    assert_eq!(methods(PREFER), [Mlkem, Curve, Libssh, P256, P384]);
}

/// 4.22 "The post-quantum method": with `require` the broker offers only the post-quantum method.
#[test]
fn p4_22_require_offers_only_the_pq_method() {
    assert_eq!(offered(&client_kexinit(&["ssh-ed25519"], true, REQUIRE)), ["mlkem768x25519-sha256", STRICT_CLIENT]);
    assert_eq!(offered(&client_kexinit(&["ssh-ed25519"], false, REQUIRE)), ["mlkem768x25519-sha256"]);
    assert_eq!(methods(REQUIRE), [Mlkem]);
}

#[test]
fn the_choice_follows_the_order_of_the_client() {
    let client = client_kexinit(&["ssh-ed25519"], true, PREFER);
    let server = server_kexinit(
        &["curve25519-sha256", "ecdh-sha2-nistp256", "mlkem768x25519-sha256", STRICT_SERVER],
        &["rsa-sha2-512", "ssh-ed25519"],
        false,
    );
    let chosen = negotiate(&client, &server).unwrap();
    assert_eq!(chosen.kex, Mlkem, "the order of the client counts, not the order of the host");
    assert_eq!(chosen.host_key, "ssh-ed25519");
    assert_eq!(chosen.cipher_out, "aes256-gcm@openssh.com");
    assert_eq!(chosen.cipher_in, "chacha20-poly1305@openssh.com");
    assert!(chosen.strict);
    // A host without the method gets the first classical method of the list of the client.
    let server = server_kexinit(
        &["ecdh-sha2-nistp256", "curve25519-sha256@libssh.org", "curve25519-sha256", STRICT_SERVER],
        &["ssh-ed25519"],
        false,
    );
    assert_eq!(negotiate(&client, &server).unwrap().kex, Curve);
    let server = server_kexinit(&["ecdh-sha2-nistp384", "ecdh-sha2-nistp256", STRICT_SERVER], &["ssh-ed25519"], false);
    assert_eq!(negotiate(&client, &server).unwrap().kex, P256);
}

/// 4.22 last paragraph, 4.28: no common method gives the reason `kex`. With `require`, a host
/// without the post-quantum method has no common method.
#[test]
fn p4_22_a_host_without_the_method_gets_the_reason_kex_with_require() {
    let host_classical =
        server_kexinit(&["curve25519-sha256", "ecdh-sha2-nistp256", STRICT_SERVER], &["ssh-ed25519"], false);
    let require = client_kexinit(&["ssh-ed25519"], true, REQUIRE);
    assert!(matches!(negotiate(&require, &host_classical), Err(KexError::NoMethod(_))));
    let prefer = client_kexinit(&["ssh-ed25519"], true, PREFER);
    assert_eq!(negotiate(&prefer, &host_classical).unwrap().kex, Curve);
    // A host with none of the five methods has no common method with `prefer` either.
    let host_old = server_kexinit(
        &["diffie-hellman-group14-sha256", "sntrup761x25519-sha512", STRICT_SERVER],
        &["ssh-ed25519"],
        false,
    );
    assert!(matches!(negotiate(&prefer, &host_old), Err(KexError::NoMethod(_))));
    // A host with the method gets it with `require`.
    let host_pq =
        server_kexinit(&["mlkem768x25519-sha256", "curve25519-sha256", STRICT_SERVER], &["ssh-ed25519"], false);
    assert_eq!(negotiate(&require, &host_pq).unwrap().kex, Mlkem);
    // The error maps to the reason `kex`, and the other failures do not.
    assert!(matches!(ConnectErrorOf::from(KexError::NoMethod("x")), ConnectErrorOf::Kex));
    assert!(matches!(ConnectErrorOf::from(KexError::Protocol("x")), ConnectErrorOf::Connect));
    assert!(matches!(ConnectErrorOf::from(KexError::HostKey("x")), ConnectErrorOf::HostKey));
}

/// The kind of a `ConnectError`, for the test above.
enum ConnectErrorOf {
    Kex,
    Connect,
    HostKey,
}

impl From<KexError> for ConnectErrorOf {
    fn from(e: KexError) -> ConnectErrorOf {
        match crate::broker::ssh::conn::ConnectError::from(e) {
            crate::broker::ssh::conn::ConnectError::Kex(_) => ConnectErrorOf::Kex,
            crate::broker::ssh::conn::ConnectError::Connect(_) => ConnectErrorOf::Connect,
            crate::broker::ssh::conn::ConnectError::HostKey(_) => ConnectErrorOf::HostKey,
            crate::broker::ssh::conn::ConnectError::Auth(_)
            | crate::broker::ssh::conn::ConnectError::Limit(_)
            | crate::broker::ssh::conn::ConnectError::Timeout(_) => {
                unreachable!("no key exchange error is an auth, limit or timeout error")
            }
        }
    }
}

#[test]
fn the_strict_mode_needs_both_names() {
    let client = client_kexinit(&["ssh-ed25519"], true, PREFER);
    let server = server_kexinit(&["curve25519-sha256"], &["ssh-ed25519"], false);
    assert!(!negotiate(&client, &server).unwrap().strict);
    // A rekey of the client does not give the name again (OpenSSH 1.10 of PROTOCOL).
    let again = client_kexinit(&["ssh-ed25519"], false, PREFER);
    assert!(!String::from_utf8_lossy(&again).contains(STRICT_CLIENT));
}

#[test]
fn a_host_with_no_pinned_algorithm_or_a_guess_is_refused() {
    let client = client_kexinit(&["ssh-ed25519"], true, PREFER);
    let server = server_kexinit(&["curve25519-sha256", STRICT_SERVER], &["rsa-sha2-512", "ecdsa-sha2-nistp256"], false);
    assert!(matches!(negotiate(&client, &server), Err(KexError::HostKey(_))));
    let server = server_kexinit(&["curve25519-sha256", STRICT_SERVER], &["ssh-ed25519"], true);
    assert!(matches!(negotiate(&client, &server), Err(KexError::Protocol(_))));
    // Only the names of the strict mode in common is no method: the reason is `kex` (4.22).
    let server = server_kexinit(&[STRICT_CLIENT, "sntrup761x25519-sha512"], &["ssh-ed25519"], false);
    assert!(matches!(negotiate(&client, &server), Err(KexError::NoMethod(_))));
    // No common cipher.
    let mut w = Writer::new();
    w.u8(MSG_KEXINIT).raw(&[1; 16]).name_list(&["curve25519-sha256"]).name_list(&["ssh-ed25519"]);
    w.name_list(&["aes128-ctr"]).name_list(&["aes128-ctr"]).name_list(&["x"]).name_list(&["x"]);
    w.name_list(&["none"]).name_list(&["none"]).name_list(&[]).name_list(&[]).bool(false).u32(0);
    assert!(matches!(negotiate(&client, &w.0), Err(KexError::Protocol(_))));
}

/// The server side of one exchange, from the test server: its ephemeral key, K and H. Both sides
/// find the same H, and the client accepts only the pinned key with a valid signature. For the
/// hybrid method the server uses the encapsulation of the crate `ml-kem` and builds K by its own
/// lines, so the test does not use the code of `hybrid.rs` for K.
fn play_server(
    method: KexMethod,
    host: &HostPair,
    client_init: &[u8],
    t: &Transcript<'_>,
    sign_other: bool,
) -> Vec<u8> {
    let mut r = Reader::new(client_init);
    assert_eq!(r.u8().unwrap(), MSG_KEX_ECDH_INIT);
    let q_c = r.string().unwrap().to_vec();
    r.finish().unwrap();
    let (q_s, k) = server_values(method, &q_c, None);
    let h = exchange_hash(
        method,
        (t.client_version, t.server_version),
        (t.client_kexinit, t.server_kexinit),
        &host.blob(),
        &q_c,
        &q_s,
        &k,
    );
    reply_message(host, &q_s, &h, sign_other)
}

#[test]
fn both_sides_find_one_exchange_hash_and_the_pinned_key_passes() {
    let host = HostPair::new();
    let t = Transcript {
        client_version: b"SSH-2.0-a",
        server_version: b"SSH-2.0-b",
        client_kexinit: b"ic",
        server_kexinit: b"is",
    };
    let chosen = Chosen {
        kex: Curve,
        host_key: "ssh-ed25519".into(),
        cipher_out: "chacha20-poly1305@openssh.com".into(),
        cipher_in: "aes256-gcm@openssh.com".into(),
        strict: true,
    };
    for method in KexMethod::ALL.iter().copied() {
        let e = Ephemeral::new(method).unwrap();
        assert_eq!(e.method(), method);
        let reply = play_server(method, &host, &e.init_message(), &t, false);
        let x = exchange(e, &reply, &t).unwrap();
        x.check_host(&[host.blob()], "ssh-ed25519").unwrap();
        assert_eq!(x.method, method);
        let expected = if method == P384 { 48 } else { 32 };
        assert_eq!(x.exchange_hash.len(), expected, "{method}");
        // The two directions get keys of their ciphers.
        let (mut out, mut inn) = x.keys(&x.exchange_hash, &chosen).unwrap();
        let sealed = out.seal(3, b"payload");
        assert!(!sealed.windows(7).any(|w| w == b"payload"));
        let _ = &mut inn;
    }
}

#[test]
fn an_unpinned_key_or_a_wrong_signature_is_refused() {
    let host = HostPair::new();
    let stranger = HostPair::new();
    let t =
        Transcript { client_version: b"V_C", server_version: b"V_S", client_kexinit: b"I_C", server_kexinit: b"I_S" };
    let e = Ephemeral::new(Curve).unwrap();
    let reply = play_server(Curve, &stranger, &e.init_message(), &t, false);
    let x = exchange(e, &reply, &t).unwrap();
    assert!(matches!(x.check_host(&[host.blob()], "ssh-ed25519"), Err(KexError::HostKey(_))));
    // The key of a pinned line of another type: not the chosen algorithm.
    assert!(matches!(x.check_host(&[stranger.blob()], "rsa-sha2-512"), Err(KexError::HostKey(_))));
    let e = Ephemeral::new(Curve).unwrap();
    let reply = play_server(Curve, &host, &e.init_message(), &t, true);
    let x = exchange(e, &reply, &t).unwrap();
    assert!(matches!(x.check_host(&[host.blob()], "ssh-ed25519"), Err(KexError::HostKey(_))));
}

#[test]
fn a_public_key_of_zeros_is_refused() {
    let e = Ephemeral::new(Curve).unwrap();
    let mut reply = Writer::new();
    reply.u8(MSG_KEX_ECDH_REPLY).string(b"k").string(&[0; 32]).string(b"s");
    let t = Transcript { client_version: b"a", server_version: b"b", client_kexinit: b"c", server_kexinit: b"d" };
    assert!(matches!(exchange(e, &reply.0, &t), Err(KexError::Protocol(_))));
}

/// The derivation of RFC 4253 7.2 against a direct computation of the same formula.
#[test]
fn the_derivation_extends_the_key() {
    let host = HostPair::new();
    let t = Transcript { client_version: b"a", server_version: b"b", client_kexinit: b"c", server_kexinit: b"d" };
    let e = Ephemeral::new(Curve).unwrap();
    let reply = play_server(Curve, &host, &e.init_message(), &t, false);
    let x = exchange(e, &reply, &t).unwrap();
    let chosen = Chosen {
        kex: Curve,
        host_key: String::new(),
        cipher_out: "chacha20-poly1305@openssh.com".into(),
        cipher_in: "chacha20-poly1305@openssh.com".into(),
        strict: true,
    };
    // The key of 64 bytes from C: K1 || HASH(K || H || K1).
    let mut w = Writer::new();
    w.raw(&x.shared).raw(&x.exchange_hash).u8(b'C').raw(b"sid");
    let k1 = Hash::Sha256.of(&w.0);
    let mut w = Writer::new();
    w.raw(&x.shared).raw(&x.exchange_hash).raw(&k1);
    let k2 = Hash::Sha256.of(&w.0);
    let mut expected = k1.clone();
    expected.extend(k2);
    let mut ours = cipher::DirectionKey::new("chacha20-poly1305@openssh.com", &expected, &[]).unwrap();
    let (mut sealing, _) = x.keys(b"sid", &chosen).unwrap();
    assert_eq!(sealing.seal(5, b"same"), ours.seal(5, b"same"));
}
