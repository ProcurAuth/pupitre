// SPDX-License-Identifier: MIT OR Apache-2.0
// 11.9 What the page signs and refuses, 11.10 the caps, 11.16 the validator and the encoding of a signature.

import assert from "node:assert/strict";
import crypto from "node:crypto";
import test from "node:test";
import { POLICY, blobOfLine, enc, kb, makeKey, userauthData, verifySshSignature } from "./helpers.mjs";

const { parseKey, openKey } = await kb("openssh.js");
const S = await kb("ssh_sig.js");

const ALG = { ed25519: "ssh-ed25519", "ecdsa-p256": "ecdsa-sha2-nistp256", "ecdsa-p384": "ecdsa-sha2-nistp384", rsa: "rsa-sha2-512" };
const SPECS = [
  { label: "ed25519", type: "ed25519", expected: "ed25519" },
  { label: "ecdsa-p256", type: "ecdsa", bits: 256, expected: "ecdsa-p256" },
  { label: "ecdsa-p384", type: "ecdsa", bits: 384, expected: "ecdsa-p384" },
  { label: "rsa", type: "rsa", bits: 2048, expected: "rsa" },
];

async function unlocked(spec) {
  const key = makeKey({ ...spec, cipher: "none" });
  const opened = await openKey(parseKey(key.text, POLICY), null);
  return { key, opened, signer: await S.importSigningKeys(opened), blob: blobOfLine(key.publicKey) };
}

const HOSTS = ["web-01", "db-01"];
const USERS = [{ host: "web-01", user: "deploy" }, { host: "db-01", user: "admin" }];

function ledgerFor(u, over = {}, runId = "run-1") {
  const ledger = new S.SignLedger({ now: () => 0, sleep: async () => {} });
  ledger.registerRun(runId, { hosts: HOSTS, users: USERS, maxSignatures: 32, maxPerHost: 16, keyType: u.opened.pub.type, publicBlob: u.blob, ...over });
  return ledger;
}

const base = (u, over = {}) => userauthData({ algorithm: ALG[u.opened.pub.type], blob: u.blob, ...over });
const req = (u, over = {}, request = {}) => ({ n: 1, host: "web-01", data: base(u, over), ...request });

const ed = await unlocked(SPECS[0]);

test("11.9 the exact form of the data is accepted, with H of 32, 48 and 64 bytes", () => {
  const ledger = ledgerFor(ed);
  let n = 0;
  for (const len of [32, 48, 64]) {
    const verdict = ledger.check("run-1", req(ed, { sessionId: new Uint8Array(len).fill(len) }, { n: ++n }));
    assert.deepEqual(verdict, { ok: true, algorithm: "ssh-ed25519" });
  }
});

test("11.16 validator: each mutation of the form gives not_userauth", () => {
  const good = base(ed);
  const mutations = {
    "H of 16 bytes": { sessionId: new Uint8Array(16) },
    "H of 31 bytes": { sessionId: new Uint8Array(31) },
    "H of 33 bytes": { sessionId: new Uint8Array(33) },
    "H of 65 bytes": { sessionId: new Uint8Array(65) },
    "H empty": { sessionId: new Uint8Array(0) },
    "message number 51": { type: 51 },
    "message number 0": { type: 0 },
    "service ssh-userauth": { service: "ssh-userauth" },
    "service empty": { service: "" },
    "method password": { method: "password" },
    "method none": { method: "none" },
    "method hostbased": { method: "hostbased" },
    "boolean false": { flag: 0 },
    "boolean 2": { flag: 2 },
    "one extra byte": { extra: Uint8Array.of(0) },
    "extra bytes": { extra: new Uint8Array(100) },
  };
  for (const [label, over] of Object.entries(mutations)) {
    const verdict = ledgerFor(ed).check("run-1", req(ed, over));
    assert.deepEqual(verdict, { ok: false, code: "not_userauth" }, label);
  }
  // Truncation at each length, and a flipped length field.
  for (let cut = 0; cut < good.length; cut++) {
    assert.equal(ledgerFor(ed).check("run-1", { n: 1, host: "web-01", data: good.subarray(0, cut) }).code, "not_userauth", String(cut));
  }
  const bad = good.slice();
  bad[3] = 33; // the length of H becomes 33
  assert.equal(ledgerFor(ed).check("run-1", { n: 1, host: "web-01", data: bad }).code, "not_userauth");
  assert.equal(ledgerFor(ed).check("run-1", { n: 1, host: "web-01", data: new Uint8Array(S.MAX_DATA_BYTES + 1) }).code, "not_userauth");
  assert.equal(ledgerFor(ed).check("run-1", { n: 1, host: "web-01", data: "text" }).code, "not_userauth");
  // A raw challenge and a message of another protocol.
  assert.equal(ledgerFor(ed).check("run-1", { n: 1, host: "web-01", data: enc.encode("a raw challenge to sign") }).code, "not_userauth");
});

