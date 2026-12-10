// SPDX-License-Identifier: MIT OR Apache-2.0
// The module worker of the page key (11.4). It does the slow work and it holds the key.
//
// The main thread starts it with `new Worker(url, {type: "module"})` and talks to it with messages. A message is
// `{id, op, ...}`. The answer is `{id, ok: true, ...}` or `{id, ok: false, code, message}`.
//
//   op            fields                                                           answer fields
//   inspect       text, policy                                                     type, hasPassphrase, rounds, publicKey, fingerprint
//   unlock        source ("file" or "stored"), text or blob, name (stored),        handle, type, publicKey, fingerprint, comment,
//                 passphrase, policy, store ({name, createdAt}, optional)          hasPassphrase, blob (only with `store`)
//   register_run  handle, runId, hosts, users, maxSignatures, maxPerHost           (none)
//   sign          runId, n, host, data (base64)                                    signature (base64) or refused (a code of 11.9)
//   counts        runId                                                            total, runCap, hostCap, perHost, lastN
//   drop_run      runId                                                            (none)
//   drop          handle                                                           (none)
//
// The key, the passphrase after use, the ledger of 11.9 and the caps of 11.10 stay in `createKeyService`. No global
// variable holds them, and the main thread gets only a random handle.

import { fingerprint, openKey, parseKey, publicKeyLine, wipe, KEY_TYPES } from "./openssh.js";
import { makeStoredKey, openStoredKey } from "./key_vault.js";
import { SignLedger, importSigningKeys, signData } from "./ssh_sig.js";
import { KeyboxError, fromBase64, toBase64, toHex, utf8, zero } from "./wire.js";

function fail(code, message) {
  return new KeyboxError(code, message);
}

/** Check the policy that the page reads from the session answer (5.8). The worker never takes a value that it cannot read. */
function readPolicy(p) {
  const ok = p && typeof p === "object" && Array.isArray(p.keyTypes) && p.keyTypes.length >= 1 && p.keyTypes.length <= 4
    && p.keyTypes.every((t) => KEY_TYPES.includes(t)) && new Set(p.keyTypes).size === p.keyTypes.length
    && typeof p.requirePassphrase === "boolean" && Number.isInteger(p.minKdfRounds) && p.minKdfRounds >= 16 && p.minKdfRounds <= 1024
    && (!p.keyTypes.includes("rsa") || (Number.isInteger(p.rsaMinBits) && p.rsaMinBits >= 2048 && p.rsaMinBits <= 4096));
  if (!ok) throw fail("invalid_policy", "The key policy is not valid.");
  return {
    keyTypes: p.keyTypes.slice(), rsaMinBits: p.keyTypes.includes("rsa") ? p.rsaMinBits : 4096,
    requirePassphrase: p.requirePassphrase, minKdfRounds: p.minKdfRounds,
  };
}

/**
 * The state and the operations of the worker. The tests call it without a worker.
 * `options` is passed to the ledger (`now`, `sleep`) for the tests.
 */
