// SPDX-License-Identifier: MIT OR Apache-2.0
// Helpers of the page key tests. A key is made with `ssh-keygen` at test time in a temporary folder that the helper removes.
// No private key file is part of the repository (11.16).

import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

export const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..", "..", "..");
export const kb = (name) => import(path.join(root, "web", "js", "lib", "keybox", name));
export const vendor = (name) => import(path.join(root, "web", "js", "vendor", name));
export const vectorsDir = path.join(root, "tests", "vectors");

/** The policy of the parse cases of 11.16: `runner.key_require_passphrase = false` and `runner.key_min_kdf_rounds = 16`. */
export const POLICY = Object.freeze({
  keyTypes: ["ed25519", "ecdsa-p256", "ecdsa-p384", "rsa"],
  rsaMinBits: 2048,
  requirePassphrase: false,
  minKdfRounds: 16,
});

export const enc = new TextEncoder();

/**
 * Make a key with `ssh-keygen`. `type` is `ed25519`, `ecdsa` or `rsa`. `bits` is for `ecdsa` and `rsa`.
 * `cipher` is `none` or a cipher name. It gives `{text, publicKey, passphrase}`.
 */
export function makeKey({ type, bits, cipher = "aes256-ctr", rounds = 16, passphrase = "correct horse", comment = "test-key", format } = {}) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "pupitre-keybox-"));
  try {
    const file = path.join(dir, "key");
    const args = ["-q", "-t", type, "-C", comment, "-f", file];
    if (bits) args.push("-b", String(bits));
    if (format) args.push("-m", format);
    if (cipher === "none") {
      args.push("-N", "");
    } else {
      args.push("-N", passphrase, "-a", String(rounds), "-Z", cipher);
    }
    const r = spawnSync("ssh-keygen", args, { encoding: "utf8" });
    if (r.error || r.status !== 0) {
      throw new Error(`ssh-keygen failed (the test needs openssh-client): ${r.error ? r.error.message : r.stderr}`);
    }
    const listing = spawnSync("ssh-keygen", ["-l", "-f", file + ".pub"], { encoding: "utf8" }).stdout;
    return {
      text: fs.readFileSync(file, "utf8"),
      publicKey: fs.readFileSync(file + ".pub", "utf8").trim().split(" ").slice(0, 2).join(" "),
      fingerprint: listing.split(" ")[1],
      comment,
      passphrase: cipher === "none" ? "" : passphrase,
    };
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
}

export const b64 = (bytes) => Buffer.from(bytes).toString("base64");
export const hex = (bytes) => Buffer.from(bytes).toString("hex");
export const fromHexText = (text) => new Uint8Array(Buffer.from(text, "hex"));
export const fromB64Text = (text) => new Uint8Array(Buffer.from(text, "base64"));

export function readVector(dir, name = "vectors.json") {
  return JSON.parse(fs.readFileSync(path.join(vectorsDir, dir, name), "utf8"));
}

/** The data of an SSH user authentication with a public key (RFC 4252 section 7) as the validator of 11.9 reads it. */
export function userauthData({
  sessionId = new Uint8Array(32).fill(7), type = 50, user = "deploy", service = "ssh-connection", method = "publickey",
  flag = 1, algorithm, blob, extra = new Uint8Array(0),
} = {}) {
  const parts = [];
  const str = (x) => {
    const b = typeof x === "string" ? enc.encode(x) : x;
    const n = Buffer.alloc(4);
    n.writeUInt32BE(b.length);
    parts.push(n, Buffer.from(b));
  };
  str(sessionId);
  parts.push(Buffer.from([type]));
  str(user);
  str(service);
  str(method);
  parts.push(Buffer.from([flag]));
  str(algorithm);
  str(blob);
  parts.push(Buffer.from(extra));
  return new Uint8Array(Buffer.concat(parts));
}

/** The blob of an OpenSSH public key line. */
export function blobOfLine(line) {
  return fromB64Text(line.split(" ")[1]);
}

function readSsh(bytes) {
  const out = [];
  let at = 0;
  while (at < bytes.length) {
    const n = Buffer.from(bytes.subarray(at, at + 4)).readUInt32BE(0);
    out.push(bytes.subarray(at + 4, at + 4 + n));
    at += 4 + n;
  }
  return out;
}

const b64url = (bytes) => Buffer.from(bytes).toString("base64url");
const stripZero = (b) => { let i = 0; while (i < b.length - 1 && b[i] === 0) i++; return b.subarray(i); };

/** Verify an SSH signature blob with node:crypto, from the public key blob. This is an implementation of its own. */
export function verifySshSignature(publicBlob, data, signatureBlob, crypto) {
  const [type, ...rest] = readSsh(publicBlob);
  const name = Buffer.from(type).toString();
  const [alg, sig] = readSsh(signatureBlob);
  const algorithm = Buffer.from(alg).toString();
  if (readSsh(signatureBlob).length !== 2) return false;
  if (name === "ssh-ed25519") {
    const key = crypto.createPublicKey({ key: { kty: "OKP", crv: "Ed25519", x: b64url(rest[0]) }, format: "jwk" });
    return algorithm === "ssh-ed25519" && crypto.verify(null, data, key, sig);
  }
  if (name.startsWith("ecdsa-sha2-")) {
    const crv = { nistp256: "P-256", nistp384: "P-384" }[Buffer.from(rest[0]).toString()];
    const q = rest[1];
    const size = (q.length - 1) / 2;
    const key = crypto.createPublicKey({ key: { kty: "EC", crv, x: b64url(q.subarray(1, 1 + size)), y: b64url(q.subarray(1 + size)) }, format: "jwk" });
    const [r, s] = readSsh(sig);
    const p1363 = Buffer.concat([Buffer.alloc(size - stripZero(r).length), stripZero(r), Buffer.alloc(size - stripZero(s).length), stripZero(s)]);
    const hash = name === "ecdsa-sha2-nistp256" ? "sha256" : "sha384";
    return algorithm === name && crypto.verify(hash, data, { key, dsaEncoding: "ieee-p1363" }, p1363);
  }
  const key = crypto.createPublicKey({ key: { kty: "RSA", e: b64url(stripZero(rest[0])), n: b64url(stripZero(rest[1])) }, format: "jwk" });
  const hash = { "rsa-sha2-256": "sha256", "rsa-sha2-512": "sha512" }[algorithm];
  return hash !== undefined && crypto.verify(hash, data, key, sig);
}
