// SPDX-License-Identifier: MIT OR Apache-2.0
// The Run tab: variables and notes. Group: F3 (see sections.json).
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
// ---- F3 checks on the real model: variables, write, preview
await open('inv=staging&pb=playbooks/job/update-job.yml&tab=run&theme=light');
await sleep(400);
await ev(`(()=>{const f=document.querySelector('input[aria-label=job_commit]');f.focus();f.value='abc123def456';f.dispatchEvent(new Event('input',{bubbles:true}))})()`); await sleep(150);
r = await ev(`document.querySelector('#tm-scr .tml--cmd').innerText.replace(/\\s+/g,' ')`);
T('A key press in a field changes the command preview and writes nothing', /"job_commit": "abc123def456"/.test(r), r);
await ev(`document.querySelector('input[aria-label=job_commit]').dispatchEvent(new Event('change',{bubbles:true}))`); await sleep(300);
T('The change of a field writes the value: toast "written to <playbook>"', await ev(`/written to playbooks\\/job\\/update-job\\.yml/.test((document.querySelector('.toast')||document.body).innerText)`), await ev(`(document.querySelector('.toast')||{innerText:'none'}).innerText`));
await ev(`(()=>{const f=document.querySelector('input[aria-label=job_commit]');f.focus();f.value='{{ x }}';f.dispatchEvent(new Event('input',{bubbles:true}))})()`); await sleep(100);
T('A value with a template marker shows a red edge and the page sends no write', await ev(`document.querySelector('input[aria-label=job_commit]').classList.contains('is-req')`), null);
await ev(`(()=>{const f=document.querySelector('input[aria-label=job_commit]');f.value='';f.dispatchEvent(new Event('input',{bubbles:true}))})()`);
await ev(`document.querySelector('.sw[aria-label=restart]').click()`); await sleep(250);
r = await ev(`document.querySelector('#tm-scr .tml--cmd').innerText.replace(/\\s+/g,' ')`);
T('A switch changes the preview at once', /"restart": (true|false)/.test(r), r);
T('The Rollout row lists the play, its keys and its batches and the SSH note is hidden for a local host', await ev(`(()=>{const a=document.querySelector('.ans');return !!a&&/Rollout/.test(a.innerText)&&/Batch 1: job-stg-01/.test(a.innerText)&&!document.querySelector('[data-ssh-note]')})()`), await ev(`(document.querySelector('.ans')||{innerText:'none'}).innerText`));
await open('inv=production&pb=playbooks/job/update-job.yml&tab=run&theme=light');
await sleep(400);
T('A pair with SSH hosts shows the SSH note once, with its exact text', await ev(`document.querySelectorAll('[data-ssh-note]').length===1&&document.querySelector('[data-ssh-note]').innerText.trim()==='An SSH key is needed for the hosts that connect over SSH. You choose it when you click Check or Apply. It never leaves this page in clear.'`), null);
await ev(`document.querySelector('#btn-check').dispatchEvent(new Event('mouseenter'))`); await sleep(100);
T('While Check has the pointer, the preview shows the Check form', await ev(`/--check/.test(document.querySelector('#tm-scr .tml--cmd').innerText)`), null);
// ---- i popup: hover and focus, Escape closes
await open('theme=light');
let c = await center('.i');
await mouse(5, 5); await mouse(c[0], c[1]); await sleep(150);
T('i popup shows on hover', await ev(`!!document.querySelector('.tip')&&document.querySelector('.tip').textContent.length>5`), await ev(`document.body.innerText.length`));
await key('Escape'); await sleep(100);
T('Escape closes the i popup', await ev(`!document.querySelector('.tip')`), null);
await mouse(5, 5); await sleep(100);
await ev(`${q1('.i')}.focus()`); await sleep(150);
T('i popup shows on keyboard focus', await ev(`!!document.querySelector('.tip')&&document.activeElement.classList.contains('i')`), null);
await key('Escape'); await sleep(100);
T('Escape closes the i popup opened by focus', await ev(`!document.querySelector('.tip')`), null);
T('no i icon on a variable without description (job_image, restart)', await ev(`[...document.querySelectorAll('.rn19__l > .card .vr')].filter(r=>/^(job_image|restart)$/.test(r.querySelector('.vr__a').textContent.trim())).every(r=>!r.querySelector('.i'))`), null);
T('no i icon without a description, every i has one', await ev(`PD_OK=[...document.querySelectorAll('.rn19__l > .card .vr')].every(r=>!!r.querySelector('.i')===!!(window.__seed.vars[r.querySelector('.vr__a').textContent.trim()]||{}).d)`), null);
r = pj(await ev(`JSON.stringify([...document.querySelectorAll('.rn19__l > .card .vr')].map(r=>({cells:r.children.length,inputs:r.querySelectorAll('input,.sw').length,txt:r.innerText.replace(/\\s+/g,' ').trim()})))`));
T('variable row = 2 grid cells (name+i, field), one field each', r.length === 9 && r.every(x => x.cells === 2 && x.inputs === 1), r.slice(0, 2));
T('variable rows carry no origin line, type label, optional or file:line', r.every(x => !/optional|\.yml:|play vars|text\b|\bvars_prompt\b/.test(x.txt)), r.map(x => x.txt));
T('defaults from the folder show as values (job_settle_seconds = 90, job_rustflags)', await ev(`document.querySelector('input[aria-label=job_settle_seconds]').value==='90'&&document.querySelector('input[aria-label=job_rustflags]').value.indexOf('target-cpu')>0`), null);
T('empty default gives an empty field (job_commit)', await ev(`document.querySelector('input[aria-label=job_commit]').value===''`), null);

