// The client of the key worker (11.4). One module worker holds each unlocked key, the ledger of 11.9 and the caps of 11.10.
// The main thread never holds a private value and never gets the `CryptoKey`: it gets a random handle.
//
//   keyService()        the worker, as an object with call(op, fields)
//   keyPolicy(session)  the policy that the worker reads (5.8)
//   cryptoReady()       true when the page can use WebCrypto (11.14)
//
// `call` gives the fields of the answer, or throws an Error with `code` and `message` of the worker.

import { assetUrl, session } from "../session.js";

/** True when `crypto.subtle` exists. It exists only in a secure context: HTTPS, or localhost (11.14). */
export function cryptoReady() {
  return !!(globalThis.crypto && globalThis.crypto.subtle && typeof globalThis.Worker === "function");
}

/** The policy of the worker, from the session answer (5.8). */
export function keyPolicy(s = session()) {
  const k = s.keys;
  const policy = { keyTypes: k.types.slice(), requirePassphrase: k.require_passphrase, minKdfRounds: k.min_kdf_rounds };
  if (k.types.includes("rsa")) policy.rsaMinBits = k.rsa_min_bits;
  return policy;
}

/** The error of an answer with `ok: false`. */
export class KeyError extends Error {
  constructor(code, message) {
    super(message);
    this.name = "KeyError";
    this.code = code;
  }
}

/** Make a service on a `send(message) -> Promise<answer>` function. `keyService` uses the worker; the tests give another `send`. */
export function makeService(send) {
  let next = 0;
  return {
    async call(op, fields = {}) {
      next += 1;
      const answer = await send({ id: next, op, ...fields });
      if (!answer || answer.ok !== true) throw new KeyError(answer ? answer.code : "internal", answer ? answer.message : "The key operation failed.");
      const { id, ok, ...rest } = answer;
      void id;
      void ok;
      return rest;
    },
  };
}

let service = null;

function workerSend() {
  const worker = new Worker(assetUrl("js/lib/keybox/key_worker.js"), { type: "module" });
  const pending = new Map();
  worker.onmessage = (event) => {
    const reply = event.data;
    const resolve = reply && pending.get(reply.id);
    if (resolve) {
      pending.delete(reply.id);
      resolve(reply);
    }
  };
  worker.onerror = () => {
    for (const resolve of pending.values()) resolve({ ok: false, code: "worker_failed", message: "The key worker failed." });
    pending.clear();
  };
  return (message) => new Promise((resolve) => {
    pending.set(message.id, resolve);
    worker.postMessage(message);
  });
}

/** The one worker of the page. It starts at the first call. */
export function keyService() {
  if (!service) service = makeService(workerSend());
  return service;
}
