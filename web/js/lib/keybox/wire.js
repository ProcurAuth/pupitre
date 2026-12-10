// SPDX-License-Identifier: MIT OR Apache-2.0
// Byte helpers of the page key code (11.15): the SSH wire types of RFC 4251, base64, hex and the error type.
// The other modules of this folder use only these helpers for the wire formats.

/** The error of the page key code. `code` is a stable name. `message` is the text for the user. */
export class KeyboxError extends Error {
  constructor(code, message) {
    super(message);
    this.name = "KeyboxError";
    this.code = code;
  }
}

const encoder = new TextEncoder();
const decoder = new TextDecoder("utf-8", { fatal: true });

/** Encode a text as UTF-8. */
export function utf8(text) {
  return encoder.encode(text);
}

/** Decode UTF-8 bytes. A byte sequence that is not UTF-8 gives a KeyboxError with the code `invalid_key`. */
export function fromUtf8(bytes) {
  try {
    return decoder.decode(bytes);
  } catch {
    throw new KeyboxError("invalid_key", "The key is not valid.");
  }
}

/** Join byte arrays. */
export function concat(...parts) {
  let size = 0;
  for (const p of parts) size += p.length;
  const out = new Uint8Array(size);
  let at = 0;
  for (const p of parts) {
    out.set(p, at);
    at += p.length;
  }
  return out;
}

/** True when both arrays have the same bytes. The time does not depend on the position of a difference. */
export function equalBytes(a, b) {
  if (a.length !== b.length) return false;
  let diff = 0;
  for (let i = 0; i < a.length; i++) diff |= a[i] ^ b[i];
  return diff === 0;
}

/** Overwrite the bytes with zero. This is best effort: JavaScript cannot guarantee it. */
export function zero(bytes) {
  if (bytes && typeof bytes.fill === "function") bytes.fill(0);
}

export function toHex(bytes) {
  let out = "";
  for (const b of bytes) out += b.toString(16).padStart(2, "0");
  return out;
}

export function fromHex(text) {
  if (typeof text !== "string" || text.length % 2 !== 0 || !/^[0-9a-fA-F]*$/.test(text)) {
    throw new KeyboxError("invalid_hex", "The hexadecimal text is not valid.");
  }
  const out = new Uint8Array(text.length / 2);
  for (let i = 0; i < out.length; i++) out[i] = parseInt(text.slice(2 * i, 2 * i + 2), 16);
  return out;
}

const B64 = /^(?:[A-Za-z0-9+/]{4})*(?:[A-Za-z0-9+/]{2}==|[A-Za-z0-9+/]{3}=)?$/;

/** Base64 with the standard alphabet and padding (5.1). */
export function toBase64(bytes) {
  let text = "";
  for (let i = 0; i < bytes.length; i += 0x8000) {
    text += String.fromCharCode.apply(null, bytes.subarray(i, i + 0x8000));
  }
  return btoa(text);
}

/** Strict base64: the standard alphabet, padding, no white space. */
export function fromBase64(text) {
  if (typeof text !== "string" || !B64.test(text)) {
    throw new KeyboxError("invalid_base64", "The base64 text is not valid.");
  }
  const raw = atob(text);
  const out = new Uint8Array(raw.length);
  for (let i = 0; i < raw.length; i++) out[i] = raw.charCodeAt(i);
  return out;
}

/** Base64 without padding (the form of a fingerprint, 11.4). */
export function toBase64NoPad(bytes) {
  return toBase64(bytes).replace(/=+$/, "");
}

/** Base64url without padding (the form of a JSON Web Key). */
export function toBase64Url(bytes) {
  return toBase64(bytes).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
}

/** The bytes of a big-endian unsigned integer without leading zeros. Zero gives an empty array. */
export function stripLeadingZeros(bytes) {
  let i = 0;
  while (i < bytes.length && bytes[i] === 0) i++;
  return bytes.subarray(i);
}

export function bytesToBigInt(bytes) {
  let n = 0n;
  for (const b of bytes) n = (n << 8n) | BigInt(b);
  return n;
}

