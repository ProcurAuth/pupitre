// SPDX-License-Identifier: MIT OR Apache-2.0
// The seal of the vault password (11.11, page side): X25519, HKDF-SHA256 and AES-256-GCM of WebCrypto only.
// This file also holds the writer of the canonical form (2.9) for the AAD.

import { KeyboxError, concat, fromBase64, sha256, toBase64, utf8, zero } from "./wire.js";

/** The fixed name of the seal format (5.24). */
export const SEAL_ALGORITHM = "x25519-hkdf-sha256-aes256gcm";
/** The fewest bytes of a vault password (11.11), counted after the ASCII white space at the two ends is removed. The runner refuses it again with `secret_too_short`. */
export const MIN_SECRET_BYTES = 8;
/** The most bytes of a vault password that the page seals (a bound of this code). */
export const MAX_SECRET_BYTES = 4096;
const INFO = utf8("pupitre-seal-v1");
const NONCE_BYTES = 12;
const MAX_JSON_DEPTH = 16;

// --- the canonical form (2.9) -----------------------------------------------------------------------------------------

function compareBytes(a, b) {
  const n = Math.min(a.length, b.length);
  for (let i = 0; i < n; i++) if (a[i] !== b[i]) return a[i] - b[i];
  return a.length - b.length;
}

function quote(text) {
  let out = '"';
  for (let i = 0; i < text.length; i++) {
    const c = text.charCodeAt(i);
    if (c >= 0xd800 && c <= 0xdbff) {
      const d = text.charCodeAt(i + 1);
      if (!(d >= 0xdc00 && d <= 0xdfff)) throw new KeyboxError("invalid_text", "A text has a lone surrogate.");
      out += text[i] + text[i + 1];
      i++;
      continue;
    }
    if (c >= 0xdc00 && c <= 0xdfff) throw new KeyboxError("invalid_text", "A text has a lone surrogate.");
    if (c === 0x22) out += '\\"';
    else if (c === 0x5c) out += "\\\\";
    else if (c === 0x08) out += "\\b";
    else if (c === 0x0c) out += "\\f";
    else if (c === 0x0a) out += "\\n";
    else if (c === 0x0d) out += "\\r";
    else if (c === 0x09) out += "\\t";
    else if (c < 0x20) out += "\\u00" + c.toString(16).padStart(2, "0");
    else out += text[i];
  }
  return out + '"';
}

function write(value, depth) {
  if (depth > MAX_JSON_DEPTH) throw new KeyboxError("invalid_json", "The value is nested too deep.");
  if (typeof value === "string") return quote(value);
  if (value === true) return "true";
  if (value === false) return "false";
  if (typeof value === "number") {
    if (!Number.isSafeInteger(value)) throw new KeyboxError("invalid_json", "A number is not an integer of 2^53-1 or less.");
    return String(value === 0 ? 0 : value); // no "-0"
  }
  const pad = "  ".repeat(depth + 1);
  const end = "  ".repeat(depth);
  if (Array.isArray(value)) {
    if (value.length === 0) return "[]";
    return "[\n" + value.map((item) => pad + write(item, depth + 1)).join(",\n") + "\n" + end + "]";
  }
  if (value !== null && typeof value === "object") {
    const names = Object.keys(value);
    if (names.length === 0) return "{}";
    const sorted = names.map((n) => [utf8(n), n]).sort((a, b) => compareBytes(a[0], b[0]));
    return "{\n" + sorted.map(([, n]) => pad + quote(n) + ": " + write(value[n], depth + 1)).join(",\n") + "\n" + end + "}";
  }
  throw new KeyboxError("invalid_json", "A value has no canonical form (null and undefined are not allowed).");
}

/** The canonical text (2.9) of a JSON value. It ends with one U+000A. */
export function canonicalJson(value) {
  return write(value, 0) + "\n";
}

/** The members of the AAD object of 11.11, from the run request and the seal key id. A member that the request lacks is absent. */
export function aadObject(run, sealKeyId) {
  const out = { seal_key_id: sealKeyId };
  for (const name of ["channel_hash", "hosts", "inventory", "mode", "playbook", "vars"]) {
    if (run[name] !== undefined) out[name] = run[name];
  }
  if (run.key !== undefined) {
    out.key = { type: run.key.type, public_key: run.key.public_key, place: run.key.place };
  }
  return out;
}

