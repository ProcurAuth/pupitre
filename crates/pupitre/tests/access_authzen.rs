// SPDX-License-Identifier: MIT OR Apache-2.0
//! Tests of the mode `authzen` against a fake PDP on the loopback address. Each test names the
//! paragraph that it checks. This file holds the tests of the action document (3.12) and of the
//! start. The tests of the other rules of part 3 come with the access layer.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod access_support;

use access_support::*;
use pupitre::access::{Access, AnyAccess, AuthzenAccess, DocumentFacts, OpenAccess};

const FULL: DocumentFacts =
    DocumentFacts { runner_enabled: true, server_key_store: true, max_hosts: 100, read_only: false };

fn start(facts: DocumentFacts) -> (FakePdp, AuthzenAccess) {
    let pdp = FakePdp::start(|_| Answer::yes());
    let access = AuthzenAccess::new(&config(&pdp.url()), facts, 200).unwrap();
    (pdp, access)
}

/// The JSON block of 3.12, found by its heading.
fn block_of_3_12() -> serde_json::Value {
    let heading = "### 3.12 The action document";
    let spec = include_str!("../../../docs/03-access.md");
    let section =
        spec.split(heading).nth(1).unwrap_or_else(|| panic!("the heading {heading:?} is not in docs/03-access.md"));
    let block = section
        .split("```json\n")
        .nth(1)
        .unwrap_or_else(|| panic!("the section {heading:?} has no JSON block"))
        .split("```")
        .next()
        .unwrap();
    serde_json::from_str(block).unwrap()
}

fn served_names(access: &AuthzenAccess) -> Vec<String> {
    let document: serde_json::Value = serde_json::from_slice(access.action_document().unwrap()).unwrap();
    document["actions"].as_array().unwrap().iter().map(|a| a["name"].as_str().unwrap().to_owned()).collect()
}

#[test]
fn p3_12_the_example_of_the_specification_is_the_document_that_authzen_serves() {
    // The document for `audience = "pupitre"`, the runner on, the key store on and 100 hosts.
    let (_pdp, access) = start(FULL);
    let served_bytes = access.action_document().unwrap();
    let served: serde_json::Value = serde_json::from_slice(served_bytes).unwrap();
    assert_eq!(served, block_of_3_12());
    // The same bytes at each read, below 8 KiB (3.12).
    assert_eq!(access.action_document().unwrap(), served_bytes);
    assert!(served_bytes.len() < 8192);
    // The mode `open` serves no document (3.2).
    assert!(AnyAccess::Open(OpenAccess).action_document().is_none());
}

#[test]
fn p3_3_the_document_follows_runner_enabled_and_server_key_store() {
    let all = ["file.read", "file.write", "run.check", "run.apply", "key.read", "key.write"];
    let (_p1, full) = start(FULL);
    assert_eq!(served_names(&full), all);
    let (_p2, no_store) = start(DocumentFacts { server_key_store: false, ..FULL });
    assert_eq!(served_names(&no_store), &all[..4]);
    let (_p3, off) =
        start(DocumentFacts { runner_enabled: false, server_key_store: false, max_hosts: 100, read_only: false });
    assert_eq!(served_names(&off), &all[..2]);
    let text = String::from_utf8(off.action_document().unwrap().to_vec()).unwrap();
    assert!(!text.contains("\"limits\""), "P 5.2a: no member limits without a ceiling");
}

#[test]
fn p3_3_a_read_only_store_serves_a_document_without_file_write() {
    let all = ["file.read", "run.check", "run.apply", "key.read", "key.write"];
    let (_p1, full) = start(DocumentFacts { read_only: true, ..FULL });
    assert_eq!(served_names(&full), all);
    let (_p2, no_store) = start(DocumentFacts { server_key_store: false, read_only: true, ..FULL });
    assert_eq!(served_names(&no_store), &all[..3]);
    let (_p3, off) =
        start(DocumentFacts { runner_enabled: false, server_key_store: false, max_hosts: 100, read_only: true });
    assert_eq!(served_names(&off), ["file.read"]);
    // The ceiling stays with the runner, and the document is below 8 KiB (3.12).
    assert!(full.action_document().unwrap().len() < 8192);
    let text = String::from_utf8(full.action_document().unwrap().to_vec()).unwrap();
    assert!(text.contains("\"max_hosts\""));
    assert!(!text.contains("file.write"));
}

#[test]
fn p3_12_the_service_id_of_the_document_is_the_audience() {
    let pdp = FakePdp::start(|_| Answer::yes());
    let mut c = config(&pdp.url());
    c.audience = "pupitre-two".to_owned();
    let access = AuthzenAccess::new(&c, FULL, 200).unwrap();
    let v: serde_json::Value = serde_json::from_slice(access.action_document().unwrap()).unwrap();
    assert_eq!(v["server"], "pupitre-two");
    assert_eq!(v["limits"][0]["max"], 100);
}

#[test]
fn p3_5_the_start_sends_nothing_to_the_pdp_and_a_plain_link_needs_the_flag() {
    let pdp = FakePdp::start(|_| Answer::yes());
    let _access = AuthzenAccess::new(&config(&pdp.url()), FULL, 200).unwrap();
    assert!(pdp.http_requests().is_empty());
    assert_eq!(pdp.connections(), 0);
    let mut c = config(&pdp.url());
    c.plain_http = false;
    assert!(AuthzenAccess::new(&c, FULL, 200).is_err());
}
