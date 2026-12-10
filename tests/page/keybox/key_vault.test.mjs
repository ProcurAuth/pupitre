// SPDX-License-Identifier: MIT OR Apache-2.0
// 11.5 The stored-key format, 11.16 the round trip, the wrong passphrase, a change of each byte, a weak derivation, a swap.

import assert from "node:assert/strict";
import crypto from "node:crypto";
import test from "node:test";
import { POLICY, enc, kb, makeKey, vendor } from "./helpers.mjs";

const { parseKey, openKey } = await kb("openssh.js");
const V = await kb("key_vault.js");
const { KeyboxError, concat, utf8, u64 } = await kb("wire.js");
const { argon2id } = await vendor("argon2id.js");

// The tests use the smallest parameters that read accepts, except where a test says so.
const FAST = { m: 19456, t: 2, p: 1 };
const seq = (n, start = 0) => Uint8Array.from({ length: n }, (_, i) => (start + i) & 255);

async function stored(spec = { type: "ed25519" }, extra = {}) {
  const key = makeKey({ ...spec, passphrase: "correct horse" });
  const opened = await openKey(parseKey(key.text, POLICY), enc.encode(key.passphrase));
  const made = await V.makeStoredKey(opened, { name: "deploy-key", passphrase: "stored passphrase", createdAt: 1790000000, params: FAST, ...extra });
  return { key, made, opened };
}

async function reject(promise, code) {
  try {
    await promise;
  } catch (err) {
    assert.ok(err instanceof KeyboxError, String(err));
    if (code) assert.equal(err.code, code, err.message);
    return err;
  }
  assert.fail("The stored key was opened.");
}

const open = (blob, pass = "stored passphrase", name = "deploy-key") => V.openStoredKey(blob, pass, name, POLICY);

test("11.5 round trip for each key type: the stored key gives back the public key, the comment and a key that signs", async () => {
  for (const spec of [{ type: "ed25519" }, { type: "ecdsa", bits: 256 }, { type: "ecdsa", bits: 384 }, { type: "rsa", bits: 2048 }]) {
    const { key, made } = await stored(spec);
    assert.equal(made.publicKey, key.publicKey);
    assert.equal(made.fingerprint, key.fingerprint);
    const opened = await open(made.blob);
    assert.equal(opened.comment, key.comment);
    assert.equal(opened.pub.type, made.type);
    const { importSigningKeys, signData } = await kb("ssh_sig.js");
    const signer = await importSigningKeys(opened);
    const algorithm = { ed25519: "ssh-ed25519", "ecdsa-p256": "ecdsa-sha2-nistp256", "ecdsa-p384": "ecdsa-sha2-nistp384", rsa: "rsa-sha2-512" }[opened.pub.type];
    assert.ok((await signData(signer, algorithm, utf8("data"))).length > 40);
  }
});

test("11.5 the blob layout: the header is the AAD and a second implementation opens the record", async () => {
  const { made } = await stored();
  const blob = made.blob;
  assert.deepEqual([...blob.subarray(0, 4)], [...utf8("PUPK")]);
  assert.equal(blob[4], 1); // version
  assert.equal(blob[5], 1); // kdf: Argon2id
  assert.equal(new DataView(blob.buffer, blob.byteOffset).getUint32(6), 19456); // m, big-endian
  assert.equal(blob[10], 2); // t
  assert.equal(blob[11], 1); // p
  const salt = blob.subarray(12, 28);
  assert.equal(blob[28], 1); // aead: AES-256-GCM
  assert.equal(blob[29], "deploy-key".length);
  assert.equal(new TextDecoder().decode(blob.subarray(30, 40)), "deploy-key");
  const fp = blob.subarray(40, 72);
  assert.equal("SHA256:" + Buffer.from(fp).toString("base64").replace(/=+$/, ""), made.fingerprint);
  assert.deepEqual([...blob.subarray(72, 80)], [...u64(1790000000)]);
  const header = blob.subarray(0, 80);
  const nonce = blob.subarray(80, 92);
  const body = blob.subarray(92);
  // Derivation of 11.5 with node:crypto and the vendored Argon2id.
  const kek = argon2id(utf8("stored passphrase"), salt, { m: 19456, t: 2, p: 1, dkLen: 32 });
  const dek = Buffer.from(crypto.hkdfSync("sha256", kek, crypto.createHash("sha256").update(header).digest(), "pupitre-key-v1", 32));
  const d = crypto.createDecipheriv("aes-256-gcm", dek, nonce);
  d.setAAD(header);
  d.setAuthTag(body.subarray(body.length - 16));
  const record = Buffer.concat([d.update(body.subarray(0, body.length - 16)), d.final()]);
  assert.equal(record[0], 1); // type: Ed25519
  const containerLength = record.readUInt32BE(1);
  const container = record.subarray(5, 5 + containerLength);
  assert.equal(container.subarray(0, 15).toString("latin1"), "openssh-key-v1\0");
  assert.equal(container.subarray(19, 23).toString(), "none");
  const commentAt = 5 + containerLength;
  assert.equal(record.subarray(commentAt + 4).toString(), "test-key");
  assert.equal(record.length, commentAt + 4 + 8);
});

