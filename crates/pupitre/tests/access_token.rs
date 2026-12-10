// SPDX-License-Identifier: MIT OR Apache-2.0
//! Tests of the identity token (3.4) in the mode `authzen`. Each test names the paragraph that it
//! checks.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod access_support;

use access_support::*;
use procurauth_core::jws::{ed25519_public_pem, sign_compact_text};
use pupitre::access::{Access, AuthzenAccess, Refusal, Subject};
use serde_json::json;

fn auth(access: &AuthzenAccess, text: &str) -> Result<Subject, Refusal> {
    access.authenticate(&[text.as_bytes()])
}

#[test]
fn p3_4_a_good_token_of_each_algorithm_gives_the_subject() {
    let (_pdp, access) = start(|_| Answer::yes());
    assert_eq!(auth(&access, &token(&ed_key(), Some("ed-1"), "alice")).unwrap().as_str(), "alice");
    assert_eq!(auth(&access, &token(&es_key(), Some("es-1"), "key:9b1c")).unwrap().as_str(), "key:9b1c");
}

#[test]
fn p3_4_no_header_or_two_copies_give_401() {
    let (_pdp, access) = start(|_| Answer::yes());
    let t = token(&ed_key(), Some("ed-1"), "alice");
    assert_eq!(access.authenticate(&[]), Err(Refusal::Unauthenticated));
    assert_eq!(access.authenticate(&[t.as_bytes(), t.as_bytes()]), Err(Refusal::Unauthenticated));
}

#[test]
fn p3_4_a_token_that_is_not_text_or_too_large_gives_401() {
    let (_pdp, access) = start(|_| Answer::yes());
    assert_eq!(access.authenticate(&[&[0xff, 0xfe, 0x41]]), Err(Refusal::Unauthenticated));
    let big = "a".repeat(pupitre::access::MAX_TOKEN_BYTES + 1);
    assert_eq!(auth(&access, &big), Err(Refusal::Unauthenticated));
    assert_eq!(auth(&access, ""), Err(Refusal::Unauthenticated));
}

#[test]
fn p3_4_each_claim_check_of_9_4_refuses() {
    let (_pdp, access) = start(|_| Answer::yes());
    let now = now();
    let k = ed_key();
    let bad = |edit: &dyn Fn(&mut serde_json::Value)| {
        let t = token_with(&k, Some("ed-1"), |c| edit(c), "alice");
        assert_eq!(auth(&access, &t), Err(Refusal::Unauthenticated), "{t}");
    };
    bad(&|c| c["iss"] = json!("https://other.example.invalid"));
    bad(&|c| c["aud"] = json!("other"));
    bad(&|c| c["aud"] = json!(["other", "more"]));
    bad(&|c| c["exp"] = json!(now - 1000));
    // The skew is 30 seconds: an `iat` 5 minutes ahead is refused.
    bad(&|c| {
        c["iat"] = json!(now + 300);
        c["exp"] = json!(now + 400);
    });
    // The life is above `max_age` (300 s).
    bad(&|c| c["exp"] = json!(now + 1000));
    bad(&|c| c["nbf"] = json!(now + 600));
    bad(&|c| {
        c.as_object_mut().unwrap().remove("sub");
    });
    bad(&|c| {
        c.as_object_mut().unwrap().remove("iat");
    });
    bad(&|c| c["sub"] = json!(""));
    // `aud` as an array that holds the service id is valid.
    let ok = token_with(&k, Some("ed-1"), |c| c["aud"] = json!(["x", "pupitre"]), "alice");
    assert!(auth(&access, &ok).is_ok());
    // A `nbf` within the skew is valid.
    let ok = token_with(&k, Some("ed-1"), |c| c["nbf"] = json!(now + 10), "alice");
    assert!(auth(&access, &ok).is_ok());
}

