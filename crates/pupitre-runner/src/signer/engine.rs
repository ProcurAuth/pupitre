// SPDX-License-Identifier: MIT OR Apache-2.0
//! The checks of the signer (4.23) as a state machine with no input or output. The runtime
//! (`service.rs`) reads the frames, calls this machine, and writes the answers.
//!
//! The signer holds no private key. For a `SIGN` of the broker it checks these conditions:
//!
//! 1. The host key is a pinned key of the host of that index.
//! 2. The signature of the host over the exchange hash is valid with that key.
//! 3. The data is a `SSH_MSG_USERAUTH_REQUEST` of the method `publickey`, for the user of that host
//!    and the public key of the run, and its session identifier is the exchange hash (RFC 4252).
//! 4. The signer did not ask for a signature for this exchange hash before.
//!
//! Then the machine gives `RELAY_SIGN`. The page signs, and the machine checks the signature with the
//! public key of the run (condition 5) before it gives it to the broker.
//!
//! Two caps come before the checks: the data has 8192 bytes at most (the cap of the column of 2.20),
//! and a run has 2 x `runner.forks` open requests at most. A host that reached
//! `limits.max_signatures_per_host` gets no other request (4.23).

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use pupitre_store::types::SignRefusal;

use super::keys::PublicKey;
use super::protocol::{PinnedHost, RelayMessage, SignAnswer, SignRequest, SignerInput};
use super::wire::Reader;

/// The most bytes of the data of one sign request: the cap of the column of 2.20.
pub const MAX_DATA_BYTES: usize = 8192;

/// The refusals that can wait in the queue for each open request that the bound allows (4.24).
const REFUSALS_PER_OPEN: usize = 4;

/// The message number of `SSH_MSG_USERAUTH_REQUEST`.
const MSG_USERAUTH_REQUEST: u8 = 50;

/// The reason that the broker maps to the reason `host_key` (4.22).
pub const REASON_HOST_KEY: &str = "host_key";
/// The reason for a refusal of the signer or the page. The broker gives the reason `auth`.
pub const REASON_AUTH: &str = "auth";
/// The reason for a bound: the broker gives the reason `limit` (4.24).
pub const REASON_LIMIT: &str = "limit";

/// The bounds that the runner node gives to the signer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// `limits.max_signatures_per_host` (6.14).
    pub max_per_host: u32,
    /// 2 x `runner.forks` (4.24).
    pub max_open: u32,
}

/// What the machine decides for a `SIGN`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// Ask the page: send the message to the runner node, and wait for the reply to `n`.
    Ask {
        /// The counter of the request.
        n: u64,
        /// The message `RELAY_SIGN`.
        message: RelayMessage,
    },
    /// Answer the broker with this refusal now.
    Refuse(&'static str),
}

/// A request that waits for the page.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Open {
    n: u64,
    /// The algorithm that the data names: the signature must have it.
    algorithm: String,
    /// The data that the page must have signed.
    data: Vec<u8>,
    /// The answer, when it came.
    answer: Option<SignAnswer>,
}

struct Host {
    user: String,
    keys: Vec<PublicKey>,
    /// The signatures that the signer asked for, for the cap of the host.
    asked: u32,
}

/// The state of the signer.
pub struct Engine {
    run_key_blob: Vec<u8>,
    run_key: PublicKey,
    hosts: BTreeMap<u32, Host>,
    limits: Limits,
    /// The exchange hashes that the signer asked a signature for.
    seen: BTreeSet<Vec<u8>>,
    /// The last number that the signer gave. The counter starts at 1 (4.24).
    last_n: u64,
    /// The requests in the order of the broker: the answers go back in this order.
    open: VecDeque<Open>,
    /// The state `done` of the relay: the signer refuses each new request.
    done: bool,
    /// True after the broker asked for more refusals than the queue holds: the signer ends (4.24).
    overflow: bool,
}

impl std::fmt::Debug for Engine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Engine").field("hosts", &self.hosts.len()).field("open", &self.open.len()).finish()
    }
}

/// The fault of an input that the signer cannot serve.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputError(pub String);