test("11.5 the creation parameters are m = 65536, t = 3 and p = 1", async () => {
  assert.deepEqual({ ...V.CREATE_PARAMS }, { m: 65536, t: 3, p: 1 });
  const key = makeKey({ type: "ed25519" });
  const opened = await openKey(parseKey(key.text, POLICY), enc.encode(key.passphrase));
  const made = await V.makeStoredKey(opened, { name: "deploy-key", passphrase: "stored passphrase", createdAt: 1 });
  const h = V.readHeader(made.blob);
  assert.deepEqual([h.m, h.t, h.p], [65536, 3, 1]);
  assert.equal((await open(made.blob)).comment, "test-key");
});

test("11.5 the passphrase is NFC normalised before Argon2id", async () => {
  const { made } = await stored({ type: "ed25519" }, { passphrase: "café" });
  assert.equal((await open(made.blob, "café")).comment, "test-key");
  await reject(open(made.blob, "cafe"), "wrong_passphrase");
});

test("11.16 stored key: a wrong passphrase shows the one message Wrong passphrase", async () => {
  const { made } = await stored();
  for (const pass of ["wrong", "", "stored passphrase "]) {
    const err = await reject(open(made.blob, pass), "wrong_passphrase");
    assert.equal(err.message, "Wrong passphrase");
  }
});

test("11.16 stored key: a change of each byte of the header and of the body fails", async () => {
  const { made } = await stored();
  const blob = made.blob;
  const own = new Set(["invalid_blob", "kdf_out_of_bounds", "name_mismatch", "wrong_passphrase"]);
  let counts = { own: 0, wrong: 0 };
  for (let i = 0; i < blob.length; i++) {
    const t = blob.slice();
    t[i] ^= 0x01;
    const err = await reject(open(t));
    assert.ok(own.has(err.code), `byte ${i}: ${err.code}`);
    if (err.code === "wrong_passphrase") counts.wrong++; else counts.own++;
  }
  assert.ok(counts.own > 0 && counts.wrong > 0);
  // A shorter and a longer blob fail too.
  await reject(open(blob.slice(0, blob.length - 1)), "wrong_passphrase");
  await reject(open(concat(blob, Uint8Array.of(0))), "wrong_passphrase");
});

test("11.5 checks 1 and 2: a blob above 8 KiB, a bad magic, version, kdf or aead, and a weak derivation are refused with their own error", async () => {
  const { made } = await stored();
  const set = (offset, bytes) => { const t = made.blob.slice(); t.set(bytes, offset); return t; };
  const be32 = (n) => Uint8Array.of(n >>> 24, (n >>> 16) & 255, (n >>> 8) & 255, n & 255);
  await reject(open(concat(made.blob, new Uint8Array(8192))), "invalid_blob");
  await reject(open(set(0, utf8("PUPX"))), "invalid_blob");
  await reject(open(set(4, [2])), "invalid_blob");
  await reject(open(set(5, [2])), "invalid_blob");
  await reject(open(set(28, [2])), "invalid_blob");
  await reject(open(made.blob.slice(0, 40)), "invalid_blob");
  await reject(open(new Uint8Array(0)), "invalid_blob");
  // The bounds: m from 19456 to 262144, t from 2 to 10, p = 1.
  for (const [offset, value, ok] of [
    [6, be32(19455), false], [6, be32(262145), false], [6, be32(8), false], [6, be32(0xffffffff), false],
    [10, [1], false], [10, [11], false], [10, [255], false], [11, [2], false], [11, [0], false], [11, [4], false],
  ]) {
    const err = await reject(open(set(offset, value)), "kdf_out_of_bounds");
    assert.match(err.message, /outside the bounds/);
    assert.equal(ok, false);
  }
  // The edges are inside the bounds: they reach the tag check, and the tag fails because the key changed.
  await reject(open(set(10, [10])), "wrong_passphrase");
});

