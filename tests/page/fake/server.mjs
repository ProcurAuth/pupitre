// SPDX-License-Identifier: MIT OR Apache-2.0
// The fake API of the page (part 5), for the tests of the front. No dependency: Node only.
//
//   node tests/page/fake/server.mjs [--port 8089] [--mockup <file>]
//
// It serves the page shell and the static files of `web/` (5.28), and each route of 5.7 with the members of part 5.
// The data comes from the seed (tests/page/seed/). The state lives in memory: file writes with etags (5.5),
// value edits, creates, runs, stop, stored keys (5.25).
//
// Extensions: each file of `tests/page/fake/ext/` is loaded in name order. A file exports
// `default function (fake)` and can call `fake.route(method, pattern, handler)` to add or replace a route,
// `fake.addSeed(patch)` to change the seed before the model is built, and `fake.hooks` to read the state.
import crypto from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { ApiError, errorBody } from './errors.mjs';
import { loadWeb, renderShell } from './static.mjs';
import { buildState } from './state.mjs';
import { ROUTES } from './routes.mjs';
import { loadSeed } from './seed.mjs';

const here = path.dirname(fileURLToPath(import.meta.url));
const ROOT = path.resolve(here, '..', '..', '..');

/** The fixed config of the fake: the values of the session example (5.8) and the defaults of part 6. */
export const DEFAULT_CONFIG = Object.freeze({
  version: '0.1.1', profile: 'volume', mode: 'open', read_only: false,
  runner: { enabled: true, execute: true, allow_apply: true, max_hosts: 50, forks: 5, run_timeout_s: 1800, ssh_sign_timeout_s: 45, signer_lost_grace_s: 300 },
  limits: { max_file_bytes: 131072, max_run_vars: 100, max_run_value_bytes: 2048, max_run_vars_bytes: 32768, max_stored_keys: 32, max_signatures_per_host: 8, max_hosts_per_inventory: 1000,
    max_volume_files: 5000, max_create_files: 50 },
  keys: { types: ['ed25519', 'rsa'], rsa_min_bits: 3072, require_passphrase: true, min_kdf_rounds: 100, server_store: true, browser_store: true, stored_max_age_s: 2592000 },
  server: { base_path: '/', max_request_bytes: 1048576, max_page_items: 200, max_event_items: 200, max_runs: 4 },
  volume: { id: 'main', path: '/srv/ansible', rescan_interval_s: 5, history_keep: 100, inventories_dir: 'inventories', playbooks_dir: 'playbooks' },
  // The speed of a simulated run, in milliseconds for each step of the run.
  run_step_ms: 400,
  // Test variant: a boolean forces `holds_hosts` of each pair view (5.10). `null` computes it from the plan.
  holds_hosts: null,
});

const ALLOWED_HOSTS = /^(localhost|127\.0\.0\.1|\[::1\])(:\d+)?$/;

function readBody(req, limit) {
  return new Promise((resolve, reject) => {
    const chunks = []; let n = 0;
    let over = false;
    req.on('data', c => { n += c.length; if (over) return; if (n > limit) { over = true; chunks.length = 0; reject(new ApiError(413, 'payload_too_large')); } else chunks.push(c); });
    req.on('end', () => resolve(Buffer.concat(chunks)));
    req.on('error', reject);
  });
}

/**
 * Create the fake API.
 *
 * @param {object} [o]
 * @param {number} [o.port]       Port to listen on. Default: a free port on 127.0.0.1.
 * @param {string} [o.webDir]     The folder of the page. Default: `web/` of the repository.
 * @param {string} [o.mockupFile] Test-only mode: serve this one-file mockup at `/` and nothing else of the page.
 * @param {object} [o.config]     Changes of DEFAULT_CONFIG (merged one level deep).
 * @param {object} [o.seed]       A seed object. Default: the seed files of `tests/page/seed/`.
 * @param {boolean} [o.extensions] Load `ext/`. Default: true.
 * @param {() => number} [o.clock] The clock in milliseconds. Default: `Date.now` moved so that the seed time is the time now.
 */
