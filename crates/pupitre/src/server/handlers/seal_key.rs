// SPDX-License-Identifier: MIT OR Apache-2.0
//! The seal key (5.24): the X25519 public key of the runner node and its id. The page seals the
//! vault password to this key (11.11).

use http::StatusCode;
use pupitre_core::json::Json;
use pupitre_store::RunStore;

use super::{HandlerResult, Request};
use crate::server::ctx::store_error;
use crate::server::error::{ApiError, Code};
use crate::server::response::json_response;
use crate::server::state::State;

/// The fixed text of the member `algorithm` (5.24, 11.11).
pub const ALGORITHM: &str = "x25519-hkdf-sha256-aes256gcm";

/// Standard base64 with padding (RFC 4648 section 4): the text of `public_key` (5.24). The page
/// decoder is strict, so the padding is part of the form.
pub fn base64_standard(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [chunk[0], chunk.get(1).copied().unwrap_or(0), chunk.get(2).copied().unwrap_or(0)];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for (i, shift) in [18u32, 12, 6, 0].into_iter().enumerate() {
            // A group with fewer bytes gives `=` for the 6-bit places that hold no byte.
            if i <= chunk.len() {
                out.push(char::from(ALPHABET[((n >> shift) & 63) as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// GET /api/seal-key: the seal key of the runner node. The route asks only the question `access`
/// (3.20), and the pipeline asks it before this handler runs.
///
/// The answer is `503 runner_unavailable` in three cases (5.24): the instance has no runner, no
/// runner node holds the lease, or the seal key of the lease row has a wrong MAC. The store gives
/// `None` for the last two cases (2.21), so the handler cannot tell them apart and does not try.
pub async fn get(state: &State, request: Request) -> HandlerResult {
    if !state.settings.runner_enabled() {
        return Err(ApiError::new(Code::RunnerUnavailable));
    }
    match state.runs.read_seal_key().await {
        Ok(Some(key)) => {
            let body = Json::object([
                ("key_id", Json::str(key.key_id)),
                ("public_key", Json::str(base64_standard(&key.public_key))),
                ("algorithm", Json::str(ALGORITHM)),
            ]);
            Ok(json_response(StatusCode::OK, &body))
        }
        Ok(None) => Err(ApiError::new(Code::RunnerUnavailable)),
        Err(error) => Err(store_error(state, &request, "read_seal_key", &error)),
    }
}

#[cfg(test)]
mod tests {
    use super::base64_standard;

    #[test]
    fn p5_24_the_public_key_is_base64_with_padding() {
        // The vectors of RFC 4648 section 10.
        for (plain, text) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("fooba", "Zm9vYmE="),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(base64_standard(plain.as_bytes()), text);
        }
        // 32 bytes give 44 characters with one `=`.
        let text = base64_standard(&[0xfb; 32]);
        assert_eq!(text.len(), 44);
        assert!(text.ends_with('='));
        assert!(!text.ends_with("=="));
        // The bytes 0 to 31.
        let key: Vec<u8> = (0..32).map(|i| i as u8).collect();
        assert_eq!(base64_standard(&key), "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=");
    }
}
