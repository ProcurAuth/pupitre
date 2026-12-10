// SPDX-License-Identifier: MIT OR Apache-2.0
// Extension of the fake API for the key block, the keys dialog and the relay of the page (5.22, 5.24, 11).
//
// It adds:
//   POST /api/runs/{r}/signer    the long poll of the page relay (5.22). The fake checks the channel and each reply.
//   GET  /api/seal-key           the seal key of the runner node (5.24). The fake opens the sealed blob of a run request (11.11).
// and these test-only routes under `/api/relay-test/`. The page never calls them:
//   POST /api/relay-test/request    put one sign request in the relay of a run, in the form `form`
//   POST /api/relay-test/flood      put many good sign requests in the relay of a run
//   GET  /api/relay-test/relay      the polls, the replies and the opened vault password of a run
//   POST /api/relay-test/config     the timings of the relay (`hold_ms`, `detach_ms`, `grace_ms`), `force_detached`, `run_step_ms`, `limits` and the key policy of the session
//   POST /api/relay-test/rotate     make another seal key (the next run request with the old key id gives `seal_key_changed`)
//
// The keys of the server store get real blobs (11.5) with the passphrase `x`, so that the page can open them. A run waits while its
// relay is `detached` or while a sign request is open: the fake freezes the output of the run. A relay that stays `detached` for
// the grace ends the run with the reason `signer_lost` (4.24).
import crypto from 'node:crypto';
import { ApiError } from '../errors.mjs';
import { kb, POLICY, userauthData, verifySshSignature, makeKey, blobOfLine, fromB64Text, enc } from '../../keybox/helpers.mjs';
import { canonicalJson } from '../../../../web/js/lib/keybox/seal.js';

const sha = (b) => crypto.createHash('sha256').update(b).digest();
const OPEN_PASSPHRASE = 'x';
const FAST = { m: 19456, t: 2, p: 1 };

/** A real stored key (11.5) of the fake: the passphrase is `x`. */
async function realStoredKey(name, createdAt) {
  const { parseKey, openKey, publicKeyLine, fingerprint } = await kb('openssh.js');
  const { makeStoredKey } = await kb('key_vault.js');
  const made = makeKey({ type: 'ed25519', cipher: 'none' });
  const parsed = parseKey(made.text, POLICY);
  const opened = await openKey(parsed, null);
  const out = await makeStoredKey(opened, { name, passphrase: OPEN_PASSPHRASE, createdAt, params: FAST });
  void publicKeyLine; void fingerprint;
  return { type: out.type, public_key: out.publicKey, fingerprint: out.fingerprint, blob: Buffer.from(out.blob) };
}

/** The data of a sign request, in the form `form` (11.9). `blob` is the public key blob of the run. */
function dataOf(form, { blob, user, algorithm = 'ssh-ed25519', other }) {
  const base = { user, algorithm, blob, sessionId: new Uint8Array(crypto.randomBytes(32)) };
  switch (form) {
    case 'good': return userauthData(base);
    case 'wrong_user': return userauthData({ ...base, user: 'root' });
    case 'wrong_key': return userauthData({ ...base, blob: other });
    case 'raw': return new Uint8Array(crypto.randomBytes(32));
    case 'short_h': return userauthData({ ...base, sessionId: new Uint8Array(16).fill(7) });
    case 'other_service': return userauthData({ ...base, service: 'ssh-userauth' });
    case 'bad_method': return userauthData({ ...base, method: 'password' });
    case 'false_flag': return userauthData({ ...base, flag: 0 });
    case 'extra_byte': return userauthData({ ...base, extra: new Uint8Array([0]) });
    case 'ssh_rsa': return userauthData({ ...base, algorithm: 'ssh-rsa' });
    case 'same_h': return userauthData({ user, algorithm, blob });
    case 'garbage_b64': return null;
    default: throw new ApiError(400, 'bad_request');
  }
}