export async function createFake(o = {}) {
  const webDir = o.webDir || path.join(ROOT, 'web');
  const config = structuredClone(DEFAULT_CONFIG);
  for (const [k, v] of Object.entries(o.config || {})) config[k] = (v && typeof v === 'object' && !Array.isArray(v)) ? { ...config[k], ...v } : v;
  const web = o.mockupFile ? null : loadWeb(webDir);
  const mockup = o.mockupFile ? fs.readFileSync(o.mockupFile, 'utf8') : null;

  const fake = {
    config, web, extraRoutes: [], seedPatches: [], variantParams: { scale: 'default', key: 'saved', read_only: config.read_only === true },
    route(method, pattern, handler, spec = {}) { fake.extraRoutes.push({ method, pattern, handler, ...spec }); },
    addSeed(patch) { fake.seedPatches.push(patch); },
    hooks: {},
    // The requests of the API since the last variant request: `{method, path, status}`, with the query in `path` (GET /__fake/requests).
    requests: [],
  };
  if (o.extensions !== false && !mockup) {
    const dir = path.join(here, 'ext');
    for (const f of fs.readdirSync(dir).filter(n => n.endsWith('.mjs')).sort()) {
      const mod = await import(pathToFileURL(path.join(dir, f)).href);
      if (typeof mod.default === 'function') await mod.default(fake);
    }
  }
  const rebuild = () => {
    const seed = o.seed || loadSeed(fake.variantParams.scale, fake.seedPatches);
    fake.state = buildState({ seed, config, variant: fake.variantParams, clock: o.clock, hooks: fake.hooks });
    fake.hooks.state = fake.state;
    fake.requests.length = 0;
  };
  rebuild();

  const routes = [...fake.extraRoutes.map(r => ({ ...r, extra: true })), ...ROUTES].map(r => ({
    ...r, re: patternToRegExp(r.pattern),
  }));

  async function handle(req, res) {
    const started = Date.now();
    const url = new URL(req.url, 'http://x');
    const rid = crypto.randomUUID();
    let logged = false;
    const send = (status, body, headers = {}) => {
      const text = body === undefined ? '' : (typeof body === 'string' ? body : JSON.stringify(body));
      const h = { 'X-Request-Id': rid, ...headers };
      if (typeof body === 'object' && !Buffer.isBuffer(body) && !h['Content-Type']) { h['Content-Type'] = 'application/json; charset=utf-8'; h['Cache-Control'] = 'no-store'; }
      res.writeHead(status, h);
      res.end(req.method === 'HEAD' ? undefined : (Buffer.isBuffer(body) ? body : text));
    };
    try {
      // The control routes of the fake. They are not part of the API.
      if (url.pathname.startsWith('/__fake/')) return await control(req, res, url, send);
      if (!ALLOWED_HOSTS.test(req.headers.host || '')) throw new ApiError(421, 'misdirected_request');
      const base = config.server.base_path;
      if (!url.pathname.startsWith(base)) throw new ApiError(404, 'not_found');
      const rel = '/' + url.pathname.slice(base.length);
      logged = rel.startsWith('/api/');
      if (url.pathname.length > 4096) throw new ApiError(414, 'uri_too_long');

      if (mockup) {
        if (rel === '/') return send(200, mockup, { 'Content-Type': 'text/html; charset=utf-8', 'Cache-Control': 'no-cache' });
        throw new ApiError(404, 'not_found');
      }
      // The page shell: the base path only. The shell ignores its query string (12.19).
      if (rel === '/' && (req.method === 'GET' || req.method === 'HEAD')) {
        return send(200, renderShell(web, base), { 'Content-Type': 'text/html; charset=utf-8', 'Cache-Control': 'no-cache' });
      }
      const sm = /^\/static\/([^/]+)\/(.+)$/.exec(rel);
      if (sm && (req.method === 'GET' || req.method === 'HEAD')) {
        const a = sm[1] === web.build ? web.byPath.get(sm[2]) : null;
        if (!a) throw new ApiError(404, 'not_found');
        return send(200, a.bytes, { 'Content-Type': a.type, 'Cache-Control': 'private, max-age=31536000, immutable' });
      }

      const method = req.method === 'HEAD' ? 'GET' : req.method;
      const hits = routes.filter(r => r.re.test(rel));
      if (!hits.length) throw new ApiError(404, 'not_found');
      const route = hits.find(r => r.method === method);
      if (!route) {
        const allow = [...new Set(hits.map(r => r.method))].concat(hits.some(r => r.method === 'GET') ? ['HEAD'] : []).sort().join(', ');
        throw new ApiError(405, 'method_not_allowed', { headers: { Allow: allow } });
      }
      const params = route.re.exec(rel).groups || {};
      const ctx = {
        req, res, url, method, params, fake, state: fake.state, config, send, rid,
        query: parseQuery(url, route.query), body: undefined, rawBody: null,
      };
      if (route.runner && !config.runner.enabled) throw new ApiError(404, 'not_found');
      if (route.keys && !(config.runner.enabled && config.keys.server_store)) throw new ApiError(404, 'not_found');
      if (route.body !== false && ['POST', 'PUT', 'PATCH'].includes(method)) {
        const ct = (req.headers['content-type'] || '').toLowerCase().replace(/\s/g, '');
        if (ct && ct !== 'application/json' && ct !== 'application/json;charset=utf-8') throw new ApiError(415, 'unsupported_media_type');
        if (!ct && (route.needsBody !== false)) throw new ApiError(415, 'unsupported_media_type');
        const raw = await readBody(req, config.server.max_request_bytes);
        ctx.rawBody = raw;
        if (raw.length || route.needsBody !== false) ctx.body = parseStrict(raw.toString('utf8'));
      } else if (method !== 'GET' && method !== 'DELETE') {
        await readBody(req, config.server.max_request_bytes);
      }
      const out = await route.handler(ctx);
      if (out && out.__sent) return;
      const { status = 200, body, headers } = out || {};
      return send(status, body, headers);
    } catch (e) {
      if (e instanceof ApiError) {
        const { status, body, headers } = errorBody(e);
        return send(status, body, headers);
      }
      console.error('fake: internal error', e);
      return send(500, { error: 'internal_error', message: 'A defect that the code reports.', retryable: false });
    } finally {
      fake.hooks.last = { method: req.method, path: url.pathname, ms: Date.now() - started };
      if (logged) fake.requests.push({ method: req.method, path: url.pathname + url.search, status: res.statusCode });
    }
  }

  async function control(req, res, url, send) {
    if (url.pathname === '/__fake/variant' && req.method === 'POST') {
      const v = JSON.parse((await readBody(req, 65536)).toString('utf8') || '{}');
      const next = { ...fake.variantParams };
      if (v.scale !== undefined) next.scale = v.scale === 'many' ? 'many' : 'default';
      if (v.key !== undefined) next.key = ['none', 'saved', 'pass', 'wrongpass'].includes(v.key) ? v.key : 'saved';
      if (v.read_only !== undefined) next.read_only = v.read_only === true || v.read_only === '1' || v.read_only === 'true';
      // A page load asks for a variant. The state starts again, so each check starts from the seed.
      fake.variantParams = next; fake.state.stop(); rebuild();
      return send(200, { ok: true, variant: next });
    }
    if (url.pathname === '/__fake/requests' && req.method === 'GET') return send(200, fake.requests);
    if (url.pathname === '/__fake/state' && req.method === 'GET') return send(200, fake.state.snapshot());
    if (url.pathname === '/__fake/page-text' && req.method === 'GET') return send(200, pageText(), { 'Content-Type': 'text/plain; charset=utf-8' });
    return send(404, { error: 'not_found' });
  }

  /** The text of the shell and of each text file of the page: the "built file" of the checks. */
  function pageText() {
    if (mockup) return mockup;
    const parts = [renderShell(web, config.server.base_path)];
    for (const a of web.assets) if (/^(text|image\/svg)/.test(a.type) || a.type.includes('javascript') || a.type.includes('css')) parts.push(a.bytes.toString('utf8'));
    return parts.join('\n');
  }

  const server = http.createServer((req, res) => { handle(req, res); });
  await new Promise((resolve, reject) => { server.once('error', reject); server.listen(o.port || 0, '127.0.0.1', resolve); });
  const port = server.address().port;
  return {
    url: `http://127.0.0.1:${port}`, port, fake, pageText,
    get state() { return fake.state; },
    async close() { fake.state.stop(); server.closeAllConnections(); await new Promise(r => server.close(r)); },
  };
}

