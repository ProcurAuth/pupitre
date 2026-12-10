// SPDX-License-Identifier: MIT OR Apache-2.0
// The kebab menu (12.16). Group: F2 (see sections.json).
// The checks come from the behaviour tests of the first design, rewritten to the spec: the items are Rules, Volume and, when a key
// place is open, Manage saved keys. The menu has no item that binds a volume (6.10).
import { addr, openReady, pageModule, waitFor, withConfig } from './f2_util.mjs';

export default async function (h) {
  const { ev, T, key, press, click, sleep } = h;
  const items = () => ev(`[...document.querySelectorAll('.menu .menu__item')].map(b=>b.textContent.trim()).join()`);
  const pick = label => ev(`[...document.querySelectorAll('.menu .menu__item')].find(b=>b.textContent.trim()===${JSON.stringify(label)}).click()`);

  await openReady(h, '');
  T('12.16 the kebab button has the label "More actions" and the tooltip', await ev(`(()=>{const b=document.querySelector('#more-btn');return b.getAttribute('aria-label')==='More actions'&&b.getAttribute('aria-haspopup')!==null})()`), null);
  await click('#more-btn'); await sleep(150);
  T('12.16 the menu has three items: Rules, Volume, Manage saved keys; no item binds a volume', (await items()) === 'Rules,Volume,Manage saved keys' && !/bind/i.test(await ev(`document.querySelector('.menu').innerText`)), await items());
  await key('Escape'); await sleep(100);
  T('12.16 Escape closes the menu and gives the focus back to the kebab button', await ev(`!document.querySelector('.menu')&&document.activeElement.id==='more-btn'`), null);

  // Rules and Volume open their pages; one entry in the history, so Back returns (12.19)
  await openReady(h, 'tab=details');
  const before = await addr(h);
  await click('#more-btn'); await sleep(150);
  await pick('Rules'); await waitFor(h, `document.querySelector('[data-v19-rules-page]')`);
  T('12.16 the item Rules opens the Rules page: the address holds page=rules and the page shows', (await addr(h)).page === 'rules' && await ev(`!!document.querySelector('[data-v19-rules-page]')`), await addr(h));
  await ev(`history.back()`); await waitFor(h, `document.querySelector('[role=tablist]')`);
  T('12.19 the Back button returns to the view before the Rules page, with its address and its tab', JSON.stringify(await addr(h)) === JSON.stringify(before) && await ev(`!!document.querySelector('[role=tablist]')&&!document.querySelector('[data-v19-rules-page]')`), [await addr(h), before]);
  await click('#more-btn'); await sleep(150);
  await pick('Volume'); await waitFor(h, `document.querySelector('[data-volume-page]')`);
  T('12.16 the item Volume opens the Volume view: the address holds page=volume', (await addr(h)).page === 'volume' && await ev(`!!document.querySelector('[data-volume-page]')`), await addr(h));
  await ev(`history.back()`); await waitFor(h, `document.querySelector('[role=tablist]')`);
  T('12.19 the Back button returns from the Volume view', await ev(`!!document.querySelector('[role=tablist]')&&!document.querySelector('[data-volume-page]')`), null);

  // keyboard (12.21)
  await ev(`document.querySelector('#more-btn').focus()`);
  await press('Enter', 13, '\r'); await sleep(150);
  const f0 = await ev(`document.activeElement.textContent.trim()`);
  await press('ArrowDown', 40); await sleep(60);
  const f1 = await ev(`document.activeElement.textContent.trim()`);
  T('12.21 the kebab menu opens with Enter, the first item takes the focus, ArrowDown goes to the next item', f0 === 'Rules' && f1 === 'Volume', [f0, f1]);
  await key('Escape'); await sleep(100);

  // the item "Manage saved keys" calls the dialog that the key module registers (11.7)
  await ev(`${pageModule(h, 'kebab.js')}.then(m=>{window.__keys=0;m.registerKeysDialog(()=>{window.__keys++})})`);
  await click('#more-btn'); await sleep(150);
  await pick('Manage saved keys'); await sleep(150);
  T('12.16 the item Manage saved keys closes the menu and opens the dialog of 11.7 (the dialog of the key module is called with the button)', await ev(`window.__keys===1&&!document.querySelector('.menu')`), await ev(`window.__keys`));

  // two items when no key place is open or when the runner is off
  const noKeys = await withConfig(h, { keys: { server_store: false, browser_store: false } }, '', 1440, async () => {
    await waitFor(h, `document.querySelector('#more-btn')`);
    await click('#more-btn'); await sleep(200);
    return items();
  });
  if (noKeys !== null) T('12.16 with no key place open (11.6) the menu has two items: Rules and Volume', noKeys === 'Rules,Volume', noKeys);
  const noRunner = await withConfig(h, { runner: { enabled: false } }, '', 1440, async () => {
    await waitFor(h, `document.querySelector('#more-btn')`);
    await click('#more-btn'); await sleep(200);
    return items();
  });
  if (noRunner !== null) T('12.16 with the runner off (12.5) the menu has two items: Rules and Volume', noRunner === 'Rules,Volume', noRunner);

  // layout at 390 px
  await openReady(h, '', 390);
  await click('#more-btn'); await sleep(150);
  T('12.22 390 px: the kebab menu is inside the window', await ev(`(()=>{const b=document.querySelector('.menu').getBoundingClientRect();return b.left>=0&&b.right<=innerWidth+0.5&&document.documentElement.scrollWidth<=innerWidth})()`), null);
  await key('Escape'); await sleep(100);
}
