// SPDX-License-Identifier: MIT OR Apache-2.0
// Write the vector files of tests/vectors/{ssh-sig,stored-key,seal}/. The Rust side reads the same files.
// Use: node tests/page/keybox/gen_vectors.mjs
// The keys are made for the test only, with ssh-keygen, and they are not kept. The files hold public keys, data and signatures, blobs
// that a passphrase protects, and one X25519 key pair that the seal vectors name `test-only`. The test vectors.test.mjs checks the files.

import crypto from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import { POLICY, b64, blobOfLine, enc, hex, kb, makeKey, userauthData, vectorsDir, verifySshSignature } from "./helpers.mjs";

const { parseKey, openKey } = await kb("openssh.js");
const S = await kb("ssh_sig.js");
const V = await kb("key_vault.js");
const SEAL = await kb("seal.js");

function write(dir, value) {
  fs.mkdirSync(path.join(vectorsDir, dir), { recursive: true });
  fs.writeFileSync(path.join(vectorsDir, dir, "vectors.json"), JSON.stringify(value, null, 2) + "\n");
}

async function unlock(spec) {
  const key = makeKey({ ...spec, cipher: "none" });
  const opened = await openKey(parseKey(key.text, POLICY), null);
  return { key, opened, signer: await S.importSigningKeys(opened), blob: blobOfLine(key.publicKey) };
}

// --- ssh-sig ---------------------------------------------------------------------------------------------------------------

const RUN = { hosts: ["web-01", "db-01"], users: [{ host: "web-01", user: "deploy" }, { host: "db-01", user: "admin" }] };
const sigValid = [];
const sigRefused = [];
const keys = [
  { name: "ed25519", spec: { type: "ed25519" }, algorithms: ["ssh-ed25519"] },
  { name: "ecdsa-p256", spec: { type: "ecdsa", bits: 256 }, algorithms: ["ecdsa-sha2-nistp256"] },
  { name: "ecdsa-p384", spec: { type: "ecdsa", bits: 384 }, algorithms: ["ecdsa-sha2-nistp384"] },
  { name: "rsa-2048", spec: { type: "rsa", bits: 2048 }, algorithms: ["rsa-sha2-256", "rsa-sha2-512"] },
];
for (const k of keys) {
  const u = await unlock(k.spec);
  let i = 0;
  for (const algorithm of k.algorithms) {
    i++;
    const data = userauthData({ algorithm, blob: u.blob, sessionId: new Uint8Array(32).fill(0x40 + i), user: "deploy" });
    const signature = await S.signData(u.signer, algorithm, data);
    if (!verifySshSignature(u.blob, data, signature, crypto)) throw new Error("A second implementation does not verify " + k.name);
    sigValid.push({
      name: `${k.name} ${algorithm}`, key_type: u.opened.pub.type, public_key: u.key.publicKey, algorithm,
      data_b64: b64(data), signature_b64: b64(signature),
    });
  }
  if (k.name === "ed25519") {
    const alg = "ssh-ed25519";
    const base = { algorithm: alg, blob: u.blob };
    const other = await unlock({ type: "ed25519" });
    const cases = [
      ["not_userauth: H of 16 bytes", { ...base, sessionId: new Uint8Array(16) }, "web-01", "not_userauth"],
      ["not_userauth: message number 51", { ...base, type: 51 }, "web-01", "not_userauth"],
      ["not_userauth: service ssh-userauth", { ...base, service: "ssh-userauth" }, "web-01", "not_userauth"],
      ["not_userauth: method password", { ...base, method: "password" }, "web-01", "not_userauth"],
      ["not_userauth: boolean false", { ...base, flag: 0 }, "web-01", "not_userauth"],
      ["not_userauth: one extra byte", { ...base, extra: Uint8Array.of(0) }, "web-01", "not_userauth"],
      ["wrong_user: root", { ...base, user: "root" }, "web-01", "wrong_user"],
      ["wrong_user: the user of the other host", { ...base, user: "admin" }, "web-01", "wrong_user"],
      ["wrong_key: another public key", { ...base, user: "deploy", blob: other.blob }, "web-01", "wrong_key"],
      ["wrong_key: ssh-rsa", { ...base, user: "deploy", algorithm: "ssh-rsa" }, "web-01", "wrong_key"],
      ["host_not_approved: a host that is not selected", { ...base, user: "deploy" }, "other-01", "host_not_approved"],
    ];
    for (const [name, over, host, code] of cases) {
      sigRefused.push({ name, host, n: 1, data_b64: b64(userauthData({ user: "deploy", ...over })), expected: code });
    }
    sigRefused.context = { run_key_public_key: u.key.publicKey, run_key_type: "ed25519" };
  }
}
write("ssh-sig", {
  note: "SSH signature vectors (11.9). Each valid row has the public key, the data and the SSH signature blob, so the Rust signer verifies them with ring (4.23). The keys were made for this file only and are not kept. Each refused row is checked against the run in `run` with the key `run_key_public_key`: the page refuses it with the code in `expected` (11.9).",
  run: { ...RUN, run_key_public_key: sigRefused.context.run_key_public_key, run_key_type: "ed25519" },
  valid: sigValid,
  refused: [...sigRefused],
});

