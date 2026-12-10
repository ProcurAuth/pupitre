// SPDX-License-Identifier: MIT OR Apache-2.0
// Load the seed: the demo data as plain JSON (tests/page/seed/). `default.json` is the usual size.
// `many.json` has many hosts, many playbooks and many runs (the variant `scale=many`).
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const dir = path.join(path.dirname(fileURLToPath(import.meta.url)), '..', 'seed');

/** Read the seed of a variant. Each patch is a function that changes the seed, or an object that replaces top-level members. */
export function loadSeed(scale = 'default', patches = []) {
  const name = scale === 'many' ? 'many' : 'default';
  const seed = JSON.parse(fs.readFileSync(path.join(dir, `${name}.json`), 'utf8'));
  for (const p of patches) {
    if (typeof p === 'function') p(seed);
    else Object.assign(seed, p);
  }
  return seed;
}
