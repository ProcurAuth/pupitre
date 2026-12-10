// SPDX-License-Identifier: MIT OR Apache-2.0
// The stored-key format of 11.5: make a blob, read its header, open it with a passphrase.
//
//   header = magic | version | kdf | m | t | p | salt | aead | name_len | name | fingerprint | created_at
//   blob   = header | nonce | ciphertext
//   record = type | container | comment
//
// The header is in clear and is the AAD of AES-256-GCM. The key of the cipher comes from Argon2id and HKDF-SHA256.

import { argon2id } from "../../vendor/argon2id.js";
import { buildNoneContainer, fingerprint, openNoneContainer, publicKeyLine } from "./openssh.js";
import {
  KeyboxError, Reader, Writer, concat, equalBytes, fromUtf8, readU64, sha256, u64, utf8, zero,
} from "./wire.js";

export const MAGIC = utf8("PUPK");
export const VERSION = 1;
export const KDF_ARGON2ID = 1;
export const AEAD_AES256GCM = 1;
/** The parameters at creation (11.5). */
export const CREATE_PARAMS = Object.freeze({ m: 65536, t: 3, p: 1 });
/** The bounds at read (11.5). */
export const READ_BOUNDS = Object.freeze({ mMin: 19456, mMax: 262144, tMin: 2, tMax: 10, p: 1 });
/** The largest blob (11.5, check 1). */
export const MAX_BLOB_BYTES = 8192;
export const SALT_BYTES = 16;
export const NONCE_BYTES = 12;
const TAG_BYTES = 16;
const NAME_RULE = /^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$/;
const HKDF_INFO = utf8("pupitre-key-v1");

const TYPE_BYTE = { ed25519: 1, "ecdsa-p256": 2, "ecdsa-p384": 3, rsa: 4 };

const invalidBlob = () => new KeyboxError("invalid_blob", "The stored key is not valid.");
const wrongPassphrase = () => new KeyboxError("wrong_passphrase", "Wrong passphrase");

/** True when the name follows the rule of 2.1 for a stored-key name. */
export function validKeyName(name) {
  return typeof name === "string" && NAME_RULE.test(name);
}

function checkBounds({ m, t, p }) {
  if (m < READ_BOUNDS.mMin || m > READ_BOUNDS.mMax || t < READ_BOUNDS.tMin || t > READ_BOUNDS.tMax || p !== READ_BOUNDS.p) {
    throw new KeyboxError(
      "kdf_out_of_bounds",
      `The stored key uses a derivation that is outside the bounds: m=${m}, t=${t}, p=${p}. `
        + `The page needs m from ${READ_BOUNDS.mMin} to ${READ_BOUNDS.mMax}, t from ${READ_BOUNDS.tMin} to ${READ_BOUNDS.tMax} and p=${READ_BOUNDS.p}.`,
    );
  }
}

/**
 * Read the header of a blob and make the checks 1 and 2 of 11.5. It never reads the body.
 * It gives the fields, `header` (the bytes of the header, the AAD) and `bodyAt` (the offset of the nonce).
 */
export function readHeader(blob) {
  if (!(blob instanceof Uint8Array) || blob.length > MAX_BLOB_BYTES) throw invalidBlob();
  const r = new Reader(blob, "invalid_blob", "The stored key is not valid.");
  if (!equalBytes(r.take(4), MAGIC)) throw invalidBlob();
  const version = r.u8();
  const kdf = r.u8();
  if (version !== VERSION || kdf !== KDF_ARGON2ID) throw invalidBlob();
  const m = r.u32();
  const t = r.u8();
  const p = r.u8();
  const salt = r.take(SALT_BYTES);
  const aead = r.u8();
  if (aead !== AEAD_AES256GCM) throw invalidBlob();
  const nameLen = r.u8();
  const nameBytes = r.take(nameLen);
  const name = String.fromCharCode.apply(null, nameBytes);
  if (!validKeyName(name)) throw invalidBlob();
  const fingerprintBytes = r.take(32);
  let createdAt;
  try {
    createdAt = readU64(r.take(8));
  } catch {
    throw invalidBlob(); // above 2^53-1
  }
  const bodyAt = r.at;
  if (r.remaining < NONCE_BYTES + TAG_BYTES) throw invalidBlob();
  checkBounds({ m, t, p });
  return {
    version, kdf, m, t, p, salt: salt.slice(), aead, name, fingerprint: fingerprintBytes.slice(), createdAt,
    header: blob.slice(0, bodyAt), bodyAt,
  };
}

function headerBytes({ m, t, p, salt, name, fingerprint: fp, createdAt }) {
  return new Writer()
    .raw(MAGIC).u8(VERSION).u8(KDF_ARGON2ID).u32(m).u8(t).u8(p).raw(salt).u8(AEAD_AES256GCM)
    .u8(name.length).raw(utf8(name)).raw(fp).raw(u64(createdAt))
    .bytes();
}

/** NFC and UTF-8 of the passphrase (11.5). */
function passphraseBytes(passphrase) {
  return utf8(String(passphrase).normalize("NFC"));
}

