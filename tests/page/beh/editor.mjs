// SPDX-License-Identifier: MIT OR Apache-2.0
// The colours of the text editors. Group: F4 (see sections.json).
// The checks come from the behaviour tests of the first design. Their logic is unchanged.
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import { shared } from './common.mjs';
import { adapt, R_APPLY } from './history_util.mjs';

export default async function (h) {
  const { send, sleep, pj, key, press, click, mouse, center, pill, q1, FP, CHIPTXT, errs, html } = h;
  const { open, openH, ev, T } = adapt(h);
  const { phone, DET, JV, EJ, DEE, MC, RGB, CMD, ARGV, PYRT, inp, hostCheck, untick, TOP, FRQ } = shared(h);
  let r;
// ================= the colours of the files in the editor (12.25) =================
// A token is a range of a highlight of the CSS Custom Highlight API (12.25). The helper reads the ranges that lie inside the code view or
// the editor, by kind: k key, s string, n number or boolean, c comment, h section, p punctuation, j template part, a anchor.
const TOK = `JSON.stringify((()=>{const root=document.querySelector('.pk-code,.yed');const o={};let n=0;for(const c of ['k','s','n','c','h','p','j','a']){const hl=CSS.highlights.get('pk-'+c);o[c]=hl?[...hl].filter(r=>root.contains(r.commonAncestorContainer)).map(r=>r.toString()):[];if(o[c].length)n++}return {tok:o,lang:root.getAttribute('data-lang'),n}})())`;
const DEMO = [
  ['ansible.cfg', 'cfg', 'update-job.yml', 2], ['inventories/production/hosts.yml', 'yml', 'update-job.yml', 1], ['playbooks/job/update-job.yml', 'yml', 'update-job.yml', 2], ['roles/proxy_service/templates/proxy-service.service.j2', 'j2', 'deploy-proxy.yml', 2],
  ['roles/proxy_service/templates/config.hcl.j2', 'j2', 'deploy-proxy.yml', 2], ['roles/job_runner/templates/config.toml.j2', 'j2', 'update-job.yml', 2], ['configs/config.toml', 'toml', 'update-job.yml', 2], ['roles/ops_common/files/logrotate.conf', 'conf', 'rotate-logs.yml', 2],
];
// the hosts file of the fake volume holds keys only, so it has one kind of token
for (const [f, lang, pb, kinds] of DEMO) {
  await open('tab=details&pb=' + pb + '&file=' + encodeURIComponent(f) + '&view=code&theme=light');
  r = pj(await ev(TOK));
  T('Colour: ' + f + ' in the Code view has data-lang ' + lang + ' and at least ' + kinds + ' token kind(s) (' + r.n + ')', r.lang === lang && r.n >= kinds, r);
}
await open('tab=details&file=ansible.cfg&theme=light');
r = pj(await ev(TOK));
T('Colour ansible.cfg (Code view): section names, keys, =, values, comments (# and ;), booleans and numbers are coloured', r.tok.h.join() === '[defaults],[ssh_connection]' && r.tok.k.includes('inventory') && r.tok.k.includes('forks') && r.tok.p.includes('=') && r.tok.n.includes('5') && r.tok.n.includes('True') && r.tok.n.includes('False') && r.tok.c.some(x => /^# Pupitre/.test(x)) && r.tok.c.some(x => /^; This/.test(x)), r.tok);
await open('tab=details&pb=deploy-proxy.yml&file=roles%2Fproxy_service%2Ftemplates%2Fconfig.hcl.j2&theme=light');
r = pj(await ev(TOK));
T('Colour config.hcl.j2 (the name before .j2 is no known language, so plain text with comments and template parts): {{ }} and {% %} parts, the multi-line {# #} comment and # comments; no section and no number', r.tok.j.includes('{{ proxy_service_mode }}') && r.tok.j.some(x => /^\{%/.test(x)) && r.tok.c.some(x => /^\{# Rendered/.test(x)) && r.tok.c.some(x => /^   Every key is explicit/.test(x)) && r.tok.c.some(x => /^# Managed by Ansible/.test(x)) && r.tok.h.length === 0 && r.tok.n.length === 0, Object.fromEntries(Object.entries(r.tok).map(([k, v]) => [k, v.slice(0, 4)])));
await open('tab=details&pb=deploy-proxy.yml&file=roles%2Fproxy_service%2Ftemplates%2Fproxy-service.service.j2&theme=light');
r = pj(await ev(TOK));
T('Colour proxy-service.service.j2 (plain text with comments and template parts): {{ }} parts and the # comments; no section name', r.tok.j.includes('{{ proxy_service_zone }}') && r.tok.c.length >= 3 && r.tok.h.length === 0, Object.fromEntries(Object.entries(r.tok).map(([k, v]) => [k, v.slice(0, 4)])));
await open('tab=details&pb=update-job.yml&file=roles%2Fjob_runner%2Ftemplates%2Fconfig.toml.j2&theme=light');
r = pj(await ev(TOK));
T('Colour config.toml.j2 (the language toml plus the template parts): keys, the quotes of the strings, {{ }} parts (a template part inside a string is a template part) and the comment', r.tok.k.includes('site') && r.tok.k.includes('rpc_url') && r.tok.s.length >= 6 && r.tok.j.includes('{{ job_site }}') && r.tok.c.some(x => /^# Config of the job/.test(x)), Object.fromEntries(Object.entries(r.tok).map(([k, v]) => [k, v.slice(0, 4)])));
await open('tab=details&pb=update-job.yml&file=configs%2Fconfig.toml&theme=light');
r = pj(await ev(TOK));
T('Colour config.toml: table headers, keys, quoted strings and comments (the ${name} text is part of a string)', r.tok.h.includes('[job]') && r.tok.k.includes('zone') && r.tok.s.includes('"${job_site}"') && r.tok.c.some(x => /^# config\.toml/.test(x)) && r.tok.j.length === 0, Object.fromEntries(Object.entries(r.tok).map(([k, v]) => [k, v.slice(0, 4)])));
await open('tab=details&pb=rotate-logs.yml&file=roles%2Fops_common%2Ffiles%2Flogrotate.conf&theme=light');
r = pj(await ev(TOK));
T('Colour logrotate.conf: the block name is a section, the { and } are punctuation, the directives are keys, the number is a number', r.tok.h.includes('/var/log/example/*.log') && r.tok.p.includes('{') && r.tok.k.includes('weekly') && r.tok.k.includes('rotate') && r.tok.n.includes('4'), r.tok);
// the Edit mode: the colours follow the typing
await open('tab=details&file=ansible.cfg&edit=1&theme=light');
r = pj(await ev(TOK));
T('Colour in Edit mode: the editor shows the same tokens as the Code view for ansible.cfg (data-lang cfg)', r.lang === 'cfg' && r.tok.h.length === 2 && r.tok.k.length >= 5 && r.tok.c.length >= 2, r.tok);
await ev(`(()=>{const t=document.querySelector('.yed__ta');t.value='[newsec]\\nalpha = 12\\nbeta = off ; note\\n# top ${'${x}'}\\ngamma = "{{ v }}"\\n';t.dispatchEvent(new Event('input',{bubbles:true}))})()`); await sleep(150);
r = pj(await ev(TOK));
T('Colour while typing: the new text is coloured at once (section, key, number, boolean, ; comment, # comment, template in a quoted value)', r.tok.h.join() === '[newsec]' && r.tok.k.join() === 'alpha,beta,gamma' && r.tok.n.join() === '12,off' && r.tok.c.some(x => x === '; note') && r.tok.c.some(x => /^# top/.test(x)) && r.tok.j.includes('{{ v }}'), r.tok);
T('Colour in Edit mode: the colour view has the text of the text area plus one last line end, so the last line has its height (same lines, no shift)', await ev(`document.querySelector('.yed__hl').textContent===document.querySelector('.yed__ta').value+'\\n'`), null);
T('Colour in Edit mode: the colour view holds its text in one text node and the text area has its own text transparent', await ev(`(()=>{const h=document.querySelector('.yed__hl'),t=document.querySelector('.yed__ta');return h.childNodes.length===1&&h.firstChild.nodeType===3&&getComputedStyle(t).webkitTextFillColor!==getComputedStyle(h).color&&/rgba\\(0, 0, 0, 0\\)|transparent/.test(getComputedStyle(t).webkitTextFillColor+getComputedStyle(t).color)})()`), null);
// a YAML playbook keeps the Plan view
await open('tab=details&pb=update-job.yml&theme=light');
T('Plan view of a playbook: steps, and no code view', await ev(`!!document.querySelector('.pk-step')&&!document.querySelector('.pk-code')`), null);
// the open-ansible.cfg link
await open('tab=run&opts=open&theme=light');
await ev(`document.querySelector('.orow[data-cfgid="defaults:roles_path"] .osrc').click()`); await sleep(300);
r = pj(await ev(`JSON.stringify((()=>{const root=document.querySelector('.pk-code'),mark=root.querySelector('.ln.is-hl');const inLine=c=>{const hl=CSS.highlights.get('pk-'+c);return hl?[...hl].filter(r=>mark&&mark.contains(r.startContainer)).length:0};const outH=(()=>{const hl=CSS.highlights.get('pk-h');return hl?[...hl].filter(r=>root.contains(r.startContainer)&&!(mark&&mark.contains(r.startContainer))).length:0})();return {line:mark?mark.getAttribute('data-line'):'',lang:root.getAttribute('data-lang'),hlTok:inLine('k')+inLine('s')+inLine('p'),other:outH}})())`));
T('The source link ansible.cfg:3 opens the same coloured file with line 3 marked (key, = and value coloured on the line, section names coloured elsewhere)', r.line === '3' && r.lang === 'cfg' && r.hlTok >= 3 && r.other === 2, r);
// contrast of every code colour in the two themes (WCAG AA 4.5), on the code background, on a marked line and in the editor.
// The colour of a kind is the colour of its ::highlight rule. The test reads it with getComputedStyle.
const CTR = `JSON.stringify((()=>{const rgb=s=>(s.match(/[\\d.]+/g)||[]).map(Number),f=x=>{x/=255;return x<=.03928?x/12.92:Math.pow((x+.055)/1.055,2.4)},L=c=>.2126*f(c[0])+.7152*f(c[1])+.0722*f(c[2]);
 const over=(top,base)=>{const a=top.length===4?top[3]:1;return base.map((x,i)=>x*(1-a)+top[i]*a)};
 const root=document.querySelector('.pk-code,.yed');const base=rgb(getComputedStyle(root).backgroundColor).slice(0,3);
 const hlEl=document.querySelector('.pk-code .ln')||root;if(document.querySelector('.pk-code .ln'))hlEl.classList.add('is-hl');
 const mark=over(rgb(getComputedStyle(hlEl).backgroundColor),base);
 const out={};let min=99;for(const c of ['k','s','n','c','h','p','j','a']){const fg=rgb(getComputedStyle(root,'::highlight(pk-'+c+')').color);for(const [name,b] of [['plain',base],['marked',mark]]){const l1=L(fg),l2=L(b),r=Math.round(((Math.max(l1,l2)+.05)/(Math.min(l1,l2)+.05))*100)/100;out[c+':'+name]=r;min=Math.min(min,r)}}
 return {min,out}})())`;
for (const th of ['light', 'dark']) {
  await open('tab=details&pb=deploy-proxy.yml&file=roles%2Fproxy_service%2Ftemplates%2Fconfig.hcl.j2&theme=' + th);
  const a = pj(await ev(CTR));
  await open('tab=details&file=ansible.cfg&edit=1&theme=' + th);
  const c = pj(await ev(CTR));
  T('Contrast of the code colours (' + th + '): each of the 8 kinds >= 4.5 on the code background and on a marked line, in the Code view and in the editor (min ' + Math.min(a.min, c.min) + ')', Object.keys(a.out).length === 16 && Math.min(a.min, c.min) >= 4.5, [a.min, c.min, a.out]);
}
T('The colour view has no animation and no transition (12.25)', await ev(`(()=>{const e=document.querySelector('.yed__hl'),cs=getComputedStyle(e);return (cs.transitionDuration==='0s'||cs.transitionDuration==='')&&(cs.animationName==='none')})()`), null);
T('The editor never catches the key Tab: the text area has no key handler for Tab (the default of the browser moves the focus)', await ev(`(()=>{const t=document.querySelector('.yed__ta');const ev=new KeyboardEvent('keydown',{key:'Tab',bubbles:true,cancelable:true});t.dispatchEvent(ev);return ev.defaultPrevented===false})()`), null);
// banned
const html2 = await ev(`document.documentElement.outerHTML`);
const visible = await ev(`document.body.innerText`);
T('"Last run" and "latest run": 0 hits in the page source and the visible text (also in the idle Run tab)', !/Last run|latest run/i.test(html) && !/Last run|latest run/i.test(html2) && !/Last run|latest run/i.test(visible), null);

}
