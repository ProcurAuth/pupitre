// SPDX-License-Identifier: MIT OR Apache-2.0
// The member `permitted` of GET /api/options (10.17) and the table of permitted options of the fake (4.12).
import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { createFake } from './server.mjs';
import { PERMITTED } from './permitted.mjs';

const root = path.join(path.dirname(fileURLToPath(import.meta.url)), '..', '..', '..');
const PB = 'playbooks/proxy/deploy-proxy.yml';

// The pairs of the table of permitted options in 4.12 (docs/04-runs.md): the rows of the table with the header `Same effect as`.
function specPairs() {
  const text = fs.readFileSync(path.join(root, 'docs', '04-runs.md'), 'utf8');
  const part = text.slice(text.indexOf('### 4.12 '), text.indexOf('### 4.13 '));
  const lines = part.split('\n');
  const start = lines.findIndex(l => l.trim() === '| Section | Option | Same effect as |');
  assert.ok(start >= 0, 'the table of permitted options');
  const catalog = JSON.parse(fs.readFileSync(path.join(root, 'crates', 'pupitre-core', 'data', 'options', '2.19.json'), 'utf8'));
  const colors = catalog.options.filter(o => o.section === 'colors').map(o => o.key);
  const spans = cell => cell.split('`').filter((_, i) => i % 2 === 1);
  const out = [];
  for (const line of lines.slice(start + 2)) {
    if (!line.startsWith('|')) break;
    const cells = line.split('|').slice(1, -1).map(c => c.trim());
    const options = cells[1] === 'Each option' ? colors : spans(cells[1]);
    for (const section of spans(cells[0]).map(s => s.slice(1, -1))) for (const option of options) out.push(`${section}:${option}`);
  }
  return out;
}

test('the permitted table of the fake is the table of 4.12', () => {
  assert.deepEqual(PERMITTED, specPairs());
});

test('GET /api/options gives the member permitted: true for a permitted option that is not forced', async () => {
  const f = await createFake({ config: { run_step_ms: 30 } });
  try {
    const r = await fetch(`${f.url}/api/options?inventory=production&playbook=${PB}`);
    assert.equal(r.status, 200);
    const rows = (await r.json()).options;
    assert.ok(rows.length > 100);
    for (const row of rows) {
      assert.equal(typeof row.permitted, 'boolean', `${row.section}.${row.key}`);
      assert.equal(row.permitted, !row.forced && PERMITTED.includes(`${row.section}:${row.key}`), `${row.section}.${row.key}`);
    }
    const by = (s, k) => rows.find(x => x.section === s && x.key === k);
    assert.equal(by('defaults', 'forks').permitted, true);
    assert.equal(by('ssh_connection', 'pipelining').permitted, true);
    assert.equal(by('colors', 'ok').permitted, true);
    assert.equal(by('defaults', 'host_key_checking').permitted, false);
    assert.equal(by('defaults', 'ansible_managed').permitted, false);
    assert.equal(by('defaults', 'stdout_callback').permitted, false);
  } finally {
    await f.close();
  }
});
