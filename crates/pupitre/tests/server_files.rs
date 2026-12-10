// SPDX-License-Identifier: MIT OR Apache-2.0
//! Read, write, edit and create files (5.14 to 5.17), the etags and the preconditions (5.5) and the
//! codes of 5.4 that these routes give. The mode is `open`.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod server_common;
use pupitre_core::etag::Etag;
use pupitre_core::json::Json;
use server_common::*;

fn obj(j: &Json) -> &std::collections::BTreeMap<String, Json> {
    j.as_object().unwrap()
}

fn put(path: &str, text: &str) -> Req {
    Req::put(&format!("/api/files?path={path}")).json(&compact(&Json::object([("text", Json::str(text))])))
}

fn patch(path: &str, body: &str) -> Req {
    Req::method(&format!("/api/files?path={path}"), "PATCH").json(body)
}

fn post(body: &str) -> Req {
    Req::post("/api/files").json(body)
}

fn etag_of(text: &str) -> String {
    Etag::of(text.as_bytes()).to_hex()
}

// ---- 5.14 ---------------------------------------------------------------------------------------

#[tokio::test]
async fn p5_14_a_read_gives_the_members_and_the_etag_header() {
    let f = open_fixture().await;
    let r = f.get("/api/files?path=inventories/production/group_vars/all.yml").await;
    assert_eq!(r.status, 200, "{}", r.text());
    let j = r.json();
    let m = obj(&j);
    assert_eq!(m["path"].as_str(), Some("inventories/production/group_vars/all.yml"));
    assert_eq!(m["class"].as_str(), Some("group_vars"));
    assert_eq!(m["text"].as_str(), Some("---\nansible_user: deploy\n"));
    assert_eq!(m["etag"].as_str(), Some(etag_of("---\nansible_user: deploy\n").as_str()));
    assert_eq!(m["refused"], Json::Bool(false));
    assert_eq!(m["problems"], Json::Arr(Vec::new()));
    assert!(!m.contains_key("vars_view"));
    assert_eq!(r.header("etag"), Some(format!("\"{}\"", etag_of("---\nansible_user: deploy\n")).as_str()));
    assert_eq!(r.header("cache-control"), Some("no-store"));
    f.stop().await;
}

#[tokio::test]
async fn p5_14_the_classes_of_the_files() {
    let f = open_fixture().await;
    f.write_file("roles/app/tasks/main.yml", "---\n[]\n");
    f.write_file("vault.yml", "$ANSIBLE_VAULT;1.1;AES256\n3633\n");
    for (path, class) in [
        ("ansible.cfg", "ansible_cfg"),
        ("inventories/production/hosts.yml", "inventory"),
        ("inventories/production/host_vars/web-01.yml", "host_vars"),
        ("playbooks/site.yml", "playbook"),
        ("roles/app/tasks/main.yml", "role"),
        ("vault.yml", "vault"),
    ] {
        let r = f.get(&format!("/api/files?path={path}")).await;
        assert_eq!(r.status, 200, "{path}: {}", r.text());
        assert_eq!(r.member("class").as_str(), Some(class), "{path}");
    }
    // The text of a vault file is given as it is.
    let r = f.get("/api/files?path=vault.yml").await;
    assert_eq!(r.member("text").as_str(), Some("$ANSIBLE_VAULT;1.1;AES256\n3633\n"));
    f.stop().await;
}

#[tokio::test]
async fn p5_14_a_refused_file_has_its_problems_in_the_form_of_9_12() {
    let f = open_fixture().await;
    f.write_file("inventories/production/group_vars/bad.yml", "a: [\n");
    f.state.volume.refresh(&f.state.files, &f.state.log).await.unwrap();
    let r = f.get("/api/files?path=inventories/production/group_vars/bad.yml").await;
    assert_eq!(r.status, 200, "{}", r.text());
    assert_eq!(r.member("refused"), Json::Bool(true));
    let problems = r.member("problems");
    let first = obj(&problems.as_array().unwrap()[0]).clone();
    for key in ["file", "line", "rule", "title", "change"] {
        assert!(first.contains_key(key), "{key}");
    }
    assert_eq!(first["file"].as_str(), Some("inventories/production/group_vars/bad.yml"));
    f.stop().await;
}

#[tokio::test]
async fn p5_14_the_codes_of_a_bad_read() {
    let f = open_fixture().await;
    // No path, a path that breaks 2.1: 400.
    assert_eq!(f.get("/api/files").await.status, 400);
    assert_eq!(f.get("/api/files?path=..%2Fx").await.status, 400);
    assert_eq!(f.get("/api/files?path=a//b").await.status, 400);
    assert_eq!(f.get("/api/files?path=%2Fetc%2Fpasswd").await.status, 400);
    // A file that does not exist: 404.
    let r = f.get("/api/files?path=playbooks/none.yml").await;
    assert_eq!((r.status, r.error().as_str()), (404, "not_found"));
    // A path in an excluded folder gives 404, also when the file exists in the folder.
    f.write_file("secrets/a.yml", "---\na: 1\n");
    let r = f.get("/api/files?path=secrets/a.yml").await;
    assert_eq!((r.status, r.error().as_str()), (404, "not_found"));
    // An unknown query parameter, and a repeated one.
    assert_eq!(f.get("/api/files?path=ansible.cfg&x=1").await.status, 400);
    assert_eq!(f.get("/api/files?path=ansible.cfg&path=ansible.cfg").await.status, 400);
    f.stop().await;
}

