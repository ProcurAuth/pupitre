// SPDX-License-Identifier: MIT OR Apache-2.0
// The harness of the behaviour checks of the page (12.27).
//
// It drives Chromium over the DevTools protocol (CDP). The page is at `<base>/`, served by the fake API
// (tests/page/fake/) or by the real binary. `start()` gives one object `h` with the helpers that the
// checks use: open, ev, click, key, press, pill, T and the rest. A check file is a function of `h`.
//
// The checks of the mockup read the demo data as `window.D`. Here they read `window.__seed`.
// The harness puts `__seed` into each page load through CDP, before the scripts of the page run.
// The real page never defines `__seed`.
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const sleep = ms => new Promise(r => setTimeout(r, ms));

/** Parse a JSON text. A text that is not JSON gives the object that the checks expect on a failed read. */
export const pj = s => { try { return JSON.parse(s); } catch (e) { return { __err: String(s).slice(0, 200), r: [], n: 0, txt: '', sw: '' }; } };

/** The query parameters that only the fake API reads (it picks a seed variant). The page never gets them. */
export const FAKE_PARAMS = ['scale', 'key', 'read_only'];

/**
 * Start Chromium and open the page at `base`.
 *
 * @param {object} o
 * @param {string} o.base          URL of the page without the final slash, for example `http://127.0.0.1:8089`.
 * @param {'fake'|'mockup'|'real'} o.mode
 *        `fake`: the fake API serves the page and the seed. `__seed` is the seed.
 *        `mockup`: the fake serves the one-file mockup. `__seed` is `window.D` of the mockup (test-only mode).
 *        `real`: the real binary. `__seed` is the seed of the example folder.
 * @param {string} [o.chromium]    The Chromium program. Default: `PUPITRE_CHROMIUM`, else `chromium`.
 * @param {string} [o.html]        The text of the built page, for the checks that read the whole file.
 * @param {string} [o.seedScript]  The script that defines `window.__seed` (modes `fake` and `real`).
 * @param {(scale: string) => string} [o.seedScriptFor]  The same script for a seed variant (`default` or `many`).
 *        With it, a load with `scale=many` gets the large seed in `__seed`, as the fake API has it.
 */
