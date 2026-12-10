// SPDX-License-Identifier: MIT OR Apache-2.0
//! The stored keys (5.25) and the checks of a public key (5.21, 5.25, 11.4, 11.5).
//!
//! The server never reads the content of a stored blob. It reads the header only. The routes exist
//! only with `runner.server_key_store = true`: the pipeline gives `404 not_found` with no question
//! in the other case (3.3).

use http::StatusCode;
use pupitre_core::action::Action;
use pupitre_core::error::FieldError;
use pupitre_core::folder::model::StoredKeyName;
use pupitre_core::json::{Json, Members};
use pupitre_core::log_event::{KeyAction, LogEvent};
use pupitre_core::run::KeyType;
use pupitre_core::time::UtcMillis;
use pupitre_runner::broker::known_hosts::{base64_decode, base64_encode};
use pupitre_store::RunStore;
use pupitre_store::types::{KeyPolicy, NewStoredKey, StoredKey, StoredKeyInfo};
use sha2::{Digest, Sha256};

use super::{HandlerResult, Request};
use crate::access::{CachePolicy, Node};
use crate::server::ctx::{authorize, body_json, internal, store_error};
use crate::server::error::{ApiError, Code};
use crate::server::headers::create_precondition;
use crate::server::response::json_response;
use crate::server::state::{RunnerFacts, State};

/// The most bytes of a stored blob (11.5: 8 KiB).
pub const MAX_BLOB_BYTES: usize = 8192;

/// The most seconds that `created_at` of a blob can be after the time of the server (11.5).
const MAX_FUTURE_SECONDS: u64 = 300;

/// The Argon2id bounds of a header (11.5): memory in KiB, and passes.
const MEMORY_KIB: std::ops::RangeInclusive<u32> = 19_456..=262_144;
const PASSES: std::ops::RangeInclusive<u8> = 2..=10;

/// The bytes of a header before `name`: magic, version, kdf, `m`, `t`, `p`, salt, aead and `name_len`.
const HEADER_FIXED: usize = 4 + 1 + 1 + 4 + 1 + 1 + 16 + 1 + 1;

/// The bytes after the name: the fingerprint and `created_at`.
const HEADER_TAIL: usize = 32 + 8;

/// The least bytes after the header: the nonce and the tag of AES-256-GCM (11.5).
const MIN_SEALED: usize = 12 + 16;

/// A public key of OpenSSH that the server read (5.21, 11.4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedKey {
    /// The type of the key.
    pub key_type: KeyType,
    /// The size of an RSA modulus in bits. `None` for another type.
    pub bits: Option<u32>,
    /// The SHA-256 of the public key blob.
    pub digest: [u8; 32],
}

impl ParsedKey {
    /// The fingerprint in the form of 11.4: `SHA256:` and the Base64 text of the digest, with no
    /// padding.
    pub fn fingerprint(&self) -> String {
        format!("SHA256:{}", base64_encode(&self.digest).trim_end_matches('='))
    }
}

/// A reader of the SSH wire format (RFC 4251): strings and multiple precision integers.
struct Wire<'a>(&'a [u8]);

impl<'a> Wire<'a> {
    fn string(&mut self) -> Option<&'a [u8]> {
        let (len, rest) = self.0.split_first_chunk::<4>()?;
        let len = usize::try_from(u32::from_be_bytes(*len)).ok()?;
        if rest.len() < len {
            return None;
        }
        let (bytes, tail) = rest.split_at(len);
        self.0 = tail;
        Some(bytes)
    }

    fn done(&self) -> bool {
        self.0.is_empty()
    }
}

/// The bits of a big-endian number with the leading zero bytes removed.
fn bit_length(mpint: &[u8]) -> u32 {
    let trimmed: &[u8] = match mpint.iter().position(|b| *b != 0) {
        Some(at) => &mpint[at..],
        None => return 0,
    };
    let bytes = u32::try_from(trimmed.len()).unwrap_or(u32::MAX);
    bytes.saturating_mul(8).saturating_sub(trimmed[0].leading_zeros())
}