#[tokio::test]
async fn p5_14_the_vars_view_needs_the_three_parameters_or_none() {
    let f = open_fixture().await;
    let base = "/api/files?path=inventories/production/group_vars/web.yml";
    for extra in
        ["&inventory=production", "&playbook=playbooks/site.yml", "&host=web-01", "&inventory=production&host=web-01"]
    {
        let r = f.get(&format!("{base}{extra}")).await;
        assert_eq!(r.status, 400, "{extra}");
    }
    f.stop().await;
}

#[tokio::test]
async fn p5_14_the_vars_view_gives_the_winner_and_the_shadow_for_a_host() {
    let f = open_fixture().await;
    let base =
        "/api/files?path=inventories/production/group_vars/web.yml&inventory=production&playbook=playbooks/site.yml";
    // web-01 has `release` in host_vars: the file of the group is shadowed.
    let r = f.get(&format!("{base}&host=web-01")).await;
    assert_eq!(r.status, 200, "{}", r.text());
    let view = r.member("vars_view");
    assert_eq!(obj(&view)["host"].as_str(), Some("web-01"));
    let items = obj(&view)["items"].as_array().unwrap().to_vec();
    let release = items.iter().find(|i| obj(i)["name"].as_str() == Some("release")).unwrap();
    let release = obj(release);
    assert_eq!(release["line"], Json::Int(2));
    assert_eq!(release["type"].as_str(), Some("text"));
    assert_eq!(release["value"].as_str(), Some("v1"));
    assert_eq!(release["hidden"], Json::Bool(false));
    assert_eq!(release["wins"], Json::Bool(false));
    assert_eq!(release["layer"].as_str(), Some("group_vars"));
    let shadow = obj(&release["shadowed_by"]);
    assert_eq!(shadow["file"].as_str(), Some("inventories/production/host_vars/web-01.yml"));
    assert_eq!(shadow["line"], Json::Int(2));
    assert_eq!(shadow["layer"].as_str(), Some("host_vars"));
    // `ansible_user` of the group wins over `group_vars/all`.
    let user = items.iter().find(|i| obj(i)["name"].as_str() == Some("ansible_user")).unwrap();
    assert_eq!(obj(user)["wins"], Json::Bool(true));
    assert_eq!(obj(user)["shadowed_by"], Json::Null);
    // web-02 has no host file: the group wins.
    let r = f.get(&format!("{base}&host=web-02")).await;
    let view = r.member("vars_view");
    let items = obj(&view)["items"].as_array().unwrap().to_vec();
    let release = items.iter().find(|i| obj(i)["name"].as_str() == Some("release")).unwrap();
    assert_eq!(obj(release)["wins"], Json::Bool(true));
    // The file `all.yml` is shadowed by the group file for `ansible_user`.
    let r = f.get(
        "/api/files?path=inventories/production/group_vars/all.yml&inventory=production&playbook=playbooks/site.yml&host=web-02",
    )
    .await;
    let view = r.member("vars_view");
    let items = obj(&view)["items"].as_array().unwrap().to_vec();
    let shadow = obj(&obj(&items[0])["shadowed_by"]).clone();
    assert_eq!(shadow["file"].as_str(), Some("inventories/production/group_vars/web.yml"));
    assert_eq!(obj(&items[0])["layer"].as_str(), Some("group_vars_all"));
    // An unknown host or inventory gives 404.
    let r = f.get(&format!("{base}&host=nope")).await;
    assert_eq!(r.status, 404);
    let r = f.get("/api/files?path=ansible.cfg&inventory=nope&playbook=playbooks/site.yml&host=web-01").await;
    assert_eq!(r.status, 404);
    f.stop().await;
}

/// 3.14, 5.14: the host of a vars view is searched in the named inventory only. A host of another inventory
/// gives the same `404` as an unknown host, so the answer does not tell that a host exists in an inventory that the
/// subject cannot see.
#[tokio::test]
async fn p3_14_a_host_of_another_inventory_gives_the_same_404_as_an_unknown_host() {
    let f = open_fixture().await;
    let base =
        "/api/files?path=inventories/production/group_vars/web.yml&inventory=production&playbook=playbooks/site.yml";
    let other = f.get(&format!("{base}&host=stage-01")).await;
    let unknown = f.get(&format!("{base}&host=nope-01")).await;
    assert_eq!((other.status, other.error().as_str()), (404, "not_found"), "{}", other.text());
    assert_eq!(other.text(), unknown.text());
    // The host of the named inventory still works.
    assert_eq!(f.get(&format!("{base}&host=web-01")).await.status, 200);
    f.stop().await;
}

