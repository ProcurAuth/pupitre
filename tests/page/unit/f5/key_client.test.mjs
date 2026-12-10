// Tests of web/js/keys/key_client.js: the service of the key worker (11.4) and the policy of the session (5.8, 11.2).
import assert from "node:assert/strict";
import test from "node:test";
import { installDom } from "../f0/fakedom.mjs";

installDom();
const { KeyError, keyPolicy, makeService } = await import("../../../../web/js/keys/key_client.js");

test("11.4 a call gives the fields of the answer without the id and the ok member", async () => {
  const seen = [];
  const svc = makeService(async (m) => { seen.push(m); return { id: m.id, ok: true, handle: "h1" }; });
  assert.deepEqual(await svc.call("unlock", { blob: "b" }), { handle: "h1" });
  assert.equal(seen[0].op, "unlock");
  assert.equal(seen[0].blob, "b");
});

test("11.4 each call has its own id", async () => {
  const ids = [];
  const svc = makeService(async (m) => { ids.push(m.id); return { id: m.id, ok: true }; });
  await svc.call("a");
  await svc.call("b");
  assert.equal(new Set(ids).size, 2);
});

test("11.4 an answer with ok false throws a KeyError with the code and the message of the worker", async () => {
  const svc = makeService(async (m) => ({ id: m.id, ok: false, code: "wrong_passphrase", message: "Wrong passphrase" }));
  await assert.rejects(svc.call("unlock"), (e) => e instanceof KeyError && e.code === "wrong_passphrase" && e.message === "Wrong passphrase");
});

test("11.4 an empty answer throws a KeyError with the code internal", async () => {
  const svc = makeService(async () => null);
  await assert.rejects(svc.call("x"), (e) => e instanceof KeyError && e.code === "internal");
});

test("11.2 the policy follows the session: the types, the passphrase rule, the rounds, the RSA bits only with rsa", () => {
  const rsa = keyPolicy({ keys: { types: ["ed25519", "rsa"], rsa_min_bits: 3072, require_passphrase: true, min_kdf_rounds: 100 } });
  assert.deepEqual(rsa, { keyTypes: ["ed25519", "rsa"], requirePassphrase: true, minKdfRounds: 100, rsaMinBits: 3072 });
  const ed = keyPolicy({ keys: { types: ["ed25519"], require_passphrase: false, min_kdf_rounds: 16 } });
  assert.deepEqual(ed, { keyTypes: ["ed25519"], requirePassphrase: false, minKdfRounds: 16 });
});

test("11.2 the policy copies the list of types: a change of the copy does not change the session", () => {
  const s = { keys: { types: ["ed25519"], require_passphrase: true, min_kdf_rounds: 100 } };
  keyPolicy(s).keyTypes.push("rsa");
  assert.deepEqual(s.keys.types, ["ed25519"]);
});