/// Read a public key in the form of OpenSSH: the type, one space and the base64 key, with no comment
/// (5.21). The error is the text of the fault.
pub fn parse_public_key(text: &str) -> Result<ParsedKey, String> {
    let bad =
        |what: &str| format!("expected the type and the base64 key of OpenSSH, with one space and no comment: {what}");
    let mut parts = text.split(' ');
    let (Some(name), Some(base64), None) = (parts.next(), parts.next(), parts.next()) else {
        return Err(bad("the text has not two parts"));
    };
    let key_type = match name {
        "ssh-ed25519" => KeyType::Ed25519,
        "ecdsa-sha2-nistp256" => KeyType::EcdsaP256,
        "ecdsa-sha2-nistp384" => KeyType::EcdsaP384,
        "ssh-rsa" => KeyType::Rsa,
        _ => return Err(bad("the key type is not ssh-ed25519, ecdsa-sha2-nistp256, ecdsa-sha2-nistp384 or ssh-rsa")),
    };
    let blob = base64_decode(base64.as_bytes()).ok_or_else(|| bad("the key is not base64 text with padding"))?;
    let mut wire = Wire(&blob);
    if wire.string() != Some(name.as_bytes()) {
        return Err(bad("the type inside the key is not the type of the text"));
    }
    let mut bits = None;
    match key_type {
        KeyType::Ed25519 => {
            if wire.string().map(<[u8]>::len) != Some(32) {
                return Err(bad("an Ed25519 key has 32 bytes"));
            }
        }
        KeyType::EcdsaP256 | KeyType::EcdsaP384 => {
            let curve: &[u8] = if key_type == KeyType::EcdsaP256 { b"nistp256" } else { b"nistp384" };
            if wire.string() != Some(curve) || wire.string().is_none() {
                return Err(bad("the curve is not the curve of the type"));
            }
        }
        KeyType::Rsa => {
            if wire.string().is_none() {
                return Err(bad("an RSA key has no exponent"));
            }
            match wire.string() {
                Some(modulus) => bits = Some(bit_length(modulus)),
                None => return Err(bad("an RSA key has no modulus")),
            }
        }
    }
    if !wire.done() {
        return Err(bad("the key has bytes after its last field"));
    }
    let mut digest = [0u8; 32];
    digest.copy_from_slice(&Sha256::digest(&blob));
    Ok(ParsedKey { key_type, bits, digest })
}

/// The fingerprint of a public key in the form of 11.4, or `None` for a text that is not a public key.
pub fn fingerprint(public_key: &str) -> Option<String> {
    parse_public_key(public_key).ok().map(|k| k.fingerprint())
}

/// Check a public key against the type and the size rules of 5.25 and 4.4 step 8. `place` is the
/// key path of the errors, for example `key` or the empty text for the body of a stored key. The
/// result is the parsed key.
pub fn check_public_key(
    facts: &RunnerFacts,
    place: &str,
    key_type: KeyType,
    public_key: &str,
) -> Result<ParsedKey, Vec<FieldError>> {
    let path = |name: &str| if place.is_empty() { name.to_string() } else { format!("{place}.{name}") };
    let mut errors = Vec::new();
    if !facts.key_types.contains(&key_type) {
        let allowed: Vec<&str> = facts.key_types.iter().map(|t| t.name()).collect();
        errors.push(FieldError::new(
            path("type"),
            format!("expected one of runner.key_types ({}), found {}", allowed.join(", "), key_type.name()),
        ));
    }
    let parsed = match parse_public_key(public_key) {
        Ok(parsed) => parsed,
        Err(message) => {
            errors.push(FieldError::new(path("public_key"), message));
            return Err(errors);
        }
    };
    if parsed.key_type != key_type {
        errors.push(FieldError::new(
            path("public_key"),
            format!(
                "expected a key of the type {}, found a key of the type {}",
                key_type.name(),
                parsed.key_type.name()
            ),
        ));
    }
    if let (Some(bits), Some(min)) = (parsed.bits, facts.key_rsa_min_bits)
        && bits < min
    {
        errors.push(FieldError::new(
            path("public_key"),
            format!("expected an RSA key of runner.key_rsa_min_bits ({min}) bits or more, found {bits} bits"),
        ));
    }
    if errors.is_empty() { Ok(parsed) } else { Err(errors) }
}

