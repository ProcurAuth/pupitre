// SPDX-License-Identifier: MIT OR Apache-2.0
// The Hosts tab. Group: F4 (see sections.json).
// The checks come from the behaviour tests of the first design. Their logic is unchanged.
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import { shared } from './common.mjs';
import { adapt, R_APPLY } from './history_util.mjs';

export default async function (h) {
  const { send, sleep, pj, key, press, click, mouse, center, pill, q1, FP, CHIPTXT, errs, html } = h;
  const { open, openH, ev, T } = adapt(h);
  const { phone, DET, JV, EJ, DEE, MC, RGB, CMD, ARGV, PYRT, inp, hostCheck, untick, TOP, FRQ } = shared(h);
  let r;
// ---- Hosts tab: no host table, no Find host, no All|Selected filter, no checkbox; the strip All + the SELECTED hosts
const HT = `JSON.stringify({sw:document.querySelectorAll('[role=tabpanel] [role=switch]').length,txt:document.querySelector('[role=tabpanel]').innerText.replace(/\\s+/g,' '),strip:[...document.querySelectorAll('.v18-hrow1 .v18-t1')].map(b=>b.textContent.trim()),dots:document.querySelectorAll('.v18-hrow1 .v18-t1 .dot').length,sel:document.querySelector('.v18-t1[aria-selected=true]').textContent.trim(),find:!!document.querySelector('.hfind,input[placeholder="Find host"]'),seg:!!document.querySelector('.hseg'),ck:document.querySelectorAll('input.ht__ck').length,tbl:!!document.querySelector('.ht,.ht__r,.pager'),mx:!!document.querySelector('.mx'),vr:document.querySelectorAll('.vr').length,flt:!!document.querySelector('input[aria-label="Filter variables"]'),diff:!!document.querySelector('[data-vf-differs]'),prec:/Weakest to strongest/.test(document.querySelector('[role=tabpanel]').innerText)})`;
await open('tab=hosts&pb=deploy-proxy.yml&theme=light');
r = pj(await ev(HT));
T('Hosts tab / All: no host table, no Find host, no All | Selected N filter, no row checkbox, no pager', !r.tbl && !r.find && !r.seg && r.ck === 0 && !/Selected \d|Find host/.test(r.txt), r);
T('Hosts tab / All: only the variables matrix, the precedence line, Filter variables and the Differs between hosts switch (the only switch of the tab)', r.mx && r.flt && r.diff && r.prec && r.vr === 0 && r.sw === 1, r);
T('Hosts tab: sub-tabs = All + one tab for each SELECTED host (proxy-eu-01, proxy-eu-02, proxy-eu-03), a status dot on each host tab, All selected', r.strip.join() === 'All,proxy-eu-01,proxy-eu-02,proxy-eu-03' && r.dots === 3 && r.sel === 'All', r);
T('Hosts tab (before the matrix): no All variables, Used by this playbook, Show equal values', !/All variables|Used by|Show equal/i.test(r.txt), r.txt.slice(0, 160));
await click('.v18-t1[data-host="proxy-eu-01"]'); await sleep(120);
r = pj(await ev(`JSON.stringify({sel:document.querySelector('.v18-t1[aria-selected=true]').textContent.trim(),names:[...new Set([...document.querySelectorAll('.vr__a')].map(a=>a.textContent.trim()))],used:window.__seed.pbOf('deploy-proxy.yml').hv,mx:!!document.querySelector('.mx')})`));
T('Hosts tab: a click on the tab of a selected host opens it', r.sel === 'proxy-eu-01' && !r.mx, r);
T('Hosts tab / host: only the variables used by the playbook, rows name | i | field', r.names.length === r.used.length && r.names.every(n => r.used.includes(n)), r.names);
T('Hosts tab / host: Ansible role default shows as a value (alts_retry_count = 2)', await ev(`document.querySelector('input[aria-label=proxy_service_alts_retry_count]').value==='2'`), null);
await ev(`(()=>{const f=document.querySelector('input[aria-label=proxy_service_site]');f.focus();f.value='eu-9';f.dispatchEvent(new Event('change',{bubbles:true}))})()`); await sleep(100);
T('editing a host value writes into host_vars and shows a small toast', await ev(`document.querySelector('.toast')&&/^written to inventories\\/production\\/host_vars\\/proxy-eu-01\\.yml$/.test(document.querySelector('.toast').textContent)`) && (await ev(`fetch('api/files?path=inventories%2Fproduction%2Fhost_vars%2Fproxy-eu-01.yml').then(r=>r.json()).then(j=>j.text.indexOf('proxy_service_site: eu-9')>0)`)), await ev(`(document.querySelector('.toast')||{}).textContent`));
await click('.v18-t1[data-host=all]'); await sleep(100);
T('Hosts tab: the All tab comes back (matrix, no host rows)', await ev(`!!document.querySelector('.mx')&&document.querySelectorAll('.vr').length===0`), null);
// selection vs host tabs
await open('tab=hosts&host=proxy-ap-02&pb=deploy-proxy.yml&theme=light');
T('URL host=proxy-ap-02 (a host that is not selected): no tab for it, the Hosts tab shows All', await ev(`document.querySelector('.v18-t1[aria-selected=true]').textContent.trim()==='All'&&![...document.querySelectorAll('.v18-t1')].some(b=>b.textContent.trim()==='proxy-ap-02')`), await ev(`document.querySelector('.v18-t1[aria-selected=true]').textContent`));
await open('tab=hosts&host=proxy-eu-02&pb=deploy-proxy.yml&theme=light');
T('URL host=proxy-eu-02 (a selected host) opens that host tab', await ev(`document.querySelector('.v18-t1[aria-selected=true]').textContent.trim()==='proxy-eu-02'&&document.querySelectorAll('.vr').length>0`), await ev(`document.querySelector('.v18-t1[aria-selected=true]').textContent`));
await open('host=all&pb=deploy-proxy.yml&theme=light');
T('URL host=all is not a host name (12.19): the Not found view, no tab row', await ev(`/Not found/.test(document.body.innerText)&&!document.querySelector('[role=tab]')`), null);
await open('tab=hosts&pb=deploy-proxy.yml&theme=light');
T('URL tab=hosts opens the Hosts tab on All', await ev(`document.querySelector('[role=tab][aria-selected=true]').dataset.tab==='hosts'&&!!document.querySelector('.mx')`), null);
// the sub-tabs follow the host menu
await pill('proxy-us-01');
r = pj(await ev(HT));
T('Hosts tab: a host ticked in the menu adds the sub-tab of that host (inventory order), the matrix gets the column', r.strip.join() === 'All,proxy-eu-01,proxy-eu-02,proxy-eu-03,proxy-us-01' && r.sel === 'All', r);
await click('.v18-t1[data-host="proxy-us-01"]'); await sleep(100);
await pill('proxy-us-01');
T('Hosts tab: the open host tab unticked in the menu removes that sub-tab and the page returns to All', await ev(`document.querySelector('.v18-t1[aria-selected=true]').textContent.trim()==='All'&&![...document.querySelectorAll('.v18-t1')].some(b=>b.textContent.trim()==='proxy-us-01')`), await ev(`document.querySelector('.v18-hrow1').innerText`));
await open('tab=hosts&pb=deploy-proxy.yml&scale=many&theme=light');
r = pj(await ev(HT));
T('scale=many, Hosts tab: no table and no pager; the sub-tabs are All + the 3 selected hosts, not the 30 targeted hosts', !r.tbl && r.strip.length === 4 && r.mx, r);

// ---- Hosts: the filters of the old version
await open('tab=hosts&pb=deploy-proxy.yml&hosts=proxy-eu-01,proxy-eu-02,proxy-us-01&theme=light');
T('Hosts: the tab has no line "Hosts of <playbook> in <inventory>" and no #h-list (12.13: the sub-tabs name the hosts)', await ev(`!document.querySelector('#h-list')&&!/^Hosts of /m.test(document.querySelector('#tab-panel').innerText)`), null);
r = pj(await ev(`JSON.stringify({rows:document.querySelectorAll('.mx__r:not(.mx__h):not([hidden])').length,chip:document.querySelector('.vfsw').innerText.replace(/\\s+/g,' ')})`));
T('Hosts: the switch "Differs between hosts 4" and the field "Filter variables"; all 5 variables show at first', r.rows === 5 && r.chip === 'Differs between hosts 4', r);
await click('[data-vf-differs]'); await sleep(100);
T('Hosts: the switch Differs between hosts hides the equal variables and the empty section header; a second click shows them again', await ev(`document.querySelector('[data-vf-differs]').getAttribute('aria-checked')==='true'&&document.querySelectorAll('.mx__r:not(.mx__h):not([hidden])').length===4&&[...document.querySelectorAll('.mx__s')].filter(x=>!x.hidden).length===2`) && (await click('[data-vf-differs]'), await sleep(80), await ev(`document.querySelectorAll('.mx__r:not(.mx__h):not([hidden])').length===5`)), null);
await ev(`(()=>{const i=document.querySelector('input[aria-label="Filter variables"]');i.value='endpoint';i.dispatchEvent(new Event('input',{bubbles:true}))})()`); await sleep(100);
T('Hosts: Filter variables keeps the variables whose name contains the text', await ev(`document.querySelectorAll('.mx__r:not(.mx__h):not([hidden])').length===1&&/endpoint/.test(document.querySelector('.mx__r:not(.mx__h):not([hidden])').innerText)`), null);

// ---- Hosts / All: the variables of the playbook across the selected hosts
const MX = `JSON.stringify({heads:[...document.querySelectorAll('.mx__h .mx__ch')].map(x=>x.textContent.trim()),dots:document.querySelectorAll('.mx__h .mx__ch .dot').length,secs:[...document.querySelectorAll('.mx__s')].map(x=>x.querySelector('b').textContent+'|'+x.querySelector('.lnk').textContent),rows:[...document.querySelectorAll('.mx__r:not(.mx__h)')].map(r=>({n:r.querySelector('.vr__a').textContent.trim(),i:!!r.querySelector('.i'),cells:[...r.querySelectorAll('.mx__c')].map(c=>({v:c.querySelector('input').value,ph:c.querySelector('input').placeholder,diff:c.classList.contains('is-diff'),ro:c.querySelector('input').readOnly}))})),txt:document.querySelector('.hbody').innerText})`;
await open('tab=hosts&pb=deploy-proxy.yml&hosts=proxy-eu-01,proxy-eu-02,proxy-us-01&theme=light');
r = pj(await ev(MX));
T('Hosts/All: a matrix and no host table; columns = the SELECTED hosts with a status dot', r.heads.join() === 'proxy-eu-01,proxy-eu-02,proxy-us-01' && r.dots === 3 && await ev(`!document.querySelector('.ht')&&!!document.querySelector('.mx')`), r.heads);
T('Hosts/All: rows = the variables used by the playbook, grouped by defining group or file, header with group left and file path link right', r.rows.map(x => x.n).join() === 'proxy_service_log_format,proxy_service_site,proxy_service_server_name,proxy_service_upstream_endpoint,proxy_service_alts_retry_count' && r.secs.join(' ; ') === 'group_vars/proxies|inventories/production/group_vars/ ; host_vars|inventories/production/host_vars/ ; proxy_service defaults|roles/proxy_service/defaults/', r.secs);
T('Hosts/All: a name has an i when the variable has a description', r.rows.filter(x => x.i).length === 4 && !r.rows.find(x => x.n === 'proxy_service_server_name').i, r.rows.map(x => x.n + x.i));
const row = n => r.rows.find(x => x.n === n);
T('Hosts/All: only the cells that differ are amber (site eu-1, eu-1, us-1: only us-1; retry 2, 2, 3: only 3; equal log_format: none)', row('proxy_service_site').cells.map(c => c.diff).join() === 'false,false,true' && row('proxy_service_alts_retry_count').cells.map(c => c.diff + ':' + c.v).join() === 'false:2,false:2,true:3' && row('proxy_service_log_format').cells.every(c => !c.diff) && row('proxy_service_server_name').cells.every(c => c.diff), r.rows);
T('Hosts/All: NOT drawn: All / Used chips, Used by this playbook, Show equal values, drift, All variables, any chip or select (the one switch is Differs between hosts)', !/Used by|Show equal|inventory hosts file|All variables|drift|\bAll \d+/i.test(r.txt.replace(/proxy_service_[a-z_]+/g, '')) && await ev(`document.querySelectorAll('.hbody [role=switch]').length===1&&document.querySelectorAll('.hbody .chip,.hbody select,.hbody .fchip').length===0`), r.txt.slice(0, 300));
T('Hosts/All: origin chips under every value (group_vars/<group>, host_vars/<host> from the file of the cell (12.13), role defaults, overrides on proxy-us-01 for the retry count)', await ev(`(()=>{const t=r=>[...document.querySelectorAll('.mx__r:not(.mx__h)')].find(x=>x.querySelector('.vr__a').textContent.trim()===r);const ch=n=>[...t(n).querySelectorAll('.og')].map(x=>x.textContent).join();return ch('proxy_service_log_format')==='group_vars/proxies,group_vars/proxies,group_vars/proxies'&&ch('proxy_service_site')==='host_vars/proxy-eu-01,host_vars/proxy-eu-02,host_vars/proxy-us-01'&&ch('proxy_service_alts_retry_count')==='role defaults,role defaults,overrides'&&!!t('proxy_service_alts_retry_count').querySelector('.og--warn')})()`), null);
const SECS = await ev(`[...document.querySelectorAll('.mx__s .mx__sl')].map(x=>x.innerText.replace(/\\s+/g,' ')).join(' ; ')`);
const LGD = await ev(`document.querySelector('.vfprec').innerText.replace(/\\s+/g,' ')`);
const SUM = await ev(`document.querySelector('#mx-sum').textContent`);
T('Hosts/All: section badges "N differ" and "N equal", short precedence legend, summary "3 hosts · 5 variables · 4 differ"', SECS === 'group_vars/proxies 1 equal ; host_vars 3 differ ; proxy_service defaults 1 differ' && /^Weakest to strongest: role defaults < group_vars\/<group> < host_vars\. Last one wins\.$/.test(LGD) && SUM === '3 hosts · 5 variables · 4 differ', [SECS, LGD, SUM]);
await ev(`(()=>{const f=document.querySelector('input[aria-label="proxy_service_server_name on proxy-eu-01"]');f.focus();f.value='proxy-eu-zz';f.dispatchEvent(new Event('change',{bubbles:true}))})()`); await sleep(120);
r = pj(await ev(MX));
T('Hosts/All: a cell edit writes to the host_vars file of that host with the same toast', await ev(`(document.querySelector('.toast')||{}).textContent==='written to inventories/production/host_vars/proxy-eu-01.yml'`) && (await ev(`fetch('api/files?path=inventories%2Fproduction%2Fhost_vars%2Fproxy-eu-01.yml').then(r=>r.json()).then(j=>/proxy_service_server_name: proxy-eu-zz/.test(j.text))`)), await ev(`(document.querySelector('.toast')||{}).textContent`));
await ev(`(()=>{for(const id of ['proxy-eu-02','proxy-us-01']){const f=document.querySelector('input[aria-label="proxy_service_site on '+id+'"]');f.value='eu-1';f.dispatchEvent(new Event('change',{bubbles:true}))}})()`); await sleep(100);
T('Hosts/All: after edits that make the values equal, the amber goes away', await ev(`[...document.querySelectorAll('input[aria-label^="proxy_service_site on"]')].every(f=>!f.closest('.mx__c').classList.contains('is-diff'))`), null);
await click('.mx__r:not(.mx__h) .vr__a'); await sleep(150);
r = pj(await ev(`JSON.stringify({tab:document.querySelector('[role=tab][aria-selected=true]').dataset.tab,path:(document.querySelector('.v18-files__cur')||{textContent:''}).textContent.trim(),line:(()=>{const h=document.querySelector('.pk-code .ln.is-hl');return h?h.getAttribute('data-line'):''})()})`));
T('Hosts/All: a click on a variable name opens Details at file:line', r.tab === 'details' && /^inventories\/production\/group_vars\/proxies\.yml$/.test(r.path) && r.line === '2', r);
await open('tab=hosts&pb=deploy-proxy.yml&theme=light');
await click('.mx__s:nth-of-type(2) .lnk'); await sleep(150);
T('Hosts/All: a click on the file path of a section opens Details at that file', await ev(`document.querySelector('[role=tab][aria-selected=true]').dataset.tab==='details'&&/proxies\\.yml|host_vars/.test((document.querySelector('.v18-files__cur')||{textContent:''}).textContent.trim())`), null);
await open('tab=hosts&theme=light');
r = pj(await ev(MX));
T('Hosts/All (update-job): a secret shows "hidden" (read-only, never amber)', row2(r, 'job_signing_key').cells.every(c => c.v === 'hidden' && c.ro && !c.diff), row2(r, 'job_signing_key'));
function row2(rr, n) { return rr.rows.find(x => x.n === n); }
await open('tab=hosts&pb=deploy-mailer.yml&theme=light');
r = pj(await ev(MX));
T('Hosts/All (deploy-mailer): a variable with no value on a host shows "not set" (placeholder, empty)', row2(r, 'mailer_service_source_url').cells.some(c => c.v === '' && c.ph === 'not set') && row2(r, 'mailer_service_source_url').cells.some(c => c.v !== ''), row2(r, 'mailer_service_source_url'));
await open('tab=hosts&pb=deploy-proxy.yml&hosts=proxy-eu-01&theme=light');
r = pj(await ev(MX));
T('Hosts/All: one selected host -> one column and nothing amber', r.heads.length === 1 && r.rows.every(x => x.cells.every(c => !c.diff)), r.heads);
await open('tab=hosts&pb=deploy-proxy.yml&hosts=proxy-eu-01&host=proxy-eu-02&theme=light');
T('Hosts/host: host=proxy-eu-02 with hosts=proxy-eu-01 (host outside the selection): no tab for it, All view with 1 column', await ev(`document.querySelector('.v18-t1[aria-selected=true]').textContent.trim()==='All'&&document.querySelectorAll('.mx__h .mx__ch').length===1`), null);
await open('tab=hosts&pb=deploy-proxy.yml&host=proxy-eu-01&theme=light');
T('Hosts/host: a selected host tab keeps name | i | field rows with links', await ev(`document.querySelectorAll('.vr').length===5&&document.querySelectorAll('button.vr__a').length===5&&document.querySelectorAll('.mx').length===0`), null);
await open('tab=hosts&scale=many&pb=deploy-proxy.yml&hosts=proxy-eu-01,proxy-eu-02,proxy-eu-03,proxy-eu-04,proxy-eu-05&theme=light');
T('Hosts/All at scale=many: 5 selected hosts -> 5 columns and no pager (12.13)', await ev(`document.querySelectorAll('.mx__h .mx__ch').length===5&&!document.querySelector('.pager')`), null);

// ---- the Hosts tab has no filter All | Selected, no checkbox, no hf= parameter
await open('tab=hosts&pb=deploy-proxy.yml&hf=selected&theme=light');
T('URL hf=selected is an unknown parameter (12.19): the Not found view, no tab row', await ev(`/Not found/.test(document.body.innerText)&&!document.querySelector('[role=tab]')`), null);
await open('tab=hosts&pb=deploy-proxy.yml&hosts=proxy-eu-01&theme=light');
r = pj(await ev(HT));
T('Hosts tab with one selected host: strip All + proxy-eu-01, one column in the matrix and nothing amber', r.strip.join() === 'All,proxy-eu-01' && await ev(`document.querySelectorAll('.mx__h .mx__ch').length===1&&!document.querySelector('.mx__c.is-diff')`), r);
await open('tab=hosts&pb=deploy-proxy.yml&theme=light', 390);
r = pj(await ev(`JSON.stringify({seg:!!document.querySelector('.hseg'),ck:document.querySelectorAll('input.ht__ck').length,tbl:!!document.querySelector('.ht'),w:document.documentElement.scrollWidth,iw:innerWidth})`));
T('Hosts at 390 px: no filter, no row checks, no host table, no page overflow', !r.seg && r.ck === 0 && !r.tbl && r.w <= r.iw, r);
await open('', 1440);

// ---- the Hosts tab toolbar, one row, the differs control is a switch
const PREC = 'Weakest to strongest: role defaults < group_vars/<group> < host_vars. Last one wins.';
const TB = `JSON.stringify((()=>{const q=s=>document.querySelector(s),rc=e=>{const r=e.getBoundingClientRect();return {t:Math.round(r.top),b:Math.round(r.bottom),l:Math.round(r.left),r:Math.round(r.right)}};const f=q('.vfrow input'),s=q('.vfsw'),p=q('.vfprec'),m=q('#mx-sum');return {f:rc(f),s:rc(s),p:rc(p),m:rc(m),prec:p.innerText.replace(/\\s+/g,' ').trim(),sw:!!q('.vfsw button[role=switch][aria-checked]'),chipBtn:!!q('button.fchip[data-vf-differs]'),sum:m.innerText.trim(),sumAlign:getComputedStyle(m).textAlign,ow:document.documentElement.scrollWidth,iw:innerWidth,rows:document.querySelectorAll('.mx__r:not(.mx__h):not([hidden])').length,badge:q('.vfsw .badge').innerText,chips:p.querySelectorAll('.og').length,lt:p.querySelectorAll('.muted').length}})())`;
await open('tab=hosts&pb=deploy-proxy.yml&theme=light', 1440);
r = pj(await ev(TB));
T('Hosts / All at 1440: the Filter field, the switch and the precedence line share one row (same top within 3 px), in this order from the left', Math.abs(r.f.t - r.s.t) <= 3 && Math.abs(r.f.t - r.p.t) <= 3 && r.f.r <= r.s.l && r.s.r <= r.p.l, r);
const PRC2 = await ev(`(()=>{const p=document.querySelector('.vfprec');return JSON.stringify({after:p.querySelector('.og--host').nextSibling.textContent.slice(0,5),raw:p.textContent.replace(/\\s+/g,' ').trim()})})()`);
T('Hosts / All: the precedence text (chips and < signs included, whitespace normalised) is exactly the new short text (Weakest to strongest ... Last one wins.), no Precedence word and no second sentence', r.prec === PREC && pj(PRC2).raw === PREC && pj(PRC2).after === '. Las' && !/Precedence|overrides|role default shows/.test(r.prec) && r.chips === 3 && r.lt >= 2, [r.prec, PRC2]);
for (const w of [1440, 1280]) {
  await open('tab=hosts&pb=deploy-proxy.yml&theme=light', w);
  r = pj(await ev(TB));
  const rowR = await ev(`Math.round(document.querySelector('.vfrow').getBoundingClientRect().right)`);
  T('Hosts / All at ' + w + ': the four parts (Filter field, switch + count, precedence text, summary) share ONE line (tops within 3 px), in this order from the left, the precedence text on one line', [r.s.t, r.p.t, r.m.t].every(t => Math.abs(t - r.f.t) <= 3) && r.f.r <= r.s.l && r.s.r <= r.p.l && r.p.r <= r.m.l && r.p.b - r.p.t <= 26, r);
  T('Hosts / All at ' + w + ': the summary "3 hosts · 5 variables · 4 differ" is at the right end of the row, right aligned, muted, on one line, and nothing overflows', /^\d+ hosts? · \d+ variables? · \d+ differ$/.test(r.sum) && r.sumAlign === 'right' && r.m.r >= rowR - 14 && r.m.b - r.m.t <= 26 && r.ow <= r.iw && await ev(`document.querySelector('#mx-sum').classList.contains('muted')&&getComputedStyle(document.querySelector('#mx-sum')).whiteSpace==='nowrap'`), [r, rowR]);
}
await open('tab=hosts&pb=deploy-proxy.yml&hosts=proxy-eu-01,proxy-eu-02,proxy-us-01&theme=light', 1440);
T('Hosts matrix: the badge `overrides` keeps its look (amber) and has the title "host_vars value over a role default"', await ev(`(()=>{const b=[...document.querySelectorAll('.og--warn')].find(x=>x.textContent==='overrides');return !!b&&b.title==='host_vars value over a role default'})()`), 0);
await open('tab=hosts&pb=deploy-proxy.yml&theme=light', 1440); r = pj(await ev(TB));
T('Hosts / All: the differs control is a switch (role=switch, aria-checked false at first), not a pill button', r.sw && !r.chipBtn, r);
const rows0 = r.rows, badge0 = +r.badge;
await click('.vfsw button[role=switch]'); await sleep(100);
r = pj(await ev(TB));
T('Hosts / All: the switch on shows only the variables that differ (rows = the count next to the label)', await ev(`document.querySelector('.vfsw button').getAttribute('aria-checked')`) === 'true' && r.rows === badge0 && badge0 > 0 && badge0 < rows0, [r.rows, badge0, rows0]);
await click('.vfsw button[role=switch]'); await sleep(100);
T('Hosts / All: the switch off shows all the variables again', pj(await ev(TB)).rows === rows0, rows0);
await ev(`document.querySelector('.vfsw button').focus()`);
await press(' ', 32, ' '); await sleep(100);
const sp = await ev(`document.querySelector('.vfsw button').getAttribute('aria-checked')`);
await press('Enter', 13, '\r'); await sleep(100);
const en = await ev(`document.querySelector('.vfsw button').getAttribute('aria-checked')`);
T('Hosts / All: Space and Enter toggle the switch; the focus ring shows', sp === 'true' && en === 'false' && await ev(`(()=>{const b=document.querySelector('.vfsw button');b.focus();const s=getComputedStyle(b);return s.outlineStyle!=='none'&&parseFloat(s.outlineWidth)>0||s.boxShadow!=='none'})()`), [sp, en]);
// the group rows (jobs, host_vars) take the full visible width of the matrix, also after the window height changes with the host menu open (the shot tool does this)
await open('tab=hosts&theme=light', 1440);
await click('#host-chip'); await sleep(100);
await send('Emulation.setDeviceMetricsOverride', {width: 1440, height: 1300, deviceScaleFactor: 1, mobile: false}); await sleep(400);
r = pj(await ev(`JSON.stringify((()=>{const m=document.querySelector('.mx'),ss=[...document.querySelectorAll('.mx__s')].map(x=>Math.round(x.getBoundingClientRect().width));return {cw:m.clientWidth,ss,vw:m.firstChild.style.getPropertyValue('--vw')}})())`));
T('Hosts matrix: after a change of the window height with the host menu open, every group row still has the visible width of the matrix (never 0 px, no narrow grey cell)', r.ss.length >= 2 && r.ss.every(w => w === r.cw) && r.vw === r.cw + 'px', r);
await send('Emulation.setDeviceMetricsOverride', {width: 1440, height: 900, deviceScaleFactor: 1, mobile: false});
r = pj(await ev(`(()=>{const pn=document.querySelector('[role=tabpanel]'),m=document.querySelector('.mx');pn.style.display='none';window.dispatchEvent(new Event('resize'));const hid=m.firstChild.style.getPropertyValue('--vw');pn.style.display='';window.dispatchEvent(new Event('resize'));return JSON.stringify({hid,after:m.firstChild.style.getPropertyValue('--vw'),cw:m.clientWidth})})()`));
T('Hosts matrix: a resize while the matrix cannot be measured (width 0) never writes 0 px for the group rows (the cause of the narrow grey cell in a cold first load)', r.hid === r.cw + 'px' && r.after === r.cw + 'px', r);
await open('tab=hosts&pb=deploy-proxy.yml&theme=light', 1024);
r = pj(await ev(TB));
T('Hosts / All at 1024: no horizontal overflow; field and switch on the first line, the precedence line wraps below when it does not fit', r.ow <= r.iw && Math.abs(r.f.t - r.s.t) <= 3 && (r.p.t > r.f.b - 2 || Math.abs(r.f.t - r.p.t) <= 3), r);
await open('tab=hosts&pb=deploy-proxy.yml&theme=light', 390);
r = pj(await ev(TB));
T('Hosts / All at 390: the parts stack (field, switch, precedence text, summary on its own line under), no horizontal overflow', r.ow <= r.iw && r.s.t >= r.f.b - 2 && r.p.t >= r.s.b - 2 && r.m.t >= r.p.b - 2, r);
await open('tab=hosts&host=proxy-eu-02&pb=deploy-proxy.yml&theme=light', 1440);
T('Hosts, one host: no precedence line and no differs switch (nothing changed there)', await ev(`!document.querySelector('.vfprec,.vfsw,[role=switch][data-vf-differs]')`), 0);


// ================= the Hosts tab by the sections of the specification (12.13, 10.14) =================
await open('tab=hosts&pb=deploy-proxy.yml&hosts=proxy-eu-01,proxy-eu-02,proxy-us-01&theme=light'); await sleep(300);
T('12.13 the chip overrides marks a host layer value that wins over a role default, and its title is "host_vars value over a role default"', await ev(`(()=>{const c=[...document.querySelectorAll('.og')].find(x=>x.textContent==='overrides');return !!c&&c.getAttribute('title')==='host_vars value over a role default'})()`), await ev(`[...document.querySelectorAll('.og')].map(x=>x.textContent+'|'+x.getAttribute('title')).filter(x=>/overrides/.test(x))`));
T('12.13 the chip of a group_vars cell is group_vars/<group> and the chip of a host_vars cell is host_vars/<host>, from the file of the cell and not from the layer name', await ev(`(()=>{const rows=[...document.querySelectorAll('.mx__r:not(.mx__h)')];const chip=(n,i)=>rows.find(x=>x.querySelector('.vr__a').textContent.trim()===n).querySelectorAll('.mx__c')[i].querySelector('.og').textContent;return chip('proxy_service_log_format',0)==='group_vars/proxies'&&chip('proxy_service_site',1)==='host_vars/proxy-eu-02'&&chip('proxy_service_site',2)==='host_vars/proxy-us-01'})()`), await ev(`[...document.querySelectorAll('.mx__c .og')].map(x=>x.textContent).slice(0,8)`));
T('12.13 a cell with no play_wins has no mark play', await ev(`!document.querySelector('.mx__c .og--play')&&![...document.querySelectorAll('.mx__c .og')].some(x=>x.textContent==='play')`), null);
await open('tab=hosts&pb=cron-restart.yml&hosts=cron-eu-01&theme=light'); await sleep(300);
r = pj(await ev(`JSON.stringify([...document.querySelectorAll('.mx__r:not(.mx__h)')].map(x=>({n:x.querySelector('.vr__a').textContent.trim(),chips:[...x.querySelectorAll('.mx__c .og')].map(c=>({t:c.textContent,title:c.title}))})))`));
T('12.13 a cell with play_wins has the mark play next to the chip of its layer, with the title "A play sets this variable. A task sees the value of the play."', r.length === 2 && r.find(x => x.n === 'cron_log_dir').chips.map(c => c.t).join() === 'role defaults,play' && r.find(x => x.n === 'cron_log_dir').chips[1].title === 'A play sets this variable. A task sees the value of the play.' && r.find(x => x.n === 'cron_site').chips.map(c => c.t).join() === 'host_vars/cron-eu-01', r);
await open('tab=hosts&pb=deploy-proxy.yml&hosts=proxy-eu-01,proxy-eu-02,proxy-us-01&theme=light'); await sleep(300);
T('12.13 the switch Differs between hosts has role=switch and aria-checked, and Space and Enter toggle it', await ev(`(()=>{const b=document.querySelector('[data-vf-differs]');return b.getAttribute('role')==='switch'&&b.getAttribute('aria-checked')==='false'})()`) && (await press(' ', 32, ' '), true) && true, null);
await ev(`document.querySelector('[data-vf-differs]').focus()`);
await press(' ', 32, ' '); await sleep(80);
const on1 = await ev(`document.querySelector('[data-vf-differs]').getAttribute('aria-checked')`);
await press('Enter', 13, '\r'); await sleep(80);
const on2 = await ev(`document.querySelector('[data-vf-differs]').getAttribute('aria-checked')`);
T('12.13 Space turns the switch on and Enter turns it off again', on1 === 'true' && on2 === 'false', [on1, on2]);
// a cell whose value comes from a group layer writes to the host layer (10.14)
await ev(`(()=>{const f=document.querySelector('input[aria-label="proxy_service_log_format on proxy-eu-01"]');f.focus();f.value='text';f.dispatchEvent(new Event('change',{bubbles:true}))})()`); await sleep(400);
T('10.14 a cell that a group layer defines writes a line to host_vars/<host>.yml of its host; the toast is written to <file>', await ev(`(document.querySelector('.toast')||{}).textContent==='written to inventories/production/host_vars/proxy-eu-01.yml'`) && (await ev(`fetch('api/files?path=inventories%2Fproduction%2Fhost_vars%2Fproxy-eu-01.yml').then(r=>r.json()).then(j=>/proxy_service_log_format: text/.test(j.text))`)) && (await ev(`fetch('api/files?path=inventories%2Fproduction%2Fgroup_vars%2Fproxies.yml').then(r=>r.json()).then(j=>/proxy_service_log_format: json/.test(j.text))`)), await ev(`(document.querySelector('.toast')||{}).textContent`));
T('12.13 after that write the cell shows the new value and the chip of the host layer', await ev(`(()=>{const r=[...document.querySelectorAll('.mx__r:not(.mx__h)')].find(x=>x.querySelector('.vr__a').textContent.trim()==='proxy_service_log_format');const c=r.querySelectorAll('.mx__c')[0];return c.querySelector('input').value==='text'&&/host_vars|overrides/.test(c.querySelector('.og').textContent)})()`), null);
// a typed value is never changed to fit: a wrong integer is refused, it keeps the typed text and shows a red edge
await ev(`(()=>{const f=document.querySelector('input[aria-label="proxy_service_alts_retry_count on proxy-eu-01"]');f.focus();f.value='1.5';f.dispatchEvent(new Event('change',{bubbles:true}))})()`); await sleep(300);
T('12.13 a value of a wrong type is not changed to fit: the field keeps the text and shows a red edge, and nothing is written', await ev(`(()=>{const f=document.querySelector('input[aria-label="proxy_service_alts_retry_count on proxy-eu-01"]');return f.value==='1.5'&&f.classList.contains('is-req')})()`) && !(await ev(`fetch('api/files?path=inventories%2Fproduction%2Fhost_vars%2Fproxy-eu-01.yml').then(r=>r.json()).then(j=>/alts_retry_count/.test(j.text))`)), null);
// no selected host
await open('tab=hosts&pb=deploy-proxy.yml&sel=none&theme=light'); await sleep(300);
T('12.13 with no selected host the tab shows No host selected and no matrix', await ev(`/No host selected/.test(document.querySelector('#tab-panel').innerText)&&!document.querySelector('.mx')`), await ev(`document.querySelector('#tab-panel').innerText.slice(0,100)`));
// under 1180 px the summary takes its own line
await open('tab=hosts&pb=deploy-proxy.yml&theme=light', 1100); await sleep(300);
T('12.13 under 1180 px the summary N hosts · M variables · K differ takes its own line, under the filter row', await ev(`(()=>{const f=document.querySelector('.vfrow input').getBoundingClientRect(),m=document.querySelector('#mx-sum').getBoundingClientRect();return m.top>=f.bottom-1&&document.documentElement.scrollWidth<=innerWidth})()`), await ev(`JSON.stringify([document.querySelector('.vfrow input').getBoundingClientRect().bottom,document.querySelector('#mx-sum').getBoundingClientRect().top])`));


// ================= focus, screen readers and narrow windows (12.21, 12.22) =================
await open('tab=hosts&pb=deploy-proxy.yml&theme=light'); await sleep(300);
T('12.21 a state dot of the Hosts tab has a title and an aria-label with the state word', await ev(`(()=>{const d=[...document.querySelectorAll('#tab-panel .dot')];return d.length>=6&&d.every(x=>x.getAttribute('title')&&x.getAttribute('aria-label')&&x.getAttribute('title')===x.getAttribute('aria-label'))})()`), await ev(`[...document.querySelectorAll('#tab-panel .dot')].map(x=>x.getAttribute('aria-label'))`));
T('12.21 the host tab list uses role=tablist and only the active tab is in the tab order', await ev(`(()=>{const l=document.querySelector('.v18-hrow1');const t=[...l.querySelectorAll('[role=tab]')];return l.getAttribute('role')==='tablist'&&t.filter(x=>x.tabIndex===0).length===1&&t.find(x=>x.tabIndex===0).getAttribute('aria-selected')==='true'})()`), null);
await ev(`document.querySelector('.v18-hrow1 [role=tab][aria-selected=true]').focus()`);
await press('ArrowRight', 39); await sleep(150);
T('12.21 ArrowRight moves to the next host tab and opens it; the focus follows', await ev(`document.querySelector('.v18-hrow1 [role=tab][aria-selected=true]').dataset.host==='proxy-eu-01'&&document.activeElement===document.querySelector('.v18-hrow1 [role=tab][aria-selected=true]')`), await ev(`document.activeElement.outerHTML.slice(0,80)`));
await open('tab=hosts&pb=deploy-proxy.yml&theme=light', 390); await sleep(300);
T('12.22 at 390 px the document does not scroll sideways and the matrix scrolls sideways inside its own box', await ev(`(()=>{const m=document.querySelector('.mx');return document.documentElement.scrollWidth<=innerWidth&&/auto|scroll/.test(getComputedStyle(m).overflowX)&&m.scrollWidth>m.clientWidth})()`), await ev(`(()=>{const m=document.querySelector('.mx');return [getComputedStyle(m).overflowX,m.scrollWidth,m.clientWidth]})()`));

}
