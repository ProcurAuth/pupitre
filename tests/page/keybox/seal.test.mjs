// SPDX-License-Identifier: MIT OR Apache-2.0
// 11.11 Sealed inputs (page side), 2.9 the canonical form for the AAD, 11.16 the seal: round trip, wrong AAD, wrong key id.

import assert from "node:assert/strict";
import crypto from "node:crypto";
import test from "node:test";
import { fromB64Text, kb } from "./helpers.mjs";

const S = await kb("seal.js");
const utf8Length = (text) => Buffer.byteLength(text, "utf8");
const { KeyboxError } = await kb("wire.js");

// The server side with node:crypto: an implementation of its own for the test.
const pair = crypto.generateKeyPairSync("x25519");
const SEAL_PUBLIC = Buffer.from(pair.publicKey.export({ format: "jwk" }).x, "base64url");
const SEAL_KEY = { key_id: "c2VhbC1rZXktMQ==", public_key: SEAL_PUBLIC.toString("base64") };

const RUN = {
  channel_hash: "ab".repeat(32),
  hosts: ["web-01", "db-01"],
  inventory: "production",
  key: { type: "ed25519", public_key: "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIAABAgMEBQYHCAkKCwwNDg8QERITFBUWFxgZGhscHR4f", place: "page" },
  mode: "apply",
  playbook: "site.yml",
  vars: [{ name: "app_port", value: 8080 }, { name: "app_name", value: "demo" }],
};

function open(sealed, run, keyId, privateKey = pair.privateKey) {
  const epk = crypto.createPublicKey({ key: { kty: "OKP", crv: "X25519", x: Buffer.from(fromB64Text(sealed.epk)).toString("base64url") }, format: "jwk" });
  const shared = crypto.diffieHellman({ privateKey, publicKey: epk });
  const key = Buffer.from(crypto.hkdfSync("sha256", shared, Buffer.concat([fromB64Text(sealed.epk), SEAL_PUBLIC]), "pupitre-seal-v1", 32));
  const aadObject = { seal_key_id: keyId };
  for (const [k, v] of Object.entries(run)) aadObject[k] = v;
  const aad = crypto.createHash("sha256").update(S.canonicalJson(aadObject)).digest();
  const ct = fromB64Text(sealed.ciphertext);
  const d = crypto.createDecipheriv("aes-256-gcm", key, fromB64Text(sealed.nonce));
  d.setAAD(aad);
  d.setAuthTag(ct.subarray(ct.length - 16));
  return Buffer.concat([d.update(ct.subarray(0, ct.length - 16)), d.final()]).toString("utf8");
}

test("2.9 the canonical form: the example of the specification and the rules", () => {
  const text = S.canonicalJson({ vars: [{ value: 8080, name: "app_port" }, { name: "app_name", value: "demo" }], mode: "check" });
  assert.equal(text, `{
  "mode": "check",
  "vars": [
    {
      "name": "app_port",
      "value": 8080
    },
    {
      "name": "app_name",
      "value": "demo"
    }
  ]
}
`);
  assert.equal(S.canonicalJson({}), "{}\n");
  assert.equal(S.canonicalJson([]), "[]\n");
  assert.equal(S.canonicalJson({ a: {}, b: [] }), '{\n  "a": {},\n  "b": []\n}\n');
  // Order of names: byte order, so upper case before lower case, and by UTF-8 bytes for a non-ASCII name.
  assert.equal(S.canonicalJson({ b: 1, B: 2, a: 3, "é": 4, z: 5 }), '{\n  "B": 2,\n  "a": 3,\n  "b": 1,\n  "z": 5,\n  "é": 4\n}\n');
  // Strings: the escapes of rule 7. The slash, U+007F and the other characters stay as they are.
  assert.equal(S.canonicalJson('a"b\\c\b\f\n\r\t\u0001\u001f/\u007fé '), '"a\\"b\\\\c\\b\\f\\n\\r\\t\\u0001\\u001f/\u007fé "\n');
  // Integers: the range of 2^53-1, no fraction, no exponent, no zero at the start, no -0.
  assert.equal(S.canonicalJson([0, -0, -1, 9007199254740991, -9007199254740991]), "[\n  0,\n  0,\n  -1,\n  9007199254740991,\n  -9007199254740991\n]\n");
  assert.equal(S.canonicalJson([true, false]), "[\n  true,\n  false\n]\n");
});

