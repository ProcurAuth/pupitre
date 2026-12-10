// SPDX-License-Identifier: MIT OR Apache-2.0
// 11.16 The vector files of tests/vectors/{ssh-sig,stored-key,seal}/ that the Rust side also reads.
// The generator is tests/page/keybox/gen_vectors.mjs. These tests read the committed files and check them with code of their own.

import assert from "node:assert/strict";
import crypto from "node:crypto";
import test from "node:test";
import { POLICY, blobOfLine, fromB64Text, kb, readVector, verifySshSignature } from "./helpers.mjs";

const S = await kb("ssh_sig.js");
const V = await kb("key_vault.js");
const SEAL = await kb("seal.js");
const { KeyboxError } = await kb("wire.js");

test("11.16 ssh-sig: each valid row has a signature that another implementation verifies, and the page validator accepts its data", () => {
  const file = readVector("ssh-sig");
  assert.ok(file.valid.length >= 5);
  const types = new Set(file.valid.map((v) => v.key_type));
  assert.deepEqual([...types].sort(), ["ecdsa-p256", "ecdsa-p384", "ed25519", "rsa"]);
  for (const v of file.valid) {
    const blob = blobOfLine(v.public_key);
    const data = fromB64Text(v.data_b64);
    assert.ok(verifySshSignature(blob, data, fromB64Text(v.signature_b64), crypto), v.name);
    // A signature does not verify for changed data.
    const other = data.slice();
    other[other.length - 1] ^= 1;
    assert.equal(verifySshSignature(blob, other, fromB64Text(v.signature_b64), crypto), false, v.name);
    const ledger = new S.SignLedger();
    ledger.registerRun("r", { hosts: file.run.hosts, users: file.run.users, maxSignatures: 8, maxPerHost: 4, keyType: v.key_type, publicBlob: blob });
    assert.deepEqual(ledger.check("r", { n: 1, host: "web-01", data }), { ok: true, algorithm: v.algorithm }, v.name);
  }
});

test("11.16 ssh-sig: each refused row is refused with its code", () => {
  const file = readVector("ssh-sig");
  assert.ok(file.refused.length >= 10);
  for (const r of file.refused) {
    const ledger = new S.SignLedger();
    ledger.registerRun("r", { hosts: file.run.hosts, users: file.run.users, maxSignatures: 8, maxPerHost: 4, keyType: file.run.run_key_type, publicBlob: blobOfLine(file.run.run_key_public_key) });
    assert.deepEqual(ledger.check("r", { n: r.n, host: r.host, data: fromB64Text(r.data_b64) }), { ok: false, code: r.expected }, r.name);
  }
  assert.deepEqual([...new Set(file.refused.map((r) => r.expected))].sort(), ["host_not_approved", "not_userauth", "wrong_key", "wrong_user"]);
});

test("11.16 stored-key: each valid row opens with its passphrase and its header has the stated fields", async () => {
  const file = readVector("stored-key");
  assert.equal(file.valid.length, 3);
  for (const v of file.valid) {
    const blob = fromB64Text(v.blob_b64);
    const h = V.readHeader(blob);
    assert.equal(h.name, v.name);
    assert.equal(h.createdAt, v.created_at);
    assert.deepEqual([h.m, h.t, h.p], [v.m, v.t, v.p]);
    assert.equal("SHA256:" + Buffer.from(h.fingerprint).toString("base64").replace(/=+$/, ""), v.fingerprint);
    assert.ok(blob.length <= file.bounds.blob_max_bytes);
    const opened = await V.openStoredKey(blob, v.passphrase, v.name, POLICY);
    assert.equal((await kb("openssh.js")).publicKeyLine(opened.publicBlob), v.public_key);
    await assert.rejects(() => V.openStoredKey(blob, v.passphrase + "x", v.name, POLICY), (e) => e.message === "Wrong passphrase");
  }
});

