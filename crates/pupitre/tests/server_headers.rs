// SPDX-License-Identifier: MIT OR Apache-2.0
//! The headers of each answer (5.3, 7.5): the security headers, `X-Request-Id`, `Cache-Control`,
//! and the answer of `HEAD`.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod server_common;
use std::time::Duration;

use server_common::*;
use tokio::io::AsyncReadExt;
use tokio::net::TcpStream;

const CSP: &str = "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' data:; font-src 'self'; \
    connect-src 'self'; base-uri 'self'; form-action 'self'; frame-ancestors 'none'; worker-src 'self'";

fn assert_security_headers(r: &Resp, what: &str) {
    assert_eq!(r.header("content-security-policy"), Some(CSP), "{what}");
    assert_eq!(r.header("x-content-type-options"), Some("nosniff"), "{what}");
    assert_eq!(r.header("x-frame-options"), Some("DENY"), "{what}");
    assert_eq!(r.header("referrer-policy"), Some("same-origin"), "{what}");
    assert_eq!(r.header("cross-origin-resource-policy"), Some("same-origin"), "{what}");
    assert_eq!(r.header("cross-origin-opener-policy"), Some("same-origin"), "{what}");
    assert_eq!(
        r.header("permissions-policy"),
        Some("camera=(), microphone=(), geolocation=(), payment=(), usb=()"),
        "{what}"
    );
    let id = r.header("x-request-id").unwrap_or_else(|| panic!("{what}: no X-Request-Id"));
    assert!(!id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_graphic()), "{what}: {id}");
    assert!(r.header("set-cookie").is_none(), "{what}");
    assert!(r.headers.iter().all(|(n, _)| !n.to_ascii_lowercase().starts_with("access-control-")), "{what}");
}

#[tokio::test]
async fn p7_5_each_answer_of_the_main_listener_has_the_security_headers() {
    let f = open_fixture().await;
    let write = Req::post("/api/files").json("{}");
    let cross = Req::post("/api/files").header("Sec-Fetch-Site", "cross-site").json("{}");
    let media = Req::post("/api/files").header("Content-Type", "text/plain").raw_body(b"x");
    let cases = vec![
        ("200 json", f.send(Req::get("/api/session")).await, 200),
        ("400", f.send(Req::get("/api/files")).await, 400),
        ("400 body", f.send(write).await, 400),
        ("403", f.send(cross).await, 403),
        ("404 route", f.send(Req::get("/nothing")).await, 404),
        ("404 file", f.send(Req::get("/api/files?path=playbooks/none.yml")).await, 404),
        ("405", f.send(Req::method("/api/session", "PUT")).await, 405),
        ("415", f.send(media).await, 415),
        ("421", send_with_host(f.addr, "attacker.example", Req::get("/api/session")).await, 421),
    ];
    for (what, r, status) in &cases {
        assert_eq!(r.status, *status, "{what}: {}", r.text());
        assert_security_headers(r, what);
    }
    // The action document has them too.
    assert_security_headers(&f.get("/.well-known/procurauth/actions").await, "actions");
    f.stop().await;
}

#[tokio::test]
async fn p5_3_each_api_answer_is_not_stored_and_each_request_has_its_own_id() {
    let f = open_fixture().await;
    let a = f.get("/api/session").await;
    let b = f.get("/api/session").await;
    assert_eq!(a.header("cache-control"), Some("no-store"));
    assert_ne!(a.header("x-request-id"), b.header("x-request-id"));
    // An error answer carries the same id in the header, in the log and in no other place.
    let e = f.get("/api/files").await;
    assert_eq!(e.header("cache-control"), Some("no-store"));
    let id = e.header("x-request-id").unwrap().to_string();
    let lines = f.log.events("http.request");
    assert!(lines.iter().any(|l| l.as_object().unwrap()["request_id"].as_str() == Some(id.as_str())), "{lines:?}");
    // A client value of `X-Request-Id` is not taken.
    let c = f.send(Req::get("/api/session").header("X-Request-Id", "mine")).await;
    assert_ne!(c.header("x-request-id"), Some("mine"));
    f.stop().await;
}

#[tokio::test]
async fn p5_3_head_gives_the_headers_of_get_and_no_body() {
    let f = open_fixture().await;
    for path in ["/api/session", "/api/tree", "/api/files?path=ansible.cfg", "/.well-known/procurauth/actions"] {
        let g = f.get(path).await;
        let h = f.send(Req::head(path)).await;
        assert_eq!(h.status, g.status, "{path}");
        assert!(h.body.is_empty(), "{path}");
        assert_eq!(h.header("content-type"), g.header("content-type"), "{path}");
        assert_eq!(h.header("content-length"), Some(g.body.len().to_string().as_str()), "{path}");
        assert_security_headers(&h, path);
    }
    // `HEAD` of an error has no body either.
    let h = f.send(Req::head("/api/files")).await;
    assert_eq!(h.status, 400);
    assert!(h.body.is_empty());
    f.stop().await;
}

/// 7.5: the page shell, a static file and the bare `503` of a connection above the limit have the headers
/// too.
#[tokio::test]
async fn p7_5_the_shell_the_static_files_and_the_bare_503_have_the_security_headers() {
    let f = start_fixture(Opts::open().tweak(|s| s.max_connections = 3)).await;
    assert_security_headers(&f.get("/").await, "shell");
    assert_security_headers(&f.get("/static/none/none.js").await, "static file");
    let held = [
        TcpStream::connect(f.addr).await.unwrap(),
        TcpStream::connect(f.addr).await.unwrap(),
        TcpStream::connect(f.addr).await.unwrap(),
    ];
    tokio::time::sleep(Duration::from_millis(100)).await;
    let mut refused = TcpStream::connect(f.addr).await.unwrap();
    let mut out = Vec::new();
    tokio::time::timeout(Duration::from_secs(5), refused.read_to_end(&mut out)).await.unwrap().unwrap();
    let text = String::from_utf8_lossy(&out).to_ascii_lowercase();
    assert!(text.starts_with("http/1.1 503 "), "{text}");
    for header in [
        format!("content-security-policy: {}\r\n", CSP.to_ascii_lowercase()),
        "x-content-type-options: nosniff\r\n".to_string(),
        "x-frame-options: deny\r\n".to_string(),
        "referrer-policy: same-origin\r\n".to_string(),
        "cross-origin-resource-policy: same-origin\r\n".to_string(),
        "cross-origin-opener-policy: same-origin\r\n".to_string(),
        "permissions-policy: camera=(), microphone=(), geolocation=(), payment=(), usb=()\r\n".to_string(),
        "x-request-id: ".to_string(),
    ] {
        assert!(text.contains(&header), "{header}: {text}");
    }
    drop(held);
    f.stop().await;
}