impl std::fmt::Display for InputError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl Engine {
    /// Make the machine from the input of the runner node. The public key of the run and each
    /// pinned key must parse. A host index that occurs two times is an error.
    pub fn new(input: &SignerInput, limits: Limits) -> Result<Engine, InputError> {
        let run_key =
            PublicKey::parse(&input.run_key).map_err(|e| InputError(format!("the public key of the run: {e}")))?;
        let mut hosts = BTreeMap::new();
        for PinnedHost { index, user, keys } in &input.hosts {
            let parsed = keys
                .iter()
                .map(|k| PublicKey::parse(k))
                .collect::<Result<Vec<_>, _>>()
                .map_err(|e| InputError(format!("a pinned key of the host {index}: {e}")))?;
            if hosts.insert(*index, Host { user: user.clone(), keys: parsed, asked: 0 }).is_some() {
                return Err(InputError(format!("the host {index} is two times in the input")));
            }
        }
        Ok(Engine {
            run_key_blob: input.run_key.clone(),
            run_key,
            hosts,
            limits,
            seen: BTreeSet::new(),
            last_n: 0,
            open: VecDeque::new(),
            done: false,
            overflow: false,
        })
    }

    /// The relay is `done` (4.24): the run ended. Each request that waits ends with a refusal, and
    /// the signer refuses each new request.
    pub fn set_done(&mut self) {
        self.done = true;
        for n in self.waiting() {
            self.expire(n);
        }
    }

    /// Decide on a `SIGN` of the broker. The answer to the broker goes out in the order of the
    /// requests: a refusal takes its place in the line (see [`Engine::next_answer`]).
    pub fn request(&mut self, request: &SignRequest) -> Verdict {
        let verdict = self.decide(request);
        if let Verdict::Refuse(reason) = &verdict {
            // A refusal waits behind the open requests. The queue of the refusals has a bound of 4 x the open bound: the
            // broker that asks more is not a broker that waits for its answers, so the signer ends.
            let waiting = self.open.iter().filter(|o| o.n == 0).count();
            if waiting >= (self.limits.max_open as usize).saturating_mul(REFUSALS_PER_OPEN) {
                self.overflow = true;
                return verdict;
            }
            self.open.push_back(Open {
                n: 0,
                algorithm: String::new(),
                data: Vec::new(),
                answer: Some(SignAnswer::Refused((*reason).to_string())),
            });
        }
        verdict
    }

    /// True when the queue of the refusals overflowed. The signer then ends, and each new connection of the run fails
    /// with the reason `auth` (4.24).
    pub fn overflowed(&self) -> bool {
        self.overflow
    }

    fn decide(&mut self, request: &SignRequest) -> Verdict {
        // The bounds come first: a request that the store cannot hold never reaches it.
        if self.done || request.data.len() > MAX_DATA_BYTES || self.waiting().len() >= self.limits.max_open as usize {
            return Verdict::Refuse(if self.done { REASON_AUTH } else { REASON_LIMIT });
        }
        // The exchange hash is the output of SHA-256, SHA-384 or SHA-512 (4.22).
        if !matches!(request.exchange_hash.len(), 32 | 48 | 64) {
            return Verdict::Refuse(REASON_AUTH);
        }
        let Some(host) = self.hosts.get_mut(&request.index) else {
            return Verdict::Refuse(REASON_AUTH);
        };
        // 1. The host key is a pinned key of the host.
        let Ok(presented) = PublicKey::parse(&request.host_key) else {
            return Verdict::Refuse(REASON_HOST_KEY);
        };
        if !host.keys.contains(&presented) {
            return Verdict::Refuse(REASON_HOST_KEY);
        }
        // 2. The host signed the exchange hash.
        if presented.verify(&request.host_signature, &request.exchange_hash).is_err() {
            return Verdict::Refuse(REASON_HOST_KEY);
        }
        // 3. The data is the user authentication request for this user, this key and this connection.
        let Some(algorithm) =
            userauth_algorithm(&request.data, &request.exchange_hash, &host.user, &self.run_key_blob, &self.run_key)
        else {
            return Verdict::Refuse(REASON_AUTH);
        };
        // 4. One request for each exchange hash.
        if self.seen.contains(&request.exchange_hash) {
            return Verdict::Refuse(REASON_AUTH);
        }
        if host.asked >= self.limits.max_per_host {
            return Verdict::Refuse(REASON_LIMIT);
        }
        host.asked += 1;
        self.seen.insert(request.exchange_hash.clone());
        self.last_n += 1;
        let n = self.last_n;
        self.open.push_back(Open { n, algorithm, data: request.data.clone(), answer: None });
        Verdict::Ask { n, message: RelayMessage::Sign { n, index: request.index, data: request.data.clone() } }
    }

