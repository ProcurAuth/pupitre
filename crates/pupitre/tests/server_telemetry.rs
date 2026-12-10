// SPDX-License-Identifier: MIT OR Apache-2.0
//! The spans (6.32): the server exports `http.request`, `access.decide` and `store.<method>` with
//! OTLP over HTTP to a collector, with `service.name` and no secret or file content.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod server_common;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use pupitre_core::json::Json;
use server_common::access_support::Answer;
use server_common::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

/// A collector on `127.0.0.1`. It keeps each path and each body that it receives.
struct Collector {
    url: String,
    seen: Arc<Mutex<Vec<(String, String)>>>,
    status: Arc<Mutex<u16>>,
}

impl Collector {
    async fn start() -> Collector {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let status = Arc::new(Mutex::new(200u16));
        let (s, st) = (seen.clone(), status.clone());
        tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else { return };
                let (s, st) = (s.clone(), st.clone());
                tokio::spawn(async move {
                    let mut buf = Vec::new();
                    let mut chunk = [0u8; 4096];
                    loop {
                        let n = stream.read(&mut chunk).await.unwrap_or(0);
                        if n == 0 {
                            return;
                        }
                        buf.extend_from_slice(&chunk[..n]);
                        let Some(end) = buf.windows(4).position(|w| w == b"\r\n\r\n") else { continue };
                        let head = String::from_utf8_lossy(&buf[..end]).into_owned();
                        let len: usize = head
                            .lines()
                            .find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length: ").map(str::to_string))
                            .and_then(|v| v.trim().parse().ok())
                            .unwrap_or(0);
                        if buf.len() < end + 4 + len {
                            continue;
                        }
                        let path = head.split_whitespace().nth(1).unwrap_or("").to_string();
                        let body = String::from_utf8_lossy(&buf[end + 4..end + 4 + len]).into_owned();
                        s.lock().unwrap().push((path, body));
                        let code = *st.lock().unwrap();
                        let _ = stream
                            .write_all(
                                format!("HTTP/1.1 {code} X\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                                    .as_bytes(),
                            )
                            .await;
                        return;
                    }
                });
            }
        });
        Collector { url, seen, status }
    }

    fn spans(&self) -> Vec<Json> {
        let mut out = Vec::new();
        for (_, body) in self.seen.lock().unwrap().iter() {
            let doc = to_json(&serde_json::from_str::<serde_json::Value>(body).unwrap());
            let rs = &doc.as_object().unwrap()["resourceSpans"].as_array().unwrap()[0];
            for ss in rs.as_object().unwrap()["scopeSpans"].as_array().unwrap() {
                out.extend(ss.as_object().unwrap()["spans"].as_array().unwrap().iter().cloned());
            }
        }
        out
    }
}

fn names(spans: &[Json]) -> Vec<String> {
    spans.iter().map(|s| s.as_object().unwrap()["name"].as_str().unwrap().to_string()).collect()
}

