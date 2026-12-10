// SPDX-License-Identifier: MIT OR Apache-2.0
// Take screenshots of the page: three widths and two themes. They help a person to look at the page.
//
//   node tests/page/shots.mjs [--base <url>] [--out <folder>] [--query <text>]
//
// With no --base, the fake API starts and serves the page from web/.
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { start } from './harness/index.mjs';
import { createFake } from './fake/server.mjs';
import { seedScript } from './fake/seed_script.mjs';

const here = path.dirname(fileURLToPath(import.meta.url));
const a = { base: '', out: path.join(here, '..', '..', 'private', 'page-shots'), query: '' };
for (let i = 2; i < process.argv.length; i++) {
  const k = process.argv[i];
  if (k === '--base' || k === '--out' || k === '--query') a[k.slice(2)] = process.argv[++i] ?? '';
  else { console.error(`unknown argument ${k}`); process.exit(2); }
}
const fake = a.base ? null : await createFake({});
const base = a.base || fake.url;
const h = await start({ base, mode: fake ? 'fake' : 'real', html: '', seedScript: seedScript(), seedScriptFor: seedScript });
try {
  for (const [w, hh] of [[390, 800], [900, 900], [1440, 900]]) {
    for (const theme of ['light', 'dark']) {
      await h.openH(a.query, w, hh, theme);
      const file = path.join(a.out, `page-${w}-${theme}.png`);
      await h.shot(file);
      console.log(file);
    }
  }
} finally {
  await h.close();
  if (fake) await fake.close();
}
