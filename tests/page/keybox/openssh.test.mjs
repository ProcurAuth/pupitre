// SPDX-License-Identifier: MIT OR Apache-2.0
// 11.2 Keys that the page accepts, 11.16 Parse cases. Keys come from `ssh-keygen` at test time.

import assert from "node:assert/strict";
import test from "node:test";
import { bytesOf, containerOf, sshString, textOf, withPublicBlob, withRounds } from "./container_tools.mjs";
import { POLICY, enc, kb, makeKey } from "./helpers.mjs";

const { parseKey, openKey, publicKeyLine, fingerprint, KEY_TYPES } = await kb("openssh.js");
const { KeyboxError } = await kb("wire.js");

const SPECS = [
  { label: "ed25519", type: "ed25519", expected: "ed25519" },
  { label: "ecdsa-p256", type: "ecdsa", bits: 256, expected: "ecdsa-p256" },
  { label: "ecdsa-p384", type: "ecdsa", bits: 384, expected: "ecdsa-p384" },
  { label: "rsa-2048", type: "rsa", bits: 2048, expected: "rsa" },
];
const CIPHERS = ["aes256-ctr", "aes256-gcm@openssh.com"];

function refusal(text, policy = POLICY) {
  try {
    parseKey(text, policy);
  } catch (err) {
    assert.ok(err instanceof KeyboxError, String(err));
    return err;
  }
  assert.fail("The key was not refused.");
}

async function openRefusal(text, pass, policy = POLICY) {
  const parsed = parseKey(text, policy);
  try {
    await openKey(parsed, enc.encode(pass));
  } catch (err) {
    assert.ok(err instanceof KeyboxError, String(err));
    return err;
  }
  assert.fail("The key was opened.");
}

for (const spec of SPECS) {
  for (const cipher of CIPHERS) {
    for (const rounds of [16, 64, 256]) {
      test(`11.16 parse case: ${spec.label}, ${cipher}, ${rounds} rounds opens with its passphrase`, async () => {
        const key = makeKey({ ...spec, cipher, rounds });
        const parsed = parseKey(key.text, POLICY);
        assert.equal(parsed.pub.type, spec.expected);
        assert.equal(parsed.hasPassphrase, true);
        assert.equal(parsed.container.rounds, rounds);
        assert.equal(parsed.container.cipher, cipher);
        const opened = await openKey(parsed, enc.encode(key.passphrase));
        assert.equal(opened.comment, key.comment);
        assert.equal(publicKeyLine(opened.publicBlob), key.publicKey);
        assert.equal(await fingerprint(opened.publicBlob), key.fingerprint);
      });
    }
  }
  test(`11.16 parse case: ${spec.label}, cipher none, opens with no passphrase`, async () => {
    const key = makeKey({ ...spec, cipher: "none" });
    const parsed = parseKey(key.text, POLICY);
    assert.equal(parsed.hasPassphrase, false);
    const opened = await openKey(parsed, null);
    assert.equal(publicKeyLine(opened.publicBlob), key.publicKey);
    assert.equal(opened.comment, key.comment);
  });
}

test("11.2 the page accepts the four key types of runner.key_types and no other name", () => {
  assert.deepEqual([...KEY_TYPES], ["ed25519", "ecdsa-p256", "ecdsa-p384", "rsa"]);
});

test("11.16 refused: a wrong passphrase shows the one message Wrong passphrase, for each cipher", async () => {
  for (const cipher of CIPHERS) {
    const key = makeKey({ type: "ed25519", cipher });
    const err = await openRefusal(key.text, "not the passphrase");
    assert.equal(err.code, "wrong_passphrase");
    assert.equal(err.message, "Wrong passphrase");
    const empty = await openRefusal(key.text, "");
    assert.equal(empty.message, "Wrong passphrase");
  }
});

test("11.2 the passphrase of a key file is used as typed, with no normalisation", async () => {
  const key = makeKey({ type: "ed25519", passphrase: "café" });
  await openKey(parseKey(key.text, POLICY), enc.encode("café"));
  assert.equal((await openRefusal(key.text, "café")).message, "Wrong passphrase");
});

