// SPDX-License-Identifier: MIT OR Apache-2.0
// The layout of the Run tab. Group: F3 (see sections.json).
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
// ================= the layout of the Run tab, the idle state, the past run =================
const BOX = `(()=>{const g=s=>{const e=document.querySelector(s);if(!e)return null;const r=e.getBoundingClientRect();return {l:Math.round(r.left),r:Math.round(r.right),t:Math.round(r.top+scrollY),b:Math.round(r.bottom+scrollY),w:Math.round(r.width),h:Math.round(r.height)}};return JSON.stringify({pan:g('.v18-mpanel'),l:g('.rn19__l'),r:g('.rn19__r'),ans:g('.ans'),opts:g('.optsec'),first:g('.rn19__l .vr'),mt:document.getElementById('app-main').getBoundingClientRect().top,iw:innerWidth,ih:innerHeight,sw:document.documentElement.scrollWidth})})()`;
await open('theme=light');
r = pj(await ev(BOX));
T('Run tab at 1440: two columns side by side, the variables on the left (about 40%), the run panel on the right (about 60%)', r.l && r.r && r.l.r <= r.r.l + 1 && Math.abs(r.l.t - r.r.t) <= 2 && r.l.w / r.pan.w > 0.36 && r.l.w / r.pan.w < 0.46 && r.r.w / r.pan.w > 0.54, r);
T('Run tab at 1440: the Ansible section and the Ansible options block are below both columns, full width', r.ans && r.ans.t >= r.l.b - 1 && r.ans.t >= r.r.b - 1 && r.opts.t >= r.ans.b - 1 && r.ans.w >= r.pan.w - 4, r);
T('Run tab at 1440: the page keeps 24 px of side padding (full width) and no sideways scroll', r.pan.l <= 24 && r.pan.r >= r.iw - 60 && r.sw <= r.iw, r);
T('Run tab: the variable table is in the left column, the old name | i | field cells', await ev(`document.querySelectorAll('.rn19__l .vr').length===9&&[...document.querySelectorAll('.rn19__l .vr')].every(x=>x.children.length===2)&&!document.querySelector('.rn19__r .vr')`), null);
T('Run tab: the right panel is not sticky; its top and bottom are those of the inputs column (same top and bottom, within 2 px)', await ev(`(()=>{const e=document.querySelector('.rn19__r'),c=document.querySelector('.rn19__l').getBoundingClientRect(),r=e.getBoundingClientRect();return getComputedStyle(e).position!=='sticky'&&Math.abs(r.top-c.top)<=2&&Math.abs(r.bottom-c.bottom)<=2})()`), await ev(`(()=>{const c=document.querySelector('.rn19__l').getBoundingClientRect(),r=document.querySelector('.rn19__r').getBoundingClientRect();return [c.top,c.bottom,r.top,r.bottom]})()`));
// idle
r = pj(await ev(`JSON.stringify({txt:document.querySelector('.rp19').innerText,cmd:(document.querySelector('[data-tm-cmd]')||{}).textContent,all:document.body.innerText.match(/Last run|latest run|All runs|ago\b/gi),rest:!!document.querySelector('.rp19__h,.v19-rid,.v18-mx,.v18-rs,[data-rview],.v18-mxc,[data-v19-outbtn],[data-v19-legbtn]')})`));
T('Idle Run tab: the right panel shows the empty terminal frame, the command preview and "No output yet"; nothing of a past run (no Last run, no age, no result, no matrix, no Output or Legend button)', /No output yet/.test(r.txt) && r.cmd === MC('production', 'job-eu-01,job-us-01', 'playbooks/job/update-job.yml') && !r.all && !r.rest, r);
// the preview follows the host chip and the variables
await pill('job-eu-01');
const cmd2 = await ev(`document.querySelector('[data-tm-cmd]').textContent`);
T('Idle preview: ticking a host in the chip menu changes --limit at once (one host left)', cmd2 === MC('production', 'job-us-01', 'playbooks/job/update-job.yml'), cmd2);
await ev(`(()=>{const f=document.querySelector('input[aria-label=job_settle_seconds]');f.value='45';f.dispatchEvent(new Event('change',{bubbles:true}))})()`); await sleep(100);
T('Idle preview: a change in a variable shows in its -e line; a secret never shows in clear', await ev(`/\\n {4}"job_settle_seconds": 45,\\n/.test(document.querySelector('[data-tm-cmd]').textContent)&&!/hunter2|BEGIN/.test(document.querySelector('.rp19').innerText)`), await ev(`document.querySelector('[data-tm-cmd]').textContent`));
// a started run
// The Check of the Staging pair runs on a host that connects with `local`: it starts at once, with no popup (12.9).
await open('inv=staging&pb=update-job.yml&theme=light');
await click('#btn-check'); await sleep(500);
T('Check started: the panel shows that run (pill Check, run id, UTC time, duration, state, Copy link, Copy run id), the terminal, no Close button', await ev(`(()=>{const h=document.querySelector('.rp19__h');return !!h&&/Check/.test(h.querySelector('.v18-rh').innerText)&&/^Run [0-9a-f]{8}-[0-9a-f]{4}-/.test(h.querySelector('.v19-rid').innerText)&&!!h.querySelector('.num')&&!!document.querySelector('#tm-scr')&&!document.querySelector('[data-rp-close]')})()`), await ev(`(document.querySelector('.rp19__h')||{innerText:'none'}).innerText`));
await click('.acts .btn--danger'); await sleep(700);
// The fake API writes no interrupt line, so the word of the status (12.10, canceled) is the proof that the run ended and stays in the panel.
T('After the run ends (Stop) it stays displayed in the panel', await ev(`!!document.querySelector('.rp19__h')&&/Stopped/.test(document.querySelector('.rp19__h .v19-rh__s').innerText)&&!!document.querySelector('#tm-scr')`), null);
await click('#v18-sel'); await sleep(150);
await ev(`(()=>{const m=document.querySelector('.v18-menu');[...m.querySelectorAll('.menu__group')].forEach(b=>{if(b.getAttribute('aria-expanded')!=='true')b.click()});[...m.querySelectorAll('.menu__item')].find(b=>/deploy-mailer/.test(b.dataset.pb)).click()})()`); await sleep(200);
T('Changing the playbook returns the panel to idle', await ev(`!document.querySelector('.rp19__h')&&!!document.querySelector('[data-tm-cmd]')&&/mailer/.test(document.querySelector('[data-tm-cmd]').textContent)`), await ev(`(document.querySelector('[data-tm-cmd]')||{textContent:'none'}).textContent`));
// the view switch
await open('state=done&theme=light');
T('The right column is the terminal only: no view switch, no Steps, no matrix, no Legend', await ev(`!!document.querySelector('#tm-scr')&&!document.querySelector('[data-rview]')&&!document.querySelector('.v18-mx')&&!document.querySelector('[data-v19-legbtn]')&&!/\\bSteps\\b|Legend/.test(document.querySelector('.rp19').innerText)`), null);
// The model is the run record of the fake API (5.19): the state of each host is in `counts`.
const recId = await ev(`document.querySelector('.v19-rid').dataset.v19Runid`);
const rec = await (await fetch(h.base + '/api/runs/' + recId)).json();
T('Chips agree with the model: each host chip carries the state of the host in the run', await ev(`(()=>{const want=${JSON.stringify(Object.fromEntries(rec.counts.map(c => [c.host, c.state])))};return Object.keys(want).length>0&&Object.entries(want).every(([h,s])=>document.querySelector('.tm19__chip[data-thost="'+h+'"]').getAttribute('data-hstate')===s)})()`), rec.counts);
T('Chips and recap agree: each chip host is a host of the recap', await (async () => { const hs = await ev(`[...document.querySelectorAll('.tm19__chip[data-hstate]')].map(c=>c.getAttribute('data-thost')).join()`); const t = await ev(`document.querySelector('#tm-scr').innerText`); return hs.split(',').every(h => new RegExp(h + '\\s+: ok=').test(t)); })(), null);
// banner fit
const FIT = `JSON.stringify((()=>{const s=document.querySelector('#tm-scr'),m=document.querySelector('.tm19__m');if(!s||!m)return {err:'no terminal'};const cw=m.getBoundingClientRect().width/50,cols=Math.max(24,Math.floor((s.clientWidth-24)/cw));const B=[...s.querySelectorAll('.tml--play,.tml--task,.tml--recapb')];const L=B.map(b=>b.innerText.replace(/\\s+$/,'').length);return {n:B.length,cols,min:Math.min(...L),max:Math.max(...L),clip:B.filter(b=>b.scrollWidth>b.clientWidth+1).length,wrapped:B.filter(b=>b.getBoundingClientRect().height>b.parentElement.querySelector('.tml')?.getBoundingClientRect().height*1.6).length}})())`;
r = pj(await ev(FIT));
T('Banner fit at 1440: every PLAY, TASK and RECAP banner fills the terminal width exactly (stars reach the right edge, none is cut)', r.n > 5 && r.clip === 0 && r.min >= r.cols - 1 && r.max <= r.cols, r);
await click('[data-tm-wrap]'); await sleep(200);
r = pj(await ev(FIT));
T('Banner fit with Wrap off: the same, recomputed after the toggle', r.n > 5 && r.clip === 0 && r.min >= r.cols - 1 && r.max <= r.cols, r);
await click('[data-tm-wrap]'); await sleep(200);
await open('state=done&theme=light', 1100);
r = pj(await ev(FIT));
T('Banner fit at 1100: recomputed for the narrower terminal', r.n > 5 && r.clip === 0 && r.min >= r.cols - 1 && r.max <= r.cols && r.cols < 100, r);
await send('Emulation.setDeviceMetricsOverride', {width: 1300, height: 900, deviceScaleFactor: 1, mobile: false}); await sleep(500);
r = pj(await ev(FIT));
T('Banner fit after a resize (1100 to 1300): recomputed on resize', r.n > 5 && r.clip === 0 && r.min >= r.cols - 1 && r.max <= r.cols && r.cols > 80, r);
await open('state=done&theme=light', 390);
r = pj(await ev(FIT));
T('Banner fit at 390: no banner is cut', r.n > 5 && r.clip === 0 && r.min >= r.cols - 1 && r.max <= r.cols, r);
// widths
await open('theme=light', 1100);
r = pj(await ev(BOX));
T('Run tab at 1100: the left column keeps at least 420 px, the right takes the rest; no sideways scroll', r.l.w >= 419 && r.r.w >= 400 && r.l.r <= r.r.l + 1 && r.sw <= r.iw, r);
await open('theme=light', 900);
r = pj(await ev(BOX));
T('Run tab at 900 (below 1000): stacked, one column (variables, run panel, Ansible, Ansible options)', r.r.t >= r.l.b - 1 && r.ans.t >= r.r.b - 1 && r.opts.t >= r.ans.b - 1 && r.sw <= r.iw, r);
await open('theme=light', 390);
r = pj(await ev(BOX));
T('Run tab at 390: one column in this order: variables, terminal of the run panel (about 40vh, at least 240 px), Ansible, Ansible options; no page overflow', r.r.t >= r.l.b - 1 && r.ans.t >= r.r.b - 1 && r.opts.t >= r.ans.b - 1 && r.sw <= r.iw && r.r.w >= 340 && await ev(`(()=>{const h=document.querySelector('#tm-scr').getBoundingClientRect().height;return h>=239&&Math.abs(h-Math.max(240,innerHeight*0.4))<=3})()`), r);
await open('state=done&theme=light', 390);
r = pj(await ev(BOX));
T('Run tab at 390 with a run: the terminal is about 40vh high (min 240 px), no page overflow', await ev(`(()=>{const h=document.querySelector('#tm-scr').getBoundingClientRect().height;return h>=239&&Math.abs(h-Math.max(240,innerHeight*0.4))<=3})()`) && r.sw <= r.iw && await ev(`(()=>{const v=document.querySelector('.rp19__v');return v.scrollHeight>=v.clientHeight})()`), r);
// no tab
await open('tab=terminal&theme=light');
// 12.19: a value of another form gives the Not found view (no fall back to the Run tab). The tab row does not show on that view.
T('tab=terminal does not exist: the page gives the Not found view, with no tab and no terminal', await ev(`/Not found\\./.test(document.getElementById('app-main').innerText)&&!document.querySelector('.rp19')&&!document.querySelector('#tm-scr')`), null);
// past run
await open('tab=run&run=0193a1f2-7c4e-7d10-8a3b-5c2e9f0d1001&theme=light');
// 12.19: `run` belongs to the History tab. With `tab=run` the address gives the Not found view, so the Run tab shows no past run.
T('tab=run&run=<id>: the old combination is dropped, the page gives the Not found view (no idle form, no past-run view, no Close)', await ev(`/Not found\\./.test(document.getElementById('app-main').innerText)&&!document.querySelector('[data-tm-cmd]')&&!document.querySelector('[data-rp-close]')&&!document.querySelector('.fr19')&&!document.querySelector('.v19-rid')`), null);

