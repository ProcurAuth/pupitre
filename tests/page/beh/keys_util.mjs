// SPDX-License-Identifier: MIT OR Apache-2.0
// The helpers of the sections of the key block, the keys dialog and the signer. Group: F5.
//
// The checks of the first design open the key block with the addresses of the mockup: `confirm=1&key=saved`, `key=pass`, `key=none`,
// `key=wrongpass`, `signer=lost`. The real page knows only the addresses of 12.19. This module turns them into real steps:
// - `key=saved`     the browser store of the page holds the key `deploy-ed25519` (passphrase `x`), and the server holds `ops-ed25519` (passphrase `x`).
// - `key=pass`      the server holds `ops-ed25519`; the browser store holds nothing.
// - `key=none`      no stored key anywhere: the block shows the paste area.
// - `key=wrongpass` as `pass`, then the passphrase `wrong` is typed and Apply is pressed: the page shows `Wrong passphrase`.
// - `confirm=1`     press `Apply` and wait for the key list.
import { kb, makeKey, POLICY } from '../keybox/helpers.mjs';
import { waitFor } from './f2_util.mjs';
import { f3 } from './run_util.mjs';

export const PASS = 'x';
const FAST = { m: 19456, t: 2, p: 1 };

let browserKey = null;
/** A stored key (11.5) with the passphrase `x`, made with cheap Argon2id bounds (they are inside the bounds of 11.5). `createdAt` is in seconds. */
export async function makeRecord(name, createdAt) {
  const { parseKey, openKey } = await kb('openssh.js');
  const { makeStoredKey } = await kb('key_vault.js');
  const made = makeKey({ type: 'ed25519', cipher: 'none' });
  const opened = await openKey(parseKey(made.text, POLICY), null);
  const out = await makeStoredKey(opened, { name, passphrase: PASS, createdAt, params: FAST });
  return { name, type: out.type, public_key: out.publicKey, fingerprint: out.fingerprint, created_at: new Date(createdAt * 1000).toISOString(), blob: Buffer.from(out.blob).toString('base64') };
}
/** The stored key of the browser store: made one time. */
async function makeBrowserKey() {
  if (!browserKey) browserKey = await makeRecord('deploy-ed25519', Math.floor(Date.now() / 1000));
  return browserKey;
}

/** Make a key file for a check: it gives {text, passphrase, publicKey, fingerprint}. */
export function newKey({ type = 'ed25519', bits, cipher = 'aes256-ctr', rounds = 100, passphrase = 'correct horse' } = {}) {
  return makeKey({ type, bits, cipher, rounds, passphrase });
}

const CLEAR = `try{sessionStorage.clear();indexedDB.deleteDatabase('pupitre-keys')}catch(e){}`;

/** Put records in the IndexedDB of the page (the browser store, 11.6). `records` have the members of a stored key and `blob` as base64. */
export async function putBrowserKeys(h, records) {
  const code = `(async()=>{const db=await new Promise((res,rej)=>{const r=indexedDB.open('pupitre-keys',1);r.onupgradeneeded=()=>{if(!r.result.objectStoreNames.contains('keys'))r.result.createObjectStore('keys',{keyPath:'name'})};r.onsuccess=()=>res(r.result);r.onerror=()=>rej(r.error)});
    await new Promise((res,rej)=>{const tx=db.transaction('keys','readwrite');const s=tx.objectStore('keys');for(const k of ${JSON.stringify(records)}){s.put({...k,blob:Uint8Array.from(atob(k.blob),c=>c.charCodeAt(0))})}tx.oncomplete=res;tx.onerror=()=>rej(tx.error)});db.close();return true})()`;
  return h.ev(code);
}

/** The names of the keys in the IndexedDB of the page. */
export const browserKeyNames = (h) => h.ev(`(async()=>{const db=await new Promise((res,rej)=>{const r=indexedDB.open('pupitre-keys',1);r.onupgradeneeded=()=>{if(!r.result.objectStoreNames.contains('keys'))r.result.createObjectStore('keys',{keyPath:'name'})};r.onsuccess=()=>res(r.result);r.onerror=()=>rej(r.error)});
  const names=await new Promise((res,rej)=>{const q=db.transaction('keys').objectStore('keys').getAllKeys();q.onsuccess=()=>res(q.result);q.onerror=()=>rej(q.error)});db.close();return JSON.stringify(names)})()`);

/** The key list of the open key block has come (the select has its options). */
export const KEYS_READY = `(()=>{const d=document.querySelector('[role=dialog]');return !!d&&!!d.querySelector('select')&&d.querySelector('select').options.length>0})()`;

/** Call a test-only route of the fake API (extension `13_relay.mjs`) from the test process. */
export async function f5post(h, name, body) {
  const res = await fetch(`${h.base}/api/relay-test/${name}`, { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify(body) });
  return res.json();
}
export async function f5relay(h, run) {
  return (await fetch(`${h.base}/api/relay-test/relay?run=${encodeURIComponent(run)}`)).json();
}

