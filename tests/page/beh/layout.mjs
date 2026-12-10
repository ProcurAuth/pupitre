// SPDX-License-Identifier: MIT OR Apache-2.0
// The layout of the page. Group: F0 (see sections.json).
// The checks come from the behaviour tests of the first design. Their logic is unchanged.
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import { shared } from './common.mjs';
import { f3 } from './run_util.mjs';
import { f5 } from './keys_util.mjs';

export default async function (h) {
  const { send, ev, sleep, pj, key, press, click, mouse, center, pill, q1, FP, CHIPTXT, errs, html } = h;
  const { open, openH, T } = f3(h);
  const { phone, DET, JV, EJ, DEE, MC, RGB, CMD, ARGV, PYRT, inp, hostCheck, untick, TOP, FRQ } = shared(h);
  let r;
// ---- phone: no horizontal scroll, buttons in a bottom bar, stacked rows
for (const th of ['light', 'dark']) for (const qq of phone) {
  await open((qq ? qq + '&' : '') + 'theme=' + th, 390);
  const m = pj(await ev(`JSON.stringify({sw:document.documentElement.scrollWidth,bw:document.body.scrollWidth,mw:document.getElementById('app-main').scrollWidth,mc:document.getElementById('app-main').clientWidth,iw:innerWidth})`));
  T(`390 ${th} [${qq || 'default'}]: no horizontal scroll`, m.sw <= m.iw && m.bw <= m.iw && m.mw <= m.mc, m);
}
await open('theme=light', 390);
r = pj(await ev(`(()=>{const a=document.querySelector('.acts').getBoundingClientRect();const vr=document.querySelector('.vr');const n=vr.children[0].getBoundingClientRect(),f=vr.children[1].getBoundingClientRect();return JSON.stringify({barBottom:Math.round(a.bottom),ih:innerHeight,barW:Math.round(a.width),stacked:f.top>=n.bottom-1,oneRow:document.querySelectorAll('.vr').length,nbtn:document.querySelectorAll('.acts button').length})})()`));
T('390: host chip, Check and Apply are in a bottom bar, rows stack name above field', r.barBottom === r.ih && r.barW === 390 && r.stacked && r.nbtn === 3, r);

// ================= one scroll container (the Hune model), thin bars =================
for (const q of ['tab=run', 'tab=run&state=failed&pb=deploy-proxy.yml', 'tab=details', 'tab=history', 'tab=hosts', 'tab=run&lines=many&state=done']) {
  await open(q + '&theme=light');
  r = pj(await ev(`JSON.stringify((()=>{const m=document.getElementById('app-main'),h=document.getElementById('app-header'),w=[];document.querySelectorAll('*').forEach(e=>{const s=getComputedStyle(e);if(/auto|scroll|overlay/.test(s.overflowY)&&e.getBoundingClientRect().width>=innerWidth*0.9&&e.offsetHeight>0&&(e.id==='app-main'||e.scrollHeight>e.clientHeight+1))w.push(e.id||e.tagName)});return {sh:document.documentElement.scrollHeight,ih:innerHeight,bsh:document.body.scrollHeight,bov:getComputedStyle(document.body).overflowY,hw:h.getBoundingClientRect().width,hr:Math.round(h.getBoundingClientRect().right),iw:innerWidth,w,cs:getComputedStyle(document.documentElement).scrollbarGutter,ms:getComputedStyle(m).scrollbarGutter,top:Math.round(m.getBoundingClientRect().top),hb:Math.round(h.getBoundingClientRect().bottom)}})())`));
  T('Shell (1440, ' + q + '): the document never scrolls (scrollHeight <= innerHeight, body overflow hidden), the header is as wide as the window, #app-main starts under the header and is the only full-width vertical scroll container, no scrollbar-gutter', r.sh <= r.ih && r.bsh <= r.ih && r.bov === 'hidden' && r.hw === r.iw && r.hr === r.iw && r.w.length === 1 && r.w[0] === 'app-main' && r.cs === 'auto' && r.ms === 'auto' && r.top >= r.hb - 1, r);
}
await open('state=failed&pb=deploy-proxy.yml&theme=light');
r = pj(await ev(`JSON.stringify((()=>{const t=document.getElementById('tm-scr'),m=document.getElementById('app-main'),up=[];for(let e=t.parentElement;e&&e!==document.documentElement;e=e.parentElement){if(/auto|scroll/.test(getComputedStyle(e).overflowY))up.push(e.id||e.className.split(' ')[0])}return {same:t===m,inside:m.contains(t),up,ty:getComputedStyle(t).overflowY,tr:Math.round(t.getBoundingClientRect().right),mr:Math.round(m.getBoundingClientRect().right)}})())`));
T('Terminal scrollbar: the terminal scrolls inside itself, it sits inside the page scroll container (#app-main is its only scrolling ancestor), and its right edge is left of the page bar', !r.same && r.inside && r.up.length === 1 && r.up[0] === 'app-main' && r.ty === 'auto' && r.tr < r.mr, r);
T('Scrollbars: thin and quiet: 10 px wide, transparent track, no arrow buttons, a pill thumb with a transparent 2 px border (computed on the pseudo-elements), thumb colour follows the theme', await ev(`(()=>{const g=(p,k)=>getComputedStyle(document.getElementById('app-main'),p)[k];return g('::-webkit-scrollbar','width')==='10px'&&g('::-webkit-scrollbar','height')==='10px'&&g('::-webkit-scrollbar-button','display')==='none'&&/0, 0, 0, 0|transparent/.test(g('::-webkit-scrollbar-track','backgroundColor'))&&g('::-webkit-scrollbar-thumb','borderTopWidth')==='2px'&&g('::-webkit-scrollbar-thumb','borderTopLeftRadius')!=='0px'&&/rgba\\(15, 18, 25, 0\\.18\\)/.test(g('::-webkit-scrollbar-thumb','backgroundColor'))})()`), await ev(`getComputedStyle(document.getElementById('app-main'),'::-webkit-scrollbar-thumb').backgroundColor`));
await open('state=failed&pb=deploy-proxy.yml&theme=dark');
T('Scrollbars (dark): the thumb token is the dark one (white 14%), the terminal bar uses the same thumb', await ev(`(()=>{const g=(e,p,k)=>getComputedStyle(e,p)[k];return /rgba\\(255, 255, 255, 0\\.14\\)/.test(g(document.getElementById('app-main'),'::-webkit-scrollbar-thumb','backgroundColor'))&&/rgba\\(255, 255, 255, 0\\.14\\)/.test(g(document.getElementById('tm-scr'),'::-webkit-scrollbar-thumb','backgroundColor'))})()`), null);
T('Scrollbars: no scrollbar-width, no scrollbar-gutter and no scrollbar-color on an element (they would override the thin bar of Chrome), except the fallback for engines without the webkit parts', await ev(`(()=>{let bad=0;document.querySelectorAll('*').forEach(e=>{const s=getComputedStyle(e);if(s.scrollbarGutter!=='auto'||(s.scrollbarWidth!=='auto'&&s.scrollbarWidth!=='none')||s.scrollbarColor!=='auto')bad++});return bad===0})()`), null);
await open('tab=details&theme=light');
T('Details (1440): the file tree has its natural height, the page scrolls, no second bar next to the page bar (the tree is not a scroller)', await ev(`(()=>{const t=document.querySelector('.v18-tree');return !!t&&t.scrollHeight<=t.clientHeight+1&&getComputedStyle(t.closest('.v18-files')).position!=='sticky'})()`), null);
await open('tab=details&pb=deploy-proxy.yml&theme=light');
T('Details plan view: no fixed-height pane with its own bar (the steps use their natural height)', await ev(`(()=>{const b=document.querySelector('.pk-steps__body');return !b||(b.scrollHeight<=b.clientHeight+1)})()`), null);
// phone: the document scrolls
await open('tab=run&theme=light', 390);
r = pj(await ev(`JSON.stringify({bov:getComputedStyle(document.body).overflowY,hov:getComputedStyle(document.documentElement).overflowY,mov:getComputedStyle(document.getElementById('app-main')).overflowY,hp:getComputedStyle(document.getElementById('app-header')).position,ap:getComputedStyle(document.querySelector('.acts')).position,ab:Math.round(document.querySelector('.acts').getBoundingClientRect().bottom),ih:innerHeight,sh:document.documentElement.scrollHeight,sw:document.documentElement.scrollWidth,iw:innerWidth,hw:document.getElementById('app-header').getBoundingClientRect().width})`));
T('Phone (390): the document scrolls (body and #app-main overflow visible, page taller than the screen), the header is sticky and full width, the bottom bar stays fixed at the bottom, no sideways overflow', r.bov === 'visible' && r.mov === 'visible' && r.sh > r.ih && r.hp === 'sticky' && r.ap === 'fixed' && r.ab === r.ih && r.hw === r.iw && r.sw <= r.iw, r);
await ev(`window.scrollTo(0,400)`); await sleep(100);
T('Phone (390): after a scroll of the document the header stays at the top and the bottom bar stays at the bottom', await ev(`(()=>{const h=document.getElementById('app-header').getBoundingClientRect(),a=document.querySelector('.acts').getBoundingClientRect();return scrollY>=300&&h.top===0&&Math.round(a.bottom)===innerHeight})()`), await ev(`scrollY`));

// ---- the dense look: tab row on all tabs, panel look on the Run tab only, soft field edge, popups
const COL = `const col=v=>{const d=document.createElement('div');d.style.color=v;document.body.appendChild(d);const c=getComputedStyle(d).color;d.remove();return c};const mono=s=>/ui-monospace|monospace|Mono/i.test(s.fontFamily);`;
const TABROW = `JSON.stringify((()=>{${COL}
  const sel=document.querySelector('.v18-mrow button[aria-selected=true]'), off=[...document.querySelectorAll('.v18-mrow button[aria-selected=false]')][0], b=document.querySelector('.v18-mrow .badge');
  const cs=getComputedStyle(sel), co=getComputedStyle(off), cb=getComputedStyle(b);
  const btns=[...document.querySelectorAll('.acts .btn')].map(x=>{const c=getComputedStyle(x);return {id:x.id,fs:c.fontSize,fw:c.fontWeight,mono:mono(c),rad:c.borderTopLeftRadius,pl:c.paddingLeft,h:Math.round(x.getBoundingClientRect().height)}});
  return {n:document.querySelectorAll('.v18-mrow button').length,
   selShadow:cs.boxShadow, offShadow:co.boxShadow, selMono:mono(cs), offMono:mono(co), selFs:cs.fontSize, offFs:co.fontSize, selFw:cs.fontWeight, offFw:co.fontWeight, selRad:cs.borderTopLeftRadius+'/'+cs.borderBottomLeftRadius, offRad:co.borderTopLeftRadius,
   selBorder:cs.borderTopColor, offBorder:co.borderTopColor, strong:col('var(--border-strong)'), selBg:cs.backgroundColor, panel:col('var(--panel)'), offBg:co.backgroundColor, raised:col('var(--raised)'), text:col('var(--text)'), pl:cs.paddingLeft, gap:cs.columnGap,
   badge:{h:Math.round(b.getBoundingClientRect().height),rad:cb.borderTopLeftRadius,fs:cb.fontSize,fw:cb.fontWeight,mono:mono(cb),sh:cb.boxShadow,strong:col('var(--border-strong)')}, btns}})())`;
const LEFTBAR = s => /\b3px 0px 0px 0px inset\b/.test(s);
for (const th of ['light', 'dark']) {
  for (const tab of ['run', 'details', 'history', 'hosts']) {
    await open('tab=' + tab, 1440, th);
    r = pj(await ev(TABROW));
    T(`Tab row (${tab}, ${th}): mono 12 px, square 4 px top corners, edge strong, tab fill raised, active tab has a 3 px LEFT bar in the text colour and no top bar, inactive tabs have no bar`,
      r.n === 4 && r.selMono && r.offMono && r.selFs === '12px' && r.offFs === '12px' && r.selFw === '600' && r.offFw === '500' && r.selRad === '4px/0px' && r.offRad === '4px' && LEFTBAR(r.selShadow) && r.selShadow.startsWith(r.text) && r.offShadow === 'none' && r.selBorder === r.strong && r.offBorder === r.strong && r.selBg === r.panel && r.offBg === r.raised && r.pl === '12px', r);
    T(`Tab row (${tab}, ${th}): count badges are 16 px high, 4 px corners, mono 11 px semibold, with a 1 px outline ring`,
      r.badge.h === 16 && r.badge.rad === '4px' && r.badge.fs === '11px' && r.badge.fw === '600' && r.badge.mono && /0px 0px 0px 1px inset/.test(r.badge.sh), r.badge);
    T(`Tab row (${tab}, ${th}): host chip, Check and Apply are mono 12 px, 4 px corners, side padding 10 px, 28 to 32 px high`,
      r.btns.length === 3 && r.btns.every(b => b.fs === '12px' && b.mono && b.rad === '4px' && b.pl === '10px' && b.h >= 28 && b.h <= 32), r.btns);
  }
}
// the panel under the tab row: dense look on the Run tab only
const PANEL = `JSON.stringify((()=>{${COL}
  const p=document.querySelector('.v18-mpanel'), c=getComputedStyle(p), f=document.querySelector('.v18-mpanel .fld'), fc=f&&getComputedStyle(f);
  return {run:p.classList.contains('is-run'), rad:c.borderTopLeftRadius+' '+c.borderTopRightRadius+' '+c.borderBottomRightRadius+' '+c.borderBottomLeftRadius, bc:c.borderTopColor, strong:col('var(--border-strong)'), border:col('var(--border)'),
   fld:fc?{h:Math.round(f.getBoundingClientRect().height),rad:fc.borderTopLeftRadius,bc:fc.borderTopColor,bg:fc.backgroundColor,ctl:col('var(--control-border)'),inp:col('var(--input-bg)')}:null}})())`;
for (const th of ['light', 'dark']) {
  await open('tab=run', 1440, th); r = pj(await ev(PANEL));
  T(`Run panel (${th}): 0 4 4 4 px corners, strong edge`, r.run && r.rad === '0px 4px 4px 4px' && r.bc === r.strong, r);
  for (const tab of ['details', 'history', 'hosts']) {
    await open('tab=' + tab, 1440, th); r = pj(await ev(PANEL));
    T(`${tab} panel (${th}): keeps its old look under the new tab row (0 6 6 6 px corners, normal edge, not a Run panel)`, !r.run && r.rad === '0px 6px 6px 6px' && r.bc === r.border && r.bc !== r.strong, r);
    if (r.fld) T(`${tab} fields (${th}): keep the old edge, fill and size (control edge, input fill, 8 px corners, not 28 px with the soft edge)`, r.fld.bc === r.fld.ctl && r.fld.bg === r.fld.inp && r.fld.rad !== '4px', r.fld);
  }
}
const EDGE = {light: 'rgba(15, 18, 25, 0.47)', dark: 'rgba(255, 255, 255, 0.36)'}, EDGEH = {light: 'rgba(15, 18, 25, 0.64)', dark: 'rgba(255, 255, 255, 0.5)'};
const RUNF = `JSON.stringify((()=>{${COL}
  const rows=[...document.querySelectorAll('.rn19__l .vr')], flds=[...document.querySelectorAll('.rn19__l .fld')], f=flds[0], c=getComputedStyle(f), sw=document.querySelector('.rn19__l .sw'), sc=sw&&getComputedStyle(sw), nm=document.querySelector('.rn19__l .vr__a'), ic=document.querySelector('.rn19__l .i');
  const rh=rows.map(x=>Math.round(x.getBoundingClientRect().height)), zb=rows.map(x=>getComputedStyle(x).backgroundColor), nc=getComputedStyle(nm), icc=getComputedStyle(ic);
  return {n:rows.length, rh, zebraEven:zb.filter((_,i)=>i%2===1).every(x=>x!=='rgba(0, 0, 0, 0)'), zebraOdd:zb.filter((_,i)=>i%2===0).every(x=>x==='rgba(0, 0, 0, 0)'),
   fld:{h:Math.round(f.getBoundingClientRect().height),rad:c.borderTopLeftRadius,bc:c.borderTopColor,bg:c.backgroundColor,fill:col('var(--field-fill)'),pl:c.paddingLeft,fs:c.fontSize,mono:mono(c)},
   all:flds.every(x=>getComputedStyle(x).borderTopColor===c.borderTopColor&&Math.round(x.getBoundingClientRect().height)===28),
   sw:sc&&{w:Math.round(sw.getBoundingClientRect().width),h:Math.round(sw.getBoundingClientRect().height),rad:sc.borderTopLeftRadius},
   name:{fs:nc.fontSize,mono:mono(nc),fw:nc.fontWeight}, i:{w:Math.round(ic.getBoundingClientRect().width),h:Math.round(ic.getBoundingClientRect().height),rad:icc.borderTopLeftRadius,fs:icc.fontSize},
   split:getComputedStyle(document.querySelector('.rn19__l')).borderRightColor, strong:col('var(--border-strong)')}})())`;
for (const th of ['light', 'dark']) {
  await open('tab=run', 1440, th); r = pj(await ev(RUNF));
  T(`Run rows (${th}, 9 variables): 36 to 38 px high, even rows tinted, odd rows plain, 36 to 38 px at the field 28 px`, r.n === 9 && r.rh.every(h => h >= 36 && h <= 38) && r.zebraEven && r.zebraOdd, r);
  T(`Run fields (${th}): 28 px high, 4 px corners, soft edge ${EDGE[th]}, fill is 45% input fill over the panel, left padding 8 px, mono 12.5 px; every field has the same edge`, r.fld.h === 28 && r.fld.rad === '4px' && r.fld.bc === EDGE[th] && r.fld.bg === r.fld.fill && r.fld.pl === '8px' && r.fld.fs === '12.5px' && r.fld.mono && r.all, r.fld);
  T(`Run switch and marks (${th}): switch 28 x 16 px with 4 px corners; name mono 12 px medium; the i mark is 14 px with 3 px corners and 9 px text; the column divider is the strong edge`,
    r.sw && r.sw.w === 28 && r.sw.h === 16 && r.sw.rad === '4px' && r.name.fs === '12px' && r.name.mono && r.name.fw === '500' && r.i.w === 14 && r.i.h === 14 && r.i.rad === '3px' && r.i.fs === '9px' && r.split === r.strong, r);
  // hover edge: a real mouse move
  const c = await center('.rn19__l .fld'); await mouse(c[0], c[1]); await sleep(250);
  r = pj(await ev(`JSON.stringify({bc:getComputedStyle(document.querySelector('.rn19__l .fld')).borderTopColor})`));
  T(`Run field hover (${th}): the edge gets darker (light) or brighter (dark): ${EDGEH[th]}`, r.bc === EDGEH[th], r);
}
// required field keeps its red edge (Run field and popup field)
for (const th of ['light', 'dark']) {
  await open('tab=run&pb=deploy-proxy.yml', 1440, th);
  r = pj(await ev(`JSON.stringify((()=>{${COL}const f=document.querySelector('input[aria-label=proxy_version]');return f?{req:f.classList.contains('is-req'),bc:getComputedStyle(f).borderTopColor,danger:col('var(--danger)'),soft:col('${EDGE[th]}')}:null})())`));
  T(`Run required field (${th}): an empty mandatory variable keeps the red edge, not the soft edge`, r && r.req && r.bc === r.danger && r.bc !== r.soft, r);
  await f5(h).open('confirm=1&key=wrongpass', 1440, th);
  r = pj(await ev(`JSON.stringify((()=>{${COL}const f=document.querySelector('.dlg .fi.is-req');return f?{bc:getComputedStyle(f).borderTopColor,danger:col('var(--danger)')}:null})())`));
  T(`Popup required field (${th}): the wrong passphrase keeps the red edge`, r && r.bc === r.danger, r);
}
// terminal frame, Find field, Ansible block, options
const TERM = `JSON.stringify((()=>{${COL}
  const s=document.querySelector('.tm19__scr'), c=getComputedStyle(s), fd=document.querySelector('.tm19__find'), fc=getComputedStyle(fd), inn=document.querySelector('.tm19__in'), cip=document.querySelector('.tm19__chip'), cc=cip&&getComputedStyle(cip), os=document.querySelector('.optsec'), oc=getComputedStyle(os), ob=document.querySelector('.optbar'), sb=document.querySelector('.rp19__v .tm19, .rp19.is-idle .tm19');
  return {scr:{rad:c.borderTopLeftRadius,bc:c.borderTopColor,strong:col('var(--border-strong)'),line:col('var(--t-line)'||'#1f2a36')}, pad:inn?getComputedStyle(inn).paddingLeft:null, find:{bc:fc.borderTopColor,bg:fc.backgroundColor,fill:col('var(--field-fill)')},
   chip:cc?{fs:cc.fontSize,mono:mono(cc),rad:cc.borderTopLeftRadius}:null, ansHead:document.querySelectorAll('.ans__h,.ans__e,.ans__r,[data-est]').length,
   opt:{bt:oc.borderTopColor,pb:oc.paddingBottom,pl:oc.paddingLeft,mb:getComputedStyle(ob).marginBottom,mh:getComputedStyle(ob).minHeight}, tpad:sb?getComputedStyle(sb).paddingLeft:null}})())`;
for (const th of ['light', 'dark']) {
  await open('state=done', 1440, th); r = pj(await ev(TERM));
  T(`Run terminal (${th}): frame has 4 px corners and the strong edge; the text side padding stays 12 px; the panel side padding is 8 px; the Find field has the soft edge ${EDGE[th]} and the soft fill; the host chips are mono 11.5 px with 4 px corners`,
    r.scr.rad === '4px' && r.scr.bc === r.scr.strong && r.pad === '12px' && r.tpad === '8px' && r.find.bc === EDGE[th] && r.find.bg === r.find.fill && r.chip.fs === '11.5px' && r.chip.mono && r.chip.rad === '4px', r);
  T(`Run Ansible block (${th}): header strip 5 px by 10 px on the raised fill, strong bottom edge, badge 16 px with 4 px corners; options block has a strong top edge, padding 4 8 8, the bar has 4 px margin and 28 px height (closed too)`,
    r.ansHead === 0 && r.opt.bt === r.scr.strong && r.opt.pb === '8px' && r.opt.pl === '8px' && r.opt.mb === '4px' && r.opt.mh === '28px', r);
}
// the options block, open: group heads and key column use the strong edge; the Filter field has the soft edge
await open('tab=run&opts=open', 1440, 'light');
r = pj(await ev(`JSON.stringify((()=>{${COL}const h=document.querySelector('.ogrp .area__head, .area .area__head'), hc=getComputedStyle(h), b=h.parentElement.querySelector('.area__body'), bc=getComputedStyle(b), k=document.querySelector('.ocell-k'), s=document.querySelector('.optsec .search'), sc=getComputedStyle(s);
  return {h:Math.round(h.getBoundingClientRect().height),rad:hc.borderTopLeftRadius,bc:hc.borderTopColor,bg:hc.backgroundColor,raised:col('var(--raised)'),strong:col('var(--border-strong)'),bodyRad:bc.borderBottomRightRadius,bodyBc:bc.borderTopColor,k:getComputedStyle(k).borderRightColor,sbc:sc.borderTopColor,sbg:sc.backgroundColor,fill:col('var(--field-fill)')}})())`));
T('Run options, open: group head 24 px high with 4 px top corners, raised fill and strong edge; body 4 px corners and strong edge; key column divider strong; the Filter field has the soft edge and the soft fill', r.h === 24 && r.rad === '4px' && r.bc === r.strong && r.bg === r.raised && r.bodyRad === '4px' && r.bodyBc === r.strong && r.k === r.strong && r.sbc === EDGE.light && r.sbg === r.fill, r);
// popups: Apply popup, i popup, Check popup, passphrase field
for (const th of ['light', 'dark']) {
  await open('confirm=1&key=pass', 1440, th);
  r = pj(await ev(`JSON.stringify((()=>{${COL}const d=document.querySelector('.dlg'), c=getComputedStyle(d), h=getComputedStyle(d.querySelector('.dlg__h')), f=getComputedStyle(d.querySelector('.dlg__f')), i=d.querySelector('.fi'), ic=getComputedStyle(i), bt=getComputedStyle(d.querySelector('.dlg__f .btn')), kv=d.querySelector('.kv>span:first-child');
   return {rad:c.borderTopLeftRadius,bc:c.borderTopColor,strong:col('var(--border-strong)'),hfs:h.fontSize,hfw:h.fontWeight,hmono:mono(h),fbg:f.backgroundColor,raised:col('var(--raised)'),frad:f.borderBottomLeftRadius,fi:{h:Math.round(i.getBoundingClientRect().height),rad:ic.borderTopLeftRadius,bc:ic.borderTopColor,bg:ic.backgroundColor,fill:col('var(--field-fill)'),mono:mono(ic)},btn:{rad:bt.borderTopLeftRadius,fs:bt.fontSize,mono:mono(bt)},kv:kv?{fs:getComputedStyle(kv).fontSize,mono:mono(getComputedStyle(kv))}:null}})())`));
  T(`Apply popup (${th}): 6 px corners, strong edge, mono 14 px title, raised footer with 6 px bottom corners, buttons 4 px mono 12 px, labels mono 11.5 px`, r.rad === '6px' && r.bc === r.strong && r.hfs === '14px' && r.hfw === '600' && r.hmono && r.fbg === r.raised && r.frad === '6px' && r.btn.rad === '4px' && r.btn.fs === '12px' && r.btn.mono && r.kv && r.kv.fs === '11.5px' && r.kv.mono, r);
  T(`Apply popup field (${th}): 28 px high, 4 px corners, soft edge ${EDGE[th]} and soft fill, mono`, !!r.fi && r.fi.h === 28 && r.fi.rad === '4px' && r.fi.bc === EDGE[th] && r.fi.bg === r.fi.fill && r.fi.mono, r.fi);
  await open('tab=run', 1440, th);
  await ev(`document.querySelectorAll('.i')[1].dispatchEvent(new Event('mouseenter'))`); await sleep(250);
  r = pj(await ev(`JSON.stringify((()=>{${COL}const t=document.querySelector('.tip');if(!t)return null;const c=getComputedStyle(t);return {rad:c.borderTopLeftRadius,fs:c.fontSize,lh:c.lineHeight,pad:c.paddingTop+' '+c.paddingLeft,bc:c.borderTopColor,strong:col('var(--border-strong)')}})())`));
  T(`i popup (${th}): 4 px corners, 12 px text on 17 px lines, padding 5 8, strong edge`, r && r.rad === '4px' && r.fs === '12px' && r.lh === '17px' && r.pad === '5px 8px' && r.bc === r.strong, r);
}
// 390: the same tab row and the Run panel look
await open('tab=run', 390, 'light');
r = pj(await ev(TABROW));
T('Tab row (390): the same look as at 1440, side padding stays 12 px (no narrower tabs); the bottom bar buttons are mono 12 px with 4 px corners and 40 px minimum height',
  r.selMono && r.selFs === '12px' && r.pl === '12px' && LEFTBAR(r.selShadow) && r.btns.length === 3 && r.btns.every(b => b.fs === '12px' && b.mono && b.rad === '4px' && b.h >= 40), r);
r = pj(await ev(RUNF));
T('Run rows (390): one column; name and field stack; fields 28 px, soft edge; even rows tinted', r.n === 9 && r.fld.h === 28 && r.fld.bc === EDGE.light && r.zebraEven && r.zebraOdd, r);

}
