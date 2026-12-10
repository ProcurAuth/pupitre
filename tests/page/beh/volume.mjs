// SPDX-License-Identifier: MIT OR Apache-2.0
// The Volume view (12.17). Group: F2 (see sections.json).
// The old bind page is gone (6.10): the view is read-only and shows the facts of GET /api/tree (5.9).
import { addr, get, openReady, waitFor, withConfig } from './f2_util.mjs';

export default async function (h) {
  const { ev, pj, T, click, sleep } = h;
  const FACTS_OBJ = `Object.fromEntries([...document.querySelectorAll('[data-volume-page] [data-fact]')].map(x=>[x.getAttribute('data-fact'),x.textContent.trim()]))`;
  const FACTS = `JSON.stringify(${FACTS_OBJ})`;

  await openReady(h, 'page=volume&theme=light');
  const tree = await get(h, 'api/tree');
  const v = tree.volume;
  await waitFor(h, `document.querySelector('[data-volume-page] h2')`);
  const r = pj(await ev(`JSON.stringify({title:document.querySelector('[data-volume-page] h2').textContent,facts:${FACTS_OBJ},btn:document.querySelectorAll('#app-main button:not(.lnk)').length,inputs:document.querySelectorAll('#app-main input,#app-main textarea,#app-main select').length,tabs:!!document.querySelector('[role=tablist]'),sel:document.querySelector('#v18-sel').innerText.trim(),text:document.querySelector('#app-main').innerText})`));
  T('12.17 the Volume view shows the name of the volume and the profile', r.title === 'Volume' && r.facts.Volume === v.id && r.facts.Profile === v.profile, r.facts);
  T('12.17 the view shows the path of the volume (profile volume), the counts of playbooks, inventories and roles, the count of refused files, the history_keep value and the rescan interval',
    r.facts.Path === v.path && r.facts.Playbooks === String(v.counts.playbooks) && r.facts.Inventories === String(v.counts.inventories) && r.facts.Roles === String(v.counts.roles) && r.facts['Refused files'] === String(v.counts.refused) && r.facts['History kept'] === String(v.history_keep) && r.facts['Rescan interval'] === `${v.rescan_interval_s} s`, r.facts);
  T('12.17 the Volume view is read-only: no path field, no input and no button (the refused files are links)', r.inputs === 0 && r.btn === 0 && !/Bind|Unbind|Save/.test(r.text), [r.inputs, r.btn]);
  T('12.17 the tab bar does not show and the header selector shows "Volume"', !r.tabs && r.sel === 'Volume', r.sel);

  // the list of refused files: each file is a link that opens Details on it
  const links = pj(await ev(`JSON.stringify([...document.querySelectorAll('[data-volume-page] a[data-refused-file]')].map(a=>({t:a.textContent,href:a.getAttribute('href'),title:a.title})))`));
  T('12.17 the list holds each refused file as a link with its rule ids', links.length === v.refused_files.length && links.every((l, i) => l.t.startsWith(v.refused_files[i].path)) && links.every((l, i) => l.t.includes(v.refused_files[i].rules.join(', '))), links);
  await ev(`document.querySelector('[data-volume-page] a[data-refused-file]').click()`);
  await waitFor(h, `document.querySelector('[role=tablist]')`);
  const a = await addr(h);
  T('12.17 a press on a refused file opens Details on it: the address has tab=details and file=<path>; the pair is the first pair of the tree', a.tab === 'details' && a.file === v.refused_files[0].path && !('page' in a) && a.inv === tree.inventories[0].name && a.pb === tree.playbooks[0].path, a);
  await ev(`history.back()`);
  await waitFor(h, `document.querySelector('[data-volume-page]')`);
  T('12.19 the Back button returns to the Volume view', (await addr(h)).page === 'volume', await addr(h));

  // with a pair in the address, the link keeps the pair
  await openReady(h, 'inv=staging&pb=playbooks/proxy/deploy-proxy.yml');
  await ev(`document.querySelector('#more-btn').click()`); await sleep(150);
  await ev(`[...document.querySelectorAll('.menu .menu__item')].find(b=>b.textContent.trim()==='Volume').click()`);
  await waitFor(h, `document.querySelector('[data-volume-page] a[data-refused-file]')`);
  await ev(`document.querySelector('[data-volume-page] a[data-refused-file]').click()`);
  await waitFor(h, `document.querySelector('[role=tablist]')`);
  T('12.17 a link of the list keeps the pair of the address (staging, deploy-proxy.yml)', (await addr(h)).inv === 'staging' && (await addr(h)).pb === 'playbooks/proxy/deploy-proxy.yml', await addr(h));

  // the Volume view has the data of the tree again after a reload; no refused file gives one line
  await openReady(h, 'page=volume&theme=dark', 390);
  T('12.22 390 px, dark theme: no horizontal overflow and the facts stay readable', await ev(`document.documentElement.scrollWidth<=innerWidth&&!!document.querySelector('[data-volume-page]')`), null);
  await openReady(h, 'page=volume');
  T('12.17 the view stays after a reload (the address holds page=volume)', await ev(`!!document.querySelector('[data-volume-page] h2')`), await addr(h));

  // the other profile: the path and the rescan interval are absent
  const other = await withConfig(h, { profile: 'postgres' }, 'page=volume', 1440, async () => {
    await waitFor(h, `document.querySelector('[data-volume-page] h2')`);
    return pj(await ev(FACTS));
  });
  if (other) T('12.17 in the profile postgres the view has no path and no rescan interval', other.Profile === 'postgres' && !('Path' in other) && !('Rescan interval' in other) && 'History kept' in other, other);
  void click;
}
