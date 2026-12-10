// SPDX-License-Identifier: MIT OR Apache-2.0
// The theme button and the themes. Group: F0 (see sections.json).
// The checks come from the behaviour tests of the first design. Their logic is unchanged.
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import { shared } from './common.mjs';

export default async function (h) {
  const { send, ev, sleep, pj, T, open, openH, key, press, click, mouse, center, pill, q1, FP, CHIPTXT, errs, html } = h;
  const { phone, DET, JV, EJ, DEE, MC, RGB, CMD, ARGV, PYRT, inp, hostCheck, untick, TOP, FRQ } = shared(h);
  let r;
await open('');
await click('#theme-btn'); await sleep(100);
T('theme button cycles system, dark, light and shows the matching icon', await ev(`document.documentElement.getAttribute('data-theme-choice')==='dark'&&getComputedStyle(document.querySelector('.theme-icon--dark')).display!=='none'&&getComputedStyle(document.querySelector('.theme-icon--system')).display==='none'`), await ev(`document.documentElement.getAttribute('data-theme-choice')`));
await click('#theme-btn'); await click('#theme-btn'); await sleep(50);
// ---- themes
for (const th of ['light', 'dark']) {
  await open('theme=' + th, 1440);
  const bg = await ev(`getComputedStyle(document.body).backgroundColor`);
  T('theme ' + th + ' renders (' + bg + ')', th === 'light' ? bg === 'rgb(246, 247, 249)' : bg === 'rgb(14, 17, 22)', bg);
}

// ---- the theme button (copy of Hune)
const THS = `JSON.stringify((()=>{const h=document.documentElement,b=document.querySelector('#theme-btn'),vis=[...b.querySelectorAll('.theme-icon')].filter(i=>getComputedStyle(i).display!=='none').map(i=>i.getAttribute('class').match(/theme-icon--(\\w+)/)[1]);return {choice:h.getAttribute('data-theme-choice'),theme:h.getAttribute('data-theme'),label:b.getAttribute('aria-label'),tip:(document.getElementById('tip')||{}).textContent||null,vis:vis.join(),key:localStorage.getItem('pupitre.theme'),menus:document.querySelectorAll('.menu,.pop,[role=menu],[role=listbox]').length,icon:Math.round([...b.querySelectorAll('.theme-icon')].find(i=>getComputedStyle(i).display!=='none').getBoundingClientRect().width)}})())`;
for (const scheme of ['light', 'dark']) {
  await send('Emulation.setEmulatedMedia', {features: [{name: 'prefers-color-scheme', value: scheme}]});
  await open('', 1440); await ev(`localStorage.clear()`); await open('', 1440);
  // The tooltip is the shared one (12.21): it shows on hover and on focus, so the pointer goes over the button first.
  const tc0 = await center('#theme-btn'); await mouse(tc0[0], tc0[1]); await sleep(120);
  let s0 = pj(await ev(THS));
  T('Theme button (scheme ' + scheme + '): System at first = monitor icon, label "Theme: System", data-theme follows the system, nothing stored', s0.choice === 'system' && s0.vis === 'system' && s0.label === 'Theme: System' && s0.tip === 'Theme: System' && s0.theme === scheme && s0.key === null, s0);
  const want = [['dark', 'dark', 'Theme: Dark'], ['light', 'light', 'Theme: Light'], ['system', scheme, 'Theme: System']];
  for (const [ch, th, lb] of want) {
    await click('#theme-btn'); await sleep(80);
    const s1 = pj(await ev(THS));
    T('Theme button (scheme ' + scheme + '): a click goes to ' + ch + ': icon ' + (ch === 'dark' ? 'moon' : ch === 'light' ? 'sun' : 'monitor') + ', aria-label and tooltip "' + lb + '", data-theme ' + th + ', key pupitre.theme = ' + ch + ', no menu', s1.choice === ch && s1.vis === ch && s1.label === lb && s1.tip === lb && s1.theme === th && s1.key === ch && s1.menus === 0 && s1.icon === 18, s1);
  }
}
await send('Emulation.setEmulatedMedia', {features: [{name: 'prefers-color-scheme', value: 'light'}]});
await open('', 1440); await ev(`localStorage.setItem('pupitre.theme','light')`); await open('theme=dark', 1440);
let u0 = pj(await ev(THS));
T('Theme URL parameter: theme=dark wins over a stored light for the page load and writes nothing', u0.choice === 'dark' && u0.theme === 'dark' && u0.key === 'light', u0);
await click('#theme-btn'); await sleep(80);
u0 = pj(await ev(THS));
T('Theme URL parameter: the next click follows the cycle from the current choice (dark to light)', u0.choice === 'light' && u0.key === 'light', u0);
await ev(`localStorage.clear()`); await open('theme=system', 1440);
u0 = pj(await ev(THS));
T('Theme URL parameter: theme=system gives the System choice (monitor icon, theme follows the system = light here)', u0.choice === 'system' && u0.vis === 'system' && u0.theme === 'light', u0);
await ev(`localStorage.clear()`); await open('', 1440);
await ev(`document.querySelector('#theme-btn').focus()`); await press('Enter', 13, '\r'); await sleep(80);
let kb1 = pj(await ev(THS));
await press(' ', 32, ' '); await sleep(80);
let kb2 = pj(await ev(THS));
T('Theme button keyboard: Enter goes to Dark, Space goes to Light', kb1.choice === 'dark' && kb2.choice === 'light', [kb1.choice, kb2.choice]);
await ev(`(()=>{localStorage.setItem('pupitre.theme','dark');window.dispatchEvent(new StorageEvent('storage',{key:'pupitre.theme',newValue:'dark'}))})()`); await sleep(80);
u0 = pj(await ev(THS));
T('Theme button: a change in another tab (storage event) updates the button and the theme', u0.choice === 'dark' && u0.vis === 'dark' && u0.label === 'Theme: Dark' && u0.theme === 'dark', u0);
r = pj(await ev(`(()=>{const rc=s=>{const r=document.querySelector(s).getBoundingClientRect();return [Math.round(r.width),Math.round(r.height)]};const b=document.querySelector('#theme-btn'),cs=getComputedStyle(b);return JSON.stringify({t:rc('#theme-btn'),n:rc('#new-btn'),m:rc('#more-btn'),color:cs.color})})()`));
T('Theme button: same size as its neighbours (same height as New and the kebab, same width as the kebab)', r.t[1] === r.n[1] && r.t[1] === r.m[1] && r.t[0] === r.m[0], r);
await ev(`localStorage.clear()`);
const tc = await center('#theme-btn'); await mouse(tc[0], tc[1]); await sleep(150);
// 12.21: the tooltip is the shared element `#tip` with role=tooltip. It stands under the button and stays inside the screen. The
// button gets aria-describedby while the tooltip shows.
r = pj(await ev(`(()=>{const b=document.querySelector('#theme-btn'),t=document.getElementById('tip'),br=b.getBoundingClientRect();if(!t)return JSON.stringify({tip:null});const tr=t.getBoundingClientRect();return JSON.stringify({role:t.getAttribute('role'),txt:t.textContent,desc:b.getAttribute('aria-describedby'),under:tr.top>=br.bottom,inside:tr.left>=0&&tr.right<=innerWidth,over:tr.left<=br.right&&tr.right>=br.left})})()`));
T('Theme button: the tooltip shows on hover (role tooltip, aria-describedby), under the button and inside the screen', r.role === 'tooltip' && /^Theme: /.test(r.txt) && r.desc === 'tip' && r.under && r.inside && r.over, r);
await mouse(5, 600);

}
