// SPDX-License-Identifier: MIT OR Apache-2.0
// The parser of the format `openssh-key-v1` and the checks of 11.2. It has no UI and no state.
//
// Two steps. `parseKey` reads the text and applies the rules that need no passphrase: the format, the cipher, the rounds,
// the key type and the RSA size. `openKey` decrypts the private section and checks it. A failure of `openKey` gives the one
// message `Wrong passphrase` for a key with a passphrase (11.2), so the message is no oracle.

import { bcryptPbkdf } from "./bcrypt_pbkdf.js";
import {
  KeyboxError, Reader, Writer, bytesToBigInt, concat, equalBytes, fromBase64, fromUtf8, sha256,
  stripLeadingZeros, toBase64, toBase64NoPad, utf8, zero,
} from "./wire.js";

/** The key types of `runner.key_types` (6.12), in the names of the configuration. */
export const KEY_TYPES = Object.freeze(["ed25519", "ecdsa-p256", "ecdsa-p384", "rsa"]);

/** The largest key text that the page reads (a bound of this code: an RSA key of 4096 bits has about 3.5 KiB). */
export const MAX_KEY_TEXT_BYTES = 16384;
/** The most rounds of `bcrypt` that the page accepts (11.2). */
export const MAX_KDF_ROUNDS = 1024;
/** The largest RSA key that the page accepts (11.2). */
export const MAX_RSA_BITS = 4096;
const MAX_SALT_BYTES = 64;

const MAGIC = utf8("openssh-key-v1\0");
const BEGIN = "-----BEGIN OPENSSH PRIVATE KEY-----";
const END = "-----END OPENSSH PRIVATE KEY-----";

// The name of the GCM cipher ends with the OpenSSH suffix (11.2).
const GCM = "aes256-gcm@openssh.com";

const CIPHERS = {
  none: { keyLen: 0, ivLen: 0, block: 8, tag: 0 },
  "aes256-ctr": { keyLen: 32, ivLen: 16, block: 16, tag: 0 },
  [GCM]: { keyLen: 32, ivLen: 12, block: 16, tag: 16 },
};

/** The value `<a>` of the messages of 11.2: 100, or `runner.key_min_kdf_rounds` when it is above 100. */
export function commandRounds(minKdfRounds) {
  return minKdfRounds > 100 ? minKdfRounds : 100;
}

function convertCommand(policy) {
  return `ssh-keygen -p -a ${commandRounds(policy.minKdfRounds)} -f <file>`;
}

function invalid() {
  return new KeyboxError("invalid_key", "This key is not valid.");
}

/** Show a name from a file in a message, with only safe characters. */
function safeName(name) {
  const text = String(name).replace(/[^\x21-\x7e]/g, "?");
  return text.length > 40 ? text.slice(0, 40) + "..." : text;
}

// --- the text ----------------------------------------------------------------------------------------------------------

function decodeText(text, policy) {
  const notOpenssh = new KeyboxError(
    "not_openssh",
    `This key is not in the OpenSSH format. Convert it with: ${convertCommand(policy)}`,
  );
  if (typeof text !== "string" || utf8(text).length > MAX_KEY_TEXT_BYTES) {
    throw new KeyboxError("key_too_large", `The key text is empty or longer than ${MAX_KEY_TEXT_BYTES} bytes.`);
  }
  const lines = text.replace(/\r\n/g, "\n").split("\n").map((l) => l.trim());
  while (lines.length && lines[0] === "") lines.shift();
  while (lines.length && lines[lines.length - 1] === "") lines.pop();
  if (lines.length < 3 || lines[0] !== BEGIN || lines[lines.length - 1] !== END) throw notOpenssh;
  const body = lines.slice(1, -1).join("");
  try {
    return fromBase64(body);
  } catch {
    throw notOpenssh;
  }
}

// --- the public key ----------------------------------------------------------------------------------------------------

const ECDSA = {
  "ecdsa-sha2-nistp256": { type: "ecdsa-p256", curve: "nistp256", jwk: "P-256", point: 65 },
  "ecdsa-sha2-nistp384": { type: "ecdsa-p384", curve: "nistp384", jwk: "P-384", point: 97 },
};