/** Make a RegExp of a route pattern: `{name}` is a path segment. */
export function patternToRegExp(p) {
  return new RegExp('^' + p.replace(/[.+*?^$()|[\]\\]/g, '\\$&').replace(/\{(\w+)\}/g, '(?<$1>[^/]+)') + '$');
}

/**
 * Read the query of a request by the rule of 5.3: a parameter that the route does not name, a parameter that comes
 * two times and a value outside its range give `400 bad_request`.
 */
function parseQuery(url, spec) {
  const out = {};
  const names = new Set([...(spec?.required || []), ...(spec?.optional || [])]);
  for (const k of new Set([...url.searchParams.keys()])) {
    if (!names.has(k)) throw new ApiError(400, 'bad_request');
    const all = url.searchParams.getAll(k);
    if (all.length !== 1) throw new ApiError(400, 'bad_request');
    out[k] = all[0];
  }
  for (const k of spec?.required || []) if (!(k in out)) throw new ApiError(400, 'bad_request');
  return out;
}

/** The strict reader of 2.10, as far as the fake needs it: JSON with no duplicate key and no `null`. */
export function parseStrict(text) {
  let v;
  try { v = JSON.parse(text); } catch { throw new ApiError(400, 'bad_request'); }
  if (v === null || typeof v !== 'object' || Array.isArray(v)) throw new ApiError(400, 'bad_request');
  assertNoNull(v);
  assertNoDuplicateKeys(text);
  return v;
}
/** Find a duplicate key in valid JSON text. A small scanner reads the strings and keeps the keys of each object. */
function assertNoDuplicateKeys(text) {
  const stack = []; let i = 0;
  const str = () => { let j = i + 1; while (text[j] !== '"') j += text[j] === '\\' ? 2 : 1; const s = JSON.parse(text.slice(i, j + 1)); i = j + 1; return s; };
  while (i < text.length) {
    const c = text[i];
    if (c === '{') { stack.push(new Set()); i++; }
    else if (c === '[') { stack.push(null); i++; }
    else if (c === '}' || c === ']') { stack.pop(); i++; }
    else if (c === '"') {
      const s = str(); let j = i; while (/\s/.test(text[j])) j++;
      const top = stack[stack.length - 1];
      if (text[j] === ':' && top) { if (top.has(s)) throw new ApiError(400, 'bad_request'); top.add(s); }
    } else i++;
  }
}
function assertNoNull(v) {
  if (v === null) throw new ApiError(400, 'bad_request');
  if (Array.isArray(v)) v.forEach(assertNoNull);
  else if (v && typeof v === 'object') Object.values(v).forEach(assertNoNull);
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const a = process.argv.slice(2); let port = 8089; let mockupFile;
  for (let i = 0; i < a.length; i++) { if (a[i] === '--port') port = Number(a[++i]); else if (a[i] === '--mockup') mockupFile = a[++i]; else { console.error('unknown argument ' + a[i]); process.exit(2); } }
  const f = await createFake({ port, mockupFile });
  console.log(`fake API at ${f.url}`);
}