test("11.9 wrong_user: a user name that is not the SSH user of that host", () => {
  for (const user of ["root", "", "deploy\0", "Deploy", "deploy ", "admin"]) {
    assert.equal(ledgerFor(ed).check("run-1", req(ed, { user })).code, "wrong_user", JSON.stringify(user));
  }
  // The user of the other host is right for the other host.
  assert.equal(ledgerFor(ed).check("run-1", req(ed, { user: "admin" }, { host: "db-01" })).ok, true);
  // A selected host with no SSH user (a host with the connection local) has no user to sign for.
  const ledger = ledgerFor(ed, { hosts: ["web-01", "local-01"] });
  assert.equal(ledger.check("run-1", req(ed, {}, { host: "local-01" })).code, "wrong_user");
});

test("11.9 wrong_key: another public key blob, ssh-rsa, and an algorithm that does not fit the key", async () => {
  const other = await unlocked({ type: "ed25519" });
  assert.equal(ledgerFor(ed).check("run-1", req(ed, { blob: other.blob })).code, "wrong_key");
  const flipped = ed.blob.slice();
  flipped[flipped.length - 1] ^= 1;
  assert.equal(ledgerFor(ed).check("run-1", req(ed, { blob: flipped })).code, "wrong_key");
  for (const algorithm of ["ssh-rsa", "rsa-sha2-512", "ecdsa-sha2-nistp256", "ssh-ed25519-cert-v01@openssh.com", ""]) {
    assert.equal(ledgerFor(ed).check("run-1", req(ed, { algorithm })).code, "wrong_key", algorithm);
  }
  const rsa = await unlocked(SPECS[3]);
  const ledger = ledgerFor(rsa);
  assert.equal(ledger.check("run-1", req(rsa, { algorithm: "ssh-rsa" })).code, "wrong_key");
  assert.deepEqual(ledger.check("run-1", req(rsa, { algorithm: "rsa-sha2-256" })), { ok: true, algorithm: "rsa-sha2-256" });
  assert.deepEqual(ledger.check("run-1", req(rsa, { algorithm: "rsa-sha2-512", sessionId: new Uint8Array(32).fill(9) }, { n: 2 })), { ok: true, algorithm: "rsa-sha2-512" });
});

test("11.9 unknown_run and host_not_approved", () => {
  const ledger = ledgerFor(ed);
  assert.equal(ledger.check("run-2", req(ed)).code, "unknown_run");
  assert.equal(ledger.check("run-1", req(ed, {}, { host: "other-host" })).code, "host_not_approved");
  assert.equal(ledger.check("run-1", req(ed, {}, { host: undefined })).code, "host_not_approved");
  assert.equal(ledger.check("run-1", req(ed, {}, { host: "WEB-01" })).code, "host_not_approved");
  ledger.dropRun("run-1");
  assert.equal(ledger.check("run-1", req(ed)).code, "unknown_run");
  assert.equal(ledger.counts("run-1"), null);
});

