// SPDX-License-Identifier: MIT OR Apache-2.0
//! The signer route (5.22): the long poll of the page relay (4.24).
//!
//! The pipeline asks the question `access` before this handler runs (3.20). Then the handler:
//!
//! 1. reads the body with the closed shape of 5.22 (`400` for a body that is not valid, a `channel`
//!    that is not base64 of 32 bytes, an `n` or a signature that is not valid);
//! 2. reads the run (`404` for a run that does not exist), and compares the SHA-256 of the 32 bytes
//!    of `channel` with the `channel_hash` of the record in constant time (`403 wrong_channel`);
//! 3. for a run that ended: `409 run_finished` when the body has replies, else `200` with the state
//!    `done`;
//! 4. writes the time of the poll, so the relay is `attached` (4.24), and writes the replies;
//! 5. holds the poll until an open request has `n` above `after`, the run ends, a newer poll of the same
//!    run takes the place of this one, or the long poll time of 25 s ends.
//!
//! The relay is the store (`pupitre_runner::Relay`): in the profile `volume` the memory of this
//! process, in the profile `postgres` the rows of `sign_requests`. The route polls the store every
//! 200 ms (2.25). A row with a wrong MAC is never given: the store drops it, and the pipeline writes
//! the event `relay.mac_refused` after the request (6.30).

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use http::StatusCode;
use pupitre_core::ids::RunId;
use pupitre_core::json::{Json, Members};
use pupitre_runner::Relay;
use pupitre_runner::broker::known_hosts::base64_decode;
use pupitre_runner::relay::{MAX_REQUESTS_PER_ANSWER, POLL_PERIOD};
use pupitre_runner::signer::wire::Reader;
use pupitre_store::StoreError;
use pupitre_store::types::{SignRefusal, SignReply};
use sha2::{Digest, Sha256};
use tokio::sync::Notify;

use super::seal_key::base64_standard;
use super::{HandlerResult, Request};
use crate::server::ctx::{body_json, store_error};
use crate::server::error::{ApiError, Code};
use crate::server::response::json_response;
use crate::server::state::State;

/// The long poll time (7.10): the route holds a poll for 25 s at most.
pub const LONG_POLL: Duration = Duration::from_secs(25);

/// The bytes of a signature at most: the cap of the column of 2.25.
const MAX_SIGNATURE_BYTES: usize = 4096;

/// The poll that is open for each run of each instance. The key holds the address of the run store of the
/// instance: two instances in one process do not share a poll. A newer poll of the run ends the older one.
type PollKey = (usize, RunId);
type PollTable = Mutex<HashMap<PollKey, (u64, Arc<Notify>)>>;
static POLLS: OnceLock<PollTable> = OnceLock::new();
static TICKET: AtomicU64 = AtomicU64::new(1);

/// The place of a poll in `POLLS`: it leaves the map when the poll ends, also when the request is dropped.
struct PollSlot {
    key: PollKey,
    ticket: u64,
    ended: Arc<Notify>,
}

impl PollSlot {
    /// Take the place of the poll of the run. The older poll ends with `200` and no request.
    fn take(key: PollKey) -> PollSlot {
        let ticket = TICKET.fetch_add(1, Ordering::Relaxed);
        let ended = Arc::new(Notify::new());
        let mut map = POLLS.get_or_init(Mutex::default).lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, older)) = map.insert(key, (ticket, ended.clone())) {
            older.notify_one();
        }
        PollSlot { key, ticket, ended }
    }
}

impl Drop for PollSlot {
    fn drop(&mut self) {
        let mut map = POLLS.get_or_init(Mutex::default).lock().unwrap_or_else(PoisonError::into_inner);
        if map.get(&self.key).is_some_and(|(t, _)| *t == self.ticket) {
            map.remove(&self.key);
        }
    }
}

/// One reply of the body: the signature or the refusal of the page.
struct Reply {
    n: u64,
    reply: SignReply,
}

/// The body of 5.22.
struct Body {
    channel: [u8; 32],
    after: u64,
    replies: Vec<Reply>,
}