async function deriveDek(passphrase, { m, t, p, salt }, header) {
  const pass = passphraseBytes(passphrase);
  let kek;
  try {
    kek = argon2id(pass, salt, { m, t, p, dkLen: 32 });
  } finally {
    zero(pass);
  }
  const subtle = globalThis.crypto.subtle;
  const base = await subtle.importKey("raw", kek, "HKDF", false, ["deriveBits"]);
  zero(kek);
  const dek = new Uint8Array(await subtle.deriveBits({ name: "HKDF", hash: "SHA-256", salt: await sha256(header), info: HKDF_INFO }, base, 256));
  try {
    return await subtle.importKey("raw", dek, { name: "AES-GCM" }, false, ["encrypt", "decrypt"]);
  } finally {
    zero(dek);
  }
}

function randomBytes(n) {
  return globalThis.crypto.getRandomValues(new Uint8Array(n));
}

/**
 * Make a stored-key blob from the result of `openKey` (11.5).
 * `options`: `name` (rule of 2.1), `passphrase` (text), `createdAt` (seconds since 1970, an integer).
 * `params` and `random` are for the tests: `params` has `{m, t, p}` and MUST be inside the bounds of read; `random(n)` gives n bytes.
 */
export async function makeStoredKey(opened, { name, passphrase, createdAt, params = CREATE_PARAMS, random = randomBytes }) {
  if (!validKeyName(name)) throw new KeyboxError("invalid_name", "The key name is not valid.");
  if (typeof passphrase !== "string" || passphrase.length === 0) {
    throw new KeyboxError("invalid_passphrase", "A stored key needs a passphrase.");
  }
  if (!Number.isSafeInteger(createdAt) || createdAt < 0) throw new KeyboxError("invalid_time", "The creation time is not valid.");
  checkBounds(params);
  const salt = random(SALT_BYTES);
  const nonce = random(NONCE_BYTES);
  const fp = await sha256(opened.publicBlob);
  const header = headerBytes({ ...params, salt, name, fingerprint: fp, createdAt });
  const container = buildNoneContainer(opened.publicBlob, opened.body);
  const record = new Writer().u8(TYPE_BYTE[opened.pub.type]).string(container).string(utf8(opened.comment)).bytes();
  const key = await deriveDek(passphrase, { ...params, salt }, header);
  const sealed = new Uint8Array(await globalThis.crypto.subtle.encrypt({ name: "AES-GCM", iv: nonce, additionalData: header, tagLength: 128 }, key, record));
  zero(record);
  zero(container);
  const blob = concat(header, nonce, sealed);
  if (blob.length > MAX_BLOB_BYTES) throw new KeyboxError("blob_too_large", `The stored key is larger than ${MAX_BLOB_BYTES} bytes.`);
  return { blob, fingerprint: await fingerprint(opened.publicBlob), publicKey: publicKeyLine(opened.publicBlob), type: opened.pub.type };
}

/**
 * Open a stored-key blob with the passphrase, in the order of the checks of 11.5.
 * `expectedName` is the name that the page asked for. `policy` has `keyTypes` and `rsaMinBits` (11.2).
 * It gives the result of `openKey`: `{pub, publicBlob, secret, comment, body}`.
 * The checks 1 to 3 give their own errors. The checks 4 to 6 give the one error `wrong_passphrase`.
 */
export async function openStoredKey(blob, passphrase, expectedName, policy) {
  const h = readHeader(blob); // checks 1 and 2
  if (h.name !== expectedName) {
    throw new KeyboxError("name_mismatch", "The stored key has another name than the name that the page asked for.");
  }
  if (typeof passphrase !== "string" || passphrase.length === 0) throw wrongPassphrase();
  const key = await deriveDek(passphrase, h, h.header);
  let record;
  try {
    record = new Uint8Array(await globalThis.crypto.subtle.decrypt(
      { name: "AES-GCM", iv: blob.subarray(h.bodyAt, h.bodyAt + NONCE_BYTES), additionalData: h.header, tagLength: 128 },
      key,
      blob.subarray(h.bodyAt + NONCE_BYTES),
    ));
  } catch {
    throw wrongPassphrase(); // check 4
  }
  let opened;
  try {
    const r = new Reader(record);
    const typeByte = r.u8();
    const container = r.string().slice();
    const comment = fromUtf8(r.string());
    r.end();
    opened = await openNoneContainer(container, policy); // check 5
    opened.comment = comment;
    if (TYPE_BYTE[opened.pub.type] !== typeByte) throw wrongPassphrase();
    if (!equalBytes(await sha256(opened.publicBlob), h.fingerprint)) throw wrongPassphrase(); // check 6
    zero(container);
  } catch (err) {
    if (err instanceof KeyboxError && (err.code === "type_not_allowed" || err.code === "rsa_size" || err.code === "type_refused")) throw err;
    throw wrongPassphrase();
  } finally {
    zero(record);
  }
  return opened;
}
