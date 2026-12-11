// SPDX-License-Identifier: MIT OR Apache-2.0
// Run the behaviour checks of the page (12.27).
//
//   node tests/page/run_beh.mjs --sections <list|all> [--base <url>] [--mockup <file>]
//
// <list> is a comma list of section names (see beh/sections.json) or of groups (F0, F2, ...).
// With no --base, the runner starts the fake API and the page comes from web/.
// With --base <url>, the runner uses the real binary at that address.
// With --prefix <path>, the runner puts a proxy in front of the fake API. The proxy removes the prefix (for example /pupitre) and the
// page opens at <proxy>/<prefix>/. The run fails when the page asks a path outside the prefix. `--prefix /` opens the page at the root
// of the proxy. The option needs the fake API (no --base).
// With --mockup <file>, the fake API serves that one-file mockup: a test-only mode that proves the split of the checks.
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { start } from './harness/index.mjs';
import { createFake } from './fake/server.mjs';
import { startProxy } from './fake/proxy.mjs';

const here = path.dirname(fileURLToPath(import.meta.url));

function args(argv) {
  const a = { sections: '', base: '', mockup: '', prefix: '' };
  for (let i = 0; i < argv.length; i++) {
    const k = argv[i];
    if (k === '--sections' || k === '--base' || k === '--mockup' || k === '--prefix') a[k.slice(2)] = argv[++i] ?? '';
    else throw new Error(`unknown argument ${k}`);
  }
  if (!a.sections) throw new Error('give --sections <list|all>');
  if (a.prefix && (a.base || a.mockup)) throw new Error('--prefix needs the fake API: do not give --base or --mockup');
  if (a.prefix && a.prefix !== '/' && (!a.prefix.startsWith('/') || a.prefix.endsWith('/'))) throw new Error('--prefix has a leading / and no / at the end, for example /pupitre');
  return a;
}

/** The sections to run, in the order of sections.json. */
export function pick(spec, all) {
  if (spec === 'all') return all;
  const want = spec.split(',').map(s => s.trim()).filter(Boolean);
  const names = new Set(all.map(s => s.name)); const groups = new Set(all.map(s => s.group));
  for (const w of want) if (!names.has(w) && !groups.has(w)) throw new Error(`unknown section or group: ${w}`);
  return all.filter(s => want.includes(s.name) || want.includes(s.group));
}

async function main() {
  const a = args(process.argv.slice(2));
  const meta = JSON.parse(fs.readFileSync(path.join(here, 'beh', 'sections.json'), 'utf8'));
  const chosen = pick(a.sections, meta.sections);
  let fake = null; let proxy = null; let base = a.base; let mode = 'real'; let html = ''; let seedScript = '';
  if (!base) {
    fake = await createFake({ mockupFile: a.mockup || undefined });
    base = fake.url; mode = a.mockup ? 'mockup' : 'fake';
    if (a.prefix) {
      proxy = await startProxy({ target: fake.url, prefixes: [a.prefix] });
      base = proxy.url + (a.prefix === '/' ? '' : a.prefix);
    }
  }
  if (a.mockup) html = fs.readFileSync(a.mockup, 'utf8');
  else if (fake) html = fake.pageText();
  else html = await (await fetch(base + '/')).text();
  let seedScriptFor;
  if (mode !== 'mockup') { const m = await import('./fake/seed_script.mjs'); seedScriptFor = m.seedScript; seedScript = m.seedScript(); }
  const h = await start({ base, mode, html, seedScript, seedScriptFor });
  let failed = 0;
  try {
    for (const s of chosen) {
      h.setSection(s.name);
      console.log(`--- section ${s.name} (${s.group})`);
      try {
        const mod = await import(pathToFileURL(path.join(here, 'beh', s.file)).href);
        await mod.default(h);
      } catch (e) {
        h.T(`section ${s.name} stopped by an error`, false, String(e && e.stack || e).split('\n').slice(0, 4));
      }
    }
  } finally {
    await h.close();
    if (proxy) await proxy.close();
    if (fake) await fake.close();
  }
  let pass = 0;
  if (proxy) {
    const ok = proxy.misses.length === 0;
    console.log((ok ? 'PASS ' : 'FAIL ') + 'each request of the page is below the prefix' + (ok ? '' : '  -> ' + JSON.stringify(proxy.misses.slice(0, 5))));
    if (ok) pass++; else failed++;
  }
  console.log('--- counts by section');
  for (const s of chosen) {
    const c = h.counts()[s.name] || { pass: 0, fail: 0 };
    pass += c.pass; failed += c.fail;
    console.log(`COUNT ${s.name} (${s.group}) pass=${c.pass} fail=${c.fail}`);
  }
  console.log(failed ? `FAIL ${failed} of ${pass + failed}` : `ALL OK ${pass}`);
  process.exit(failed ? 1 : 0);
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  main().catch(e => { console.error(String(e && e.stack || e)); process.exit(2); });
}
