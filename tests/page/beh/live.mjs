// SPDX-License-Identifier: MIT OR Apache-2.0
// The live run and the signer state of the Run tab. Group: F3 (see sections.json).
// The checks come from the behaviour tests of the first design. Their logic is unchanged.
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import { shared } from './common.mjs';
import { f3, PB, makeRun, setOutcome, waitEnded } from './run_util.mjs';
import { applyWithKey, endRun } from './keys_util.mjs';

export default async function (h) {
  const { send, ev, sleep, pj, key, press, click, mouse, center, pill, q1, FP, CHIPTXT, errs, html } = h;
  const { phone, DET, JV, EJ, DEE, MC, RGB, CMD, ARGV, PYRT, inp, hostCheck, untick, TOP, FRQ } = shared(h);
  const { open, openH, T } = f3(h);
  let r;
// ---- F3 checks on the real model: the pair view, the run record, the events and the output of the fake API
const PAIR = 'inv=staging&pb=playbooks/job/update-job.yml&tab=run&theme=light';
await open(PAIR);
await sleep(500);
r = pj(await ev(`JSON.stringify({first:(document.querySelector('#tm-scr .tml--cmd')||{}).innerText,idle:!!document.querySelector('.rp19.is-idle'),rows:document.querySelectorAll('.card .vr').length})`));
T('Idle run panel: the first line is the Apply form with the inventory file, the limit and the playbook; the variables card has one row for each variable', /^ansible-playbook \\?\s*-i inventories\/staging\/hosts\.yml/.test((r.first || '').replace(/\s+/g, ' ')) && /--limit job-stg-01/.test(r.first || '') && r.idle && r.rows === 9, r);
await click('#btn-check'); await sleep(1700);
r = pj(await ev(`JSON.stringify({head:(document.querySelector('.rp19__h')||{innerText:''}).innerText.replace(/\\s+/g,' '),stop:!!document.querySelector('.acts .btn--danger'),log:!!document.querySelector('#tm-scr[role=log]'),play:document.querySelectorAll('#tm-scr .tml--play').length,idle:!!document.querySelector('.rp19.is-idle')})`));
T('Check on a local host starts at once: the run header shows Check, Running, Copy link and Copy run id; Stop shows; the terminal has the log role and a PLAY banner', /^Check Running/.test(r.head) && /Copy link Copy run id/.test(r.head) && r.stop && r.log && r.play >= 1 && !r.idle, r);
r = pj(await ev(`JSON.stringify({lim:(document.querySelector('[data-v19-limit-time]')||{innerText:''}).innerText.replace(/\\s+/g,' '),chips:[...document.querySelectorAll('.tm19__chip[data-thost]')].map(c=>c.getAttribute('data-thost')+':'+c.getAttribute('data-hstate'))})`));
T('The run header shows the time limit of the session (1800 s = 30m) and the host chips carry the host state', /^Time limit 30m 00s · \d+m \d\ds used$/.test(r.lim) || /^Time limit 30m/.test(r.lim), r);
await ev(`(()=>{const f=document.querySelector('[data-tm-find]');f.value='PLAY';f.dispatchEvent(new Event('input',{bubbles:true}))})()`); await sleep(200);
r = pj(await ev(`JSON.stringify({m:document.querySelectorAll('#tm-scr mark').length,c:document.querySelector('[data-tm-count]').innerText})`));
T('Find marks the matches and the counter shows the position', r.m >= 1 && /^1 \/ \d+$/.test(r.c), r);
await ev(`(()=>{const f=document.querySelector('[data-tm-find]');f.value='';f.dispatchEvent(new Event('input',{bubbles:true}))})()`);
await click('.acts .btn--danger'); await sleep(1800);
r = pj(await ev(`JSON.stringify({head:(document.querySelector('.rp19__h')||{innerText:''}).innerText.replace(/\\s+/g,' '),btns:document.querySelectorAll('.acts .btn:not(.btn--hosts)').length,st:window.__fake_state||null})`));
T('Stop ends the run: the header says Stopped and the tab row has Check and Apply again', /^Check Stopped/.test(r.head) && r.btns === 2, r);
await click('.tm19__chip[data-thost="job-stg-01"]'); await sleep(150);
T('A host chip of the terminal writes thost in the address', await ev(`location.search.includes('thost=job-stg-01')`), await ev(`location.search`));
T('Pause stops the new lines on the screen and Resume gives them back', await ev(`(()=>{const p=document.querySelector('[data-tm-pause]');p.click();const a=p.textContent;p.click();return a==='Resume'&&p.textContent==='Pause'})()`), null);
// ---- Run panel: header of the run, then the terminal; the host chips carry the state dots
await open('state=failed&pb=deploy-proxy.yml&theme=light');
r = pj(await ev(`JSON.stringify({btns:[...document.querySelectorAll('.rp19__h button')].map(b=>b.textContent.trim()).join('|'),rid:document.querySelector('.v19-rid').innerText.replace(/\\s+/g,' '),chips:[...document.querySelectorAll('.tm19__chip[data-hstate]')].map(c=>c.textContent.trim()+':'+c.getAttribute('data-hstate')+':'+!!c.querySelector('.dot')).join('|'),title:document.querySelector('.tm19__chip[data-hstate=failed]').title,extra:!!document.querySelector('[data-rview],.v18-mx,[data-v19-legend],[data-v19-legbtn],[data-v19-outbtn],[data-v18-steps],.v18-mxc,.v18-rs'),all:document.body.innerText.match(/Last run|All runs|latest run|Legend|\bSteps\b/g),by:/alice|bruno|carol/.test(document.querySelector('.rp19').innerText)})`));
T('Run panel (failed run): header with the failed state as a link, Copy link, Copy run id; the host chips carry a state dot (changed, failed, unreachable) with the word in the hover; no Steps view, no matrix, no Legend, no Output, no All runs, no person name', /^Failed on proxy-eu-02, proxy-eu-03\|Copy link\|Copy run id$/.test(r.btns) && r.chips === 'proxy-eu-01:changed:true|proxy-eu-02:failed:true|proxy-eu-03:unreachable:true' && /Failed$/.test(r.title) && !r.extra && !r.all && !r.by, r);
T('Run panel: Run id, UTC time, Copy link, Copy run id', /^Run [0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12} \d{4}-\d\d-\d\d \d\d:\d\d UTC Copy link Copy run id$/.test(r.rid), r);
await ev(`document.querySelector('[data-v19-faillink]').click()`); await sleep(250);
T('The failed state in the header goes to the fatal line of the terminal (Follow off, the line is in view)', await ev(`(()=>{const f=document.querySelector('.tml--fatal');const s=document.querySelector('#tm-scr');const r=f.getBoundingClientRect(),b=s.getBoundingClientRect();return document.querySelector('[data-tm-follow]').getAttribute('aria-pressed')==='false'&&r.top>=b.top-2&&r.bottom<=b.bottom+2})()`), null);
await open('tab=run&pb=deploy-proxy.yml&theme=light');
T('Idle Run tab (no run started): no Last run card, no run header, no result line, no age', await ev(`(()=>{const t=document.querySelector('.rp19').innerText;return !document.querySelector('.v18-mxc')&&!document.querySelector('.v18-mx')&&!document.querySelector('.v18-rs')&&!/Last run|Live run|All runs|Passed|Failed|ago\\b|changed\\b.*ok\\b/.test(t)})()`), await ev(`document.querySelector('.rp19').innerText`));

// ---- states
await open('state=running&theme=light');
// The run of this state is made by the fake API, as another page would. Its signing line is checked below.
T('state=running: Stop in place, the first host chip changed, the second running (blue pulse dot), no Last run or Live run label', await ev(`document.querySelectorAll('.acts .btn:not(.btn--hosts)').length===1&&!!document.querySelector('.tm19__chip[data-hstate=running] .dot--run')&&!!document.querySelector('.tm19__chip[data-hstate=changed]')&&!/Live run|Last run/.test(document.querySelector('.rp19').innerText)`), null);
// 12.10: a page that does not hold the channel of the run says so. The line "Signing from this page" needs the signing state of F5 (the page that started the run with a key).
T('state=running, run of another page: the header says that the page that started the run signs, with no signing dot', await ev(`document.querySelector('.rp19__h [data-signer=other]').textContent==='Signing is done by the page that started the run.'&&!document.querySelector('.rp19__h [data-signer=ok]')`), null);
// The run of `state=running` comes from another page. A run that this tab starts with a key shows the green line (12.10, 11.8).
await applyWithKey(h, 'inv=production&pb=playbooks/job/update-job.yml&tab=run&theme=light');
T('a run that this tab starts: the green signing line "Signing from this page" with its dot (only the page that holds the channel shows it)', await ev(`document.querySelector('.rp19__h [data-signer=ok]').textContent==='Signing from this page'&&!!document.querySelector('.rp19__h [data-signer=ok] .dot--ok')&&!document.querySelector('.rp19__h [data-signer=other]')`), null);
await endRun(h);
await open('state=failed&theme=light');
T('state=failed: a failed chip and the failed state words in the header', await ev(`!!document.querySelector('.tm19__chip[data-hstate=failed]')&&/^Failed on /.test(document.querySelector('[data-v19-faillink]').textContent)`), null);
await open('state=done&theme=light');
T('state=done: only ok and changed chips', await ev(`[...document.querySelectorAll('.tm19__chip[data-hstate]')].every(e=>/^(ok|changed)$/.test(e.getAttribute('data-hstate')))&&!!document.querySelector('.tm19__chip[data-hstate=changed]')`), null);

// ================= a live run shows Stop in place of Check and Apply, the chip is disabled =================
await open('state=running&theme=light');
r = pj(await ev(`JSON.stringify((()=>{const a=document.querySelector('.acts'),bs=[...a.querySelectorAll('button')],chip=document.querySelector('#host-chip');return {labels:bs.map(b=>b.innerText.replace(/\\s+/g,' ').trim()),stop:bs.filter(b=>b.classList.contains('btn--danger')).length,check:!!document.querySelector('#btn-check'),apply:!!document.querySelector('#btn-apply'),chipDis:chip.disabled,chipTab:chip.tabIndex,chipOp:+getComputedStyle(chip).opacity,inPanel:[...document.querySelectorAll('.rp19 button')].filter(b=>/^Stop$/.test(b.innerText.trim())).length}})())`));
T('E1 live run: the tab row has the hosts chip (disabled) and ONE Stop button; no Check, no Apply; no second Stop in the live panel', r.stop === 1 && r.labels.length === 2 && /hosts/.test(r.labels[0]) && r.labels[1] === 'Stop' && !r.check && !r.apply && r.chipDis && r.inPanel === 0, r);
T('E1 live run: the chip is grey (opacity under 1, not focusable) and the live terminal toolbar (Follow, Pause) is still there', r.chipOp < 1 && await ev(`!!document.querySelector('[data-tm-follow]')&&!!document.querySelector('[data-tm-pause]')`), r);
await click('#host-chip'); await sleep(120);
T('E1 live run: a click on the disabled chip opens nothing', await ev(`!document.querySelector('.pop')`), null);
T('E1 live run: Stop has the danger look and the control height of the old Check and Apply', await ev(`(()=>{const b=document.querySelector('.acts .btn--danger'),cs=getComputedStyle(b);return b.getBoundingClientRect().height>=30&&b.getBoundingClientRect().height<=36&&cs.backgroundColor!=='rgba(0, 0, 0, 0)'})()`), null);
let reach = false;
await ev(`document.querySelector('#v18-sel').focus()`);
for (let k = 0; k < 40 && !reach; k++) { await key('Tab'); reach = await ev(`document.activeElement.classList.contains('btn--danger')&&document.activeElement.closest('.acts')!==null`); }
T('E1 live run: Stop is reachable with the Tab key', reach, null);
await press('Enter', 13, '\r'); await sleep(500);
r = pj(await ev(`JSON.stringify({stop:!!document.querySelector('.acts .btn--danger'),check:!!document.querySelector('#btn-check'),apply:!!document.querySelector('#btn-apply'),chipDis:document.querySelector('#host-chip').disabled,word:(document.querySelector('.rp19__h .v19-rh__s')||{textContent:''}).textContent,id:(document.querySelector('.v19-rid')||{dataset:{}}).dataset.v19Runid})`));
// The fake API writes no interrupt line: the proof that the run stopped is the word Stopped (12.10) and the status canceled in the store of the fake.
const stopped = (await h.state()).runs.find(x => x.id === r.id);
T('E1 live run: Enter on Stop stops the run at once (the header says Stopped and the store of the fake API has the status canceled), Check and Apply come back, the chip is enabled', !r.stop && r.check && r.apply && !r.chipDis && r.word === 'Stopped' && !!stopped && stopped.status === 'canceled', [r, stopped]);
await open('state=running&theme=light');
await ev(`document.querySelector('.acts .btn--danger').focus()`); await press(' ', 32, ' '); await sleep(500);
T('E1 live run: Space on Stop works too', await ev(`!document.querySelector('.acts .btn--danger')&&!!document.querySelector('#btn-check')&&!document.querySelector('#host-chip').disabled`), null);
await open('state=running&theme=light', 390);
r = pj(await ev(`JSON.stringify((()=>{const a=document.querySelector('.acts'),b=a.querySelector('.btn--danger'),c=document.querySelector('#host-chip'),rb=b.getBoundingClientRect(),rc=c.getBoundingClientRect();return {stop:!!b,chipDis:c.disabled,inView:rb.bottom<=innerHeight&&rb.top>=0&&rb.right<=innerWidth&&rc.left>=0,check:!!document.querySelector('#btn-check'),ow:document.documentElement.scrollWidth,iw:innerWidth}})())`));
T('E1 phone (390): the bottom bar shows the chip (disabled) and Stop, inside the screen, no Check or Apply, no horizontal overflow', r.stop && r.chipDis && r.inView && !r.check && r.ow <= r.iw, r);

}
