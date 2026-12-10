// SPDX-License-Identifier: MIT OR Apache-2.0
// The Ansible options block. Group: F3 (see sections.json).
// The checks come from the behaviour tests of the first design. Their logic is unchanged.
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import { shared } from './common.mjs';
import { f3, PB, makeRun, setOutcome, waitEnded } from './run_util.mjs';

export default async function (h) {
  const { send, ev, sleep, pj, key, press, click, mouse, center, pill, q1, FP, CHIPTXT, errs, html } = h;
  const { phone, DET, JV, EJ, DEE, MC, RGB, CMD, ARGV, PYRT, inp, hostCheck, untick, TOP, FRQ } = shared(h);
  const { open, openH, T } = f3(h);
  let r;
// ---- F3 checks on the real model: GET /api/options
await open('inv=production&pb=playbooks/job/update-job.yml&tab=run&opts=open&theme=light');
await sleep(600);
r = pj(await ev(`JSON.stringify({open:document.querySelector('.optsec').getAttribute('data-open'),cards:[...document.querySelectorAll('.ogrp')].map(g=>g.getAttribute('data-sec')),conn:[...document.querySelectorAll('.orow[data-conn]')].map(x=>x.getAttribute('data-conn'))})`));
T('opts=open opens the block: the card host connection comes first with one row for each SSH host', r.open === '1' && r.cards[0] === 'host connection' && r.conn.length >= 1, r);
await click('[data-unset-switch]'); await sleep(150);
T('Unset adds the options that are not set and writes opts=unset in the address', await ev(`location.search.includes('opts=unset')&&document.querySelectorAll('.orow[data-cfgid]').length>0`), await ev(`location.search`));
await click('[data-edit-switch]'); await sleep(150);
T('Edit makes a field of each unlocked row and no field in a locked row or in the connection card', await ev(`document.querySelectorAll('.orow[data-cfgid] .oed').length>0&&!document.querySelector('.orow[data-conn] .oed')&&![...document.querySelectorAll('.orow[data-cfgid]')].some(r=>r.querySelector('.oi--fix')&&r.querySelector('.oed'))`), null);
const EDITS = pj(await ev(`JSON.stringify((()=>{const row=k=>document.querySelector('.orow[data-cfgid="'+k+'"]');const field=k=>{const r=row(k);return !!r&&!!r.querySelector('.oed')&&r.hasAttribute('data-edit')};const bare=k=>{const r=row(k);return !!r&&!r.querySelector('.oed')&&!r.hasAttribute('data-edit')};return {no_field:['defaults:forks','defaults:timeout','ssh_connection:pipelining','privilege_escalation:become','colors:ok','diff:always'].filter(k=>!field(k)),field:['ssh_connection:ssh_args','defaults:ansible_managed','defaults:stdout_callback','defaults:jinja2_extensions','defaults:vault_identity_list','defaults:facts_modules','defaults:playbook_vars_root','defaults:action_warnings'].filter(k=>!bare(k))}})())`));
T('12.7, 10.17: Edit makes a field of each option that is permitted and not forced (forks, timeout, pipelining, become, colors ok, diff always) and of no other option (ssh_args, ansible_managed, stdout_callback, jinja2_extensions, vault_identity_list, facts_modules, playbook_vars_root, action_warnings)', EDITS.no_field.length === 0 && EDITS.field.length === 0, EDITS);
await ev(`(()=>{const f=document.querySelector('.orow[data-cfgid="defaults:forks"] .oed');f.value='999';f.dispatchEvent(new Event('change',{bubbles:true}))})()`); await sleep(300);
T('A forks value above runner.forks shows a red edge and sends no write', await ev(`document.querySelector('.orow[data-cfgid="defaults:forks"] .oed').classList.contains('is-req')`), null);
// ---- Run tab: the Ansible section and the effective Ansible configuration (old v19 look)
const ANS = `JSON.stringify({h:(document.querySelector('.ans')||{innerText:''}).innerText.replace(/\\s+/g,' '),roll:(document.querySelector('.vr--roll .ro')||{innerText:''}).innerText.replace(/\\s+/g,' ')})`;
await open('theme=light');
r = pj(await ev(ANS));
T('Run: the section under the columns starts with the Rollout row: no header line (no .ans__h, no count badge, no [data-est], no ~N min, no ansible-playbook label, no word Ansible before the Rollout row)', await ev(`(()=>{const a=document.querySelector('.ans');return !document.querySelector('.ans__h,.ans__e,.ans__r,[data-est]')&&a.firstElementChild.classList.contains('vr--roll')&&!/Ansible|ansible-playbook|~\\s*\\d+\\s*min/.test(a.innerText)})()`) && /^1 update job serial: 1 /.test(r.roll), r);
T('Run: Rollout play line has the file link playbooks/..:line and batches of the selected hosts (2 hosts, serial 1 -> 2 batches)', /playbooks\/job\/update-job\.yml:\d+ Batch 1: job-eu-01 · Batch 2: job-us-01/.test(r.roll), r.roll);
T('Run: no Run on, SSH key, Vault password, Fixed by policy in the Ansible section; no Estimated end sentence, no Each play footnote', !/Run on|SSH key|Vault password|Fixed by policy|Estimated end|Each play shows|read from the playbook file/.test(await ev(`document.querySelector('.ans').innerText`)), null);
T('One block: no "Effective Ansible configuration" section or text anywhere (page text, titles, labels, source), one block "Ansible options"', await ev(`!/Effective Ansible/i.test(document.documentElement.outerHTML)&&!document.querySelector('.cfg,#cfg-toggle,#cfg-body')&&document.querySelectorAll('.optsec').length===1`), null);
await open('tab=run&cfg=open&theme=light');
// 12.19: a parameter that the page does not know gives the Not found view, so `cfg=open` opens nothing.
T('cfg=open is not kept: it changes nothing (the Ansible options block stays closed)', await ev(`!document.querySelector('.optsec')&&/Not found\\./.test(document.getElementById('app-main').innerText)`), null);
await open('pb=deploy-proxy.yml&theme=light');
r = pj(await ev(ANS));
T('Run: deploy-proxy, 3 hosts: play 1 serial 50% -> 2 batches, play 2 (strategy free) -> "All 3 hosts, 3 at a time forks 5 · ansible.cfg:4"', /1 Roll out the proxy serial: 50% · max_fail_percentage: 0 · order: sorted playbooks\/proxy\/deploy-proxy\.yml:\d+ Batch 1: proxy-eu-01, proxy-eu-02 · Batch 2: proxy-eu-03 2 Switch and restart the proxy strategy: free playbooks\/proxy\/deploy-proxy\.yml:\d+ All 3 hosts, 3 at a time forks 5 · ansible\.cfg:4/.test(r.roll), r.roll);
T('Run at 1440: no header line in the Ansible section; the Rollout row sits directly under the columns and the options block follows it', await ev(`(()=>{const a=document.querySelector('.ans'),ro=a.querySelector('.vr--roll').getBoundingClientRect(),ab=a.getBoundingClientRect(),o=document.querySelector('.optsec').getBoundingClientRect();return !document.querySelector('.ans__h,[data-est]')&&Math.abs(ro.top-ab.top)<12&&o.top>=ab.bottom-1&&!/~\\s*\\d+\\s*min/.test(document.body.innerText)})()`), r.h);
await open('tab=run&theme=light', 390);
T('390 px: no header line in the Ansible section, no ~N min, no ansible-playbook label in it, no page overflow', await ev(`(()=>{const a=document.querySelector('.ans');return !document.querySelector('.ans__h,[data-est]')&&a.firstElementChild.classList.contains('vr--roll')&&!/~\\s*\\d+\\s*min|ansible-playbook/.test(a.innerText)&&document.documentElement.scrollWidth<=innerWidth})()`), await ev(`document.querySelector('.ans').innerText`));
await open('pb=deploy-proxy.yml&hosts=proxy-eu-01&theme=light');
r = pj(await ev(ANS));
T('Run: with 1 host selected the batches change (one batch of one host; "All 1 host, 1 at a time")', /Batch 1: proxy-eu-01 2 Switch and restart the proxy.*All 1 host, 1 at a time/.test(r.roll) && !/Batch 2/.test(r.roll), r.roll);
await pill('proxy-eu-02'); await sleep(70);
T('Run: ticking a host in the chip menu updates the batches at once (2 hosts: Batch 2 proxy-eu-02, All 2 hosts)', /Batch 2: proxy-eu-02.*All 2 hosts, 2 at a time/.test(await ev(`document.querySelector('.vr--roll .ro').innerText.replace(/\\s+/g,' ')`)), await ev(`document.querySelector('.vr--roll .ro').innerText`));
await key('Escape'); await sleep(100);
await open('pb=deploy-proxy.yml&theme=light');
// The fake API holds the file. The test changes `forks` in ansible.cfg as another page would, then leaves the Run tab and comes back.
await fetch(h.base + '/api/files?path=ansible.cfg', { method: 'PATCH', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ target: { cfg: { section: 'defaults', key: 'forks' } }, value: '2', expected: '5' }) });
await ev(`document.querySelector('#tab-details').click()`); await sleep(100); await ev(`document.querySelector('#tab-run').click()`); await sleep(300);
T('Run: a change of forks in ansible.cfg changes the batches of the play without serial ("All 3 hosts, 2 at a time forks 2")', /All 3 hosts, 2 at a time forks 2 · ansible\.cfg:4/.test(await ev(`document.querySelector('.vr--roll .ro').innerText.replace(/\\s+/g,' ')`)), await ev(`document.querySelector('.vr--roll .ro').innerText`));
await click('.vr--roll .ro__p:nth-child(2) .ro__t .lnk'); await sleep(150);
r = pj(await ev(`JSON.stringify({tab:document.querySelector('[role=tab][aria-selected=true]').dataset.tab,path:(document.querySelector('.v18-files__cur')||{textContent:''}).textContent.trim(),line:(()=>{const h=document.querySelector('.pk-code .ln.is-hl');return h?h.getAttribute('data-line'):''})(),txt:window.__seed.files['playbooks/proxy/deploy-proxy.yml'].split('\\n')[(+(()=>{const h=document.querySelector('.pk-code .ln.is-hl');return h?h.getAttribute('data-line'):''})()||1)-1]})`));
T('Run: a click on the file:line of a play opens Details at the line of the play name', r.tab === 'details' && /playbooks\/proxy\/deploy-proxy\.yml/.test(r.path) && /^- name: Switch and restart the proxy$/.test(r.txt), r);
await open('pb=deploy-mailer.yml&theme=light');
r = pj(await ev(ANS));
T('Run: an imported playbook adds its play first (deploy-mailer: Check the prerequisites, then Roll out the mailer)', /^1 Check the prerequisites .* 2 Roll out the mailer serial: 1 · max_fail_percentage: 0 /.test(r.roll), r.roll);
// ================= removed sentences, all Ansible options, the Rules page =================
await open('tab=run&hosts=job-eu-01,job-us-01&opts=open&theme=light');
T('removed sentences: no cfg note, no "Connection of each host" caption, no "with the same connection variables"', await ev(`!/To change a value|Connection of each host|same connection variables|affects all playbooks/.test(document.getElementById('app-main').innerText)`), null);
// ---- the Ansible options block (one block: the old kit block, with the effective configuration folded in)
const OP = `JSON.stringify((()=>{const s=document.querySelector('.optsec');if(!s)return null;const vis=e=>!e.classList.contains('is-hidden');return {open:s.dataset.open,exp:s.querySelector('#otoggle').getAttribute('aria-expanded'),title:s.querySelector('.ogt--title span').textContent,count:s.querySelector('.ogt--title .og').textContent,ph:s.querySelector('#oflt').placeholder,sel:s.querySelector('.selector__text').textContent,unset:s.querySelector('[data-unset-switch]').checked,edit:s.querySelector('[data-edit-switch]').checked,ctlShown:getComputedStyle(s.querySelector('#octl')).display!=='none'&&s.querySelector('.opts').offsetParent!==null,
 groups:[...s.querySelectorAll('.ogrp')].filter(vis).map(g=>g.dataset.sec+':'+[...g.querySelectorAll('.orow')].filter(vis).length),
 gb:[...s.querySelectorAll('.ogrp')].filter(vis).map(g=>g.querySelector('.og').textContent),
 total:s.querySelectorAll('.orow:not([data-conn])').length}})())`;