/// Check the header of a stored blob (11.5): the size, the magic, the version, the kdf, the bounds,
/// the aead, the name, the fingerprint and `created_at`. `now` is the time of the server in seconds.
pub fn check_blob(blob: &[u8], name: &str, digest: &[u8; 32], now: u64) -> Result<(), FieldError> {
    let fault = |expected: &str, found: String| FieldError::new("blob", format!("expected {expected}, found {found}"));
    if blob.len() > MAX_BLOB_BYTES {
        return Err(fault("a blob of 8192 bytes or fewer", format!("{} bytes", blob.len())));
    }
    if blob.len() < HEADER_FIXED {
        return Err(fault("a blob with the header of 11.5", format!("{} bytes", blob.len())));
    }
    if &blob[..4] != b"PUPK" {
        return Err(fault("the magic PUPK", "another magic".to_string()));
    }
    if blob[4] != 1 {
        return Err(fault("the version 1", format!("the version {}", blob[4])));
    }
    if blob[5] != 1 {
        return Err(fault("the kdf 1 (Argon2id)", format!("the kdf {}", blob[5])));
    }
    let m = u32::from_be_bytes([blob[6], blob[7], blob[8], blob[9]]);
    if !MEMORY_KIB.contains(&m) {
        return Err(fault("m from 19456 to 262144 KiB", format!("m {m}")));
    }
    let (t, p) = (blob[10], blob[11]);
    if !PASSES.contains(&t) {
        return Err(fault("t from 2 to 10", format!("t {t}")));
    }
    if p != 1 {
        return Err(fault("p 1", format!("p {p}")));
    }
    // The salt is 16 bytes, then the aead, then `name_len`.
    let aead = blob[28];
    if aead != 1 {
        return Err(fault("the aead 1 (AES-256-GCM)", format!("the aead {aead}")));
    }
    let name_len = usize::from(blob[29]);
    let header_end = HEADER_FIXED + name_len + HEADER_TAIL;
    if blob.len() < header_end + MIN_SEALED {
        return Err(fault("a blob with a header, a nonce and a tag", format!("{} bytes", blob.len())));
    }
    if &blob[HEADER_FIXED..HEADER_FIXED + name_len] != name.as_bytes() {
        return Err(fault("the name of the route in the header", "another name".to_string()));
    }
    let at = HEADER_FIXED + name_len;
    if &blob[at..at + 32] != digest {
        return Err(fault("the fingerprint of the public key in the header", "another fingerprint".to_string()));
    }
    let mut seconds = [0u8; 8];
    seconds.copy_from_slice(&blob[at + 32..at + 40]);
    let created = u64::from_be_bytes(seconds);
    if created > now.saturating_add(MAX_FUTURE_SECONDS) {
        return Err(fault("created_at at most 300 s after the time of the server", format!("{created}")));
    }
    Ok(())
}

/// The caps of the stored keys (2.24).
fn policy(state: &State) -> Result<KeyPolicy, ()> {
    let facts = state.settings.runner_facts.as_ref().ok_or(())?;
    Ok(KeyPolicy {
        max_stored: state.settings.limits.max_stored_keys.ok_or(())?,
        max_age: std::time::Duration::from_secs(facts.stored_key_max_age_s.ok_or(())?),
    })
}

fn key_policy(state: &State, request: &Request) -> Result<KeyPolicy, ApiError> {
    policy(state).map_err(|()| internal(state, request, "the key store is on and its limits are absent"))
}

fn item_pairs(info: &StoredKeyInfo, size: usize) -> Vec<(&'static str, Json)> {
    vec![
        ("name", Json::str(info.name.as_str())),
        ("type", Json::str(info.key_type.name())),
        ("fingerprint", Json::str(&info.fingerprint)),
        ("public_key", Json::str(&info.public_key)),
        ("created_at", Json::str(info.created_at.to_string())),
        ("size", Json::Int(i64::try_from(size).unwrap_or(i64::MAX))),
    ]
}

fn key_json(key: &StoredKey, with_blob: bool) -> Json {
    let mut pairs = item_pairs(&key.info, key.blob.len());
    if with_blob {
        pairs.push(("blob", Json::str(base64_encode(&key.blob))));
    }
    Json::object(pairs)
}

/// The name of the route. A text that breaks 2.1 names no key (3.14).
fn name_of(request: &Request) -> Option<StoredKeyName> {
    request.params.get("name").and_then(|text| StoredKeyName::parse(text).ok())
}

