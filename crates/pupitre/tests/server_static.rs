// SPDX-License-Identifier: MIT OR Apache-2.0
//! The page shell and the static files (5.28): the shell with its relative base and its build id, each file
//! below `/static/<build>/`, the cache headers, and the question `access` of the mode `authzen`.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod server_common;

use pupitre::web_assets::{ASSETS, SHELL, build_id};
use server_common::access_support::Answer;
use server_common::*;

/// The options of a fixture whose build id is the one of the binary.
fn real_build() -> Opts {
    Opts::open().tweak(|s| s.build = build_id().to_string())
}

#[tokio::test]
async fn p5_28_the_shell_has_the_relative_base_the_build_id_and_the_cache_header_no_cache() {
    let f = start_fixture(real_build()).await;
    let r = f.get("/").await;
    assert_eq!(r.status, 200, "{}", r.text());
    assert_eq!(r.header("content-type"), Some("text/html; charset=utf-8"));
    assert_eq!(r.header("cache-control"), Some("no-cache"));
    let page = r.text();
    assert!(page.contains("<base href=\"./\">"), "{page}");
    // Every URL of the shell is relative to the document (5.28).
    for absolute in ["href=\"/", "src=\"/", "action=\"/", "url(/"] {
        assert!(!page.contains(absolute), "the shell has {absolute}: {page}");
    }
    assert!(page.contains(&format!("<meta name=\"pupitre-build\" content=\"{}\">", build_id())), "{page}");
    assert!(!page.contains("{{"), "a marker stays in the shell");
    assert_eq!(page, SHELL.replace("{{base}}", "./").replace("{{build}}", build_id()));
    f.stop().await;
}

#[tokio::test]
async fn p5_28_the_shell_ignores_the_query_string_and_no_other_path_gives_it() {
    let f = start_fixture(real_build()).await;
    let r = f.get("/").await;
    assert_eq!(r.status, 200, "{}", r.text());
    assert!(r.text().contains("<base href=\"./\">"));
    let with_query = f.get("/?pair=x&mode=check").await;
    assert_eq!(with_query.status, 200);
    assert_eq!(with_query.body, r.body);
    // No other path gives the shell, also a path below a prefix that a proxy would remove.
    for path in ["/index.html", "/runs", "/api", "/pupitre", "/pupitre/", "/pupitre/static/x"] {
        let other = f.get(path).await;
        assert_ne!(other.body, r.body, "{path} gives the shell");
        assert_eq!(other.status, 404, "{path}: {}", other.text());
    }
    f.stop().await;
}

#[tokio::test]
async fn p5_28_head_of_the_shell_has_the_headers_of_the_get_and_no_body() {
    let f = start_fixture(real_build()).await;
    let get = f.get("/").await;
    let head = f.send(Req::head("/")).await;
    assert_eq!(head.status, 200);
    assert!(head.body.is_empty());
    assert_eq!(head.header("content-length"), Some(get.body.len().to_string().as_str()));
    assert_eq!(head.header("cache-control"), Some("no-cache"));
    let post = f.send(Req::post("/").json("{}")).await;
    assert_eq!((post.status, post.error().as_str()), (405, "method_not_allowed"));
    f.stop().await;
}

#[tokio::test]
async fn p5_28_each_static_file_has_its_bytes_its_type_and_the_immutable_cache_header() {
    let f = start_fixture(real_build()).await;
    assert!(!ASSETS.is_empty());
    for asset in ASSETS {
        let r = f.get(&format!("/static/{}/{}", build_id(), asset.path)).await;
        assert_eq!(r.status, 200, "{}", asset.path);
        assert_eq!(r.body, asset.bytes, "{}", asset.path);
        assert_eq!(r.header("content-type"), Some(asset.content_type), "{}", asset.path);
        assert_eq!(r.header("cache-control"), Some("private, max-age=31536000, immutable"), "{}", asset.path);
    }
    f.stop().await;
}

#[tokio::test]
async fn p5_28_each_file_that_the_shell_names_is_served_with_the_build_id() {
    let f = start_fixture(real_build()).await;
    let page = f.get("/").await.text();
    let mut count = 0;
    for part in page.split(&format!("static/{}/", build_id())).skip(1) {
        let path = part.split(['"', '\'']).next().unwrap();
        let r = f.get(&format!("/static/{}/{path}", build_id())).await;
        assert_eq!(r.status, 200, "{path}");
        count += 1;
    }
    assert!(count > 0, "the shell names no static file");
    f.stop().await;
}

#[tokio::test]
async fn p5_28_another_build_id_an_unknown_file_or_a_path_that_leaves_the_list_gives_404_no_store() {
    let f = start_fixture(real_build()).await;
    let first = ASSETS[0].path;
    let other = if build_id().starts_with('0') { "111111111111" } else { "000000000000" };
    for path in [
        format!("/static/{other}/{first}"),
        format!("/static/{}/missing.js", build_id()),
        format!("/static/{}/", build_id()),
        format!("/static/{}/../{first}", build_id()),
        format!("/static/{}/%2e%2e/{first}", build_id()),
        format!("/static/{}/{}/", build_id(), first),
        format!("/static/{}/{}", build_id(), first.to_ascii_uppercase()),
        "/static/".to_string(),
        "/static".to_string(),
    ] {
        let r = f.get(&path).await;
        assert_eq!((r.status, r.error().as_str()), (404, "not_found"), "{path}: {}", r.text());
        assert_eq!(r.header("cache-control"), Some("no-store"), "{path}");
    }
    f.stop().await;
}

#[tokio::test]
async fn p3_20_the_shell_and_the_static_files_ask_only_the_question_access_in_the_mode_authzen() {
    let f = start_fixture(Opts::authzen(|_| Answer::yes()).tweak(|s| s.build = build_id().to_string())).await;
    let pdp = f.pdp.as_ref().unwrap();
    let r = f.as_user("alice", Req::get("/")).await;
    assert_eq!(r.status, 200, "{}", r.text());
    let r = f.as_user("alice", Req::get(&format!("/static/{}/{}", build_id(), ASSETS[0].path))).await;
    assert_eq!(r.status, 200, "{}", r.text());
    let asked = pdp.questions();
    assert_eq!(asked.len(), 2, "{asked:?}");
    assert!(asked.iter().all(|q| q.action == "access"), "{asked:?}");
    // No token: no question and no page.
    let r = f.get("/").await;
    assert_eq!((r.status, r.error().as_str()), (401, "unauthenticated"));
    assert_eq!(pdp.questions().len(), 2);
    f.stop().await;
    let f = start_fixture(Opts::authzen(|_| Answer::no()).tweak(|s| s.build = build_id().to_string())).await;
    let r = f.as_user("alice", Req::get("/")).await;
    assert_eq!((r.status, r.error().as_str()), (403, "forbidden"), "{}", r.text());
    assert_eq!(r.member("action").as_str(), Some("access"));
    f.stop().await;
}
