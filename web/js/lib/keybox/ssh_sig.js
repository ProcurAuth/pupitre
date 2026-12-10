// SPDX-License-Identifier: MIT OR Apache-2.0
// The validator of what the page signs (11.9), the caps (11.10) and the encoder of the SSH signature.
// The worker of the page key holds one `SignLedger`. The ledger and the signing keys never leave the worker (11.4).

import { KeyboxError, Reader, Writer, bigIntToBytes, bytesToBigInt, equalBytes, toBase64Url, utf8 } from "./wire.js";

/** The signature algorithms of each key type (11.2). `ssh-rsa` is not here, because it uses SHA-1. */
export const SIGN_ALGORITHMS = Object.freeze({
  ed25519: Object.freeze(["ssh-ed25519"]),
  "ecdsa-p256": Object.freeze(["ecdsa-sha2-nistp256"]),
  "ecdsa-p384": Object.freeze(["ecdsa-sha2-nistp384"]),
  rsa: Object.freeze(["rsa-sha2-512", "rsa-sha2-256"]),
});

/** The refusal codes of 11.9, in the order of the checks. */
export const REFUSALS = Object.freeze([
  "not_userauth", "wrong_user", "wrong_key", "unknown_run", "host_not_approved", "replay", "cap_reached",
]);

/** The hard bounds of 11.10. */
export const CAP_PER_HOST_MAX = 64;
export const CAP_PER_HOST_COUNT_MAX = 64;
export const CAP_PER_SECOND = 20;
/** The most bytes that the validator reads: it refuses a larger body at once (a bound of this code). */
export const MAX_DATA_BYTES = 8192;

const H_LENGTHS = [32, 48, 64];

/**
 * Parse the data of an SSH user authentication with a public key (RFC 4252 section 7, 11.9).
 * It accepts the exact form only. It returns null for each other byte sequence.
 */
export function parseUserauth(data) {
  if (!(data instanceof Uint8Array) || data.length > MAX_DATA_BYTES) return null;
  try {
    const r = new Reader(data);
    const sessionId = r.string();
    if (!H_LENGTHS.includes(sessionId.length)) return null;
    if (r.u8() !== 50) return null;
    const user = r.string();
    if (!equalBytes(r.string(), utf8("ssh-connection"))) return null;
    if (!equalBytes(r.string(), utf8("publickey"))) return null;
    if (r.u8() !== 1) return null;
    const algorithm = r.text();
    const publicBlob = r.string();
    r.end();
    return { sessionId, user, algorithm, publicBlob };
  } catch {
    return null;
  }
}

const hex = (bytes) => Array.from(bytes, (b) => b.toString(16).padStart(2, "0")).join("");

/**
 * The state of the checks of 11.9 and the caps of 11.10, for each run of the tab.
 * `now` and `sleep` are for the tests: they give the time in ms and a wait of ms.
 */
export class SignLedger {
  constructor({ now = () => Date.now(), sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms)) } = {}) {
    this.now = now;
    this.sleep = sleep;
    this.runs = new Map();
    this.windowStart = -Infinity;
    this.inWindow = 0;
  }

  /**
   * Register a run that this tab started. `run` is `{hosts, users: [{host, user}], maxSignatures, maxPerHost, keyType, publicBlob}`.
   * The values come from the start answer (5.21) and from the session (5.8).
   */
  registerRun(runId, run) {
    if (typeof runId !== "string" || runId === "" || !Array.isArray(run.hosts) || !Array.isArray(run.users)) {
      throw new KeyboxError("invalid_run", "The run is not valid.");
    }
    if (!SIGN_ALGORITHMS[run.keyType]) throw new KeyboxError("invalid_run", "The key type of the run is not valid.");
    const users = new Map();
    for (const u of run.users) users.set(u.host, utf8(u.user));
    const hosts = new Set(run.hosts);
    const hostCount = hosts.size;
    this.runs.set(runId, {
      hosts,
      users,
      keyType: run.keyType,
      publicBlob: run.publicBlob.slice(),
      lastN: 0,
      seen: new Set(),
      perHost: new Map(),
      total: 0,
      runCap: Math.min(run.maxSignatures, CAP_PER_HOST_MAX * hostCount),
      hostCap: Math.min(run.maxPerHost, CAP_PER_HOST_COUNT_MAX),
    });
  }

  /** Forget a run. */
  dropRun(runId) {
    this.runs.delete(runId);
  }

  /** The counts of a run, for the status line of the page. Null for an unknown run. */
  counts(runId) {
    const s = this.runs.get(runId);
    if (!s) return null;
    return { total: s.total, runCap: s.runCap, hostCap: s.hostCap, perHost: Object.fromEntries(s.perHost), lastN: s.lastN };
  }

  /**
   * Check a sign request in the order of 11.9. `request` is `{n, host, data}`.
   * It gives `{ok: true, algorithm}` and records the request, or `{ok: false, code}`.
   *
   * The order is the order of the table of 11.9, except that the two checks that need the run and the host come right after
   * `not_userauth`: the checks of the user and of the key read the data of the run and of the host.
   */
  check(runId, request) {
    const parsed = parseUserauth(request.data);
    if (!parsed) return { ok: false, code: "not_userauth" };
    const s = this.runs.get(runId);
    if (!s) return { ok: false, code: "unknown_run" };
    if (typeof request.host !== "string" || !s.hosts.has(request.host)) return { ok: false, code: "host_not_approved" };
    const user = s.users.get(request.host);
    if (!user || !equalBytes(user, parsed.user)) return { ok: false, code: "wrong_user" };
    if (!equalBytes(s.publicBlob, parsed.publicBlob) || !SIGN_ALGORITHMS[s.keyType].includes(parsed.algorithm)) {
      return { ok: false, code: "wrong_key" };
    }
    const h = hex(parsed.sessionId);
    if (!Number.isSafeInteger(request.n) || request.n <= s.lastN || s.seen.has(h)) return { ok: false, code: "replay" };
    const hostCount = s.perHost.get(request.host) || 0;
    if (s.total >= s.runCap || hostCount >= s.hostCap) return { ok: false, code: "cap_reached" };
    s.lastN = request.n;
    s.seen.add(h);
    s.perHost.set(request.host, hostCount + 1);
    s.total += 1;
    return { ok: true, algorithm: parsed.algorithm };
  }

  /**
   * Wait for a place in the cap of 20 signatures for each second (11.10). The wait ends at the start of the next second.
   * It never refuses. Call it after a successful `check`.
   */
  async rateSlot() {
    for (;;) {
      const t = this.now();
      if (t - this.windowStart >= 1000 || t < this.windowStart) {
        this.windowStart = t;
        this.inWindow = 0;
      }
      if (this.inWindow < CAP_PER_SECOND) {
        this.inWindow += 1;
        return;
      }
      await this.sleep(Math.max(1, this.windowStart + 1000 - t));
    }
  }
}