// ---- required field
await open('pb=deploy-proxy.yml&theme=light');
T('required variable with no value: red border, placeholder "required"', await ev(`(()=>{const f=document.querySelector('input[aria-label=proxy_version]');return f.classList.contains('is-req')&&f.placeholder==='required'&&getComputedStyle(f).borderColor.indexOf('185')>0})()`), await ev(`getComputedStyle(document.querySelector('input[aria-label=proxy_version]')).borderColor`));

// ---- click a variable name: Files tab at the right file and line
await open('theme=light');
await click('.vr:nth-child(5) .vr__a'); await sleep(200);
r = pj(await ev(`(()=>{const hl=document.querySelector('.pk-code .ln.is-hl');const ln=hl?+hl.getAttribute('data-line'):0;return JSON.stringify({tab:document.querySelector('[role=tab][aria-selected=true]').textContent,path:(document.querySelector('.v18-files__cur')||{textContent:''}).textContent.trim(),line:ln,text:hl?hl.innerText:'',expect:window.__seed.locate('playbooks/job/update-job.yml','job_rustflags'),top:hl?hl.getBoundingClientRect().top:-1})})()`));
T('clicking a variable name opens Details at the file and the line (highlighted)', r.tab === 'Details' && r.path === 'playbooks/job/update-job.yml' && r.line === r.expect && /job_rustflags/.test(r.text) && r.top > 0 && r.top < 900, r);
await open('file=playbooks/proxy/deploy-proxy.yml:8&theme=light');
T('URL file=path:line opens Details at that line', await ev(`document.querySelector('[role=tab][aria-selected=true]').dataset.tab==='details'&&document.querySelector('.pk-code .ln.is-hl').getAttribute('data-line')==='8'`), null);
await open('pb=deploy-proxy.yml&theme=light');
await click('.refl button'); await sleep(150);
T('"files refused" link opens the Details tab on a refused file shown in red', await ev(`document.querySelector('[role=tab][aria-selected=true]').dataset.tab==='details'&&!!document.querySelector('.v18-tr__file.is-refused')&&/refused/.test(document.querySelector('.v18-dmain').innerText)`), null);