test("11.16 refused: another cipher", () => {
  for (const cipher of ["aes128-ctr", "aes256-cbc", "chacha20-poly1305@openssh.com"]) {
    const key = makeKey({ type: "ed25519", cipher });
    const err = refusal(key.text);
    assert.equal(err.code, "cipher_refused");
    assert.match(err.message, new RegExp(`^This key uses the cipher ${cipher.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}\\. Pupitre accepts none, aes256-ctr, aes256-gcm@openssh\\.com\\. Protect it again with: ssh-keygen -p -a 100 -f <file>$`));
  }
});

test("11.16 refused: a PEM key, with the command to convert it", () => {
  for (const spec of [{ type: "rsa", bits: 2048 }, { type: "ecdsa", bits: 256 }]) {
    const key = makeKey({ ...spec, cipher: "none", format: "PEM" });
    assert.match(key.text, /^-----BEGIN (RSA|EC) PRIVATE KEY-----/);
    const err = refusal(key.text);
    assert.equal(err.code, "not_openssh");
    assert.equal(err.message, "This key is not in the OpenSSH format. Convert it with: ssh-keygen -p -a 100 -f <file>");
  }
  assert.equal(refusal("").code, "not_openssh");
  assert.equal(refusal("hello").code, "not_openssh");
  assert.equal(refusal("-----BEGIN OPENSSH PRIVATE KEY-----\n!!!!\n-----END OPENSSH PRIVATE KEY-----").code, "not_openssh");
});

test("11.16 refused: an RSA key of 2047 bits and of 4097 bits", () => {
  const low = refusal(makeKey({ type: "rsa", bits: 2047, cipher: "none" }).text);
  assert.equal(low.code, "rsa_size");
  assert.equal(low.message, "This RSA key has 2047 bits. Pupitre needs 2048 to 4096 bits.");
  // ssh-keygen makes no key above 4096 bits here, so the key of 4097 bits has a public blob that the test writes.
  const none = containerOf(makeKey({ type: "ed25519", cipher: "none" }).text);
  const modulus = new Uint8Array(513);
  modulus[0] = 1; // 4097 bits
  modulus[512] = 1;
  const blob = Buffer.concat([sshString("ssh-rsa"), sshString(Uint8Array.of(1, 0, 1)), sshString(modulus)]);
  const high = refusal(textOf(withPublicBlob(none, new Uint8Array(blob))));
  assert.equal(high.message, "This RSA key has 4097 bits. Pupitre needs 2048 to 4096 bits.");
});

test("11.2 an RSA key of 4096 bits and a key at runner.key_rsa_min_bits are accepted", () => {
  assert.equal(parseKey(makeKey({ type: "rsa", bits: 4096, cipher: "none" }).text, POLICY).pub.bits, 4096);
  assert.equal(parseKey(makeKey({ type: "rsa", bits: 3072, cipher: "none" }).text, { ...POLICY, rsaMinBits: 3072 }).pub.bits, 3072);
  assert.equal(refusal(makeKey({ type: "rsa", bits: 2048, cipher: "none" }).text, { ...POLICY, rsaMinBits: 3072 }).code, "rsa_size");
});

test("11.2 more than 1024 rounds is refused with its message, and 1024 rounds is accepted", () => {
  const key = makeKey({ type: "ed25519" });
  const c = containerOf(key.text);
  const err = refusal(textOf(withRounds(c, 1025)));
  assert.equal(err.code, "many_rounds");
  assert.equal(err.message, "This key uses more than 1024 rounds. Protect it again with: ssh-keygen -p -a 100 -f <file>");
  assert.equal(refusal(textOf(withRounds(c, 4294967295))).code, "many_rounds");
  assert.equal(parseKey(textOf(withRounds(c, 1024)), POLICY).container.rounds, 1024);
});

test("11.2 the cipher none with runner.key_require_passphrase = true is refused with its message", () => {
  const strict = { ...POLICY, requirePassphrase: true };
  const err = refusal(makeKey({ type: "ed25519", cipher: "none" }).text, strict);
  assert.equal(err.code, "no_passphrase");
  assert.equal(err.message, "This key has no passphrase. Add one with: ssh-keygen -p -a 100 -f <file>");
  // A key with a passphrase is accepted under the same policy.
  assert.equal(parseKey(makeKey({ type: "ed25519" }).text, strict).hasPassphrase, true);
});

