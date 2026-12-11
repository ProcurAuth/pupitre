// SPDX-License-Identifier: MIT OR Apache-2.0
//! The check of the header `Host` against `server.allowed_hosts` (7.4): a request for a name that
//! the configuration does not list gets `421 misdirected_request`, before each route.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod server_common;
use pupitre::config::hosts::HostPattern;
use server_common::*;

const BODY: &str = r#"{"files":[{"path":"playbooks/staging.yml","text":"---\n"}]}"#;

#[tokio::test]
async fn p7_4_a_rebound_name_gets_421_also_with_a_matching_origin() {
    let f = open_fixture().await;
    // The attack: the name is the attacker's, and `Origin` and `Sec-Fetch-Site` agree with it.
    let post = Req::post("/api/files")
        .header("Origin", "http://attacker.example")
        .header("Sec-Fetch-Site", "same-origin")
        .json(BODY);
    let r = send_with_host(f.addr, "attacker.example", post).await;
    assert_eq!((r.status, r.error().as_str()), (421, "misdirected_request"), "{}", r.text());
    assert!(f.read_file("playbooks/staging.yml").is_none());
    // A read has the same answer: a page that a rebound name serves reads the answers.
    for path in ["/api/session", "/", "/static/x/js/app.js", "/nothing", "/.well-known/procurauth/actions"] {
        let r = send_with_host(f.addr, "attacker.example:8080", Req::get(path)).await;
        assert_eq!((r.status, r.error().as_str()), (421, "misdirected_request"), "{path}");
        assert_eq!(r.header("x-content-type-options"), Some("nosniff"));
        assert_eq!(r.header("cache-control"), Some("no-store"));
    }
    // The same request with a name of the list works.
    for host in ["localhost", "LOCALHOST:9999", "127.0.0.1:1"] {
        let r = send_with_host(f.addr, host, Req::get("/api/session")).await;
        assert_eq!(r.status, 200, "{host}");
    }
    f.stop().await;
}

#[tokio::test]
async fn p7_4_a_name_that_only_looks_like_a_listed_name_gets_421() {
    let f = open_fixture().await;
    for host in [
        "localhost.attacker.example",
        "attacker.example.localhost.attacker.example",
        "127.0.0.1.attacker.example",
        "localhost@attacker.example",
        "localhost:80:80",
        "localhost:x",
        "",
        " ",
        "[::2]",
        "127.0.0.2",
    ] {
        let r = send_with_host(f.addr, host, Req::get("/api/session")).await;
        assert_eq!((r.status, r.error().as_str()), (421, "misdirected_request"), "{host:?}");
    }
    f.stop().await;
}

#[tokio::test]
async fn p7_4_no_host_two_hosts_or_a_foreign_authority_get_421() {
    let f = open_fixture().await;
    let one = raw(f.addr, b"GET /api/session HTTP/1.0\r\n\r\n").await;
    assert_eq!((one.status, one.error().as_str()), (421, "misdirected_request"));
    let two = raw(
        f.addr,
        b"GET /api/session HTTP/1.1\r\nHost: localhost\r\nHost: attacker.example\r\nConnection: close\r\n\r\n",
    )
    .await;
    assert_eq!((two.status, two.error().as_str()), (421, "misdirected_request"));
    let absolute = raw(
        f.addr,
        b"GET http://attacker.example/api/session HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
    )
    .await;
    assert_eq!((absolute.status, absolute.error().as_str()), (421, "misdirected_request"));
    let own =
        raw(f.addr, b"GET http://localhost/api/session HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n").await;
    assert_eq!(own.status, 200);
    f.stop().await;
}

#[tokio::test]
async fn p7_4_a_body_with_a_foreign_host_closes_the_connection() {
    let f = open_fixture().await;
    let r = send_with_host(f.addr, "attacker.example", Req::post("/api/files").json(BODY)).await;
    assert_eq!(r.status, 421);
    assert_eq!(r.header("connection"), Some("close"));
    f.stop().await;
}

#[tokio::test]
async fn p7_4_the_configured_list_decides_with_names_and_ports() {
    let tweak = |s: &mut pupitre::server::state::Settings| {
        s.allowed_hosts = ["pupitre.example.invalid", "edge.example.invalid:8443"]
            .iter()
            .map(|t| HostPattern::parse(t).unwrap())
            .collect();
    };
    let f = start_fixture(Opts::open().tweak(tweak)).await;
    for (host, status) in [
        ("pupitre.example.invalid", 200),
        ("Pupitre.Example.Invalid:8080", 200),
        ("edge.example.invalid:8443", 200),
        ("edge.example.invalid", 421),
        ("edge.example.invalid:8444", 421),
        ("localhost", 421),
        ("127.0.0.1", 421),
    ] {
        let r = send_with_host(f.addr, host, Req::get("/api/session")).await;
        assert_eq!(r.status, status, "{host}");
    }
    f.stop().await;
}

#[tokio::test]
async fn p5_2_each_route_of_the_main_listener_is_served_from_the_root_and_the_ops_routes_stay_apart() {
    let f = start_fixture(Opts::open()).await;
    assert_eq!(f.get("/api/session").await.status, 200);
    assert_eq!(f.get("/api/tree").await.status, 200);
    // The server does not know a prefix: a proxy removes it before the request arrives.
    for path in
        ["/pupitre/api/session", "/pupitre/api/tree", "/pupitre/", "/pupitre/static/abcdef123456/css/tokens.css"]
    {
        assert_eq!(f.get(path).await.status, 404, "{path}");
    }
    assert_eq!(f.ops_get("/livez").await.status, 200);
    f.stop().await;
}
