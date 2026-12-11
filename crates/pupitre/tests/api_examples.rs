// SPDX-License-Identifier: MIT OR Apache-2.0
//! The JSON examples of the API (`tests/api/examples/`). Each example is read with the
//! strict reader of 2.10. `index.json` names each route of 5.7 one time. An example that comes from a
//! block of the specification is the same value as the block.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use pupitre::server::routes::{self, Listener, Matched, Query, RouteId};
use pupitre_core::json::{self, Json, ReadLimits};
use pupitre_core::run::{RunRecord, RunRequest};

const ACCESS: &str = include_str!("../../../docs/03-access.md");
const API: &str = include_str!("../../../docs/05-api.md");
const PLAN: &str = include_str!("../../../docs/10-plan-and-sources.md");

fn dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/api/examples")
}

fn read(name: &str) -> String {
    std::fs::read_to_string(dir().join(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// Read a text with the strict reader of 2.10. An answer can hold `null` (5.3): the strict reader
/// refuses it, so for such a text the test replaces each `null` by `false` and reads it again. No
/// other rule of 2.10 is relaxed. The second value tells that the text had a `null`.
fn strict(name: &str, text: &str) -> (Json, bool) {
    let limits = ReadLimits::bytes(1 << 20);
    match json::parse(text.as_bytes(), limits) {
        Ok(v) => (v, false),
        Err(e) if e.reason == "null is not permitted" => {
            let patched = text.replace(": null", ": false");
            assert!(!patched.contains("null"), "{name}: a null that the test cannot replace");
            (json::parse(patched.as_bytes(), limits).unwrap_or_else(|e| panic!("{name}: {e:?}")), true)
        }
        Err(e) => panic!("{name}: the strict reader refuses the example: offset {}, {}", e.offset, e.reason),
    }
}

/// The JSON block number `n` of the section that starts at `heading`.
fn spec_block(doc: &str, heading: &str, n: usize) -> serde_json::Value {
    let after =
        doc.split(&format!("{heading}\n")).nth(1).unwrap_or_else(|| panic!("the heading {heading:?} is not found"));
    let section = after.split("\n### ").next().unwrap();
    let block = section
        .split("```json\n")
        .nth(n + 1)
        .unwrap_or_else(|| panic!("the section {heading:?} has no JSON block {n}"))
        .split("```")
        .next()
        .unwrap();
    serde_json::from_str(block).unwrap()
}

fn index() -> Vec<serde_json::Value> {
    let text = read("index.json");
    // `index.json` has no `null`: the strict reader accepts it as it is.
    let (_, had_null) = strict("index.json", &text);
    assert!(!had_null, "index.json has no null");
    let v: serde_json::Value = serde_json::from_str(&text).unwrap();
    v["examples"].as_array().unwrap().clone()
}

fn route_of(entry: &serde_json::Value) -> (RouteId, String) {
    let method = http::Method::from_bytes(entry["method"].as_str().unwrap().as_bytes()).unwrap();
    let path = entry["path"].as_str().unwrap();
    let listener = if matches!(path, "/livez" | "/readyz" | "/metrics") { Listener::Ops } else { Listener::Main };
    match routes::route(listener, &method, path.trim_start_matches('/')) {
        Matched::Route(spec, _) => (spec.id, spec.label.clone()),
        other => panic!("{} {path}: {other:?}", method),
    }
}

#[test]
fn p5_7_the_index_names_each_route_one_time() {
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    for entry in index().iter().filter(|e| e["kind"] == "answer") {
        let (_, label) = route_of(entry);
        *seen.entry(label).or_default() += 1;
    }
    for spec in routes::all() {
        assert_eq!(seen.get(&spec.label), Some(&1), "the route {} has one example in index.json", spec.label);
    }
    assert_eq!(seen.len(), routes::all().len());
}

#[test]
fn p5_7_the_index_and_the_folder_hold_the_same_files() {
    let listed: BTreeSet<String> = index().iter().map(|e| e["file"].as_str().unwrap().to_owned()).collect();
    assert_eq!(listed.len(), index().len(), "a file is listed two times");
    let mut on_disk = BTreeSet::new();
    for item in std::fs::read_dir(dir()).unwrap() {
        let name = item.unwrap().file_name().into_string().unwrap();
        if name != "index.json" {
            on_disk.insert(name);
        }
    }
    assert_eq!(listed, on_disk);
}

#[test]
fn p2_10_each_example_is_read_by_the_strict_reader() {
    let mut with_null = Vec::new();
    for entry in index() {
        let file = entry["file"].as_str().unwrap();
        let (value, had_null) = strict(file, &read(file));
        if had_null {
            with_null.push(file.to_owned());
        }
        assert!(value.as_object().is_some(), "{file} is a JSON object");
        // The status and the section follow the form of the index.
        assert!((200..600).contains(&entry["status"].as_u64().unwrap()), "{file}");
        assert!(entry["section"].as_str().unwrap().chars().next().unwrap().is_ascii_digit(), "{file}");
        assert!(matches!(entry["source"].as_str().unwrap(), "spec" | "table"), "{file}");
        assert!(matches!(entry["answer"].as_str().unwrap(), "json" | "text"), "{file}");
        assert!(matches!(entry["kind"].as_str().unwrap(), "answer" | "error" | "fragment"), "{file}");
    }
    // The members that 5.9 to 5.14 write with `| null`: the answers hold the value `null`.
    for file in ["pair.json", "options.json", "file-read.json", "well-known-resources.json"] {
        assert!(with_null.iter().any(|f| f == file), "{file} holds a null");
    }
}

#[test]
fn p5_7_an_example_of_the_specification_is_the_block_of_the_specification() {
    let mut checked = 0;
    for entry in index().iter().filter(|e| e["source"] == "spec") {
        let file = entry["file"].as_str().unwrap();
        let spec = &entry["spec"];
        let doc = match spec["doc"].as_str().unwrap() {
            "03-access.md" => ACCESS,
            "05-api.md" => API,
            "10-plan-and-sources.md" => PLAN,
            other => panic!("{file}: the test does not read {other}"),
        };
        let block = spec_block(
            doc,
            spec["heading"].as_str().unwrap(),
            usize::try_from(spec["block"].as_u64().unwrap()).unwrap(),
        );
        let example: serde_json::Value = serde_json::from_str(&read(file)).unwrap();
        assert_eq!(example, block, "{file} is not the block of {}", spec["heading"]);
        checked += 1;
    }
    // The 14 blocks of part 5 (5.11 included) and the block of 3.12.
    assert_eq!(checked, 15);
}

#[test]
fn p5_7_the_query_names_of_an_example_are_the_names_of_its_route() {
    for entry in index() {
        let Some(query) = entry.get("query") else { continue };
        let (id, label) = route_of(&entry);
        let spec = routes::all().iter().find(|s| s.id == id).unwrap();
        let Query::Names(names) = spec.query else { continue };
        for name in query.as_object().unwrap().keys() {
            assert!(names.contains(&name.as_str()), "{label}: the example names the parameter {name}");
        }
    }
}

#[test]
fn p5_21_the_request_of_the_run_start_example_is_a_run_request() {
    let entry = index().into_iter().find(|e| e["path"] == "/api/runs" && e["method"] == "POST").unwrap();
    let body = serde_json::to_vec(&entry["body"]).unwrap();
    let request = RunRequest::parse(&body, 1 << 20).unwrap();
    assert_eq!(request.hosts.len(), 1);
    // The answer of the example repeats the hosts of the request.
    let answer: serde_json::Value = serde_json::from_str(&read("run-start.json")).unwrap();
    assert_eq!(answer["hosts"], entry["body"]["hosts"]);
}

#[test]
fn p2_10_each_body_of_a_request_example_is_read_by_the_strict_reader() {
    for entry in index().iter().filter(|e| e.get("body").is_some()) {
        let text = serde_json::to_string(&entry["body"]).unwrap();
        let (_, had_null) = strict(entry["file"].as_str().unwrap(), &text);
        assert!(!had_null, "a request body has no null (2.10)");
    }
}

#[test]
fn p4_35_the_run_record_example_is_a_run_record_with_counts() {
    let text = read("run-record.json");
    let (value, _) = strict("run-record.json", &text);
    let Json::Obj(mut members) = value else { panic!("an object") };
    let counts = members.remove("counts").expect("the member counts of 5.19");
    // The record without `counts` is the canonical form of 4.35, and the reader of the code reads it.
    let canonical = json::to_canonical(&Json::Obj(members));
    let record = RunRecord::parse(&canonical).unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(record.hosts.len(), 1);
    // One item of `counts` for each host, in the order of `hosts`. The fragment of 5.19 is the item.
    let fragment: serde_json::Value = serde_json::from_str(&read("run-counts-item.json")).unwrap();
    let counts = serde_json::from_slice::<serde_json::Value>(&json::to_compact(&counts)).unwrap();
    assert_eq!(counts, serde_json::json!([fragment]));
}

#[test]
fn p5_3_a_text_answer_has_a_content_type_headers_and_a_body() {
    for entry in index().iter().filter(|e| e["answer"] == "text") {
        let file = entry["file"].as_str().unwrap();
        let v: serde_json::Value = serde_json::from_str(&read(file)).unwrap();
        let members: BTreeSet<&str> = v.as_object().unwrap().keys().map(String::as_str).collect();
        assert_eq!(members, BTreeSet::from(["body", "content_type", "headers"]), "{file}");
    }
}

#[test]
fn p5_4_the_example_of_the_read_only_store_is_the_body_of_the_code() {
    use pupitre::server::error::{ApiError, Code};
    let entry = index().into_iter().find(|e| e["file"] == "error-read-only-store.json").unwrap();
    assert_eq!((entry["status"].as_u64(), entry["kind"].as_str()), (Some(403), Some("error")));
    let example: serde_json::Value = serde_json::from_str(&read("error-read-only-store.json")).unwrap();
    let body: serde_json::Value = serde_json::from_slice(&ApiError::new(Code::ReadOnlyStore).body()).unwrap();
    assert_eq!(example, body);
    // The row of 5.4 and the routes of 5.7 name the code.
    assert!(API.contains("| 403 | `read_only_store` |"));
    for label in ["PUT /api/files", "PATCH /api/files", "POST /api/files"] {
        let row = API.lines().find(|l| l.starts_with(&format!("| `{label}`"))).unwrap();
        assert!(row.contains("`read_only_store`"), "{label}");
    }
}
