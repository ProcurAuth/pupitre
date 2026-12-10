// SPDX-License-Identifier: MIT OR Apache-2.0
// The entry of `node --test tests/page/fake/`. Node 22 runs the folder as a module, so this file loads
// each `*.test.mjs` of the folder and of its sub-folders. The extensions of the fake add their tests in `ext/`.
const fs = require('node:fs');
const path = require('node:path');
const { pathToFileURL } = require('node:url');

function find(dir) {
  const out = [];
  for (const e of fs.readdirSync(dir, { withFileTypes: true }).sort((a, b) => (a.name < b.name ? -1 : 1))) {
    const p = path.join(dir, e.name);
    if (e.isDirectory()) out.push(...find(p));
    else if (e.name.endsWith('.test.mjs')) out.push(p);
  }
  return out;
}
(async () => { for (const f of find(__dirname)) await import(pathToFileURL(f).href); })();
