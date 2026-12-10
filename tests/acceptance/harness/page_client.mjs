// SPDX-License-Identifier: MIT OR Apache-2.0
// The page client of the acceptance tests (8.12, 11.16).
//
// This process does what the page does, with the real modules of the page: it unlocks a test key in the key service of
// `web/js/lib/keybox/key_worker.js`, it seals the vault password with `seal.js` (11.11), and it runs the relay loop of
// `relay.js` (11.8). The key service applies the checks of 11.9 and the caps of 11.10 to each sign request. So the
// acceptance tests use the same code as the browser, and no second copy of the crypto exists.
//
// The Python harness starts this file in the page image (`scripts/page.sh`, Node 22). It talks with JSON lines:
// one request on the standard input, one answer on the standard output. An answer has the `id` of its request.
// A line without `id` is an event. The process reads no environment variable and no file except the modules of the page.
//
//   request                                                     answer fields
//   {id, op: "ping"}                                            (none)
//   {id, op: "unlock", text, passphrase, policy, store?}        handle, type, publicKey, fingerprint, hasPassphrase, blob (with `store`)
//   {id, op: "unlock", source: "stored", blob, name, passphrase, policy}   the same, for a stored key (11.5)
//   {id, op: "channel"}                                         channel (base64, 32 bytes), channel_hash (64 hex characters)
//   {id, op: "seal", password, seal_key, run}                   sealed ({key_id, epk, nonce, ciphertext})
//   {id, op: "start_relay", base, run, channel, handle, hosts, users, max_signatures, max_per_host, after,
//        sign_delay_ms, hold}                                   (none)
//   {id, op: "hold", run, on}                                   (none): hold or release the signatures of a run
//   {id, op: "stop_relay", run, reason}                         (none)
//   {id, op: "status", run}                                     state, running, after, reason, held, signed, refused
//   {id, op: "counts", run}                                     total, perHost, lastN
//   {id, op: "exit"}                                            (none), then the process ends
//
// Events: {event: "reply", run, n, host, refused?}, {event: "state", run, state}, {event: "stopped", run, reason}.

import readline from "node:readline";
import path from "node:path";
import { fileURLToPath } from "node:url";

const here = path.dirname(fileURLToPath(import.meta.url));
const keybox = (name) => import(path.join(here, "..", "..", "..", "web", "js", "lib", "keybox", name));

const { createKeyService } = await keybox("key_worker.js");
const { createRelay } = await keybox("relay.js");
const { sealSecret } = await keybox("seal.js");
const { sha256, toBase64, toHex } = await keybox("wire.js");

const service = createKeyService();
let nextId = 0;
const call = async (op, fields) => {
  const answer = await service.handle({ id: ++nextId, op, ...fields });
  if (!answer.ok) throw Object.assign(new Error(answer.message), { code: answer.code });
  const { id, ok, ...rest } = answer;
  void id;
  void ok;
  return rest;
};

// The runs of this process: id -> {relay, held, gate, signed, refused}.
const runs = new Map();

const send = (value) => process.stdout.write(JSON.stringify(value) + "\n");
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

/** The `post` function of the relay: one call of the signer route (5.22). An error answer has the `code` of 5.4. */
function makePost(base, run) {
  return async (body, signal) => {
    let response;
    try {
      response = await fetch(`${base}api/runs/${run}/signer`, {
        method: "POST", headers: { "Content-Type": "application/json", Accept: "application/json" }, body: JSON.stringify(body), signal,
      });
    } catch (error) {
      throw Object.assign(new Error(String(error && error.message)), { code: "network_error" });
    }
    let parsed = null;
    try {
      parsed = await response.json();
    } catch {
      parsed = null;
    }
    if (!response.ok) {
      throw Object.assign(new Error((parsed && parsed.message) || `HTTP ${response.status}`), {
        code: (parsed && parsed.error) || "bad_answer", status: response.status,
      });
    }
    return parsed;
  };
}