/**
 * Read a public key blob of OpenSSH. It gives the type of the configuration, the SSH name and the values.
 * It refuses the types of 11.2 that the page never accepts.
 */
export function readPublicBlob(blob, policy) {
  const r = new Reader(blob, "invalid_key", "This key is not valid.");
  const name = r.text();
  let info;
  if (name === "ssh-ed25519") {
    const pk = r.string();
    if (pk.length !== 32) throw invalid();
    info = { type: "ed25519", sshName: name, pk: pk.slice() };
  } else if (ECDSA[name]) {
    const c = ECDSA[name];
    const curve = r.text();
    const q = r.string();
    if (curve !== c.curve || q.length !== c.point || q[0] !== 4) throw invalid();
    info = { type: c.type, sshName: name, curve: c.curve, jwkCurve: c.jwk, q: q.slice() };
  } else if (name === "ssh-rsa") {
    const e = r.mpint();
    const n = r.mpint();
    if (n.length === 0 || e.length === 0) throw invalid();
    info = { type: "rsa", sshName: name, e: e.slice(), n: n.slice(), bits: bitLength(n) };
  } else if (name === "ecdsa-sha2-nistp521") {
    throw new KeyboxError("type_refused", "This key type is not accepted: ecdsa-sha2-nistp521 (P-521).");
  } else if (name === "ssh-dss") {
    throw new KeyboxError("type_refused", "This key type is not accepted: ssh-dss (DSA).");
  } else if (name.startsWith("sk-")) {
    throw new KeyboxError("type_refused", `This key type is not accepted: ${safeName(name)} (security key).`);
  } else {
    throw new KeyboxError("type_refused", `This key type is not accepted: ${safeName(name)}.`);
  }
  r.end();
  checkKeyType(info, policy);
  return info;
}

function bitLength(bytes) {
  const m = stripLeadingZeros(bytes);
  if (m.length === 0) return 0;
  return (m.length - 1) * 8 + (32 - Math.clz32(m[0]));
}

/** Check the type against `policy.keyTypes` and the RSA size against `policy.rsaMinBits` and the cap of 4096 bits (11.2). */
export function checkKeyType(info, policy) {
  if (!policy.keyTypes.includes(info.type)) {
    throw new KeyboxError(
      "type_not_allowed",
      `This key type (${info.type}) is not allowed here. Allowed key types: ${policy.keyTypes.join(", ")}.`,
    );
  }
  if (info.type === "rsa" && (info.bits < policy.rsaMinBits || info.bits > MAX_RSA_BITS)) {
    throw new KeyboxError(
      "rsa_size",
      `This RSA key has ${info.bits} bits. Pupitre needs ${policy.rsaMinBits} to ${MAX_RSA_BITS} bits.`,
    );
  }
}

/** The OpenSSH public key line of a blob: the type and the Base64 key, with one space and no comment (11.4). */
export function publicKeyLine(blob) {
  const name = new Reader(blob).text();
  return `${name} ${toBase64(blob)}`;
}

/** The fingerprint of a public key blob: `SHA256:` and the Base64 text of the SHA-256, without padding (11.4). */
export async function fingerprint(blob) {
  return "SHA256:" + toBase64NoPad(await sha256(blob));
}

// --- the container -----------------------------------------------------------------------------------------------------

/**
 * Read the container `openssh-key-v1` from bytes, with no policy. It checks the structure only.
 * A container of one key is the only form that the page accepts.
 */
export function readContainer(bytes) {
  const r = new Reader(bytes, "invalid_key", "This key is not valid.");
  if (!equalBytes(r.take(MAGIC.length), MAGIC)) throw invalid();
  const cipher = r.text();
  // A cipher that the page never accepts: the layout after it can differ (for example the length of the tag).
  // The caller refuses the cipher, so the rest is not read.
  if (!CIPHERS[cipher]) return { cipher, kdf: "", rounds: 0, salt: null, publicBlob: new Uint8Array(0), privateSection: new Uint8Array(0), tag: new Uint8Array(0) };
  const kdf = r.text();
  const kdfOptions = r.string();
  const nkeys = r.u32();
  if (nkeys !== 1) throw invalid();
  const publicBlob = r.string();
  const privateSection = r.string();
  const c = CIPHERS[cipher];
  const tag = r.take(c.tag);
  r.end();
  let rounds = 0;
  let salt = null;
  if (cipher === "none") {
    if (kdf !== "none" || kdfOptions.length !== 0) throw invalid();
  } else {
    if (kdf !== "bcrypt") throw invalid();
    const o = new Reader(kdfOptions);
    salt = o.string();
    rounds = o.u32();
    o.end();
    if (salt.length < 1 || salt.length > MAX_SALT_BYTES) throw invalid();
  }
  return { cipher, kdf, rounds, salt, publicBlob, privateSection, tag };
}

