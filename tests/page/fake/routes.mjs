// SPDX-License-Identifier: MIT OR Apache-2.0
// The route table of the fake API (5.7). Each route has a handler that reads `ctx` and gives `{status, body, headers}`.
// Not here: the signer route (5.22) and the seal key (5.24). The extension `ext/13_relay.mjs` adds them.
import crypto from 'node:crypto';
import { ApiError } from './errors.mjs';
import * as dom from './domain.mjs';
import { checkBlob, fingerprint, parsePublicKey } from './sshkey.mjs';

const SIZE = { 'application/json': 0 };
void SIZE;

// ---- helpers ----------------------------------------------------------------------------------------------------

/** Check the shape of a body: `spec` maps a member to a type name, `?` at the end of the name makes it optional. */
function shape(body, spec) {
  const names = new Set();
  for (const [k0, type] of Object.entries(spec)) {
    const opt = k0.endsWith('?'); const k = opt ? k0.slice(0, -1) : k0; names.add(k);
    if (!(k in body)) { if (opt) continue; throw new ApiError(400, 'bad_request'); }
    if (!isType(body[k], type)) throw new ApiError(400, 'bad_request');
  }
  for (const k of Object.keys(body)) if (!names.has(k)) throw new ApiError(400, 'bad_request');
}
function isType(v, type) {
  if (typeof type === 'function') return type(v);
  if (type === 'string') return typeof v === 'string';
  if (type === 'object') return v && typeof v === 'object' && !Array.isArray(v);
  if (type === 'strings') return Array.isArray(v) && v.every(x => typeof x === 'string');
  throw new Error('unknown type ' + type);
}
const isVars = v => Array.isArray(v) && v.every(x => x && typeof x === 'object' && !Array.isArray(x) && typeof x.name === 'string' && 'value' in x && Object.keys(x).length === 2);

/** An integer query parameter in `[min, max]`. */
function intQ(q, name, min, max, dflt) {
  if (!(name in q)) return dflt;
  if (!/^(0|[1-9]\d{0,15})$/.test(q[name])) throw new ApiError(400, 'bad_request');
  const n = Number(q[name]);
  if (n < min || n > max) throw new ApiError(400, 'bad_request');
  return n;
}

const CURSOR_KEY = crypto.createHash('sha256').update('fake cursor key').digest();
const part = s => { const b = Buffer.from(s, 'utf8'); const l = Buffer.alloc(4); l.writeUInt32BE(b.length); return Buffer.concat([l, b]); };
const tagOf = (list, filter, body) => crypto.createHmac('sha256', CURSOR_KEY).update(Buffer.concat([part(list), part('open'), part(filter), part(body)])).digest();
function makeCursor(list, filter, run) {
  const body = `${list}\n${run.created_at}\n${run.id}`;
  return Buffer.concat([Buffer.from(body), tagOf(list, filter, body)]).toString('base64url');
}
function readCursor(text, list, filter) {
  if (text.length > 1400 || !/^[A-Za-z0-9_-]+$/.test(text)) throw new ApiError(400, 'bad_request');
  const raw = Buffer.from(text, 'base64url');
  if (raw.length <= 32) throw new ApiError(400, 'bad_request');
  const body = raw.subarray(0, raw.length - 32).toString('utf8'); const tag = raw.subarray(raw.length - 32);
  const want = tagOf(list, filter, body);
  if (!crypto.timingSafeEqual(tag, want)) throw new ApiError(400, 'bad_request');
  const [l, created_at, id] = body.split('\n');
  if (l !== list || !created_at || !id) throw new ApiError(400, 'bad_request');
  return { created_at, id };
}

const runOf = (ctx) => {
  const r = ctx.state.runs.get(ctx.params.r);
  if (!r) throw new ApiError(404, 'not_found');
  return r;
};

// ---- the routes -------------------------------------------------------------------------------------------------

