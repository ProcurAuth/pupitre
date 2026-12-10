// SPDX-License-Identifier: MIT OR Apache-2.0
// The state in the address. Group: F0 (see sections.json).
// The checks come from the behaviour tests of the first design. Their logic is unchanged.
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import { shared } from './common.mjs';

export default async function (h) {
  const { send, ev, sleep, pj, T, open, openH, key, press, click, mouse, center, pill, q1, FP, CHIPTXT, errs, html } = h;
  const { phone, DET, JV, EJ, DEE, MC, RGB, CMD, ARGV, PYRT, inp, hostCheck, untick, TOP, FRQ } = shared(h);
  let r;
// ---- no user management
await open('theme=light&role=carol&who=bruno');
// 12.19: role and who are unknown parameters. The address gives the Not found view, and the page has no user control. (The check of the mockup
// read Apply and Check on a page with these parameters. The page has no Apply there, and the check passed on a thrown error.)
T('no user management: the parameters role= and who= are unknown (12.19): the Not found view shows, and no user control exists', await ev(`/Not found\\./.test(document.body.innerText)&&!document.querySelector('#user-btn')&&!document.querySelector('#btn-apply')`), await ev(`document.body.innerText.slice(0,80)`));
for (const q of ['tab=run', 'tab=history&pb=deploy-mailer.yml', 'tab=hosts', 'tab=details', 'state=running', 'state=failed']) {
  await open(q + '&theme=light');
  const t = await ev(`document.body.innerText + ' ' + [...document.querySelectorAll('[title],[aria-label]')].map(e=>(e.title||'')+' '+(e.getAttribute('aria-label')||'')).join(' ')`);
  T('no person name, role or "read-only user" on ' + q, !/\b(alice|bruno|carol|admin|operator|read-only user|Notify me)\b/i.test(t) && !/ by [a-z]+\b/.test(t.replace(/ by (the|a|an|this|default|host|hosts)\b/g, '')), (t.match(/\b(alice|bruno|carol|admin|operator|read-only user|Notify me)\b/i) || t.replace(/ by (the|a|an|this|default|host|hosts)\b/g, '').match(/.{0,30} by [a-z]+\b/) || [])[0]);
}
await open('tab=run&theme=light');
const words = await ev(`document.getElementById('app-main').innerText.trim().split(/\\s+/).length`);
T('Run idle: visible words under 150 (' + words + ')', words < 150, words);

}
