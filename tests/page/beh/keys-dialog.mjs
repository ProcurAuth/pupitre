// SPDX-License-Identifier: MIT OR Apache-2.0
// The dialog `Manage saved keys` of the kebab menu (11.7, 12.16). Group: F5 (see sections.json).
import { waitFor } from './f2_util.mjs';
import { browserKeyNames, f5, f5post } from './keys_util.mjs';

export default async function (h) {
  const { ev, sleep, pj, T, click, errs } = h;
  const { open } = f5(h);
  const fake = h.mode === 'fake';
  const menu = async () => { await click('#more-btn'); await sleep(150); };
  const item = () => ev(`[...document.querySelectorAll('.menu .menu__item')].find(b=>/Manage saved keys/.test(b.textContent)).click()`);
  const rowsText = () => ev(`[...document.querySelectorAll('.kl__r')].map(x=>x.innerText.replace(/\\s+/g,' '))`);
  const names = () => ev(`[...document.querySelectorAll('.kl__r .mono')].map(x=>x.textContent)`);

  await open('theme=light&key=saved');
  await menu(); await item();
  await waitFor(h, `document.querySelectorAll('.kl__r').length>=2`, 5000);
  let rows = await rowsText();
  T('11.7 Manage saved keys opens a plain list: each row has the name, the type, the place and the button Delete', rows.length === 2 && rows[0] === 'deploy-ed25519 ed25519 this browser Delete' && rows[1] === 'ops-ed25519 ed25519 server (encrypted) Delete', rows);
  T('11.7 the list shows the keys of this browser first, then the keys of the server', (await names()).join() === 'deploy-ed25519,ops-ed25519', await names());
  T('11.7 the dialog shows no blob, no private value and no passphrase', await ev(`(()=>{const t=document.querySelector('[role=dialog]').innerText;return !/PUPK|BEGIN|AAAA|SHA256:|passphrase/i.test(t)&&document.querySelectorAll('[role=dialog] input,[role=dialog] textarea').length===0})()`), null);
  T('11.7 the dialog has a Close button and the title Keys', await ev(`/^Keys/.test(document.querySelector('[role=dialog]').innerText)&&[...document.querySelectorAll('[role=dialog] .btn')].some(b=>b.textContent==='Close')`), null);
  await ev(`document.querySelectorAll('.kl__r button')[0].click()`);
  await waitFor(h, `document.querySelectorAll('.kl__r').length===1`, 4000);
  T('11.7 Delete of a key of this browser removes the row and the IndexedDB record (no action needed)', (await names()).join() === 'ops-ed25519' && JSON.parse(await browserKeyNames(h)).length === 0, await browserKeyNames(h));
  if (fake) {
    await ev(`document.querySelectorAll('.kl__r button')[0].click()`);
    await waitFor(h, `document.querySelectorAll('.kl__r').length===0`, 4000);
    T('11.7 Delete of a key of the server removes the row and the server record', (await ev(`document.querySelectorAll('.kl__r').length`)) === 0 && (await h.state()).keys.length === 0, (await h.state()).keys);
    T('11.7 with no key the dialog says No keys', await ev(`/No keys/.test(document.querySelector('[role=dialog]').innerText)`), null);
  }
  await click('[role=dialog] .btn');
  T('11.7 Close closes the dialog', await ev(`!document.querySelector('[role=dialog]')`), null);

  if (fake) {
    // The list of the server keys fails with forbidden (11.7): the dialog shows only the keys of this browser.
    const id = (await h.send('Page.addScriptToEvaluateOnNewDocument', { source: `(()=>{const f=window.fetch;window.fetch=function(u,o){const url=String(u&&u.url||u);if(/api\\/keys(\\?|$)/.test(url)&&(!o||!o.method||o.method==='GET'))return Promise.resolve(new Response(JSON.stringify({error:'forbidden',message:'The action is not permitted.',retryable:false}),{status:403,headers:{'content-type':'application/json'}}));return f.apply(this,arguments)}})()` })).identifier;
    await open('theme=light&key=saved');
    await menu(); await item();
    await waitFor(h, `document.querySelectorAll('.kl__r').length>=1`, 5000);
    await sleep(300);
    T('11.7 when the list of the server keys fails with forbidden, the dialog shows only the keys of this browser (and no error)', (await names()).join() === 'deploy-ed25519' && !(await ev(`!!document.querySelector('.toast--err,.toast.is-err')`)), await names());
    await h.send('Page.removeScriptToEvaluateOnNewDocument', { identifier: id });

    // The kebab menu has no item when no place is open.
    await f5post(h, 'config', { keys: { server_store: false, browser_store: false } });
    h.f5keep = true;
    await open('theme=light&key=none');
    h.f5keep = false;
    await menu();
    T('11.7 with no open place the kebab menu has no item Manage saved keys', await ev(`![...document.querySelectorAll('.menu .menu__item')].some(b=>/Manage saved keys/.test(b.textContent))&&document.querySelectorAll('.menu .menu__item').length>0`), await ev(`[...document.querySelectorAll('.menu .menu__item')].map(b=>b.textContent)`));
    await f5post(h, 'config', { keys_reset: true });
    // Only the browser store is open: the dialog lists the browser keys.
    await f5post(h, 'config', { keys: { server_store: false } });
    h.f5keep = true;
    await open('theme=light&key=saved');
    h.f5keep = false;
    await menu(); await item();
    await waitFor(h, `document.querySelectorAll('.kl__r').length>=1`, 5000);
    T('11.6 with the server store closed the dialog lists only the keys of this browser', (await names()).join() === 'deploy-ed25519', await names());
    await f5post(h, 'config', { keys_reset: true });
  }
  if (fake) await f5post(h, 'config', { reset: true, keys_reset: true });
  T('no error in the console from the keys dialog', !errs.some((e) => /keys_dialog|places/.test(e)), errs.slice(-3));
  void pj;
}