test("11.9 the order of the checks: the first failed check names the refusal", () => {
  // Not a user authentication and also a wrong run: not_userauth.
  assert.equal(ledgerFor(ed).check("run-2", { n: 1, host: "x", data: new Uint8Array(3) }).code, "not_userauth");
  // Wrong user and wrong key together: wrong_user.
  const other = base(ed, { user: "root", blob: new Uint8Array(40) });
  assert.equal(ledgerFor(ed).check("run-1", { n: 1, host: "web-01", data: other }).code, "wrong_user");
  // Wrong key and a replay together: wrong_key.
  const ledger = ledgerFor(ed);
  assert.equal(ledger.check("run-1", req(ed, {}, { n: 5 })).ok, true);
  assert.equal(ledger.check("run-1", req(ed, { algorithm: "ssh-rsa" }, { n: 4 })).code, "wrong_key");
  // A replay and a reached cap together: replay.
  const full = ledgerFor(ed, { maxSignatures: 1 });
  assert.equal(full.check("run-1", req(ed)).ok, true);
  assert.equal(full.check("run-1", req(ed)).code, "replay");
  assert.equal(full.check("run-1", req(ed, { sessionId: new Uint8Array(32).fill(1) }, { n: 2 })).code, "cap_reached");
});

test("11.9 replay: n must be above the last n, and the same H is signed one time for each run", () => {
  const ledger = ledgerFor(ed);
  assert.equal(ledger.check("run-1", req(ed, {}, { n: 5 })).ok, true);
  for (const n of [5, 4, 1, 0, -1]) {
    assert.equal(ledger.check("run-1", req(ed, { sessionId: new Uint8Array(32).fill(n + 10) }, { n })).code, "replay", String(n));
  }
  // The same H with a higher n is a replay of H.
  assert.equal(ledger.check("run-1", req(ed, {}, { n: 6 })).code, "replay");
  // Another H with a higher n passes. A refused request does not move the last n.
  assert.equal(ledger.check("run-1", req(ed, { sessionId: new Uint8Array(32).fill(2) }, { n: 6 })).ok, true);
  for (const n of [1.5, "7", NaN, Infinity, undefined, null, 2 ** 53]) {
    assert.equal(ledger.check("run-1", req(ed, { sessionId: new Uint8Array(32).fill(3) }, { n })).code, "replay", String(n));
  }
  // The same H in another run is new.
  ledger.registerRun("run-2", { hosts: HOSTS, users: USERS, maxSignatures: 4, maxPerHost: 4, keyType: "ed25519", publicBlob: ed.blob });
  assert.equal(ledger.check("run-2", req(ed, {}, { n: 1 })).ok, true);
});

test("11.10 caps: the cap of the run, of a host and the hard bounds of 64", () => {
  const sid = (i) => new Uint8Array(32).fill(i + 1);
  // For each run: max_signatures.
  let ledger = ledgerFor(ed, { maxSignatures: 3, maxPerHost: 16 });
  for (let i = 0; i < 3; i++) {
    const host = i % 2 ? "db-01" : "web-01";
    const user = i % 2 ? "admin" : "deploy";
    assert.equal(ledger.check("run-1", req(ed, { sessionId: sid(i), user }, { n: i + 1, host })).ok, true);
  }
  const refusedRun = ledger.check("run-1", req(ed, { sessionId: sid(9) }, { n: 9 }));
  assert.deepEqual(refusedRun, { ok: false, code: "cap_reached" });
  assert.equal(ledger.counts("run-1").total, 3);
  // For each host: max_signatures_per_host. The other host still signs.
  ledger = ledgerFor(ed, { maxSignatures: 32, maxPerHost: 2 });
  for (let i = 0; i < 2; i++) assert.equal(ledger.check("run-1", req(ed, { sessionId: sid(i) }, { n: i + 1 })).ok, true);
  assert.equal(ledger.check("run-1", req(ed, { sessionId: sid(5) }, { n: 5 })).code, "cap_reached");
  assert.equal(ledger.check("run-1", req(ed, { sessionId: sid(6), user: "admin" }, { n: 6, host: "db-01" })).ok, true);
  assert.deepEqual(ledger.counts("run-1").perHost, { "web-01": 2, "db-01": 1 });
  // The hard bounds: 64 for each host, and 64 times the number of hosts for the run.
  ledger = ledgerFor(ed, { maxSignatures: 1000, maxPerHost: 1000 });
  assert.equal(ledger.counts("run-1").hostCap, 64);
  assert.equal(ledger.counts("run-1").runCap, 128); // 2 hosts
  ledger = ledgerFor(ed, { hosts: ["web-01"], maxSignatures: 1000, maxPerHost: 1000 });
  assert.equal(ledger.counts("run-1").runCap, 64);
  for (let i = 0; i < 64; i++) {
    assert.equal(ledger.check("run-1", req(ed, { sessionId: Uint8Array.of(i, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31) }, { n: i + 1 })).ok, true, String(i));
  }
  assert.equal(ledger.check("run-1", req(ed, { sessionId: new Uint8Array(32).fill(200) }, { n: 65 })).code, "cap_reached");
});