/// GET /api/keys: the stored keys, with no blob (5.25).
pub async fn list(state: &State, request: Request) -> HandlerResult {
    authorize(state, &request, Action::KeyRead, Some(Node::Service), CachePolicy::MayUseKept).await?;
    let policy = key_policy(state, &request)?;
    let infos = state.runs.list_keys(&policy).await.map_err(|e| store_error(state, &request, "list_keys", &e))?;
    // The list has no blob, but an item has its size: the store gives the size with the clear fields.
    let items: Vec<Json> = infos
        .iter()
        .map(|info| Json::object(item_pairs(info, usize::try_from(info.blob_bytes).unwrap_or(usize::MAX))))
        .collect();
    Ok(json_response(StatusCode::OK, &Json::object([("items", Json::Arr(items))])))
}

/// GET /api/keys/{name}: one stored key with its blob (5.25).
pub async fn get(state: &State, request: Request) -> HandlerResult {
    authorize(state, &request, Action::KeyRead, Some(Node::Service), CachePolicy::MayUseKept).await?;
    let Some(name) = name_of(&request) else { return Err(ApiError::not_found()) };
    let policy = key_policy(state, &request)?;
    let key = state.runs.get_key(&name, &policy).await.map_err(|e| store_error(state, &request, "get_key", &e))?;
    Ok(json_response(StatusCode::OK, &key_json(&key, true)))
}

/// The members of the body of a `PUT`: `type`, `public_key`, `fingerprint` and `blob` (5.25).
struct PutBody {
    key_type: KeyType,
    public_key: String,
    fingerprint: String,
    blob: String,
}

/// The shape of the body (3.13, step 6): a fault gives `400 bad_request`.
fn read_body(state: &State, request: &Request) -> Result<PutBody, ApiError> {
    let value = body_json(state, request)?;
    let mut members = Members::of(&value).map_err(|_| ApiError::bad_request())?;
    let mut text = |name: &str| match members.take(name) {
        Some(Json::Str(s)) => Ok(s),
        _ => Err(ApiError::bad_request()),
    };
    let key_type = KeyType::from_name(&text("type")?).ok_or_else(ApiError::bad_request)?;
    let public_key = text("public_key")?;
    let fingerprint = text("fingerprint")?;
    let blob = text("blob")?;
    if !members.finish().is_empty() {
        return Err(ApiError::bad_request());
    }
    Ok(PutBody { key_type, public_key, fingerprint, blob })
}

/// PUT /api/keys/{name}: store a key (5.25).
pub async fn put(state: &State, request: Request) -> HandlerResult {
    // Step 6: the shape, the precondition and the body.
    let name = name_of(&request).ok_or_else(ApiError::bad_request)?;
    create_precondition(&request.headers)?;
    let body = read_body(state, &request)?;
    // Steps 7 and 8.
    authorize(state, &request, Action::KeyWrite, Some(Node::Service), CachePolicy::Fresh).await?;
    // Step 10: the checks of 5.25.
    let policy = key_policy(state, &request)?;
    let Some(facts) = state.settings.runner_facts.as_ref() else {
        return Err(internal(state, &request, "the key store is on and the runner facts are absent"));
    };
    let invalid = |errors: Vec<FieldError>| ApiError::with_errors(Code::InvalidKey, &errors);
    let parsed = check_public_key(facts, "", body.key_type, &body.public_key).map_err(invalid)?;
    let mut errors = Vec::new();
    if body.fingerprint != parsed.fingerprint() {
        errors.push(FieldError::new(
            "fingerprint",
            format!(
                "expected the fingerprint of the public key ({}), found {}",
                parsed.fingerprint(),
                body.fingerprint
            ),
        ));
    }
    match base64_decode(body.blob.as_bytes()) {
        Some(blob) => {
            let now = UtcMillis::now().0 / 1000;
            match check_blob(&blob, name.as_str(), &parsed.digest, now) {
                Ok(()) if errors.is_empty() => {
                    let new = NewStoredKey {
                        name: name.clone(),
                        key_type: body.key_type,
                        fingerprint: body.fingerprint.clone(),
                        public_key: body.public_key.clone(),
                        blob,
                    };
                    state.runs.put_key(&new, &policy).await.map_err(|e| store_error(state, &request, "put_key", &e))?;
                    let stored = state
                        .runs
                        .get_key(&name, &policy)
                        .await
                        .map_err(|e| store_error(state, &request, "get_key", &e))?;
                    state.log.log(
                        &LogEvent::KeyStored {
                            name: name.as_str().to_string(),
                            action: KeyAction::Put,
                            fingerprint: body.fingerprint,
                        },
                        Some(&request.request_id),
                    );
                    return Ok(json_response(StatusCode::CREATED, &key_json(&stored, false)));
                }
                Ok(()) => {}
                Err(e) => errors.push(e),
            }
        }
        None => errors.push(FieldError::new("blob", "expected base64 text with padding, found another text")),
    }
    Err(invalid(errors))
}