    /// Take a message of the runner node: the reply of the page, or a refusal. A reply with an `n`
    /// that the signer does not wait for, or that has an answer already, is ignored (4.24).
    pub fn reply(&mut self, message: &RelayMessage) {
        let (n, answer) = match message {
            RelayMessage::Signature { n, sig } => (*n, self.check_signature(*n, sig)),
            RelayMessage::Refused { n, reason } => (*n, Some(SignAnswer::Refused(refusal_reason(*reason).to_string()))),
            _ => return,
        };
        let Some(answer) = answer else { return };
        if let Some(open) = self.open.iter_mut().find(|o| o.n == n && o.answer.is_none()) {
            open.answer = Some(answer);
        }
    }

    /// Condition 5: the signature of the page is valid with the public key of the run, for the
    /// data of the request, and has the algorithm that the data names. `None` for an `n` that the
    /// signer does not wait for.
    fn check_signature(&self, n: u64, sig: &[u8]) -> Option<SignAnswer> {
        let open = self.open.iter().find(|o| o.n == n && o.answer.is_none())?;
        let named = Reader::new(sig).text().ok();
        let valid = named == Some(open.algorithm.as_str()) && self.run_key.verify(sig, &open.data).is_ok();
        Some(if valid { SignAnswer::Signature(sig.to_vec()) } else { SignAnswer::Refused(REASON_AUTH.to_string()) })
    }

    /// The request `n` ended without a reply: the runner node did not answer in time, or the link is
    /// lost. The answer to the broker is a refusal.
    pub fn expire(&mut self, n: u64) {
        if n == 0 {
            return;
        }
        if let Some(open) = self.open.iter_mut().find(|o| o.n == n && o.answer.is_none()) {
            open.answer = Some(SignAnswer::Refused(REASON_AUTH.to_string()));
        }
    }

    /// The numbers of the requests that wait for a reply (the open requests of 4.24).
    pub fn waiting(&self) -> Vec<u64> {
        self.open.iter().filter(|o| o.answer.is_none()).map(|o| o.n).collect()
    }

    /// Give the answers for the broker, in the order of its requests: each answer waits until the
    /// answers before it went out, because a `SIGN` has no number on the first socket pair.
    pub fn next_answer(&mut self) -> Option<SignAnswer> {
        if self.open.front().is_some_and(|o| o.answer.is_some()) {
            return self.open.pop_front().and_then(|o| o.answer);
        }
        None
    }

    /// The count of signatures that the signer asked for a host.
    pub fn asked(&self, index: u32) -> u32 {
        self.hosts.get(&index).map_or(0, |h| h.asked)
    }
}

/// The reason that the signer gives to the broker for a refusal of the page.
fn refusal_reason(_reason: SignRefusal) -> &'static str {
    REASON_AUTH
}

/// Read the data of 11.9 with the exact form, and check the conditions of 4.23 item 3. The answer
/// is the algorithm that the data names.
fn userauth_algorithm(
    data: &[u8],
    exchange_hash: &[u8],
    user: &str,
    run_key_blob: &[u8],
    run_key: &PublicKey,
) -> Option<String> {
    let mut r = Reader::new(data);
    if r.string().ok()? != exchange_hash {
        return None;
    }
    if r.u8().ok()? != MSG_USERAUTH_REQUEST {
        return None;
    }
    if r.text().ok()? != user || r.text().ok()? != "ssh-connection" || r.text().ok()? != "publickey" {
        return None;
    }
    // The boolean is exactly the byte 1: the data is the form that the page signs (11.9).
    if r.u8().ok()? != 1 {
        return None;
    }
    let algorithm = r.text().ok()?;
    if r.string().ok()? != run_key_blob || r.finish().is_err() {
        return None;
    }
    // The algorithm is one of the key of the run (11.9), and never `ssh-rsa` with SHA-1.
    run_key.algorithms().contains(&algorithm).then(|| algorithm.to_string())
}

#[cfg(test)]
mod tests;
