// SPDX-License-Identifier: MIT OR Apache-2.0
// 11.4 Unlock, 11.9 and 11.10 in the worker, 11.15 the module worker. The service of the worker runs without a worker here.

import assert from "node:assert/strict";
import crypto from "node:crypto";
import path from "node:path";
import test from "node:test";
import { POLICY, blobOfLine, kb, makeKey, root, userauthData, verifySshSignature } from "./helpers.mjs";

const W = await kb("key_worker.js");
const { parseKey, openKey } = await kb("openssh.js");
const { enc } = await import("./helpers.mjs");

const policy = { ...POLICY };
let counter = 0;
const send = (service, msg) => service.handle({ id: ++counter, ...msg });
const b64 = (bytes) => Buffer.from(bytes).toString("base64");

async function unlockedService(extra = {}, keySpec = { type: "ed25519" }) {
  const service = W.createKeyService({ now: () => 0, sleep: async () => {} });
  const key = makeKey(keySpec);
  const reply = await send(service, { op: "unlock", source: "file", text: key.text, passphrase: key.passphrase, policy, ...extra });
  assert.equal(reply.ok, true, JSON.stringify(reply));
  return { service, key, reply };
}

const run = (u, over = {}) => ({
  op: "register_run", handle: u.reply.handle, runId: "run-1", hosts: ["web-01"], users: [{ host: "web-01", user: "deploy" }],
  maxSignatures: 8, maxPerHost: 8, ...over,
});
const sign = (u, n, over = {}, request = {}) => send(u.service, {
  op: "sign", runId: "run-1", n, host: "web-01",
  data: b64(userauthData({ algorithm: "ssh-ed25519", blob: blobOfLine(u.key.publicKey), sessionId: new Uint8Array(32).fill(n), ...over })), ...request,
});

test("11.4 unlock: the answer has the public key, the fingerprint and an opaque handle, and no private value", async () => {
  const { reply, key } = await unlockedService();
  assert.equal(reply.type, "ed25519");
  assert.equal(reply.publicKey, key.publicKey);
  assert.equal(reply.fingerprint, key.fingerprint);
  assert.match(reply.handle, /^[0-9a-f]{32}$/);
  assert.equal(reply.hasPassphrase, true);
  assert.equal(reply.comment, "test-key");
  assert.deepEqual(Object.keys(reply).sort(), ["comment", "fingerprint", "handle", "hasPassphrase", "id", "ok", "publicKey", "type"]);
  // The reply holds no byte of the private key, in hex or in base64, and not the passphrase.
  const opened = await openKey(parseKey(key.text, POLICY), enc.encode(key.passphrase));
  const text = JSON.stringify(reply);
  for (const secret of [Buffer.from(opened.secret.seed).toString("hex"), Buffer.from(opened.secret.seed).toString("base64"), key.passphrase]) {
    assert.ok(!text.includes(secret));
  }
});

test("11.4 the public key line has the type and the key with one space and no comment", async () => {
  for (const spec of [{ type: "ed25519" }, { type: "ecdsa", bits: 256 }, { type: "rsa", bits: 2048, cipher: "none" }]) {
    const { reply, key } = await unlockedService({}, spec);
    assert.equal(reply.publicKey, key.publicKey);
    assert.equal(reply.publicKey.split(" ").length, 2);
    assert.match(reply.fingerprint, /^SHA256:[A-Za-z0-9+/]{43}$/);
  }
});

test("11.4 inspect reads the key without a passphrase and gives the refusals of 11.2 with their messages", async () => {
  const service = W.createKeyService();
  const key = makeKey({ type: "ed25519", rounds: 16 });
  const info = await send(service, { op: "inspect", text: key.text, policy });
  assert.equal(info.ok, true);
  assert.equal(info.hasPassphrase, true);
  assert.equal(info.rounds, 16);
  assert.equal(info.publicKey, key.publicKey);
  const none = makeKey({ type: "ed25519", cipher: "none" });
  const refused = await send(service, { op: "inspect", text: none.text, policy: { ...policy, requirePassphrase: true } });
  assert.deepEqual(refused, { id: refused.id, ok: false, code: "no_passphrase", message: "This key has no passphrase. Add one with: ssh-keygen -p -a 100 -f <file>" });
  const few = await send(service, { op: "inspect", text: key.text, policy: { ...policy, minKdfRounds: 64 } });
  assert.equal(few.message, "This key uses 16 rounds. Pupitre needs 64 or more. Protect it again with: ssh-keygen -p -a 100 -f <file>");
});

test("11.4 a wrong passphrase gives one message and no handle", async () => {
  const service = W.createKeyService();
  const key = makeKey({ type: "ed25519" });
  const reply = await send(service, { op: "unlock", source: "file", text: key.text, passphrase: "nope", policy });
  assert.deepEqual(reply, { id: reply.id, ok: false, code: "wrong_passphrase", message: "Wrong passphrase" });
  const none = await send(service, { op: "unlock", source: "file", text: key.text, passphrase: "", policy });
  assert.equal(none.message, "Wrong passphrase");
});