export async function start(o) {
  const mode = o.mode || 'fake';
  const base = o.base.replace(/\/$/, '');
  const chromium = o.chromium || process.env.PUPITRE_CHROMIUM || 'chromium';
  const port = 9500 + Math.floor(Math.random() * 300);
  const prof = fs.mkdtempSync(path.join(os.tmpdir(), 'pupitre-chr-'));
  const ch = spawn(chromium, ['--headless=new', '--no-sandbox', '--disable-dev-shm-usage', '--disable-gpu', '--hide-scrollbars',
    `--remote-debugging-port=${port}`, `--user-data-dir=${prof}`, 'about:blank'], { stdio: 'ignore' });
  let tabs;
  for (let i = 0; i < 60; i++) { try { tabs = await (await fetch(`http://127.0.0.1:${port}/json`)).json(); break; } catch { await sleep(200); } }
  if (!tabs) { ch.kill(); throw new Error('Chromium did not start'); }
  const ws = new WebSocket(tabs.find(t => t.type === 'page').webSocketDebuggerUrl);
  await new Promise(r => { ws.onopen = r; });
  let id = 0; const pend = {}; const errs = [];
  ws.onmessage = e => {
    const m = JSON.parse(e.data);
    if (m.id && pend[m.id]) { pend[m.id](m.result || m.error); delete pend[m.id]; }
    // A live run holds a beforeunload guard (11.8). The dialog of a reload or a navigation is accepted, or the load would wait for it.
    else if (m.method === 'Page.javascriptDialogOpening') { send('Page.handleJavaScriptDialog', { accept: true }); }
    else if (m.method === 'Runtime.exceptionThrown') errs.push('EXC ' + (m.params.exceptionDetails.exception?.description || m.params.exceptionDetails.text).split('\n')[0]);
    else if (m.method === 'Runtime.consoleAPICalled' && m.params.type === 'error') errs.push('CON ' + JSON.stringify(m.params.args.map(a => a.value ?? a.description)));
  };
  const send = (method, params = {}) => new Promise(r => { const i = ++id; pend[i] = r; ws.send(JSON.stringify({ id: i, method, params })); });
  // A throw of the page code gives the text `EVAL-ERR ...`: a check can read it as data. The text is true in a boolean check, so the
  // harness also keeps the throw. The next `T` fails with it (the thrown text is in the info), so a throw never gives a pass.
  const thrown = [];
  const evaluate = async (ex, keep) => {
    const r = await send('Runtime.evaluate', { expression: ex, returnByValue: true, awaitPromise: true });
    if (r.exceptionDetails) {
      const text = 'EVAL-ERR ' + (r.exceptionDetails.exception?.description || r.exceptionDetails.text).split('\n')[0];
      if (keep) thrown.push(text);
      return text;
    }
    return r.result?.value;
  };
  const ev = ex => evaluate(ex, true);
  /** Like `ev`, for a wait loop: the page may throw while it starts, and the loop tries again. The throw is not kept. */
  const evPoll = ex => evaluate(ex, false);
  await send('Runtime.enable'); await send('Page.enable');
  await send('Emulation.setFocusEmulationEnabled', { enabled: true }); /* the page has the focus even when no key was sent */

  // The counters of PASS and FAIL, by section.
  const counts = {}; let section = '';
  const T = (name, ok, info) => {
    const c = counts[section] || (counts[section] = { pass: 0, fail: 0 });
    if (thrown.length) { info = { thrown: thrown.splice(0), info }; ok = false; }
    if (ok) c.pass++; else c.fail++;
    console.log((ok ? 'PASS ' : 'FAIL ') + name + (ok ? '' : '  -> ' + JSON.stringify(info)));
  };

  // `__seed`: the demo data that the checks read. It is defined before the scripts of each page load.
  const seedSource = mode === 'mockup'
    ? 'Object.defineProperty(window,"__seed",{get(){return window.D},configurable:true});'
    : (o.seedScript || '');
  let seedId = null; let seedScale = 'default';
  const setSeed = async source => {
    if (seedId) await send('Page.removeScriptToEvaluateOnNewDocument', { identifier: seedId });
    seedId = source ? (await send('Page.addScriptToEvaluateOnNewDocument', { source })).identifier : null;
  };
  await setSeed(seedSource);

  /** Ask the fake API to use a seed variant (`scale=many`, key states) for the next loads. */
  async function variant(params) {
    if (mode !== 'fake') return;
    await fetch(`${base}/__fake/variant`, { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify(params) });
  }

  /**
   * Load the page with the query `q`, at the size `w` x `hh`, with an optional theme. In the mode `fake`, the
   * parameters `scale` and `key` go to the fake API and not to the page: the page has no such parameter (12.19).
   */
  async function openH(q, w, hh, theme) {
    let query = q || '';
    if (mode === 'fake') {
      const sp = new URLSearchParams(query); const v = {};
      for (const k of FAKE_PARAMS) if (sp.has(k)) { v[k] = sp.get(k); sp.delete(k); }
      query = sp.toString();
      // A load that names no variant gets the usual seed, so each check starts from the same data.
      v.scale = v.scale === 'many' ? 'many' : 'default'; v.key = v.key || 'saved'; v.read_only = v.read_only === '1' || v.read_only === 'true';
      await variant(v);
      if (o.seedScriptFor && v.scale !== seedScale) { seedScale = v.scale; await setSeed(o.seedScriptFor(v.scale)); }
    }
    await send('Emulation.setDeviceMetricsOverride', { width: w, height: hh, deviceScaleFactor: 1, mobile: w < 600 });
    await send('Page.navigate', { url: base + '/' + (query ? '?' + query : '') });
    await sleep(600);
    if (theme) { await ev(`document.documentElement.setAttribute('data-theme','${theme}')`); await sleep(100); }
  }
  /** Load the page in a window that is 900 px high. */
  const open = (q, w = 1440, theme) => openH(q, w, 900, theme);

  const key = async k => {
    for (const type of ['keyDown', 'keyUp']) await send('Input.dispatchKeyEvent', { type, key: k, code: k, windowsVirtualKeyCode: k === 'Escape' ? 27 : k === 'Tab' ? 9 : 0 });
  };
  const press = async (k, vk, text) => {
    await send('Input.dispatchKeyEvent', { type: 'keyDown', key: k, code: k === ' ' ? 'Space' : k, windowsVirtualKeyCode: vk, text });
    await send('Input.dispatchKeyEvent', { type: 'keyUp', key: k, code: k === ' ' ? 'Space' : k, windowsVirtualKeyCode: vk });
  };
  const q1 = s => `document.querySelector(${JSON.stringify(s)})`;
  const click = s => ev(`(()=>{const e=${q1(s)};if(!e)return 'none';e.click();return 'ok'})()`);
  const mouse = async (x, y) => send('Input.dispatchMouseEvent', { type: 'mouseMoved', x, y });
  const center = async s => pj(await ev(`(()=>{const r=${q1(s)}.getBoundingClientRect();return JSON.stringify([r.left+r.width/2,r.top+r.height/2])})()`));
  const FP = () => ev(`(()=>{const t=document.querySelector('#key-pass');if(t){t.value='x';t.dispatchEvent(new Event('input',{bubbles:true}))}})()`);
  const CHIPTXT = `document.querySelector('#host-chip').innerText.replace(/\\s+/g,' ').trim()`;
  /** The host menu: open it, expand the folders until the host shows, tick or untick it, close it. */
  const pill = async host => {
    await click('#host-chip'); await sleep(120);
    for (let k = 0; k < 6; k++) {
      if (await ev(`!!document.querySelector('.pop .mi input[aria-label="${host}"]')`)) break;
      if ((await click('.pop button[aria-expanded=false]')) === 'none') break;
      await sleep(60);
    }
    await ev(`document.querySelector('.pop .mi input[aria-label="${host}"]').click()`); await sleep(120); await key('Escape'); await sleep(100);
  };

  /** The state that the checks read from the server side: the seed in `fake` mode, `window.D` in `mockup` mode. */
  const state = async () => (mode === 'fake'
    ? (await fetch(`${base}/__fake/state`)).json()
    : pj(await ev('JSON.stringify(window.__seed)')));

  return {
    mode, base, send, ev, evPoll, sleep, pj, T, open, openH, key, press, click, mouse, center, pill, q1, FP, CHIPTXT, errs, state,
    html: o.html || '',
    /** Write a PNG of the page to `file`. */
    async shot(file) {
      const r = await send('Page.captureScreenshot', { format: 'png' });
      fs.mkdirSync(path.dirname(file), { recursive: true });
      fs.writeFileSync(file, Buffer.from(r.data, 'base64'));
    },
    /** Give the counters the name of the section that runs. */
    setSection(name) { section = name; thrown.length = 0; },
    counts: () => counts,
    async close() {
      try { ws.close(); } catch { /* the socket is closed */ }
      const gone = new Promise(r => { ch.once('exit', r); setTimeout(r, 3000); });
      ch.kill(); await gone;
      try { fs.rmSync(prof, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 }); } catch { /* a temporary folder stays */ }
    },
  };
}
