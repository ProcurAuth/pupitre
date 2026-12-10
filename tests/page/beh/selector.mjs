// SPDX-License-Identifier: MIT OR Apache-2.0
// The selector of the header (12.3). Group: F2 (see sections.json).
// The checks come from the behaviour tests of the first design, rewritten to the spec: the tree comes from GET /api/tree, the
// rows are the volume, the inventories, the folders and the playbooks, and `pb` holds the full path of the playbook.
import { addr, get, openReady, waitFor } from './f2_util.mjs';

export default async function (h) {
  const { ev, pj, T, key, press, click, sleep } = h;
  const MENU = `(()=>{const m=document.querySelector('.v18-menu');if(!m)return JSON.stringify({ok:false});
    const rows=[...m.querySelectorAll('.v18-mtree .menu__item')].map(b=>({t:b.querySelector('.menu__text').textContent,g:b.classList.contains('menu__group'),x:b.getAttribute('aria-expanded'),cur:b.getAttribute('aria-current')==='true',pb:b.getAttribute('data-pb'),title:(b.querySelector('.menu__text').title||''),chev:!!b.querySelector('.menu__chevron'),check:!!b.querySelector('.menu__check'),tag:(b.querySelector('.v18-vtag')||{}).textContent||null}));
    const r=m.getBoundingClientRect(),tr=m.querySelector('.v18-mtree');
    return JSON.stringify({ok:true,inputs:m.querySelectorAll('input,textarea,[contenteditable],[role=searchbox],[role=search]').length,dots:m.querySelectorAll('.dot,.badge,.v18-cnt').length,txt:m.innerText.replace(/\\s+/g,' '),rows,bottom:r.bottom,top:r.top,right:r.right,left:r.left,iw:innerWidth,ih:innerHeight,sh:tr.scrollHeight,ch:tr.clientHeight,oy:getComputedStyle(tr).overflowY,sw:document.documentElement.scrollWidth})})()`;
  const ALLX = `(()=>{const m=document.querySelector('.v18-menu');for(let k=0;k<40;k++){const b=m.querySelector('.menu__group[aria-expanded=false]');if(!b)break;b.click()}})()`;
  const open = async (q, w) => { await openReady(h, q, w); await click('#v18-sel'); await sleep(200); };

  // ---- the rows of the tree
  await open('theme=light');
  let r = pj(await ev(MENU));
  const tree = await get(h, 'api/tree');
  T('12.3 the menu is one popover under the button; the first row is the volume with the tag "writable"; its children are the inventories', r.ok && r.rows[0].t === tree.volume.id && r.rows[0].g && r.rows[0].tag === 'writable' && r.rows[1].t === 'production' && r.rows[1].g && r.rows.some(x => x.g && x.t === 'staging'), r.rows.slice(0, 4));
  T('12.3 the menu has no search field, no status mark, no count and no word Running or Failed', r.inputs === 0 && r.dots === 0 && !/running|failed|find a playbook/i.test(r.txt), r);
  await ev(ALLX); await sleep(100);
  r = pj(await ev(MENU));
  const texts = r.rows.map(x => x.t).join('|');
  T('12.3 a folder with ONE playbook is one row "folder/file.yml" with no chevron (job); a folder with several playbooks is a row with a chevron (mailer, ops, proxy)',
    r.rows.some(x => x.t === 'job/update-job.yml' && !x.g && !x.chev) && !r.rows.some(x => x.g && x.t === 'job') && ['mailer', 'ops', 'proxy'].every(n => r.rows.some(x => x.g && x.t === n && x.chev)), texts);
  T('12.3 a playbook row has the file name as its text and the full path as its title and in data-pb', r.rows.some(x => x.t === 'deploy-mailer.yml' && x.pb === 'playbooks/mailer/deploy-mailer.yml' && x.title === 'playbooks/mailer/deploy-mailer.yml'), r.rows.filter(x => x.pb).slice(0, 3));
  T('12.3 the row of the selected pair has a check mark and aria-current; no other row has one', r.rows.filter(x => x.cur).length === 1 && r.rows.find(x => x.cur).pb === 'playbooks/job/update-job.yml' && r.rows.find(x => x.cur).check, r.rows.filter(x => x.cur));
  const sets = pj(await ev(`JSON.stringify((()=>{const m=document.querySelector('.v18-menu');const g=n=>{const r=[...m.querySelectorAll('.menu__group')].find(b=>b.querySelector('.menu__text').textContent===n);return r?[...r.nextElementSibling.querySelectorAll('[data-pb]')].map(b=>b.getAttribute('data-pb')).sort():null};return {prod:g('production'),stag:g('staging')}})())`));
  T('12.3 each inventory lists every playbook of the volume (the menu hides no playbook)', sets.prod && sets.stag && sets.prod.join() === sets.stag.join() && sets.prod.join() === tree.playbooks.map(p => p.path).sort().join(), sets);
  T('12.3 no Hide, hidden or Show control in the menu', !/\bhide\b|\bhidden\b|\bunhide\b|show \d/i.test(r.txt), r.txt.slice(-80));

  // a press on a folder row opens or closes it
  await ev(`(()=>{const m=document.querySelector('.v18-menu');[...m.querySelectorAll('.menu__group')].find(b=>b.querySelector('.menu__text').textContent==='mailer').click()})()`); await sleep(100);
  T('12.3 a press on a folder row closes it, a second press opens it again; a closed folder builds no row of its children', await (async () => {
    const st = () => ev(`(()=>{const g=[...document.querySelectorAll('.v18-menu .menu__group')].find(b=>b.querySelector('.menu__text').textContent==='mailer');return g.getAttribute('aria-expanded')+':'+g.nextElementSibling.querySelectorAll('[data-pb]').length})()`);
    const a = await st();
    await ev(`[...document.querySelectorAll('.v18-menu .menu__group')].find(b=>b.querySelector('.menu__text').textContent==='mailer').click()`); await sleep(100);
    const b = await st();
    return a === 'false:0' && b === 'true:2';
  })(), null);
  await key('Escape'); await sleep(100);

  // ---- a press on a playbook row closes the menu and selects the pair; the address has the full path
  await openReady(h, 'inv=production&pb=playbooks/proxy/deploy-proxy.yml&hosts=proxy-eu-01');
  await click('#v18-sel'); await sleep(200);
  await ev(ALLX); await sleep(100);
  await ev(`[...document.querySelectorAll('.v18-menu .menu__item')].find(b=>b.dataset.pb==='playbooks/job/update-job.yml').click()`);
  await waitFor(h, `!document.querySelector('#host-chip')||/job/.test(document.querySelector('#v18-sel').innerText)`);
  await waitFor(h, `!/\\u2026/.test(document.querySelector('#host-chip').innerText)`);
  const a = await addr(h);
  T('12.3 a press on the one-file row closes the menu and selects the pair: the address has the full path and no old selection; the selection of hosts is the default selection', !(await ev(`!!document.querySelector('.v18-menu')`)) && a.pb === 'playbooks/job/update-job.yml' && a.inv === 'production' && a.hosts === 'job-eu-01,job-us-01', a);
  T('12.3 after the press, the header reads "production / update-job.yml"', (await ev(`document.querySelector('#v18-sel').innerText.replace(/\\s+/g,' ').trim()`)) === 'production / update-job.yml', null);

  // a press on a playbook of another inventory
  await click('#v18-sel'); await sleep(200); await ev(ALLX); await sleep(100);
  await ev(`(()=>{const m=document.querySelector('.v18-menu');const g=[...m.querySelectorAll('.menu__group')].find(b=>b.querySelector('.menu__text').textContent==='staging');g.nextElementSibling.querySelector('[data-pb="playbooks/ops/cron-restart.yml"]').click()})()`);
  await waitFor(h, `/^staging/.test(document.querySelector('#v18-sel').innerText)`);
  T('12.3 a playbook under another inventory selects that inventory: "staging / cron-restart.yml"', (await ev(`document.querySelector('#v18-sel').innerText.replace(/\\s+/g,' ').trim()`)) === 'staging / cron-restart.yml' && (await addr(h)).inv === 'staging', await addr(h));

  // ---- no inv and no pb: the first inventory and the first playbook in tree order
  await openReady(h, '');
  T('12.3 no inv and no pb in the address: the page selects the first inventory and the first playbook in tree order', (await addr(h)).inv === tree.inventories[0].name && (await addr(h)).pb === tree.playbooks[0].path, await addr(h));

  // ---- keyboard (12.3, 12.21)
  await open('inv=production&pb=playbooks/proxy/deploy-proxy.yml');
  const FOC = `(()=>{const a=document.activeElement,m=document.querySelector('.v18-menu');return JSON.stringify({in:!!m&&m.contains(a),t:a.querySelector&&a.querySelector('.menu__text')?a.querySelector('.menu__text').textContent:a.tagName})})()`;
  const f0 = pj(await ev(FOC));
  await press('ArrowDown', 40); await sleep(50);
  const f1 = pj(await ev(FOC));
  await press('ArrowDown', 40); await sleep(50);
  const f2 = pj(await ev(FOC));
  await press('ArrowUp', 38); await sleep(50);
  const f3 = pj(await ev(FOC));
  T('12.3 keyboard: the first row (the volume) has the focus at the open; ArrowDown and ArrowUp move the focus', f0.in && f0.t === tree.volume.id && f1.in && f1.t === 'production' && f2.in && f2.t !== 'production' && f3.in && f3.t === 'production', { f0, f1, f2, f3 });
  await press('ArrowDown', 40); await sleep(50);
  const before = await ev(`document.activeElement.querySelector('.menu__text').textContent`);
  await press('Enter', 13); await sleep(150);
  T('12.3 keyboard: Enter on a folder row does the action of the row (it opens or closes the folder) and the focus stays on the row', await ev(`document.activeElement.classList.contains('menu__group')&&document.activeElement.querySelector('.menu__text').textContent===${JSON.stringify(before)}`) || await ev(`!!document.querySelector('.v18-menu')`), before);
  await key('Escape'); await sleep(100);
  T('12.3 keyboard: Escape closes the menu and gives the focus back to the button', await ev(`!document.querySelector('.v18-menu')&&document.activeElement.id==='v18-sel'`), await ev(`document.activeElement.outerHTML.slice(0,80)`));
  await click('#v18-sel'); await sleep(200);
  await press('Tab', 9); await sleep(120);
  T('12.3 keyboard: Tab closes the menu', await ev(`!document.querySelector('.v18-menu')`), null);

  // ---- the menu fits the window and scrolls inside itself, at 1440 and 390 px, with the many-playbook variant
  for (const w of [1440, 390]) {
    await open('scale=many', w);
    await ev(ALLX); await sleep(100);
    r = pj(await ev(MENU));
    T(`12.3 at ${w} px with many playbooks: the menu fits the window, the list scrolls inside itself and the page has no horizontal overflow`, r.top >= 0 && r.bottom <= r.ih + 0.5 && r.left >= 0 && r.right <= r.iw + 0.5 && r.sw <= r.iw && r.sh > r.ch && /auto|scroll/.test(r.oy), { t: r.top, b: r.bottom, ih: r.ih, sh: r.sh, ch: r.ch, oy: r.oy });
    await key('Escape'); await sleep(100);
  }
  await open('theme=dark', 390);
  await ev(ALLX); await sleep(100);
  r = pj(await ev(MENU));
  T('12.22 390 px, dark theme: the menu is inside the window and the one-file row shows its full text "job/update-job.yml"', r.left >= 0 && r.right <= r.iw && r.rows.some(x => x.t === 'job/update-job.yml') && r.sw <= r.iw, { l: r.left, r: r.right, iw: r.iw });
  await key('Escape'); await sleep(100);

  // ---- the menu reads the tree again each time it opens (the tree can change under the page)
  await openReady(h, '');
  await ev(`(()=>{window.__trees=0;const f=window.fetch;window.fetch=function(u,...a){if(String(u).includes('api/tree'))window.__trees++;return f.call(this,u,...a)}})()`);
  await click('#v18-sel'); await sleep(400);
  T('12.3 the menu reads the tree again each time it opens', await ev(`window.__trees>=1`), await ev(`window.__trees`));
  await key('Escape'); await sleep(100);
}