// --- stored-key --------------------------------------------------------------------------------------------------------------

const PASSPHRASE = "test-only passphrase";
const storedValid = [];
let storedHeaderBase;
for (const [name, spec] of [["ed25519", { type: "ed25519" }], ["ecdsa-p256", { type: "ecdsa", bits: 256 }], ["rsa-2048", { type: "rsa", bits: 2048 }]]) {
  const key = makeKey({ ...spec, passphrase: "key file passphrase" });
  const opened = await openKey(parseKey(key.text, POLICY), enc.encode(key.passphrase));
  const created = 1790000000;
  const made = await V.makeStoredKey(opened, { name: `test-${name}`, passphrase: PASSPHRASE, createdAt: created });
  const h = V.readHeader(made.blob);
  storedValid.push({
    name: `test-${name}`, type: made.type, public_key: made.publicKey, fingerprint: made.fingerprint, created_at: created,
    m: h.m, t: h.t, p: h.p, passphrase: PASSPHRASE, blob_b64: b64(made.blob),
  });
  if (name === "ed25519") storedHeaderBase = made.blob;
}
const mutate = (offset, bytes) => { const t = storedHeaderBase.slice(); t.set(bytes, offset); return t; };
const be32 = (n) => Uint8Array.of(n >>> 24, (n >>> 16) & 255, (n >>> 8) & 255, n & 255);
const hdr = V.readHeader(storedHeaderBase);
const refusedHeaders = [
  ["magic", mutate(0, enc.encode("PUPX")), 1],
  ["version 2", mutate(4, [2]), 1],
  ["kdf 2", mutate(5, [2]), 1],
  ["aead 2", mutate(28, [2]), 1],
  ["truncated in the header", storedHeaderBase.slice(0, 40), 1],
  ["no nonce and no tag", storedHeaderBase.slice(0, hdr.bodyAt), 1],
  ["empty", new Uint8Array(0), 1],
  ["larger than 8 KiB", new Uint8Array(8193).fill(1), 1],
  ["m 19455 (weak derivation)", mutate(6, be32(19455)), 2],
  ["m 262145", mutate(6, be32(262145)), 2],
  ["m 8", mutate(6, be32(8)), 2],
  ["t 1", mutate(10, [1]), 2],
  ["t 11", mutate(10, [11]), 2],
  ["p 2", mutate(11, [2]), 2],
  ["p 0", mutate(11, [0]), 2],
].map(([name, blob, check]) => ({ name, check, blob_b64: b64(blob) }));
write("stored-key", {
  note: "Stored-key vectors (11.5). The keys were made for this file only: `test-only`. Each valid row opens with its passphrase and gives the public key. The server reads only the header (5.25): the fields of a valid row are the values that the header must give. Each refused row fails the check `check` of 11.5 (1: size, magic, version, kdf or aead; 2: the bounds of m, t and p).",
  bounds: { m_min: 19456, m_max: 262144, t_min: 2, t_max: 10, p: 1, blob_max_bytes: 8192, name_rule: "^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$" },
  valid: storedValid,
  refused_headers: refusedHeaders,
});

// --- seal --------------------------------------------------------------------------------------------------------------------