function session(ctx) {
  const c = ctx.config; const st = ctx.state;
  const out = { version: c.version, build: ctx.fake.web ? ctx.fake.web.build : '000000000000', profile: c.profile, mode: c.mode, read_only: st.variant.read_only, now: st.iso() };
  if (!c.runner.enabled) { out.runner = { enabled: false }; }
  else {
    const r = c.runner;
    out.runner = { enabled: true, execute: r.execute, allow_apply: r.allow_apply, max_hosts: r.max_hosts, forks: r.forks, run_timeout_s: r.run_timeout_s, ssh_sign_timeout_s: r.ssh_sign_timeout_s, signer_lost_grace_s: r.signer_lost_grace_s };
  }
  const l = c.limits;
  out.limits = { max_file_bytes: l.max_file_bytes, max_run_vars: l.max_run_vars, max_run_value_bytes: l.max_run_value_bytes, max_run_vars_bytes: l.max_run_vars_bytes };
  if (c.runner.enabled && c.keys.server_store) out.limits.max_stored_keys = l.max_stored_keys;
  out.limits.max_signatures_per_host = l.max_signatures_per_host;
  if (c.runner.enabled) {
    const k = c.keys;
    out.keys = { types: k.types };
    if (k.types.includes('rsa')) out.keys.rsa_min_bits = k.rsa_min_bits;
    Object.assign(out.keys, { require_passphrase: k.require_passphrase, min_kdf_rounds: k.min_kdf_rounds, server_store: k.server_store, browser_store: k.browser_store });
    if (k.server_store || k.browser_store) out.keys.stored_max_age_s = k.stored_max_age_s;
  }
  return { body: out };
}

function pair(ctx) {
  shape(ctx.body, { inventory: 'string', playbook: 'string', 'hosts?': 'strings', 'vars?': isVars });
  return { body: dom.pair(ctx.state, ctx.body) };
}

function runsList(ctx) {
  const st = ctx.state; const q = ctx.query;
  const inv = dom.invName(st, q.inventory).toLowerCase(); const pb = dom.playbookOf(st, q.playbook);
  const limit = intQ(q, 'limit', 1, ctx.config.server.max_page_items, ctx.config.server.max_page_items);
  const filter = `${q.inventory}\n${q.playbook}`;
  let all = [...st.runs.values()].filter(r => r.inventory === inv && r.playbook === pb.path)
    .sort((a, b) => (a.created_at < b.created_at ? 1 : a.created_at > b.created_at ? -1 : a.id < b.id ? 1 : -1));
  if (q.after !== undefined) {
    const c = readCursor(q.after, 'runs', filter);
    all = all.filter(r => r.created_at < c.created_at || (r.created_at === c.created_at && r.id < c.id));
  }
  const page = all.slice(0, limit);
  const body = { items: page.map(r => st.runs_.summary(r)) };
  if (all.length > limit) body.next = makeCursor('runs', filter, page[page.length - 1]);
  body.now = st.iso();
  return { body };
}

function runEvents(ctx) {
  const run = runOf(ctx); const q = ctx.query;
  const after = intQ(q, 'after', 0, Number.MAX_SAFE_INTEGER, 0);
  const limit = intQ(q, 'limit', 1, ctx.config.server.max_page_items, ctx.config.server.max_page_items);
  return { body: ctx.state.runs_.events(run, after, limit) };
}

function runOutput(ctx) {
  const run = runOf(ctx); const q = ctx.query;
  const offset = intQ(q, 'offset', 0, Number.MAX_SAFE_INTEGER, 0);
  const limit = intQ(q, 'limit', 1, 1048576, 1048576);
  const o = ctx.state.runs_.output(run, offset, limit);
  return { body: o.bytes, headers: { 'Content-Type': 'application/octet-stream', 'Cache-Control': 'no-store', 'X-Pupitre-Output-Length': String(o.length), 'X-Pupitre-Run-Complete': String(o.complete), 'X-Pupitre-Output-Truncated': 'false' } };
}

