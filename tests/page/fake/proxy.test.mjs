// SPDX-License-Identifier: MIT OR Apache-2.0
// The page behind a proxy that removes a path prefix (5.2, 5.28): the shell, the static files, the API and the `Location`
// of a created run work under `/pupitre/` and under `/`.
import test from 'node:test';
import assert from 'node:assert/strict';
import { createFake } from './server.mjs';
import { startProxy } from './proxy.mjs';
import { baseOf } from './static.mjs';
import { demoKey } from './sshkey.mjs';

async function behind(prefixes, fn) {
  const fake = await createFake({ config: { run_step_ms: 30 } });
  const proxy = await startProxy({ target: fake.url, prefixes });
  try { return await fn(fake, proxy); } finally { await proxy.close(); await fake.close(); }
}

const RUN = {
  inventory: 'production', playbook: 'playbooks/ops/rotate-logs.yml', mode: 'check', hosts: ['cron-eu-01'], vars: [],
  key: { type: 'ed25519', public_key: demoKey(3).text, place: 'page' }, channel_hash: 'a'.repeat(64),
};

test('the base of the shell comes from the path of the request', () => {
  const cases = [['/', './'], ['/a', './'], ['/a/', '../'], ['/a/b', '../'], ['/a/b/', '../../'], ['//', '../'], ['', './']];
  for (const [p, base] of cases) assert.equal(baseOf(p), base, p);
});

for (const prefix of ['/pupitre', '/']) {
  const root = prefix === '/' ? '' : prefix;
  test(`the page works behind a proxy that removes the prefix ${prefix}`, () => behind([prefix], async (fake, proxy) => {
    const at = p => `${proxy.url}${root}${p}`;
    const shell = await fetch(at('/'));
    assert.equal(shell.status, 200);
    const html = await shell.text();
    assert.ok(html.includes('<base href="./">'), html.slice(0, 600));
    assert.ok(!/(href|src|action)="\//.test(html), 'the shell has an absolute path');
    // Resolve each address of the shell as the browser does, against the address of the document.
    const document = new URL(at('/'));
    const refs = [...html.matchAll(/(?:href|src)="([^"]+)"/g)].map(m => m[1]).filter(r => !r.startsWith('data:') && r !== './');
    assert.ok(refs.length > 5);
    for (const ref of refs) {
      const url = new URL(ref, new URL('./', document));
      assert.equal(url.pathname.startsWith(`${root}/static/`), true, `${ref} -> ${url.pathname}`);
      const r = await fetch(url);
      assert.equal(r.status, 200, `${ref} -> ${url}`);
    }
    // The API with a relative path.
    const session = await fetch(new URL('api/session', new URL('./', document)));
    assert.equal(session.status, 200);
    // A run is created, and its Location resolves against the address of the request.
    const target = new URL('api/runs', new URL('./', document));
    const created = await fetch(target, { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify(RUN) });
    assert.equal(created.status, 201, await created.clone().text());
    const location = created.headers.get('location');
    assert.match(location, /^runs\/[0-9a-f-]{36}$/);
    const next = new URL(location, target);
    assert.equal(next.href, `${proxy.url}${root}/api/runs/${(await created.json()).id}`);
    assert.equal((await fetch(next)).status, 200);
    assert.deepEqual(proxy.misses, []);
  }));
}

test('a request outside the prefix does not reach the server', () => behind(['/pupitre'], async (fake, proxy) => {
  // The case of a page that asks `/static/...` at the root: the proxy has no route.
  assert.equal((await fetch(`${proxy.url}/static/x/css/tokens.css`)).status, 404);
  assert.equal((await fetch(`${proxy.url}/api/session`)).status, 404);
  assert.equal(proxy.misses.length, 2);
  // The bare prefix gives the root of the server.
  assert.equal((await fetch(`${proxy.url}/pupitre`)).status, 200);
  // The fake itself does not know the prefix.
  assert.equal((await fetch(`${fake.url}/pupitre/api/session`)).status, 404);
}));
