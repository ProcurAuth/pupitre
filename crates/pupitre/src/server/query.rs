// SPDX-License-Identifier: MIT OR Apache-2.0
//! The query string (5.3) and the cursor of a list (5.6).

use pupitre_store::mac::DerivedKey;

use super::error::ApiError;
use super::limits::MAX_CURSOR_BYTES;

/// Decode each `%XX` one time. A `+` stays a `+`. A bad escape, or a result that is not UTF-8,
/// gives `None`.
pub fn percent_decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = |b: u8| match b {
                b'0'..=b'9' => Some(b - b'0'),
                b'a'..=b'f' => Some(b - b'a' + 10),
                b'A'..=b'F' => Some(b - b'A' + 10),
                _ => None,
            };
            let (hi, lo) = (hex(*bytes.get(i + 1)?)?, hex(*bytes.get(i + 2)?)?);
            out.push((hi << 4) | lo);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// Read a query string as a list of decoded `(name, value)` pairs, in the order of the request.
/// A bad escape gives `400 bad_request`. This function checks no name.
fn pairs(raw: &str) -> Result<Vec<(String, String)>, ApiError> {
    let mut out = Vec::new();
    if raw.is_empty() {
        return Ok(out);
    }
    for part in raw.split('&') {
        let (name, value) = part.split_once('=').unwrap_or((part, ""));
        let (Some(name), Some(value)) = (percent_decode(name), percent_decode(value)) else {
            return Err(ApiError::bad_request());
        };
        out.push((name, value));
    }
    Ok(out)
}

/// The parameters of a query string of a route that names its parameters (5.3). A parameter that
/// the route does not name, a parameter two times and a bad escape give `400 bad_request`.
pub fn parse_named(raw: &str, allowed: &[&str]) -> Result<Vec<(String, String)>, ApiError> {
    let list = pairs(raw)?;
    for (i, (name, _)) in list.iter().enumerate() {
        if !allowed.contains(&name.as_str()) || list[..i].iter().any(|(n, _)| n == name) {
            return Err(ApiError::bad_request());
        }
    }
    Ok(list)
}

/// The value of a parameter in a list of decoded pairs.
pub fn get<'a>(query: &'a [(String, String)], name: &str) -> Option<&'a str> {
    query.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
}

/// An integer parameter from `min` to `max` (5.6). A value out of range gives `400 bad_request`. A
/// value with a sign, a fraction or a zero at the start gives the same error. The server never
/// changes a value.
pub fn integer(query: &[(String, String)], name: &str, min: u64, max: u64) -> Result<Option<u64>, ApiError> {
    let Some(text) = get(query, name) else { return Ok(None) };
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) || (text.len() > 1 && text.starts_with('0')) {
        return Err(ApiError::bad_request());
    }
    match text.parse::<u64>() {
        Ok(n) if (min..=max).contains(&n) => Ok(Some(n)),
        _ => Err(ApiError::bad_request()),
    }
}

/// The page size of a list route (5.6): `limit` from 1 to `server.max_page_items`. It is the bound
/// when the parameter is absent.
pub fn page_limit(query: &[(String, String)], max_page_items: u32) -> Result<u32, ApiError> {
    let max = u64::from(max_page_items);
    let n = integer(query, "limit", 1, max)?.unwrap_or(max);
    Ok(u32::try_from(n).unwrap_or(max_page_items))
}

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

/// Base64url text with no padding (5.6).
pub fn base64url_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = (u32::from(chunk[0]) << 16)
            | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8)
            | u32::from(*chunk.get(2).unwrap_or(&0));
        let take = chunk.len() + 1;
        for i in 0..take {
            out.push(char::from(ALPHABET[((n >> (18 - 6 * i)) & 63) as usize]));
        }
    }
    out
}

/// Read base64url text with no padding. Another character, a padding character or a length that
/// no byte string makes gives `None`.
pub fn base64url_decode(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let mut acc: u32 = 0;
    let mut bits = 0;
    for b in text.bytes() {
        let v = u32::try_from(ALPHABET.iter().position(|a| *a == b)?).ok()?;
        acc = (acc << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(u8::try_from((acc >> bits) & 0xff).ok()?);
        }
    }
    // The bits that remain are zero in a text that the encoder made. A length of 1 mod 4 never
    // comes from the encoder.
    if text.len() % 4 == 1 || (acc & ((1 << bits) - 1)) != 0 {
        return None;
    }
    Some(out)
}

/// What a cursor binds besides its body (5.6): the cursor key, the identity of the caller and the
/// filter of the request. The filter is the pair of the query parameters `inventory` and
/// `playbook`, in a fixed form.
#[derive(Debug, Clone, Copy)]
pub struct CursorScope<'a> {
    /// The cursor key (2.27).
    pub key: &'a DerivedKey,
    /// The identity of the caller (3.4).
    pub identity: &'a str,
    /// The filter of the request.
    pub filter: &'a str,
}

/// The position of a list (5.6): the `created_at` and the id of the last item of the page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cursor {
    /// The time `created_at` of the last item, as the text of 5.3.
    pub created_at: String,
    /// The id of the last item.
    pub id: String,
}

fn tag_input(list: &str, scope: &CursorScope<'_>, body: &[u8]) -> Vec<u8> {
    let mut input = Vec::new();
    for part in [list.as_bytes(), scope.identity.as_bytes(), scope.filter.as_bytes(), body] {
        // A part is at most 1,024 bytes (a cursor limit) or a short text, so the length fits 4 bytes.
        let len = u32::try_from(part.len()).unwrap_or(u32::MAX);
        input.extend_from_slice(&len.to_be_bytes());
        input.extend_from_slice(part);
    }
    input
}

impl Cursor {
    /// The text of the cursor of a list: the base64url text, with no padding, of the body and of
    /// the tag (5.6). The body is `<list>` U+000A `<created_at>` U+000A `<id>`.
    pub fn encode(&self, list: &str, scope: &CursorScope<'_>) -> String {
        let body = format!("{list}\n{}\n{}", self.created_at, self.id);
        let tag = scope.key.sign(&tag_input(list, scope, body.as_bytes()));
        let mut bytes = body.into_bytes();
        bytes.extend_from_slice(&tag);
        base64url_encode(&bytes)
    }

    /// Read the cursor of a list. A cursor that the route did not make for the same identity and
    /// the same filter, a cursor with a changed body and a cursor above 1,024 bytes give
    /// `400 bad_request` (5.6).
    pub fn decode(list: &str, scope: &CursorScope<'_>, text: &str) -> Result<Cursor, ApiError> {
        if text.len() > MAX_CURSOR_BYTES {
            return Err(ApiError::bad_request());
        }
        let bytes = base64url_decode(text).ok_or_else(ApiError::bad_request)?;
        if bytes.len() <= 32 {
            return Err(ApiError::bad_request());
        }
        let (body, tag) = bytes.split_at(bytes.len() - 32);
        if !scope.key.verify(&tag_input(list, scope, body), tag) {
            return Err(ApiError::bad_request());
        }
        let text = std::str::from_utf8(body).map_err(|_| ApiError::bad_request())?;
        let mut parts = text.split('\n');
        let (Some(l), Some(created_at), Some(id), None) = (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return Err(ApiError::bad_request());
        };
        if l != list || created_at.is_empty() || id.is_empty() {
            return Err(ApiError::bad_request());
        }
        Ok(Cursor { created_at: created_at.to_string(), id: id.to_string() })
    }
}