function runStart(ctx) {
  shape(ctx.body, {
    inventory: 'string', playbook: 'string', mode: v => v === 'check' || v === 'apply', hosts: 'strings', vars: isVars,
    'key?': v => isType(v, 'object') && ['type', 'public_key', 'place'].every(k => typeof v[k] === 'string') && Object.keys(v).length === 3,
    'channel_hash?': 'string',
    'sealed?': v => isType(v, 'object') && ['key_id', 'epk', 'nonce', 'ciphertext'].every(k => typeof v[k] === 'string') && Object.keys(v).length === 4,
  });
  const st = ctx.state;
  const { run, users } = st.runs_.start(ctx.body);
  const rec = st.runs_.record(run);
  const nssh = users.length;
  return {
    status: 201, headers: { Location: `${ctx.config.server.base_path}api/runs/${run.id}`.replace('//', '/') },
    body: { id: run.id, users, hosts: run.hosts, max_signatures: nssh * ctx.config.limits.max_signatures_per_host, command: rec.command },
  };
}

function keyItem(k, withBlob) {
  const o = { name: k.name, type: k.type, fingerprint: k.fingerprint, public_key: k.public_key, created_at: k.created_at, size: k.blob.length };
  if (withBlob) o.blob = k.blob.toString('base64');
  return o;
}
const KEY_NAME = /^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$/;
function keyOf(ctx) {
  if (!KEY_NAME.test(ctx.params.name)) throw new ApiError(400, 'bad_request');
  return ctx.state.keys.get(ctx.params.name);
}
function keyPut(ctx) {
  const h = ctx.req.headers; const st = ctx.state; const name = ctx.params.name;
  const inm = h['if-none-match'];
  if (inm === undefined && h['if-match'] === undefined) throw new ApiError(428, 'precondition_required');
  if (inm !== '*' || h['if-match'] !== undefined) throw new ApiError(400, 'bad_request');
  if (!KEY_NAME.test(name)) throw new ApiError(400, 'bad_request');
  shape(ctx.body, { type: 'string', public_key: 'string', fingerprint: 'string', blob: 'string' });
  if (st.keys.has(name)) throw new ApiError(409, 'already_exists');
  if (st.keys.size >= ctx.config.limits.max_stored_keys) throw new ApiError(422, 'limit_exceeded', { limit: 'limits.max_stored_keys' });
  const b = ctx.body; const errors = [];
  const pk = parsePublicKey(b.public_key);
  if (!pk) errors.push({ path: 'public_key', message: 'the public key is not valid' });
  else {
    if (!ctx.config.keys.types.includes(pk.type) || pk.type !== b.type) errors.push({ path: 'type', message: `the type must be the type of the key, one of ${ctx.config.keys.types.join(', ')}` });
    else if (pk.type === 'rsa' && pk.bits < ctx.config.keys.rsa_min_bits) errors.push({ path: 'public_key', message: `an RSA key has ${ctx.config.keys.rsa_min_bits} bits or more` });
    if (fingerprint(pk.blob) !== b.fingerprint) errors.push({ path: 'fingerprint', message: 'the fingerprint is not the fingerprint of the public key' });
  }
  let blob = null;
  if (!/^[A-Za-z0-9+/]*={0,2}$/.test(b.blob) || b.blob.length % 4) errors.push({ path: 'blob', message: 'the blob is not base64 text' });
  else { blob = Buffer.from(b.blob, 'base64'); errors.push(...checkBlob(blob, name, b.fingerprint)); }
  if (errors.length) throw new ApiError(422, 'invalid_key', { errors });
  const k = { name, type: b.type, fingerprint: b.fingerprint, public_key: b.public_key, created_at: st.iso(), blob };
  st.keys.set(name, k);
  return { status: 201, body: keyItem(k, false) };
}

function metrics(ctx) {
  const st = ctx.state;
  const lines = [
    '# HELP pupitre_runs_live Runs that are not final.', '# TYPE pupitre_runs_live gauge', `pupitre_runs_live ${st.runs_.live().length}`,
    '# HELP pupitre_volume_files Files of the volume.', '# TYPE pupitre_volume_files gauge', `pupitre_volume_files ${Object.keys(st.D.files).length}`,
  ];
  return { body: lines.join('\n') + '\n', headers: { 'Content-Type': 'text/plain; version=0.0.4; charset=utf-8' } };
}
const text = body => ({ body, headers: { 'Content-Type': 'text/plain; charset=utf-8', 'Cache-Control': 'no-store' } });