test("2.9 the canonical form refuses null, a fraction, a number above 2^53-1, undefined and a lone surrogate", () => {
  for (const bad of [null, undefined, 1.5, 2 ** 53, -(2 ** 53), NaN, Infinity, 1n, "\ud800", "a\udc00b", { a: null }, [undefined], () => 1, Symbol("s")]) {
    assert.throws(() => S.canonicalJson(bad), KeyboxError, String(typeof bad));
  }
  let deep = [];
  for (let i = 0; i < 20; i++) deep = [deep];
  assert.throws(() => S.canonicalJson(deep), KeyboxError);
});

test("11.11 the seal: a round trip from the page to a second implementation of the server side", async () => {
  const sealed = await S.sealSecret("vault password", SEAL_KEY, RUN);
  assert.deepEqual(Object.keys(sealed), ["key_id", "epk", "nonce", "ciphertext"]);
  assert.equal(sealed.key_id, SEAL_KEY.key_id);
  assert.equal(fromB64Text(sealed.epk).length, 32);
  assert.equal(fromB64Text(sealed.nonce).length, 12);
  assert.equal(fromB64Text(sealed.ciphertext).length, "vault password".length + 16);
  for (const field of ["epk", "nonce", "ciphertext"]) assert.match(sealed[field], /^[A-Za-z0-9+/]+={0,2}$/);
  assert.equal(open(sealed, RUN, SEAL_KEY.key_id), "vault password");
  // The password is read in UTF-8.
  const utf = await S.sealSecret("pässwörd ✓", SEAL_KEY, RUN);
  assert.equal(open(utf, RUN, SEAL_KEY.key_id), "pässwörd ✓");
});

test("11.11 each seal uses a new ephemeral key and a new nonce", async () => {
  const a = await S.sealSecret("vault password", SEAL_KEY, RUN);
  const b = await S.sealSecret("vault password", SEAL_KEY, RUN);
  assert.notEqual(a.epk, b.epk);
  assert.notEqual(a.nonce, b.nonce);
  assert.notEqual(a.ciphertext, b.ciphertext);
  const fixed = await S.sealSecret("vault password", SEAL_KEY, RUN, (n) => new Uint8Array(n).fill(9));
  assert.equal(fromB64Text(fixed.nonce).every((x) => x === 9), true);
});

test("11.11 the AAD is the SHA-256 of the canonical object, and a member that the request lacks is absent", async () => {
  const noSsh = { inventory: "production", mode: "check", playbook: "site.yml", hosts: ["web-01"], vars: [] };
  const expected = crypto.createHash("sha256").update(`{
  "hosts": [
    "web-01"
  ],
  "inventory": "production",
  "mode": "check",
  "playbook": "site.yml",
  "seal_key_id": "k1",
  "vars": []
}
`).digest();
  assert.deepEqual(Buffer.from(await S.sealAad(noSsh, "k1")), expected);
  const withKey = S.aadObject(RUN, "k1");
  assert.deepEqual(Object.keys(withKey).sort(), ["channel_hash", "hosts", "inventory", "key", "mode", "playbook", "seal_key_id", "vars"]);
  assert.deepEqual(Object.keys(withKey.key).sort(), ["place", "public_key", "type"]);
  // The object never holds the sealed member, and drops other members of the run.
  assert.equal("sealed" in S.aadObject({ ...RUN, sealed: { key_id: "x" } }, "k1"), false);
  assert.equal(await S.sealAad(RUN, "k1").then((b) => b.length), 32);
});

