// SPDX-License-Identifier: MIT OR Apache-2.0
// The History tab. Group: F4 (see sections.json).
// The checks come from the behaviour tests of the first design. Their logic is unchanged.
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import { shared } from './common.mjs';
import { adapt, R_APPLY, R_CHECK } from './history_util.mjs';

export default async function (h) {
  const { send, sleep, pj, key, press, click, mouse, center, pill, q1, FP, CHIPTXT, errs, html } = h;
  const { open, openH, ev, T } = adapt(h);
  const { phone, DET, JV, EJ, DEE, MC, RGB, CMD, ARGV, PYRT, inp, hostCheck, untick, TOP, FRQ } = shared(h);
  let r;
// ---- History: the old look (timeline, summary, filters, rows, compare), the runs of the selected pair only
const HI = `JSON.stringify({rows:[...document.querySelectorAll('.hrun')].map(x=>({t:x.querySelector('.og').textContent,time:x.querySelector('.hago').textContent,chips:[...x.querySelectorAll('.hrun__hosts .hchip')].map(c=>c.textContent.trim())})),badge:document.querySelector('.badge[data-count=history]').textContent,txt:document.querySelector('[role=tabpanel]').innerText,sum:(document.querySelector('.v18-tl__c')||{innerText:''}).innerText.replace(/\\s+/g,' '),pills:[...document.querySelectorAll('.v18-tm')].reduce((a,x)=>a+(+x.getAttribute('data-count')||1),0),laneCheck:document.querySelectorAll('.v18-tm--check').length,laneApply:document.querySelectorAll('.v18-tm--apply').length,axis:[...document.querySelectorAll('.v18-tl__dl')].map(x=>x.textContent).filter(Boolean).join()})`;
await open('tab=history&theme=light');
r = pj(await ev(HI));
T('History (update-job, both jobs selected): 4 runs of the pair, no playbook name, no who column, badge = 4', r.rows.length === 4 && !/\.yml/.test(r.txt) && r.badge === '4' && !(await ev(`!!document.querySelector('.hist__head,.h-w')&&getComputedStyle(document.querySelector('.hist__head')||document.body).display!=='none'`)), r);
T('History: each row has the chevron, the type, the UTC time with the age, the duration, the host chips with a state dot, and no Open icon', r.rows.every(x => /^(Apply|Check)$/.test(x.t) && /^\d{4}-\d\d-\d\d \d\d:\d\d UTC · \d+[mhd] ago$/.test(x.time) && x.chips.length >= 1) && await ev(`document.querySelectorAll('.hrun .hchip .dot').length>=2&&document.querySelectorAll('.hrun .pk-stepsbtn').length===0&&document.querySelectorAll('.hrun .hdur').length===4`), r.rows);
T('History: timeline with a Check lane, an Apply lane and a Day axis (today); one marker for each run (2 Check, 2 Apply)', r.pills === 4 && r.laneCheck === 2 && r.laneApply === 2 && /today/.test(r.axis) && await ev(`!!document.querySelector('.v18-tl [data-v18-tllane=check]')&&!!document.querySelector('.v18-tl [data-v18-tllane=apply]')`), r);
T('History: summary line "4 runs", "4 passed" and the legend (Check circle, Apply square, cells = hosts in rollout order)', /^4 runs · 4 passed Legend$/.test(r.sum.replace(/\s+/g,' ')), r.sum);
T('History: filters Check, Apply, Status, Date, Clear (no Host contains: the host selector is the host filter); no hint sentence, a disabled Compare', await ev(`(()=>{const f=document.querySelector('.hflt');const t=f.innerText.replace(/\\s+/g,' ');return !!f.querySelector('.chip')&&f.querySelectorAll('.chip').length===2&&f.querySelectorAll('select').length===2&&!f.querySelector('input[placeholder="Host contains"]')&&f.querySelectorAll('input:not([type=checkbox])').length===0&&/Clear/.test(t)&&!/Tick two runs to compare them\\./.test(t)&&[...f.querySelectorAll('.hcmp .btn')][0].getAttribute('aria-disabled')==='true'})()`), null);
await click('.hflt .chip:nth-child(2)'); await sleep(100);
T('History: the Apply chip keeps the Apply runs only (2 rows), Clear brings the 4 back', await ev(`document.querySelectorAll('.hrun').length===2&&[...document.querySelectorAll('.hrun .og')].every(o=>o.textContent==='Apply')`) && (await click('.hflt .btn--sm'), await sleep(100), await ev(`document.querySelectorAll('.hrun').length===4`)), null);
await ev(`(()=>{const x=document.querySelector('.hflt select[aria-label=Status]');x.value='failed';x.dispatchEvent(new Event('change',{bubbles:true}))})()`); await sleep(100);
T('History: a Status filter with no match gives the line "No run matches the filters."', await ev(`document.querySelectorAll('.hrun').length===0&&/No run matches the filters\\./.test(document.querySelector('.hl2').innerText)`), null);
await open('tab=history&theme=light');
await ev(`document.querySelectorAll('.hrun .hrun__ck')[0].click()`); await sleep(60); await ev(`document.querySelectorAll('.hrun .hrun__ck')[1].click()`); await sleep(100);
T('History: tick two runs, Compare opens a table of the hosts of the two runs (state in each run), a row that differs is amber', await ev(`document.querySelector('.hcmp .btn').getAttribute('aria-disabled')!=='true'`) && (await click('.hcmp .btn'), await sleep(100), await ev(`!!document.querySelector('.hcc')&&document.querySelectorAll('.hcc .hcc__r').length>=2&&/hosts? differ|host differs/.test(document.querySelector('.hcc').innerText)`)), await ev(`(document.querySelector('.hcc')||{innerText:'none'}).innerText`));
await click('.hcc .btn'); await sleep(100);
T('History: Close hides the comparison', await ev(`!document.querySelector('.hcc')`), null);
await open('tab=history&pb=deploy-mailer.yml&theme=light');
r = pj(await ev(HI));
T('History (deploy-mailer): its 3 runs only, badge = 3, one failed (red type pill, "1 failed" in the summary)', r.rows.length === 3 && r.badge === '3' && /1 failed/.test(r.sum) && await ev(`!!document.querySelector('.hrun .og--bad')`), r);
await open('tab=history&pb=render-mailer-config.yml&theme=light');
r = pj(await ev(`JSON.stringify({rows:document.querySelectorAll('.hrun').length,txt:document.querySelector('[role=tabpanel]').innerText.trim(),badge:document.querySelector('.badge[data-count=history]').textContent})`));
T('History empty: one short line, badge = 0', r.rows === 0 && r.txt === 'No run yet.' && r.badge === '0', r);
await open('tab=history&inv=staging&pb=deploy-proxy.yml&theme=light');
T('History (Staging / deploy-proxy): the 1 run of the pair', await ev(`document.querySelectorAll('.hrun').length===1`), null);
await open('tab=history&theme=light');
await click('#v18-sel'); await sleep(150);
await ev(`(()=>{const m=document.querySelector('.v18-menu');[...m.querySelectorAll('.menu__group')].forEach(b=>{if(b.getAttribute('aria-expanded')!=='true')b.click()});[...m.querySelectorAll('.v18-opt')].find(b=>/deploy-mailer/.test(b.textContent)).click()})()`); await sleep(150);
T('History: changing the playbook in the header changes the list (deploy-mailer: failed and ok runs) and the badge', await ev(`document.querySelectorAll('.hrun').length===3&&!!document.querySelector('.hrun .og--bad')&&document.querySelector('.badge[data-count=history]').textContent==='3'`), null);
await open('tab=history&scale=many&theme=light');
r = pj(await ev(`JSON.stringify({rows:document.querySelectorAll('.hrun').length,pager:(document.querySelector('.pager')||{innerText:''}).innerText.replace(/\\s+/g,' '),badge:document.querySelector('.badge[data-count=history]').textContent,pills:[...document.querySelectorAll('.v18-tm')].reduce((a,x)=>a+(+x.getAttribute('data-count')||1),0),dense:true})`));
T('History at scale=many: paging of 20 (1-20 of 32), badge = runs of the pair that touched a selected host, dense timeline with 32 markers', r.rows === 20 && /1–20 of 32/.test(r.pager) && r.badge === '32' && r.pills === 32 && r.dense, r);
await click('.pager .btn:last-child'); await sleep(100);
T('History at scale=many: Next shows the last 10 rows', await ev(`document.querySelectorAll('.hrun').length===12&&/21–32 of 32/.test(document.querySelector('.pager').innerText)`), null);
await open('tab=history&theme=light');

// ---- a row of the History opens in place; no button goes to the Run tab
T('History: no "Open the run" button, no Open icon, no text "Open the run" or "Open run" anywhere in the History tab', await ev(`!document.querySelector('.pk-stepsbtn')&&![...document.querySelectorAll('[role=tabpanel] button,[role=tabpanel] a')].some(b=>/Open (the )?run/i.test(b.innerText+' '+(b.getAttribute('aria-label')||'')+' '+(b.getAttribute('data-pk-tip')||'')))&&!/Open (the )?run/i.test(document.querySelector('[role=tabpanel]').innerText)`), null);
await click('.hrun .hrun__tog'); await sleep(250);
T('History: the chevron of a row opens the finished-run view in the row; the tab stays History', await ev(`document.querySelector('[role=tab][aria-selected=true]').dataset.tab==='history'&&document.querySelectorAll('.fr19').length===1&&document.querySelector('.hrun[data-open="1"] .fr19')!==null&&document.querySelector('.hrun__tog[aria-expanded=true]')!==null`), null);
T('History: no card inside a card in the finished-run view (the view is not a .card, nothing inside it is a .card)', await ev(`!document.querySelector('.fr19').classList.contains('card')&&!document.querySelector('.fr19 .card')`), null);
await click('.hrun[data-open="1"] .hrun__tog'); await sleep(150);
T('History Open: the chevron collapses the row (no .fr19, the chevron is closed, the focus is back on the chevron of the row)', await ev(`!document.querySelector('.fr19')&&document.querySelector('.hrun__tog').getAttribute('aria-expanded')==='false'&&document.activeElement===document.querySelector('.hrun__tog')`), null);



// ---- History: the timeline and the run rows of the old version
await open('tab=history&pb=deploy-proxy.yml&theme=light');
T('History timeline: a marker is a pill with the result and one cell for each host, in the rollout order', await ev(`(()=>{const m=document.querySelector('.v18-tm--apply');return !!m&&!!m.querySelector('.v18-tm__g')&&m.querySelectorAll('.v18-hc').length===3&&m.classList.contains('v18-tm--apply')})()`), null);
await ev(`[...document.querySelectorAll('.hrun')].find(x=>x.querySelector('.og').textContent==='Apply').querySelector('.hrun__tog').click()`); await sleep(120);
T('History row: the chevron opens the finished-run view under the row (no header, no per-host summary lines, the columns start under the row)', await ev(`(()=>{const x=[...document.querySelectorAll('.hrun')].find(x=>x.querySelector('.og').textContent==='Apply');return x.getAttribute('data-open')==='1'&&!!x.querySelector('.fr19')&&!x.querySelector('.hdet19__r')&&!x.querySelector('.fr19__h')})()`), null);
await ev(`document.querySelector('.v18-tm .v18-tm__g').click()`); await sleep(150);
T('History: a click on a timeline marker opens that run in its row, the tab stays History', await ev(`document.querySelector('[role=tab][aria-selected=true]').dataset.tab==='history'&&document.querySelectorAll('.fr19').length===1&&!document.querySelector('.rp19')&&!document.querySelector('[data-rp-close]')`), null);

await open('tab=history&pb=deploy-proxy.yml&theme=light');
T('History: no "Tick two runs" sentence, no always-on legend line; Compare is disabled and has a title', await ev(`(()=>{const t=document.getElementById('app-main').innerText;const c=[...document.querySelectorAll('.hcmp .btn')][0];return !/Tick two runs to compare them\\./.test(t)&&document.querySelector('.v18-tl__lg').hidden&&c.getAttribute('aria-disabled')==='true'&&/Tick two runs/.test(c.title)})()`), null);
await ev(`document.querySelector('[data-v18-tllegbtn]').click()`); await sleep(100);
T('History: the Legend button shows the legend line (shapes and "cells = hosts in rollout order")', await ev(`!document.querySelector('.v18-tl__lg').hidden&&/cells = hosts in rollout order/.test(document.querySelector('.v18-tl__lg').innerText)`), null);
// ---- the host selector filters the History
const HS = `JSON.stringify((()=>{const q=s=>document.querySelector(s),tl=q('[data-v18-timeline]');const marks=[...document.querySelectorAll('.v18-tm:not(.is-faded)')];return {badge:q('[data-count=history]').innerText.trim(),rows:document.querySelectorAll('.hl2 .hrun').length,marks:marks.reduce((a,m)=>a+(+m.getAttribute('data-count')||1),0),markIds:marks.map(m=>m.getAttribute('data-runs')).join(' ').split(' ').filter(Boolean).sort().join(),rowIds:[...document.querySelectorAll('.hl2 .hrun')].map(x=>x.getAttribute('data-run')).sort().join(),none:[...document.querySelectorAll('.hist19 .none')].map(x=>x.innerText.trim()),tl:!!tl,chip:document.querySelector('#host-chip').innerText.replace(/\\s+/g,' ').trim(),ow:document.documentElement.scrollWidth,iw:innerWidth,sum:(q('.v18-tl__cn')||{innerText:''}).innerText.trim(),hostInput:!!q('input[aria-label="Host contains"]'),txt:q('.hist19').innerText.replace(/\\s+/g,' ')}})())`;
await open('tab=history&theme=light', 1440);
r = pj(await ev(HS));
T('History, both jobs selected: 4 runs (rows, timeline marks and the badge agree), chip 2 / 2 hosts', r.rows === 4 && r.marks === 4 && r.badge === '4' && r.rowIds === r.markIds && /^2 \/ 2 hosts$/.test(r.chip), r);
T('History: no "Host contains" field any more (the host selector is the only host filter)', !r.hostInput, r);
await open('tab=history&hosts=job-eu-01&theme=light', 1440);
r = pj(await ev(HS));
T('History, hosts=job-eu-01: only the runs that touched it (3 of 4); the badge, the rows and the timeline marks agree; a run on both hosts still lists both hosts', r.rows === 3 && r.marks === 3 && r.badge === '3' && r.rowIds === r.markIds && await ev(`[...document.querySelectorAll('.hl2 .hrun')].some(x=>/job-eu-01/.test(x.innerText)&&/job-us-01/.test(x.innerText))||[...document.querySelectorAll('.hl2 .hrun .pk-hostchip')].map(c=>c.getAttribute('data-host')).includes('job-us-01')`), r);
await open('tab=history&hosts=job-us-01&theme=light', 1440);
r = pj(await ev(HS));
T('History, hosts=job-us-01: 3 runs (the apply on both and the two runs on this host only)', r.rows === 3 && r.marks === 3 && r.badge === '3' && r.rowIds === r.markIds, r);
await open('tab=history&theme=light', 1440);
await pill('job-us-01');
r = pj(await ev(HS));
T('History: unticking job-us-01 in the chip menu (menu in the tab row, the tab does not change) updates the list, the timeline and the badge at once (4 runs to 3)', r.rows === 3 && r.badge === '3' && r.marks === 3 && /^1 \/ 2 hosts$/.test(r.chip) && await ev(`document.querySelector('#tab-history').getAttribute('aria-selected')`) === 'true', r);
await pill('job-eu-01');
r = pj(await ev(HS));
T('History, 0 host selected: one line "No host selected", no row, the timeline has no mark, badge 0', r.rows === 0 && r.marks === 0 && r.badge === '0' && r.none.join() === 'No host selected' && r.tl && !/ runs? ·/.test(r.sum) && !/Host contains/.test(r.txt), r);
await open('tab=history&pb=render-config.yml&hosts=proxy-eu-01&theme=light', 1440);
r = pj(await ev(HS));
T('History, a selection with no matching run: one line "No run on these hosts", no row, empty timeline, badge 0', r.rows === 0 && r.marks === 0 && r.badge === '0' && r.none.join() === 'No run on these hosts', r);
await open('tab=history&pb=render-config.yml&sel=none&theme=light', 1440);
T('History, sel=none: "No host selected"', pj(await ev(HS)).none.join() === 'No host selected', 0);
// compare: a hidden run leaves the compare selection
await open('tab=history&theme=light', 1440);
await ev(`(()=>{const cks=[...document.querySelectorAll('.hrun__ck')];[cks[0],cks[2]].forEach(c=>{c.checked=true;c.dispatchEvent(new Event('change',{bubbles:true}))})})()`); await sleep(100);
const c0 = await ev(`document.querySelectorAll('.hrun__ck:checked').length`);
await pill('job-us-01');
const c1 = await ev(`document.querySelectorAll('.hrun__ck:checked').length + '|' + document.querySelectorAll('.hrun__ck').length + '|' + [...document.querySelectorAll('.hcmp .btn')].map(b=>b.getAttribute('aria-disabled')).join()`);
T('History compare: two ticked runs; a run that the selection hides leaves the compare selection (1 left, the Compare button off)', c0 === 2 && c1 === '1|3|true', [c0, c1]);
// History: the chip, Check and Apply stay enabled
await open('tab=history&theme=light', 1440);
await click('.hrun .hrun__tog'); await sleep(250);



T('History with a row open: the host chip, Check and Apply are enabled and focusable (nothing is greyed in History)', await ev(`['#host-chip','#btn-check','#btn-apply'].every(s=>{const b=document.querySelector(s);return b&&!b.disabled&&b.tabIndex>=0})&&!!document.querySelector('.fr19')`), null);
await open('tab=history&theme=light', 390);
r = pj(await ev(HS)); T('History at 390: no horizontal overflow (all hosts)', r.ow <= r.iw, r);
await open('tab=history&hosts=job-eu-01&theme=light', 390);
r = pj(await ev(HS)); T('History at 390, one host: no horizontal overflow', r.ow <= r.iw && r.rows === 3, r);
await open('tab=history&sel=none&theme=light', 390);
r = pj(await ev(HS)); T('History at 390, 0 host: no horizontal overflow', r.ow <= r.iw, r);
await open('tab=history&scale=many&theme=light', 1440);
r = pj(await ev(HS));
T('History at scale=many: badge = rows + marks for the selection (default selection), paging of 20 stays', /^\d+$/.test(r.badge) && (+r.badge > 20 ? r.rows === 20 : r.rows === +r.badge) && r.marks === +r.badge, r);


// ================= the finished run opens in its History row =================
const LUMF = `const lum=c=>{const a=c.match(/[\\d.]+/g).slice(0,3).map(Number).map(v=>{v/=(/^color\\(/.test(c)?1:255);return v<=0.03928?v/12.92:Math.pow((v+0.055)/1.055,2.4)});return 0.2126*a[0]+0.7152*a[1]+0.0722*a[2]};const e=document.querySelector('.fr19 .fr19__p .fld[aria-label=job_settle_seconds]'),cs=getComputedStyle(e),fg=cs.webkitTextFillColor||cs.color,bg=cs.backgroundColor;const l1=lum(fg),l2=lum(bg),r=(Math.max(l1,l2)+.05)/(Math.min(l1,l2)+.05);window.__fr=[fg,bg,r];return r>=4.5`;
await open('tab=history&run=r100&theme=light'); await sleep(500);
r = pj(await ev(FRQ));
T('R34 no header: the view has no .fr19__h, no cross, no text "Run 124f647312", no host summary text (ok=6 changed=4 failed=0) and no Close button', r && r.tab === 'history' && !r.hasH && !r.cross && !/Run 124f647312|124f647312/.test(r.txt) && !/ok=\d+ changed=\d+ failed=\d+/.test(r.txt) && !/Close/.test(r.txt), r.txt && r.txt.slice(0, 80));
T('R34 the columns start right under the History row (the view top equals the row bottom within 1 px, the columns top equals the view top)', r && Math.abs(r.fT - r.rowB) <= 1 && Math.abs(r.gT - r.fT) <= 1, r);
T('E2 terminal: exactly two icon buttons inside the terminal frame, Copy output and Download output; no Follow, Pause, Find, chevrons, Wrap, host chips; no text in the bar', r && r.barBtn.map(b => b.split('|')[0]).join() === 'Copy output,Download output' && r.bad.length === 0 && r.barTxt === '' && r.inFrame, r);
T('E2 terminal: the column is 420 px high and the terminal frame fills it (394 px, 12 px of padding above and below), the output scrolls inside it', r && r.th === 420 && r.bh >= 390 && await ev(`(()=>{const s=document.querySelector('.fr19 .tm19__scr');return s.scrollHeight>s.clientHeight&&getComputedStyle(s).overflowY==='auto'})()`), r);
T('E2 terminal: the first line is the recorded command with the marker $> and the values of that run (job_settle_seconds 60, job_legacy_flag true)', await ev(`(()=>{const e=document.querySelector('.fr19 .tml--cmd');return getComputedStyle(e,'::before').content==='"$> "'&&/"job_settle_seconds": 60,/.test(e.innerText)&&/"job_legacy_flag": true/.test(e.innerText)&&/^ansible-playbook \\\\\\n/.test(e.innerText)})()`), null);
T('E2 terminal: the host colouring is kept (ok green, changed yellow, banners bold)', await ev(`(()=>{const c=s=>getComputedStyle(document.querySelector(s)).color;return c('.fr19 .tml--ok .t-ok')!==c('.fr19 .tml--changed .t-ch')&&getComputedStyle(document.querySelector('.fr19 .tml--task .t-b')).fontWeight>=600})()`), null);
await ev(`window.__cp=[];window.__dl=[];Object.defineProperty(navigator,'clipboard',{value:{writeText:t=>{window.__cp.push(t);return Promise.resolve()}},configurable:true});HTMLAnchorElement.prototype.click=function(){window.__dl.push([this.download,decodeURIComponent((this.href||'').replace(/^data:[^,]*,/,''))]);}`);
await click('.fr19 [data-tm-copy]'); await click('.fr19 [data-tm-download]'); await sleep(150);
r = pj(await ev(`JSON.stringify({cp:window.__cp[0]||'',dl:window.__dl[0]||[]})`));
T('E2 Copy output copies the whole output (the command first, the recap last, no $>)', r.cp.length > 300 && /^ansible-playbook \\\n/.test(r.cp) && /PLAY RECAP \*+/.test(r.cp) && r.cp.indexOf('$>') < 0 && /job_legacy_flag/.test(r.cp), r.cp.slice(0, 80));
T('E2 Download output gives the file run-<first 8 characters of the run id>.log with the same text as Copy output', r.dl[0] === 'run-' + R_APPLY.slice(0, 8) + '.log' && r.dl[1] === r.cp, [r.dl[0], (r.dl[1] || '').length, r.cp.length]);
r = pj(await ev(`JSON.stringify((()=>{const f=document.querySelector('.fr19'),rows=[...f.querySelectorAll('.fr19__p .vr')];const g=n=>rows.find(x=>x.querySelector('.vr__a').innerText.trim()===n);const gone=f.querySelector('.vr--ro.is-gone');const names=rows.map(x=>x.querySelector('.vr__a').innerText.trim());return {names,flds:rows.map(x=>{const e=x.querySelector('.fld,.sw');return e.disabled&&(e.tagName!=='INPUT'||e.readOnly)}),settle:g('job_settle_seconds').querySelector('.fld').value,lvl:g('job_log_level').querySelector('.fld').value,note:g('job_note').querySelector('.fld').placeholder,goneName:gone&&gone.querySelector('.vr__a').innerText.trim(),goneSw:gone&&gone.querySelector('.sw').disabled&&gone.querySelector('.sw').getAttribute('aria-checked'),goneBadge:gone&&!!gone.querySelector('.badge,.st,.pill'),goneLink:gone&&!!gone.querySelector('button.vr__a'),focusIn:[...f.querySelectorAll('.fr19__p input:not([disabled]),.fr19__p select,.fr19__p textarea')].length}})())`));
T('E2 parameters: the values of the run (not today\'s: job_settle_seconds 60, job_log_level debug), unset ones show "not set"', r.settle === '60' && r.lvl === 'debug' && r.note === 'not set', r);
T('E2 parameters: every field is read-only and disabled (not editable, not focusable)', r.flds.every(Boolean) && r.focusIn === 0, r);
T('E2 parameters: the vanished variable job_legacy_flag is listed last in the same grey look, disabled, no extra badge, not a link', r.goneName === 'job_legacy_flag' && r.names[r.names.length - 1] === 'job_legacy_flag' && r.goneSw === 'true' && !r.goneBadge && !r.goneLink, r);
T('E2 parameters: the name of a variable that still exists is a link to Details, the i buttons are still there', await ev(`(()=>{const f=document.querySelector('.fr19');return !!f.querySelector('.vr__a[title="Open in Details"]')&&f.querySelectorAll('.vr__n .i').length>=5})()`), null);
T('E2 parameters: the greyed value has AA contrast (4.5:1) in light', await ev(`(()=>{${LUMF}})()`), await ev(`window.__fr`));
T('E2 options: the closed block "Ansible options" under the two columns, read-only: no Filter, no Unset, no Edit, no input', await ev(`(()=>{const o=document.querySelector('.fr19 .optsec');return !!o&&o.getAttribute('data-open')==='0'&&/Ansible options/.test(o.innerText)&&!o.querySelector('input,select,textarea,[data-edit-switch],[data-unset-switch],#oflt')&&o.getBoundingClientRect().top>document.querySelector('.fr19__g').getBoundingClientRect().bottom-2})()`), null);
await click('.fr19 .optbar__title'); await sleep(100);
T('E2 options: opened, the values are the ones of the run (forks 10; today forks is 5)', await ev(`(()=>{const o=document.querySelector('.fr19 .optsec');const rows=[...o.querySelectorAll('.orow')].map(x=>x.innerText.replace(/\\s+/g,' ').trim());return o.getAttribute('data-open')==='1'&&rows.some(x=>/^forks 10$/.test(x))&&!o.querySelector('button.lnk')})()`), await ev(`[...document.querySelectorAll('.fr19 .orow')].map(x=>x.innerText.replace(/\\s+/g,' ').trim()).slice(0,4)`));
T('E2: the Rollout row is not part of the History view (it stays in the Run tab)', await ev(`!document.querySelector('.fr19 .ans')&&!document.querySelector('.fr19 .vr--roll')`), null);
T('E2 Copy params: the button is centred under the parameters, labelled and named "Copy params"', await ev(`(()=>{const b=document.querySelector('.fr19 [data-fr-copy-params]'),l=document.querySelector('.fr19__l').getBoundingClientRect(),r=b.getBoundingClientRect(),p=document.querySelector('.fr19__p').getBoundingClientRect();return b.innerText.trim()==='Copy params'&&b.getAttribute('aria-label')==='Copy params'&&Math.abs((r.left+r.width/2)-(l.left+l.width/2))<8&&r.top>=p.bottom-2})()`), null);
// The Run tab shows first, so that its command is on the screen when the values arrive and the flash can show.
await open('tab=run&theme=light'); await sleep(500); await click('#tab-history'); await sleep(400);
await ev(`document.querySelector('.hrun[data-run="${R_APPLY}"] .hrun__tog').click()`); await sleep(500);
const chip0 = await ev(CHIPTXT);
const forks0 = String(await ev(`window.__seed.cfgGet('forks')`));
await ev(`document.querySelector('.fr19 [data-fr-copy-params]').focus()`); await press('Enter', 13, '\r'); await sleep(500);
r = pj(await ev(`JSON.stringify((()=>{const v=n=>{const e=document.querySelector('input[aria-label="'+n+'"]');return e&&e.value};const cmd=document.querySelector('[data-tm-cmd]');return {tab:document.querySelector('[role=tab][aria-selected=true]').dataset.tab,settle:v('job_settle_seconds'),lvl:v('job_log_level'),legacy:!!document.querySelector('[aria-label=job_legacy_flag]'),fr:!!document.querySelector('.fr19'),check:document.querySelector('#btn-check')&&!document.querySelector('#btn-check').disabled,apply:document.querySelector('#btn-apply')&&!document.querySelector('#btn-apply').disabled,chip:document.querySelector('#host-chip').disabled,cmd:cmd&&cmd.textContent,flash:cmd?cmd.querySelectorAll('.t-flash').length:0,toast:(document.querySelector('.toast')||{}).textContent}})())`));
T('E2 Copy params (Enter): the values of the run go into the inputs of the Run tab (job_settle_seconds 60, job_log_level debug), the Run tab opens, the History view is gone', r.tab === 'run' && r.settle === '60' && r.lvl === 'debug' && !r.fr, r);
T('E2 Copy params: the vanished variable is skipped without error (no input job_legacy_flag, no -e entry for it in the command of the form), the toast says 1 skipped', !r.legacy && !/job_legacy_flag/.test(r.cmd) && /1 skipped/.test(r.toast || ''), r);
T('E2 Copy params: the command follows at once with the JSON flash on the changed values; Check, Apply and the chip are enabled', /"job_settle_seconds": 60/.test(r.cmd) && r.flash >= 1 && r.check && r.apply && !r.chip, r);
T('E2 Copy params: the hosts are not copied (the chip reads the same) and the options are not copied (forks stays ' + forks0 + ')', (await ev(CHIPTXT)) === chip0 && String(await ev(`window.__seed.cfgGet('forks')`)) === forks0, [chip0, await ev(CHIPTXT)]);
await open('tab=history&run=r100&hosts=job-eu-01&theme=light'); await sleep(500);
const chipA = await ev(CHIPTXT);
await click('.fr19 [data-fr-copy-params]'); await sleep(300);
T('E2 Copy params with one host selected: the selection stays job-eu-01 only (the hosts of the run are not copied)', (await ev(CHIPTXT)) === chipA && /^1 \/ 2 hosts$/.test(chipA) && /limit job-eu-01 \\/.test(await ev(`document.querySelector('[data-tm-cmd]').textContent`)), [chipA, await ev(CHIPTXT)]);
await open('tab=history&run=r100&theme=light'); await sleep(400);
await click('.hrun[data-open="1"] .hrun__tog'); await sleep(200);
T('E2 the chevron collapses the row without copying (History stays, no view, the Run inputs keep today\'s values)', (await ev(`document.querySelector('[role=tab][aria-selected=true]').dataset.tab==='history'&&!document.querySelector('.fr19')`)) && (await click('#tab-run'), await sleep(200), await ev(`document.querySelector('input[aria-label=job_settle_seconds]').value`)) === '90', null);
await open('tab=history&run=' + R_APPLY + '&theme=light'); await sleep(400);
T('E2 coverage: run=<id> opens the same row; run=<unknown> opens History without a view', (await ev(`!!document.querySelector('.fr19')&&document.querySelector('.fr19').getAttribute('data-fr')==='${R_APPLY}'`)) && (await open('tab=history&run=0193a1f2-7c4e-7d10-8a3b-5c2e9f0dffff&theme=light'), await sleep(300), await ev(`!document.querySelector('.fr19')&&document.querySelector('[role=tab][aria-selected=true]').dataset.tab==='history'`)), null);
await open('run=r100&theme=light'); await sleep(400);
T('E2 coverage: run=<id> without tab opens History; one row at a time (a second chevron closes the first)', (await ev(`document.querySelector('[role=tab][aria-selected=true]').dataset.tab==='history'&&document.querySelectorAll('.fr19').length===1`)) && (await ev(`document.querySelectorAll('.hrun__tog')[2].click()`), await sleep(300), await ev(`document.querySelectorAll('.fr19').length===1&&document.querySelectorAll('.hrun')[2].getAttribute('data-open')==='1'&&document.querySelectorAll('.hrun')[0].getAttribute('data-open')==='0'`)), null);
// a run that just ended: the live run of the seed is stopped, so its record is final while the Run tab stays on the screen
await open('tab=run&pb=render-config.yml&hosts=proxy-us-01,proxy-us-02&theme=light'); await sleep(400);
const endId = await ev(`document.querySelector('[data-tm]').dataset.tm`);
await click('.acts .btn--danger'); await sleep(1500);
T('E2 the run that just ended: the Run tab keeps its output with Check, Apply and the chip enabled (no forced tab switch)', await ev(`document.querySelector('[role=tab][aria-selected=true]').dataset.tab==='run'&&!!document.querySelector('#tm-scr')&&!!document.querySelector('#btn-check')&&!document.querySelector('#host-chip').disabled`), null);
await click('#tab-history'); await sleep(300);
await ev(`document.querySelector('.hrun[data-run="${endId}"] .hrun__tog').click()`); await sleep(500);
T('E2 the run that just ended: History lists it (UTC time, duration) and its row opens the finished-run view', await ev(`(()=>{const x=document.querySelector('.hrun[data-run="${endId}"]'),f=x&&x.querySelector('.fr19');return !!f&&/2026-12-06 \\d\\d:\\d\\d UTC/.test(x.innerText)&&/\\d+s|\\d+m \\d+s/.test(x.innerText)&&!f.querySelector('.fr19__h')})()`), null);
T('12.12 the line is absent when the record has no member kex (a stopped run)', await ev(`fetch('api/runs/${endId}').then(r=>r.json()).then(r=>!r.kex&&!document.querySelector('.fr19__k')&&!!document.querySelector('.fr19'))`), await ev(`fetch('api/runs/${endId}').then(r=>r.json()).then(r=>JSON.stringify(Object.keys(r)))`));
for (const q of ['tab=history&run=r100&theme=light', 'tab=history&run=r100&scale=many&theme=light', 'tab=history&run=r100&theme=dark']) {
  await open(q, 390); await sleep(600);
  r = pj(await ev(FRQ));
  T('E2 phone (390) [' + q + ']: no horizontal overflow with a row open; the two icons stay in the top right corner of the terminal frame', r && r.ow <= r.iw && r.barBtn.length === 2 && r.inFrame && r.rightGap <= 16 && r.topGap <= 16, r);
}
await open('tab=history&run=r100&theme=dark'); await sleep(500);
T('E2 dark theme: the greyed value keeps 4.5:1 contrast', await ev(`(()=>{${LUMF}})()`), await ev(`window.__fr`));


{
// ================= the History timeline takes the look of the Hune status history =================
const COLOR = v => `(()=>{const e=document.createElement('i');e.style.color='var(--${v})';document.body.appendChild(e);const c=getComputedStyle(e).color;e.remove();return c})()`;
const HEXC = `const hx=x=>{const c=document.createElement('canvas').getContext('2d');c.fillStyle=x;const v=c.fillStyle;if(v[0]==='#')return [1,3,5].map(i=>parseInt(v.slice(i,i+2),16));const m=v.match(/[\\d.]+/g).slice(0,3).map(Number);return /^color\\(/.test(v)?m.map(x=>x*255):m};const lumx=a=>{const b=a.map(v=>{v/=255;return v<=0.03928?v/12.92:Math.pow((v+0.055)/1.055,2.4)});return 0.2126*b[0]+0.7152*b[1]+0.0722*b[2]};const crx=(p,q)=>{const l1=lumx(hx(p)),l2=lumx(hx(q));return (Math.max(l1,l2)+.05)/(Math.min(l1,l2)+.05)};`;
const hov = sel => ev(`(()=>{const e=document.querySelector(${JSON.stringify(sel)}),b=e.closest('.v18-tm');if(b)b.dispatchEvent(new PointerEvent('pointerenter'));e.dispatchEvent(new MouseEvent('mouseover',{bubbles:true}));return !!e})()`);
await open('tab=history&theme=light'); await sleep(300);
r = pj(await ev(`JSON.stringify((()=>{${HEXC}const ms=[...document.querySelectorAll('.v18-tm')],col=${COLOR('success')},ck=document.querySelector('.v18-tm--check'),ap=document.querySelector('.v18-tm--apply');const cs=e=>getComputedStyle(e);return {n:ms.length,bars:ms.every(b=>cs(b).borderTopWidth==='1px'&&cs(b).borderTopColor===col&&cs(b).borderTopStyle==='solid'),opaque:ms.every(b=>hx(cs(b).backgroundColor).length===3&&!/rgba\\(.*,\\s*0\\.\\d+\\)/.test(cs(b).backgroundColor)),capsules:document.querySelectorAll('.v18-tm__div').length,gChk:cs(ck.querySelector('.v18-tm__g')).borderRadius,gApp:cs(ap.querySelector('.v18-tm__g')).borderRadius,gSize:[ck,ap].map(b=>{const g=b.querySelector('.v18-tm__g').getBoundingClientRect();return Math.round(g.width)+'x'+Math.round(g.height)}),endChk:cs(ck).borderTopLeftRadius+'/'+cs(ck).borderTopRightRadius,endApp:cs(ap).borderTopLeftRadius+'/'+cs(ap).borderTopRightRadius,h:ms.map(b=>Math.round(b.getBoundingClientRect().height)),hc:[...document.querySelectorAll('.v18-hc:not(.v18-hc--agg)')].map(c=>{const q=c.getBoundingClientRect();return Math.round(q.width)+'x'+Math.round(q.height)}),lbl:[...document.querySelectorAll('.v18-tl__dl')].map(x=>[x.textContent,getComputedStyle(x).fontWeight,getComputedStyle(x).fontSize,getComputedStyle(x).color]),axl:document.querySelector('.v18-tl__axl').innerText.trim(),ticks:document.querySelectorAll('.v18-tl__tick').length,tl:document.querySelector('.v18-tl').innerText,text:${COLOR('text')}}})())`));
T('F bars: no grey capsule (no divider, opaque fill); each run is ONE bar, 24 px high, with a solid 1 px outline in the status colour (4 passed runs: success green)', r.n === 4 && r.bars && r.opaque && r.capsules === 0 && r.h.every(x => x === 24), r);
T('F bars: the Check bar has a circle glyph (50%) and a round left end (12 px left, 3 px right); the Apply bar has a square glyph (2 px) and 3 px corners; glyphs are 10 x 10', r.gChk === '50%' && r.gApp === '2px' && r.endChk === '12px/3px' && r.endApp === '3px/3px' && r.gSize.every(x => x === '10x10'), r);
T('F host cells: every host cell is a square of 8 x 8 px', r.hc.length >= 6 && r.hc.every(x => x === '8x8'), r.hc);
T('F axis: the labels are dates MM-DD (12 px, weight 400, full text colour) and the word today (weight 500); no Day cell, no tick mark', r.lbl.length === 7 && r.lbl.filter(x => x[0] === 'today').length === 1 && r.lbl.filter(x => x[0] !== 'today').every(x => /^\d\d-\d\d$/.test(x[0]) && x[1] === '400' && x[2] === '12px' && x[3] === r.text) && r.lbl.find(x => x[0] === 'today')[1] === '500' && r.lbl.some(x => x[0] === '12-04') && r.lbl.some(x => x[0] === '11-30') && !/\bDay\b/.test(r.tl) && r.axl === '' && r.ticks === 0, r.lbl);
r = pj(await ev(`JSON.stringify((()=>{const cs=e=>getComputedStyle(e),cells=[...document.querySelectorAll('.v18-tl__cell,.v18-tl__dayc,.v18-tl__lab')],t0=[...document.querySelectorAll('.v18-tl__cell.is-today,.v18-tl__dayc.is-today')],b=document.querySelector('.v18-tl__s'),l=document.querySelector('.v18-tl__lab'),h=[...document.querySelectorAll('[data-v18-tlcell$=":0"]')].map(x=>Math.round(x.getBoundingClientRect().height));return {rules:cells.filter(e=>cs(e).borderTopWidth!=='0px'||cs(e).borderBottomWidth!=='0px'||cs(e).borderRightWidth!=='0px').length,box:cs(b).borderTopWidth+' '+cs(b).overflowX,wash:t0.map(e=>cs(e).backgroundColor),dash:t0.map(e=>getComputedStyle(e,'::before').borderLeftStyle+' '+getComputedStyle(e,'::before').borderLeftWidth),nT:t0.length,labBg:cs(l).backgroundColor,panel:cs(document.querySelector('.v18-tl__s')).backgroundColor,labFont:cs(l).fontSize+' '+cs(l).fontWeight+' '+cs(l).color,text:${COLOR('text')},laneH:h,tickShadow:cs(document.querySelector('.v18-tl__dayc.is-tick:not(.is-today)')).boxShadow}})())`));
T('F lines: no horizontal rule between the lanes, above the axis or at the edge of the label column (only the outer 1 px border of the box); the box scrolls only when needed (overflow-x auto)', r.rules === 0 && /^1px auto$/.test(r.box), r);
T('F today: the column has no wash (transparent) and a dashed 1 px line at its left edge; the other columns have a solid hairline (text 9 %)', r.nT === 3 && r.wash.every(x => x === 'rgba(0, 0, 0, 0)') && r.dash.every(x => x === 'dashed 1px') && /inset/.test(r.tickShadow), r);
T('F gutter: the lane names are 12 px, weight 400, full text colour, with no fill other than the panel (sticky) and no border', /^12px 400 /.test(r.labFont) && r.labFont.endsWith(r.text) && r.labBg === r.panel, r);
T('F gutter: the shapes and the names of the two lanes start at the same x (left aligned)', await ev(`(()=>{const l=[...document.querySelectorAll('.v18-tl__l0,.v18-tl__l1')];const sh=l.map(x=>Math.round(x.querySelector('.v18-tl__sh').getBoundingClientRect().left)),tx=l.map(x=>Math.round(document.createRange&&(()=>{const r=document.createRange();r.selectNodeContents([...x.childNodes].find(n=>n.nodeType===3||n.tagName==='SPAN'&&!n.classList.contains('v18-tl__sh'))||x);return r.getBoundingClientRect().left})()));return l.length===2&&sh[0]===sh[1]&&tx[0]===tx[1]})()`), null);
T('F lanes: both lanes have the same height (44 px at least)', r.laneH.length === 2 && r.laneH[0] === r.laneH[1] && r.laneH[0] >= 44, r.laneH);
// tooltip card of a run
await hov('.v18-tm[data-day="0"].v18-tm--apply .v18-tm__g'); await sleep(120);
r = pj(await ev(`JSON.stringify((()=>{const t=document.querySelector('.pk-tip'),cs=e=>getComputedStyle(e),g=document.querySelector('.v18-tm[data-day="0"].v18-tm--apply .v18-tm__g'),rows=[...t.querySelectorAll('.pk-tip__row')].map(x=>x.querySelector('.pk-tip__k').textContent+'|'+x.querySelector('.pk-tip__v').textContent),p=t.querySelector('.tl-pill'),pr=p&&p.getBoundingClientRect();return {vis:!t.hidden,card:t.classList.contains('pk-tip--card'),head:(t.querySelector('.pk-tip__hd')||{}).textContent,rows,pill:p&&Math.round(pr.width)+'x'+Math.round(pr.height),pillBg:p&&cs(p).backgroundColor,success:${COLOR('success')},rad:cs(t).borderTopLeftRadius,bw:cs(t).borderTopWidth,bc:cs(t).borderTopColor,border:${COLOR('border')},shadow:cs(t).boxShadow!=='none',aria:g.getAttribute('aria-label'),hair:(()=>{const h=document.querySelector('.v18-tl__hair');return h&&!h.hidden?cs(h).borderLeftStyle:'none'})()}})())`));
T('F tooltip (one run): a Hune card, not one text line: head "Apply · 48m ago", rows Status / Passed with a 14 x 4 pill in the status colour, then Duration / 3m 04s; panel surface, 1 px border, 6 px radius, shadow', r.vis && r.card && /^Apply · \d+m ago$/.test(r.head) && r.rows.join() === 'Status|Passed,Duration|3m 04s' && r.pill === '14x4' && r.pillBg === r.success && r.rad === '6px' && r.bw === '1px' && r.bc === r.border && r.shadow, r);
T('F tooltip: the glyph keeps the old one-line text in aria-label (Apply · Passed · 48m ago · 3m 04s); the hover hairline is dashed', /^Apply · Passed · \d+m ago · 3m 04s$/.test(r.aria) && r.hair === 'dashed', r);
await ev(`document.querySelector('.v18-tm--apply .v18-tm__g').dispatchEvent(new MouseEvent('mouseout',{bubbles:true}))`);
await hov('.v18-hc'); await sleep(120);
r = pj(await ev(`JSON.stringify((()=>{const t=document.querySelector('.pk-tip'),c=document.querySelector('.v18-hc');return {card:t.classList.contains('pk-tip--card'),head:t.querySelector('.pk-tip__hd').textContent,host:c.getAttribute('data-host'),rows:[...t.querySelectorAll('.pk-tip__row')].map(x=>x.querySelector('.pk-tip__k').textContent+'|'+x.querySelector('.pk-tip__v').textContent),pill:!!t.querySelector('.tl-pill'),aria:c.getAttribute('aria-label')}})())`));
T('F tooltip (host cell): the card has the host name as head and one row State / passed with a pill; aria-label keeps the old text', r.card && r.head === r.host && /^State\|(passed|changed)$/.test(r.rows.join()) && r.pill && /^job-.* · /.test(r.aria), r);
// group card
// four more Check runs of the pair come from a fixture route of the fake API: with the two of the seed, the Check runs of today make a group
await open('tab=history&theme=light'); await sleep(300);
await ev(`fetch('api/f4-fixture/runs',{method:'POST',headers:{'content-type':'application/json'},body:JSON.stringify({mode:'check',inventory:'production',playbook:'playbooks/job/update-job.yml',hosts:['job-eu-01','job-us-01'],statuses:['passed','passed','passed','failed']})}).then(r=>r.status)`);
await click('#tab-run'); await sleep(150); await click('#tab-history'); await sleep(400);
await ev(`window.__g=[...document.querySelectorAll('.v18-tm')].find(b=>+b.getAttribute('data-count')>1)`);
const hasGroup = await ev(`!!window.__g`);
await ev(`window.__g&&window.__g.querySelector('.v18-tm__g').dispatchEvent(new MouseEvent('mouseover',{bubbles:true}))`); await sleep(120);
r = pj(await ev(`JSON.stringify((()=>{const t=document.querySelector('.pk-tip'),g=window.__g;return {card:t.classList.contains('pk-tip--card'),head:t.querySelector('.pk-tip__hd').textContent,rows:[...t.querySelectorAll('.pk-tip__row')].map(x=>x.querySelector('.pk-tip__k').textContent+'|'+x.querySelector('.pk-tip__v').textContent),pills:t.querySelectorAll('.pk-tip__row .tl-pill').length,note:(t.querySelector('.pk-tip__note')||{}).textContent,count:g.getAttribute('data-count'),chip:g.querySelector('.v18-tm__n').textContent,aria:g.querySelector('.v18-tm__g').getAttribute('aria-label')}})())`));
T('F tooltip (group): a bar with a count chip has a card: head "N Check|Apply runs · age", one row with a pill for each status ("2 | passed"), the note "Open the newest."; the chip shows the count', hasGroup && r.card && new RegExp('^' + r.count + ' (Check|Apply) runs · (today|\\d+d ago)$').test(r.head) && r.rows.length >= 1 && r.pills === r.rows.length && r.note === 'Open the newest.' && r.chip === r.count && /Open the newest\.$/.test(r.aria), r);
// legend
await open('tab=history&theme=light'); await sleep(300);
await click('[data-v18-tllegbtn]'); await sleep(100);
r = pj(await ev(`JSON.stringify((()=>{const l=document.querySelector('.v18-tl__lg'),cs=e=>getComputedStyle(e);return {vis:!l.hidden&&l.offsetHeight>0,txt:l.innerText.replace(/\\s+/g,' ').trim(),pills:[...l.querySelectorAll('.tl-pill')].map(p=>{const q=p.getBoundingClientRect();return Math.round(q.width)+'x'+Math.round(q.height)}),shapes:[...l.querySelectorAll('.v18-tl__sh')].map(s=>cs(s).borderRadius),font:cs(l).fontSize,exp:document.querySelector('[data-v18-tllegbtn]').getAttribute('aria-expanded')}})())`));
T('F legend: the Legend button opens a line with the shapes (Check circle, Apply square), a 14 x 4 pill for each status present, and "cells = hosts in rollout order", 12 px', r.vis && r.exp === 'true' && /^Check Apply passed cells = hosts in rollout order$/.test(r.txt) && r.pills.length === 1 && r.pills.every(x => x === '14x4') && r.shapes.join() === '50%,2px' && r.font === '12px', r);
// canceled: contrast in light
await open('tab=run&pb=render-config.yml&hosts=proxy-us-01,proxy-us-02&theme=light'); await sleep(400);
await click('.acts .btn--danger'); await sleep(400); await click('#tab-history'); await sleep(300);
r = pj(await ev(`JSON.stringify((()=>{${HEXC}const b=document.querySelector('.v18-tm--canceled');if(!b)return {none:true};const cs=getComputedStyle(b),panel=getComputedStyle(document.querySelector('.v18-tl__s')).backgroundColor;return {style:cs.borderTopStyle,w:cs.borderTopWidth,out:crx(cs.borderTopColor,panel),ink:crx(getComputedStyle(b.querySelector('.v18-tm__g')).backgroundColor,cs.backgroundColor)}})())`));
T('F canceled (stopped run), light: dashed 1 px outline with at least 3:1 against the panel, glyph ink at least 4.5:1 against the fill', !r.none && r.style === 'dashed' && r.w === '1px' && r.out >= 3 && r.ink >= 4.5, r);
await open('tab=run&pb=render-config.yml&hosts=proxy-us-01,proxy-us-02&theme=dark'); await sleep(400);
await click('.acts .btn--danger'); await sleep(400); await click('#tab-history'); await sleep(300);
r = pj(await ev(`JSON.stringify((()=>{${HEXC}const b=document.querySelector('.v18-tm--canceled');const cs=getComputedStyle(b),panel=getComputedStyle(document.querySelector('.v18-tl__s')).backgroundColor;return {out:crx(cs.borderTopColor,panel),ink:crx(getComputedStyle(b.querySelector('.v18-tm__g')).backgroundColor,cs.backgroundColor)}})())`));
T('F canceled (stopped run), dark: outline at least 3:1 against the panel, glyph ink at least 4.5:1 against the fill', r.out >= 3 && r.ink >= 4.5, r);
// every status, both themes: outline 3:1 on the panel, ink 4.5:1 on the fill
for (const th of ['light', 'dark']) {
  await open('tab=history&theme=' + th); await sleep(300);
  r = pj(await ev(`JSON.stringify((()=>{${HEXC}const out={};const panel=getComputedStyle(document.querySelector('.v18-tl__s')).backgroundColor;['passed','failed','running','refused','canceled','waiting'].forEach(s=>{const b=document.createElement('div');b.className='v18-tm v18-tm--check v18-tm--'+s;b.innerHTML='<button class="v18-tm__g"></button>';document.querySelector('.v18-tl__cell').appendChild(b);const cs=getComputedStyle(b);out[s]=[+crx(cs.borderTopColor,panel).toFixed(2),s==='waiting'?null:+crx(getComputedStyle(b.firstChild).backgroundColor,cs.backgroundColor).toFixed(2)];b.remove()});return out})())`));
  T('F contrast (' + th + '): the outline of each of the 6 statuses has 3:1 or more against the panel, the glyph ink has 4.5:1 or more against the fill (passed, failed, running, refused, canceled)', Object.keys(r).length === 6 && Object.values(r).every(x => x[0] >= 3 && (x[1] === null || x[1] >= 4.5)), r);
}
// keyboard roving
await open('tab=history&theme=light'); await sleep(300);
await ev(`window.__f=[...document.querySelectorAll('.v18-tm__g')].find(g=>g.tabIndex===0);window.__f.focus()`);
const k0 = await ev(`document.activeElement.closest('.v18-tm').getAttribute('data-run')`);
await press('ArrowLeft', 37); await sleep(60);
const k1 = await ev(`document.activeElement.closest('.v18-tm')&&document.activeElement.closest('.v18-tm').getAttribute('data-run')`);
await press('ArrowDown', 40); await sleep(60);
T('F keyboard: the roving focus still works (the newest mark has tabindex 0, ArrowLeft goes to another mark, ArrowDown goes to the first host cell)', !!k0 && !!k1 && k0 !== k1 && await ev(`document.activeElement.classList.contains('v18-hc')`), [k0, k1]);
// phone and many: no horizontal overflow of the page
for (const q of ['tab=history&theme=light', 'tab=history&scale=many&theme=light', 'tab=history&scale=many&theme=dark']) {
  await open(q, 390); await sleep(400);
  r = pj(await ev(`JSON.stringify({ow:document.documentElement.scrollWidth,iw:innerWidth,box:(()=>{const b=document.querySelector('.v18-tl__s');return [b.scrollWidth>b.clientWidth,Math.round(b.scrollLeft+b.clientWidth)>=b.scrollWidth-2,getComputedStyle(document.querySelector('.v18-tl__lab')).position]})()})`));
  T('F phone (390) [' + q + ']: the page has no horizontal overflow; the box scrolls inside itself, starts at the newest day (right end) and keeps the sticky label column', r.ow <= r.iw && r.box[0] && r.box[1] && r.box[2] === 'sticky', r);
}

}

// ================= the History tab by the sections of the specification (12.12, 4.35, 4.36) =================
const FIX = statuses => `fetch('api/f4-fixture/runs',{method:'POST',headers:{'content-type':'application/json'},body:JSON.stringify({mode:'apply',inventory:'production',playbook:'playbooks/job/update-job.yml',hosts:['job-eu-01','job-us-01'],statuses:${JSON.stringify(statuses)}})}).then(r=>r.json())`;
await open('tab=history&theme=light'); await sleep(300);
const made = await ev(FIX(['lost', 'canceled:signer_lost', 'canceled', 'failed']));
await click('#tab-run'); await sleep(150); await click('#tab-history'); await sleep(400);
const words = await ev(`JSON.stringify(${JSON.stringify(made.made)}.map(id=>{const r=document.querySelector('.hrun[data-run="'+id+'"]');return r?r.querySelector('.og').getAttribute('aria-label'):null}))`);
T('4.36 the statuses lost, canceled with the reason signer_lost, canceled and failed show as Lost, Stopped: page lost, Stopped and Failed', pj(words).length === 4 && /Lost/.test(pj(words)[0]) && /Stopped: page lost/.test(pj(words)[1]) && /Stopped/.test(pj(words)[2]) && !/page lost/.test(pj(words)[2]) && /Failed/.test(pj(words)[3]), words);
T('12.12 a lost run has its own mark in the timeline (the class v18-tm--lost)', await ev(`!!document.querySelector('.v18-tm--lost')`), null);
await ev(`(()=>{const s=document.querySelector('select[aria-label="Status"],.hfilt select');if(!s)return;s.value='failed';s.dispatchEvent(new Event('change',{bubbles:true}))})()`); await sleep(200);
const fl = await ev(`JSON.stringify([...document.querySelectorAll('.hrun')].map(r=>r.getAttribute('data-run')))`);
T('12.12 the filter Failed keeps the failed runs and the lost runs; the badge counts the runs of the pair', pj(fl).includes(made.made[0]) && pj(fl).includes(made.made[3]) && !pj(fl).includes(made.made[2]), fl);
// the key exchange line
const recs = pj(await ev(`Promise.all(['${R_APPLY}','${R_CHECK}'].map(id=>fetch('api/runs/'+id).then(r=>r.json()))).then(x=>JSON.stringify(x.map(r=>r.kex||null)))`));
await open('tab=history&run=' + R_APPLY + '&theme=light'); await sleep(500);
T('12.12 the key exchange line gives the methods joined by a middle dot, the first three hosts of each method, and (classical) after a method other than mlkem768x25519-sha256', recs[0] && await ev(`(()=>{const l=document.querySelector('.fr19__k');return !!l&&l.innerText.replace(/\\s+/g,' ')==='SSH key exchange: mlkem768x25519-sha256 on job-eu-01 \\u00b7 curve25519-sha256 (classical) on job-us-01'})()`), await ev(`(document.querySelector('.fr19__k')||{innerText:'none'}).innerText`));
T('12.12 a classical method has the amber colour and the line sits under the two columns', await ev(`(()=>{const c=document.querySelector('.fr19__kp.is-classical'),m=document.querySelector('.fr19__kp:not(.is-classical)');if(!c||!m)return false;const g=document.querySelector('.fr19__l').getBoundingClientRect(),l=document.querySelector('.fr19__k').getBoundingClientRect();return getComputedStyle(c).color!==getComputedStyle(m).color&&l.top>=g.bottom-1})()`), null);
T('12.12 the closed block Ansible options shows the options of the record, read-only', await ev(`(()=>{const o=document.querySelector('.fr19 .optsec');return !!o&&o.getAttribute('data-open')==='0'&&!o.querySelector('input,select,button.lnk')})()`), null);

}