export const ROUTES = [
  { method: 'GET', pattern: '/api/session', handler: session },
  { method: 'GET', pattern: '/api/tree', handler: ctx => ({ body: dom.tree(ctx.state) }) },
  { method: 'POST', pattern: '/api/pair', handler: pair },
  { method: 'GET', pattern: '/api/plan', query: { required: ['inventory', 'playbook'], optional: ['host', 'run'] }, handler: ctx => ({ body: dom.plan(ctx.state, ctx.query) }) },
  { method: 'GET', pattern: '/api/matrix', query: { required: ['inventory', 'playbook', 'hosts'] }, handler: ctx => ({ body: dom.matrix(ctx.state, ctx.query) }) },
  { method: 'GET', pattern: '/api/options', query: { required: ['inventory', 'playbook'], optional: ['hosts'] }, handler: ctx => ({ body: dom.options(ctx.state, ctx.query) }) },
  {
    method: 'GET', pattern: '/api/files', query: { required: ['path'], optional: ['inventory', 'playbook', 'host'] },
    handler: ctx => { const b = dom.readFile(ctx.state, ctx.query); return { body: b, headers: { ETag: `"${b.etag}"` } }; },
  },
  {
    method: 'PUT', pattern: '/api/files', query: { required: ['path'] },
    handler: ctx => { shape(ctx.body, { text: 'string' }); return dom.writeFile(ctx.state, ctx.query, ctx.body, ctx.req.headers); },
  },
  { method: 'PATCH', pattern: '/api/files', query: { required: ['path'] }, handler: ctx => ({ body: dom.patchFile(ctx.state, ctx.query, ctx.body, ctx.req.headers) }) },
  { method: 'POST', pattern: '/api/files', handler: ctx => ({ status: 201, body: dom.createFiles(ctx.state, ctx.body) }) },
  { method: 'GET', pattern: '/api/rules', handler: ctx => ({ body: dom.rules(ctx.state) }) },
  { method: 'GET', pattern: '/api/runs', runner: true, query: { required: ['inventory', 'playbook'], optional: ['limit', 'after'] }, handler: runsList },
  { method: 'POST', pattern: '/api/runs', runner: true, handler: runStart },
  { method: 'GET', pattern: '/api/runs/{r}', runner: true, handler: ctx => ({ body: ctx.state.runs_.record(runOf(ctx)) }) },
  { method: 'GET', pattern: '/api/runs/{r}/events', runner: true, query: { optional: ['after', 'limit'] }, handler: runEvents },
  { method: 'GET', pattern: '/api/runs/{r}/output', runner: true, query: { optional: ['offset', 'limit'] }, handler: runOutput },
  {
    method: 'POST', pattern: '/api/runs/{r}/cancel', runner: true, needsBody: false,
    handler: ctx => { const r = runOf(ctx); ctx.state.runs_.cancel(r); return { body: ctx.state.runs_.record(r) }; },
  },
  { method: 'GET', pattern: '/api/keys', keys: true, handler: ctx => ({ body: { items: [...ctx.state.keys.values()].sort((a, b) => (a.name < b.name ? -1 : 1)).map(k => keyItem(k, false)) } }) },
  { method: 'GET', pattern: '/api/keys/{name}', keys: true, handler: ctx => { const k = keyOf(ctx); if (!k) throw new ApiError(404, 'not_found'); return { body: keyItem(k, true) }; } },
  { method: 'PUT', pattern: '/api/keys/{name}', keys: true, handler: keyPut },
  {
    method: 'DELETE', pattern: '/api/keys/{name}', keys: true,
    handler: ctx => { const k = keyOf(ctx); if (!k) throw new ApiError(404, 'not_found'); ctx.state.keys.delete(k.name); return { body: {} }; },
  },
  // The mode `open` has no ProcurAuth routes (5.26).
  { method: 'GET', pattern: '/.well-known/procurauth/actions', handler: () => { throw new ApiError(404, 'not_found'); } },
  { method: 'GET', pattern: '/.well-known/procurauth/resources', handler: () => { throw new ApiError(404, 'not_found'); } },
  // The ops listener (5.27).
  { method: 'GET', pattern: '/livez', handler: () => text('ok') },
  { method: 'GET', pattern: '/readyz', handler: () => text('ok') },
  { method: 'GET', pattern: '/metrics', handler: metrics },
];