/** The helpers of a section: `open`, `openH`, `T` as in F3, with the steps of the key addresses. */
export function f5(h) {
  const base = f3(h);
  async function openH(q, w, hh, theme) {
    const keep = h.f5keep === true;
    const sp = new URLSearchParams(q || '');
    const key = sp.get('key') || 'saved';
    const confirm = sp.get('confirm');
    sp.delete('confirm');
    let query = sp.toString().replace(/%2F/gi, '/').replace(/%2C/gi, ',').replace(/%3A/gi, ':');
    if (h.mode === 'fake' && !keep) await f5post(h, 'config', { reset: true, keys_reset: true, run_step_ms: 20000 }).catch(() => {});
    await h.ev(CLEAR);
    await base.openH(query, w, hh, theme);
    if (key === 'saved' && h.mode === 'fake') {
      await putBrowserKeys(h, [await makeBrowserKey()]);
      await h.send('Page.navigate', { url: await h.ev('location.href') });
      await h.sleep(600);
      if (theme) { await h.ev(`document.documentElement.setAttribute('data-theme','${theme}')`); await h.sleep(100); }
      await waitFor(h, `document.querySelector('#host-chip')&&!/\\u2026/.test(document.querySelector('#host-chip').innerText)`);
    }
    if (confirm) {
      for (let i = 0; i < 4; i++) {
        await h.click('#btn-apply');
        if (await waitFor(h, KEYS_READY, 2500)) break;
      }
      await h.sleep(60);
    }
    if (key === 'wrongpass' && confirm) {
      await typePassphrase(h, 'wrong');
      await clickWhenReady(h, '#confirm-run');
      await waitFor(h, `[...document.querySelectorAll('.dlg .bad')].some(x=>!x.hidden&&/Wrong passphrase/.test(x.textContent))`, 20000);
    }
  }
  const open = (q, w = 1440, theme) => openH(q, w, 900, theme);
  return { open, openH, T: base.T };
}

/** Type in the passphrase field, as a person does. */
export const typePassphrase = (h, text) => h.ev(`(()=>{const t=document.querySelector('#key-pass');t.value=${JSON.stringify(text)};t.dispatchEvent(new Event('input',{bubbles:true}))})()`);

/**
 * Click a button that the page enables only when its work is done (the key is inspected, the passphrase is typed). A fixed delay
 * is not enough: the inspection of a key can be slow under load (Argon2id, bcrypt_pbkdf). It gives false when the button stays off.
 */
export async function clickWhenReady(h, selector, ms = 20000) {
  const ready = await waitFor(h, `(()=>{const e=document.querySelector(${JSON.stringify(selector)});return !!e&&e.getAttribute('aria-disabled')!=='true'})()`, ms);
  await h.click(selector);
  return ready;
}

/** Choose a key in the select of the key block by its text. */
export const chooseKey = (h, label) => h.ev(`(()=>{const s=document.querySelector('.dlg select');const o=[...s.options].find(x=>x.textContent===${JSON.stringify(label)});if(!o)return false;s.value=o.value;s.dispatchEvent(new Event('change',{bubbles:true}));return true})()`);

/** Paste a text in the key area. */
export const pasteKey = (h, text) => h.ev(`(()=>{const t=document.querySelector('.kb__t');t.value=${JSON.stringify(text)};t.dispatchEvent(new Event('input',{bubbles:true}))})()`);

/** The state of the key block as data. */
export const KB = `JSON.stringify((()=>{const d=document.querySelector('[role=dialog]');if(!d)return {};const ok=d.querySelector('#confirm-run');return {txt:d.innerText.replace(/\\s+/g,' '),disabled:ok.getAttribute('aria-disabled')==='true',pass:!!d.querySelector('#key-pass')&&!d.querySelector('#key-pass').closest('[hidden]'),val:d.querySelector('#key-pass')?d.querySelector('#key-pass').value:null,paste:!!d.querySelector('.kb__p')&&!d.querySelector('.kb__p').hidden,badge:!!d.querySelector('.kb__st')&&!d.querySelector('.kb__st').hidden,vault:!!d.querySelector('#vault-pass'),sel:d.querySelector('select').value,selText:d.querySelector('select').selectedOptions[0].textContent,err:[...d.querySelectorAll('.bad')].filter(x=>!x.hidden).map(x=>x.textContent)}})())`;

/**
 * Start an Apply on the pair of the address with the key that the block offers first and the passphrase `x`, and wait until the panel
 * shows the live run. It gives the run id. The run waits for no signature unless a check puts a request in its relay.
 */
export async function applyWithKey(h, q = 'inv=production&pb=playbooks/job/update-job.yml&tab=run&theme=light', { pass = PASS } = {}) {
  const t = f5(h);
  await t.open(q + '&confirm=1');
  await typePassphrase(h, pass);
  await clickWhenReady(h, '#confirm-run');
  await waitFor(h, `!document.querySelector('[role=dialog]')&&document.querySelector('.rp19__h [data-v19-runid]')`, 20000);
  return h.ev(`document.querySelector('.rp19__h [data-v19-runid]').getAttribute('data-v19-runid')`);
}

/** Wait until the fake relay of the run holds a reply for the request `n`. It gives the reply, or null. */
export async function waitReply(h, run, n, ms = 6000) {
  const t0 = Date.now();
  while (Date.now() - t0 < ms) {
    const rl = await f5relay(h, run);
    const hit = rl.replies.find((x) => x.n === n);
    if (hit) return hit;
    await h.sleep(100);
  }
  return null;
}

/** Put a sign request in the relay of the run and wait for the reply. `body` has `form`, `host`, `user`, `algorithm`. */
export async function askSign(h, run, body, ms) {
  const { n } = await f5post(h, 'request', { run, host: 'job-eu-01', ...body });
  return waitReply(h, run, n, ms);
}

/** Stop the live run of the tab and give the fake its usual timings back. A section that starts a run with `applyWithKey` ends with it. */
export async function endRun(h) {
  await h.click('.acts .btn--danger');
  await h.sleep(500);
  if (h.mode === 'fake') await f5post(h, 'config', { reset: true });
}