test("11.16 refused: 16 rounds with runner.key_min_kdf_rounds = 64", () => {
  const err = refusal(makeKey({ type: "ed25519", rounds: 16 }).text, { ...POLICY, minKdfRounds: 64 });
  assert.equal(err.code, "few_rounds");
  assert.equal(err.message, "This key uses 16 rounds. Pupitre needs 64 or more. Protect it again with: ssh-keygen -p -a 100 -f <file>");
  assert.equal(parseKey(makeKey({ type: "ed25519", rounds: 64 }).text, { ...POLICY, minKdfRounds: 64 }).container.rounds, 64);
});

test("11.2 the value <a> of the messages is 100, or runner.key_min_kdf_rounds when it is above 100", () => {
  const key = makeKey({ type: "ed25519", rounds: 16 });
  const a = (min) => refusal(key.text, { ...POLICY, minKdfRounds: min }).message.match(/-a (\d+) -f/)[1];
  assert.equal(a(100), "100");
  assert.equal(a(101), "101");
  assert.equal(a(500), "500");
  assert.equal(a(32), "100");
  const none = makeKey({ type: "ed25519", cipher: "none" });
  assert.match(refusal(none.text, { ...POLICY, requirePassphrase: true, minKdfRounds: 300 }).message, /-a 300 -f <file>$/);
  assert.match(refusal("x", { ...POLICY, minKdfRounds: 300 }).message, /-a 300 -f <file>$/);
});

test("11.2 refused types: P-521, DSA, a security key and a certificate", () => {
  const key = makeKey({ type: "ed25519", cipher: "none" });
  const c = containerOf(key.text);
  const names = { "ssh-dss": /ssh-dss \(DSA\)/, "sk-ssh-ed25519@openssh.com": /sk-ssh-ed25519@openssh\.com \(security key\)/, "ssh-ed25519-cert-v01@openssh.com": /ssh-ed25519-cert-v01@openssh\.com\./ };
  for (const [name, pattern] of Object.entries(names)) {
    const err = refusal(textOf(withPublicBlob(c, sshString(name, new Uint8Array(32)))));
    assert.equal(err.code, "type_refused", name);
    assert.match(err.message, pattern);
  }
  const p521 = makeKey({ type: "ecdsa", bits: 521, cipher: "none" });
  const err = refusal(p521.text);
  assert.equal(err.code, "type_refused");
  assert.match(err.message, /ecdsa-sha2-nistp521 \(P-521\)/);
});

test("11.2 a type that runner.key_types does not list is refused", () => {
  const err = refusal(makeKey({ type: "rsa", bits: 2048, cipher: "none" }).text, { ...POLICY, keyTypes: ["ed25519"] });
  assert.equal(err.code, "type_not_allowed");
  assert.equal(err.message, "This key type (rsa) is not allowed here. Allowed key types: ed25519.");
});

test("11.2 checks after the parse: a failure shows Wrong passphrase with a passphrase and not valid without", async () => {
  // Cipher none: flip a bit of the second checkint, which is in clear in the container.
  const none = makeKey({ type: "ed25519", cipher: "none" });
  const cn = containerOf(none.text);
  const flipped = { ...cn, privateSection: cn.privateSection.slice() };
  flipped.privateSection[7] ^= 1;
  const e1 = await openRefusal(textOf(flipped), "");
  assert.equal(e1.code, "invalid_key");
  assert.equal(e1.message, "This key is not valid.");
  // A public value of the private section that differs from the public key of the file: byte inside the 32-byte public key.
  const pk = { ...cn, privateSection: cn.privateSection.slice() };
  pk.privateSection[8 + 4 + 11 + 4 + 5] ^= 1;
  assert.equal((await openRefusal(textOf(pk), "")).code, "invalid_key");
  // Cipher aes256-ctr: the stream cipher keeps each flipped bit in the plaintext, so the same attacks give Wrong passphrase.
  const ctr = makeKey({ type: "ed25519", cipher: "aes256-ctr" });
  const cc = containerOf(ctr.text);
  for (const offset of [7, 8 + 4 + 11 + 4 + 5]) {
    const t = { ...cc, privateSection: cc.privateSection.slice() };
    t.privateSection[offset] ^= 1;
    const err = await openRefusal(textOf(t), ctr.passphrase);
    assert.equal(err.message, "Wrong passphrase", String(offset));
  }
  // Cipher aes256-gcm: a changed byte of the section or of the tag fails the tag.
  const gcm = makeKey({ type: "ecdsa", bits: 256, cipher: "aes256-gcm@openssh.com" });
  const cg = containerOf(gcm.text);
  const bad1 = { ...cg, privateSection: cg.privateSection.slice() };
  bad1.privateSection[20] ^= 1;
  assert.equal((await openRefusal(textOf(bad1), gcm.passphrase)).message, "Wrong passphrase");
  const bad2 = { ...cg, tag: cg.tag.slice() };
  bad2.tag[0] ^= 1;
  assert.equal((await openRefusal(textOf(bad2), gcm.passphrase)).message, "Wrong passphrase");
});

