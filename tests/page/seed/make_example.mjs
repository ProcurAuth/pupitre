// SPDX-License-Identifier: MIT OR Apache-2.0
// Write the seed as an Ansible folder, so that the real binary and the fake API show the same items.
//
//   node tests/page/seed/make_example.mjs [--check] [--scale default|many] [--out <folder>]
//
// The default folder is tests/fixtures/folder/example-ansible/. With --check, the program writes nothing.
// It exits with 1 when the folder differs from the seed.
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { loadSeed } from '../fake/seed.mjs';

const here = path.dirname(fileURLToPath(import.meta.url));
const a = { check: false, scale: 'default', out: path.resolve(here, '..', '..', 'fixtures', 'folder', 'example-ansible') };
for (let i = 2; i < process.argv.length; i++) {
  const k = process.argv[i];
  if (k === '--check') a.check = true;
  else if (k === '--scale') a.scale = process.argv[++i];
  else if (k === '--out') a.out = path.resolve(process.argv[++i]);
  else { console.error(`unknown argument ${k}`); process.exit(2); }
}

const seed = loadSeed(a.scale);
const want = Object.keys(seed.files).sort();

/** The files of a folder, as sorted relative paths. */
function listFiles(dir, rel = '') {
  if (!fs.existsSync(dir)) return [];
  return fs.readdirSync(dir, { withFileTypes: true }).flatMap(e => {
    const r = rel ? `${rel}/${e.name}` : e.name;
    return e.isDirectory() ? listFiles(path.join(dir, e.name), r) : [r];
  }).sort();
}

if (a.check) {
  const have = listFiles(a.out); const problems = [];
  for (const p of want) if (!have.includes(p)) problems.push(`missing: ${p}`); else if (fs.readFileSync(path.join(a.out, p), 'utf8') !== seed.files[p]) problems.push(`differs: ${p}`);
  for (const p of have) if (!(p in seed.files)) problems.push(`extra: ${p}`);
  if (problems.length) { console.error(problems.join('\n')); process.exit(1); }
  console.log(`example-ansible: ${want.length} files agree with the seed`);
} else {
  fs.rmSync(a.out, { recursive: true, force: true });
  for (const p of want) {
    const file = path.join(a.out, p);
    fs.mkdirSync(path.dirname(file), { recursive: true });
    fs.writeFileSync(file, seed.files[p]);
  }
  console.log(`example-ansible: ${want.length} files written to ${a.out}`);
}