fn parse_reply(value: &Json) -> Result<Reply, ApiError> {
    let mut m = Members::of(value).map_err(|_| ApiError::bad_request())?;
    let n = m.take("n").and_then(|v| v.as_u64()).filter(|n| *n > 0).ok_or_else(ApiError::bad_request)?;
    let (signature, refused) = (m.take("signature"), m.take("refused"));
    if !m.finish().is_empty() {
        return Err(ApiError::bad_request());
    }
    let reply = match (signature, refused) {
        (Some(sig), None) => {
            let bytes = sig.as_str().and_then(|t| base64_decode(t.as_bytes())).ok_or_else(ApiError::bad_request)?;
            if bytes.is_empty() || bytes.len() > MAX_SIGNATURE_BYTES {
                return Err(ApiError::bad_request());
            }
            SignReply::Signature(bytes)
        }
        (None, Some(code)) => {
            SignReply::Refused(code.as_str().and_then(SignRefusal::from_name).ok_or_else(ApiError::bad_request)?)
        }
        _ => return Err(ApiError::bad_request()),
    };
    Ok(Reply { n, reply })
}

fn parse_body(value: &Json) -> Result<Body, ApiError> {
    let mut m = Members::of(value).map_err(|_| ApiError::bad_request())?;
    let channel = m.take("channel").ok_or_else(ApiError::bad_request)?;
    let after = m.take("after").and_then(|v| v.as_u64()).ok_or_else(ApiError::bad_request)?;
    let replies = m.take("replies").ok_or_else(ApiError::bad_request)?;
    if !m.finish().is_empty() {
        return Err(ApiError::bad_request());
    }
    // A channel is 32 bytes as base64 with the padding.
    let channel: [u8; 32] = channel
        .as_str()
        .and_then(|t| base64_decode(t.as_bytes()))
        .and_then(|b| b.try_into().ok())
        .ok_or_else(ApiError::bad_request)?;
    let items = replies.as_array().ok_or_else(ApiError::bad_request)?;
    if items.len() > MAX_REQUESTS_PER_ANSWER {
        return Err(ApiError::bad_request());
    }
    let replies = items.iter().map(parse_reply).collect::<Result<Vec<_>, _>>()?;
    Ok(Body { channel, after, replies })
}