test("11.2 structure errors of the container are refused: magic, number of keys, extra bytes, kdf name", () => {
  const key = makeKey({ type: "ed25519" });
  const good = containerOf(key.text);
  const withBytes = (bytes) => "-----BEGIN OPENSSH PRIVATE KEY-----\n" + Buffer.from(bytes).toString("base64") + "\n-----END OPENSSH PRIVATE KEY-----\n";
  assert.equal(parseKey(textOf(good), POLICY).pub.type, "ed25519");
  const raw = bytesOf(good);
  const badMagic = Buffer.from(raw);
  badMagic[0] ^= 1;
  assert.equal(refusal(withBytes(badMagic)).code, "invalid_key");
  assert.equal(refusal(withBytes(Buffer.concat([raw, Buffer.from([0])]))).code, "invalid_key");
  assert.equal(refusal(withBytes(raw.subarray(0, raw.length - 3))).code, "invalid_key");
  assert.equal(refusal(textOf({ ...good, nkeys: 2 })).code, "invalid_key");
  assert.equal(refusal(textOf({ ...good, kdf: "none" })).code, "invalid_key");
  assert.equal(refusal(textOf({ ...good, kdfOptions: new Uint8Array(3) })).code, "invalid_key");
  const none = containerOf(makeKey({ type: "ed25519", cipher: "none" }).text);
  assert.equal(refusal(textOf({ ...none, kdf: "bcrypt" })).code, "invalid_key");
});

test("11.2 input: a key with CRLF line ends and with white space around it is read", () => {
  const key = makeKey({ type: "ed25519" });
  const crlf = "\n  " + key.text.replace(/\n/g, "\r\n") + "\n\n";
  assert.equal(parseKey(crlf, POLICY).pub.type, "ed25519");
});

test("11.16 hostile input: a key text above the size cap is refused before it is parsed", () => {
  const err = refusal("-----BEGIN OPENSSH PRIVATE KEY-----\n" + "A".repeat(20000) + "\n-----END OPENSSH PRIVATE KEY-----\n");
  assert.equal(err.code, "key_too_large");
});

test("11.16 hostile input: a huge salt or a huge length in the container is refused", () => {
  const key = makeKey({ type: "ed25519" });
  const c = containerOf(key.text);
  const bigSalt = Buffer.alloc(4 + 65 + 4);
  bigSalt.writeUInt32BE(65, 0);
  bigSalt.writeUInt32BE(16, 4 + 65);
  assert.equal(refusal(textOf({ ...c, kdfOptions: new Uint8Array(bigSalt) })).code, "invalid_key");
  const hugeLength = Buffer.from(bytesOf(c));
  // The length of the public key string is the u32 after the key count. Set it above the size of the file.
  const at = 15 + 4 + c.cipher.length + 4 + c.kdf.length + 4 + c.kdfOptions.length + 4;
  hugeLength.writeUInt32BE(0xffffffff, at);
  assert.equal(refusal("-----BEGIN OPENSSH PRIVATE KEY-----\n" + hugeLength.toString("base64") + "\n-----END OPENSSH PRIVATE KEY-----").code, "invalid_key");
});