test("11.16 the seal: a wrong AAD fails, for each member of the run and for another key id", async () => {
  const sealed = await S.sealSecret("vault password", SEAL_KEY, RUN);
  assert.equal(open(sealed, RUN, SEAL_KEY.key_id), "vault password");
  const changes = {
    channel_hash: { ...RUN, channel_hash: "cd".repeat(32) },
    hosts: { ...RUN, hosts: ["web-01"] },
    "hosts order": { ...RUN, hosts: ["db-01", "web-01"] },
    inventory: { ...RUN, inventory: "staging" },
    "key type": { ...RUN, key: { ...RUN.key, type: "rsa" } },
    "key public_key": { ...RUN, key: { ...RUN.key, public_key: RUN.key.public_key + "A" } },
    "key place": { ...RUN, key: { ...RUN.key, place: "this browser" } },
    mode: { ...RUN, mode: "check" },
    playbook: { ...RUN, playbook: "other.yml" },
    "vars value": { ...RUN, vars: [{ name: "app_port", value: 8081 }, RUN.vars[1]] },
    "vars order": { ...RUN, vars: [RUN.vars[1], RUN.vars[0]] },
  };
  for (const [label, run] of Object.entries(changes)) {
    assert.throws(() => open(sealed, run, SEAL_KEY.key_id), label);
  }
  const without = { ...RUN };
  delete without.key;
  delete without.channel_hash;
  assert.throws(() => open(sealed, without, SEAL_KEY.key_id), "members absent");
  // A wrong key id: the AAD holds the seal key id.
  assert.throws(() => open(sealed, RUN, "b3RoZXItaWQ="));
  // Another seal key pair cannot open it.
  assert.throws(() => open(sealed, RUN, SEAL_KEY.key_id, crypto.generateKeyPairSync("x25519").privateKey));
  // A sealed blob that the server swaps between two runs does not open for the other run.
  const other = await S.sealSecret("another password", SEAL_KEY, { ...RUN, inventory: "staging" });
  assert.throws(() => open(other, RUN, SEAL_KEY.key_id));
  // A changed byte of the ciphertext or of the nonce fails.
  for (const field of ["ciphertext", "nonce", "epk"]) {
    const bytes = fromB64Text(sealed[field]);
    bytes[0] ^= 1;
    assert.throws(() => open({ ...sealed, [field]: Buffer.from(bytes).toString("base64") }, RUN, SEAL_KEY.key_id), field);
  }
});

test("11.11 / 11.16 a vault password with fewer than 8 bytes is refused in the page", async () => {
  for (const password of ["", "1234567", "ééé", "a".repeat(7)]) {
    await assert.rejects(() => S.sealSecret(password, SEAL_KEY, RUN), (err) => err instanceof KeyboxError && err.code === "secret_too_short");
  }
  assert.equal(open(await S.sealSecret("12345678", SEAL_KEY, RUN), RUN, SEAL_KEY.key_id), "12345678");
  assert.equal(open(await S.sealSecret("éééé", SEAL_KEY, RUN), RUN, SEAL_KEY.key_id), "éééé");
  await assert.rejects(() => S.sealSecret("a".repeat(S.MAX_SECRET_BYTES + 1), SEAL_KEY, RUN), (err) => err.code === "secret_too_long");
  assert.equal(S.MIN_SECRET_BYTES, 8);
});

// 11.11 Length and 4.9 step 5: the page counts the bytes after it removes the ASCII white space at the two ends.
// The runner removes the same bytes, so the page seals the text as typed.
const WHITE = [" ", "\t", "\n", "\r", "\v", "\f"];

test("11.11 / 4.9 step 5 a password of only white space is refused in the page", async () => {
  for (const password of [" ".repeat(8), " ".repeat(20), "\t\n\r\v\f ".repeat(3), WHITE.join("") + WHITE.join("")]) {
    assert.equal(S.vaultPasswordBytes(password), 0);
    await assert.rejects(() => S.sealSecret(password, SEAL_KEY, RUN), (err) => err instanceof KeyboxError && err.code === "secret_too_short");
  }
});