const pair = crypto.generateKeyPairSync("x25519");
const jwk = pair.privateKey.export({ format: "jwk" });
const sealPublic = Buffer.from(jwk.x, "base64url");
const testOnly = {
  name: "test-only",
  private_key_hex: Buffer.from(jwk.d, "base64url").toString("hex"),
  public_key_b64: sealPublic.toString("base64"),
  key_id: "dGVzdC1vbmx5LXNlYWwta2V5",
};
const sealKey = { key_id: testOnly.key_id, public_key: testOnly.public_key_b64 };
const sealRuns = [
  ["ssh run, apply", "vault password", {
    channel_hash: "ab".repeat(32), hosts: ["web-01", "db-01"], inventory: "production",
    key: { type: "ed25519", public_key: "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIAABAgMEBQYHCAkKCwwNDg8QERITFBUWFxgZGhscHR4f", place: "page" },
    mode: "apply", playbook: "site.yml", vars: [{ name: "app_port", value: 8080 }, { name: "app_name", value: "demo" }],
  }],
  ["local run, check, no key and no channel", "pässwörd ✓ 12345", {
    hosts: ["web-01"], inventory: "staging", mode: "check", playbook: "roles/site/play.yml", vars: [],
  }],
  ["key of this browser, eight bytes", "12345678", {
    channel_hash: "01".repeat(32), hosts: ["web-01"], inventory: "production",
    key: { type: "ecdsa-p256", public_key: "ecdsa-sha2-nistp256 AAAAE2VjZHNhLXNoYTItbmlzdHAyNTYAAAAIbmlzdHAyNTY=", place: "this browser" },
    mode: "check", playbook: "site.yml", vars: [{ name: "flag", value: true }, { name: "items", value: [1, 2, { b: "x", a: "y" }] }],
  }],
];
const sealVectors = [];
for (const [name, password, run] of sealRuns) {
  const sealed = await SEAL.sealSecret(password, sealKey, run);
  const aadText = SEAL.canonicalJson(SEAL.aadObject(run, sealKey.key_id));
  sealVectors.push({
    name, password, run, seal_key_id: sealKey.key_id, sealed, aad_canonical: aadText,
    aad_sha256_hex: crypto.createHash("sha256").update(aadText).digest("hex"),
  });
}
const base = sealVectors[0];
const negative = [
  ["another inventory", { ...base.run, inventory: "staging" }, base.seal_key_id],
  ["another mode", { ...base.run, mode: "check" }, base.seal_key_id],
  ["another host order", { ...base.run, hosts: ["db-01", "web-01"] }, base.seal_key_id],
  ["another variable value", { ...base.run, vars: [{ name: "app_port", value: 8081 }, base.run.vars[1]] }, base.seal_key_id],
  ["another place of the key", { ...base.run, key: { ...base.run.key, place: "server" } }, base.seal_key_id],
  ["another channel hash", { ...base.run, channel_hash: "cd".repeat(32) }, base.seal_key_id],
  ["the key member is missing", Object.fromEntries(Object.entries(base.run).filter(([k]) => k !== "key")), base.seal_key_id],
  ["another seal key id", base.run, "b3RoZXItc2VhbC1rZXk="],
].map(([name, run, keyId]) => ({ name, run, seal_key_id: keyId, sealed: base.sealed, expect: "authentication failure" }));
const canonical = [
  { name: "the example of 2.9", value: { mode: "check", vars: [{ name: "app_port", value: 8080 }, { name: "app_name", value: "demo" }] } },
  { name: "empty object and empty array", value: { a: {}, b: [] } },
  { name: "order of names by bytes", value: { b: 1, B: 2, a: 3, "é": 4, z: 5 } },
  { name: "escapes of a string", value: 'a"b\\c\b\f\n\r\t\u0001\u001f/\u007fé ' },
  { name: "integers", value: [0, -1, 9007199254740991, -9007199254740991] },
  { name: "booleans and nesting", value: { x: [true, false, [1, [2]]], y: { z: { w: "v" } } } },
].map((c) => ({ ...c, text: SEAL.canonicalJson(c.value) }));
write("seal", {
  note: "Seal vectors (11.11, 2.9). `test_only` is an X25519 key pair made for this file: its private key opens each sealed row. The seal key id is the base64 text `key_id`. For each valid row, the server derives key = HKDF-SHA256(X25519(test_only private key, epk), salt = epk || test_only public key, info = \"pupitre-seal-v1\"), and opens the AES-256-GCM ciphertext (the tag is the last 16 bytes) with the nonce and the AAD = SHA-256 of `aad_canonical` (the AAD hash is in `aad_sha256_hex`). Each negative row has a sealed value that does not open with the run and the key id of the row. The `canonical` rows check the writer of 2.9 on both sides.",
  test_only: testOnly,
  valid: sealVectors,
  negative,
  canonical,
});
console.log("vectors written");