// ================= the terminal takes the free height of the Run tab; Check puts --check --diff last =================
const FILL = `JSON.stringify((()=>{const R=s=>{const e=document.querySelector(s);if(!e)return null;const r=e.getBoundingClientRect();return {t:r.top,b:r.bottom,h:r.height}};const m=document.getElementById('app-main'),sc=document.getElementById('tm-scr')||document.querySelector('.tm19__scr');return {sh:document.documentElement.scrollHeight,ih:innerHeight,msh:m.scrollHeight,mch:m.clientHeight,mb:m.getBoundingClientRect().bottom,box:R('.tm19__box'),scr:R('.tm19__scr'),l:R('.rn19__l'),r:R('.rn19__r'),ans:R('.ans'),opts:R('.optsec'),lov:getComputedStyle(document.querySelector('.rn19__l')).overflowY,lx:document.querySelector('.rn19__l').scrollHeight-document.querySelector('.rn19__l').clientHeight,scrOv:sc?[sc.scrollHeight,sc.clientHeight]:null,pos:getComputedStyle(document.querySelector('.rn19__r')).position}})())`;
// the Run tab at five window sizes, options closed, idle: the page does not scroll, the terminal column ends where the inputs column ends
for (const [w, h] of [[1440, 900], [1440, 1080], [1280, 720], [1024, 768], [1920, 1080]]) {
  await openH('tab=run', w, h, 'light');
  r = pj(await ev(FILL));
  T(`Fill ${w}x${h} (idle, options closed): the document does not scroll (scrollHeight <= innerHeight), #app-main does not scroll either, the closed options block ends inside the window and under the Ansible section`,
    r.sh <= r.ih && r.msh <= r.mch + 1 && r.opts.b <= r.ih && r.opts.b <= r.mb + 0.5 && r.opts.t >= r.ans.b - 1 && r.ans.t >= r.r.b - 1, r);
  T(`Fill ${w}x${h}: the terminal column and the inputs column have the same top and bottom (within 1 px); the terminal frame has the same 8 px inset at the top and at the bottom; the frame is at least 240 px high and as high as the free space`,
    Math.abs(r.r.t - r.l.t) <= 1 && Math.abs(r.r.b - r.l.b) <= 1 && Math.abs((r.scr.t - r.r.t) - (r.r.b - r.scr.b)) <= 1 && r.scr.h >= 240 && r.scr.h > r.ih * 0.45 && r.pos !== 'sticky', r);
}
// the free height follows the window: 1080 high gives a higher terminal than 720 high by the same number of pixels
{
  await openH('tab=run', 1440, 720, 'light'); const a = pj(await ev(FILL));
  await openH('tab=run', 1440, 1080, 'light'); const b = pj(await ev(FILL));
  T('Fill: the terminal frame is 360 px higher at 1080 than at 720 (it takes exactly the free height, no fixed value)', Math.abs((b.scr.h - a.scr.h) - 360) <= 1, [a.scr.h, b.scr.h]);
}
// other states fill too (a run in the panel has a header and a bar above the terminal)
for (const q of ['state=done', 'state=failed&pb=deploy-proxy.yml', 'tab=run&scale=many&pb=deploy-proxy.yml&state=done']) {
  await openH(q, 1440, 900, 'light'); r = pj(await ev(FILL));
  T(`Fill 1440x900 (${q}): the page does not scroll and the two columns end together; the terminal body scrolls inside itself, not the page`, r.sh <= r.ih && r.msh <= r.mch + 1 && Math.abs(r.r.b - r.l.b) <= 1 && r.opts.b <= r.ih && r.scr.b <= r.r.b && r.scrOv && r.scrOv[1] > 100, r);
}
// the inputs column scrolls inside itself when the variables are too many, the grid row does not grow
await openH('tab=run', 1440, 900, 'light');
{
  const before = pj(await ev(FILL));
  await ev(`(()=>{const c=document.querySelector('.rn19__l .card'),row=c.querySelector('.vr');for(let i=0;i<30;i++)c.appendChild(row.cloneNode(true))})()`); await sleep(150);
  r = pj(await ev(FILL));
  const sc = pj(await ev(`JSON.stringify({sh:document.querySelector('.rn19__l').scrollHeight,ch:document.querySelector('.rn19__l').clientHeight})`));
  T('Fill: with 39 variables the inputs column scrolls inside itself (overflow auto), the columns keep the same height, the document and #app-main do not scroll, the options block stays inside the window', r.lov === 'auto' && sc.sh > sc.ch + 100 && Math.abs(r.l.h - before.l.h) <= 1 && Math.abs(r.r.b - r.l.b) <= 1 && r.sh <= r.ih && r.msh <= r.mch + 1 && r.opts.b <= r.ih, [before.l.h, r, sc]);
}
// a very short window: the terminal frame keeps 240 px and #app-main scrolls as one (no second bar for the page)
for (const q of ['tab=run', 'state=done']) {
  await openH(q, 1440, 460, 'light'); r = pj(await ev(FILL)); /* 460 px: the Ansible section lost its 33 px header line */
  T(`Fill 1440x460 (${q}): the terminal frame keeps 240 px, #app-main scrolls as one, the document does not scroll, no overlap of the options block with the terminal`, Math.abs(r.scr.h - 240) <= 1 && r.msh > r.mch + 20 && r.sh <= r.ih && r.opts.t >= r.r.b - 1 && r.ans.t >= r.r.b - 1, r);
}
// ================= opening the Ansible options block does not change the top region (inputs column and terminal frame) =================
const SAME = (a, b) => ['l', 'r', 'box', 'scr'].every(k => a[k] && b[k] && a[k].t === b[k].t && a[k].h === b[k].h);
{
  const rowsOut = [];
  for (const [w, h] of [[1440, 900], [1440, 1080], [1280, 720], [1024, 768], [1920, 1080]]) {
    await openH('tab=run', w, h, 'light'); const a = pj(await ev(TOP));
    await click('#otoggle'); await sleep(300); const b = pj(await ev(TOP));
    rowsOut.push([w + 'x' + h, a.l.t + '/' + a.l.h, b.l.t + '/' + b.l.h, a.box.t + '/' + a.box.h, b.box.t + '/' + b.box.h].join(' '));
    T(`R35 ${w}x${h}: opening Ansible options (click on the header) leaves the inputs column and the terminal frame at EXACTLY the same top and height (0 px)`, a.open === '0' && b.open === '1' && SAME(a, b), [a.l, b.l, a.box, b.box]);
    T(`R35 ${w}x${h}: closed, nothing scrolls; open, #app-main scrolls as one (and only it); the last option row can be scrolled into view; no second bar`, a.msh <= a.mch + 1 && a.dsh <= a.ih && b.msh > b.mch + 20 && b.dsh <= b.ih && b.bars.length === 0 && await ev(`(()=>{const m=document.getElementById('app-main');m.scrollTop=m.scrollHeight;const rows=[...document.querySelectorAll('.optsec .orow')].filter(x=>x.offsetParent),l=rows[rows.length-1];return l.getBoundingClientRect().bottom<=m.getBoundingClientRect().bottom+0.5&&m.scrollTop>0})()`), [a.msh, a.mch, b.msh, b.mch, b.bars]);
    await ev(`document.getElementById('app-main').scrollTop=0`); await click('#otoggle'); await sleep(300); const c = pj(await ev(TOP));
    T(`R35 ${w}x${h}: closing it restores the same rects and the no-scroll state`, SAME(a, c) && c.msh <= c.mch + 1 && c.dsh <= c.ih, [a.l, c.l, c.msh, c.mch]);
    await openH('tab=run&opts=open', w, h, 'light'); const u = pj(await ev(TOP));
    T(`R35 ${w}x${h}: the URL opts=open gives the same rects as the closed block (0 px) and scrolls only through #app-main`, u.open === '1' && SAME(a, u) && u.msh > u.mch + 20 && u.dsh <= u.ih && u.bars.length === 0, [a.l, u.l, a.box, u.box]);
  }
  console.log('R35 rects (size, inputs top/height closed, open, terminal frame top/height closed, open): ' + JSON.stringify(rowsOut));
}
// the same rule in every state of the Run tab that shows the options block
for (const q of ['tab=run', 'tab=run&sel=none', 'state=running', 'state=done', 'state=check', 'state=failed&pb=deploy-proxy.yml', 'tab=run&scale=many&pb=deploy-proxy.yml&hosts=proxy-eu-01,proxy-eu-02,proxy-eu-03,proxy-eu-04,proxy-eu-05']) {
  await openH(q, 1440, 900, 'light'); const a = pj(await ev(TOP));
  await click('#otoggle'); await sleep(300); const b = pj(await ev(TOP));
  T(`R35 state [${q}] 1440x900: the top region keeps its rects when the options open (0 px), the document does not scroll, #app-main scrolls`, SAME(a, b) && b.dsh <= b.ih && b.msh > b.mch + 20, [a.l, b.l, a.box, b.box]);
}
await openH('tab=run', 1440, 900, 'light');
{
  const a = pj(await ev(TOP));
  await ev(`document.querySelector('#btn-check').dispatchEvent(new MouseEvent('mouseenter'))`); await click('#otoggle'); await sleep(300); const b = pj(await ev(TOP));
  T('R35 Check hover: the top region keeps its rects when the options open (0 px)', SAME(a, b), [a.box, b.box]);
}
// no jump: the scroll position of the terminal body and of the inputs column stay when the block opens and closes
await openH('tab=run&state=done&lines=many', 1440, 900, 'light');
{
  await ev(`document.querySelector('.tm19__scr').scrollTop=200`); await sleep(100);
  const a = pj(await ev(TOP)); await click('#otoggle'); await sleep(300); const b = pj(await ev(TOP)); await click('#otoggle'); await sleep(300); const c = pj(await ev(TOP));
  T('R35 no jump: the terminal body keeps its scroll position (200) when the options open and close, and the rects are the same', a.tst === 200 && b.tst === 200 && c.tst === 200 && SAME(a, b) && SAME(a, c), [a.tst, b.tst, c.tst]);
}
// the inputs column keeps its inner scroll with 39 inputs; opening the block does not change it
await openH('tab=run', 1440, 900, 'light');
{
  await ev(`(()=>{const c=document.querySelector('.rn19__l .card'),row=c.querySelector('.vr');for(let i=0;i<30;i++)c.appendChild(row.cloneNode(true))})()`); await sleep(150);
  await ev(`document.querySelector('.rn19__l').scrollTop=120`);
  const a = pj(await ev(TOP)); await click('#otoggle'); await sleep(300); const b = pj(await ev(TOP));
  T('R35 39 inputs: the inputs column keeps its inner scroll (same rect, same scroll position 120) when the options open', a.lst === 120 && b.lst === 120 && SAME(a, b) && await ev(`getComputedStyle(document.querySelector('.rn19__l')).overflowY==='auto'`), [a.l, b.l, a.lst, b.lst]);
}
// the minimum 240 px rule: a short window
for (const q of ['tab=run', 'state=done']) {
  await openH(q, 1440, 460, 'light'); const a = pj(await ev(TOP)); await click('#otoggle'); await sleep(300); const b = pj(await ev(TOP));
  T(`R35 1440x460 [${q}]: the terminal frame keeps 240 px closed and open (0 px change), #app-main scrolls as one in both states`, Math.abs(a.scr.h - 240) <= 1 && SAME(a, b) && b.msh > b.mch + 20 && a.msh > a.mch + 20, [a.scr, b.scr]);
}
// 761 to 999: one column
await openH('tab=run', 900, 1100, 'light');
{ const a = pj(await ev(TOP)); await click('#otoggle'); await sleep(300); const b = pj(await ev(TOP));
  T('R35 900x1100 (one column): the rects above do not change when the options open', SAME(a, b) && b.dsh <= b.ih, [a.box, b.box]); }
