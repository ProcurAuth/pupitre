// SPDX-License-Identifier: MIT OR Apache-2.0
//! The cursor of a list (5.6) is a text that only the server can make. A cursor that a caller forged,
//! or a cursor that another identity, another list or another filter made, is refused. The query
//! of a route (5.3, 5.6) never changes a value.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use pupitre::server::error::Code;
use pupitre::server::query::{
    Cursor, CursorScope, base64url_decode, base64url_encode, integer, page_limit, parse_named, percent_decode,
};
use pupitre_store::mac::{DerivedKey, DerivedKeys, SecretKey};

fn key(byte: u8) -> DerivedKey {
    DerivedKeys::derive(&SecretKey::from_bytes([byte; 32])).cursor
}

fn cursor() -> Cursor {
    Cursor {
        created_at: "2026-12-09T09:10:00.000Z".to_string(),
        id: "0193a1f2-7c4e-7d10-8a3b-5c2e9f0d1a42".to_string(),
    }
}

fn scope<'a>(key: &'a DerivedKey, identity: &'a str, filter: &'a str) -> CursorScope<'a> {
    CursorScope { key, identity, filter }
}

#[test]
fn p5_6_a_cursor_is_the_body_and_the_tag_in_base64url_with_no_padding() {
    let k = key(1);
    let text = cursor().encode("runs", &scope(&k, "alice", "production\nplaybooks/site.yml"));
    assert!(!text.contains('=') && !text.contains('+') && !text.contains('/'));
    let bytes = base64url_decode(&text).unwrap();
    let (body, tag) = bytes.split_at(bytes.len() - 32);
    assert_eq!(
        std::str::from_utf8(body).unwrap(),
        "runs\n2026-12-09T09:10:00.000Z\n0193a1f2-7c4e-7d10-8a3b-5c2e9f0d1a42"
    );
    // The tag is the MAC of four parts, each with its length as 4 bytes big-endian.
    let mut input = Vec::new();
    for part in [&b"runs"[..], b"alice", b"production\nplaybooks/site.yml", body] {
        input.extend_from_slice(&u32::try_from(part.len()).unwrap().to_be_bytes());
        input.extend_from_slice(part);
    }
    assert_eq!(&k.sign(&input)[..], tag);
    // The cursor comes back with the same scope.
    let back = Cursor::decode("runs", &scope(&k, "alice", "production\nplaybooks/site.yml"), &text).unwrap();
    assert_eq!(back, cursor());
}

#[test]
fn p5_6_a_cursor_of_another_identity_list_filter_or_key_is_refused() {
    let k = key(1);
    let text = cursor().encode("runs", &scope(&k, "alice", "f"));
    let refused =
        |s: CursorScope<'_>, list: &str| Cursor::decode(list, &s, &text).unwrap_err().code == Code::BadRequest;
    assert!(refused(scope(&k, "bob", "f"), "runs"), "another identity");
    assert!(refused(scope(&k, "alice", "g"), "runs"), "another filter");
    assert!(refused(scope(&k, "alice", "f"), "other"), "another list");
    let other = key(2);
    assert!(refused(scope(&other, "alice", "f"), "runs"), "another key");
    assert!(Cursor::decode("runs", &scope(&k, "alice", "f"), &text).is_ok());
}

#[test]
fn p5_6_a_forged_or_changed_cursor_is_refused() {
    let k = key(1);
    let s = scope(&k, "alice", "f");
    // A body that the server did not make, with any tag.
    let forged = base64url_encode(b"runs\n2026-12-09T09:10:00.000Z\nzzzz00000000000000000000000000000000");
    assert_eq!(Cursor::decode("runs", &s, &forged).unwrap_err().code, Code::BadRequest);
    // A cursor with a changed body.
    let text = cursor().encode("runs", &s);
    let mut bytes = base64url_decode(&text).unwrap();
    bytes[10] ^= 1;
    assert_eq!(Cursor::decode("runs", &s, &base64url_encode(&bytes)).unwrap_err().code, Code::BadRequest);
    // A cursor with a changed tag, a short cursor, an empty one, and text that is not base64url.
    let mut bytes = base64url_decode(&text).unwrap();
    let last = bytes.len() - 1;
    bytes[last] ^= 1;
    assert!(Cursor::decode("runs", &s, &base64url_encode(&bytes)).is_err());
    for bad in ["", "AAAA", "not base64!", "====", &format!("{text}=")] {
        assert_eq!(Cursor::decode("runs", &s, bad).unwrap_err().code, Code::BadRequest, "{bad:?}");
    }
}

#[test]
fn p5_6_a_cursor_above_1024_bytes_is_refused() {
    let k = key(1);
    let s = scope(&k, "alice", "f");
    let big = Cursor { created_at: "2026-12-09T09:10:00.000Z".to_string(), id: "x".repeat(2000) };
    let text = big.encode("runs", &s);
    assert!(text.len() > 1024);
    assert_eq!(Cursor::decode("runs", &s, &text).unwrap_err().code, Code::BadRequest);
}

#[test]
fn p5_6_the_limit_is_an_integer_from_1_to_the_bound_and_is_never_changed() {
    let q = |v: &str| vec![("limit".to_string(), v.to_string())];
    assert_eq!(page_limit(&[], 100).unwrap(), 100, "absent: the bound");
    assert_eq!(page_limit(&q("1"), 100).unwrap(), 1);
    assert_eq!(page_limit(&q("100"), 100).unwrap(), 100);
    for bad in ["0", "101", "-1", "+1", "01", "1.5", "", "abc", "1 ", "99999999999999999999"] {
        assert_eq!(page_limit(&q(bad), 100).unwrap_err().code, Code::BadRequest, "{bad:?}");
    }
    assert_eq!(integer(&[], "x", 0, 5).unwrap(), None);
}

#[test]
fn p5_3_the_query_names_its_parameters_one_time_each() {
    let ok = parse_named("path=a%2Fb.yml&host=web-01", &["path", "host"]).unwrap();
    assert_eq!(ok, [("path".to_string(), "a/b.yml".to_string()), ("host".to_string(), "web-01".to_string())]);
    assert_eq!(parse_named("", &["path"]).unwrap(), Vec::<(String, String)>::new());
    for bad in ["x=1", "path=a&path=b", "path=%zz", "path=%", "=1", "&", "path=a&&host=b", "path=%C3%28"] {
        assert_eq!(parse_named(bad, &["path", "host"]).unwrap_err().code, Code::BadRequest, "{bad:?}");
    }
    // A plus sign is a plus sign: the server decodes percent escapes only.
    assert_eq!(percent_decode("a+b%20c").as_deref(), Some("a+b c"));
    assert_eq!(percent_decode("%e2%82%ac").as_deref(), Some("\u{20ac}"));
    assert_eq!(percent_decode("%ff"), None);
}