/**
 * Read a key text and apply the rules of 11.2 that need no passphrase.
 * `policy` is `{keyTypes, rsaMinBits, requirePassphrase, minKdfRounds}`, from the session answer (5.8).
 * The result holds the container, the public key and `hasPassphrase`. It holds no private value.
 */
export function parseKey(text, policy) {
  const bytes = decodeText(text, policy);
  const container = readContainer(bytes);
  if (!CIPHERS[container.cipher]) {
    throw new KeyboxError(
      "cipher_refused",
      `This key uses the cipher ${safeName(container.cipher)}. Pupitre accepts ${Object.keys(CIPHERS).join(", ")}. `
        + `Protect it again with: ${convertCommand(policy)}`,
    );
  }
  const hasPassphrase = container.cipher !== "none";
  if (!hasPassphrase && policy.requirePassphrase) {
    throw new KeyboxError(
      "no_passphrase",
      `This key has no passphrase. Add one with: ${convertCommand(policy)}`,
    );
  }
  if (hasPassphrase && container.rounds < policy.minKdfRounds) {
    throw new KeyboxError(
      "few_rounds",
      `This key uses ${container.rounds} rounds. Pupitre needs ${policy.minKdfRounds} or more. `
        + `Protect it again with: ${convertCommand(policy)}`,
    );
  }
  if (hasPassphrase && container.rounds > MAX_KDF_ROUNDS) {
    throw new KeyboxError(
      "many_rounds",
      `This key uses more than ${MAX_KDF_ROUNDS} rounds. Protect it again with: ${convertCommand(policy)}`,
    );
  }
  const pub = readPublicBlob(container.publicBlob, policy);
  return { container, pub, hasPassphrase, publicBlob: container.publicBlob.slice() };
}

// --- the private section -----------------------------------------------------------------------------------------------

/** The error of `openKey` for a key with a passphrase and for a key without one. */
function failure(hasPassphrase) {
  return hasPassphrase ? new KeyboxError("wrong_passphrase", "Wrong passphrase") : invalid();
}

async function decryptSection(container, passphrase) {
  if (container.cipher === "none") return container.privateSection.slice();
  const c = CIPHERS[container.cipher];
  if (container.privateSection.length === 0 || container.privateSection.length % c.block !== 0) throw invalid();
  const material = await bcryptPbkdf(passphrase, container.salt, container.rounds, c.keyLen + c.ivLen);
  const key = material.slice(0, c.keyLen);
  const iv = material.slice(c.keyLen);
  zero(material);
  const subtle = globalThis.crypto.subtle;
  try {
    if (container.cipher === "aes256-ctr") {
      const k = await subtle.importKey("raw", key, { name: "AES-CTR" }, false, ["decrypt"]);
      return new Uint8Array(await subtle.decrypt({ name: "AES-CTR", counter: iv, length: 128 }, k, container.privateSection));
    }
    const k = await subtle.importKey("raw", key, { name: "AES-GCM" }, false, ["decrypt"]);
    return new Uint8Array(await subtle.decrypt(
      { name: "AES-GCM", iv, tagLength: 128 }, k, concat(container.privateSection, container.tag),
    ));
  } finally {
    zero(key);
    zero(iv);
  }
}

/**
 * Read the decrypted private section and check it against the public key (11.2, "Checks after the parse").
 * The result has the secret values and `body`: the bytes of the section without the padding.
 */
