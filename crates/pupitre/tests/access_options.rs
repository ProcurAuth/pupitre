// SPDX-License-Identifier: MIT OR Apache-2.0
//! Tests of the options route as a function (3.16): the query, the display questions, the order,
//! the search, the limit, the budget and the cursor.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod access_support;

use access_support::*;
use pupitre::access::options::{
    OptionsError, OptionsSettings, OptionsTree, make_cursor, options_route, parse_query, seal_cursor,
};
use pupitre::access::{AnyAccess, AuthzenAccess, OpenAccess, Subject};
use pupitre_core::action::NodeType;
use pupitre_core::json::to_compact;
use pupitre_store::mac::{DerivedKey, DerivedKeys, SecretKey};
use serde_json::{Value, json};

/// A tree with the volume `main`. The order of the children is not the byte order on purpose.
struct Tree {
    inventories: Vec<String>,
    playbooks: Vec<String>,
}

impl Tree {
    fn small() -> Tree {
        let names = |l: &[&str]| l.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        Tree {
            inventories: names(&["staging", "production", "dev"]),
            playbooks: names(&["site.yml", "deploy/app.yml", "backup.yml"]),
        }
    }

    fn many(count: usize) -> Tree {
        Tree { inventories: (0..count).map(|i| format!("e{i:02}")).collect(), playbooks: Vec::new() }
    }
}

impl OptionsTree for Tree {
    fn volume(&self) -> String {
        "main".to_owned()
    }
    fn inventories(&self) -> Vec<String> {
        self.inventories.clone()
    }
    fn playbooks(&self) -> Vec<String> {
        self.playbooks.clone()
    }
}

fn cursor_key() -> DerivedKey {
    DerivedKeys::derive(&SecretKey::from_bytes([0x5a; 32])).cursor
}

fn other_key() -> DerivedKey {
    DerivedKeys::derive(&SecretKey::from_bytes([0xab; 32])).cursor
}

const SETTINGS: OptionsSettings = OptionsSettings {
    runner_enabled: true,
    server_key_store: true,
    read_only: false,
    max_questions: 200,
    page_items: 50,
};

/// The query of the inventories of the volume.
const INV: &str = "parent=volume%3Amain&type=inventory";
/// The query of the playbooks of the inventory `production`.
const PB: &str = "parent=volume%3Amain%2Finventory%3Aproduction&type=playbook";

fn start(
    policy: impl Fn(&access_support::Question) -> Answer + Send + Sync + 'static,
) -> (FakePdp, AnyAccess, Subject) {
    let pdp = FakePdp::start(policy);
    let access = AuthzenAccess::new(&config(&pdp.url()), FULL, 200).unwrap();
    let s = subject(&access, "alice");
    (pdp, AnyAccess::Authzen(Box::new(access)), s)
}

async fn route(access: &AnyAccess, subject: &Subject, query: &str, tree: &Tree) -> Result<Value, OptionsError> {
    route_with(access, subject, query, tree, &SETTINGS).await
}

async fn route_with(
    access: &AnyAccess,
    subject: &Subject,
    query: &str,
    tree: &Tree,
    settings: &OptionsSettings,
) -> Result<Value, OptionsError> {
    options_route(access, subject, query, tree, settings, &cursor_key())
        .await
        .map(|j| serde_json::from_slice(&to_compact(&j)).unwrap())
}

fn ids(answer: &Value) -> Vec<String> {
    answer["items"].as_array().unwrap().iter().map(|i| i["id"].as_str().unwrap().to_owned()).collect()
}

fn invalid<T: std::fmt::Debug>(result: Result<T, OptionsError>) -> String {
    match result {
        Err(OptionsError::InvalidRequest(text)) => text,
        other => panic!("expected an invalid request, found {other:?}"),
    }
}

/// The subject sees the volume and the children whose id ends with a text of `visible`.
fn sees(visible: &'static [&'static str]) -> impl Fn(&access_support::Question) -> Answer + Send + Sync + 'static {
    move |q| {
        let node = q.resource.rsplit('/').next().unwrap_or("");
        if q.resource.ends_with("volume:main") || visible.iter().any(|v| node.ends_with(v)) {
            Answer::yes()
        } else {
            Answer::no()
        }
    }
}