const VIS = `[...document.querySelectorAll('.orow:not(.is-hidden):not([data-conn])')].map(r=>r.dataset.cfgid)`;
const SRC = k => `(()=>{const r=document.querySelector('.orow[data-cfgid="${k}"] .osrc');return r?r.textContent.trim()+'|'+(r.tagName==='BUTTON'?'link':'text')+'|'+(r.querySelector('svg')?'lock':'')+'|'+(r.classList.contains('muted')?'muted':''):''})()`;
await open('tab=run&theme=light');
r = pj(await ev(OP));
T('Options: ONE block, directly under the Ansible section (Rollout) and last in the Run tab (the page has no last-run block), closed by default', r.open === '0' && r.exp === 'false' && !r.ctlShown && await ev(`(()=>{const o=document.querySelector('.optsec'),slot=o.parentElement,low=slot.parentElement;return slot.classList.contains('rn19__o')&&slot.previousElementSibling.querySelector('.ans')!==null&&low.lastElementChild===slot})()`), r);
T('Options: the header has a chevron, the title "Ansible options" and the count of options in effect (10 in the seed of the fake API)', r.title === 'Ansible options' && r.count === '10' && await ev(`!!document.querySelector('.optsec #otoggle svg.icon')`), r);
await open('tab=run&opts=open&theme=light');
r = pj(await ev(OP));
T('opts=open: the block opens with the filter "Filter options", the selector "All sections", the switches Unset and Edit (both off) and the link "Open ansible.cfg"', r.open === '1' && r.exp === 'true' && r.ctlShown && r.ph === 'Filter options' && r.sel === 'All sections' && !r.unset && !r.edit && await ev(`(()=>{const l=document.querySelector('[data-open-cfg]'),e=document.querySelector('[data-edit-switch]');return !!l&&l.textContent==='Open ansible.cfg'&&l.getBoundingClientRect().left>e.getBoundingClientRect().right-1})()`), r);
// The seed of the fake API has 10 options in effect (file or Pupitre, 10.17): defaults 8 and ssh_connection 2. The page draws the rows that show only.
T('Unset OFF: the options in effect show, with the connection card first: host connection 2, defaults 8, ssh_connection 2; header count 10', r.groups.join() === 'host connection:2,defaults:8,ssh_connection:2' && r.gb.join() === '2,8,2' && r.count === '10' && r.total === 10, r);
T('Unset OFF: the 7 keys of the old effective table that the file or Pupitre sets are in view (inventory, roles_path, forks, host_key_checking, retry_files_enabled, pipelining, ssh_args); timeout, gathering and become_method have the source default and are not in view', await ev(`(()=>{const v=${VIS};return ['defaults:inventory','defaults:roles_path','defaults:forks','defaults:host_key_checking','defaults:retry_files_enabled','ssh_connection:pipelining','ssh_connection:ssh_args'].every(k=>v.includes(k))&&!['defaults:timeout','defaults:gathering','privilege_escalation:become_method'].some(k=>v.includes(k))&&v.length===10})()`), await ev(VIS));
T('Unset OFF: the keys that Pupitre fixes show too (remote_user, callbacks_enabled, collections_scan_sys_path); an option that is neither set, fixed nor needed is not in view (interpreter_python)', await ev(`(()=>{const v=${VIS};return ['defaults:remote_user','defaults:callbacks_enabled','defaults:collections_scan_sys_path'].every(k=>v.includes(k))&&!v.includes('defaults:interpreter_python')})()`), null);
T('Source marker: fixed options show a lock and "Pupitre" (grey, short reason in the title), set options show a link ansible.cfg:N, other options show "default" in grey', await ev(`['defaults:inventory','defaults:host_key_checking','defaults:retry_files_enabled','defaults:remote_user'].every(k=>{const r=document.querySelector('.orow[data-cfgid="'+k+'"] .osrc');return r.textContent.trim()==='Pupitre'&&r.tagName==='SPAN'&&!!r.querySelector('svg')&&r.classList.contains('muted')&&r.title.length>5})`), null);
T('Source marker: roles_path ansible.cfg:3, forks ansible.cfg:4, pipelining ansible.cfg:9, ssh_args ansible.cfg:10 (links); timeout, gathering, become_method have no row (source default; they show with Unset, see below)', await ev(`${SRC('defaults:roles_path')}==='ansible.cfg:3|link||'&&${SRC('defaults:forks')}==='ansible.cfg:4|link||'&&${SRC('ssh_connection:pipelining')}==='ansible.cfg:9|link||'&&${SRC('ssh_connection:ssh_args')}==='ansible.cfg:10|link||'&&${SRC('defaults:timeout')}===''&&${SRC('defaults:gathering')}===''&&${SRC('privilege_escalation:become_method')}===''`), await ev(SRC('defaults:forks')));
T('Rail: the blue rail marks the options that ansible.cfg sets (roles_path, forks, pipelining), not the fixed-only ones (remote_user); the default ones (timeout) are checked with Unset', await ev(`(()=>{const rail=k=>/inset/.test(getComputedStyle(document.querySelector('.orow[data-cfgid="'+k+'"] > .ocell-k')).boxShadow);return rail('defaults:roles_path')&&rail('defaults:forks')&&rail('ssh_connection:pipelining')&&!rail('defaults:remote_user')})()`), null);
T('Connection card: first, rows "host | user deploy group_vars/all.yml:2 | key of the run", read-only (no field, no lock)', await ev(`(()=>{const g=document.querySelector('.ogrp');const rows=[...g.querySelectorAll('.orow')];return g.dataset.sec==='host connection'&&rows.length===2&&rows.every(x=>/^(job-eu-01|job-us-01)\\s*user deploy\\s*group_vars\\/all\\.yml:2\\s*key of the run$/.test(x.innerText.replace(/\\s+/g,' ').replace(/(\\w) user/,'$1 user')))&&!g.querySelector('.oed,.oi--fix,.help')})()`), await ev(`[...document.querySelectorAll('[data-conn]')].map(x=>x.innerText.replace(/\\s+/g,' '))`));
await click('[data-conn] .osrc.lnk'); await sleep(150);
r = pj(await ev(DET));
T('Connection card: the link group_vars/all.yml:2 opens Details at that line', r.tab === 'details' && /group_vars\/all\.yml/.test(r.path) && r.line === '2', r);
await open('tab=run&opts=open&theme=light');
await ev(`document.querySelector('.orow[data-cfgid="defaults:roles_path"] .osrc').click()`); await sleep(150);
r = pj(await ev(DET));
T('Source link ansible.cfg:3 opens Details on ansible.cfg line 3', r.tab === 'details' && /ansible\.cfg/.test(r.path) && r.line === '3', r);
await open('tab=run&opts=open&theme=light');
await ev(`document.querySelector('.orow[data-cfgid="defaults:forks"] .osrc').click()`); await sleep(150);
r = pj(await ev(DET));
T('Source link ansible.cfg:4 (forks) opens Details on ansible.cfg line 4', r.tab === 'details' && /ansible\.cfg/.test(r.path) && r.line === '4', r);
await open('tab=run&opts=open&theme=light');
await click('[data-open-cfg]'); await sleep(150);
T('"Open ansible.cfg" in the header opens Details on ansible.cfg', await ev(`document.querySelector('[role=tab][aria-selected=true]').dataset.tab==='details'&&/ansible\\.cfg/.test((document.querySelector('.v18-files__cur')||{textContent:''}).textContent.trim())`), null);
await open('tab=run&opts=open&theme=light');
T('Options: the values have the type colours (bool blue, number green, text dark red)', await ev(`(()=>{const c=sel=>getComputedStyle(document.querySelector(sel)).color;return !!document.querySelector('.orow[data-cfgid="defaults:forks"] .val--n')&&c('.orow[data-cfgid="defaults:forks"] .val--n')!==c('.orow[data-cfgid="defaults:roles_path"] .oval')&&c('.orow[data-cfgid="defaults:host_key_checking"] .val--b')!==c('.orow[data-cfgid="defaults:forks"] .val--n')})()`), null);
T('Options: at 1440 the cards are side by side', await ev(`(()=>{const g=[...document.querySelectorAll('.ogrp')].filter(x=>!x.classList.contains('is-hidden'));const a=g[0].getBoundingClientRect(),b=g[1].getBoundingClientRect();return Math.abs(a.top-b.top)<6&&b.left>a.right-2})()`), null);
T('Options: a fixed option has a lock icon and no field (inventory, host_key_checking, retry_files_enabled); forks has a field', await ev(`['inventory','host_key_checking','retry_files_enabled'].every(k=>{const r=document.querySelector('.orow[data-cfgid="defaults:'+k+'"]');return !!r.querySelector('.oi--fix')&&!r.querySelector('.oed')&&!r.hasAttribute('data-edit')})&&!!document.querySelector('.orow[data-cfgid="defaults:forks"] .oed')&&!document.querySelector('.orow[data-cfgid="defaults:forks"] .oi--fix')`), null);
T('Options: the i button shows the meaning in the tooltip; the lock button says "Fixed by Pupitre" and gives the short reason', await ev(`(()=>{const b=document.querySelector('.orow[data-cfgid="defaults:forks"] .i');b.dispatchEvent(new MouseEvent('mouseenter'));const t=document.querySelector('#tip');const a=!!t&&t.getAttribute('role')==='tooltip'&&/Maximum number of hosts/.test(t.textContent);b.dispatchEvent(new MouseEvent('mouseleave'));const l=document.querySelector('.orow[data-cfgid="defaults:host_key_checking"] .oi--fix');l.dispatchEvent(new MouseEvent('mouseenter'));const t2=document.querySelector('#tip');return a&&!!t2&&/^Fixed by Pupitre\\. Unknown host keys are refused\\./.test(t2.textContent)})()`), null);
await ev(`document.body.click()`);
T('Options: values are read-only until Edit (no field is visible)', await ev(`[...document.querySelectorAll('.optsec .oed')].every(e=>e.offsetParent===null)`), null);
// Unset
await click('[data-unset-switch]'); await sleep(120);
r = pj(await ev(OP));
T('Unset ON: every option of every section shows (167, 12 cards) and the connection card stays first; the counts of options in effect stay (2, 8, 2 and the header 10)', r.unset && r.groups.length === 13 && r.groups[0] === 'host connection:2' && r.groups.slice(1).reduce((a, x) => a + +x.split(':')[1], 0) === 167 && r.groups[1] === 'defaults:97' && r.gb.slice(0, 3).join() === '2,8,2' && r.count === '10', r);
T('Unset ON: an option that the folder does not set shows its DEFAULT value in the muted style with the marker "default" (timeout 10, gathering implicit, action_warnings true)', await ev(`(()=>{const v=k=>document.querySelector('.orow[data-cfgid="defaults:'+k+'"] .ocell-v');const m=k=>v(k).querySelector('.oval').classList.contains('odef');return /^10/.test(v('timeout').textContent.trim())&&/implicit/.test(v('gathering').textContent)&&/true/.test(v('action_warnings').textContent)&&/default$/.test(v('action_warnings').textContent.trim())&&m('timeout')&&m('gathering')&&!document.querySelector('.orow[data-cfgid="defaults:forks"] .oval').classList.contains('odef')&&getComputedStyle(v('timeout').querySelector('.oval')).color!==getComputedStyle(v('forks').querySelector('.oval')).color})()`), null);
T('Rail with Unset: the default option timeout has no blue rail, the set option roles_path has', await ev(`(()=>{const rail=k=>/inset/.test(getComputedStyle(document.querySelector('.orow[data-cfgid="'+k+'"] > .ocell-k')).boxShadow);return rail('defaults:roles_path')&&!rail('defaults:timeout')})()`), null);
T('Unset ON: a card of more than 24 rows spans the width (defaults)', await ev(`document.querySelector('.ogrp[data-sec=defaults]').classList.contains('is-big')`), null);
// section selector
await click('#sec-btn'); await sleep(120);
T('Section selector: a menu lists All sections (167), the connection card and the 12 sections with counts, checkbox style', await ev(`(()=>{const m=document.querySelector('.menu--multi');if(!m)return false;const it=[...m.querySelectorAll('.menu__item')];return it.length===14&&/All sections/.test(it[0].textContent)&&/167/.test(it[0].textContent)&&/host connection\\s*2/.test(it[1].textContent)&&/defaults\\s*97/.test(it[2].textContent)&&/ssh_connection\\s*12/.test(it[3].textContent)&&!!m.querySelector('.cbx')})()`), null);
await ev(`document.querySelector('[data-sec-k=ssh_connection]').click()`); await sleep(100);
r = pj(await ev(OP));
T('Section selector: choosing ssh_connection narrows to one card of 12 options; the button shows the name', r.groups.join() === 'ssh_connection:12' && r.sel === 'ssh_connection', r);
await ev(`document.querySelector('[data-sec-k=privilege_escalation]').click()`); await sleep(100);
r = pj(await ev(OP));
T('Section selector: a second section adds a card (2 sections); All sections resets', r.groups.join() === 'ssh_connection:12,privilege_escalation:7' && r.sel === '2 sections', r);
await ev(`document.querySelector('[data-sec-all]').click()`); await sleep(100);
await ev(`document.dispatchEvent(new KeyboardEvent('keydown',{key:'Escape',bubbles:true}))`); await sleep(100);
await ev(`(()=>{const m=document.querySelector('.menu--multi');if(m)document.querySelector('#sec-btn').click()})()`); await sleep(100);
T('Section selector: Escape or a second click closes the menu', await ev(`!document.querySelector('.menu--multi')`), null);
// filter
await ev(`(()=>{const i=document.querySelector('#oflt');i.value='retry';i.dispatchEvent(new Event('input',{bubbles:true}))})()`); await sleep(100);
T('Filter: "retry" keeps the matching options of every section, set or not; the connection rows hide', await ev(`(()=>{const v=[...document.querySelectorAll('.orow:not(.is-hidden)')];return v.length>=1&&v.length<10&&v.some(x=>x.dataset.cfgid==='defaults:retry_files_enabled')&&!v.some(x=>x.dataset.conn)})()`), null);
await ev(`(()=>{const i=document.querySelector('#oflt');i.value='zzzz';i.dispatchEvent(new Event('input',{bubbles:true}))})()`); await sleep(100);
T('Filter: no match gives "No option matches."', await ev(`!document.querySelector('#empty-opts').hidden&&document.querySelector('#empty-opts').textContent==='No option matches.'`), null);
await ev(`(()=>{const i=document.querySelector('#oflt');i.value='';i.dispatchEvent(new Event('input',{bubbles:true}))})()`); await sleep(100);
// Edit
await click('[data-edit-switch]'); await sleep(120);
T('Edit ON: the values become fields (select for bool, text for forks: 12.7 gives a text field for each option that is not a boolean or a list of choices); fixed rows and rows of an option that is not permitted (ssh_args) keep no field; the source marker stays', await ev(`(()=>{const f=k=>document.querySelector('.orow[data-cfgid="'+k+'"] .oed');return f('defaults:forks').offsetParent!==null&&f('defaults:forks').type==='text'&&f('ssh_connection:pipelining').tagName==='SELECT'&&!f('ssh_connection:ssh_args')&&!document.querySelector('.orow[data-cfgid="defaults:inventory"] .oed')&&document.querySelector('.orow[data-cfgid="defaults:inventory"] .ocell-v .oval').offsetParent!==null&&document.querySelector('.orow[data-cfgid="defaults:forks"] .oval').offsetParent===null&&document.querySelector('.orow[data-cfgid="defaults:forks"] .osrc').offsetParent!==null})()`), null);
T('Edit ON: the connection card stays read-only', await ev(`!document.querySelector('[data-conn] .oed')`), null);
// The fake API holds ansible.cfg: the checks read it from the state of the fake.
const cfgText = async () => (await h.state()).files['ansible.cfg'];
await ev(`(()=>{const i=document.querySelector('.orow[data-cfgid="defaults:timeout"] .oed');i.value='25';i.dispatchEvent(new Event('change',{bubbles:true}))})()`); await sleep(250);
const cfg1 = await cfgText();
T('Edit: a change of a default option writes it into ansible.cfg when the field loses the focus (toast, key in [defaults]); its source is now a link ansible.cfg:N and the rail shows', await ev(`/written to ansible\\.cfg/.test((document.querySelector('.toast')||{}).textContent||'')`) && /^\[defaults\][\s\S]*\ntimeout = 25\n/.test(cfg1) && await ev(`document.querySelector('.orow[data-cfgid="defaults:timeout"]').dataset.set==='1'&&/^ansible\\.cfg:\\d+$/.test(document.querySelector('.orow[data-cfgid="defaults:timeout"] .osrc').textContent)&&document.querySelector('.optsec').classList.contains('is-edit')&&document.querySelector('.ogt--title .og').textContent==='11'`), [await ev(`JSON.stringify({toast:(document.querySelector('.toast')||{}).textContent,set:document.querySelector('.orow[data-cfgid="defaults:timeout"]').dataset.set,src:document.querySelector('.orow[data-cfgid="defaults:timeout"] .osrc').textContent,edit:document.querySelector('.optsec').classList.contains('is-edit'),count:document.querySelector('.ogt--title .og').textContent})`), cfg1]);
await ev(`(()=>{const i=document.querySelector('.orow[data-cfgid="privilege_escalation:become_user"] .oed');i.value='ops';i.dispatchEvent(new Event('change',{bubbles:true}))})()`); await sleep(250);
const cfg2 = await cfgText();
T('Edit: an option of a section that ansible.cfg does not have creates the section (privilege_escalation); it is now in effect (count 12)', /\[privilege_escalation\]\nbecome_user = ops/.test(cfg2) && await ev(`document.querySelector('.ogt--title .og').textContent==='12'`), [await ev(`document.querySelector('.ogt--title .og').textContent`), cfg2]);
T('Edit: the state of the switches stays after a write (Unset and Edit still on)', await ev(`document.querySelector('[data-unset-switch]').checked&&document.querySelector('[data-edit-switch]').checked`), null);
await open('tab=run&pb=deploy-proxy.yml&opts=open&theme=light');
await click('[data-edit-switch]');
await ev(`(()=>{const i=document.querySelector('.orow[data-cfgid="defaults:forks"] .oed');i.value='2';i.dispatchEvent(new Event('change',{bubbles:true}))})()`); await sleep(250);
const cfg3 = await cfgText();
T('Edit: a change of forks writes ansible.cfg and the Rollout rows update at once', /forks = 2/.test(cfg3) && await ev(`/2 at a time/.test(document.querySelector('.vr--roll .ro').innerText)&&/forks 2/.test(document.querySelector('.vr--roll .ro').innerText)`), await ev(`document.querySelector('.vr--roll .ro').innerText`));
await open('tab=run&opts=unset&theme=light');
r = pj(await ev(OP));
T('opts=unset: the block opens with Unset ON, all 167 options and their default values', r.open === '1' && r.unset && !r.edit && r.groups.length === 13, r);
await open('tab=run&opts=unset&theme=light&scale=many');
T('opts=unset with scale=many: still 167 option rows', await ev(`document.querySelectorAll('.orow:not([data-conn])').length===167`), null);
await open('tab=run&opts=open&theme=light&scale=many&pb=deploy-proxy.yml&hosts=proxy-eu-01,proxy-eu-02,proxy-eu-03,proxy-eu-04,proxy-eu-05,proxy-eu-06,proxy-eu-07,proxy-eu-08');
T('Connection card with 8 selected hosts: 6 rows and the line "+ 2 more hosts"', await ev(`document.querySelectorAll('[data-conn]').length===6&&/\\+ 2 more hosts/.test(document.querySelector('.ogrp .onote--more').textContent)`), await ev(`document.querySelectorAll('[data-conn]').length+' '+(document.querySelector('.onote--more')||{}).textContent`));
await open('tab=run&opts=unset&theme=light');
await ev(`document.querySelector('#otoggle').click()`); await sleep(100);
r = pj(await ev(OP));
T('Options: the chevron folds the block again (closed, the controls hide); a second click opens it with the same state', r.open === '0' && !r.ctlShown && (await ev(`document.querySelector('#otoggle').click(); 1`), await sleep(80), pj(await ev(OP)).unset === true), r);
// layout at 390
await open('tab=run&opts=unset&theme=light', 390);
T('Options at 390: the cards are stacked in one column and the page does not scroll sideways', await ev(`(()=>{const g=[...document.querySelectorAll('.ogrp')].filter(x=>!x.classList.contains('is-hidden'));const a=g[0].getBoundingClientRect(),b=g[1].getBoundingClientRect();return b.top>a.bottom-2&&Math.abs(a.left-b.left)<4&&document.documentElement.scrollWidth<=innerWidth+1&&a.right<=innerWidth})()`), null);
await open('tab=run&opts=open&theme=light', 390);
T('Options at 390: the cards in effect are stacked (one column: connection, defaults, ssh_connection; the seed has no option in effect in privilege_escalation)', await ev(`(()=>{const g=[...document.querySelectorAll('.ogrp')].filter(x=>!x.classList.contains('is-hidden'));let ok=g.length===3;for(let i=1;i<g.length;i++)ok=ok&&g[i].getBoundingClientRect().top>g[i-1].getBoundingClientRect().bottom-2;return ok&&document.documentElement.scrollWidth<=innerWidth+1&&[...document.querySelectorAll('.orow:not(.is-hidden) .osrc')].every(e=>e.getBoundingClientRect().right<=innerWidth)&&getComputedStyle(document.querySelector('[data-open-cfg]')).display!=='none'})()`), null);
await open('tab=run&opts=unset&theme=light', 390);
await click('[data-edit-switch]'); await sleep(100);
T('Options at 390 with Unset and Edit on: no sideways scroll, fields stay inside the cards', await ev(`document.documentElement.scrollWidth<=innerWidth+1&&[...document.querySelectorAll('.orow:not(.is-hidden) .oed')].every(e=>e.getBoundingClientRect().right<=innerWidth)`), null);
await open('tab=run&opts=open&theme=dark');
T('Options in dark mode: the card background and the text follow the dark tokens', await ev(`(()=>{const c=getComputedStyle(document.querySelector('.ogrp > .area__body')).backgroundColor.match(/\\d+/g).map(Number);return c[0]<80&&c[1]<80&&c[2]<80})()`), null);

}