function readPrivateSection(section, pub, blockSize) {
  const r = new Reader(section);
  const check1 = r.u32();
  const check2 = r.u32();
  if (check1 !== check2) throw invalid();
  const name = r.text();
  if (name !== pub.sshName) throw invalid();
  let secret;
  if (pub.type === "ed25519") {
    const pk = r.string();
    const sk = r.string();
    if (!equalBytes(pk, pub.pk) || sk.length !== 64 || !equalBytes(sk.subarray(32), pub.pk)) throw invalid();
    secret = { seed: sk.slice(0, 32) };
  } else if (pub.type === "rsa") {
    const n = r.mpint();
    const e = r.mpint();
    const d = r.mpint();
    const iqmp = r.mpint();
    const p = r.mpint();
    const q = r.mpint();
    if (!equalBytes(n, pub.n) || !equalBytes(e, pub.e)) throw invalid();
    if (bytesToBigInt(p) * bytesToBigInt(q) !== bytesToBigInt(n)) throw invalid();
    secret = { n: n.slice(), e: e.slice(), d: d.slice(), p: p.slice(), q: q.slice(), iqmp: iqmp.slice() };
  } else {
    const curve = r.text();
    const q = r.string();
    const d = r.mpint();
    if (curve !== pub.curve || !equalBytes(q, pub.q) || d.length === 0) throw invalid();
    secret = { d: d.slice() };
  }
  const comment = fromUtf8(r.string());
  const bodyEnd = r.at;
  // The padding is the bytes 1, 2, 3 and so on, up to the block size.
  const pad = r.remaining;
  if (pad >= blockSize) throw invalid();
  for (let i = 0; i < pad; i++) if (r.u8() !== i + 1) throw invalid();
  return { secret, comment, body: section.slice(0, bodyEnd) };
}

/**
 * Decrypt the key of `parseKey` with the passphrase (bytes of UTF-8) and check it.
 * It gives `{pub, publicBlob, secret, comment, body}`. `secret` holds the private values: the caller keeps them
 * for as short a time as it can and then calls `wipe(secret)`.
 * A failure of a key with a passphrase gives the code `wrong_passphrase`. A failure of a key without one gives `invalid_key`.
 */
export async function openKey(parsed, passphraseBytes) {
  const { container, pub, hasPassphrase } = parsed;
  if (hasPassphrase && (!passphraseBytes || passphraseBytes.length === 0)) throw failure(true);
  let section;
  try {
    section = await decryptSection(container, passphraseBytes);
  } catch (err) {
    // A failed tag of AES-GCM is a wrong passphrase. A structure error of the file is not.
    if (err instanceof KeyboxError) throw err;
    throw failure(hasPassphrase);
  }
  try {
    const out = readPrivateSection(section, pub, CIPHERS[container.cipher].block);
    return { pub, publicBlob: parsed.publicBlob, secret: out.secret, comment: out.comment, body: out.body };
  } catch {
    throw failure(hasPassphrase);
  } finally {
    zero(section);
  }
}

/** Overwrite the private values of `openKey`. */
export function wipe(opened) {
  for (const value of Object.values(opened.secret || {})) zero(value);
  zero(opened.body);
}

// --- the container of a stored key (11.5) -------------------------------------------------------------------------------

/** Build the container with the cipher `none` from a public blob and the bytes of a private section without padding. */
export function buildNoneContainer(publicBlob, body) {
  const padLen = (8 - (body.length % 8)) % 8;
  const pad = new Uint8Array(padLen);
  for (let i = 0; i < padLen; i++) pad[i] = i + 1;
  return new Writer()
    .raw(MAGIC)
    .string("none")
    .string("none")
    .string(new Uint8Array(0))
    .u32(1)
    .string(publicBlob)
    .string(concat(body, pad))
    .bytes();
}

/**
 * Open a container with the cipher `none` that the page made (11.5, check 5). It applies the checks of the type and gives the
 * same result as `openKey`. A failure gives the code `invalid_key`.
 */
export async function openNoneContainer(bytes, policy) {
  const container = readContainer(bytes);
  if (container.cipher !== "none") throw invalid();
  const pub = readPublicBlob(container.publicBlob, policy);
  return openKey({ container, pub, hasPassphrase: false, publicBlob: container.publicBlob.slice() }, null);
}