/// 5.3, 2.10, 12.14: a float of the vars view is a JSON text with the scalar of the file, and its type is
/// `float`. No number with a fraction is in an answer.
#[tokio::test]
async fn p5_3_a_float_of_the_vars_view_is_a_text_with_the_type_float() {
    let f = open_fixture().await;
    let path = "inventories/production/host_vars/web-02.yml";
    let r = f.send(put(path, "---\nratio: 0.5\ncount: 3\n").create()).await;
    assert_eq!(r.status, 201, "{}", r.text());
    let r =
        f.get(&format!("/api/files?path={path}&inventory=production&playbook=playbooks/site.yml&host=web-02")).await;
    assert_eq!(r.status, 200, "{}", r.text());
    let view = r.member("vars_view");
    let items = obj(&view)["items"].as_array().unwrap().to_vec();
    let ratio = items.iter().find(|i| obj(i)["name"].as_str() == Some("ratio")).unwrap();
    assert_eq!(obj(ratio)["type"].as_str(), Some("float"));
    assert_eq!(obj(ratio)["value"].as_str(), Some("0.5"));
    let count = items.iter().find(|i| obj(i)["name"].as_str() == Some("count")).unwrap();
    assert_eq!(obj(count)["value"], Json::Int(3));
    f.stop().await;
}

// ---- 5.5 and 5.15 -------------------------------------------------------------------------------

#[tokio::test]
async fn p5_15_a_create_gives_201_and_an_overwrite_gives_200() {
    let f = open_fixture().await;
    let r = f.send(put("playbooks/db.yml", "---\n- hosts: all\n  tasks: []\n").create()).await;
    assert_eq!(r.status, 201, "{}", r.text());
    let etag = r.member("etag");
    assert_eq!(etag.as_str(), Some(etag_of("---\n- hosts: all\n  tasks: []\n").as_str()));
    assert_eq!(r.member("refused"), Json::Bool(false));
    assert_eq!(r.member("problems"), Json::Arr(Vec::new()));
    assert_eq!(f.read_file("playbooks/db.yml").as_deref(), Some("---\n- hosts: all\n  tasks: []\n"));
    let r = f.send(put("playbooks/db.yml", "---\n- hosts: web\n  tasks: []\n").if_match(etag.as_str().unwrap())).await;
    assert_eq!(r.status, 200, "{}", r.text());
    assert_eq!(f.read_file("playbooks/db.yml").as_deref(), Some("---\n- hosts: web\n  tasks: []\n"));
    f.stop().await;
}

#[tokio::test]
async fn p5_5_the_preconditions_of_a_put() {
    let f = open_fixture().await;
    let path = "inventories/production/group_vars/all.yml";
    let etag = etag_of("---\nansible_user: deploy\n");
    // No header: 428.
    let r = f.send(put(path, "---\na: 1\n")).await;
    assert_eq!((r.status, r.error().as_str()), (428, "precondition_required"));
    // Two headers, or a value of another form: 400.
    let r = f.send(put(path, "---\na: 1\n").if_match(&etag).create()).await;
    assert_eq!((r.status, r.error().as_str()), (400, "bad_request"));
    let r = f.send(put(path, "---\na: 1\n").header("If-Match", "not-an-etag")).await;
    assert_eq!(r.status, 400);
    let r = f.send(put(path, "---\na: 1\n").header("If-None-Match", "\"abc\"")).await;
    assert_eq!(r.status, 400);
    // A wrong If-Match: 409 conflict with the current etag.
    let r = f.send(put(path, "---\na: 1\n").if_match(&"0".repeat(64))).await;
    assert_eq!((r.status, r.error().as_str()), (409, "conflict"));
    assert_eq!(r.member("etag").as_str(), Some(etag.as_str()));
    // If-None-Match for a file that exists: 409 already_exists.
    let r = f.send(put(path, "---\na: 1\n").create()).await;
    assert_eq!((r.status, r.error().as_str()), (409, "already_exists"));
    // If-Match for a file that does not exist: 404.
    let r = f.send(put("playbooks/none.yml", "---\na: 1\n").if_match(&etag)).await;
    assert_eq!((r.status, r.error().as_str()), (404, "not_found"));
    // Nothing was written by a refused request.
    assert_eq!(f.read_file(path).as_deref(), Some("---\nansible_user: deploy\n"));
    f.stop().await;
}

#[tokio::test]
async fn p5_15_a_write_that_makes_the_file_refused_is_written_and_lists_the_problems() {
    let f = open_fixture().await;
    // Text that breaks the YAML rules of 2.5 is written and refused (2.12), with its problems.
    let r = f.send(put("inventories/production/group_vars/new.yml", "a: [\n").create()).await;
    assert_eq!(r.status, 201, "{}", r.text());
    assert_eq!(r.member("refused"), Json::Bool(true));
    let problems = r.member("problems");
    let first = obj(&problems.as_array().unwrap()[0]).clone();
    assert_eq!(first["file"].as_str(), Some("inventories/production/group_vars/new.yml"));
    assert!(first["rule"].as_str().is_some());
    assert_eq!(f.read_file("inventories/production/group_vars/new.yml").as_deref(), Some("a: [\n"));
    // The read of the file gives the same verdict.
    let r = f.get("/api/files?path=inventories/production/group_vars/new.yml").await;
    assert_eq!(r.member("refused"), Json::Bool(true));
    f.stop().await;
}