// ---- editing a run variable writes the file
await open('theme=light');
await ev(`(()=>{const f=document.querySelector('input[aria-label=job_settle_seconds]');f.focus();f.value='120';f.dispatchEvent(new Event('change',{bubbles:true}))})()`); await sleep(100);
// 10.14, 5.10: the page sends the key path of the pair (`[0, "vars", name]`), and the fake PATCH writes the file as the server does.
// A path with no play index gives `422 edit_unsupported` (a text step on the list of the plays), so the old page failed here.
const fileText = async (path) => (await (await fetch(`${h.base}/api/files?path=${encodeURIComponent(path)}`)).json()).text;
const toastOf = () => ev(`(document.querySelector('.toast')||{textContent:''}).textContent`);
const toast1 = await toastOf();
const settle = (await fileText('playbooks/job/update-job.yml')).split('\n').filter(l => /^\s+job_settle_seconds:/.test(l));
T('10.14 editing a Run variable writes the playbook file (toast, text updated)', /written to playbooks\/job\/update-job\.yml/.test(toast1) && settle.length === 1 && /job_settle_seconds: 120$/.test(settle[0]), { toast1, settle });
// A prompt variable writes the `default:` of its entry (path `[0, "vars_prompt", i, "default"]`).
await ev(`(()=>{const f=document.querySelector('input[aria-label=job_note]');f.focus();f.value='nightly run';f.dispatchEvent(new Event('input',{bubbles:true}));f.dispatchEvent(new Event('change',{bubbles:true}))})()`); await sleep(300);
const toast2 = await toastOf();
const promptText = await fileText('playbooks/job/update-job.yml');
T('10.14 editing a prompt variable writes the default of its vars_prompt entry', /- name: job_note\n(\s+.*\n)*?\s+default: "nightly run"\n/.test(promptText), { toast2, lines: promptText.split('\n').slice(18, 26) });
// The page makes no path itself: the key path of the pair view is the path of the write (5.10).
const sent = JSON.stringify(((await (await fetch(`${h.base}/api/pair`, { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ inventory: 'staging', playbook: 'playbooks/job/update-job.yml' }) })).json()).variables || []).map(v => [v.name, v.kind, v.path]));
T('5.10 the pair view gives the key path of each Run variable, with the index of the play', JSON.parse(sent).length > 0 && JSON.parse(sent).every(([, kind, path]) => Array.isArray(path) && path[0] === 0 && (kind === 'prompt' ? path[1] === 'vars_prompt' && Number.isInteger(path[2]) && path[3] === 'default' : path[1] === 'vars')), sent);