test("11.11 / 4.9 step 5 seven bytes plus white space at the ends are refused, eight bytes plus white space are sealed as typed", async () => {
  for (const password of ["  abc   ", "1234567   ", "   1234567", " \t1234567\n\r", "\v\f1234567 "]) {
    assert.ok(utf8Length(password) >= 8, password);
    await assert.rejects(() => S.sealSecret(password, SEAL_KEY, RUN), (err) => err instanceof KeyboxError && err.code === "secret_too_short");
  }
  for (const password of ["   abcdefgh  ", "abcdefgh ", " abcdefgh", "\tabcdefgh\n"]) {
    assert.equal(S.vaultPasswordBytes(password), 8);
    // The raw text is sealed, with its white space.
    assert.equal(open(await S.sealSecret(password, SEAL_KEY, RUN), RUN, SEAL_KEY.key_id), password);
  }
});

test("11.11 / 4.9 step 5 the count is in bytes: a multi-byte character counts for its UTF-8 length", async () => {
  // Three characters of 2 bytes give 6 bytes: refused. Four give 8 bytes: sealed.
  assert.equal(S.vaultPasswordBytes("  ééé  "), 6);
  await assert.rejects(() => S.sealSecret("  ééé  ", SEAL_KEY, RUN), (err) => err.code === "secret_too_short");
  assert.equal(S.vaultPasswordBytes("  éééé  "), 8);
  assert.equal(open(await S.sealSecret("  éééé  ", SEAL_KEY, RUN), RUN, SEAL_KEY.key_id), "  éééé  ");
  // One character of 4 bytes and one of 3 bytes plus one ASCII byte are 8 bytes.
  assert.equal(S.vaultPasswordBytes(" \u{1F512}\u20ACa "), 8);
  // Only ASCII white space is removed: U+00A0 (2 bytes) and U+3000 (3 bytes) stay and count.
  assert.equal(S.vaultPasswordBytes("\u00a0abc"), 5);
  assert.equal(S.vaultPasswordBytes("abc\u3000"), 6);
  assert.equal(S.vaultPasswordBytes("\u00a0\u00a0\u00a0\u00a0"), 8);
});

test("11.11 / 4.9 step 5 white space inside the password is kept and counted", async () => {
  assert.equal(S.vaultPasswordBytes("a b c d e"), 9);
  assert.equal(S.vaultPasswordBytes("  a\tb\nc d  "), 7);
  assert.equal(S.vaultPasswordBytes("  a b c d e  "), 9);
  // Seven bytes with white space inside and outside: still refused. Eight with inner white space: sealed.
  await assert.rejects(() => S.sealSecret("  a b c d  ", SEAL_KEY, RUN), (err) => err.code === "secret_too_short");
  assert.equal(open(await S.sealSecret("  a b c d e  ", SEAL_KEY, RUN), RUN, SEAL_KEY.key_id), "  a b c d e  ");
  // A run of white space inside the password counts. Only the two ends are removed.
  assert.equal(S.vaultPasswordBytes("        "), 0);
  assert.equal(S.vaultPasswordBytes("a      b"), 8);
});

test("11.11 a seal key that is not 32 bytes of base64, and a point of low order, are refused", async () => {
  for (const public_key of ["", "AAAA", Buffer.alloc(31).toString("base64"), Buffer.alloc(33).toString("base64"), "not base64!!"]) {
    await assert.rejects(() => S.sealSecret("vault password", { key_id: "k", public_key }, RUN), KeyboxError);
  }
  await assert.rejects(() => S.sealSecret("vault password", { key_id: "k", public_key: Buffer.alloc(32).toString("base64") }, RUN));
});

test("11.11 the page seals with native WebCrypto only: the module imports no other file than the byte helpers", async () => {
  const fs = await import("node:fs");
  const { root } = await import("./helpers.mjs");
  const text = fs.readFileSync(`${root}/web/js/lib/keybox/seal.js`, "utf8");
  assert.deepEqual([...text.matchAll(/from "([^"]+)"/g)].map((m) => m[1]), ["./wire.js"]);
  assert.ok(text.includes('name: "X25519"') && text.includes('"HKDF"') && text.includes('"AES-GCM"'));
});