/** The AAD of 11.11: the SHA-256 of the canonical form of the object. */
export async function sealAad(run, sealKeyId) {
  return sha256(utf8(canonicalJson(aadObject(run, sealKeyId))));
}

// --- the length rule --------------------------------------------------------------------------------------------------

// The ASCII white space that ansible-core removes at the two ends of the password file (4.9 step 5): space, tab, line feed,
// vertical tab, form feed and carriage return. Other bytes, such as the bytes of U+00A0, stay.
function isAsciiSpace(byte) {
  return byte === 0x20 || (byte >= 0x09 && byte <= 0x0d);
}

/**
 * The number of bytes of the vault password that the 8-byte rule of 11.11 counts.
 * It is the UTF-8 length after the ASCII white space at the two ends is removed, as the runner does (4.9 step 5).
 * White space inside the password counts. The page seals the text as typed: this function only counts.
 */
export function vaultPasswordBytes(password) {
  const bytes = utf8(password);
  let start = 0;
  let end = bytes.length;
  while (start < end && isAsciiSpace(bytes[start])) start++;
  while (end > start && isAsciiSpace(bytes[end - 1])) end--;
  zero(bytes);
  return end - start;
}

// --- the seal ---------------------------------------------------------------------------------------------------------

/**
 * Seal the vault password to the seal key of the runner node (11.11).
 * `sealKey` is the answer of `GET /api/seal-key`: `{key_id, public_key}` with the key as base64.
 * `run` holds the members of the run request: `channel_hash`, `hosts`, `inventory`, `key`, `mode`, `playbook`, `vars`.
 * It gives the member `sealed` of the run request: `{key_id, epk, nonce, ciphertext}`, each as base64.
 * `random(n)` is for the tests.
 */
export async function sealSecret(password, sealKey, run, random = (n) => globalThis.crypto.getRandomValues(new Uint8Array(n))) {
  const secret = utf8(password);
  try {
    if (vaultPasswordBytes(password) < MIN_SECRET_BYTES) {
      throw new KeyboxError("secret_too_short", `The vault password needs ${MIN_SECRET_BYTES} bytes or more.`);
    }
    if (secret.length > MAX_SECRET_BYTES) {
      throw new KeyboxError("secret_too_long", `The vault password has more than ${MAX_SECRET_BYTES} bytes.`);
    }
    const sealPublic = fromBase64(sealKey.public_key);
    if (sealPublic.length !== 32) throw new KeyboxError("invalid_seal_key", "The seal key is not valid.");
    const subtle = globalThis.crypto.subtle;
    const pair = await subtle.generateKey({ name: "X25519" }, true, ["deriveBits"]);
    const epk = new Uint8Array(await subtle.exportKey("raw", pair.publicKey));
    const peer = await subtle.importKey("raw", sealPublic, { name: "X25519" }, false, []);
    const ss = new Uint8Array(await subtle.deriveBits({ name: "X25519", public: peer }, pair.privateKey, 256));
    const base = await subtle.importKey("raw", ss, "HKDF", false, ["deriveBits"]);
    zero(ss);
    const keyBytes = new Uint8Array(await subtle.deriveBits({ name: "HKDF", hash: "SHA-256", salt: concat(epk, sealPublic), info: INFO }, base, 256));
    const key = await subtle.importKey("raw", keyBytes, { name: "AES-GCM" }, false, ["encrypt"]);
    zero(keyBytes);
    const nonce = random(NONCE_BYTES);
    const aad = await sealAad(run, sealKey.key_id);
    const ciphertext = new Uint8Array(await subtle.encrypt({ name: "AES-GCM", iv: nonce, additionalData: aad, tagLength: 128 }, key, secret));
    return { key_id: sealKey.key_id, epk: toBase64(epk), nonce: toBase64(nonce), ciphertext: toBase64(ciphertext) };
  } finally {
    zero(secret);
  }
}