// ---- The answer ------------------------------------------------------------------------------

#[tokio::test]
async fn p3_16_the_first_level_lists_the_volume() {
    let (_pdp, access, s) = start(|_| Answer::yes());
    let answer = route(&access, &s, "type=volume", &Tree::small()).await.unwrap();
    assert_eq!(answer, json!({"items": [{"has_children": true, "id": "main", "label": "main"}], "next": null}));
}

#[tokio::test]
async fn p3_16_the_inventories_are_in_the_byte_order_of_the_id() {
    let (_pdp, access, s) = start(|_| Answer::yes());
    let answer = route(&access, &s, INV, &Tree::small()).await.unwrap();
    assert_eq!(ids(&answer), ["dev", "production", "staging"]);
    assert_eq!(answer["next"], Value::Null);
    assert_eq!(answer["items"][1], json!({"has_children": true, "id": "production", "label": "production"}));
}

#[tokio::test]
async fn p3_16_the_playbooks_of_the_volume_with_their_path_as_id_and_label() {
    let (_pdp, access, s) = start(|_| Answer::yes());
    let answer = route(&access, &s, PB, &Tree::small()).await.unwrap();
    assert_eq!(ids(&answer), ["backup.yml", "deploy/app.yml", "site.yml"]);
    assert_eq!(answer["items"][1], json!({"has_children": false, "id": "deploy/app.yml", "label": "deploy/app.yml"}));
}