/// DELETE /api/keys/{name}: delete a stored key (5.25).
pub async fn delete(state: &State, request: Request) -> HandlerResult {
    authorize(state, &request, Action::KeyWrite, Some(Node::Service), CachePolicy::Fresh).await?;
    let Some(name) = name_of(&request) else { return Err(ApiError::not_found()) };
    let policy = key_policy(state, &request)?;
    let key = state.runs.get_key(&name, &policy).await.map_err(|e| store_error(state, &request, "get_key", &e))?;
    state.runs.delete_key(&name).await.map_err(|e| store_error(state, &request, "delete_key", &e))?;
    state.log.log(
        &LogEvent::KeyStored {
            name: name.as_str().to_string(),
            action: KeyAction::Delete,
            fingerprint: key.info.fingerprint,
        },
        Some(&request.request_id),
    );
    Ok(json_response(StatusCode::OK, &Json::object::<[(&str, Json); 0], &str>([])))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The key of the example of the OpenSSH manual pages is not used: this vector is a fixed Ed25519
    /// blob of 32 bytes of 0x01.
    fn ed25519_line() -> String {
        let mut blob = Vec::new();
        blob.extend_from_slice(&11u32.to_be_bytes());
        blob.extend_from_slice(b"ssh-ed25519");
        blob.extend_from_slice(&32u32.to_be_bytes());
        blob.extend_from_slice(&[1u8; 32]);
        format!("ssh-ed25519 {}", base64_encode(&blob))
    }

    #[test]
    fn p11_4_the_fingerprint_has_no_padding_and_hashes_the_blob() {
        let line = ed25519_line();
        let parsed = parse_public_key(&line).expect("a valid key");
        let fp = parsed.fingerprint();
        assert!(fp.starts_with("SHA256:"));
        assert!(!fp.contains('='));
        // 32 bytes give 43 characters of unpadded Base64.
        assert_eq!(fp.len(), "SHA256:".len() + 43);
        assert_eq!(fingerprint(&line), Some(fp));
        assert_eq!(fingerprint("ssh-ed25519 AAAA"), None);
    }

    #[test]
    fn p5_21_a_comment_or_a_wrong_type_is_refused() {
        let line = ed25519_line();
        assert!(parse_public_key(&format!("{line} comment")).is_err());
        assert!(parse_public_key(&line.replace("ssh-ed25519", "ssh-rsa")).is_err());
        assert!(parse_public_key("").is_err());
    }

    #[test]
    fn p11_5_the_header_checks() {
        let digest = [7u8; 32];
        let mut blob = Vec::new();
        blob.extend_from_slice(b"PUPK");
        blob.extend_from_slice(&[1, 1]);
        blob.extend_from_slice(&65_536u32.to_be_bytes());
        blob.extend_from_slice(&[3, 1]);
        blob.extend_from_slice(&[0u8; 16]);
        blob.push(1);
        blob.push(3);
        blob.extend_from_slice(b"key");
        blob.extend_from_slice(&digest);
        blob.extend_from_slice(&1_000u64.to_be_bytes());
        blob.extend_from_slice(&[0u8; 12 + 16]);
        assert!(check_blob(&blob, "key", &digest, 1_000).is_ok());
        assert!(check_blob(&blob, "other", &digest, 1_000).is_err());
        assert!(check_blob(&blob, "key", &[8u8; 32], 1_000).is_err());
        // `created_at` more than 300 s after the time of the server.
        assert!(check_blob(&blob, "key", &digest, 600).is_err());
        assert!(check_blob(&blob, "key", &digest, 700).is_ok());
        let mut bad = blob.clone();
        bad[4] = 2;
        assert!(check_blob(&bad, "key", &digest, 1_000).is_err());
        let mut bad = blob.clone();
        bad[11] = 2;
        assert!(check_blob(&bad, "key", &digest, 1_000).is_err());
        assert!(check_blob(&blob[..20], "key", &digest, 1_000).is_err());
        assert!(check_blob(&vec![0u8; MAX_BLOB_BYTES + 1], "key", &digest, 1_000).is_err());
    }
}