test("11.10 the cap for each second holds an extra request until the next second and never refuses", async () => {
  let clock = 5000;
  const sleeps = [];
  const ledger = new S.SignLedger({ now: () => clock, sleep: async (ms) => { sleeps.push(ms); clock += ms; } });
  for (let i = 0; i < 20; i++) await ledger.rateSlot();
  assert.deepEqual(sleeps, []);
  clock += 300;
  await ledger.rateSlot(); // the 21st request in the same second
  assert.deepEqual(sleeps, [700]);
  assert.equal(clock, 6000);
  for (let i = 0; i < 19; i++) await ledger.rateSlot();
  await ledger.rateSlot(); // the 41st
  assert.deepEqual(sleeps, [700, 1000]);
  clock += 5000; // a quiet period starts a new window
  for (let i = 0; i < 20; i++) await ledger.rateSlot();
  assert.deepEqual(sleeps, [700, 1000]);
  assert.equal(S.CAP_PER_SECOND, 20);
});

for (const spec of SPECS) {
  test(`11.9 the signature of ${spec.label} is an SSH signature blob that an other implementation verifies`, async () => {
    const u = await unlocked(spec);
    const algorithms = spec.expected === "rsa" ? ["rsa-sha2-512", "rsa-sha2-256"] : [ALG[spec.expected]];
    for (const algorithm of algorithms) {
      const data = base(u, { algorithm });
      const blob = await S.signData(u.signer, algorithm, data);
      assert.ok(verifySshSignature(u.blob, data, blob, crypto), algorithm);
      // The signature does not verify for other data.
      const other = data.slice();
      other[10] ^= 1;
      assert.equal(verifySshSignature(u.blob, other, blob, crypto), false);
      // The blob has two SSH strings: the algorithm name and the signature bytes.
      const text = Buffer.from(blob);
      assert.equal(text.readUInt32BE(0), algorithm.length);
      assert.equal(text.subarray(4, 4 + algorithm.length).toString(), algorithm);
    }
    // The signer refuses an algorithm that does not fit the key, and ssh-rsa.
    await assert.rejects(() => S.signData(u.signer, "ssh-rsa", enc.encode("x")));
    await assert.rejects(() => S.signData(u.signer, spec.expected === "ed25519" ? "ssh-rsa" : "ssh-ed25519", enc.encode("x")));
  });
}

test("11.9 the ECDSA signature holds two mpint values, with a leading zero byte when the high bit is set", () => {
  const raw = new Uint8Array(64);
  raw.fill(0xff, 0, 32); // r has the high bit set
  raw.set([0, 0, 1], 32); // s has leading zero bytes
  raw.fill(0, 35, 64);
  raw[63] = 5;
  const blob = Buffer.from(S.encodeSignature("ecdsa-sha2-nistp256", raw));
  const alg = blob.readUInt32BE(0);
  const inner = blob.subarray(4 + alg + 4);
  assert.equal(inner.readUInt32BE(0), 33);
  assert.equal(inner[4], 0);
  assert.equal(inner.subarray(5, 37).equals(Buffer.alloc(32, 0xff)), true);
  const sAt = 4 + 33;
  assert.equal(inner.readUInt32BE(sAt), 30); // the two zero bytes of s are removed
  assert.equal(inner[sAt + 4], 1);
  assert.equal(inner[inner.length - 1], 5);
  assert.equal(inner.length, sAt + 4 + 30);
});

test("11.4 the signing keys are not extractable", async () => {
  for (const spec of SPECS) {
    const u = await unlocked(spec);
    for (const key of Object.values(u.signer.keys)) {
      assert.equal(key.extractable, false);
      await assert.rejects(() => globalThis.crypto.subtle.exportKey("jwk", key));
    }
  }
});
