// SPDX-License-Identifier: MIT OR Apache-2.0
// The script that defines `window.__seed` in the page. It holds the text of model.cjs and the seed.
// The harness gives it to Chromium before the scripts of each page load. The real page never defines `__seed`.
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { loadSeed } from './seed.mjs';

const here = path.dirname(fileURLToPath(import.meta.url));

/** The text of the script for the variant `scale` (`default` or `many`). */
export function seedScript(scale = 'default') {
  const model = fs.readFileSync(path.join(here, 'model.cjs'), 'utf8');
  const seed = JSON.stringify(loadSeed(scale)).replace(/</g, '\\u003c');
  return `(function(){var module={exports:{}};${model}\nwindow.__seed=module.exports(${seed});})();`;
}