export function createKeyService(options = {}) {
  const ledger = new SignLedger(options);
  const handles = new Map(); // handle -> {signer, type, publicBlob}
  const runs = new Map(); // runId -> handle
  let queue = Promise.resolve();

  function newHandle() {
    return toHex(globalThis.crypto.getRandomValues(new Uint8Array(16)));
  }

  async function inspect(msg) {
    const parsed = parseKey(msg.text, readPolicy(msg.policy));
    return {
      type: parsed.pub.type, hasPassphrase: parsed.hasPassphrase, rounds: parsed.container.rounds,
      publicKey: publicKeyLine(parsed.publicBlob), fingerprint: await fingerprint(parsed.publicBlob),
    };
  }

  async function unlock(msg) {
    const policy = readPolicy(msg.policy);
    if (typeof msg.passphrase !== "string") throw fail("invalid_message", "The passphrase is missing.");
    let opened;
    if (msg.source === "file") {
      const parsed = parseKey(msg.text, policy);
      const pass = utf8(msg.passphrase);
      try {
        opened = await openKey(parsed, parsed.hasPassphrase ? pass : null);
      } finally {
        zero(pass);
      }
      opened.hasPassphrase = parsed.hasPassphrase;
    } else if (msg.source === "stored") {
      opened = await openStoredKey(msg.blob, msg.passphrase, msg.name, policy);
      opened.hasPassphrase = true;
    } else {
      throw fail("invalid_message", "The source of the key is not valid.");
    }
    try {
      const out = {
        type: opened.pub.type, publicKey: publicKeyLine(opened.publicBlob), fingerprint: await fingerprint(opened.publicBlob),
        comment: opened.comment, hasPassphrase: opened.hasPassphrase,
      };
      if (msg.store) {
        if (!opened.hasPassphrase) throw fail("no_passphrase_to_store", "A key without a passphrase cannot be stored.");
        const made = await makeStoredKey(opened, { name: msg.store.name, passphrase: msg.passphrase, createdAt: msg.store.createdAt });
        out.blob = made.blob;
      }
      const signer = await importSigningKeys(opened);
      const handle = newHandle();
      handles.set(handle, { signer, type: opened.pub.type, publicBlob: opened.publicBlob.slice() });
      out.handle = handle;
      return out;
    } finally {
      wipe(opened);
    }
  }

  function registerRun(msg) {
    const h = handles.get(msg.handle);
    if (!h) throw fail("unknown_handle", "The key is not unlocked.");
    if (!Number.isInteger(msg.maxSignatures) || msg.maxSignatures < 1 || !Number.isInteger(msg.maxPerHost) || msg.maxPerHost < 1) {
      throw fail("invalid_message", "The caps of the run are not valid.");
    }
    ledger.registerRun(msg.runId, {
      hosts: msg.hosts, users: msg.users, maxSignatures: msg.maxSignatures, maxPerHost: msg.maxPerHost,
      keyType: h.type, publicBlob: h.publicBlob,
    });
    runs.set(msg.runId, msg.handle);
    return {};
  }

  async function signNow(msg) {
    let data;
    try {
      data = fromBase64(msg.data);
    } catch {
      return { refused: "not_userauth" };
    }
    const verdict = ledger.check(msg.runId, { n: msg.n, host: msg.host, data });
    if (!verdict.ok) return { refused: verdict.code };
    const h = handles.get(runs.get(msg.runId));
    if (!h) return { refused: "unknown_run" };
    await ledger.rateSlot();
    return { signature: toBase64(await signData(h.signer, verdict.algorithm, data)) };
  }

  function sign(msg) {
    // One signature at a time, in the order of the messages, so the order of `n` holds.
    const result = queue.then(() => signNow(msg));
    queue = result.catch(() => {});
    return result;
  }

  function counts(msg) {
    const c = ledger.counts(msg.runId);
    if (!c) throw fail("unknown_run", "The run is not known.");
    return c;
  }

  function dropRun(msg) {
    ledger.dropRun(msg.runId);
    runs.delete(msg.runId);
    return {};
  }

  function drop(msg) {
    handles.delete(msg.handle);
    for (const [runId, handle] of [...runs]) {
      if (handle === msg.handle) {
        ledger.dropRun(runId);
        runs.delete(runId);
      }
    }
    return {};
  }

  const ops = { inspect, unlock, register_run: registerRun, sign, counts, drop_run: dropRun, drop };

  /** Handle one message. It never throws: an error is an answer with `ok: false`. */
  async function handle(msg) {
    const id = msg && msg.id;
    try {
      const op = msg && Object.prototype.hasOwnProperty.call(ops, msg.op) ? ops[msg.op] : null;
      if (!op) throw fail("invalid_message", "The operation is not known.");
      return { id, ok: true, ...(await op(msg)) };
    } catch (err) {
      if (err instanceof KeyboxError) return { id, ok: false, code: err.code, message: err.message };
      return { id, ok: false, code: "internal", message: "The key operation failed." };
    }
  }

  return { handle };
}

// In a worker, answer the messages. In another context (the tests, the main thread) this file only exports the service.
if (typeof WorkerGlobalScope !== "undefined" && typeof self !== "undefined" && self instanceof WorkerGlobalScope) {
  const service = createKeyService();
  self.onmessage = async (event) => {
    const reply = await service.handle(event.data);
    self.postMessage(reply);
  };
}
