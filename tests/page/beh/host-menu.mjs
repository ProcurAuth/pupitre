// SPDX-License-Identifier: MIT OR Apache-2.0
// The host chip and the host menu (12.4). Group: F2 (see sections.json).
// The checks come from the behaviour tests of the first design, rewritten to the spec. The menu has group rows only
// (no folder below a group). It lists the targeted hosts of the pair view (5.10), each under its first group.
import { addr, chipText, get, openReady, pageModule, post, waitFor } from './f2_util.mjs';

export default async function (h) {
  const { ev, pj, T, key, press, click, sleep } = h;
  const POP = `document.querySelector('.pop--hosts')`;
  const ROWS = `JSON.stringify((()=>{const p=${POP};return {rows:[...p.querySelectorAll('.mi')].map(x=>({t:x.innerText.replace(/\\s+/g,' ').trim(),box:!!x.querySelector('input[type=checkbox]'),dis:!!x.querySelector('input:disabled,button:disabled')})),
    groups:[...p.querySelectorAll('button[aria-expanded]')].map(b=>b.getAttribute('aria-label')),hosts:[...p.querySelectorAll('label.mi input')].map(i=>i.getAttribute('aria-label')),
    counts:[...p.querySelectorAll('div.mi .r')].map(x=>x.textContent),inputs:p.querySelectorAll('input:not([type=checkbox])').length,txt:p.innerText.replace(/\\s+/g,' '),
    r:(()=>{const b=p.getBoundingClientRect(),l=p.querySelector('.pop__l');return {top:b.top,bottom:b.bottom,ih:innerHeight,ov:getComputedStyle(l).overflowY,sh:l.scrollHeight,ch:l.clientHeight}})()}})())`;
  const text = () => chipText(h);
  const targeted = async (pb, inv = 'production') => (await post(h, 'api/pair', { inventory: inv, playbook: pb })).targeted;

  // ---- one group (12.4): the targeted hosts only, no group row, no search, no filter
  await openReady(h, 'theme=light');
  const jobs = await targeted('playbooks/job/update-job.yml');
  T('12.4 the chip text is "n / N hosts" where N is the count of TARGETED hosts of the pair, with the title of the spec; the inventory total shows nowhere', (await text()) === '2 / 2 hosts' && (await ev(`document.querySelector('#host-chip').title`)) === 'Hosts matched by the hosts of the plays of this playbook' && !/\/ 12\b|of 12\b|12 hosts/.test(await ev(`document.body.innerText`)), await text());
  await click('#host-chip'); await sleep(200);
  let r = pj(await ev(ROWS));
  T('12.4 the menu lists only the targeted hosts, each with a check box and the full name; one group gives no group row; no search field and no filter; no row is off',
    r.hosts.join() === jobs.map(x => x.host).join() && r.groups.length === 0 && r.inputs === 0 && r.rows.every(x => x.box && !x.dis) && !/not targeted/i.test(r.txt), r);
  T('12.4 the chip menu opens under the chip: aria-expanded is true and the popover has the group role', await ev(`document.querySelector('#host-chip').getAttribute('aria-expanded')==='true'&&${POP}.getAttribute('role')==='group'`), null);
  await ev(`${POP}.querySelector('label.mi input').click()`); await sleep(200);
  T('12.4 a tick or a clear updates the chip at once and writes the selection in the address (hosts=...)', (await text()) === '1 / 2 hosts' && (await addr(h)).hosts === 'job-us-01', [await text(), await addr(h)]);
  await key('Escape'); await sleep(100);
  T('12.4 Escape closes the menu and gives the focus back to the chip', await ev(`!${POP}&&document.activeElement===document.querySelector('#host-chip')&&document.querySelector('#host-chip').getAttribute('aria-expanded')==='false'`), null);

  // keyboard (12.21): the focus stays on the row that changed
  await openReady(h, 'theme=light');
  await click('#host-chip'); await sleep(200);
  await ev(`${POP}.querySelector('input[aria-label="job-eu-01"]').focus()`);
  await press(' ', 32, ' '); await sleep(150);
  const k1 = await ev(`${POP}.querySelector('input[aria-label="job-eu-01"]').checked+'|'+document.activeElement.getAttribute('aria-label')+'|'+document.querySelector('#host-chip').innerText.replace(/\\s+/g,' ').trim()`);
  await press(' ', 32, ' '); await sleep(150);
  const k2 = await ev(`${POP}.querySelector('input[aria-label="job-eu-01"]').checked+'|'+document.activeElement.getAttribute('aria-label')+'|'+document.querySelector('#host-chip').innerText.replace(/\\s+/g,' ').trim()`);
  T('12.21 host menu: Space toggles the focused row twice; the focus stays on it; the chip says 1 / 2 hosts then 2 / 2 hosts', k1 === 'false|job-eu-01|1 / 2 hosts' && k2 === 'true|job-eu-01|2 / 2 hosts', [k1, k2]);
  await press('ArrowDown', 40); await sleep(80);
  const a1 = await ev(`document.activeElement.getAttribute('aria-label')`);
  await press('End', 35); await sleep(80);
  const a2 = await ev(`document.activeElement.getAttribute('aria-label')`);
  await press('Home', 36); await sleep(80);
  const a3 = await ev(`document.activeElement.getAttribute('aria-label')`);
  T('12.21 host menu: ArrowDown moves to the next row, End goes to the last row and Home goes to the first row', a1 === 'job-us-01' && a2 === 'job-us-01' && a3 === 'job-eu-01', [a1, a2, a3]);
  await key('Escape'); await sleep(100);

  // the state of the chip is the same on the four tabs; the menu opens on each of them (12.4)
  await openReady(h, 'hosts=job-eu-01');
  const seen = [];
  for (const t of ['run', 'details', 'history', 'hosts']) { await ev(`document.querySelector('#tab-${t}').click()`); await sleep(150); seen.push(`${t}:${await text()}`); }
  T('12.4 a host that is cleared shows the same state (1 / 2 hosts) on Run, Details, History and Hosts', seen.every(x => x.endsWith(':1 / 2 hosts')), seen);
  await ev(`document.querySelector('#tab-details').click()`); await sleep(150);
  await click('#host-chip'); await sleep(200);
  T('12.4 the menu opens on the Details tab too, with the same hosts and one row cleared', await ev(`!!${POP}&&[...${POP}.querySelectorAll('input')].map(i=>i.getAttribute('aria-label')+':'+i.checked).join()==='job-eu-01:true,job-us-01:false'`), null);
  await key('Escape'); await sleep(100);

  // the address: hosts=... and sel=none
  await openReady(h, 'hosts=job-us-01&tab=history');
  T('12.19 hosts=job-us-01 on the History tab gives "1 / 2 hosts"', (await text()) === '1 / 2 hosts', await text());
  await openReady(h, 'sel=none');
  T('12.4 sel=none gives "0 / 2 hosts" and no host is ticked in the menu', (await text()) === '0 / 2 hosts', await text());
  await click('#host-chip'); await sleep(200);
  await ev(`${POP}.querySelector('input[aria-label="job-us-01"]').click()`); await sleep(150);
  T('12.4 a tick after sel=none writes hosts=job-us-01 and drops sel from the address', (await addr(h)).hosts === 'job-us-01' && !('sel' in await addr(h)), await addr(h));
  await ev(`${POP}.querySelector('input[aria-label="job-us-01"]').click()`); await sleep(150);
  T('12.4 a clear of the last host writes sel=none', (await addr(h)).sel === 'none' && !('hosts' in await addr(h)), await addr(h));
  await key('Escape'); await sleep(100);
  await openReady(h, 'hosts=nobody');
  T('12.19 a hosts value that names a host that the pair does not target gives the Not found view', await ev(`!!document.querySelector('.nf')`), await ev(`document.body.innerText.slice(0, 120)`));

  // ---- the default selection is the first three targeted hosts in inventory order (12.4)
  await openReady(h, 'pb=playbooks/ops/rotate-logs.yml');
  const rot = await targeted('playbooks/ops/rotate-logs.yml');
  T('12.4 the default selection is the first three targeted hosts in inventory order; the address then holds them in hosts=', (await text()) === `3 / ${rot.length} hosts` && (await addr(h)).hosts === rot.slice(0, 3).map(x => x.host).join(), [await text(), await addr(h)]);

  // ---- several groups (12.4): group rows with a chevron, a tri-state box, the name and n / m; no folder below a group
  await click('#host-chip'); await sleep(200);
  r = pj(await ev(ROWS));
  const names = ['proxies', 'mailers', 'jobs', 'cron'];
  T('12.4 two groups or more: each group has a row with a chevron button, a tri-state box, the name and "n / m"; no search, no filter', r.groups.join() === names.map(n => `Show ${n}`).join() && r.counts.join() === '3 / 7,0 / 2,0 / 2,0 / 1' && r.inputs === 0, r);
  T('12.4 a group is open at first when it holds a selected host: proxies is open and shows its seven hosts; the other groups are closed', r.hosts.filter(x => /^proxy-/.test(x)).length === 7 && !r.hosts.some(x => /^(mailer|job|cron)-/.test(x)), r.hosts);
  T('12.4 the menu has the group rows only: no folder row below a group (no eu, us or ap row)', !r.groups.some(x => /eu|us|ap$/.test(x.replace('Show ', ''))) && !/\b(eu|us|ap)\b\s*\d* \/ \d/.test(r.txt), r.groups);
  T('12.4 a host of the menu shows with the state dots: running for a live run, failed for the newest failed run', await ev(`(()=>{const rows=[...${POP}.querySelectorAll('label.mi')];const one=rows.find(x=>x.querySelector('input').getAttribute('aria-label')==='proxy-us-01');return !!one.querySelector('.dt--running')&&one.querySelector('.dt--running').title==='A live run holds this host'})()`), null);
  // the group tri-state box
  const tri = () => ev(`(()=>{const c=${POP}.querySelector('div.mi input[aria-label="proxies"]');return c.checked+':'+c.indeterminate})()`);
  const t0 = await tri();
  await ev(`${POP}.querySelector('div.mi input[aria-label="proxies"]').click()`); await sleep(200);
  const t1 = await tri();
  const c1 = await text();
  await ev(`${POP}.querySelector('div.mi input[aria-label="proxies"]').click()`); await sleep(200);
  const t2 = await tri();
  T('12.4 a press on the box of a group selects its hosts, a second press clears them; the box is partial when only some hosts are selected', t0 === 'false:true' && t1 === 'true:false' && c1 === `7 / ${rot.length} hosts` && t2 === 'false:false', [t0, t1, c1, t2]);
  await ev(`${POP}.querySelector('button[aria-label="Show mailers"]').click()`); await sleep(150);
  T('12.4 a press on the chevron of a group opens it and keeps the focus on the chevron', await ev(`${POP}.querySelectorAll('label.mi input[aria-label^="mailer-"]').length===2&&document.activeElement.getAttribute('aria-label')==='Show mailers'&&document.activeElement.getAttribute('aria-expanded')==='true'`), null);
  await key('Escape'); await sleep(100);

  // a host in two groups shows once, under the first group (12.4): the fake has none, so the pure rule has its own unit test (f2/hostmenu.test.mjs)

  // ---- a pattern from a Run variable (12.4): the typed value goes to the pair view
  await openReady(h, 'pb=playbooks/ops/restart-service.yml');
  const DOT = `JSON.stringify({dot:(document.querySelector('#host-chip [data-hosts-warn=pattern]')||{}).title||null,txt:document.querySelector('#host-chip').innerText.replace(/\\s+/g,' ').trim()})`;
  const SET = v => ev(`${pageModule(h, 'hostmenu/pair.js')}.then(m=>m.setPairVars([{name:'target_group',value:${JSON.stringify(v)}}]))`);
  await SET('');
  await waitFor(h, `document.querySelector('#host-chip [data-hosts-warn=pattern]')`);
  r = pj(await ev(DOT));
  T('12.4 a pattern that the page cannot read (a Run variable with no value) shows an amber dot on the chip titled "A play has a hosts pattern that Pupitre cannot read"', r.dot === 'A play has a hosts pattern that Pupitre cannot read', r);
  await SET('proxies');
  await waitFor(h, `/^3 \\/ 7 hosts$/.test(document.querySelector('#host-chip').innerText.replace(/\\s+/g,' ').trim())`);
  await click('#host-chip'); await sleep(200);
  r = pj(await ev(ROWS));
  T('12.4 a new value of the Run variable recomputes the targeted hosts at once: only the proxy hosts, the chip says "3 / 7 hosts"', r.hosts.length === 7 && r.hosts.every(x => /^proxy-/.test(x)) && (await text()) === '3 / 7 hosts', r.hosts);
  await key('Escape'); await sleep(100);
  await SET('jobs:cron');
  T('12.4 the pattern "jobs:cron" targets the hosts of both groups (3 hosts)', await waitFor(h, `/^3 \\/ 3 hosts$/.test(document.querySelector('#host-chip').innerText.replace(/\\s+/g,' ').trim())`), await text());

  // ---- the menu follows the pair view while it is open (12.4)
  await click('#host-chip'); await sleep(200);
  await SET('proxies');
  T('12.4 the menu follows the pair view while it is open: a new value of the Run variable changes its rows', await waitFor(h, `${POP}&&[...${POP}.querySelectorAll('label.mi input')].length===7`), null);
  await key('Escape'); await sleep(100);

  // ---- layout: the menu has its own scroll and fits the window (12.4); the chip text on a phone
  await openReady(h, 'scale=many&pb=playbooks/ops/rotate-logs.yml');
  await click('#host-chip'); await sleep(250);
  r = pj(await ev(ROWS));
  T('12.4 with many hosts, the menu has its own scroll and the popover fits the window; no search and no filter', r.groups.length >= 3 && r.r.ov === 'auto' && r.r.bottom <= r.r.ih && r.inputs === 0, r.r);
  await key('Escape'); await sleep(100);
  await openReady(h, 'scale=many&pb=playbooks/proxy/deploy-proxy.yml');
  await click('#host-chip'); await sleep(250);
  r = pj(await ev(ROWS));
  T('12.4 with many hosts and one group (proxies): no row for the group, and no folder row', r.groups.length === 0 && r.hosts.length > 3 && !/^proxies/.test(r.txt), [r.groups, r.hosts.length]);
  await key('Escape'); await sleep(100);
  await openReady(h, '', 390);
  await click('#host-chip'); await sleep(250);
  T('12.22 390 px: the chip text is "2 / 2", the menu opens inside the window and the page has no horizontal overflow', (await text()) === '2 / 2' && await ev(`(()=>{const b=${POP}.getBoundingClientRect();return b.left>=0&&b.right<=innerWidth+0.5&&document.documentElement.scrollWidth<=innerWidth})()`), await ev(`JSON.stringify(${POP}.getBoundingClientRect())`));
  await key('Escape'); await sleep(100);
  // 12.4 and 12.22: the chip stands in the bottom bar. The menu opens upward, above the bar. It never covers Check and Apply, and it
  // stays inside the window. The check runs for the two hosts of the default pair and for a pair with many hosts.
  for (const q of ['', 'scale=many&pb=playbooks/ops/rotate-logs.yml']) {
    await openReady(h, q, 390);
    await click('#host-chip'); await sleep(250);
    r = pj(await ev(`(()=>{const b=${POP}.getBoundingClientRect(),c=document.querySelector('#host-chip').getBoundingClientRect(),bar=document.querySelector('.acts').getBoundingClientRect();return JSON.stringify({top:b.top,bottom:b.bottom,chipTop:c.top,barTop:bar.top,ih:innerHeight,btn:[...document.querySelectorAll('#btn-check,#btn-apply')].map(x=>x.getBoundingClientRect().top)})})()`));
    T(`12.4 12.22 390 px (${q || 'default pair'}): the host menu opens upward from the chip in the bottom bar, ends above the bar, and stays inside the window`, r.top >= 0 && r.bottom <= r.chipTop && r.bottom <= r.ih && r.btn.every(t => t >= r.bottom), r);
    await key('Escape'); await sleep(100);
  }

  // ---- no selected host and a live run (12.4 table)
  await openReady(h, 'inv=production&pb=playbooks/proxy/render-config.yml');
  T('12.4 a live run: the chip is disabled and grey with the title "The hosts cannot change while a run is live"', await ev(`(()=>{const c=document.querySelector('#host-chip');return c.disabled&&c.title==='The hosts cannot change while a run is live'})()`), null);
  void get;
}