// --- the keys and the signature -----------------------------------------------------------------------------------------

/**
 * Make the non-extractable signing keys from the result of `openKey` (11.4). The result is `{type, keys}`:
 * one key for Ed25519 and ECDSA, and one key for each hash for RSA.
 */
export async function importSigningKeys(opened) {
  const subtle = globalThis.crypto.subtle;
  const { pub, secret } = opened;
  if (pub.type === "ed25519") {
    const jwk = { kty: "OKP", crv: "Ed25519", x: toBase64Url(pub.pk), d: toBase64Url(secret.seed) };
    return { type: "ed25519", keys: { default: await subtle.importKey("jwk", jwk, { name: "Ed25519" }, false, ["sign"]) } };
  }
  if (pub.type === "ecdsa-p256" || pub.type === "ecdsa-p384") {
    const size = pub.type === "ecdsa-p256" ? 32 : 48;
    const jwk = {
      kty: "EC", crv: pub.jwkCurve, x: toBase64Url(pub.q.slice(1, 1 + size)), y: toBase64Url(pub.q.slice(1 + size)),
      d: toBase64Url(leftPad(secret.d, size)),
    };
    const algorithm = { name: "ECDSA", namedCurve: pub.jwkCurve };
    return { type: pub.type, keys: { default: await subtle.importKey("jwk", jwk, algorithm, false, ["sign"]) } };
  }
  const d = bytesToBigInt(secret.d);
  const p = bytesToBigInt(secret.p);
  const q = bytesToBigInt(secret.q);
  const jwk = {
    kty: "RSA", n: toBase64Url(secret.n), e: toBase64Url(secret.e), d: toBase64Url(secret.d), p: toBase64Url(secret.p),
    q: toBase64Url(secret.q), dp: toBase64Url(bigIntToBytes(d % (p - 1n))), dq: toBase64Url(bigIntToBytes(d % (q - 1n))),
    qi: toBase64Url(secret.iqmp),
  };
  const keys = {};
  for (const [name, hash] of [["rsa-sha2-512", "SHA-512"], ["rsa-sha2-256", "SHA-256"]]) {
    keys[name] = await subtle.importKey("jwk", jwk, { name: "RSASSA-PKCS1-v1_5", hash }, false, ["sign"]);
  }
  return { type: "rsa", keys };
}

function leftPad(bytes, size) {
  if (bytes.length > size) throw new KeyboxError("invalid_key", "This key is not valid.");
  const out = new Uint8Array(size);
  out.set(bytes, size - bytes.length);
  return out;
}

/** The two values of an ECDSA signature in the form of WebCrypto (IEEE P1363) as the SSH signature bytes: two `mpint`. */
function ecdsaSshBytes(p1363) {
  const half = p1363.length / 2;
  return new Writer().mpint(p1363.subarray(0, half)).mpint(p1363.subarray(half)).bytes();
}

/** The SSH signature blob (11.9): the algorithm name and the signature bytes, each as an SSH string. */
export function encodeSignature(algorithm, signatureBytes) {
  const inner = algorithm.startsWith("ecdsa-sha2-") ? ecdsaSshBytes(signatureBytes) : signatureBytes;
  return new Writer().string(algorithm).string(inner).bytes();
}

/** Sign the data with the algorithm that the validator accepted. It gives the SSH signature blob. */
export async function signData(signer, algorithm, data) {
  const subtle = globalThis.crypto.subtle;
  if (!SIGN_ALGORITHMS[signer.type].includes(algorithm)) throw new KeyboxError("wrong_key", "The algorithm does not fit the key.");
  let raw;
  if (signer.type === "ed25519") {
    raw = await subtle.sign({ name: "Ed25519" }, signer.keys.default, data);
  } else if (signer.type === "rsa") {
    raw = await subtle.sign({ name: "RSASSA-PKCS1-v1_5" }, signer.keys[algorithm], data);
  } else {
    const hash = signer.type === "ecdsa-p256" ? "SHA-256" : "SHA-384";
    raw = await subtle.sign({ name: "ECDSA", hash }, signer.keys.default, data);
  }
  return encodeSignature(algorithm, new Uint8Array(raw));
}