test("11.16 stored-key: each refused header fails the check that the row names", () => {
  const file = readVector("stored-key");
  assert.ok(file.refused_headers.length >= 15);
  for (const r of file.refused_headers) {
    assert.throws(() => V.readHeader(fromB64Text(r.blob_b64)), (e) => e instanceof KeyboxError && e.code === (r.check === 1 ? "invalid_blob" : "kdf_out_of_bounds"), r.name);
  }
  assert.deepEqual({ ...V.READ_BOUNDS }, { mMin: file.bounds.m_min, mMax: file.bounds.m_max, tMin: file.bounds.t_min, tMax: file.bounds.t_max, p: file.bounds.p });
});

// The server side of the seal with node:crypto, from the private key of the file.
function openSealed(file, sealed, run, keyId) {
  const priv = crypto.createPrivateKey({
    key: { kty: "OKP", crv: "X25519", d: Buffer.from(file.test_only.private_key_hex, "hex").toString("base64url"), x: Buffer.from(file.test_only.public_key_b64, "base64").toString("base64url") },
    format: "jwk",
  });
  const epk = crypto.createPublicKey({ key: { kty: "OKP", crv: "X25519", x: Buffer.from(fromB64Text(sealed.epk)).toString("base64url") }, format: "jwk" });
  const shared = crypto.diffieHellman({ privateKey: priv, publicKey: epk });
  const key = Buffer.from(crypto.hkdfSync("sha256", shared, Buffer.concat([fromB64Text(sealed.epk), Buffer.from(file.test_only.public_key_b64, "base64")]), "pupitre-seal-v1", 32));
  const aad = crypto.createHash("sha256").update(SEAL.canonicalJson(SEAL.aadObject(run, keyId))).digest();
  const ct = fromB64Text(sealed.ciphertext);
  const d = crypto.createDecipheriv("aes-256-gcm", key, fromB64Text(sealed.nonce));
  d.setAAD(aad);
  d.setAuthTag(ct.subarray(ct.length - 16));
  return Buffer.concat([d.update(ct.subarray(0, ct.length - 16)), d.final()]).toString("utf8");
}

test("11.16 seal: each valid row opens with the test-only key, and the AAD text and hash are the stated values", () => {
  const file = readVector("seal");
  assert.equal(file.test_only.name, "test-only");
  assert.ok(file.valid.length >= 3);
  for (const v of file.valid) {
    assert.equal(openSealed(file, v.sealed, v.run, v.seal_key_id), v.password, v.name);
    assert.equal(SEAL.canonicalJson(SEAL.aadObject(v.run, v.seal_key_id)), v.aad_canonical, v.name);
    assert.equal(crypto.createHash("sha256").update(v.aad_canonical).digest("hex"), v.aad_sha256_hex, v.name);
    assert.equal(v.sealed.key_id, v.seal_key_id);
  }
});

test("11.16 seal: each negative row fails to open", () => {
  const file = readVector("seal");
  assert.ok(file.negative.length >= 8);
  for (const n of file.negative) {
    assert.throws(() => openSealed(file, n.sealed, n.run, n.seal_key_id), n.name);
  }
});

test("2.9 seal: the canonical rows are what the page writer gives", () => {
  const file = readVector("seal");
  for (const c of file.canonical) assert.equal(SEAL.canonicalJson(c.value), c.text, c.name);
});

test("11.16 the vector files hold no private key of a user: only the test-only key of the seal file", async () => {
  const fs = await import("node:fs");
  const { vectorsDir } = await import("./helpers.mjs");
  for (const dir of ["argon2", "hkdf", "bcrypt", "ssh-sig", "stored-key", "seal"]) {
    const text = fs.readFileSync(`${vectorsDir}/${dir}/vectors.json`, "utf8");
    assert.ok(!/PRIVATE KEY/.test(text), dir);
    assert.ok(!/BEGIN /.test(text), dir);
    if (dir !== "seal") assert.ok(!/private_key/.test(text), dir);
  }
});