test("11.5 check 3: a name that is not the asked name is refused with its own error, before any derivation", async () => {
  const { made } = await stored();
  const started = Date.now();
  const err = await reject(open(made.blob, "stored passphrase", "other-key"), "name_mismatch");
  assert.ok(Date.now() - started < 50, "no Argon2id ran");
  assert.match(err.message, /another name/);
});

test("11.16 stored key: a swap of two blobs fails", async () => {
  const a = await stored({ type: "ed25519" }, { name: "key-a" });
  const b = await stored({ type: "ecdsa", bits: 256 }, { name: "key-b" });
  // Open the blob of B under the name of A: check 3.
  await reject(V.openStoredKey(b.made.blob, "stored passphrase", "key-a", POLICY), "name_mismatch");
  // The body of B under the header of A, and the other way round: the tag fails (the header is the AAD).
  const hA = V.readHeader(a.made.blob);
  const hB = V.readHeader(b.made.blob);
  const mixed1 = concat(a.made.blob.subarray(0, hA.bodyAt), b.made.blob.subarray(hB.bodyAt));
  const mixed2 = concat(b.made.blob.subarray(0, hB.bodyAt), a.made.blob.subarray(hA.bodyAt));
  await reject(V.openStoredKey(mixed1, "stored passphrase", "key-a", POLICY), "wrong_passphrase");
  await reject(V.openStoredKey(mixed2, "stored passphrase", "key-b", POLICY), "wrong_passphrase");
});

// A second writer of the format, with node:crypto, to make blobs that the page code never makes: checks 5 and 6.
function writeBlob({ name = "deploy-key", pass = "stored passphrase", fingerprint, record, createdAt = 5 }) {
  const salt = seq(16, 100);
  const header = Buffer.concat([
    Buffer.from("PUPK"), Buffer.from([1, 1]), Buffer.from([0, 0, 0x4c, 0]), Buffer.from([2, 1]), Buffer.from(salt), Buffer.from([1, name.length]),
    Buffer.from(name), Buffer.from(fingerprint), Buffer.from(u64(createdAt)),
  ]);
  const kek = argon2id(utf8(pass), salt, { m: 19456, t: 2, p: 1, dkLen: 32 });
  const dek = Buffer.from(crypto.hkdfSync("sha256", kek, crypto.createHash("sha256").update(header).digest(), "pupitre-key-v1", 32));
  const nonce = Buffer.from(seq(12, 200));
  const c = crypto.createCipheriv("aes-256-gcm", dek, nonce);
  c.setAAD(header);
  const ct = Buffer.concat([c.update(record), c.final(), c.getAuthTag()]);
  return new Uint8Array(Buffer.concat([header, nonce, ct]));
}