#[tokio::test]
async fn p5_15_a_text_that_is_not_valid_gives_422_invalid_file_with_errors_and_writes_nothing() {
    let f = open_fixture().await;
    let r = f.send(put("playbooks/nul.yml", "a: \u{0}\n").create()).await;
    assert_eq!((r.status, r.error().as_str()), (422, "invalid_file"));
    assert!(!r.member("errors").as_array().unwrap().is_empty());
    assert!(f.read_file("playbooks/nul.yml").is_none());
    f.stop().await;
}

#[tokio::test]
async fn p5_15_the_limits_of_a_write_give_422_limit_exceeded() {
    let f = start_fixture(Opts::open().tweak(|s| s.max_request_bytes = 1 << 20)).await;
    // `limits.max_file_bytes`
    let r = f.send(put("playbooks/big.yml", &"a".repeat(65_537)).create()).await;
    assert_eq!((r.status, r.error().as_str()), (422, "limit_exceeded"));
    assert_eq!(r.member("limit").as_str(), Some("limits.max_file_bytes"));
    // `limits.max_file_depth`: 8.
    let deep = "a/b/c/d/e/f/g/h/i.yml";
    let r = f.send(put(deep, "---\n").create()).await;
    assert_eq!((r.status, r.error().as_str()), (422, "limit_exceeded"));
    assert_eq!(r.member("limit").as_str(), Some("limits.max_file_depth"));
    assert!(f.read_file(deep).is_none());
    f.stop().await;
}

#[tokio::test]
async fn p5_4_a_body_above_server_max_request_bytes_gives_413() {
    let f = open_fixture().await;
    let r = f.send(put("playbooks/big.yml", &"a".repeat(70_000)).create()).await;
    assert_eq!((r.status, r.error().as_str()), (413, "payload_too_large"));
    f.stop().await;
}