export function bigIntToBytes(n) {
  if (n === 0n) return new Uint8Array(0);
  let hex = n.toString(16);
  if (hex.length % 2) hex = "0" + hex;
  return fromHex(hex);
}

/** A reader of the SSH wire types of RFC 4251 section 5. A read past the end gives a KeyboxError. */
export class Reader {
  constructor(bytes, failCode = "invalid_key", failMessage = "The key is not valid.") {
    this.bytes = bytes;
    this.at = 0;
    this.failCode = failCode;
    this.failMessage = failMessage;
  }

  fail() {
    throw new KeyboxError(this.failCode, this.failMessage);
  }

  get remaining() {
    return this.bytes.length - this.at;
  }

  take(n) {
    if (!Number.isInteger(n) || n < 0 || n > this.remaining) this.fail();
    const out = this.bytes.subarray(this.at, this.at + n);
    this.at += n;
    return out;
  }

  u8() {
    return this.take(1)[0];
  }

  u32() {
    const b = this.take(4);
    return ((b[0] << 24) | (b[1] << 16) | (b[2] << 8) | b[3]) >>> 0;
  }

  /** A `string`: a 32-bit length and the bytes. The result is a view of the input. */
  string() {
    return this.take(this.u32());
  }

  /** A `string` of ASCII text. */
  text() {
    const b = this.string();
    for (const c of b) if (c < 0x20 || c > 0x7e) this.fail();
    return String.fromCharCode.apply(null, b);
  }

  /** An `mpint` that is not negative, as bytes without leading zeros. A negative value is refused. */
  mpint() {
    const b = this.string();
    if (b.length > 0 && (b[0] & 0x80) !== 0) this.fail();
    if (b.length > 1 && b[0] === 0 && (b[1] & 0x80) === 0) this.fail(); // not the shortest form
    return stripLeadingZeros(b);
  }

  /** True when no byte is left. */
  done() {
    return this.remaining === 0;
  }

  /** Fail when a byte is left. */
  end() {
    if (!this.done()) this.fail();
  }
}

/** A writer of the SSH wire types. */
export class Writer {
  constructor() {
    this.parts = [];
  }

  u8(n) {
    this.parts.push(Uint8Array.of(n & 0xff));
    return this;
  }

  u32(n) {
    this.parts.push(Uint8Array.of((n >>> 24) & 0xff, (n >>> 16) & 0xff, (n >>> 8) & 0xff, n & 0xff));
    return this;
  }

  raw(bytes) {
    this.parts.push(bytes);
    return this;
  }

  /** A `string` from bytes or from a text (UTF-8). */
  string(value) {
    const bytes = typeof value === "string" ? utf8(value) : value;
    this.u32(bytes.length);
    this.parts.push(bytes);
    return this;
  }

  /** An `mpint` from the bytes of a non-negative big-endian integer. */
  mpint(bytes) {
    const m = stripLeadingZeros(bytes);
    if (m.length > 0 && (m[0] & 0x80) !== 0) return this.string(concat(Uint8Array.of(0), m));
    return this.string(m);
  }

  bytes() {
    return concat(...this.parts);
  }
}

/** The big-endian 8-byte form of a non-negative integer that is at most 2^53-1. */
export function u64(n) {
  if (!Number.isSafeInteger(n) || n < 0) throw new KeyboxError("invalid_integer", "The integer is not valid.");
  const out = new Uint8Array(8);
  let v = BigInt(n);
  for (let i = 7; i >= 0; i--) {
    out[i] = Number(v & 0xffn);
    v >>= 8n;
  }
  return out;
}

export function readU64(bytes) {
  let v = 0n;
  for (const b of bytes) v = (v << 8n) | BigInt(b);
  if (v > BigInt(Number.MAX_SAFE_INTEGER)) throw new KeyboxError("invalid_integer", "The integer is not valid.");
  return Number(v);
}

/** SHA-256 with WebCrypto. */
export async function sha256(bytes) {
  return new Uint8Array(await globalThis.crypto.subtle.digest("SHA-256", bytes));
}