test("11.4 a key with the cipher none unlocks with no passphrase", async () => {
  const { reply } = await unlockedService({ passphrase: "" }, { type: "ed25519", cipher: "none" });
  assert.equal(reply.hasPassphrase, false);
});

test("11.5 / 11.4 unlock with store: the blob comes back, and the stored key unlocks with the same passphrase", async () => {
  const key = makeKey({ type: "ecdsa", bits: 256 });
  const service = W.createKeyService();
  const stored = await send(service, {
    op: "unlock", source: "file", text: key.text, passphrase: key.passphrase, policy, store: { name: "deploy-key", createdAt: 1790000000 },
  });
  assert.equal(stored.ok, true, JSON.stringify(stored));
  assert.ok(stored.blob instanceof Uint8Array && stored.blob.length > 100);
  const again = await send(service, { op: "unlock", source: "stored", blob: stored.blob, name: "deploy-key", passphrase: key.passphrase, policy });
  assert.equal(again.ok, true, JSON.stringify(again));
  assert.equal(again.publicKey, key.publicKey);
  assert.equal(again.fingerprint, key.fingerprint);
  assert.notEqual(again.handle, stored.handle);
  const wrong = await send(service, { op: "unlock", source: "stored", blob: stored.blob, name: "deploy-key", passphrase: "nope", policy });
  assert.equal(wrong.message, "Wrong passphrase");
  const named = await send(service, { op: "unlock", source: "stored", blob: stored.blob, name: "other", passphrase: key.passphrase, policy });
  assert.equal(named.code, "name_mismatch");
  // A key without a passphrase cannot be stored.
  const none = makeKey({ type: "ed25519", cipher: "none" });
  const refused = await send(service, { op: "unlock", source: "file", text: none.text, passphrase: "", policy, store: { name: "n", createdAt: 1 } });
  assert.equal(refused.code, "no_passphrase_to_store");
});

test("11.9 the worker signs a valid request, and the signature verifies with the public key", async () => {
  const u = await unlockedService();
  assert.deepEqual(await send(u.service, run(u)), { id: counter, ok: true });
  const reply = await sign(u, 1);
  assert.equal(reply.ok, true, JSON.stringify(reply));
  assert.ok(reply.signature && !reply.refused);
  const data = userauthData({ algorithm: "ssh-ed25519", blob: blobOfLine(u.key.publicKey), sessionId: new Uint8Array(32).fill(1) });
  assert.ok(verifySshSignature(blobOfLine(u.key.publicKey), data, Buffer.from(reply.signature, "base64"), crypto));
});

test("11.9 the worker refuses with the code of the check and the loop goes on", async () => {
  const u = await unlockedService();
  await send(u.service, run(u));
  assert.equal((await sign(u, 1, { user: "root" })).refused, "wrong_user");
  assert.equal((await sign(u, 2, {}, { host: "db-01" })).refused, "host_not_approved");
  assert.equal((await sign(u, 3, { algorithm: "ssh-rsa" })).refused, "wrong_key");
  assert.equal((await sign(u, 4, { type: 51 })).refused, "not_userauth");
  assert.equal((await sign(u, 5, {}, { data: "not base64 !!" })).refused, "not_userauth");
  assert.equal((await sign(u, 6, {}, { runId: "run-9" })).refused, "unknown_run");
  assert.ok((await sign(u, 7)).signature);
  assert.equal((await sign(u, 7, { sessionId: new Uint8Array(32).fill(99) })).refused, "replay");
});

test("11.10 the caps live in the worker: the run cap gives cap_reached to each request, and counts show the state", async () => {
  const u = await unlockedService();
  await send(u.service, run(u, { maxSignatures: 2 }));
  assert.ok((await sign(u, 1)).signature);
  assert.ok((await sign(u, 2)).signature);
  assert.equal((await sign(u, 3)).refused, "cap_reached");
  assert.equal((await sign(u, 4)).refused, "cap_reached");
  const counts = await send(u.service, { op: "counts", runId: "run-1" });
  assert.deepEqual({ total: counts.total, runCap: counts.runCap, perHost: counts.perHost, lastN: counts.lastN }, { total: 2, runCap: 2, perHost: { "web-01": 2 }, lastN: 2 });
  assert.equal((await send(u.service, { op: "counts", runId: "none" })).code, "unknown_run");
});

