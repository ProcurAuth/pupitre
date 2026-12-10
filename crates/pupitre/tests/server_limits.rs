// SPDX-License-Identifier: MIT OR Apache-2.0
//! The limits of 7.10 at their bounds, each with its code, and the write guard of 7.4.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod server_common;
use std::time::Duration;

use pupitre::server::state::Settings;
use pupitre_core::json::Json;
use server_common::access_support::{Answer, Mode};
use server_common::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

async fn fixture_with(tweak: impl FnOnce(&mut Settings) + 'static) -> Fixture {
    start_fixture(Opts::open().tweak(tweak)).await
}

fn request(target: &str, extra_headers: &str) -> Vec<u8> {
    format!("GET {target} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n{extra_headers}\r\n").into_bytes()
}

fn create(name: &str) -> Req {
    Req::post("/api/files").json(&format!(r#"{{"files":[{{"path":"playbooks/{name}.yml","text":"---\n"}}]}}"#))
}

#[tokio::test]
async fn p7_10_the_request_target_is_bounded_at_8192_bytes() {
    let f = open_fixture().await;
    let ok = format!("/api/{}", "a".repeat(8192 - 5));
    assert_eq!(ok.len(), 8192);
    let r = raw(f.addr, &request(&ok, "")).await;
    assert_eq!((r.status, r.error().as_str()), (404, "not_found"));
    let long = format!("/api/{}", "a".repeat(8192 - 4));
    assert_eq!(long.len(), 8193);
    let r = raw(f.addr, &request(&long, "")).await;
    assert_eq!((r.status, r.error().as_str()), (414, "uri_too_long"));
    assert!(r.header("content-security-policy").is_some());
    assert!(r.header("x-request-id").is_some());
    f.stop().await;
}

#[tokio::test]
async fn p7_10_the_headers_are_bounded_at_100_and_16384_bytes() {
    let f = open_fixture().await;
    // Host and Connection are two of the 100 headers.
    let headers = |n: usize| (0..n).map(|i| format!("X-H{i}: v\r\n")).collect::<String>();
    let r = raw(f.addr, &request("/api/session", &headers(98))).await;
    assert_eq!(r.status, 200, "{}", r.text());
    let r = raw(f.addr, &request("/api/session", &headers(99))).await;
    assert_eq!((r.status, r.error().as_str()), (431, "headers_too_large"));
    // The bytes: a name, a value and 4 bytes of separators count for each header.
    let big = format!("X-Big: {}\r\n", "v".repeat(16384 - 100));
    let r = raw(f.addr, &request("/api/session", &big)).await;
    assert_eq!(r.status, 200, "{}", r.text());
    let big = format!("X-Big: {}\r\n", "v".repeat(16384));
    let r = raw(f.addr, &request("/api/session", &big)).await;
    assert_eq!((r.status, r.error().as_str()), (431, "headers_too_large"));
    f.stop().await;
}

#[tokio::test]
async fn p7_10_a_head_above_the_buffer_of_the_parser_is_refused_without_a_panic() {
    let f = open_fixture().await;
    let huge = format!("X-Huge: {}\r\n", "v".repeat(70_000));
    let mut stream = TcpStream::connect(f.addr).await.unwrap();
    let _ = stream.write_all(&request("/api/session", &huge)).await;
    let mut out = Vec::new();
    let read = tokio::time::timeout(Duration::from_secs(5), stream.read_to_end(&mut out)).await;
    assert!(read.is_ok(), "the connection ends");
    let text = String::from_utf8_lossy(&out).into_owned();
    assert!(text.is_empty() || text.starts_with("HTTP/1.1 431 ") || text.starts_with("HTTP/1.1 400 "), "{text}");
    // The server still serves.
    assert_eq!(f.get("/api/session").await.status, 200);
    f.stop().await;
}

#[tokio::test]
async fn p7_9_a_long_method_token_never_reaches_the_log() {
    let f = open_fixture().await;
    let method = "X".repeat(5000);
    let r = raw(
        f.addr,
        format!("{method} /api/session HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n").as_bytes(),
    )
    .await;
    assert_eq!((r.status, r.error().as_str()), (405, "method_not_allowed"));
    let lines = f.log.events("http.request");
    let line = lines.iter().find(|l| l.as_object().unwrap()["status"] == Json::Int(405)).expect("a log line");
    assert_eq!(line.as_object().unwrap()["method"], Json::str("other"));
    assert!(pupitre_core::json::to_compact(line).len() < 512);
    // A standard method keeps its name in the log.
    assert_eq!(f.send(Req::method("/api/session", "PATCH")).await.status, 405);
    let lines = f.log.events("http.request");
    assert!(lines.iter().any(|l| l.as_object().unwrap()["method"] == Json::str("PATCH")));
    // The 405 gives the header `Allow`.
    let r = f.send(Req::method("/api/session", "DELETE")).await;
    assert_eq!(r.header("allow"), Some("GET, HEAD"));
    f.stop().await;
}

#[tokio::test]
async fn p7_10_the_body_is_bounded_by_the_key() {
    let f = fixture_with(|s| s.max_request_bytes = 1024).await;
    let base = r#"{"files":[{"path":"playbooks/a.yml","text":"---\n"}]}"#;
    // A body of 1,024 bytes passes the limit.
    let at_bound = format!("{base}{}", " ".repeat(1024 - base.len()));
    assert_eq!(at_bound.len(), 1024);
    let r = f.send(Req::post("/api/files").json(&at_bound)).await;
    assert_eq!(r.status, 201, "{}", r.text());
    // A body of 1,025 bytes gives 413, with no write.
    let head = r#"{"files":[{"path":"playbooks/b.yml","text":"---\n"}]}"#;
    let above = format!("{head}{}", " ".repeat(1025 - head.len()));
    assert_eq!(above.len(), 1025);
    let r = f.send(Req::post("/api/files").json(&above)).await;
    assert_eq!((r.status, r.error().as_str()), (413, "payload_too_large"));
    assert!(f.read_file("playbooks/b.yml").is_none());
    // The declared size is checked before the body is read: no byte of it is sent.
    let head = b"POST /api/files HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: 5000\r\n\r\n";
    let r = raw(f.addr, head).await;
    assert_eq!((r.status, r.error().as_str()), (413, "payload_too_large"));
    // A chunked body with no declared size is counted while it is read.
    let chunk = "a".repeat(600);
    let chunked = format!(
        "POST /api/files HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\nContent-Type: application/json\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n{chunk}\r\n{:x}\r\n{chunk}\r\n0\r\n\r\n",
        chunk.len(),
        chunk.len()
    );
    let r = raw(f.addr, chunked.as_bytes()).await;
    assert_eq!((r.status, r.error().as_str()), (413, "payload_too_large"));
    f.stop().await;
}

#[tokio::test]
async fn p2_10_the_depth_of_a_body_is_16() {
    let f = open_fixture().await;
    let nested = |n: usize| format!("{}{}", "[".repeat(n), "]".repeat(n));
    let path = "inventories/production/group_vars/web.yml";
    let body = |depth: usize| format!(r#"{{"target":{{"yaml":["a"]}},"value":{}}}"#, nested(depth));
    // The value is at the depth 1 of the body: 15 levels more is the depth 16. 16 levels is 17.
    let too_deep = f.send(Req::method(&format!("/api/files?path={path}"), "PATCH").json(&body(16))).await;
    assert_eq!((too_deep.status, too_deep.error().as_str()), (400, "bad_request"));
    f.stop().await;
}

#[tokio::test]
async fn p7_10_a_slow_body_gives_408_after_the_key() {
    let f = fixture_with(|s| s.body_read_timeout = Duration::from_millis(300)).await;
    let mut stream = TcpStream::connect(f.addr).await.unwrap();
    stream
        .write_all(b"POST /api/files HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: 100\r\n\r\n{\"files\"")
        .await
        .unwrap();
    let mut out = Vec::new();
    tokio::time::timeout(Duration::from_secs(5), stream.read_to_end(&mut out)).await.unwrap().unwrap();
    let text = String::from_utf8_lossy(&out).into_owned();
    assert!(text.starts_with("HTTP/1.1 408 "), "{text}");
    assert!(text.contains("\"request_timeout\""));
    f.stop().await;
}

#[tokio::test]
async fn p7_10_the_bodies_in_flight_are_bounded() {
    let f = fixture_with(|s| s.max_inflight_bodies = 1).await;
    // The first request holds its place: it sent a part of its body.
    let mut slow = TcpStream::connect(f.addr).await.unwrap();
    slow.write_all(b"POST /api/files HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: 100\r\n\r\n{\"files\"")
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    let r = f.send(create("a")).await;
    assert_eq!((r.status, r.error().as_str()), (503, "server_busy"));
    assert_eq!(r.header("retry-after"), Some("1"));
    assert_eq!(r.member("retryable"), Json::Bool(true));
    // A route with no body takes no place.
    assert_eq!(f.get("/api/session").await.status, 200);
    // The place comes back when the first request ends.
    drop(slow);
    tokio::time::sleep(Duration::from_millis(100)).await;
    let r = f.send(create("a")).await;
    assert_eq!(r.status, 201, "{}", r.text());
    f.stop().await;
}

#[tokio::test]
async fn p7_10_the_open_connections_are_bounded() {
    let f = fixture_with(|s| s.max_connections = 2).await;
    let a = TcpStream::connect(f.addr).await.unwrap();
    let b = TcpStream::connect(f.addr).await.unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    let mut third = TcpStream::connect(f.addr).await.unwrap();
    let mut out = Vec::new();
    tokio::time::timeout(Duration::from_secs(5), third.read_to_end(&mut out)).await.unwrap().unwrap();
    let text = String::from_utf8_lossy(&out).into_owned();
    assert!(text.starts_with("HTTP/1.1 503 "), "{text}");
    assert!(text.contains("Retry-After: 1\r\n") || text.contains("retry-after: 1\r\n"), "{text}");
    assert!(text.contains("\"server_busy\""));
    assert!(text.to_ascii_lowercase().contains("content-security-policy"));
    // A place comes back when a connection closes.
    drop(a);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(f.get("/api/session").await.status, 200);
    drop(b);
    f.stop().await;
}

/// 7.10: one count bounds the connections and the requests that run after their client closed the connection. The
/// requests wait for the PDP after their client left. Idle connections fill the count up to 16, and a new connection
/// is refused. The old count looked at the open connections and at the requests apart, so it accepted it.
#[tokio::test]
async fn p7_10_a_request_of_a_closed_connection_keeps_its_place_in_the_count() {
    let f = start_fixture(Opts::authzen(|_| Answer::yes()).tweak(|s| s.max_connections = 16)).await;
    f.pdp.as_ref().unwrap().set_mode(Mode::Hang);
    for n in 0..6 {
        let req = Req::get("/api/session").header(TOKEN_HEADER, &token_for(&format!("orphan{n}")));
        send_and_half_close(f.addr, req).await;
    }
    tokio::time::sleep(Duration::from_millis(300)).await;
    let orphans = usize::try_from(f.state.inflight_requests()).unwrap();
    assert!(orphans >= 2, "some requests still wait for the PDP: {orphans}");
    assert_eq!(f.state.open_connections(), orphans as u64, "each orphan keeps its place");
    let mut idle = Vec::new();
    for _ in orphans..16 {
        idle.push(TcpStream::connect(f.addr).await.unwrap());
    }
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(f.state.open_connections(), 16);
    let mut extra = TcpStream::connect(f.addr).await.unwrap();
    let mut out = Vec::new();
    tokio::time::timeout(Duration::from_secs(5), extra.read_to_end(&mut out)).await.unwrap().unwrap();
    let text = String::from_utf8_lossy(&out).into_owned();
    assert!(text.starts_with("HTTP/1.1 503 "), "{text}");
    drop(idle);
    f.stop().await;
}

#[tokio::test]
async fn p7_10_a_slow_head_closes_the_connection_after_the_key() {
    let f = fixture_with(|s| s.header_read_timeout = Duration::from_millis(300)).await;
    let mut stream = TcpStream::connect(f.addr).await.unwrap();
    stream.write_all(b"GET /api/session HTTP/1.1\r\nHost: localhost\r\n").await.unwrap();
    let mut out = Vec::new();
    let read = tokio::time::timeout(Duration::from_secs(5), stream.read_to_end(&mut out)).await;
    assert!(read.is_ok(), "the connection is closed");
    assert!(out.is_empty(), "no answer for an incomplete head: {:?}", String::from_utf8_lossy(&out));
    f.stop().await;
}

#[tokio::test]
async fn p7_10_an_idle_connection_closes_after_the_key() {
    let f = fixture_with(|s| s.idle_timeout = Duration::from_millis(300)).await;
    let mut stream = TcpStream::connect(f.addr).await.unwrap();
    stream.write_all(b"GET /api/session HTTP/1.1\r\nHost: localhost\r\n\r\n").await.unwrap();
    let mut buf = vec![0u8; 4096];
    let n = tokio::time::timeout(Duration::from_secs(2), stream.read(&mut buf)).await.unwrap().unwrap();
    assert!(String::from_utf8_lossy(&buf[..n]).starts_with("HTTP/1.1 200 "));
    // The connection is kept for a second request.
    stream.write_all(b"GET /api/session HTTP/1.1\r\nHost: localhost\r\n\r\n").await.unwrap();
    let n = tokio::time::timeout(Duration::from_secs(2), stream.read(&mut buf)).await.unwrap().unwrap();
    assert!(String::from_utf8_lossy(&buf[..n]).starts_with("HTTP/1.1 200 "));
    // Then it is idle, and the server closes it.
    let n = tokio::time::timeout(Duration::from_secs(3), stream.read(&mut buf)).await.expect("closed in time").unwrap();
    assert_eq!(n, 0);
    f.stop().await;
}

#[tokio::test]
async fn p7_10_a_stop_waits_for_the_grace_and_closes_the_listeners() {
    let f = fixture_with(|s| s.shutdown_grace = Duration::from_millis(200)).await;
    let addr = f.addr;
    f.stop().await;
    assert!(TcpStream::connect(addr).await.is_err(), "the listener is closed");
}

/// 7.10: a connection that is still open at the end of `server.shutdown_grace` is closed. The stop waits for the
/// grace, and then it closes the connection that remains.
#[tokio::test]
async fn p7_10_the_stop_closes_a_connection_that_remains_after_the_grace() {
    let f = fixture_with(|s| s.shutdown_grace = Duration::from_millis(400)).await;
    let mut held = TcpStream::connect(f.addr).await.unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    let started = std::time::Instant::now();
    f.stop().await;
    let waited = started.elapsed();
    assert!(waited >= Duration::from_millis(350), "the stop waited for the grace: {waited:?}");
    assert!(waited < Duration::from_secs(5), "the stop ended: {waited:?}");
    let mut buf = [0u8; 16];
    let read = tokio::time::timeout(Duration::from_secs(2), held.read(&mut buf)).await.expect("closed in time");
    assert!(matches!(read, Ok(0) | Err(_)), "the held connection is closed: {read:?}");
}

// The write guard of 7.4.

#[tokio::test]
async fn p7_4_the_fetch_metadata_decides_a_write_first() {
    let f = open_fixture().await;
    for (value, ok) in [("same-origin", true), ("none", true), ("cross-site", false), ("same-site", false), ("", false)]
    {
        let r = f.send(create(&format!("g{}", value.len())).header("Sec-Fetch-Site", value)).await;
        if ok {
            assert_eq!(r.status, 201, "{value}: {}", r.text());
        } else {
            assert_eq!((r.status, r.error().as_str()), (403, "cross_site_request"), "{value:?}");
        }
    }
    // The guard covers each write method and no read.
    let put = Req::put("/api/files?path=a.yml").header("Sec-Fetch-Site", "cross-site").json(r#"{"text":"x"}"#).create();
    assert_eq!(f.send(put).await.error(), "cross_site_request");
    let patch = Req::method("/api/files?path=a.yml", "PATCH").header("Sec-Fetch-Site", "cross-site").json("{}");
    assert_eq!(f.send(patch).await.error(), "cross_site_request");
    let delete = Req::delete("/api/keys/k").header("Sec-Fetch-Site", "cross-site");
    assert_eq!(f.send(delete).await.error(), "cross_site_request");
    let cancel =
        Req::post("/api/runs/0193a1f2-7c4e-7d10-8a3b-5c2e9f0d1a42/cancel").header("Sec-Fetch-Site", "cross-site");
    assert_eq!(f.send(cancel).await.error(), "cross_site_request");
    assert_eq!(f.send(Req::get("/api/session").header("Sec-Fetch-Site", "cross-site")).await.status, 200);
    // Nothing was written by a refused request.
    for refused in ["g10", "g9", "g0"] {
        assert!(f.read_file(&format!("playbooks/{refused}.yml")).is_none(), "{refused}");
    }
    assert!(f.read_file("playbooks/g11.yml").is_some(), "same-origin is a normal write");
    assert!(f.read_file("a.yml").is_none());
    f.stop().await;
}

#[tokio::test]
async fn p7_4_the_origin_must_equal_the_host_when_there_is_no_fetch_metadata() {
    let f = open_fixture().await;
    let host = f.addr.to_string();
    let send = |origin: &str, name: &str| f.send(create(name).header("Origin", origin));
    assert_eq!(send(&format!("http://{host}"), "one").await.status, 201);
    for bad in [
        "http://other.example.invalid",
        "https://127.0.0.1:1",
        "null",
        "http://127.0.0.1",
        &format!("http://{host}.evil.example.invalid"),
    ] {
        let r = send(bad, "bad").await;
        assert_eq!((r.status, r.error().as_str()), (403, "cross_site_request"), "{bad}");
    }
    assert!(f.read_file("playbooks/bad.yml").is_none());
    // Sec-Fetch-Site wins: a matching Origin does not save a cross-site request.
    let r =
        f.send(create("bad").header("Origin", &format!("http://{host}")).header("Sec-Fetch-Site", "cross-site")).await;
    assert_eq!(r.error(), "cross_site_request");
    f.stop().await;
}

#[tokio::test]
async fn p7_4_a_body_needs_the_media_type_json() {
    let f = open_fixture().await;
    let body = r#"{"files":[{"path":"playbooks/m.yml","text":"---\n"}]}"#;
    for (n, ok) in
        ["application/json", "application/json; charset=utf-8", "Application/JSON;charset=UTF-8"].iter().enumerate()
    {
        let body = body.replace("m.yml", &format!("m{n}.yml"));
        let r = f.send(Req::post("/api/files").header("Content-Type", ok).raw_body(body.as_bytes())).await;
        assert_eq!(r.status, 201, "{ok}: {}", r.text());
    }
    for bad in [
        "text/plain",
        "application/x-www-form-urlencoded",
        "application/json; charset=latin1",
        "application/json; boundary=x",
        "application/vnd.api+json",
    ] {
        let r = f.send(Req::post("/api/files").header("Content-Type", bad).raw_body(body.as_bytes())).await;
        assert_eq!((r.status, r.error().as_str()), (415, "unsupported_media_type"), "{bad}");
    }
    let r = f.send(Req::post("/api/files").raw_body(body.as_bytes())).await;
    assert_eq!((r.status, r.error().as_str()), (415, "unsupported_media_type"), "no Content-Type");
    // A request with no body has no media type to check.
    let r = f.send(Req::post("/api/runs/0193a1f2-7c4e-7d10-8a3b-5c2e9f0d1a42/cancel")).await;
    assert_eq!(r.status, 404);
    f.stop().await;
}

#[tokio::test]
async fn p7_4_no_answer_has_a_cors_header_or_a_cookie() {
    let f = open_fixture().await;
    for r in [
        f.send(Req::get("/api/session").header("Origin", "http://other.example.invalid")).await,
        f.send(
            Req::method("/api/session", "OPTIONS")
                .header("Origin", "http://other.example.invalid")
                .header("Access-Control-Request-Method", "PUT"),
        )
        .await,
        f.send(Req::post("/api/files").header("Origin", "http://other.example.invalid").json("{}")).await,
    ] {
        assert!(
            r.headers.iter().all(|(n, _)| !n.to_ascii_lowercase().starts_with("access-control-")),
            "{:?}",
            r.headers
        );
        assert!(r.header("set-cookie").is_none());
    }
    f.stop().await;
}