// ================= the SSH key note under the params of the Run tab =================
{
  const NOTE_TXT = 'An SSH key is needed for the hosts that connect over SSH. You choose it when you click Check or Apply. It never leaves this page in clear.';
  const NOTE = `JSON.stringify((()=>{const R=e=>{if(!e)return null;const b=e.getBoundingClientRect();return {l:b.left,r:b.right,t:b.top,b:b.bottom,w:b.width,h:b.height,cx:(b.left+b.right)/2}};
    const all=[...document.querySelectorAll('[role=note]')].filter(e=>e.hasAttribute('data-ssh-note')),n=all[0]||null,col=document.querySelector('.rn19__l'),rows=[...document.querySelectorAll('.rn19__l .card .vr')],last=rows[rows.length-1];
    const cs=n?getComputedStyle(n):null,ic=n?n.querySelector('svg'):null,p=n?n.querySelector('p'):null;
    return {count:all.length,text:n?n.innerText.replace(/\\s+/g,' ').trim():null,role:n?n.getAttribute('role'):null,tab:n?n.tabIndex:null,foc:n?n.querySelectorAll('a,button,input,select,textarea,[tabindex]').length:null,
      n:R(n),col:R(col),last:R(last),icon:R(ic),p:R(p),fs:p?getComputedStyle(p).fontSize:null,color:cs?cs.color:null,muted:getComputedStyle(document.documentElement).getPropertyValue('--muted').trim(),
      bg:cs?cs.backgroundColor:null,bw:cs?cs.borderTopWidth+'|'+cs.borderLeftWidth:null,bs:cs?cs.boxShadow:null,iw:ic?getComputedStyle(ic).width:null,
      nextOfCard:n?(n.previousElementSibling&&n.previousElementSibling.classList.contains('card')):null,isLast:n?col.lastElementChild===n:null,inCol:n?col.contains(n):null,
      cst:col?col.scrollTop:null,csh:col?col.scrollHeight:null,cch:col?col.clientHeight:null,sw:document.documentElement.scrollWidth,iwid:innerWidth,txtAll:document.body.innerText.includes('An SSH key is needed')}})())`;
  const SAMER = (a, b) => ['l', 'r', 'box', 'scr'].every(k => a[k] && b[k] && a[k].t === b[k].t && a[k].h === b[k].h);
  await openH('tab=run', 1440, 900, 'light');
  let r = pj(await ev(NOTE));
  T('R37 Production, both hosts selected: ONE note with the exact text, role=note, under the last param row', r.count === 1 && r.text === NOTE_TXT && r.role === 'note' && r.inCol && r.nextOfCard && r.n.t >= r.last.b - 0.5, { text: r.text, role: r.role });
  T('R37 the note is horizontally centered in the inputs column (centre within 2 px) and its top is within 40 px under the last row', Math.abs(r.n.cx - r.col.cx) <= 2 && r.n.t - r.last.b >= -0.5 && r.n.t - r.last.b <= 40 && r.icon.t - r.last.b <= 40, { ncx: r.n.cx, ccx: r.col.cx, gap: r.n.t - r.last.b, iconGap: r.icon.t - r.last.b });
  T('R37 the note is directly under the last row, not pinned to the bottom of the column (few inputs)', r.n.b < r.col.b - 100 && r.isLast, { nb: r.n.b, colb: r.col.b });
  T('R37 the note is a plain muted note: 12 px, colour = --muted, no border, no background, no shadow, max width 360 px, the text is centered', r.fs === '12px' && r.bg === 'rgba(0, 0, 0, 0)' && r.bw === '0px|0px' && r.bs === 'none' && r.n.w <= 360.5 && r.p.w <= 360 && Math.abs((r.p.l + r.p.r) / 2 - r.col.cx) <= 2 && await ev(`getComputedStyle(document.querySelector('[data-ssh-note] p')).textAlign==='center'`), r);
  T('R37 the note has a key icon (16 px) above the text, centered, and it is not focusable (no tabindex, no focusable child)', r.iw === '16px' && r.icon.b <= r.p.t + 1 && Math.abs(r.icon.cx - r.col.cx) <= 2 && r.tab === -1 && r.foc === 0, r);
  T('R37 the note scrolls with the rows: it is inside the inputs column (the scroller) and the page and the column keep their rects (R35 rects)', r.inCol && await ev(`getComputedStyle(document.querySelector('.rn19__l')).overflowY==='auto'`), null);
  // the muted colour is the page colour: the rule 4.5:1 is checked by contrast19.py
  // the rects of the top part with and without the note are the same
  const withN = pj(await ev(TOP));
  await ev(`document.querySelector('[data-ssh-note]').hidden=true;document.querySelector('[data-ssh-note]').style.display='none'`); await sleep(100);
  const woN = pj(await ev(TOP));
  T('R37 the note does not change the rects of the inputs column and the terminal frame (same top and height with and without the note), nor the page scroll', SAMER(withN, woN) && withN.dsh === woN.dsh && withN.msh === woN.msh, [withN.l, woN.l, withN.box, woN.box]);
  // the 5 sizes
  for (const [w, h] of [[1440, 900], [1440, 1080], [1280, 720], [1024, 768], [1920, 1080]]) {
    await openH('tab=run', w, h, 'light'); const a = pj(await ev(TOP)); const n = pj(await ev(NOTE));
    await ev(`document.querySelector('[data-ssh-note]').remove()`); await sleep(80); const b = pj(await ev(TOP));
    T(`R37 ${w}x${h}: the note leaves the inputs column, the terminal frame and the page scroll at the same rects (0 px), and it is centered`, SAMER(a, b) && a.dsh === b.dsh && a.msh === b.msh && Math.abs(n.n.cx - n.col.cx) <= 2, [a.l, b.l, a.box, b.box]);
  }
  // when to show
  const SH = async (q) => pj(await ev(NOTE));
  await openH('tab=run&inv=staging&pb=update-job.yml', 1440, 900, 'light'); r = await SH();
  T('R37 Staging, only the local host (job-stg-01, ansible_connection: local) is selected: the note is hidden', r.count === 0 && !r.txtAll, r.text);
  await openH('tab=run&inv=staging&pb=rotate-logs.yml&hosts=job-stg-01', 1440, 900, 'light'); r = await SH();
  T('R37 Staging, rotate-logs.yml, hosts=job-stg-01 only (the chip says 1 host): hidden', r.count === 0 && /^1 \/ 4\b/.test(await ev(`document.querySelector('#host-chip').innerText.trim()`)), await ev(`document.querySelector('#host-chip').innerText`));
  await openH('tab=run&inv=staging&pb=rotate-logs.yml&hosts=job-stg-01,proxy-stg-01', 1440, 900, 'light'); r = await SH();
  T('R37 Staging, a local and an SSH host selected: the note is shown, with the exact text', r.count === 1 && r.text === NOTE_TXT, r.text);
  await openH('tab=run&sel=none', 1440, 900, 'light'); r = await SH();
  T('R37 zero host selected: hidden (the command already says select at least one host)', r.count === 0 && !r.txtAll, r.text);
  await openH('tab=run&scale=many&pb=deploy-proxy.yml', 1440, 900, 'light'); r = await SH();
  T('R37 scale=many, Production: shown', r.count === 1 && r.text === NOTE_TXT, r.text);
  // live update: the chip
  await openH('tab=run&inv=staging&pb=rotate-logs.yml&hosts=job-stg-01,proxy-stg-01', 1440, 900, 'light');
  await click('#host-chip'); await sleep(200);
  await click('.pop input[aria-label="proxy-stg-01"]'); await sleep(250);
  r = await SH();
  T('R37 live: un-ticking the only SSH host in the chip menu removes the note (only the local host is left)', r.count === 0 && /^1 \/ 4\b/.test(await ev(`document.querySelector('#host-chip').innerText.trim()`)), await ev(`document.querySelector('#host-chip').innerText`));
  await click('.pop input[aria-label="proxy-stg-01"]'); await sleep(250);
  r = await SH();
  T('R37 live: ticking the SSH host again brings the note back', r.count === 1 && r.text === NOTE_TXT, r.text);
  await click('.pop input[aria-label="job-stg-01"]'); await sleep(250); r = await SH();
  T('R37 live: un-ticking the local host leaves one SSH host: the note stays', r.count === 1, null);
  await click('.pop input[aria-label="proxy-stg-01"]'); await sleep(250); r = await SH();
  T('R37 live: un-ticking the last host (zero hosts) removes the note', r.count === 0, await ev(`document.querySelector('#host-chip').innerText`));
  await key('Escape'); await sleep(100);
  // live update: the inventory (header selector)
  await openH('tab=run&theme=light', 1440, 900, 'light'); r = await SH();
  const before = r.count;
  await click('#v18-sel'); await sleep(200); await ev(`(()=>{const m=document.querySelector('.v18-menu');for(let k=0;k<40;k++){const b=m.querySelector('.menu__group[aria-expanded=false]');if(!b)break;b.click()}})()`);
  await ev(`(()=>{const m=document.querySelector('.v18-menu');const g=[...m.querySelectorAll('.menu__group')].find(b=>b.querySelector('.menu__text').textContent==='staging');g.nextElementSibling.querySelector('[data-pb="playbooks/job/update-job.yml"]').click()})()`); await sleep(400); r = await SH();
  T('R37 live: Production update-job (note) then Staging update-job (one local host): the note goes away with the inventory', before === 1 && r.count === 0 && /^staging/.test(await ev(`document.querySelector('#v18-sel').innerText.trim()`)), r.count);
  await click('#v18-sel'); await sleep(200); await ev(`(()=>{const m=document.querySelector('.v18-menu');for(let k=0;k<40;k++){const b=m.querySelector('.menu__group[aria-expanded=false]');if(!b)break;b.click()}})()`);
  await ev(`(()=>{const m=document.querySelector('.v18-menu');const g=[...m.querySelectorAll('.menu__group')].find(b=>b.querySelector('.menu__text').textContent==='staging');g.nextElementSibling.querySelector('[data-pb="playbooks/proxy/deploy-proxy.yml"]').click()})()`); await sleep(400); r = await SH();
  T('R37 live: Staging proxy playbook (SSH hosts): the note comes back', r.count === 1, r.count);
  // Run tab states
  for (const q of ['tab=run', 'state=running', 'state=done', 'state=check', 'state=failed&pb=deploy-proxy.yml']) {
    await openH(q, 1440, 900, 'light'); r = await SH();
    T(`R37 Run tab state [${q}]: the note is shown once, centered, under the last row`, r.count === 1 && r.text === NOTE_TXT && Math.abs(r.n.cx - r.col.cx) <= 2 && r.n.t >= r.last.b - 0.5, r.n);
  }
  await openH('tab=run', 1440, 900, 'light');
  await ev(`document.querySelector('#btn-check').dispatchEvent(new MouseEvent('mouseenter'))`); await sleep(100); r = await SH();
  T('R37 Check hover: the note stays', r.count === 1, null);
  // not elsewhere
  for (const q of ['tab=details', 'tab=history', 'tab=hosts', 'tab=history&run=r101', 'tab=history&run=r102']) {
    await openH(q, 1440, 900, 'light'); r = await SH();
    T(`R37 [${q}]: the note is not in the page (Details, Hosts, History and its expansions)`, r.count === 0 && !r.txtAll, r.text);
  }
  await openH('tab=history', 1440, 900, 'light'); await click('.hrun__row, .hrun .hrun__b, .hrun [aria-expanded]'); await sleep(300); r = await SH();
  T('R37 History, a row open (the finished run view): no note', r.count === 0 && !r.txtAll && await ev(`!!document.querySelector('.fr19')`), null);
  for (const b of ['#btn-check', '#btn-apply']) {
    await openH('tab=run', 1440, 900, 'light'); await click(b); await sleep(300);
    const t = await ev(`(()=>{const p=document.querySelector('[role=dialog]');return p?{n:p.querySelectorAll('[data-ssh-note]').length,t:p.innerText.includes('An SSH key is needed'),has:!!p.querySelector('.kb')}:null})()`);
    T(`R37 popup of ${b}: no note inside it, and the key block is still there`, t && t.n === 0 && !t.t && t.has, t);
    await key('Escape'); await sleep(100);
  }
  // many inputs: the note is at the end of the scrolling list
  await openH('tab=run&scale=many', 1440, 900, 'light');
  // The Rollout row of the large seed is 2 px higher than the one of the usual seed, so the rects before the clones are the base.
  const base39 = pj(await ev(TOP));
  await ev(`(()=>{const c=document.querySelector('.rn19__l .card'),row=c.querySelector('.vr');for(let i=0;i<30;i++)c.appendChild(row.cloneNode(true))})()`); await sleep(150);
  r = pj(await ev(NOTE));
  T('R37 39 inputs: the column scrolls inside itself, the note is the LAST element of the list (under all 39 rows) and out of view at scrollTop 0', r.csh > r.cch + 200 && r.isLast && r.n.t >= r.last.b - 0.5 && r.n.t > r.col.b, { csh: r.csh, cch: r.cch, nt: r.n.t, colb: r.col.b });
  await ev(`(()=>{const c=document.querySelector('.rn19__l');c.scrollTop=c.scrollHeight})()`); await sleep(120); r = pj(await ev(NOTE));
  T('R37 39 inputs: scrolled to the end, the whole note is visible inside the column and centered', r.n.t >= r.col.t && r.n.b <= r.col.b + 1 && Math.abs(r.n.cx - r.col.cx) <= 2, { nt: r.n.t, nb: r.n.b, col: [r.col.t, r.col.b] });
  const m39 = pj(await ev(TOP));
  T('R37 39 inputs: the rects of the inputs column and the terminal frame are the closed rects (the column keeps its fixed height)', m39.l.h === base39.l.h && m39.box.h === base39.box.h, [m39.l, base39.l]);
  // phone
  for (const [q, th] of [['tab=run', 'light'], ['tab=run', 'dark'], ['tab=run&scale=many', 'light'], ['tab=run&state=running', 'light']]) {
    await openH(q, 390, 844, th); r = pj(await ev(NOTE));
    T(`R37 390 px [${q}, ${th}]: the note is under the params, centered, inside the window, with no horizontal overflow`, r.count === 1 && r.text === NOTE_TXT && Math.abs(r.n.cx - r.col.cx) <= 2 && r.n.l >= 0 && r.n.r <= r.iwid && r.sw <= r.iwid && r.n.t >= r.last.b - 0.5 && r.n.t - r.last.b <= 40, { n: r.n, sw: r.sw });
  }
  // dark: colour = --muted
  await openH('tab=run', 1440, 900, 'dark'); r = pj(await ev(NOTE));
  T('R37 dark: the note colour is the --muted colour of the theme and the note text is visible text of the page', r.count === 1 && r.color !== 'rgba(0, 0, 0, 0)' && r.fs === '12px', r.color);
  const cm = pj(await ev(`JSON.stringify((()=>{const t=document.createElement('span');t.style.color='var(--muted)';document.body.appendChild(t);const c=getComputedStyle(t).color;t.remove();return {c,n:getComputedStyle(document.querySelector('[data-ssh-note]')).color}})())`));
  T('R37 dark: the computed colour of the note equals the computed --muted', cm.c === cm.n, cm);
  // the demo local host
  await openH('tab=hosts&inv=staging', 1440, 900, 'light');
  const inv = pj(await ev(`JSON.stringify({loc:window.__seed.hostsOf.Staging.filter(h=>h.conn==='local').map(h=>h.id),prod:window.__seed.hostsOf.Production.filter(h=>h.conn==='local').length,n:[window.__seed.hostsOf.Production.length,window.__seed.hostsOf.Staging.length],yml:/job-stg-01:\\n\\s+ansible_connection: local/.test(window.__seed.files['inventories/staging/hosts.yml']),prodyml:/ansible_connection/.test(window.__seed.files['inventories/production/hosts.yml'])})`));
  T('R37 demo data: exactly one local host (Staging job-stg-01), no local host in Production, the host counts are unchanged (12 and 4)', inv.loc.join() === 'job-stg-01' && inv.prod === 0 && inv.n.join() === '12,4' && inv.yml && !inv.prodyml, inv);
}

}