export default async function (fake) {
  const storeKeys = [];
  for (const name of ['ops-ed25519']) storeKeys.push([name, await realStoredKey(name, Math.floor(Date.parse('2026-12-08T10:00:00Z') / 1000))]);
  const wrongBlob = blobOfLine(makeKey({ type: 'ed25519', cipher: 'none' }).publicKey);

  // The seal key of the runner node.
  const seal = {};
  const makeSeal = () => {
    const pair = crypto.generateKeyPairSync('x25519');
    seal.priv = pair.privateKey;
    seal.pub = Buffer.from(pair.publicKey.export({ type: 'spki', format: 'der' }).subarray(-32));
    seal.id = crypto.randomBytes(6).toString('hex');
    fake.hooks.sealKeyId = seal.id;
  };
  makeSeal();

  // `clear_problems`: the files of the volume have no problem, so that the pair with a vault password can start a run.
  const flags = { clear_problems: false, force_detached: false };
  const defaults = {};
  const timing = { hold_ms: 25000, detach_ms: 40000, grace_ms: 300000 };

  /** The relay of a run: the open requests, the replies, the poller. It lives in the state, so each variant starts clean. */
  const relayOf = (st, run) => {
    if (!st.f5) st.f5 = new Map();
    let r = st.f5.get(run.id);
    if (!r) {
      r = { nextN: 1, requests: [], replies: new Map(), poller: null, polls: 0, lastPoll: Date.now(), vault: null, frozen: false };
      st.f5.set(run.id, r);
    }
    return r;
  };

  // Patch each rebuilt state: the real keys, and the wrappers that make a run wait for its relay.
  let current = null;
  Object.defineProperty(fake.hooks, 'state', {
    configurable: true, enumerable: true,
    get: () => current,
    set(st) {
      current = st;
      for (const [name, real] of storeKeys) {
        const k = st.keys.get(name);
        if (k) Object.assign(k, real);
      }
      if (flags.clear_problems) for (const k of Object.keys(st.D.problems)) st.D.problems[k] = [];
      wrap(st);
    },
  });

  const dueOf = (st, run) => {
    const tl = st.runs_.ensureTimeline(run);
    const ms = st.config.run_step_ms;
    const el = st.now() - Date.parse(run.created_at) - ms;
    return Math.max(0, Math.min(tl.items.length, Math.floor(el / ms) + 1));
  };

  /** One step of the life of the relay of a run: freeze and unfreeze the output, end the run after the grace. */
  function tick(st, run) {
    if (!run.live_key || run.final || !run.channel_hash) return;
    const r = relayOf(st, run);
    if (r.external) return;
    const late = Date.now() - r.lastPoll;
    const open = r.requests.some((q) => !r.replies.has(q.n));
    const wait = open || late > timing.detach_ms;
    if (wait && !run.frozen) {
      run.frozen = true; run.f5frozen = true;
      run.dueCount = Math.max(1, dueOf(st, run));
    } else if (!wait && run.f5frozen) {
      run.frozen = false; run.f5frozen = false;
    }
    if (late > timing.detach_ms + timing.grace_ms) {
      run.f5frozen = false; run.frozen = false;
      st.runs_.cancel(run);
      run.reason = 'signer_lost';
    }
  }

  function wrap(st) {
    const runs = st.runs_;
    if (runs.f5wrapped) return;
    runs.f5wrapped = true;
    for (const name of ['record', 'events', 'output', 'summary']) {
      const orig = runs[name];
      runs[name] = (run, ...args) => { tick(st, run); return orig(run, ...args); };
    }
    const record = runs.record;
    runs.record = (run) => {
      const rec = record(run);
      if (run.live_key && !run.final && run.channel_hash) {
        const r = relayOf(st, run);
        const late = Date.now() - r.lastPoll;
        if (late > timing.detach_ms || flags.force_detached) {
          rec.relay = { state: 'detached', stop_at: new Date(st.now() + Math.max(0, r.lastPoll + timing.detach_ms + timing.grace_ms - Date.now())).toISOString() };
        } else rec.relay = { state: 'attached' };
      }
      return rec;
    };
    const start = runs.start;
    runs.start = (body) => {
      const out = start(body);
      if (body.channel_hash) relayOf(st, out.run);
      if (body.sealed) openSealed(st, out.run, body);
      return out;
    };
  }

  /** Open the sealed vault password of a run request, as the runner node does (11.11, 4.9). The AAD is made here, from the spec. */
  function openSealed(st, run, body) {
    const r = relayOf(st, run);
    try {
      const members = { channel_hash: body.channel_hash, hosts: body.hosts, inventory: body.inventory, mode: body.mode, playbook: body.playbook, seal_key_id: body.sealed.key_id, vars: body.vars };
      if (body.key) members.key = { type: body.key.type, public_key: body.key.public_key, place: body.key.place };
      for (const k of Object.keys(members)) if (members[k] === undefined) delete members[k];
      const aad = sha(Buffer.from(canonicalJson(members), 'utf8'));
      const epk = Buffer.from(body.sealed.epk, 'base64');
      const epkKey = crypto.createPublicKey({ key: Buffer.concat([Buffer.from('302a300506032b656e032100', 'hex'), epk]), format: 'der', type: 'spki' });
      const ss = crypto.diffieHellman({ privateKey: seal.priv, publicKey: epkKey });
      const key = Buffer.from(crypto.hkdfSync('sha256', ss, Buffer.concat([epk, seal.pub]), 'pupitre-seal-v1', 32));
      const raw = Buffer.from(body.sealed.ciphertext, 'base64');
      const d = crypto.createDecipheriv('aes-256-gcm', key, Buffer.from(body.sealed.nonce, 'base64'));
      d.setAAD(aad);
      d.setAuthTag(raw.subarray(raw.length - 16));
      r.vault = { ok: true, password: Buffer.concat([d.update(raw.subarray(0, raw.length - 16)), d.final()]).toString('utf8') };
    } catch (e) {
      r.vault = { ok: false, password: null, why: String(e.message) };
    }
  }

  // ---- the seal key -------------------------------------------------------------------------------------------------
  fake.route('GET', '/api/seal-key', () => ({ body: { key_id: seal.id, public_key: seal.pub.toString('base64'), algorithm: 'x25519-hkdf-sha256-aes256gcm' } }), { runner: true });

  // ---- the signer route ---------------------------------------------------------------------------------------------
  fake.route('POST', '/api/runs/{r}/signer', async (ctx) => {
    const { body, state: st } = ctx;
    const run = st.runs.get(ctx.params.r);
    if (!run) throw new ApiError(404, 'not_found');
    if (typeof body.channel !== 'string' || !Number.isInteger(body.after) || body.after < 0 || !Array.isArray(body.replies) || Object.keys(body).length !== 3) throw new ApiError(400, 'bad_request');
    if (!run.channel_hash || !/^[A-Za-z0-9+/]+={0,2}$/.test(body.channel) || sha(Buffer.from(body.channel, 'base64')).toString('hex') !== run.channel_hash) throw new ApiError(403, 'wrong_channel');
    tick(st, run);
    if (run.final && body.replies.length) throw new ApiError(409, 'run_finished');
    const r = relayOf(st, run);
    r.polls += 1;
    r.lastPoll = Date.now();
    for (const reply of body.replies) {
      if (!reply || !Number.isInteger(reply.n) || !r.requests.some((q) => q.n === reply.n)) throw new ApiError(400, 'bad_request');
      if (r.replies.has(reply.n)) continue;
      const q = r.requests.find((x) => x.n === reply.n);
      if (typeof reply.signature === 'string') {
        const blob = Buffer.from(String(run.key.public_key).split(' ')[1], 'base64');
        const valid = verifySshSignature(new Uint8Array(blob), Buffer.from(q.data, 'base64'), Buffer.from(reply.signature, 'base64'), crypto);
        r.replies.set(reply.n, { n: reply.n, signature: reply.signature, valid });
      } else if (typeof reply.refused === 'string') r.replies.set(reply.n, { n: reply.n, refused: reply.refused });
      else throw new ApiError(400, 'bad_request');
    }
    if (run.final) return { body: { state: 'done', requests: [] } };
    // A second poll with the same channel ends the first one.
    if (r.poller) r.poller.finish();
    const open = () => r.requests.filter((q) => (q.n > body.after) || (q.force && !r.replies.has(q.n))).map(({ n, host, user, algorithm, data }) => ({ n, host, user, algorithm, data }));
    if (open().length) return { body: { state: 'attached', requests: open() } };
    const watchRef = {};
    const answer = await new Promise((resolve) => {
      const poller = {
        finish: () => { clearTimeout(timer); clearInterval(watchRef.t); if (r.poller === poller) r.poller = null; resolve({ state: 'attached', requests: open() }); },
      };
      const timer = setTimeout(poller.finish, timing.hold_ms);
      const watch = watchRef.t = setInterval(() => { tick(st, run); if (run.final) poller.finish(); }, 250);
      ctx.res.on('close', () => clearInterval(watch));
      r.poller = poller;
      r.wake = () => { if (open().length) poller.finish(); };
      ctx.res.on('close', () => { clearTimeout(timer); if (r.poller === poller) r.poller = null; });
    });
    tick(st, run);
    if (run.final) return { body: { state: 'done', requests: [] } };
    return { body: answer };
  }, { runner: true });

  // ---- the test-only routes -----------------------------------------------------------------------------------------
  fake.route('POST', '/api/relay-test/request', (ctx) => {
    const { body, state: st } = ctx;
    const run = st.runs.get(body.run);
    if (!run) throw new ApiError(404, 'not_found');
    const r = relayOf(st, run);
    const inv = Object.entries(st.runs_.record(run).users || {});
    const user = body.user || (inv.find(([h]) => h === body.host) || inv[0] || [null, 'deploy'])[1];
    const algorithm = body.algorithm || 'ssh-ed25519';
    const blob = new Uint8Array(Buffer.from(String(run.key.public_key).split(' ')[1], 'base64'));
    const data = dataOf(body.form || 'good', { blob, user, algorithm, other: new Uint8Array(wrongBlob) });
    const n = Number.isInteger(body.n) ? body.n : r.nextN;
    if (!Number.isInteger(body.n)) r.nextN += 1;
    const encoded = data === null ? '%%%not-base64%%%' : Buffer.from(data).toString('base64');
    r.requests.push({ n, host: body.host, user, algorithm, data: encoded, form: body.form || 'good', force: body.force === true });
    if (r.wake) r.wake();
    return { body: { n } };
  });
  fake.route('POST', '/api/relay-test/flood', (ctx) => {
    const { body, state: st } = ctx;
    const run = st.runs.get(body.run);
    if (!run) throw new ApiError(404, 'not_found');
    const r = relayOf(st, run);
    const user = Object.values(st.runs_.record(run).users || {})[0] || 'deploy';
    const blob = new Uint8Array(Buffer.from(String(run.key.public_key).split(' ')[1], 'base64'));
    const first = r.nextN;
    for (let i = 0; i < body.count; i++) {
      const data = Buffer.from(userauthData({ user, blob, algorithm: 'ssh-ed25519', sessionId: new Uint8Array(crypto.randomBytes(32)) })).toString('base64');
      r.requests.push({ n: r.nextN++, host: body.host, user, algorithm: 'ssh-ed25519', data, form: 'good' });
    }
    if (r.wake) r.wake();
    return { body: { first, last: r.nextN - 1 } };
  });
  fake.route('GET', '/api/relay-test/relay', (ctx) => {
    const run = ctx.state.runs.get(ctx.query.run);
    if (!run) throw new ApiError(404, 'not_found');
    const r = relayOf(ctx.state, run);
    return { body: { polls: r.polls, replies: [...r.replies.values()], requests: r.requests.map((q) => q.n), open: r.requests.filter((q) => !r.replies.has(q.n)).map((q) => q.n), vault: r.vault, seal_key_id: seal.id } };
  }, { query: { required: ['run'] } });
  fake.route('POST', '/api/relay-test/config', (ctx) => {
    const b = ctx.body;
    if (defaults.step === undefined) defaults.step = ctx.config.run_step_ms;
    if (b.reset) ctx.config.run_step_ms = defaults.step;
    for (const k of ['hold_ms', 'detach_ms', 'grace_ms']) if (Number.isInteger(b[k])) timing[k] = b[k];
    if (Number.isInteger(b.run_step_ms)) ctx.config.run_step_ms = b.run_step_ms;
    if (b.limits) Object.assign(ctx.config.limits, b.limits);
    if (b.reset) ctx.config.limits.max_signatures_per_host = 8;
    if (typeof b.clear_problems === 'boolean') {
      flags.clear_problems = b.clear_problems;
      if (b.clear_problems && current) for (const k of Object.keys(current.D.problems)) current.D.problems[k] = [];
    }
    if (b.reset) flags.clear_problems = false;
    // `force_detached`: the run record says `detached` (5.19) while the page polls. It tests the band of 12.10 for a page that polls.
    if (typeof b.force_detached === 'boolean') flags.force_detached = b.force_detached;
    if (b.reset) flags.force_detached = false;
    if (b.reset) Object.assign(timing, { hold_ms: 25000, detach_ms: 40000, grace_ms: 300000 });
    if (b.keys) Object.assign(ctx.config.keys, b.keys);
    if (b.keys_reset) Object.assign(ctx.config.keys, { types: ['ed25519', 'rsa'], rsa_min_bits: 3072, require_passphrase: true, min_kdf_rounds: 100, server_store: true, browser_store: true, stored_max_age_s: 2592000 });
    return { body: { timing, keys: ctx.config.keys } };
  });
  fake.route('POST', '/api/relay-test/rotate', () => { makeSeal(); return { body: { key_id: seal.id } }; });
  void enc; void fromB64Text;
}