test("11.10 the signatures go out in the order of the messages, with a wait for the cap of each second", async () => {
  let clock = 0;
  const sleeps = [];
  const service = W.createKeyService({ now: () => clock, sleep: async (ms) => { sleeps.push(ms); clock += ms; } });
  const key = makeKey({ type: "ed25519" });
  const reply = await send(service, { op: "unlock", source: "file", text: key.text, passphrase: key.passphrase, policy });
  const u = { service, key, reply };
  await send(service, run(u, { maxSignatures: 64, maxPerHost: 64 }));
  const results = await Promise.all(Array.from({ length: 25 }, (_, i) => sign(u, i + 1)));
  assert.equal(results.every((r) => r.signature), true);
  assert.deepEqual(sleeps, [1000]); // the 21st request waits until the next second
});

test("11.4 drop forgets the key and its runs; an unknown handle and an unknown operation are errors", async () => {
  const u = await unlockedService();
  await send(u.service, run(u));
  assert.ok((await sign(u, 1)).signature);
  await send(u.service, { op: "drop", handle: u.reply.handle });
  assert.equal((await sign(u, 2)).refused, "unknown_run");
  assert.equal((await send(u.service, run(u))).code, "unknown_handle");
  assert.equal((await send(u.service, { op: "nope" })).code, "invalid_message");
  assert.equal((await send(u.service, { op: "constructor" })).code, "invalid_message");
  assert.equal((await u.service.handle(null)).code, "invalid_message");
  const u2 = await unlockedService();
  await send(u2.service, run(u2));
  await send(u2.service, { op: "drop_run", runId: "run-1" });
  assert.equal((await sign(u2, 1)).refused, "unknown_run");
});

test("11.4 the policy of the session is checked: a bad value stops the operation", async () => {
  const service = W.createKeyService();
  const key = makeKey({ type: "ed25519" });
  const bad = [
    null, {}, { ...policy, keyTypes: [] }, { ...policy, keyTypes: ["dsa"] }, { ...policy, keyTypes: ["ed25519", "ed25519"] },
    { ...policy, requirePassphrase: "yes" }, { ...policy, minKdfRounds: 15 }, { ...policy, minKdfRounds: 1025 }, { ...policy, minKdfRounds: 16.5 },
    { ...policy, rsaMinBits: 1024 }, { ...policy, rsaMinBits: undefined },
  ];
  for (const p of bad) {
    const reply = await send(service, { op: "inspect", text: key.text, policy: p });
    assert.equal(reply.code, "invalid_policy", JSON.stringify(p));
  }
  assert.equal((await send(service, { op: "inspect", text: key.text, policy: { ...policy, keyTypes: ["ed25519"], rsaMinBits: undefined } })).ok, true);
});

test("11.4 no global variable of the context holds the key: a scan of the global scope finds no CryptoKey", async () => {
  const u = await unlockedService();
  await send(u.service, run(u));
  await sign(u, 1);
  const seen = new Set();
  const found = [];
  const scan = (value, where, depth) => {
    if (value === null || (typeof value !== "object" && typeof value !== "function") || seen.has(value) || depth > 4) return;
    seen.add(value);
    if (value instanceof CryptoKey) found.push(where);
    // Read data properties only: a getter of a built-in object can start work or throw.
    for (const name of Reflect.ownKeys(value)) {
      const d = Object.getOwnPropertyDescriptor(value, name);
      if (d && "value" in d) scan(d.value, where + "." + String(name), depth + 1);
    }
  };
  scan(globalThis, "globalThis", 0);
  assert.deepEqual(found, []);
  // The module adds no property to the global scope.
  assert.equal("onmessage" in globalThis, false);
});

test("11.15 the file installs its message handler in a worker scope only, and answers each message", async () => {
  class FakeScope {}
  const scope = new FakeScope();
  const posted = [];
  scope.postMessage = (m) => posted.push(m);
  globalThis.WorkerGlobalScope = FakeScope;
  globalThis.self = scope;
  try {
    await import(path.join(root, "web/js/lib/keybox/key_worker.js") + "?worker-scope");
    assert.equal(typeof scope.onmessage, "function");
    const key = makeKey({ type: "ed25519" });
    await scope.onmessage({ data: { id: 1, op: "unlock", source: "file", text: key.text, passphrase: key.passphrase, policy } });
    await scope.onmessage({ data: { id: 2, op: "unknown" } });
    assert.equal(posted.length, 2);
    assert.equal(posted[0].id, 1);
    assert.equal(posted[0].ok, true);
    assert.equal(posted[1].code, "invalid_message");
  } finally {
    delete globalThis.WorkerGlobalScope;
    delete globalThis.self;
  }
});

test("11.4 an unexpected error is an answer with a fixed text and no detail", async () => {
  const service = W.createKeyService();
  const reply = await send(service, { op: "unlock", source: "file", text: 12, passphrase: "x", policy });
  assert.equal(reply.ok, false);
  assert.ok(["key_too_large", "internal"].includes(reply.code));
  const bad = await send(service, { op: "unlock", source: "file", text: "x", policy });
  assert.equal(bad.code, "invalid_message");
});