fn attr(span: &Json, key: &str) -> Option<String> {
    span.as_object().unwrap()["attributes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a.as_object().unwrap()["key"].as_str() == Some(key))
        .map(|a| a.as_object().unwrap()["value"].as_object().unwrap()["stringValue"].as_str().unwrap().to_string())
}

#[tokio::test]
async fn p6_32_a_request_exports_http_request_with_its_children_in_one_trace() {
    let c = Collector::start().await;
    let f = start_fixture(Opts::authzen(|_| Answer::yes()).telemetry(&c.url, Duration::from_millis(50), 1000)).await;
    let body = r#"{"files":[{"path":"playbooks/span.yml","text":"SECRET-FILE-CONTENT: 1\n"}]}"#;
    let r = f.as_user("alice", Req::post("/api/files").json(body)).await;
    assert_eq!(r.status, 201, "{}", r.text());
    // The spans end one by one, and a batch can hold only a part of them.
    eventually("the export reaches the collector", || {
        let n = names(&c.spans());
        ["http.request", "access.decide", "store.create_files"].iter().all(|w| n.iter().any(|x| x == w))
    })
    .await;
    let seen_all = c.seen.lock().unwrap().clone();
    assert!(seen_all.iter().all(|(path, _)| path == "/v1/traces"), "{seen_all:?}");
    let spans = c.spans();
    let n = names(&spans);
    for want in ["http.request", "access.decide", "store.create_files"] {
        assert!(n.iter().any(|x| x == want), "{want} in {n:?}");
    }
    // The children share the trace of the root, and have the root as parent.
    let root = spans.iter().find(|s| s.as_object().unwrap()["name"].as_str() == Some("http.request")).unwrap();
    let root_id = root.as_object().unwrap()["spanId"].as_str().unwrap().to_string();
    let trace = root.as_object().unwrap()["traceId"].as_str().unwrap().to_string();
    for s in spans.iter().filter(|s| s.as_object().unwrap()["name"].as_str() != Some("http.request")) {
        let m = s.as_object().unwrap();
        if m["name"].as_str().unwrap().starts_with("store.poll") {
            continue;
        }
        assert_eq!(m["traceId"].as_str(), Some(trace.as_str()));
        assert_eq!(m["parentSpanId"].as_str(), Some(root_id.as_str()));
    }
    assert_eq!(attr(root, "route").as_deref(), Some("POST /api/files"));
    assert_eq!(attr(root, "status").as_deref(), Some("201"));
    // The resource has `service.name`.
    let doc = to_json(&serde_json::from_str::<serde_json::Value>(&c.seen.lock().unwrap()[0].1).unwrap());
    let resource =
        doc.as_object().unwrap()["resourceSpans"].as_array().unwrap()[0].as_object().unwrap()["resource"].clone();
    assert_eq!(attr(&resource, "service.name").as_deref(), Some("pupitre-test"));
    // No span, and no part of the export, holds the content of a file or the token.
    let all: String = c.seen.lock().unwrap().iter().map(|(_, b)| b.clone()).collect();
    assert!(!all.contains("SECRET-FILE-CONTENT"));
    assert!(!all.contains(&token_for("alice")));
    assert!(!all.contains("alice"), "no subject in a span");
    f.stop().await;
}

#[tokio::test]
async fn p6_32_a_full_queue_drops_the_new_span_and_counts_it() {
    // Nothing receives the export: the interval is long, so the queue fills.
    let f = start_fixture(Opts::open().telemetry("http://127.0.0.1:9", Duration::from_secs(3600), 2)).await;
    for _ in 0..5 {
        assert_eq!(f.get("/api/session").await.status, 200);
    }
    let state = f.state.clone();
    eventually("the spans are queued", || state.telemetry.dropped() >= 3).await;
    assert_eq!(f.state.telemetry.queued(), 2);
    let text = f.ops_get("/metrics").await.text();
    let line = text.lines().find(|l| l.starts_with("pupitre_telemetry_spans_dropped_total ")).unwrap();
    let n: u64 = line.rsplit(' ').next().unwrap().parse().unwrap();
    assert!(n >= 3, "{line}");
    f.stop().await;
}

#[tokio::test]
async fn p6_32_a_failed_export_logs_one_line_and_the_server_keeps_serving() {
    let c = Collector::start().await;
    *c.status.lock().unwrap() = 500;
    let f = start_fixture(Opts::open().telemetry(&c.url, Duration::from_millis(50), 1000)).await;
    for _ in 0..3 {
        assert_eq!(f.get("/api/session").await.status, 200);
        tokio::time::sleep(Duration::from_millis(80)).await;
    }
    let log = f.log.clone();
    eventually("export_failed", || !log.events("telemetry.export_failed").is_empty()).await;
    // One line for one change of state.
    assert_eq!(f.log.events("telemetry.export_failed").len(), 1);
    *c.status.lock().unwrap() = 200;
    assert_eq!(f.get("/api/session").await.status, 200);
    let log = f.log.clone();
    eventually("export_recovered", || !log.events("telemetry.export_recovered").is_empty()).await;
    assert_eq!(f.ops_get("/readyz").await.status, 200);
    f.stop().await;
}

#[tokio::test]
async fn p6_32_with_telemetry_off_no_span_is_queued() {
    let f = open_fixture().await;
    assert_eq!(f.get("/api/session").await.status, 200);
    assert!(!f.state.telemetry.is_enabled());
    assert_eq!(f.state.telemetry.queued(), 0);
    f.stop().await;
}
