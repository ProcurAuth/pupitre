// SPDX-License-Identifier: MIT OR Apache-2.0
// The Check and Apply popups. Group: F3 (see sections.json).
// The checks come from the behaviour tests of the first design. Their logic is unchanged.
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import { shared } from './common.mjs';
import { waitFor } from './f2_util.mjs';
import { f3, PB, makeRun, setOutcome, waitEnded } from './run_util.mjs';

export default async function (h) {
  const { send, ev, sleep, pj, key, press, click, mouse, center, pill, q1, FP, CHIPTXT, errs, html } = h;
  const { phone, DET, JV, EJ, DEE, MC, RGB, CMD, ARGV, PYRT, inp, hostCheck, untick, TOP, FRQ } = shared(h);
  const { open, openH, T } = f3(h);
  let r;
// ---- F3 checks on the real model: the Apply popup of a pair with no SSH host
await open('inv=staging&pb=playbooks/job/update-job.yml&tab=run&theme=light');
await sleep(500);
await click('#btn-apply'); await sleep(250);
r = pj(await ev(`(()=>{const d=document.querySelector('[role=dialog]');if(!d)return JSON.stringify({});return JSON.stringify({txt:d.innerText.replace(/\\s+/g,' '),btns:[...d.querySelectorAll('.dlg__f button')].map(b=>b.textContent.trim())})})()`));
T('Apply always opens the popup: playbook, inventory, hosts and the parameters that have a value; Cancel and Apply', /Playbook playbooks\/job\/update-job\.yml/.test(r.txt || '') && /Inventory staging/.test(r.txt) && /Hosts \(1\) job-stg-01/.test(r.txt) && /job_image = registry\.example\.test\/job/.test(r.txt) && !/job_commit/.test(r.txt) && JSON.stringify(r.btns) === '["Cancel","Apply"]', r);
await key('Escape'); await sleep(150);
T('Escape closes the popup and the focus goes back to Apply', await ev(`!document.querySelector('[role=dialog]')&&document.activeElement.id==='btn-apply'`), null);
await click('#btn-apply'); await sleep(200); await click('#confirm-run'); await sleep(1500);
T('Apply in the popup starts the run: the popup closes, the panel shows the run, Stop replaces the buttons', await ev(`!document.querySelector('[role=dialog]')&&/^Apply/.test(document.querySelector('.rp19__h').innerText)&&!!document.querySelector('.acts .btn--danger')`), await ev(`document.querySelector('.acts').innerText`));
await click('.acts .btn--danger'); await sleep(1500);
// ---- Apply popup
await open('theme=light');
await click('#btn-apply'); await sleep(200);
r = pj(await ev(`(()=>{const d=document.querySelector('[role=dialog]');if(!d)return JSON.stringify({});return JSON.stringify({txt:d.innerText.replace(/\\s+/g,' '),btns:[...d.querySelectorAll('.dlg__f button')].map(b=>b.textContent.trim())})})()`));
T('Apply opens a popup with playbook, inventory, hosts and parameters', r.txt && /update-job\.yml/.test(r.txt) && /Inventory production/.test(r.txt) && /job-eu-01/.test(r.txt) && /job-us-01/.test(r.txt) && /job_image = registry\.example\.test\/job/.test(r.txt) && /restart = true/.test(r.txt), r);
T('popup parameters: only the ones with a value (job_commit and job_note are empty and absent)', r.txt && !/job_commit|job_note/.test(r.txt), r.txt);
T('popup has two buttons: Cancel, Apply', JSON.stringify(r.btns) === '["Cancel","Apply"]', r.btns);
// focus trap: Tab many times, focus stays inside
let inside = true;
for (let i = 0; i < 6; i++) { await key('Tab'); inside = inside && await ev(`!!document.activeElement.closest('[role=dialog]')`); }
T('popup traps focus (6 Tab presses stay inside)', inside, await ev(`document.activeElement.outerHTML.slice(0,60)`));
await key('Escape'); await sleep(150);
T('Escape closes the popup and focus returns to Apply', await ev(`!document.querySelector('[role=dialog]')&&document.activeElement.id==='btn-apply'`), await ev(`document.activeElement.outerHTML.slice(0,60)`));
await click('#btn-apply'); await sleep(150);
// The popup must be open before Cancel: a page that cannot open it has nothing to close, and that is a failure.
const openBefore = await ev(`!!document.querySelector('[role=dialog]')`);
await ev(`[...document.querySelectorAll('.dlg__f button')].find(b=>b.textContent==='Cancel')?.click()`); await sleep(100);
T('Cancel closes the popup and starts no run', openBefore === true && await ev(`!document.querySelector('[role=dialog]')&&!document.querySelector('.acts .btn--danger')`), { openBefore });
// Check opens a small popup with the key block only
await click('#btn-check'); await sleep(250);
T('Check opens a small popup with the key block only (no hosts or parameters list)', await ev(`(()=>{const d=document.querySelector('[role=dialog]');return !!d&&/^Check/.test(d.innerText)&&!!d.querySelector('.kb')&&!/Parameters|Hosts/.test(d.innerText)})()`), await ev(`(document.querySelector('[role=dialog]')||{innerText:'none'}).innerText`));
await FP(); await click('#confirm-run'); await waitFor(h, `!document.querySelector('[role=dialog]')`, 20000); await sleep(150);
T('Run in the Check popup starts a run; Stop replaces the two buttons', await ev(`!document.querySelector('[role=dialog]')&&document.querySelectorAll('.acts .btn:not(.btn--hosts)').length===1&&document.querySelector('.acts .btn:not(.btn--hosts)').textContent.trim()==='Stop'`), await ev(`document.querySelector('.acts').innerText`));
await click('.acts .btn--danger'); await sleep(200);
T('Stop ends the live run and gives Check and Apply back', await ev(`document.querySelectorAll('.acts .btn:not(.btn--hosts)').length===2&&!document.querySelector('.rp19 [data-signer=ok]')`), await ev(`document.querySelector('.acts').innerText`));
// Apply popup then Apply starts a run
await click('#btn-apply'); await sleep(150); await FP(); await click('#confirm-run'); await waitFor(h, `!document.querySelector('[role=dialog]')`, 20000); await sleep(150);
T('Apply in the popup starts a live run (Stop shown)', await ev(`!document.querySelector('[role=dialog]')&&document.querySelector('.acts .btn:not(.btn--hosts)').textContent.trim()==='Stop'&&!!document.querySelector('.rp19 [data-signer=ok]')`), null);
// The run holds a guard on close (11.13). Stop it, so that the next page load meets no prompt.
await click('.acts .btn--danger'); await sleep(400);
// Apply never needs a Check
await open('theme=light');
T('Apply is enabled with no prior Check and no edit', await ev(`${q1('#btn-apply')}.getAttribute('aria-disabled')!=='true'`), null);

// ---- conflict line
// The running run of the seed holds proxy-us-01 (render-config). Another playbook of the pair list shows the busy line (12.9).
// deploy-proxy has refused files in this seed, which turn Apply off, so the check uses rotate-logs.
await open('pb=rotate-logs.yml&hosts=proxy-us-01,proxy-eu-01&theme=light');
await click('#btn-apply'); await sleep(300);
T('popup of Apply with a busy host: one red line and Apply disabled', await ev(`(()=>{const d=document.querySelector('[role=dialog]');return !!d&&/A run is already running on proxy-us-01/.test(d.innerText)&&d.querySelector('#confirm-run').getAttribute('aria-disabled')==='true'&&[...d.querySelectorAll('.bad')].filter(x=>!x.hidden).length===1})()`), await ev(`(document.querySelector('[role=dialog]')||{innerText:'none'}).innerText`));

// ---- 12.9: the row `Parameters` shows `none` when no Run variable has a value, and the code `file_refused` gives its line with the link `Rules`
await open('inv=production&pb=playbooks/ops/cron-restart.yml&tab=run&theme=light');
await sleep(500);
for (const name of ['cron_schedule', 'cron_user']) {
  await ev(`(()=>{const f=document.querySelector('input[aria-label=${name}]');f.focus();f.value='';f.dispatchEvent(new Event('input',{bubbles:true}));f.dispatchEvent(new Event('change',{bubbles:true}))})()`); await sleep(150);
}
await click('#btn-apply'); await sleep(300);
r = pj(await ev(`(()=>{const d=document.querySelector('[role=dialog]');const kv=d?[...d.querySelectorAll('.kv')].find(x=>/^Parameters/.test(x.innerText)):null;return JSON.stringify({row:kv?kv.innerText.replace(/\\s+/g,' ').trim():null})})()`));
T('12.9 the row Parameters shows "none" when no Run variable has a value', r.row === 'Parameters none', r);
await key('Escape'); await sleep(150);
await open('inv=staging&pb=playbooks/job/update-job.yml&tab=run&theme=light');
await waitFor(h, `document.querySelector('#btn-apply')&&!document.querySelector('#btn-apply').disabled`, 4000);
await click('#btn-apply');
await waitFor(h, `!!document.querySelector('#confirm-run')&&document.querySelector('#confirm-run').getAttribute('aria-disabled')!=='true'`, 4000);
// The popup is open. Another writer then makes a used file refused (the rule A2), so the server refuses the run.
await ev(`fetch('api/files?path=playbooks/job/update-job.yml').then(x=>x.json()).then(f=>fetch('api/files?path=playbooks/job/update-job.yml',{method:'PUT',headers:{'content-type':'application/json','if-match':'"'+f.etag+'"'},body:JSON.stringify({text:f.text+'  tasks:\\n    - name: x\\n      local_action: command true\\n'})}).then(x=>x.status))`);
await click('#confirm-run');
await waitFor(h, `!!document.querySelector('[role=dialog] [data-refusal]')`, 4000);
r = pj(await ev(`(()=>{const d=document.querySelector('[role=dialog]');const l=d?d.querySelector('[data-refusal]'):null;const a=l?l.querySelector('a'):null;return JSON.stringify({open:!!d,text:l?l.textContent.replace(/\\s+/g,' ').trim():null,link:a?a.textContent:null})})()`));
T('12.9 the code file_refused: the popup stays open with the line "A file that this run reads is refused." and the link Rules', r.open && r.text === 'A file that this run reads is refused. Rules' && r.link === 'Rules', r);
await key('Escape'); await sleep(150);

}