#[test]
fn p3_4_the_numbers_of_the_claims_are_integers_with_digits_only() {
    let (_pdp, access) = start(|_| Answer::yes());
    let n = now();
    let header = r#"{"alg":"Ed25519","typ":"JWT","kid":"ed-1"}"#;
    for iat in [format!("{n}.0"), format!("{n}e0"), "-1".to_owned()] {
        let payload = format!(r#"{{"iss":"{ISSUER}","sub":"alice","aud":"{AUDIENCE}","iat":{iat},"exp":{}}}"#, n + 100);
        let t = sign_compact_text(header, &payload, &ed_key());
        assert_eq!(auth(&access, &t), Err(Refusal::Unauthenticated), "{iat}");
    }
    // The same rule for `nbf` (P 9.3).
    let payload =
        format!(r#"{{"iss":"{ISSUER}","sub":"alice","aud":"{AUDIENCE}","iat":{n},"nbf":{n}.0,"exp":{}}}"#, n + 100);
    assert_eq!(auth(&access, &sign_compact_text(header, &payload, &ed_key())), Err(Refusal::Unauthenticated));
}

#[test]
fn p3_4_the_algorithm_the_type_and_the_kid_are_checked() {
    let (_pdp, access) = start(|_| Answer::yes());
    let now = now();
    let claims = format!(r#"{{"iss":"{ISSUER}","sub":"alice","aud":"{AUDIENCE}","iat":{now},"exp":{}}}"#, now + 100);
    for header in [
        r#"{"alg":"none","typ":"JWT","kid":"ed-1"}"#,
        r#"{"alg":"HS256","typ":"JWT","kid":"ed-1"}"#,
        r#"{"alg":"EdDSA","typ":"JWT","kid":"ed-1"}"#,
        r#"{"alg":"Ed25519","typ":"at+jwt","kid":"ed-1"}"#,
        // With two public keys the token MUST have a `kid` of the set.
        r#"{"alg":"Ed25519","typ":"JWT"}"#,
        r#"{"alg":"Ed25519","typ":"JWT","kid":"unknown"}"#,
        // The key of the `kid` is the ES256 key, but the token is signed with the Ed25519 key.
        r#"{"alg":"Ed25519","typ":"JWT","kid":"es-1"}"#,
    ] {
        let t = sign_compact_text(header, &claims, &ed_key());
        assert_eq!(auth(&access, &t), Err(Refusal::Unauthenticated), "{header}");
    }
    // A token that an unknown key signed.
    let other = procurauth_core::jws::SigningKey::from_ed25519_seed(&[1; 32]);
    assert_eq!(auth(&access, &token(&other, Some("ed-1"), "alice")), Err(Refusal::Unauthenticated));
}

#[test]
fn p3_4_with_one_public_key_the_token_can_have_no_kid() {
    let pdp = FakePdp::start(|_| Answer::yes());
    let mut c = config(&pdp.url());
    c.public_keys = ed25519_public_pem(&ed_key().public_key(None)).unwrap();
    let access = AuthzenAccess::new(&c, FULL, 200).unwrap();
    assert_eq!(auth(&access, &token(&ed_key(), None, "alice")).unwrap().as_str(), "alice");
    // A `kid` that is not the thumbprint of the key is refused, and so is a token of another key.
    assert_eq!(auth(&access, &token(&ed_key(), Some("ed-1"), "alice")), Err(Refusal::Unauthenticated));
    let other = procurauth_core::jws::SigningKey::from_ed25519_seed(&[1; 32]);
    assert_eq!(auth(&access, &token(&other, None, "alice")), Err(Refusal::Unauthenticated));
}

#[test]
fn p3_4_the_sub_dash_is_the_subject_of_the_mode_open_and_gives_401() {
    let (_pdp, access) = start(|_| Answer::yes());
    assert_eq!(auth(&access, &token(&ed_key(), Some("ed-1"), "-")), Err(Refusal::Unauthenticated));
    // Another short text is a subject.
    assert_eq!(auth(&access, &token(&ed_key(), Some("ed-1"), "external")).unwrap().as_str(), "external");
}

#[test]
fn p3_4_the_other_headers_are_never_read_so_the_sub_is_only_from_the_values() {
    // The interface gets only the values of the configured header. An empty list is no token.
    let (_pdp, access) = start(|_| Answer::yes());
    assert_eq!(access.token_header(), HEADER);
    assert_eq!(access.authenticate(&[]), Err(Refusal::Unauthenticated));
}
