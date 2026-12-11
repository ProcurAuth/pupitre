// SPDX-License-Identifier: MIT OR Apache-2.0
//! The session (5.8): the facts that the page needs. The route asks only the question `access`
//! (3.20), which the pipeline asks. It gives no user name and no identity of the caller.

use http::StatusCode;
use pupitre_core::json::Json;
use pupitre_core::time::UtcMillis;

use super::{HandlerResult, Request};
use crate::server::response::json_response;
use crate::server::state::{RunnerFacts, State};

fn int(n: u64) -> Json {
    Json::Int(i64::try_from(n).unwrap_or(i64::MAX).min(pupitre_core::json::MAX_SAFE_INTEGER))
}

fn runner_json(state: &State, r: &RunnerFacts) -> Json {
    let allow_apply = if state.settings.is_open() { r.allow_apply_in_open_mode } else { true };
    Json::object([
        ("enabled", Json::Bool(true)),
        ("execute", Json::Bool(r.execute)),
        ("allow_apply", Json::Bool(allow_apply)),
        ("max_hosts", int(u64::from(r.max_hosts))),
        ("forks", int(u64::from(r.forks))),
        ("run_timeout_s", int(r.run_timeout_s)),
        ("ssh_sign_timeout_s", int(r.ssh_sign_timeout_s)),
        ("signer_lost_grace_s", int(r.signer_lost_grace_s)),
    ])
}

fn limits_json(state: &State, r: Option<&RunnerFacts>) -> Json {
    let l = &state.settings.limits;
    let mut pairs = vec![
        ("max_file_bytes", int(l.max_file_bytes)),
        ("max_run_vars", int(u64::from(l.max_run_vars))),
        ("max_run_value_bytes", int(l.max_run_value_bytes)),
        ("max_run_vars_bytes", int(l.max_run_vars_bytes)),
    ];
    // `max_stored_keys` is present only when `keys.server_store` is `true`.
    if r.is_some_and(|r| r.server_key_store)
        && let Some(n) = l.max_stored_keys
    {
        pairs.push(("max_stored_keys", int(u64::from(n))));
    }
    pairs.push(("max_signatures_per_host", int(u64::from(l.max_signatures_per_host))));
    Json::object(pairs)
}

fn keys_json(r: &RunnerFacts) -> Json {
    let types: Vec<Json> = r.key_types.iter().map(|t| Json::str(t.name())).collect();
    let has_rsa = r.key_types.iter().any(|t| t.name() == "rsa");
    let mut pairs = vec![("types", Json::Arr(types))];
    if has_rsa && let Some(bits) = r.key_rsa_min_bits {
        pairs.push(("rsa_min_bits", int(u64::from(bits))));
    }
    pairs.push(("require_passphrase", Json::Bool(r.key_require_passphrase)));
    pairs.push(("min_kdf_rounds", int(u64::from(r.key_min_kdf_rounds))));
    pairs.push(("server_store", Json::Bool(r.server_key_store)));
    pairs.push(("browser_store", Json::Bool(r.browser_key_store)));
    if (r.server_key_store || r.browser_key_store)
        && let Some(age) = r.stored_key_max_age_s
    {
        pairs.push(("stored_max_age_s", int(age)));
    }
    Json::object(pairs)
}

/// The body of the session (5.8). `now` is the time of the server.
pub fn session_json(state: &State, now: &str) -> Json {
    let s = &state.settings;
    let mut pairs = vec![
        ("version", Json::str(s.version)),
        ("build", Json::str(s.build.clone())),
        ("profile", Json::str(s.profile.name())),
        ("mode", Json::str(s.mode_name())),
        ("read_only", Json::Bool(s.read_only)),
        ("now", Json::str(now)),
    ];
    match &s.runner_facts {
        Some(r) => {
            pairs.push(("runner", runner_json(state, r)));
            pairs.push(("limits", limits_json(state, Some(r))));
            pairs.push(("keys", keys_json(r)));
        }
        None => {
            pairs.push(("runner", Json::object([("enabled", Json::Bool(false))])));
            pairs.push(("limits", limits_json(state, None)));
        }
    }
    Json::object(pairs)
}

/// GET /api/session: the session facts of 5.8.
pub async fn get(state: &State, _request: Request) -> HandlerResult {
    let now = UtcMillis::now().to_string();
    Ok(json_response(StatusCode::OK, &session_json(state, &now)))
}
