// SPDX-License-Identifier: MIT OR Apache-2.0
//! The names and the ids of 2.1: each rule of the table, its examples and its edges.

use pupitre_core::folder::model::{GroupName, HostName, InventoryName, RelPath, StoredKeyName, VolumeId};
use pupitre_core::ids::RunId;

fn ok<E: std::fmt::Debug>(r: Result<impl Sized, E>, text: &str) {
    assert!(r.is_ok(), "{text:?} must be valid: {:?}", r.err());
}

fn bad<T: std::fmt::Debug, E>(r: Result<T, E>, text: &str) {
    assert!(r.is_err(), "{text:?} must be refused, found {:?}", r.ok());
}

#[test]
fn p2_1_a_volume_id_has_lower_case_letters_digits_and_hyphens() {
    for text in ["ops", "a", "0", "a-b", "a0-9-z", &"a".repeat(63)] {
        ok(VolumeId::parse(text), text);
    }
    for text in ["", "-a", "A", "a_b", "a.b", "a b", "é", &"a".repeat(64)] {
        bad(VolumeId::parse(text), text);
    }
}

#[test]
fn p2_1_an_inventory_name_starts_with_a_letter_or_a_digit() {
    for text in ["production", "P1", "9", "a.b_c-d", &"a".repeat(64)] {
        ok(InventoryName::parse(text), text);
    }
    for text in ["", ".a", "_a", "-a", "a b", "a/b", "a+b", &"a".repeat(65)] {
        bad(InventoryName::parse(text), text);
    }
}

#[test]
fn p2_1_a_host_name_is_not_all_or_ungrouped() {
    for text in ["web-01.example.test", "w", "9", "A.b_c-d", &"a".repeat(100), "all2", "ungrouped1", "All"] {
        ok(HostName::parse(text), text);
    }
    for text in ["", "all", "ungrouped", "_a", ".a", "-a", "a b", "a:22", "a[1:2]", &"a".repeat(101)] {
        bad(HostName::parse(text), text);
    }
}

#[test]
fn p2_1_a_group_name_can_be_all_or_ungrouped() {
    for text in ["web_servers", "_a", "all", "ungrouped", "a-b", "A9", &"a".repeat(100)] {
        ok(GroupName::parse(text), text);
    }
    for text in ["", "-a", "a.b", "a b", "a:b", "a[0]", &"a".repeat(101)] {
        bad(GroupName::parse(text), text);
    }
}

#[test]
fn p2_1_a_stored_key_name_follows_its_rule() {
    for text in ["deploy-key", "k", "K.1_2", &"k".repeat(64)] {
        ok(StoredKeyName::parse(text), text);
    }
    for text in ["", "-k", "_k", ".k", "k k", &"k".repeat(65)] {
        bad(StoredKeyName::parse(text), text);
    }
}

#[test]
fn p2_1_a_path_segment_follows_its_rule() {
    for text in ["main.yml", "_a", "a+b@c=d-e", "9", &"a".repeat(128), "roles/app/tasks/main.yml"] {
        ok(RelPath::parse(text, 16), text);
    }
    for text in ["", "a b", "a/é", "-a", ".a", "a/.b", "a/..", "a/./b", "a//b", "/a", "a/", "a\\b", &"a".repeat(129)] {
        bad(RelPath::parse(text, 16), text);
    }
}

#[test]
fn p2_1_a_path_has_1_to_the_depth_limit_segments_and_1024_bytes_at_most() {
    ok(RelPath::parse("a", 1), "a");
    bad(RelPath::parse("a/b", 1), "a/b");
    let twelve = ["a"; 12].join("/");
    ok(RelPath::parse(&twelve, 12), &twelve);
    bad(RelPath::parse(&format!("{twelve}/a"), 12), "13 segments");
    // 8 segments of 127 characters and 7 slashes: 1023 bytes. One more character: 1024 bytes.
    let mut segments = vec!["a".repeat(127); 8];
    let text = segments.join("/");
    assert_eq!(text.len(), 1023);
    ok(RelPath::parse(&text, 16), "1023 bytes");
    segments[7].push('a');
    let text = segments.join("/");
    assert_eq!(text.len(), 1024);
    ok(RelPath::parse(&text, 16), "1024 bytes");
    segments[6].push('a');
    let text = segments.join("/");
    assert_eq!(text.len(), 1025);
    bad(RelPath::parse(&text, 16), "1025 bytes");
}

#[test]
fn p2_1_a_name_that_breaks_its_rule_gives_an_error_with_the_name_the_rule_and_the_value() {
    let error = HostName::parse("all").unwrap_err();
    assert_eq!(error.what, "a host name");
    assert!(error.rule.contains("ungrouped"));
    assert_eq!(error.found, "\"all\"");
    let message = error.to_string();
    assert!(message.contains("a host name") && message.contains("\"all\""), "{message}");
    let error = RelPath::parse("a b", 12).unwrap_err();
    assert_eq!(error.what, "a path");
    assert_eq!(error.found, "\"a b\"");
}

#[test]
fn p2_1_a_name_is_never_changed_to_make_it_fit() {
    // The parser keeps the text as it is, or it refuses it: no trim, no case change.
    assert_eq!(HostName::parse("Web-01").unwrap().as_str(), "Web-01");
    assert!(HostName::parse(" web").is_err());
    assert!(HostName::parse("web ").is_err());
    assert!(VolumeId::parse("OPS").is_err());
    assert_eq!(GroupName::parse("Web_Servers").unwrap().to_string(), "Web_Servers");
}

#[test]
fn p2_1_a_path_never_holds_dot_dot_and_no_segment_starts_with_a_dot() {
    for text in [".history/a/1.bin", ".git/config", "a/.hidden", "a/../b", "..", "."] {
        bad(RelPath::parse(text, 16), text);
    }
}

#[test]
fn p2_1_a_run_id_is_a_uuid_version_7_in_lower_case() {
    let id = "0193a1f2-7c4e-7d10-8a3b-5c2e9f0d1a42";
    assert_eq!(RunId::parse(id).unwrap().to_string(), id);
    for text in [
        "",
        "0193A1F2-7C4E-7D10-8A3B-5C2E9F0D1A42",
        "0193a1f2-7c4e-4d10-8a3b-5c2e9f0d1a42",
        "0193a1f2-7c4e-7d10-0a3b-5c2e9f0d1a42",
        "0193a1f27c4e7d108a3b5c2e9f0d1a42",
        "0193a1f2-7c4e-7d10-8a3b-5c2e9f0d1a4",
        "0193a1f2-7c4e-7d10-8a3b-5c2e9f0d1a4g",
        "{0193a1f2-7c4e-7d10-8a3b-5c2e9f0d1a42}",
    ] {
        bad(RunId::parse(text), text);
    }
}
