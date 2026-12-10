// SPDX-License-Identifier: MIT OR Apache-2.0
//! A client that closes the connection does not cancel a request (3.13, 7.10): the write, the
//! model of the volume and the log stay in step with the folder.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod server_common;
use std::time::Duration;

use server_common::*;

fn create_body(name: &str) -> String {
    format!(r#"{{"files":[{{"path":"playbooks/{name}.yml","text":"---\n- hosts: all\n  tasks: []\n"}}]}}"#)
}

#[tokio::test]
async fn p3_13_a_closed_connection_does_not_cancel_a_write() {
    let f = open_fixture().await;
    for n in 0..8 {
        send_and_half_close(f.addr, Req::post("/api/files").json(&create_body(&format!("gone{n}")))).await;
        // The server reads the head before the next client connects.
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let state = f.state.clone();
    eventually("the requests end", || state.inflight_requests() == 0).await;
    let log = f.log.clone();
    eventually("the lines of the writes", || log.events("file.written").len() == 8).await;
    for n in 0..8 {
        assert!(f.read_file(&format!("playbooks/gone{n}.yml")).is_some(), "gone{n}");
    }
    // The model of the volume knows the new files, and the request line is in the log with its status.
    let model = f.state.volume.current();
    assert!(model.model.playbooks.iter().any(|p| p.path.as_str() == "playbooks/gone7.yml"));
    let lines = f.log.events("http.request");
    assert_eq!(
        lines.iter().filter(|l| l.as_object().unwrap()["status"] == pupitre_core::json::Json::Int(201)).count(),
        8
    );
    assert_eq!(f.ops_get("/readyz").await.status, 200);
    f.stop().await;
}

#[tokio::test]
async fn p7_10_a_request_of_a_closed_connection_stays_in_the_count_until_it_ends() {
    let f = open_fixture().await;
    // A request that waits for its body holds a slot. The client closes the connection.
    send_and_half_close(f.addr, Req::put("/api/files?path=playbooks/late.yml").create().json(r#"{"text":"---\n"}"#))
        .await;
    let (state, log) = (f.state.clone(), f.log.clone());
    eventually("the write ends", || log.events("file.written").len() == 1).await;
    eventually("the count goes to zero", || state.inflight_requests() == 0).await;
    assert_eq!(f.read_file("playbooks/late.yml").as_deref(), Some("---\n"));
    // The metrics keep the request.
    let text = f.ops_get("/metrics").await.text();
    assert!(text.contains("pupitre_http_requests_total{route=\"PUT /api/files\",status=\"201\"} 1"), "{text}");
    tokio::time::sleep(Duration::from_millis(50)).await;
    f.stop().await;
}

/// 5.4, 6.30: a request whose task ends with no answer gives `500 internal_error`. The log has the event
/// `server.internal_error` with the route `unmatched` and a detail, the line `http.request` with the status 500,
/// and the metrics count the request. The log has no other event for it.
#[tokio::test]
async fn p5_4_a_request_that_ends_with_no_answer_is_logged_and_counted() {
    let f = open_fixture().await;
    let response = pupitre::server::pipeline::lost_request_answer(
        &f.state,
        "rid-lost",
        &http::Method::GET,
        std::time::Instant::now(),
        "the task of the request panicked",
    );
    assert_eq!(response.status(), 500);
    let internal = f.log.events("server.internal_error");
    assert_eq!(internal.len(), 1);
    let line = internal[0].as_object().unwrap();
    assert_eq!(line["route"].as_str(), Some("unmatched"));
    assert_eq!(line["detail"].as_str(), Some("the task of the request panicked"));
    let lines = f.log.events("http.request");
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].as_object().unwrap()["status"], pupitre_core::json::Json::Int(500));
    assert!(f.log.events("http.handler_failed").is_empty());
    let text = f.ops_get("/metrics").await.text();
    assert!(text.contains("pupitre_http_requests_total{route=\"unmatched\",status=\"500\"} 1"), "{text}");
    f.stop().await;
}
