// SPDX-License-Identifier: MIT OR Apache-2.0
// The helpers that the sections of the frame (header, selector, host menu, tabs, New, kebab, Volume, Rules) share. Group: F2.
import { createFake } from '../fake/server.mjs';

/** Wait until the page expression `expr` is true. It gives true, or false after `ms` milliseconds. */
export async function waitFor(h, expr, ms = 5000) {
  const t0 = Date.now();
  while (Date.now() - t0 < ms) {
    if ((await (h.evPoll || h.ev)(`!!(${expr})`)) === true) return true;
    await h.sleep(60);
  }
  return false;
}

/** Open the page and wait until the pair view has come: the chip no longer shows the wait mark. */
export async function openReady(h, query, width = 1440, theme) {
  await h.open(query, width, theme);
  await waitFor(h, `document.querySelector('#host-chip')&&!/\\u2026/.test(document.querySelector('#host-chip').innerText)||document.querySelector('[data-v19-rules-page],[data-volume-page],.nf')`);
  await h.sleep(60);
}

/** The text of the chip, in one line. */
export const chipText = h => h.ev(`document.querySelector('#host-chip').innerText.replace(/\\s+/g,' ').trim()`);

/** The query string of the address, as an object. */
export const addr = h => h.ev(`Object.fromEntries(new URLSearchParams(location.search))`);

/** Call the answer of a route of the fake API from the page. */
export const get = (h, path) => h.ev(`fetch(${JSON.stringify(path)}).then(r=>r.json())`);
export const post = (h, path, body) => h.ev(`fetch(${JSON.stringify(path)},{method:'POST',headers:{'content-type':'application/json'},body:${JSON.stringify(JSON.stringify(body))}}).then(r=>r.json())`);

/** Import a module of the page, with the same instance that the page uses. */
export const pageModule = (h, file) => `import(document.baseURI+'static/'+document.querySelector('meta[name=pupitre-build]').content+'/js/${file}')`;

/**
 * Run `fn(h2)` on a second fake API with other config values (for example the runner off). The page opens on that fake. It gives
 * the result of `fn`. In the mode `real` the check does not run: the config belongs to the binary.
 */
export async function withConfig(h, config, query, width, fn) {
  if (h.mode !== 'fake') return null;
  const fake = await createFake({ config });
  try {
    await h.send('Emulation.setDeviceMetricsOverride', { width, height: 900, deviceScaleFactor: 1, mobile: width < 600 });
    await h.send('Page.navigate', { url: `${fake.url}/${query ? `?${query}` : ''}` });
    await h.sleep(900);
    return await fn(fake);
  } finally {
    await fake.close();
  }
}