test("11.5 checks 5 and 6: a record that parses badly, a container with a cipher, or a wrong fingerprint gives Wrong passphrase", async () => {
  const { made, key } = await stored();
  // Take the record of a good blob by the second implementation, then write variants.
  const { containerOf } = await import("./container_tools.mjs");
  const none = containerOf(makeKey({ type: "ed25519", cipher: "none" }).text);
  const { bytesOf } = await import("./container_tools.mjs");
  const goodContainer = bytesOf(none);
  const goodRecord = Buffer.concat([Buffer.from([1]), lenPrefixed(goodContainer), lenPrefixed(Buffer.from("c"))]);
  const sha = (b) => crypto.createHash("sha256").update(b).digest();
  const goodFp = sha(none.publicBlob);
  // Control: the second writer makes a blob that the page opens.
  assert.equal((await open(writeBlob({ fingerprint: goodFp, record: goodRecord }))).comment, "c");
  // Check 6: the fingerprint of the header is not the hash of the public key.
  const wrongFp = Buffer.from(goodFp);
  wrongFp[0] ^= 1;
  await reject(open(writeBlob({ fingerprint: wrongFp, record: goodRecord })), "wrong_passphrase");
  // Check 5: the container has a cipher (the key as it came from ssh-keygen), the record has extra bytes, the type byte differs.
  const encrypted = bytesOf(containerOf(key.text));
  await reject(open(writeBlob({ fingerprint: sha(containerOf(key.text).publicBlob), record: Buffer.concat([Buffer.from([1]), lenPrefixed(encrypted), lenPrefixed(Buffer.from("c"))]) })), "wrong_passphrase");
  await reject(open(writeBlob({ fingerprint: goodFp, record: Buffer.concat([goodRecord, Buffer.from([0])]) })), "wrong_passphrase");
  await reject(open(writeBlob({ fingerprint: goodFp, record: Buffer.concat([Buffer.from([2]), goodRecord.subarray(1)]) })), "wrong_passphrase");
  await reject(open(writeBlob({ fingerprint: goodFp, record: Buffer.from([1, 0, 0]) })), "wrong_passphrase");
  assert.ok(made.blob.length > 0);
});

function lenPrefixed(b) {
  const n = Buffer.alloc(4);
  n.writeUInt32BE(b.length);
  return Buffer.concat([n, Buffer.from(b)]);
}

test("11.5 a stored key of a type that runner.key_types does not list is refused after the tag check, with the type error", async () => {
  const { made } = await stored({ type: "ed25519" });
  const err = await reject(V.openStoredKey(made.blob, "stored passphrase", "deploy-key", { ...POLICY, keyTypes: ["rsa"] }), "type_not_allowed");
  assert.match(err.message, /ed25519/);
});

test("11.5 make: the name, the passphrase, the time and the parameters are checked", async () => {
  const key = makeKey({ type: "ed25519" });
  const opened = await openKey(parseKey(key.text, POLICY), enc.encode(key.passphrase));
  const ok = { name: "deploy-key", passphrase: "stored passphrase", createdAt: 1, params: FAST };
  for (const name of ["", ".hidden", "-x", "a b", "x".repeat(65), "café", "a/b"]) {
    await reject(V.makeStoredKey(opened, { ...ok, name }), "invalid_name");
  }
  await V.makeStoredKey(opened, { ...ok, name: "x".repeat(64) });
  await reject(V.makeStoredKey(opened, { ...ok, passphrase: "" }), "invalid_passphrase");
  await reject(V.makeStoredKey(opened, { ...ok, createdAt: -1 }), "invalid_time");
  await reject(V.makeStoredKey(opened, { ...ok, createdAt: 1.5 }), "invalid_time");
  await reject(V.makeStoredKey(opened, { ...ok, params: { m: 1024, t: 3, p: 1 } }), "kdf_out_of_bounds");
});

test("11.5 a stored RSA key of 4096 bits fits in 8 KiB", async () => {
  const { made } = await stored({ type: "rsa", bits: 4096 });
  assert.ok(made.blob.length <= 8192, String(made.blob.length));
  assert.equal((await open(made.blob)).pub.bits, 4096);
});

test("11.5 the header: name, fingerprint and created_at are read for the list and the server checks", async () => {
  const { made } = await stored({ type: "ed25519" }, { createdAt: 1790000123 });
  const h = V.readHeader(made.blob);
  assert.equal(h.name, "deploy-key");
  assert.equal(h.createdAt, 1790000123);
  assert.equal(h.version, 1);
  assert.equal("SHA256:" + Buffer.from(h.fingerprint).toString("base64").replace(/=+$/, ""), made.fingerprint);
  assert.equal(V.validKeyName("deploy-key"), true);
  assert.equal(V.validKeyName("a".repeat(65)), false);
});