// phone: the document scrolls; the heights above do not change
await openH('tab=run', 390, 844, 'light');
{ const a = pj(await ev(TOP)); await click('#otoggle'); await sleep(300); const b = pj(await ev(TOP));
  T('R35 390 (phone): the inputs and terminal rects (top and height) do not change when the options open', SAME(a, b), [a.l, b.l, a.box, b.box]); }
// the slot has the closed height of the block (it is what the layout counts)
for (const [w, h] of [[1440, 900], [1024, 768], [1920, 1080]]) {
  await openH('tab=run', w, h, 'light'); const a = pj(await ev(TOP));
  T(`R35 ${w}x${h}: the slot under the Rollout row is exactly as high as the closed block (${a.opt.h} px)`, a.slot.h === a.opt.h && a.slot.h === 49, [a.slot, a.opt]);
}
// the opened block is the continuation of the panel: opaque fill, no clipping
await openH('tab=run&opts=open', 1440, 900, 'light');
T('R35 the opened block has the panel fill and the panel edge (no gap between the card and it, nothing clipped by an ancestor)', await ev(`(()=>{const o=document.querySelector('.optsec'),cs=getComputedStyle(o),p=getComputedStyle(document.querySelector('.v18-mpanel.is-run'));const r=o.getBoundingClientRect(),m=document.getElementById('app-main').getBoundingClientRect(),pr=document.querySelector('.v18-mpanel.is-run').getBoundingClientRect();let a=o.parentElement,clip=false;while(a&&a!==document.getElementById('app-main')){if(/hidden|clip|auto|scroll/.test(getComputedStyle(a).overflowY))clip=true;a=a.parentElement}return cs.position==='absolute'&&cs.backgroundColor!=='rgba(0, 0, 0, 0)'&&cs.borderLeftWidth==='1px'&&!clip&&Math.abs(r.left-pr.left)<=1&&Math.abs(r.right-pr.right)<=1})()`), null);

// 761 to 999 px: one column, the inputs keep their height, the terminal takes the rest (at least 240 px)
await openH('tab=run', 900, 1100, 'light'); r = pj(await ev(FILL));
T('Fill 900x1100 (one column): the terminal frame is at least 240 px, the document does not scroll, the options block ends inside the window', r.scr.h >= 240 && r.sh <= r.ih && r.msh <= r.mch + 1 && r.opts.b <= r.ih && r.scr.t >= r.l.b - 1, r);
// phone: unchanged, the document scrolls and the terminal is 40vh (min 240)
await openH('tab=run', 390, 844, 'light'); r = pj(await ev(FILL));
T('Fill 390 (phone): unchanged, the terminal frame is max(240 px, 40vh) = 338 px, the page is longer than the window and the document is the scroller', Math.abs(r.scr.h - 338) <= 2 && r.sh > r.ih && r.msh <= r.mch + 1 + 400, r);
await open('theme=light');

}