async function startRelay(msg) {
  const { base, run, channel, handle } = msg;
  if (runs.has(run)) throw Object.assign(new Error("the run has a relay already"), { code: "already_started" });
  if (!base.endsWith("/")) throw Object.assign(new Error("the base ends with /"), { code: "invalid_message" });
  await call("register_run", { handle, runId: run, hosts: msg.hosts, users: msg.users, maxSignatures: msg.max_signatures, maxPerHost: msg.max_per_host });
  const entry = { relay: null, held: !!msg.hold, gate: null, release: null, signed: 0, refused: 0, waiting: 0, delay: msg.sign_delay_ms || 0 };
  const wait = () => new Promise((resolve) => {
    entry.release = resolve;
  });
  entry.relay = createRelay({
    runId: run, channel, after: msg.after || 0, post: makePost(base, run),
    sign: async ({ n, host, data }) => {
      entry.waiting += 1; // a request that the page holds back: the scenarios read the count
      try {
        while (entry.held) await wait();
        if (entry.delay > 0) await sleep(entry.delay);
      } finally {
        entry.waiting -= 1;
      }
      const result = await call("sign", { runId: run, n, host, data });
      if (typeof result.signature === "string") entry.signed += 1;
      else entry.refused += 1;
      send({ event: "reply", run, n, host, refused: result.refused });
      return result;
    },
    onEvent: (event) => {
      if (event.type === "state") send({ event: "state", run, state: event.state });
      if (event.type === "stopped") send({ event: "stopped", run, reason: event.reason });
    },
  });
  runs.set(run, entry);
  entry.relay.start();
  return {};
}

const operations = {
  ping: async () => ({}),
  unlock: async (msg) => {
    // The blob of a stored key crosses the line protocol as base64 text, as it crosses the API (5.25).
    const blob = typeof msg.blob === "string" ? new Uint8Array(Buffer.from(msg.blob, "base64")) : undefined;
    const reply = await call("unlock", {
      source: msg.source || "file", text: msg.text, blob, name: msg.name, passphrase: msg.passphrase, policy: msg.policy, store: msg.store,
    });
    return reply.blob ? { ...reply, blob: toBase64(reply.blob) } : reply;
  },
  channel: async () => {
    const bytes = globalThis.crypto.getRandomValues(new Uint8Array(32));
    return { channel: toBase64(bytes), channel_hash: toHex(await sha256(bytes)) };
  },
  seal: async (msg) => ({ sealed: await sealSecret(msg.password, msg.seal_key, msg.run) }),
  start_relay: startRelay,
  hold: async (msg) => {
    const entry = runs.get(msg.run);
    if (!entry) throw Object.assign(new Error("unknown run"), { code: "unknown_run" });
    entry.held = !!msg.on;
    if (!entry.held && entry.release) entry.release();
    return {};
  },
  stop_relay: async (msg) => {
    const entry = runs.get(msg.run);
    if (!entry) throw Object.assign(new Error("unknown run"), { code: "unknown_run" });
    entry.held = false;
    if (entry.release) entry.release();
    entry.relay.stop(msg.reason || "stopped");
    return {};
  },
  status: async (msg) => {
    const entry = runs.get(msg.run);
    if (!entry) throw Object.assign(new Error("unknown run"), { code: "unknown_run" });
    const s = entry.relay.status();
    return { state: s.state, running: s.running, after: s.after, reason: s.reason, held: entry.held, waiting: entry.waiting, signed: entry.signed, refused: entry.refused };
  },
  counts: async (msg) => call("counts", { runId: msg.run }),
  exit: async () => ({ exit: true }),
};

const input = readline.createInterface({ input: process.stdin });
let chain = Promise.resolve();
input.on("line", (line) => {
  // The requests run in order, but a request that waits (none does) never blocks the reading.
  chain = chain.then(async () => {
    let msg;
    try {
      msg = JSON.parse(line);
    } catch {
      send({ id: null, ok: false, code: "bad_json", message: "The line is not JSON." });
      return;
    }
    const id = msg.id;
    try {
      const op = Object.prototype.hasOwnProperty.call(operations, msg.op) ? operations[msg.op] : null;
      if (!op) throw Object.assign(new Error("unknown operation"), { code: "invalid_message" });
      const result = await op(msg);
      send({ id, ok: true, ...result });
      if (result.exit) process.exit(0);
    } catch (error) {
      send({ id, ok: false, code: (error && error.code) || "internal", message: String((error && error.message) || error) });
    }
  });
});
input.on("close", () => process.exit(0));