/// Compare two byte strings in a time that depends on their length only.
fn same_bytes(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// The channel of the body matches the hash of the record (4.24): the SHA-256 of the 32 bytes, as 64
/// lower-case hexadecimal characters.
fn channel_matches(channel: &[u8; 32], hash: Option<&str>) -> bool {
    let digest = Sha256::digest(channel);
    let mut hex = String::with_capacity(64);
    for byte in digest {
        hex.push_str(&format!("{byte:02x}"));
    }
    // A run with no channel has no hash: the compare runs on a value that never matches.
    same_bytes(hex.as_bytes(), hash.unwrap_or("-").as_bytes())
}

/// The algorithm that the data of a request names (11.9). The data is the form of RFC 4252 section 7: the
/// runner node made it, and the signer checked it. A data that does not read gives `None`.
fn algorithm_of(data: &[u8]) -> Option<String> {
    let mut r = Reader::new(data);
    r.string().ok()?;
    r.u8().ok()?;
    r.text().ok()?;
    r.text().ok()?;
    r.text().ok()?;
    r.bool().ok()?;
    Some(r.text().ok()?.to_string())
}

fn answer(state: &str, requests: Vec<Json>) -> HandlerResult {
    Ok(json_response(StatusCode::OK, &Json::object([("state", Json::str(state)), ("requests", Json::Arr(requests))])))
}

/// POST /api/runs/{r}/signer: the long poll of the page relay.
pub async fn post(state: &State, request: Request) -> HandlerResult {
    // The shape of the request (5.22).
    let id = request.params.get("r").and_then(|t| RunId::parse(t).ok()).ok_or_else(ApiError::not_found)?;
    let body = parse_body(&body_json(state, &request)?)?;
    // The run, then the channel.
    let record = match super::run_of_volume(state, &id).await {
        Ok(record) => record,
        Err(e) => return Err(store_error(state, &request, "get_run", &e)),
    };
    if !channel_matches(&body.channel, record.channel_hash.as_deref()) {
        return Err(ApiError::new(Code::WrongChannel));
    }
    if record.status.is_final() {
        if !body.replies.is_empty() {
            return Err(ApiError::new(Code::RunFinished));
        }
        return answer("done", Vec::new());
    }
    let relay = Relay::new(state.runs.clone());
    // A newer poll of this run takes the place of an older one on this instance.
    let slot = PollSlot::take((Arc::as_ptr(&state.runs) as usize, id));
    if let Err(e) = relay.mark_poll(&id).await {
        return Err(store_error(state, &request, "mark_relay_poll", &e));
    }
    for Reply { n, reply } in &body.replies {
        match relay.put_reply(&id, *n, reply).await {
            Ok(()) => state.metrics.signature(match reply {
                SignReply::Signature(_) => "signed",
                SignReply::Refused(_) => "refused",
            }),
            // The page answered a request that no longer waits: its deadline passed, or the reply is
            // in already. An `n` that the page cannot have seen is `400`.
            Err(StoreError::NotFound) if *n <= body.after => {}
            Err(StoreError::NotFound) => return Err(ApiError::bad_request()),
            // Another reply for the same `n` has no effect (5.22).
            Err(StoreError::Conflict { .. }) => {}
            Err(e) => return Err(store_error(state, &request, "put_sign_reply", &e)),
        }
    }
    // Hold the poll.
    let end = tokio::time::Instant::now() + LONG_POLL;
    loop {
        let rows = match relay.open_requests(&id, body.after).await {
            Ok(rows) => rows,
            Err(e) => return Err(store_error(state, &request, "next_sign_request", &e)),
        };
        if !rows.is_empty() {
            let mut requests = Vec::new();
            for row in rows {
                let host = usize::try_from(row.host_index).ok().and_then(|i| record.hosts.get(i));
                let user = host.and_then(|h| record.users.get(h.as_str()));
                let (Some(host), Some(user), Some(algorithm)) = (host, user, algorithm_of(&row.data)) else {
                    // The runner node made the row: this is a defect, and the page gets no request for it.
                    return Err(crate::server::ctx::internal(
                        state,
                        &request,
                        "a sign request row does not fit its run",
                    ));
                };
                requests.push(Json::object([
                    ("n", Json::Int(i64::try_from(row.n).unwrap_or(i64::MAX))),
                    ("host", Json::str(host.as_str())),
                    ("user", Json::str(user)),
                    ("algorithm", Json::str(algorithm)),
                    ("data", Json::str(base64_standard(&row.data))),
                ]));
            }
            return answer("attached", requests);
        }
        match super::run_of_volume(state, &id).await {
            Ok(record) if record.status.is_final() => return answer("done", Vec::new()),
            Ok(_) => {}
            Err(e) => return Err(store_error(state, &request, "get_run", &e)),
        }
        let step = tokio::time::Instant::now() + POLL_PERIOD;
        tokio::select! {
            () = tokio::time::sleep_until(step.min(end)) => {}
            () = slot.ended.notified() => return answer("attached", Vec::new()),
        }
        if tokio::time::Instant::now() >= end {
            return answer("attached", Vec::new());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn p5_22_the_hash_of_the_channel_is_over_the_32_decoded_bytes() {
        let channel = [7u8; 32];
        let digest = Sha256::digest(channel);
        let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
        assert!(channel_matches(&channel, Some(&hex)));
        // The hash of the base64 text, of another channel, a short or a long text and no hash do not match.
        let text_hash: String =
            Sha256::digest(base64_standard(&channel).as_bytes()).iter().map(|b| format!("{b:02x}")).collect();
        assert!(!channel_matches(&channel, Some(&text_hash)));
        assert!(!channel_matches(&[8u8; 32], Some(&hex)));
        assert!(!channel_matches(&channel, Some(&hex[..63])));
        assert!(!channel_matches(&channel, Some(&format!("{hex}0"))));
        assert!(!channel_matches(&channel, Some(&hex.to_uppercase())));
        assert!(!channel_matches(&channel, None));
    }

    #[test]
    fn p5_22_the_algorithm_is_the_name_in_the_data() {
        let mut w = pupitre_runner::signer::wire::Writer::new();
        w.string(&[1; 32]).u8(50).text("deploy").text("ssh-connection").text("publickey").bool(true);
        w.text("rsa-sha2-512").string(b"blob");
        assert_eq!(algorithm_of(&w.into_bytes()).as_deref(), Some("rsa-sha2-512"));
        assert_eq!(algorithm_of(b"nothing"), None);
    }
}