#[tokio::test]
async fn p3_16_the_compact_bytes_of_the_answer() {
    let (_pdp, access, s) = start(|_| Answer::yes());
    let answer = options_route(
        &access,
        &s,
        "parent=volume%3Amain&type=inventory&limit=1",
        &Tree::small(),
        &SETTINGS,
        &cursor_key(),
    )
    .await
    .unwrap();
    let text = String::from_utf8(to_compact(&answer)).unwrap();
    assert!(text.starts_with(r#"{"items":[{"has_children":true,"id":"dev","label":"dev"}],"next":""#), "{text}");
}

#[tokio::test]
async fn p3_16_a_parent_that_does_not_exist_gives_no_item() {
    let (_pdp, access, s) = start(|_| Answer::yes());
    let tree = Tree::small();
    let empty = json!({"items": [], "next": null});
    assert_eq!(route(&access, &s, "parent=volume%3Aghost&type=inventory", &tree).await.unwrap(), empty);
    assert_eq!(
        route(&access, &s, "parent=volume%3Amain%2Finventory%3Aghost&type=playbook", &tree).await.unwrap(),
        empty
    );
}

#[tokio::test]
async fn p3_16_only_the_children_that_the_subject_can_see_are_listed() {
    let (pdp, access, s) = start(sees(&["production"]));
    let answer = route(&access, &s, INV, &Tree::small()).await.unwrap();
    assert_eq!(ids(&answer), ["production"]);
    assert_eq!(answer["next"], Value::Null);
    // Each question has the match `subtree` and no usage.
    assert!(pdp.questions().iter().all(|q| q.match_mode == "subtree" && !q.usage));
}

#[tokio::test]
async fn p3_16_each_child_is_asked_with_the_published_actions_in_the_order_of_3_9() {
    // The parent is visible (3.16, last rule), the inventories are not.
    let (pdp, access, s) = start(|q| if q.resource.ends_with("volume:main") { Answer::yes() } else { Answer::no() });
    let answer = route(&access, &s, "parent=volume%3Amain&type=inventory&limit=1", &Tree::small()).await.unwrap();
    assert!(ids(&answer).is_empty());
    let asked: Vec<String> =
        pdp.questions().iter().filter(|q| q.resource.ends_with("inventory:dev")).map(|q| q.action.clone()).collect();
    assert_eq!(asked, ["file.read", "file.write", "run.check", "run.apply"]);
    // The question of a playbook lists only the actions of its type.
    pdp.clear();
    let (pdp, access, s) =
        start(|q| if q.resource.ends_with("inventory:production") { Answer::yes() } else { Answer::no() });
    let answer = route(&access, &s, PB, &Tree::small()).await.unwrap();
    assert!(ids(&answer).is_empty());
    let asked: Vec<String> = pdp
        .questions()
        .iter()
        .filter(|q| q.resource.ends_with("playbook:backup.yml"))
        .map(|q| q.action.clone())
        .collect();
    assert_eq!(asked, ["run.check", "run.apply"]);
}

#[tokio::test]
async fn p3_16_without_the_runner_only_the_file_actions_are_asked() {
    let (pdp, access, s) = start(|q| if q.resource.ends_with("volume:main") { Answer::yes() } else { Answer::no() });
    let settings = OptionsSettings { runner_enabled: false, server_key_store: false, ..SETTINGS };
    route_with(&access, &s, "parent=volume%3Amain&type=inventory&limit=1", &Tree::small(), &settings).await.unwrap();
    let asked: Vec<String> =
        pdp.questions().iter().filter(|q| q.resource.ends_with("inventory:dev")).map(|q| q.action.clone()).collect();
    assert_eq!(asked, ["file.read", "file.write"]);
}

#[tokio::test]
async fn p3_15_a_read_only_store_asks_no_file_write_for_a_volume_or_an_inventory() {
    let pdp = FakePdp::start(|q| if q.resource.ends_with("volume:main") { Answer::yes() } else { Answer::no() });
    let facts = pupitre::access::DocumentFacts { read_only: true, ..FULL };
    let authzen = AuthzenAccess::new(&config(&pdp.url()), facts, 200).unwrap();
    let s = subject(&authzen, "alice");
    let access = AnyAccess::Authzen(Box::new(authzen));
    let settings = OptionsSettings { read_only: true, ..SETTINGS };
    route_with(&access, &s, "parent=volume%3Amain&type=inventory&limit=1", &Tree::small(), &settings).await.unwrap();
    let asked: Vec<String> =
        pdp.questions().iter().filter(|q| q.resource.ends_with("inventory:dev")).map(|q| q.action.clone()).collect();
    assert_eq!(asked, ["file.read", "run.check", "run.apply"]);
    let asked: Vec<String> = pdp.questions().iter().map(|q| q.action.clone()).collect();
    assert!(!asked.iter().any(|a| a == "file.write"), "{asked:?}");
}

#[tokio::test]
async fn p3_16_the_mode_open_lists_everything_and_asks_nothing() {
    let access = AnyAccess::Open(OpenAccess);
    let answer = route(&access, &Subject::anonymous(), INV, &Tree::small()).await.unwrap();
    assert_eq!(ids(&answer), ["dev", "production", "staging"]);
}

#[tokio::test]
async fn p3_16_a_failure_of_the_pdp_gives_an_error_never_an_empty_list() {
    let (pdp, access, s) = start(|_| Answer::yes());
    pdp.set_mode(Mode::Status(500));
    assert_eq!(route(&access, &s, "type=volume", &Tree::small()).await, Err(OptionsError::PdpUnavailable));
    assert_eq!(route(&access, &s, INV, &Tree::small()).await, Err(OptionsError::PdpUnavailable));
    pdp.set_mode(Mode::Garbage);
    assert_eq!(route(&access, &s, INV, &Tree::small()).await, Err(OptionsError::PdpUnavailable));
}

#[tokio::test]
async fn p3_16_a_hidden_parent_gives_the_answer_of_a_parent_that_does_not_exist() {
    // The volume is hidden. The answer for `main` and for `ghost` are the same bytes.
    let (_pdp, access, s) = start(|_| Answer::no());
    let tree = Tree::small();
    let hidden = route(&access, &s, INV, &tree).await.unwrap();
    let missing = route(&access, &s, "parent=volume%3Aghost&type=inventory", &tree).await.unwrap();
    assert_eq!(hidden, json!({"items": [], "next": null}));
    assert_eq!(hidden, missing);
}

// ---- The query -------------------------------------------------------------------------------

#[tokio::test]
async fn p3_16_the_rules_of_the_query_string() {
    let (_pdp, access, s) = start(|_| Answer::yes());
    let tree = Tree::small();
    // No `type`.
    assert!(invalid(route(&access, &s, "", &tree).await).contains("`type`"));
    assert!(invalid(route(&access, &s, "limit=3", &tree).await).contains("`type`"));
    // A parameter two times.
    assert!(invalid(route(&access, &s, "type=volume&type=volume", &tree).await).contains("more than one time"));
    assert!(invalid(route(&access, &s, "type=volume&q=a&q=b", &tree).await).contains("`q`"));
    // The type is not the type of the children of the parent.
    assert!(invalid(route(&access, &s, "type=inventory", &tree).await).contains("`type`"));
    assert!(invalid(route(&access, &s, "parent=volume%3Amain&type=playbook", &tree).await).contains("`type`"));
    assert!(invalid(route(&access, &s, "parent=volume%3Amain&type=volume", &tree).await).contains("`type`"));
    assert!(invalid(route(&access, &s, &format!("{PB}&type=inventory"), &tree).await).contains("`type`"));
    assert!(invalid(route(&access, &s, "type=service", &tree).await).contains("`type`"));
    assert!(invalid(route(&access, &s, "type=host", &tree).await).contains("`type`"));
    // A parent that is a playbook has no children.
    assert!(
        invalid(
            route(
                &access,
                &s,
                "parent=volume%3Amain%2Finventory%3Aproduction%2Fplaybook%3Asite.yml&type=playbook",
                &tree
            )
            .await
        )
        .contains("`parent`")
    );
    // An unknown parameter has no effect.
    let ok = route(&access, &s, &format!("{INV}&colour=red&limit=1"), &tree).await.unwrap();
    assert_eq!(ids(&ok), ["dev"]);
}

#[tokio::test]
async fn p3_16_each_percent_escape_is_decoded_one_time_and_a_plus_is_not_a_space() {
    let (_pdp, access, s) = start(|_| Answer::yes());
    let mut tree = Tree::small();
    // The parent with its separators encoded (the form of P 5.7).
    assert!(route(&access, &s, INV, &tree).await.is_ok());
    // A colon that the caller did not encode, a lower-case escape, a bad escape and a raw plus.
    for bad in [
        "parent=volume:main&type=inventory",
        "parent=volume%3amain&type=inventory",
        "parent=volume%3&type=inventory",
        "parent=volume%ZZmain&type=inventory",
        "type=volume&q=a+b",
        "type=volume&q=%C3%28",
    ] {
        invalid(route(&access, &s, bad, &tree).await);
    }
    // A search with an encoded space and an encoded plus, on playbook paths.
    tree.playbooks.push("a+b.yml".to_owned());
    tree.playbooks.push("a b.yml".to_owned());
    assert_eq!(ids(&route(&access, &s, &format!("{PB}&q=a%2Bb"), &tree).await.unwrap()), ["a+b.yml"]);
    assert_eq!(ids(&route(&access, &s, &format!("{PB}&q=a%20b"), &tree).await.unwrap()), ["a b.yml"]);
    // A parent that is not a node path.
    for bad in [
        "parent=main&type=inventory",
        "parent=inventory%3Aproduction&type=playbook",
        "parent=&type=inventory",
        "parent=volume%3AMain&type=inventory",
        "parent=volume%3Amain%2F&type=inventory",
        "parent=volume%3Amain%2Fplaybook%3Asite.yml&type=playbook",
    ] {
        invalid(route(&access, &s, bad, &tree).await);
    }
}

#[tokio::test]
async fn p3_16_the_search_keeps_the_children_whose_id_or_label_holds_the_text() {
    let (_pdp, access, s) = start(|_| Answer::yes());
    let tree = Tree::small();
    // The id, with no case for ASCII letters.
    assert_eq!(ids(&route(&access, &s, &format!("{INV}&q=PROD"), &tree).await.unwrap()), ["production"]);
    assert_eq!(ids(&route(&access, &s, &format!("{PB}&q=deploy%2FAPP"), &tree).await.unwrap()), ["deploy/app.yml"]);
    assert_eq!(ids(&route(&access, &s, &format!("{INV}&q=zzz"), &tree).await.unwrap()), Vec::<String>::new());
    // 256 bytes are allowed, 257 are not.
    let q256 = "a".repeat(256);
    assert!(route(&access, &s, &format!("{INV}&q={q256}"), &tree).await.is_ok());
    assert!(invalid(route(&access, &s, &format!("{INV}&q={q256}a"), &tree).await).contains("256"));
}

#[tokio::test]
async fn p3_16_the_questions_do_not_depend_on_a_search_that_matches_a_hidden_name() {
    // `production` is hidden. A search that holds its name must not change the questions to the
    // PDP: else the time or the count shows that a hidden name holds the text.
    let tree = Tree::small();
    let mut counts = Vec::new();
    for q in ["production", "PRODUCT", "zzz", "", "staging"] {
        let (pdp, access, s) = start(sees(&["dev", "staging"]));
        let page = route(&access, &s, &format!("{INV}&q={q}"), &tree).await.unwrap();
        let shown = ids(&page);
        assert!(!shown.contains(&"production".to_owned()), "{q}: {shown:?}");
        counts.push((q, pdp.questions().len(), shown));
    }
    let hidden_match = counts[0].1;
    assert!(hidden_match > 0);
    assert_eq!(counts[1].1, hidden_match, "{counts:?}");
    assert_eq!(counts[2].1, hidden_match, "the same count for a search with no match: {counts:?}");
    assert_eq!(counts[3].1, hidden_match, "{counts:?}");
    assert_eq!(counts[4].1, hidden_match, "{counts:?}");
    // The search still keeps only the visible children that hold the text.
    assert_eq!(counts[4].2, ["staging"]);
    assert!(counts[0].2.is_empty() && counts[2].2.is_empty());
}

#[tokio::test]
async fn p3_16_a_search_pages_over_the_visible_children_with_the_cursor() {
    // 10 inventories, the odd ones hidden. The search `e` holds each visible one.
    // With `limit=2` the pages are `e00 e02`, `e04 e06`, `e08`, and a cursor never names a hidden id.
    let tree = Tree::many(10);
    let (_pdp, access, s) = start(|q| {
        if q.resource.ends_with("volume:main") {
            return Answer::yes();
        }
        let id = q.resource.rsplit("inventory:").next().unwrap();
        let n: u32 = id.trim_start_matches('e').parse().unwrap();
        if n.is_multiple_of(2) { Answer::yes() } else { Answer::no() }
    });
    let mut query = format!("{INV}&q=E&limit=2");
    let mut pages = Vec::new();
    loop {
        let page = route(&access, &s, &query, &tree).await.unwrap();
        pages.push(ids(&page));
        match page["next"].as_str() {
            Some(cursor) => query = format!("{INV}&q=E&limit=2&after={cursor}"),
            None => break,
        }
        assert!(pages.len() < 20);
    }
    let all: Vec<String> = pages.concat();
    assert_eq!(all, ["e00", "e02", "e04", "e06", "e08"], "{pages:?}");
    // A search that holds one id: the page holds only it, and the walk goes on over the hidden ones.
    let page = route(&access, &s, &format!("{INV}&q=e04"), &tree).await.unwrap();
    assert_eq!(ids(&page), ["e04"]);
}

#[tokio::test]
async fn p3_16_the_limit_is_from_1_to_the_page_bound_and_is_never_changed() {
    let (_pdp, access, s) = start(|_| Answer::yes());
    let tree = Tree::many(60);
    // Absent: the page bound (50 here).
    let page = route(&access, &s, INV, &tree).await.unwrap();
    assert_eq!(ids(&page).len(), 50);
    assert!(page["next"].is_string());
    assert_eq!(ids(&route(&access, &s, &format!("{INV}&limit=50"), &tree).await.unwrap()).len(), 50);
    assert_eq!(ids(&route(&access, &s, &format!("{INV}&limit=1"), &tree).await.unwrap()), ["e00"]);
    // Above the bound, zero, a sign, a fraction, an empty value and an overflow: 400.
    for bad in ["51", "0", "-1", "+1", "1.5", "", "1e1", "0x10", "99999999999", "4294967296", "01a"] {
        let e = invalid(route(&access, &s, &format!("{INV}&limit={bad}"), &tree).await);
        assert!(e.contains("`limit`"), "{bad}: {e}");
    }
    // The bound of the configuration applies: with a bound of 10, 11 is refused.
    let ten = OptionsSettings { page_items: 10, ..SETTINGS };
    let r = route_with(&access, &s, &format!("{INV}&limit=11"), &tree, &ten).await;
    assert!(invalid(r).contains("1 to 10"));
    let r = route_with(&access, &s, INV, &tree, &ten).await.unwrap();
    assert_eq!(ids(&r).len(), 10);
}

#[test]
fn p3_16_the_query_parser_gives_the_typed_query() {
    let q = parse_query("parent=volume%3Amain&type=inventory&q=re&limit=7", 50, &cursor_key(), &Subject::anonymous())
        .unwrap();
    assert_eq!(q.parent.unwrap().path(), "volume:main");
    assert_eq!(q.child_type, NodeType::Inventory);
    assert_eq!((q.q.as_deref(), q.limit, q.after), (Some("re"), 7, None));
    let q = parse_query(PB, 50, &cursor_key(), &Subject::anonymous()).unwrap();
    assert_eq!(q.parent.unwrap().path(), "volume:main/inventory:production");
    assert_eq!(q.child_type, NodeType::Playbook);
}

// ---- The cursor ------------------------------------------------------------------------------

#[tokio::test]
async fn p3_16_the_pages_follow_one_another_with_the_cursor() {
    let (_pdp, access, s) = start(|_| Answer::yes());
    let tree = Tree::many(7);
    let mut seen = Vec::new();
    let mut query = format!("{INV}&limit=3");
    let mut pages = 0;
    loop {
        let answer = route(&access, &s, &query, &tree).await.unwrap();
        pages += 1;
        seen.extend(ids(&answer));
        match answer["next"].as_str() {
            Some(next) => query = format!("{INV}&limit=3&after={next}"),
            None => break,
        }
    }
    assert_eq!(pages, 3);
    assert_eq!(seen, ["e00", "e01", "e02", "e03", "e04", "e05", "e06"]);
}

#[tokio::test]
async fn p3_16_the_cursor_is_the_text_of_the_specification_and_holds_no_hidden_id() {
    // The subject sees only `e01` and `e05`. Page 1 has `limit=1`.
    let (_pdp, access, s) = start(sees(&["e01", "e05"]));
    let tree = Tree::many(8);
    let page = route(&access, &s, &format!("{INV}&limit=1"), &tree).await.unwrap();
    assert_eq!(ids(&page), ["e01"]);
    let cursor = page["next"].as_str().unwrap();
    // `<type> LF <parent> LF <last shown id> LF <skipped children after it>`, base64url, no padding.
    let key = cursor_key();
    assert_eq!(cursor, make_cursor(&key, &s, NodeType::Inventory, "volume:main", Some("e01"), 0));
    assert!(!cursor.contains('=') && !cursor.contains('+') && !cursor.contains('/'));
    // The page 2 starts after `e01`, then it has `e05` after 3 hidden children.
    let page2 = route(&access, &s, &format!("{INV}&limit=1&after={cursor}"), &tree).await.unwrap();
    assert_eq!(ids(&page2), ["e05"]);
    let cursor2 = page2["next"].as_str().unwrap();
    assert_eq!(cursor2, make_cursor(&key, &s, NodeType::Inventory, "volume:main", Some("e05"), 0));
    // The page 3 has no item and no cursor: `e06` and `e07` are hidden.
    let page3 = route(&access, &s, &format!("{INV}&limit=1&after={cursor2}"), &tree).await.unwrap();
    assert_eq!(page3, json!({"items": [], "next": null}));
    // No cursor holds the id of a hidden child.
    for c in [cursor, cursor2] {
        let decoded = parse_query(&format!("{INV}&after={c}"), 50, &key, &s).unwrap();
        let (id, _) = decoded.after.unwrap();
        assert!(id == "e01" || id == "e05");
    }
}

#[tokio::test]
async fn p3_16_the_cursor_is_the_hmac_of_the_route_the_subject_the_filter_and_the_body() {
    // 5.6: four parts, each with its length as 4 bytes big-endian, and the tag after the body.
    let s = Subject::parse("alice").unwrap();
    let key = cursor_key();
    let body = "inventory\nvolume:main\ne01\n0";
    let mut input = Vec::new();
    for part in [&b"options"[..], b"alice", b"", body.as_bytes()] {
        input.extend_from_slice(&u32::try_from(part.len()).unwrap().to_be_bytes());
        input.extend_from_slice(part);
    }
    let mut sealed = body.as_bytes().to_vec();
    sealed.extend_from_slice(&key.sign(&input));
    let expected: String = {
        const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
        let mut text = String::new();
        for chunk in sealed.chunks(3) {
            let n = chunk.iter().enumerate().fold(0u32, |acc, (i, b)| acc | (u32::from(*b) << (16 - 8 * i)));
            for i in 0..=chunk.len() {
                text.push(char::from(ALPHABET[((n >> (18 - 6 * i)) & 63) as usize]));
            }
        }
        text
    };
    assert_eq!(seal_cursor(&key, &s, body), expected);
    assert_eq!(make_cursor(&key, &s, NodeType::Inventory, "volume:main", Some("e01"), 0), expected);
}

#[tokio::test]
async fn p3_16_a_page_with_no_visible_item_keeps_the_place_and_gives_a_cursor() {
    // 12 children, one seen at the end. A budget of 8 questions examines one hidden child at a time.
    let (_pdp, access, s) = start(sees(&["e11"]));
    let tree = Tree::many(12);
    let small = OptionsSettings { max_questions: 8, ..SETTINGS };
    let mut query = INV.to_owned();
    let mut all = Vec::new();
    let mut requests = 0;
    loop {
        let answer = route_with(&access, &s, &query, &tree, &small).await.unwrap();
        requests += 1;
        all.extend(ids(&answer));
        match answer["next"].as_str() {
            Some(next) => {
                // The cursor of a page with no visible item holds no id of a child.
                query = format!("{INV}&after={next}");
            }
            None => break,
        }
        assert!(requests < 100, "the cursor made no progress");
    }
    assert_eq!(all, ["e11"]);
    // Each request ended at least one child, so there are at most 12 requests.
    assert!(requests <= 12, "{requests}");
    assert!(requests > 1, "the budget never stopped the walk");
}

#[tokio::test]
async fn p3_16_one_request_asks_at_most_the_budget_of_questions() {
    let (pdp, access, s) = start(|q| if q.resource.ends_with("volume:main") { Answer::yes() } else { Answer::no() });
    let tree = Tree::many(30);
    // The least budget is 8: the parent (4) and one child (4).
    for budget in [8u32, 20, 64] {
        pdp.clear();
        let settings = OptionsSettings { max_questions: budget, ..SETTINGS };
        let answer = route_with(&access, &s, INV, &tree, &settings).await.unwrap();
        let asked = u32::try_from(pdp.questions().len()).unwrap();
        assert!(asked <= budget, "{asked} questions with a budget of {budget}");
        assert!(asked > budget - 4, "the walk stopped early: {asked}");
        // The answer can have no item and a cursor.
        assert!(ids(&answer).is_empty());
        assert!(answer["next"].is_string());
    }
}

#[tokio::test]
async fn p3_16_a_budget_that_cannot_end_one_item_fails_closed() {
    // The start refuses such a budget (3.15). If a caller passes it anyway, the route gives 503
    // and never a cursor that repeats the request.
    let (_pdp, access, s) = start(|q| if q.resource.ends_with("volume:main") { Answer::yes() } else { Answer::no() });
    let tiny = OptionsSettings { max_questions: 2, ..SETTINGS };
    let r = route_with(&access, &s, INV, &Tree::many(5), &tiny).await;
    assert_eq!(r, Err(OptionsError::PdpUnavailable));
}

#[tokio::test]
async fn p3_16_a_cursor_that_the_route_did_not_make_for_this_type_and_parent_is_refused() {
    let (_pdp, access, s) = start(|_| Answer::yes());
    let tree = Tree::small();
    let key = cursor_key();
    let own = make_cursor(&key, &s, NodeType::Inventory, "volume:main", Some("dev"), 0);
    assert!(route(&access, &s, &format!("{INV}&after={own}"), &tree).await.is_ok());
    let bad = [
        // Another type or another parent.
        make_cursor(&key, &s, NodeType::Playbook, "volume:main", Some("dev"), 0),
        make_cursor(&key, &s, NodeType::Inventory, "volume:other", Some("dev"), 0),
        make_cursor(&key, &s, NodeType::Inventory, "", Some("dev"), 0),
        // An id that is not an id of the type, a count that is not canonical.
        make_cursor(&key, &s, NodeType::Inventory, "volume:main", Some(".dev"), 0),
        seal_cursor(&key, &s, "inventory\nvolume:main\ndev\n01"),
        seal_cursor(&key, &s, "inventory\nvolume:main\ndev\n-1"),
        seal_cursor(&key, &s, "inventory\nvolume:main\ndev\n"),
        seal_cursor(&key, &s, "inventory\nvolume:main\ndev\n1234567890"),
        seal_cursor(&key, &s, "inventory\nvolume:main\ndev"),
        seal_cursor(&key, &s, "inventory\nvolume:main\ndev\n1\nmore"),
        // A body with no tag, the cursor of another subject, a cursor of another key.
        base64_of("inventory\nvolume:main\ndev\n0".as_bytes()),
        make_cursor(&key, &Subject::anonymous(), NodeType::Inventory, "volume:main", Some("dev"), 0),
        make_cursor(&other_key(), &s, NodeType::Inventory, "volume:main", Some("dev"), 0),
        // Not base64url, padding, not text.
        "not a cursor".to_owned(),
        format!("{own}="),
        "AAAA".to_owned(),
        String::new(),
    ];
    for cursor in bad {
        let encoded: String = cursor
            .bytes()
            .map(|b| {
                if b.is_ascii_alphanumeric() || b == b'-' || b == b'_' {
                    char::from(b).to_string()
                } else {
                    format!("%{b:02X}")
                }
            })
            .collect();
        let e = invalid(route(&access, &s, &format!("{INV}&after={encoded}"), &tree).await);
        assert!(e.contains("`after`"), "{cursor:?}: {e}");
    }
    // A cursor for the playbooks of `production` is not a cursor for the playbooks of `staging`.
    let for_production =
        make_cursor(&key, &s, NodeType::Playbook, "volume:main/inventory:production", Some("a.yml"), 0);
    assert!(route(&access, &s, &format!("{PB}&after={for_production}"), &tree).await.is_ok());
    let staging = "parent=volume%3Amain%2Finventory%3Astaging&type=playbook";
    invalid(route(&access, &s, &format!("{staging}&after={for_production}"), &tree).await);
    // 2,048 bytes are allowed, 2,049 are not.
    let long = "A".repeat(2049);
    assert!(invalid(route(&access, &s, &format!("{INV}&after={long}"), &tree).await).contains("2048"));
}

/// The base64url text of bytes with no padding: a body that carries no tag.
fn base64_of(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut text = String::new();
    for chunk in bytes.chunks(3) {
        let n = chunk.iter().enumerate().fold(0u32, |acc, (i, b)| acc | (u32::from(*b) << (16 - 8 * i)));
        for i in 0..=chunk.len() {
            text.push(char::from(ALPHABET[((n >> (18 - 6 * i)) & 63) as usize]));
        }
    }
    text
}

#[tokio::test]
async fn p3_16_the_walk_skips_what_the_cursor_says_and_filters_with_the_search() {
    let (_pdp, access, s) = start(|_| Answer::yes());
    let tree = Tree::many(10);
    // After `e02` with 2 skipped children: the page starts at `e05`.
    let cursor = make_cursor(&cursor_key(), &s, NodeType::Inventory, "volume:main", Some("e02"), 2);
    let page = route(&access, &s, &format!("{INV}&limit=2&after={cursor}"), &tree).await.unwrap();
    assert_eq!(ids(&page), ["e05", "e06"]);
    // The search applies to the visible children, after the cursor.
    let page = route(&access, &s, &format!("{INV}&q=e01"), &tree).await.unwrap();
    assert_eq!(ids(&page), ["e01"]);
}
