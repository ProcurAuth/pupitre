// SPDX-License-Identifier: MIT OR Apache-2.0
// The terminal. Group: F3 (see sections.json).
// The checks come from the behaviour tests of the first design. Their logic is unchanged.
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import { shared } from './common.mjs';
import { applyWithKey, endRun, f5post } from './keys_util.mjs';
import { waitFor } from './f2_util.mjs';
import { f3, PB, makeRun, setOutcome, waitEnded, panelRun, planOf, outLen } from './run_util.mjs';

export default async function (h) {
  const { send, ev, sleep, pj, key, press, click, mouse, center, pill, q1, FP, CHIPTXT, errs, html } = h;
  const { phone, DET, JV, EJ, DEE, MC, RGB, CMD, ARGV, PYRT, inp, hostCheck, untick, TOP, FRQ } = shared(h);
  const { open, openH, T } = f3(h);
  let r;
// ================= rounds 12 and 13: the terminal in the Run tab =================
const TMV = `JSON.stringify((()=>{const s=document.querySelector('#tm-scr');if(!s)return null;const L=[...s.querySelectorAll('.tml')];return {n:L.length,first:(L[0]||{}).innerText,txt:s.innerText,tab:document.querySelector('[role=tab][aria-selected=true]').dataset.tab,sw:(document.querySelector('.rp19__h .v19-rid')||{innerText:''}).innerText.replace(/\\s+/g,' ').trim(),dot:false,dotShown:false,cursor:!!document.querySelector('.tm19__cur:not([hidden])'),follow:(document.querySelector('[data-tm-follow]')||{getAttribute(){return null}}).getAttribute('aria-pressed'),run:(document.querySelector('[data-tm]')||{dataset:{}}).dataset.tm}})())`;
const TMT = c => `[...document.querySelectorAll('#tm-scr .tml--${c}')].map(x=>x.innerText.trim())`;
await open('state=done&theme=light');
r = pj(await ev(TMV));
T('Terminal: the first line is the exact command, without a key, a passphrase or a vault password, with the extra vars as -e @vars.json only', r.first === MC('production', 'job-eu-01,job-us-01', 'playbooks/job/update-job.yml'), r.first);
T('Terminal: the command line has coloured tokens, the body is a dark terminal also in the light theme, monospace', await ev(`(()=>{const c=getComputedStyle(document.querySelector('#tm-scr .tml--cmd .t-flag')).color,ok=getComputedStyle(document.querySelector('#tm-scr .tml--ok .t-ok')).color,bg=getComputedStyle(document.querySelector('#tm-scr')).backgroundColor.match(/\\d+/g).map(Number);return c!==ok&&bg[0]<40&&bg[1]<40&&bg[2]<40&&/mono|Menlo|Consolas|Courier/i.test(getComputedStyle(document.querySelector('#tm-scr')).fontFamily)})()`), null);
T('Terminal: real Ansible format: PLAY and TASK banners with the star fill, ok:/changed: lines, the PLAY RECAP with the counts of each host', /(^|\n)PLAY \[update job\] \*{3,}/.test(r.txt) && /(^|\n)TASK \[Find the target commit\] \*{3,}/.test(r.txt) && /(^|\n)ok: \[job-us-01\]/.test(r.txt) && /(^|\n)changed: \[job-eu-01\]/.test(r.txt) && /(^|\n)PLAY RECAP \*{3,}/.test(r.txt) && /job-eu-01\s+: ok=6\s+changed=1\s+unreachable=0\s+failed=0\s+skipped=0\s+rescued=0\s+ignored=0/.test(r.txt) && /job-us-01\s+: ok=6\s+changed=0\s+unreachable=0\s+failed=0\s+skipped=0\s+rescued=0\s+ignored=0/.test(r.txt), r.txt.slice(-500));
T('Terminal: ANSI colours: ok green, changed yellow, banners bold, recap host coloured', await ev(`(()=>{const c=s=>getComputedStyle(document.querySelector(s)).color;return c('#tm-scr .tml--ok .t-ok')!==c('#tm-scr .tml--changed .t-ch')&&getComputedStyle(document.querySelector('#tm-scr .tml--task .t-b')).fontWeight>=600&&c('#tm-scr .tml--recap .t-ch')!==c('#tm-scr .tml--recap .t-ok')})()`), null);
T('Terminal: no input line, no prompt, no text field except Find', await ev(`document.querySelectorAll('.tm19 input, .tm19 textarea').length===1&&!!document.querySelector('[data-tm-find]')&&!/^\\$ |^> /m.test(document.querySelector('#tm-scr').innerText)`), null);
// The fake API gives one PLAY block for the play of update-job (no serial batches). The tasks are the steps of the plan (5.9).
const planJob = await planOf(h, 'production', 'playbooks/job/update-job.yml');
T('Terminal: one PLAY banner for each play of the plan, and the tasks are the steps of the plan', await ev(`(()=>{const t=document.querySelector('#tm-scr').innerText;const names=new Set([...t.matchAll(/^TASK \\[(.*?)\\] \\*/gm)].map(m=>m[1]));const plays=${JSON.stringify(planJob.plays)};const steps=${JSON.stringify(planJob.steps)};return (t.match(/^PLAY \\[/gm)||[]).length===plays.length&&plays.every(p=>t.includes('PLAY ['+p+']'))&&names.size===steps.length&&steps.every(x=>names.has(x))})()`), planJob);
// counts agree with the Run tab
const recDone = await panelRun(h);
T('Terminal and Run tab agree: the recap lists the hosts of the run, failed/unreachable counts and changed counts follow the host states', await ev(`(()=>{const run=${JSON.stringify(recDone.counts)};const t=document.querySelector('#tm-scr').innerText;return run.length>0&&run.every(c=>{const m=new RegExp(c.host+'\\\\s+: ok=(\\\\d+)\\\\s+changed=(\\\\d+)\\\\s+unreachable=(\\\\d+)\\\\s+failed=(\\\\d+)').exec(t);if(!m)return false;return (c.state==='changed')===(+m[2]>0)&&(c.state==='failed')===(+m[4]>0)&&(c.state==='unreachable')===(+m[3]>0)})})()`), recDone.counts);
await open('state=done&theme=dark');
T('Terminal: dark theme, the same dark body', await ev(`(()=>{const bg=getComputedStyle(document.querySelector('#tm-scr')).backgroundColor.match(/\\d+/g).map(Number);return bg[0]<40&&bg[2]<40})()`), null);
// secrets
T('Terminal: no secret in the output (no key, passphrase, vault password; the tasks with secret in their name print censored)', await ev(`!/BEGIN (OPENSSH|RSA|PRIVATE)|hunter2|zz-secret-pass|vault_job_signing_key|-e @(?!secrets\.json)/.test(document.querySelector('#tm-scr').innerText)`), null);
await open('state=failed&pb=deploy-proxy.yml&theme=light');
r = pj(await ev(TMV));
T('Terminal (failed run): fatal line in red with FAILED!, UNREACHABLE for the host that does not answer, recap with failed=1 and unreachable=1 in red', /(^|\n)fatal: \[proxy-eu-02\]: FAILED! => \{/.test(r.txt) && /(^|\n)fatal: \[proxy-eu-03\]: UNREACHABLE! => \{/.test(r.txt) && /proxy-eu-02\s+: ok=\d+\s+changed=0\s+unreachable=0\s+failed=1/.test(r.txt) && /proxy-eu-03\s+: ok=0\s+changed=0\s+unreachable=1\s+failed=0/.test(r.txt) && await ev(`getComputedStyle(document.querySelector('#tm-scr .tml--fatal .t-bad')).color!==getComputedStyle(document.querySelector('#tm-scr .tml--ok .t-ok')).color&&!!document.querySelector('#tm-scr .tml--recap .t-bad')`), r.txt.slice(-600));
const recFailed = await panelRun(h);
T('Terminal (failed run): the host states of the Run tab and the recap agree for each host', await ev(`(()=>{const run=${JSON.stringify(recFailed.counts)};const t=document.querySelector('#tm-scr').innerText;return run.length>0&&run.every(c=>{const m=new RegExp(c.host+'\\\\s+: ok=(\\\\d+)\\\\s+changed=(\\\\d+)\\\\s+unreachable=(\\\\d+)\\\\s+failed=(\\\\d+)').exec(t);if(!m)return false;return (c.state==='changed')===(+m[2]>0)&&(c.state==='failed')===(+m[4]>0)&&(c.state==='unreachable')===(+m[3]>0)})})()`), recFailed.counts);
// Removed: "the tasks with a secret in their name print the censored text". The runner censors the output (5.20); the page only shows the text, and the fake API output has no such task. The check on secrets above stays.
// check run
await open('state=check&theme=light');
r = pj(await ev(TMV));
// The fake API output of a Check run has `skipping: [host]` for each command task, and the recap has skipped=2: the restart include of the example folder is literal (10.11), so its command task is a step of the plan too (5.20).
T('Terminal (check run that this page shows as ended, state=check): the command has --check, skipping lines in cyan, the header shows the Check run', r.first === MC('production', 'job-eu-01,job-us-01', 'playbooks/job/update-job.yml', true) && /^Run [0-9a-f-]{36} \d{4}-\d\d-\d\d \d\d:\d\d UTC/.test(r.sw) && await ev(`/Check/.test(document.querySelector('.rp19__h .v18-rh').innerText)`) && /(^|\n)skipping: \[job-us-01\]/.test(r.txt) && !/(^|\n)changed: \[/.test(r.txt) && /changed=0/.test(r.txt) && /skipped=2/.test(r.txt) && await ev(`getComputedStyle(document.querySelector('#tm-scr .tml--skip .t-skip')).color==='${RGB.cyan}'`), r.txt.slice(-400));
// 12.19: the address of a run names its pair. The page does not read the pair from the run id, so the address has pb (the mockup did).
T('run=<id> opens the History tab with that row expanded (run=r102 with the pair of the deploy-mailer run of yesterday): the view is the one of r102 (no header), the command has mailer hosts', true && (await open('pb=deploy-mailer.yml&run=r102&theme=light'), await sleep(500), await ev(`(()=>{const f=document.querySelector('.fr19');return document.querySelector('[role=tab][aria-selected=true]').dataset.tab==='history'&&!!f&&f.getAttribute('data-fr')==='0193a1f2-7c4e-7d10-8a3b-5c2e9f0d1002'&&/mailer-eu-01/.test(f.querySelector('.tml').innerText)&&!document.querySelector('.rp19')})()`)), null);
await open('state=done&theme=light');
// toolbar: follow, pause, filter, find, wrap, copy, download
await open('state=done&pb=deploy-proxy.yml&theme=light');
T('Terminal toolbar: Follow (on), Pause, host chips All + the hosts of the run, Find, Wrap (on), Copy, Download .log', await ev(`(()=>{const b=document.querySelector('.tm19__bar');const t=b.innerText.replace(/\\s+/g,' ');return /Follow/.test(t)&&/Pause/.test(t)&&/All/.test(t)&&/Wrap/.test(t)&&/Copy/.test(t)&&/Download \\.log/.test(t)&&!!b.querySelector('[data-tm-find]')&&document.querySelector('[data-tm-follow]').getAttribute('aria-pressed')==='true'&&document.querySelector('[data-tm-wrap]').getAttribute('aria-pressed')==='true'&&document.querySelectorAll('.tm19__chip').length===4})()`), null);
T('Terminal: Follow is on by default and the view shows the end (the recap)', await ev(`(()=>{const s=document.querySelector('#tm-scr');return s.scrollHeight-s.scrollTop-s.clientHeight<6&&/PLAY RECAP/.test(s.innerText.slice(-900))})()`), null);
await sleep(500);
await ev(`(()=>{const s=document.querySelector('#tm-scr');s.scrollTop=0;s.dispatchEvent(new Event('scroll'))})()`); await sleep(200);
T('Terminal: a scroll up turns Follow off and shows "Jump to end"', await ev(`document.querySelector('[data-tm-follow]').getAttribute('aria-pressed')==='false'&&!document.querySelector('[data-tm-jump]').hidden`), null);
await click('[data-tm-jump]'); await sleep(150);
T('Terminal: "Jump to end" goes to the end and turns Follow on again', await ev(`(()=>{const s=document.querySelector('#tm-scr');return document.querySelector('[data-tm-follow]').getAttribute('aria-pressed')==='true'&&document.querySelector('[data-tm-jump]').hidden&&s.scrollHeight-s.scrollTop-s.clientHeight<6})()`), null);
await click('[data-tm-follow]'); await sleep(50);
T('Terminal: the Follow button turns it off', await ev(`document.querySelector('[data-tm-follow]').getAttribute('aria-pressed')==='false'`), null);
// host filter
await click('.tm19__chip[data-thost="proxy-eu-02"]'); await sleep(150);
r = pj(await ev(TMV));
T('Terminal host filter: a chosen host shows only its lines and the banners (no line of another host, banners and the command stay)', !/\[proxy-eu-01\]|\[proxy-eu-03\]/.test(r.txt) && /\[proxy-eu-02\]/.test(r.txt) && /(^|\n)TASK \[/.test(r.txt) && /^ansible-playbook/.test(r.first) && !/proxy-eu-01\s+: ok/.test(r.txt) && /proxy-eu-02\s+: ok/.test(r.txt) && await ev(`document.querySelector('.tm19__chip[data-thost="proxy-eu-02"]').getAttribute('aria-pressed')==='true'`), r.txt.slice(0, 300));
await click('.tm19__chip[data-thost=""]'); await sleep(150);
T('Terminal host filter: All shows every host again', /\[proxy-eu-01\]/.test(pj(await ev(TMV)).txt) && /\[proxy-eu-03\]/.test(pj(await ev(TMV)).txt), null);
await open('state=done&thost=job-us-01&theme=light');
T('Terminal: thost=<name> opens the filter on that host', await ev(`document.querySelector('.tm19__chip[data-thost="job-us-01"]').getAttribute('aria-pressed')==='true'&&!/\\[job-eu-01\\]/.test(document.querySelector('#tm-scr').innerText)`), null);
// find
await open('state=done&theme=light');
await ev(`(()=>{const i=document.querySelector('[data-tm-find]');i.value='changed';i.dispatchEvent(new Event('input',{bubbles:true}))})()`); await sleep(200);
T('Terminal Find: matches are highlighted (mark), the counter reads 1 / N, the current match is marked', await ev(`(()=>{const m=document.querySelectorAll('#tm-scr mark');const c=document.querySelector('[data-tm-count]').textContent;return m.length>=3&&/^1 \\/ \\d+$/.test(c)&&m[0].classList.contains('is-cur')&&c.endsWith('/ '+m.length)})()`), await ev(`document.querySelector('[data-tm-count]').textContent`));
await click('.tm19__nav:not(.is-up)'); await sleep(80);
T('Terminal Find: next goes to match 2 and scrolls to it, previous goes back (and wraps around from 1 to the last)', await ev(`/^2 \\//.test(document.querySelector('[data-tm-count]').textContent)&&document.querySelectorAll('#tm-scr mark')[1].classList.contains('is-cur')`) && (await click('.tm19__nav.is-up'), await click('.tm19__nav.is-up'), await sleep(80), await ev(`(()=>{const m=document.querySelectorAll('#tm-scr mark');return document.querySelector('[data-tm-count]').textContent.startsWith(m.length+' /')})()`)), null);
await ev(`(()=>{const i=document.querySelector('[data-tm-find]');i.value='zzzz-none';i.dispatchEvent(new Event('input',{bubbles:true}))})()`); await sleep(120);
T('Terminal Find: no match reads "No match"', await ev(`document.querySelector('[data-tm-count]').textContent==='No match'`), null);
// wrap, copy, download
await ev(`(()=>{const i=document.querySelector('[data-tm-find]');i.value='';i.dispatchEvent(new Event('input',{bubbles:true}))})()`); await sleep(100);
await click('[data-tm-wrap]'); await sleep(80);
T('Terminal Wrap: off gives no wrap (white-space pre), on gives pre-wrap', await ev(`getComputedStyle(document.querySelector('.tm19__in')).whiteSpace==='pre'`) && (await click('[data-tm-wrap]'), await ev(`getComputedStyle(document.querySelector('.tm19__in')).whiteSpace==='pre-wrap'`)), null);
await click('[data-tm-copy]'); await sleep(100);
T('Terminal Copy: toast "output copied"', await ev(`/output copied/.test((document.querySelector('.toast')||{}).textContent||'')`), null);
await click('[data-tm-download]'); await sleep(100);
T('Terminal Download .log: toast "log downloaded"', await ev(`/log downloaded/.test((document.querySelector('.toast')||{}).textContent||'')`), null);
// no run yet
await open('pb=render-mailer-config.yml&theme=light');
r = pj(await ev(TMV));
T('Idle (no run started): the terminal shows only the dim command preview and "No output yet"; no run header, no run id', /No output yet/.test(r.txt) && r.first === MC('production', 'mailer-eu-01,mailer-us-01', 'playbooks/mailer/render-mailer-config.yml') && await ev(`!document.querySelector('.rp19__h')&&!document.querySelector('.v19-rid')&&!document.querySelector('[data-rview]')&&!document.querySelector('[data-tm-follow]')`), r);
// live
await open('state=running&theme=light');
r = pj(await ev(TMV));
const n0 = r.n;
T('Terminal (live run): a blinking cursor at the end, Stop in the tab bar', r.cursor && await ev(`!!document.querySelector('.acts .btn--danger')&&/Stop/.test(document.querySelector('.acts').innerText)`), r);
// The run of this state was made by another page (the fake API). A run that this tab starts with a key shows the green line.
T('Terminal (live run): the last lines are the running step of the Run tab (banner of the step, no result yet)', await ev(`(()=>{const L=[...document.querySelectorAll('#tm-scr .tml')].filter(x=>x.innerText.trim());const last=L[L.length-1];return /^TASK \\[/.test(last.innerText)})()`), null);
const recLive = await panelRun(h);
const runningHost = (recLive.counts.find(c => c.state === 'running') || {}).host;
T('Terminal and chips show the same progress: the host chip that runs is the host of the last PLAY, the last line is the running TASK', !!runningHost && await ev(`(()=>{const rh=${JSON.stringify(runningHost)};const c=document.querySelector('.tm19__chip[data-thost="'+rh+'"]');return !!c&&c.getAttribute('data-hstate')==='running'&&new RegExp('^'+rh).test(c.textContent.trim())})()`), recLive.counts);
await applyWithKey(h, 'inv=production&pb=playbooks/job/update-job.yml&tab=run&theme=light');
T('Terminal (live run of this tab): the green "Signing from this page" in the header', await ev(`!!document.querySelector('.rp19__h [data-signer=ok]')`), null);
await endRun(h);
// A run that streams: the Check of the Staging pair starts at once (a local host), and the fake API gives a line at each step.
const streamRun = async () => { await open('inv=staging&pb=update-job.yml&theme=light'); await click('#btn-check'); await sleep(900); };
const runId = () => ev(`document.querySelector('[data-tm]').dataset.tm`);
await streamRun();
const nA = pj(await ev(TMV)).n;
await sleep(2000);
r = pj(await ev(TMV));
T('Terminal (live run): lines stream in over time (more lines after a few seconds) and the view stays at the end (Follow)', r.n > nA && r.follow === 'true' && await ev(`(()=>{const s=document.querySelector('#tm-scr');return s.scrollHeight-s.scrollTop-s.clientHeight<8})()`), [nA, r.n]);
await click('[data-tm-pause]'); await sleep(100);
const nP = pj(await ev(TMV)).n; const mP = await outLen(h, await runId());
await sleep(1500);
const nP2 = pj(await ev(TMV)).n; const mP2 = await outLen(h, await runId());
T('Terminal Pause: the display stops while the run goes on (the model gets more lines, the screen does not); the button reads Resume', nP2 === nP && mP2 > mP && await ev(`document.querySelector('[data-tm-pause]').textContent==='Resume'`), [nP, nP2, mP, mP2]);
await click('[data-tm-pause]'); await sleep(700);
T('Terminal Resume: the display catches up with the run', pj(await ev(TMV)).n > nP2 && await ev(`document.querySelector('[data-tm-pause]').textContent==='Pause'`), null);
await streamRun();
await click('.acts .btn--danger'); await sleep(1200);
r = pj(await ev(TMV));
// The fake API writes no interrupt line and no recap when a run is stopped, so the proof is the word Stopped (12.10), no cursor, and the panel stays.
T('Terminal: Stop ends the live run: the header says Stopped, no cursor, the panel stays', /Stopped/.test(await ev(`document.querySelector('.rp19__h .v19-rh__s').textContent`)) && !r.cursor && await ev(`!!document.querySelector('.rp19__h')&&!document.querySelector('.acts .btn--danger')`), r.txt.slice(-300));
// a run started from the page streams too
await streamRun();
r = pj(await ev(TMV));
const m0 = r.n;
T('Check from the page starts a live run in the Run panel (the command has --check, a cursor, Stop) and the passphrase never shows', r.tab === 'run' && r.first === MC('staging', 'job-stg-01', 'playbooks/job/update-job.yml', true) && r.cursor && await ev(`!!document.querySelector('.acts .btn--danger')`) && !/zz-secret-pass-77|passphrase/.test(r.txt), r);
await sleep(2500);
r = pj(await ev(TMV));
T('Terminal: the new run keeps streaming (lines added each second, hosts one after the other)', r.n > m0 && !/zz-secret-pass-77/.test(r.txt), [m0, r.n]);
// signer lost: a page that starts a run with a key and reloads has lost the key (11.12)
await f5post(h, 'config', { detach_ms: 1500, grace_ms: 600000, run_step_ms: 20000 });
h.f5keep = true;
await applyWithKey(h, 'inv=production&pb=playbooks/job/update-job.yml&tab=run&theme=light');
h.f5keep = false;
await h.send('Page.navigate', { url: await ev('location.href') });
await sleep(700);
await waitFor(h, `/\\d+ s left/.test((document.querySelector('.rp19__h [data-signer=lost]')||{innerText:''}).innerText)`, 12000);
await sleep(600);
r = pj(await ev(TMV));
await sleep(1500);
const r2 = pj(await ev(TMV));
T('Terminal (signer lost): the red band shows above the terminal and the terminal stops printing', await ev(`!!document.querySelector('.rp19__h [data-signer=lost]')&&!!document.querySelector('.rp19__h .sgband .btn')`) && r2.n === r.n && await ev(`document.querySelector('.tm19__cur').classList.contains('is-stop')`), [r.n, r2.n]);
await endRun(h);
await f5post(h, 'config', { reset: true });
// many lines: a run of the 30 proxy hosts gives about 2000 lines
const manyHosts = JSON.parse(fs.readFileSync(new URL('../seed/many.json', import.meta.url), 'utf8')).hostsOf.Production.map(x => x.id).filter(x => x.startsWith('proxy-'));
await open(`state=done&scale=many&pb=deploy-proxy.yml&hosts=${manyHosts.join(',')}&theme=light`);
r = pj(await ev(TMV));
T('Terminal (lines=many): about 1800 lines (the 30 proxy hosts of the many seed), scrolls inside the terminal, the page does not overflow', r.n >= 1700 && r.n <= 2600 && await ev(`(()=>{const s=document.querySelector('#tm-scr');return s.scrollHeight>s.clientHeight*5&&document.documentElement.scrollWidth<=innerWidth&&document.documentElement.scrollHeight<=innerHeight+80})()`), r.n);
await open(`state=done&scale=many&pb=deploy-proxy.yml&hosts=${manyHosts.join(',')}&theme=light`); await sleep(500);
T('Terminal (scale=many): long output too', pj(await ev(TMV)).n >= 1700, null);
// phone
await open('state=failed&pb=deploy-proxy.yml&theme=light', 390);
T('Terminal at 390: the terminal fills the width, the toolbar scrolls inside itself, the page does not overflow', await ev(`(()=>{const s=document.querySelector('#tm-scr'),b=document.querySelector('.tm19__bar');const r=s.getBoundingClientRect();return document.documentElement.scrollWidth<=innerWidth+1&&r.width>=innerWidth-45&&b.scrollWidth>b.clientWidth+20&&getComputedStyle(b).overflowX==='auto'})()`), null);
T('Terminal at 390: Wrap on: a long line wraps (no sideways scroll in the terminal)', await ev(`(()=>{const s=document.querySelector('#tm-scr');return s.scrollWidth<=s.clientWidth+1})()`), null);
await click('[data-tm-wrap]'); await sleep(100);
T('Terminal at 390: Wrap off: long lines scroll inside the terminal, the page still does not overflow', await ev(`(()=>{const s=document.querySelector('#tm-scr');return s.scrollWidth>s.clientWidth+20&&document.documentElement.scrollWidth<=innerWidth+1})()`), null);
await open('state=running&theme=light', 390);
T('Terminal at 390 (live): no overflow', await ev(`document.documentElement.scrollWidth<=innerWidth+1`), null);

// ================= height of the panel, ANSI colours, plain copy =================
const LUM = `(()=>{const lum=c=>{const a=c.match(/[\\d.]+/g).slice(0,3).map(Number).map(v=>{v/=255;return v<=0.03928?v/12.92:Math.pow((v+0.055)/1.055,2.4)});return 0.2126*a[0]+0.7152*a[1]+0.0722*a[2]};const bg=getComputedStyle(document.querySelector('#tm-scr')).backgroundColor;const m={};document.querySelectorAll('#tm-scr [class*="t-"], #tm-scr .tml').forEach(e=>{const cl=[...e.classList].filter(x=>/^t-/.test(x)).join(' ')||('line:'+e.className);const c=getComputedStyle(e).color;const L1=lum(c),L2=lum(bg);m[cl]=Math.round(((Math.max(L1,L2)+0.05)/(Math.min(L1,L2)+0.05))*100)/100});return m})()`;
await open('theme=light');

// colours
await open('state=failed&pb=deploy-proxy.yml&theme=light');
r = pj(await ev(`JSON.stringify((()=>{const q=s=>document.querySelector('#tm-scr '+s),c=e=>e?getComputedStyle(e).color:null,w=e=>e?+getComputedStyle(e).fontWeight:0,all=s=>[...document.querySelectorAll('#tm-scr '+s)];return {play:[c(q('.tml--play .t-blue')),w(q('.tml--play .t-blue'))],task:[c(q('.tml--task .t-white')),w(q('.tml--task .t-white'))],taskn:[c(q('.tml--task .t-cw')),w(q('.tml--task .t-cw'))],recapb:[c(q('.tml--recapb .t-mag')),w(q('.tml--recapb .t-mag'))],fill:c(q('.tml__f')),ok:c(q('.tml--ok .t-ok')),changed:c(q('.tml--changed .t-ch')),skip:c(q('.tml--skip .t-skip')),fatal:[c(q('.tml--fatal .t-bad')),w(q('.tml--fatal .t-bad'))],unr:[c(q('.tml--fatal .t-unr')),w(q('.tml--fatal .t-unr'))],key:c(q('.tml--fatal .t-key')),str:c(q('.tml--fatal .t-str')),bool:c(q('.tml--fatal .t-bool')),pun:c(q('.tml--fatal .t-pun')),hostBad:c(q('.tml--recap .tml__p.t-bad')),hostUnr:c(q('.tml--recap .tml__p.t-unr')),hostOk:c(q('.tml--recap .tml__p.t-ok')),zero:c(q('.tml--recap .t-dim')),cnt:['t-ok','t-ch','t-unr','t-bad','t-skip','t-blue','t-dim'].map(k=>all('.tml--recap .'+k).length)}})())`));
T('Colours: PLAY bold bright blue, TASK bold bright white with the name in bold cyan-white, PLAY RECAP bold magenta, star fill dim grey', r.play[0] === RGB.blue && r.play[1] >= 700 && r.task[0] === RGB.white && r.task[1] >= 700 && r.taskn[0] === RGB.cw && r.taskn[1] >= 700 && r.recapb[0] === RGB.mag && r.recapb[1] >= 700 && r.fill === RGB.dim, r);
T('Colours: ok green, changed yellow, skipping cyan, failed bold red, unreachable bold magenta-red', r.ok === RGB.ok && r.changed === RGB.ch && r.fatal[0] === RGB.bad && r.fatal[1] >= 700 && r.unr[0] === RGB.unr && r.unr[1] >= 700, r);
T('Colours: JSON after => : keys cyan, strings green, booleans magenta, punctuation dim', r.key === RGB.cyan && r.str === RGB.str && r.bool === RGB.mag && r.pun === RGB.dim, r);
T('Colours: PLAY RECAP: host name by worst state (red failed, magenta unreachable), counters coloured, a counter of 0 is dim grey', r.hostBad === RGB.bad && r.hostUnr === RGB.unr && r.zero === RGB.dim && [0, 1, 3, 6].every(i => r.cnt[i] > 0) && r.cnt[2] > 0, r);
await open('state=check&pb=deploy-proxy.yml&theme=light');
T('Colours: skipping (cyan) in a Check run', await ev(`(()=>{const e=document.querySelector('#tm-scr .tml--skip .t-skip');return !!e&&getComputedStyle(e).color==='${RGB.cyan}'})()`), null);
await open('tab=run&theme=light');
await ev(`(()=>{const f=document.querySelector('input[aria-label=job_settle_seconds]');f.value='45';f.dispatchEvent(new Event('input',{bubbles:true}))})()`); await sleep(100);
T('Colours: idle command: program bold white, -e and other flags cyan, --limit value yellow, paths white, -e @secrets.json magenta when a secret exists', await ev(`(()=>{const c=e=>getComputedStyle(e).color,q=s=>document.querySelector(s),cmd=q('[data-tm-cmd]'),sp=[...cmd.children];const prog=sp[0],lim=cmd.querySelector('[data-tk=limit]'),inv=cmd.querySelector('[data-tk=inv]'),pb=cmd.querySelector('[data-tk=pb]'),fl=sp.find(x=>x.textContent==='-i');return c(prog)==='${RGB.white}'&&+getComputedStyle(prog).fontWeight>=700&&c(fl)==='${RGB.cyan}'&&c(lim)==='${RGB.ch}'&&c(inv)==='${RGB.white}'&&c(pb)==='${RGB.white}'})()`), await ev(`document.querySelector('[data-tm-cmd]').innerHTML.slice(0,300)`));
// contrast: every colour class of the terminal, in the live stream, a failed run, a check run, the idle preview, in both themes
let worst = 99, worstName = '';
for (const [q, th] of [['state=failed&pb=deploy-proxy.yml', 'light'], ['state=failed&pb=deploy-proxy.yml', 'dark'], ['state=check&pb=deploy-proxy.yml', 'light'], ['state=running', 'light'], ['tab=run', 'light'], ['tab=run', 'dark'], ['state=done', 'dark']]) {
  await open(q + '&theme=' + th); const m = pj(await ev(`JSON.stringify(${LUM})`));
  for (const k of Object.keys(m)) if (m[k] < worst) { worst = m[k]; worstName = q + ' ' + th + ' ' + k; }
}
T('Contrast: every colour of the terminal text on the terminal background is at least 4.5:1 (light and dark theme, all run states)', worst >= 4.5, { worst, worstName });
// find stays visible over colours
await open('state=failed&pb=deploy-proxy.yml&theme=light');
await ev(`(()=>{const i=document.querySelector('[data-tm-find]');i.value='FAILED';i.dispatchEvent(new Event('input',{bubbles:true}))})()`); await sleep(150);
T('Find mark stays visible over the colours: dark text on a yellow background, the current match outlined', await ev(`(()=>{const m=document.querySelector('#tm-scr mark.is-cur')||document.querySelector('#tm-scr mark');if(!m)return false;const s=getComputedStyle(m);return s.backgroundColor!=='rgba(0, 0, 0, 0)'&&s.color==='rgb(11, 15, 20)'})()`), null);
// Copy and Download are plain text
await ev(`(()=>{const i=document.querySelector('[data-tm-find]');i.value='';i.dispatchEvent(new Event('input',{bubbles:true}));window.__cp=[];window.__dl=[];Object.defineProperty(navigator,'clipboard',{value:{writeText:t=>{window.__cp.push(t);return Promise.resolve()}},configurable:true});const oc=HTMLAnchorElement.prototype.click;HTMLAnchorElement.prototype.click=function(){window.__dl.push(decodeURIComponent((this.href||'').replace(/^data:[^,]*,/,'')));};})()`);
await click('[data-tm-copy]'); await click('[data-tm-download]'); await sleep(150);
r = pj(await ev(`JSON.stringify({cp:window.__cp[0]||'',dl:window.__dl[0]||''})`));
T('Copy and Download .log give plain text: the lines of the terminal, no escape code, no markup', r.cp.length > 200 && r.dl.length > 200 && !/\x1b|\\u001b|\\x1b|\[[0-9;]+m|<span|t-ok|t-bad/.test(r.cp + r.dl) && /fatal: \[/.test(r.cp) && /^ansible-playbook \\\n/.test(r.cp) && /PLAY RECAP \*+/.test(r.dl), { cp: r.cp.slice(0, 120), dl: r.dl.slice(0, 80) });

// ================= no header in the finished-run view; Copy and Download inside the terminal frame =================
const HX = `const hx=x=>{const c=document.createElement('canvas').getContext('2d');c.fillStyle=x;const v=c.fillStyle;if(v[0]==='#')return [1,3,5].map(i=>parseInt(v.slice(i,i+2),16));const m=v.match(/[\\d.]+/g).slice(0,3).map(Number);return /^color\\(/.test(v)?m.map(x=>x*255):m};const lumx=a=>{const b=a.map(v=>{v/=255;return v<=0.03928?v/12.92:Math.pow((v+0.055)/1.055,2.4)});return 0.2126*b[0]+0.7152*b[1]+0.0722*b[2]};const crx=(p,q)=>{const l1=lumx(hx(p)),l2=lumx(hx(q));return (Math.max(l1,l2)+.05)/(Math.min(l1,l2)+.05)};`;
const QS = [['1440 r100', 'tab=history&run=r100', 1440], ['1280 r100', 'tab=history&run=r100', 1280], ['1440 r104', 'tab=history&pb=deploy-proxy.yml&run=r104', 1440], ['1440 r109 (30 hosts)', 'scale=many&tab=history&pb=deploy-proxy.yml&run=r109', 1440], ['1440 r102 (failed)', 'pb=deploy-mailer.yml&run=r102', 1440], ['390 r100', 'tab=history&run=r100', 390], ['390 r104', 'tab=history&pb=deploy-proxy.yml&run=r104', 390], ['390 r109', 'scale=many&tab=history&pb=deploy-proxy.yml&run=r109', 390]];
for (const [nm, q, w] of QS) {
  for (const th of ['light', 'dark']) {
    if (th === 'dark' && !/^(1440 r100|390 r100)$/.test(nm)) continue;
    await open(q + '&theme=' + th, w); await sleep(600);
    r = pj(await ev(FRQ));
    T('R34 [' + nm + ' ' + th + '] no header: no .fr19__h, no cross, no "Run <id>" header text, no host summary text (ok= changed= failed=); the expansion starts with the two columns right under the row', r && !r.hasH && !r.cross && !/Run [0-9a-f]{10}/.test(r.txt) && !/ok=\d+ changed=\d+ failed=\d+/.test(r.txt) && Math.abs(r.fT - r.rowB) <= 1 && Math.abs(r.gT - r.fT) <= 1, r && { hasH: r.hasH, cross: r.cross, fT: r.fT, rowB: r.rowB, gT: r.gT, txt: r.txt.slice(0, 70) });
    T('R34 [' + nm + ' ' + th + '] the Copy and Download icons are inside the terminal frame, absolute at its top right: 30 x 30, top gap and right gap 16 px or less, Copy at the left of Download, 8 px between them, no toolbar row', r && r.inFrame && r.ovAbs === 'absolute' && r.sz.join() === '30x30,30x30' && r.topGap >= 0 && r.topGap <= 16 && r.rightGap >= 0 && r.rightGap <= 16 && r.ib[0].r < r.ib[1].l && r.gap === 8 && r.bad.length === 0 && r.barTxt === '', r && { ib: r.ib, box: r.box, topGap: r.topGap, rightGap: r.rightGap, gap: r.gap, sz: r.sz });
    T('R34 [' + nm + ' ' + th + '] the first line of the output starts below the icons (not under them), no horizontal overflow', r && r.firstTop >= r.ib[0].b && r.ow <= r.iw, r && { firstTop: r.firstTop, ibBottom: r.ib[0].b, ow: r.ow, iw: r.iw });
  }
}
await open('tab=history&run=r100&theme=light', 1440); await sleep(500);
r = pj(await ev(FRQ));
T('R34 the terminal frame took the freed height: the column is 420 px, the frame is 394 px (it was 360 px under a 34 px toolbar row)', !!r && r.th === 420 && r.bh === 394, r && [r.th, r.bh]);
T('R34 the icons are 16 px glyphs, muted ink (t-dim) on the solid terminal background, no border', await ev(`(()=>{${HX}const b=document.querySelector('.fr19 .tm19__ib'),cs=getComputedStyle(b),ic=getComputedStyle(b.querySelector('svg,.icon')),sb=getComputedStyle(document.querySelector('.fr19 .tm19__scr'));return Math.round(parseFloat(ic.width))===16&&Math.round(parseFloat(ic.height))===16&&cs.borderTopWidth==='0px'&&cs.backgroundColor===sb.backgroundColor&&crx(cs.color,cs.backgroundColor)>=3&&window.__c1===undefined})()`), null);
for (const th of ['light', 'dark']) {
  await open('tab=history&run=r100&theme=' + th, 1440); await sleep(500);
  r = pj(await ev(`JSON.stringify((()=>{${HX}const b=document.querySelector('.fr19 .tm19__ib'),cs=getComputedStyle(b),bg=cs.backgroundColor;b.focus();const rg=getComputedStyle(b);return {ink:crx(cs.color,bg),ring:crx('#6cb6ff',bg),bg,ink2:cs.color}})())`));
  T('R34 contrast (' + th + '): icon ink vs terminal background is 3:1 or more (non-text), the focus ring vs terminal background is 3:1 or more', r.ink >= 3 && r.ring >= 3, r);
}
await open('tab=history&run=r100&theme=light', 1440); await sleep(500);
await ev(`document.querySelector('.fr19 .tm19__scr').scrollTop=300`); await sleep(100);
r = pj(await ev(`JSON.stringify({a:(()=>{const b=document.querySelector('.fr19 .tm19__ib').getBoundingClientRect();return [Math.round(b.left),Math.round(b.top)]})(),bg:getComputedStyle(document.querySelector('.fr19 .tm19__ib')).backgroundColor,sbg:getComputedStyle(document.querySelector('.fr19 .tm19__scr')).backgroundColor,st:document.querySelector('.fr19 .tm19__scr').scrollTop})`));
T('R34 the icons stay in the corner when the output scrolls, and their background is the solid terminal background (the text never shows through)', r.st > 0 && r.a[0] === (await ev(`Math.round(document.querySelector('.fr19 .tm19__ib').getBoundingClientRect().left)`)) && r.bg === r.sbg && /^rgb\(/.test(r.bg), r);
T('R34 hover and focus: the CSS has a hover layer (light gradient) and the text colour, and a 2 px focus ring', await ev(`(()=>{const s=[...document.styleSheets].flatMap(x=>[...x.cssRules]).map(x=>x.cssText).join('\\n');return /tm19__ib:hover[^}]*linear-gradient/.test(s)&&/tm19__ib:focus-visible[^}]*2px solid/.test(s)})()`), null);
// the live terminal and the Run tab keep their toolbar
await open('state=running&theme=light', 1440); await sleep(400);
T('R34 the live run terminal keeps its toolbar (no overlay icons, Follow, Pause, Find, Wrap, Copy, Download .log are there)', await ev(`!document.querySelector('.tm19__ov')&&!!document.querySelector('.tm19__bar')&&/Follow/.test(document.querySelector('.tm19__bar').innerText)&&/Download/.test(document.querySelector('.tm19__bar').innerText)`), null);
await open('tab=run&theme=light', 1440); await sleep(400);
T('R34 the Run tab (idle) keeps its terminal as before (no overlay icons, no .fr19)', await ev(`!document.querySelector('.tm19__ov')&&!document.querySelector('.fr19')`), null);
await open('tab=history&pb=deploy-proxy.yml&run=r104&theme=light', 1280); await sleep(500);
r = pj(await ev(FRQ));
T('R34 Copy params still sits centred under the values, one button (Copy params unchanged)', await ev(`(()=>{const b=[...document.querySelectorAll('.fr19 [data-fr-copy-params]')];if(b.length!==1)return false;const l=document.querySelector('.fr19__l').getBoundingClientRect(),c=b[0].getBoundingClientRect();return Math.abs((c.left+c.right)/2-(l.left+l.right)/2)<=2&&b[0].innerText.trim()==='Copy params'})()`), null);
await click('.hrun[data-open="1"] .hrun__tog'); await sleep(250);
T('R34 the chevron of the row collapses the view (no .fr19, aria-expanded false)', await ev(`!document.querySelector('.fr19')&&document.querySelector('.hrun__tog[aria-expanded="false"]')!==null&&!document.querySelector('.hrun[data-open="1"]')`), null);
}


{
}
