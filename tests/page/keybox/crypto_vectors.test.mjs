// SPDX-License-Identifier: MIT OR Apache-2.0
// 11.16 Vectors: Argon2id (RFC 9106), HKDF-SHA256 (RFC 5869) and bcrypt_pbkdf (published vectors). 8.9 The vendored file.
// The vector files are in tests/vectors/ and the Rust side reads the same files.

import assert from "node:assert/strict";
import crypto from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import test from "node:test";
import { fromHexText, hex, kb, readVector, root, vendor } from "./helpers.mjs";
import { piFractionHex } from "./pi_hex.mjs";

test("11.16 Argon2id: the vendored file gives the tags of RFC 9106 and of the reference code", async () => {
  const { argon2id } = await vendor("argon2id.js");
  for (const v of readVector("argon2").vectors) {
    const opts = { t: v.t, m: v.m, p: v.p, dkLen: v.tag_len };
    if (v.secret_hex) opts.key = fromHexText(v.secret_hex);
    if (v.ad_hex) opts.personalization = fromHexText(v.ad_hex);
    const tag = argon2id(fromHexText(v.password_hex), fromHexText(v.salt_hex), opts);
    assert.equal(hex(tag), v.tag_hex, v.name);
  }
});

test("11.16 HKDF-SHA256: WebCrypto gives the vectors of RFC 5869 and agrees with node:crypto", async () => {
  for (const v of readVector("hkdf").vectors) {
    const base = await crypto.subtle.importKey("raw", fromHexText(v.ikm_hex), "HKDF", false, ["deriveBits"]);
    const okm = new Uint8Array(await crypto.subtle.deriveBits(
      { name: "HKDF", hash: "SHA-256", salt: fromHexText(v.salt_hex), info: fromHexText(v.info_hex) }, base, v.length * 8));
    assert.equal(hex(okm), v.okm_hex, v.name);
    const other = crypto.hkdfSync("sha256", fromHexText(v.ikm_hex), fromHexText(v.salt_hex), fromHexText(v.info_hex), v.length);
    assert.equal(hex(new Uint8Array(other)), v.okm_hex, v.name + " (node:crypto)");
  }
  // The text of RFC 5869 A.1.
  assert.equal(readVector("hkdf").vectors[0].okm_hex, "3cb25f25faacd57a90434f64d0362f2a2d2d0a90cf1a5a4c5db02d56ecc4c5bf34007208d5b887185865");
});

test("11.16 bcrypt_pbkdf: the vectors of pyca/bcrypt", async () => {
  const { bcryptPbkdf } = await kb("bcrypt_pbkdf.js");
  for (const v of readVector("bcrypt").vectors) {
    const key = await bcryptPbkdf(fromHexText(v.password_hex), fromHexText(v.salt_hex), v.rounds, v.key_len);
    assert.equal(hex(key), v.key_hex, v.name);
  }
});

test("11.15 bcrypt_pbkdf: the Blowfish tables are the digits of pi, and the bounds hold", async () => {
  const source = fs.readFileSync(path.join(root, "web/js/lib/keybox/bcrypt_pbkdf.js"), "utf8");
  const lines = [...source.matchAll(/^ {2}"([0-9a-f]{16,64})",$/gm)].map((m) => m[1]);
  assert.equal(lines.join(""), piFractionHex(1042));
  const { bcryptPbkdf } = await kb("bcrypt_pbkdf.js");
  const pw = Uint8Array.of(1);
  const salt = Uint8Array.of(2);
  await assert.rejects(() => bcryptPbkdf(pw, salt, 0, 32));
  await assert.rejects(() => bcryptPbkdf(pw, salt, 1, 0));
  await assert.rejects(() => bcryptPbkdf(pw, salt, 1, 1025));
  await assert.rejects(() => bcryptPbkdf(new Uint8Array(0), salt, 1, 32));
  await assert.rejects(() => bcryptPbkdf(pw, new Uint8Array(0), 1, 32));
});

test("8.9 the vendored Argon2id file has the SHA-256 of its provenance record", () => {
  const dir = path.join(root, "web/js/vendor");
  const record = JSON.parse(fs.readFileSync(path.join(dir, "argon2id.provenance.json"), "utf8"));
  const digest = crypto.createHash("sha256").update(fs.readFileSync(path.join(dir, record.file))).digest("hex");
  assert.equal(digest, record.sha256);
  for (const field of ["package", "package_version", "source_commit", "build_command", "sha256", "esbuild_version"]) {
    assert.ok(record[field], field);
  }
  assert.match(record.source_commit, /^[0-9a-f]{40}$/);
  assert.match(record.sha256, /^[0-9a-f]{64}$/);
  const lock = JSON.parse(fs.readFileSync(path.join(root, "tools/vendor-argon2/package-lock.json"), "utf8"));
  assert.equal(lock.packages["node_modules/@noble/hashes"].version, record.package_version);
  assert.equal(lock.packages["node_modules/esbuild"].version, record.esbuild_version);
  assert.equal(lock.packages["node_modules/@noble/hashes"].integrity, record.package_integrity);
});

test("7.5 / 11.15 the page uses no WebAssembly: no file of web/js names it, and no header allows it", () => {
  const walk = (d) => fs.readdirSync(d, { withFileTypes: true }).flatMap((e) => (e.isDirectory() ? walk(path.join(d, e.name)) : [path.join(d, e.name)]));
  for (const file of walk(path.join(root, "web", "js")).filter((f) => f.endsWith(".js"))) {
    const text = fs.readFileSync(file, "utf8");
    assert.ok(!/WebAssembly|wasm-unsafe-eval/.test(text), file);
  }
  for (const file of walk(path.join(root, "crates", "pupitre", "src")).filter((f) => f.endsWith(".rs"))) {
    const text = fs.readFileSync(file, "utf8");
    // Only a comment or a test may name the word, to say that it is absent.
    const code = text.split("\n").filter((l) => !l.trim().startsWith("//") && !l.includes("assert")).join("\n");
    assert.ok(!/wasm-unsafe-eval/.test(code), file);
  }
});