#[tokio::test]
async fn p5_15_the_shape_of_the_body_is_closed() {
    let f = open_fixture().await;
    let url = "/api/files?path=playbooks/a.yml";
    for body in ["{}", r#"{"text":1}"#, r#"{"text":"x","more":1}"#, "[]", "not json", r#"{"text":"a","text":"b"}"#] {
        let r = f.send(Req::put(url).create().json(body)).await;
        assert_eq!((r.status, r.error().as_str()), (400, "bad_request"), "{body}");
    }
    // A body with another media type: 415.
    let r = f.send(Req::put(url).create().raw_body(br#"{"text":"x"}"#)).await;
    assert_eq!((r.status, r.error().as_str()), (415, "unsupported_media_type"));
    // A path in an excluded folder: 404. A path with no parameter: 400.
    let r = f.send(put("secrets/a.yml", "---\n").create()).await;
    assert_eq!(r.status, 404);
    let r = f.send(Req::put("/api/files").create().json(r#"{"text":"x"}"#)).await;
    assert_eq!(r.status, 400);
    f.stop().await;
}

#[tokio::test]
async fn p6_30_a_write_logs_file_written_with_no_text() {
    let f = open_fixture().await;
    let etag = etag_of("---\nansible_user: deploy\n");
    let r =
        f.send(put("inventories/production/group_vars/all.yml", "---\nsecret_marker_text: 1\n").if_match(&etag)).await;
    assert_eq!(r.status, 200, "{}", r.text());
    let r = f.send(put("playbooks/new.yml", "---\nother_secret_text: 2\n").create()).await;
    assert_eq!(r.status, 201, "{}", r.text());
    let lines = f.events("file.written");
    assert_eq!(lines.len(), 2);
    let save = obj(&lines[0]);
    assert_eq!(save["kind"].as_str(), Some("save"));
    assert_eq!(save["volume"].as_str(), Some("main"));
    assert_eq!(save["path"].as_str(), Some("inventories/production/group_vars/all.yml"));
    assert_eq!(save["etag_before"].as_str(), Some(etag.as_str()));
    assert!(save["version"].as_int().is_some());
    assert!(save["request_id"].as_str().is_some());
    let create = obj(&lines[1]);
    assert_eq!(create["kind"].as_str(), Some("create"));
    assert!(!create.contains_key("etag_before"));
    // No content in the log.
    let log = f.log.text();
    assert!(!log.contains("secret_marker_text") && !log.contains("other_secret_text"));
    f.stop().await;
}

// ---- 5.16 ---------------------------------------------------------------------------------------

#[tokio::test]
async fn p5_16_a_yaml_edit_gives_the_etag_the_line_and_unchanged() {
    let f = open_fixture().await;
    let path = "inventories/production/group_vars/web.yml";
    let body = r#"{"target":{"yaml":["release"]},"value":"v3","expected":"v1"}"#;
    let r = f.send(patch(path, body)).await;
    assert_eq!(r.status, 200, "{}", r.text());
    assert_eq!(r.member("unchanged"), Json::Bool(false));
    assert_eq!(r.member("line"), Json::Int(2));
    let after = f.read_file(path).unwrap();
    assert_eq!(after, "---\nrelease: v3\nansible_user: web\n");
    assert_eq!(r.member("etag").as_str(), Some(etag_of(&after).as_str()));
    // The same value again: nothing is written.
    let again = r#"{"target":{"yaml":["release"]},"value":"v3","expected":"v3"}"#;
    let r2 = f.send(patch(path, again)).await;
    assert_eq!(r2.status, 200, "{}", r2.text());
    assert_eq!(r2.member("unchanged"), Json::Bool(true));
    assert_eq!(r2.member("line"), Json::Int(2));
    assert_eq!(r2.member("etag").as_str(), Some(etag_of(&after).as_str()));
    // The edit logs `file.edit` and the second request logs nothing.
    let edits = f.events("file.edit");
    assert_eq!(edits.len(), 1);
    assert_eq!(obj(&edits[0])["path"].as_str(), Some(path));
    // 6.30: `target` is the target of 5.16 as compact JSON.
    assert_eq!(obj(&edits[0])["target"].as_str(), Some(r#"{"yaml":["release"]}"#));
    assert!(!f.log.text().contains("\"v3\""));
    f.stop().await;
}

#[tokio::test]
async fn p5_16_the_line_of_an_edit_is_the_line_after_the_edit() {
    let f = open_fixture().await;
    let path = "inventories/production/group_vars/web.yml";
    // A new key at the end of the map: the line is the new line.
    let r = f.send(patch(path, r#"{"target":{"yaml":["port"]},"value":8080}"#)).await;
    assert_eq!(r.status, 200, "{}", r.text());
    assert_eq!(r.member("line"), Json::Int(4));
    // The playbook starts with the index of the play.
    let r =
        f.send(patch("playbooks/site.yml", r#"{"target":{"yaml":[0,"hosts"]},"value":"all","expected":"web"}"#)).await;
    assert_eq!(r.status, 200, "{}", r.text());
    assert_eq!(r.member("line"), Json::Int(3));
    // 6.30: an index of the key path is a JSON number.
    let edits = f.events("file.edit");
    assert_eq!(obj(&edits[1])["target"].as_str(), Some(r#"{"yaml":[0,"hosts"]}"#));
    f.stop().await;
}

/// 6.30: the `target` of the line `file.edit` for each form of 5.16 is compact JSON with the members in the
/// byte order of their names. The line never holds the value.
#[tokio::test]
async fn p6_30_the_target_of_file_edit_is_compact_json_for_each_form() {
    let f = open_fixture().await;
    let cfg = r#"{"target":{"cfg":{"section":"defaults","key":"forks"}},"value":"10","expected":"5"}"#;
    assert_eq!(f.send(patch("ansible.cfg", cfg)).await.status, 200);
    let host = r#"{"target":{"host":{"group":"web","name":"web-03"}}}"#;
    assert_eq!(f.send(patch("inventories/production/hosts.yml", host)).await.status, 200);
    let targets: Vec<String> =
        f.events("file.edit").iter().map(|l| obj(l)["target"].as_str().unwrap().to_owned()).collect();
    assert_eq!(
        targets,
        [r#"{"cfg":{"key":"forks","section":"defaults"}}"#, r#"{"host":{"group":"web","name":"web-03"}}"#]
    );
    f.stop().await;
}

#[tokio::test]
async fn p5_16_a_cfg_edit_and_a_new_host() {
    let f = open_fixture().await;
    let r = f
        .send(patch(
            "ansible.cfg",
            r#"{"target":{"cfg":{"section":"defaults","key":"forks"}},"value":"10","expected":"5"}"#,
        ))
        .await;
    assert_eq!(r.status, 200, "{}", r.text());
    assert_eq!(r.member("line"), Json::Int(2));
    assert_eq!(f.read_file("ansible.cfg").as_deref(), Some("[defaults]\nforks = 10\n"));
    // The form `host`: no value and no expected.
    let hosts = "inventories/production/hosts.yml";
    let new = r#"{"target":{"host":{"group":"web","name":"web-03"}}}"#;
    let r = f.send(patch(hosts, new)).await;
    assert_eq!(r.status, 200, "{}", r.text());
    assert_eq!(r.member("unchanged"), Json::Bool(false));
    let text = f.read_file(hosts).unwrap();
    let line = text.lines().position(|l| l.trim() == "web-03:").unwrap() + 1;
    assert_eq!(r.member("line"), Json::Int(i64::try_from(line).unwrap()));
    // A host that the file has: 409 already_exists.
    let r = f.send(patch(hosts, new)).await;
    assert_eq!((r.status, r.error().as_str()), (409, "already_exists"));
    // A member `value` or `expected` with the form `host`: 400.
    for extra in [r#","value":"x""#, r#","expected":"x""#] {
        let body = format!(r#"{{"target":{{"host":{{"group":"web","name":"web-04"}}}}{extra}}}"#);
        let r = f.send(patch(hosts, &body)).await;
        assert_eq!((r.status, r.error().as_str()), (400, "bad_request"), "{extra}");
    }
    f.stop().await;
}

#[tokio::test]
async fn p5_16_a_changed_value_gives_409_conflict_with_the_current_value_and_etag() {
    let f = open_fixture().await;
    let path = "inventories/production/group_vars/web.yml";
    let r = f.send(patch(path, r#"{"target":{"yaml":["release"]},"value":"v3","expected":"v0"}"#)).await;
    assert_eq!((r.status, r.error().as_str()), (409, "conflict"));
    assert_eq!(r.member("value").as_str(), Some("v1"));
    assert_eq!(r.member("etag").as_str(), Some(etag_of("---\nrelease: v1\nansible_user: web\n").as_str()));
    // An `if_match` that is not the current etag makes the server compare the values (2.13, step 3):
    // a wrong `expected` gives 409, and nothing is written.
    let body =
        format!(r#"{{"target":{{"yaml":["release"]}},"value":"v3","expected":"v0","if_match":"{}"}}"#, "0".repeat(64));
    let r = f.send(patch(path, &body)).await;
    assert_eq!((r.status, r.error().as_str()), (409, "conflict"));
    assert_eq!(f.read_file(path).as_deref(), Some("---\nrelease: v1\nansible_user: web\n"));
    // The right `expected` passes even with another etag: another writer changed another value.
    let body =
        format!(r#"{{"target":{{"yaml":["release"]}},"value":"v3","expected":"v1","if_match":"{}"}}"#, "0".repeat(64));
    let r = f.send(patch(path, &body)).await;
    assert_eq!(r.status, 200, "{}", r.text());
    // An `if_match` that is the current etag lets the edit pass with no compare of the value.
    let current = etag_of(&f.read_file(path).unwrap());
    let body = format!(r#"{{"target":{{"yaml":["release"]}},"value":"v4","expected":"zzz","if_match":"{current}"}}"#);
    let r = f.send(patch(path, &body)).await;
    assert_eq!(r.status, 200, "{}", r.text());
    f.stop().await;
}

/// 2.13, 5.16: an edit of a YAML file that is absent makes the file with one key (the row of the absent file).
#[tokio::test]
async fn p5_16_an_edit_of_an_absent_yaml_file_makes_the_file_with_one_key() {
    let f = open_fixture().await;
    let path = "inventories/production/host_vars/web-09.yml";
    assert!(f.read_file(path).is_none());
    let r = f.send(patch(path, r#"{"target":{"yaml":["release"]},"value":"v9"}"#)).await;
    assert_eq!(r.status, 200, "{}", r.text());
    assert_eq!(r.member("unchanged"), Json::Bool(false));
    assert_eq!(r.member("line"), Json::Int(1));
    let made = f.read_file(path).unwrap();
    assert_eq!(made, "release: v9\n");
    assert_eq!(r.member("etag").as_str(), Some(etag_of(&made).as_str()));
    let edits = f.events("file.edit");
    assert_eq!(edits.len(), 1);
    // The file had no etag before the edit, so the event has no member `etag_before`.
    assert!(!obj(&edits[0]).contains_key("etag_before"), "{:?}", edits[0]);
    f.stop().await;
}

#[tokio::test]
async fn p5_16_the_shape_of_a_patch_is_closed() {
    let f = open_fixture().await;
    let path = "inventories/production/group_vars/web.yml";
    for body in [
        r#"{"value":"v"}"#,
        r#"{"target":{"yaml":["a"]}}"#,
        r#"{"target":{"yaml":[]},"value":"v"}"#,
        r#"{"target":{"yaml":[1.5]},"value":"v"}"#,
        r#"{"target":{"yaml":[-1]},"value":"v"}"#,
        r#"{"target":{"yaml":["a"],"cfg":{"section":"s","key":"k"}},"value":"v"}"#,
        r#"{"target":{"other":["a"]},"value":"v"}"#,
        r#"{"target":{"ini_host":{"host":"web-01"}},"value":"v"}"#,
        r#"{"target":{"ini_host":{"host":"web-01","key":"k","more":1}},"value":"v"}"#,
        r#"{"target":{"yaml":["a"]},"value":"v","if_match":"xyz"}"#,
        r#"{"target":{"yaml":["a"]},"value":"v","more":1}"#,
    ] {
        let r = f.send(patch(path, body)).await;
        assert_eq!((r.status, r.error().as_str()), (400, "bad_request"), "{body}");
    }
    // A precondition header on a patch: 400.
    let r = f.send(patch(path, r#"{"target":{"yaml":["release"]},"value":"v"}"#).header("If-Match", "\"abc\"")).await;
    assert_eq!(r.status, 400);
    let r = f.send(patch(path, r#"{"target":{"yaml":["release"]},"value":"v"}"#).create()).await;
    assert_eq!(r.status, 400);
    f.stop().await;
}

#[tokio::test]
async fn p5_16_the_codes_edit_unsupported_invalid_file_and_not_found() {
    let f = open_fixture().await;
    // A form that does not fit the file: 422 edit_unsupported with a reason.
    let r = f
        .send(patch("playbooks/site.yml", r#"{"target":{"cfg":{"section":"defaults","key":"forks"}},"value":"1"}"#))
        .await;
    assert_eq!((r.status, r.error().as_str()), (422, "edit_unsupported"));
    assert!(r.member("reason").as_str().is_some());
    // A text on a list: 422 edit_unsupported.
    let r = f.send(patch("playbooks/site.yml", r#"{"target":{"yaml":["hosts"]},"value":"all"}"#)).await;
    assert_eq!((r.status, r.error().as_str()), (422, "edit_unsupported"));
    // A value with a template marker: 422 invalid_file.
    let r = f
        .send(patch(
            "inventories/production/group_vars/web.yml",
            r#"{"target":{"yaml":["release"]},"value":"{{ x }}","expected":"v1"}"#,
        ))
        .await;
    assert_eq!((r.status, r.error().as_str()), (422, "invalid_file"));
    assert!(!r.member("errors").as_array().unwrap().is_empty());
    // A file that does not exist is made by the edit (2.13, the row of the absent file; the test
    // `p5_16_an_edit_of_an_absent_yaml_file_makes_the_file_with_one_key`). An excluded path: 404.
    let r = f.send(patch("secrets/a.yml", r#"{"target":{"yaml":["a"]},"value":1}"#)).await;
    assert_eq!(r.status, 404);
    f.stop().await;
}

/// 2.13, 5.16: the name of a hosts file gives its format, and the edit never reads the text for it. A PATCH with a
/// YAML key path on `inventories/staging/hosts`, a file that holds comments only, gives `422 edit_unsupported`. The
/// store would otherwise write `all: null` into an INI file and break the inventory.
#[tokio::test]
async fn p2_13_a_patch_with_a_yaml_key_path_on_a_comment_only_ini_hosts_file_gives_edit_unsupported() {
    let f = open_fixture().await;
    let hosts = "inventories/staging/hosts";
    let text = "# hosts of staging\n";
    f.write_file(hosts, text);
    let r = f.send(patch(hosts, r#"{"target":{"yaml":["all"]},"value":1}"#)).await;
    assert_eq!((r.status, r.error().as_str()), (422, "edit_unsupported"), "{}", r.text());
    assert_eq!(f.read_file(hosts).as_deref(), Some(text), "the file did not change");
    f.stop().await;
}

// ---- 5.17 ---------------------------------------------------------------------------------------

#[tokio::test]
async fn p5_17_a_create_gives_201_with_the_files_in_the_order_of_the_request() {
    let f = open_fixture().await;
    let body = r#"{"files":[{"path":"playbooks/b.yml","text":"---\n- hosts: all\n  tasks: []\n"},{"path":"inventories/new/hosts.yml","text":"---\nall:\n  hosts: {}\n"}]}"#;
    let r = f.send(post(body)).await;
    assert_eq!(r.status, 201, "{}", r.text());
    let created = r.member("created");
    let list = created.as_array().unwrap();
    assert_eq!(obj(&list[0])["path"].as_str(), Some("playbooks/b.yml"));
    assert_eq!(obj(&list[1])["path"].as_str(), Some("inventories/new/hosts.yml"));
    assert_eq!(obj(&list[0])["etag"].as_str(), Some(etag_of("---\n- hosts: all\n  tasks: []\n").as_str()));
    assert_eq!(obj(&list[0])["refused"], Json::Bool(false));
    assert!(f.read_file("inventories/new/hosts.yml").is_some());
    let events = f.events("file.written");
    assert_eq!(events.len(), 2);
    assert!(events.iter().all(|e| obj(e)["kind"].as_str() == Some("create")));
    f.stop().await;
}

#[tokio::test]
async fn p5_17_a_create_makes_all_the_files_or_none() {
    let f = open_fixture().await;
    // A path that exists: 409, no file is created.
    let body = r#"{"files":[{"path":"playbooks/c.yml","text":"---\n"},{"path":"ansible.cfg","text":"x"}]}"#;
    let r = f.send(post(body)).await;
    assert_eq!((r.status, r.error().as_str()), (409, "already_exists"));
    assert!(f.read_file("playbooks/c.yml").is_none());
    // A text that is not valid: 422, no file is created.
    let body = r#"{"files":[{"path":"playbooks/c.yml","text":"---\n"},{"path":"playbooks/d.yml","text":"a: \u0000"}]}"#;
    let r = f.send(post(body)).await;
    assert_eq!((r.status, r.error().as_str()), (422, "invalid_file"));
    assert!(f.read_file("playbooks/c.yml").is_none());
    // A path that breaks 2.1, and a path two times: 422 invalid_file with errors.
    let r = f.send(post(r#"{"files":[{"path":"a b.yml","text":"---\n"}]}"#)).await;
    assert_eq!((r.status, r.error().as_str()), (422, "invalid_file"));
    assert!(!r.member("errors").as_array().unwrap().is_empty());
    let r = f
        .send(post(
            r#"{"files":[{"path":"playbooks/e.yml","text":"---\n"},{"path":"playbooks/e.yml","text":"---\n"}]}"#,
        ))
        .await;
    assert_eq!((r.status, r.error().as_str()), (422, "invalid_file"));
    assert!(f.read_file("playbooks/e.yml").is_none());
    f.stop().await;
}

#[tokio::test]
async fn p5_17_more_than_256_files_give_limit_exceeded_before_any_path_is_read() {
    let f = start_fixture(Opts::open().tweak(|s| s.max_request_bytes = 1 << 22)).await;
    // Each path breaks 2.1: the count comes first.
    let one = r#"{"path":"a b","text":""}"#;
    let body = format!(r#"{{"files":[{}]}}"#, vec![one; 257].join(","));
    let r = f.send(post(&body)).await;
    assert_eq!((r.status, r.error().as_str()), (422, "limit_exceeded"));
    assert_eq!(r.member("limit").as_str(), Some("files in one create request"));
    // 256 files are within the cap (the paths then break 2.1: invalid_file).
    let body = format!(r#"{{"files":[{}]}}"#, vec![one; 256].join(","));
    let r = f.send(post(&body)).await;
    assert_eq!(r.error(), "invalid_file");
    f.stop().await;
}

#[tokio::test]
async fn p5_17_the_depth_gives_limit_exceeded_and_the_shape_gives_400() {
    let f = open_fixture().await;
    let r = f.send(post(r#"{"files":[{"path":"a/b/c/d/e/f/g/h/i.yml","text":"---\n"}]}"#)).await;
    assert_eq!((r.status, r.error().as_str()), (422, "limit_exceeded"));
    assert_eq!(r.member("limit").as_str(), Some("limits.max_file_depth"));
    for body in [
        r#"{"files":[]}"#,
        r#"{}"#,
        r#"{"files":[{"path":"a.yml"}]}"#,
        r#"{"files":[{"path":"a.yml","text":"","x":1}]}"#,
        r#"{"files":{}}"#,
    ] {
        let r = f.send(post(body)).await;
        assert_eq!((r.status, r.error().as_str()), (400, "bad_request"), "{body}");
    }
    // A path in an excluded folder gives 404.
    let r = f.send(post(r#"{"files":[{"path":"secrets/a.yml","text":"---\n"}]}"#)).await;
    assert_eq!(r.status, 404);
    f.stop().await;
}

#[tokio::test]
async fn p5_15_a_file_above_limits_max_volume_files_gives_422_limit_exceeded() {
    let f = start_fixture(Opts::open().tweak(|s| s.folder_limits.max_volume_files = 7)).await;
    // The folder has 7 files, so a new file is above `limits.max_volume_files`.
    let r = f.send(put("playbooks/one-more.yml", "---\n").create()).await;
    assert_eq!((r.status, r.error().as_str()), (422, "limit_exceeded"), "{}", r.text());
    assert_eq!(r.member("limit").as_str(), Some("limits.max_volume_files"));
    assert!(f.read_file("playbooks/one-more.yml").is_none());
    f.stop().await;
}

#[tokio::test]
async fn p5_4_a_folder_above_a_limit_gives_503_store_over_limit_for_a_write() {
    let f = start_fixture(Opts::open().tweak(|s| s.folder_limits.max_volume_files = 8)).await;
    // An external change brings the folder above the limit. The model keeps its last good state.
    f.write_file("playbooks/x1.yml", "---\n");
    f.write_file("playbooks/x2.yml", "---\n");
    f.state.volume.refresh(&f.state.files, &f.state.log).await.unwrap();
    assert_eq!(f.state.volume.over_limit(), Some("limits.max_volume_files"));
    let lines = f.events("volume.limit_exceeded");
    assert_eq!(lines.len(), 1);
    assert_eq!(obj(&lines[0])["limit"].as_str(), Some("limits.max_volume_files"));
    assert_eq!(obj(&lines[0])["volume"].as_str(), Some("main"));
    let r = f.send(put("playbooks/new.yml", "---\n").create()).await;
    assert_eq!((r.status, r.error().as_str()), (503, "store_over_limit"), "{}", r.text());
    assert_eq!(r.member("limit").as_str(), Some("limits.max_volume_files"));
    assert_eq!(r.member("retryable"), Json::Bool(false));
    let r = f.send(post(r#"{"files":[{"path":"playbooks/new.yml","text":"---\n"}]}"#)).await;
    assert_eq!((r.status, r.error().as_str()), (503, "store_over_limit"));
    // 5.16: an edit is a write too.
    let r = f
        .send(patch(
            "ansible.cfg",
            r#"{"target":{"cfg":{"section":"defaults","key":"forks"}},"value":"9","expected":"5"}"#,
        ))
        .await;
    assert_eq!((r.status, r.error().as_str()), (503, "store_over_limit"), "{}", r.text());
    assert_eq!(r.member("limit").as_str(), Some("limits.max_volume_files"));
    // A read still works on the last good model.
    assert_eq!(f.get("/api/files?path=ansible.cfg").await.status, 200);
    assert_eq!(f.get("/api/tree").await.status, 200);
    f.stop().await;
}
