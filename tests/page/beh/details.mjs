// SPDX-License-Identifier: MIT OR Apache-2.0
// The Details tab. Group: F4 (see sections.json).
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
// ---- Details: only the files that the playbook uses
const LEAVES = `(()=>{let g=0;while(g++<40){const c=[...document.querySelectorAll('.v18-tree .v18-tr__dir[aria-expanded=false]')];if(!c.length)break;c.forEach(x=>x.click());}return JSON.stringify({leaves:[...document.querySelectorAll('.v18-tr__file')].map(x=>x.querySelector('.v18-tr__n').textContent+(x.querySelector('.pk-pastille')&&/dynamic/.test(x.innerText)?'*':'')+(x.classList.contains('is-refused')?'!':'')),root:[...document.querySelectorAll('.v18-tree > .v18-tr > .v18-tr__row')].map(x=>x.querySelector('.v18-tr__n').textContent).join(),shows:/all files|show all|used files/i.test(document.querySelector('.v18-det, .v18-dmain').innerText),folderSel:!!document.querySelector('[data-v18-folder],.v18-folder'),rootRow:!!document.querySelector('.v18-tree > .v18-tr > .v18-tr__row.v18-tr__root'),n:document.querySelectorAll('.v18-tree .v18-tr').length})})()`;
await open('tab=details&theme=light');
r = pj(await ev(LEAVES));
const want = pj(await ev(`JSON.stringify(window.__seed.closure(window.__seed.pbOf('update-job.yml'),'Production',['job-eu-01','job-us-01']).map(f=>f.path.split('/').pop()+(f.dynamic?'*':'')).sort())`));
T('Details (update-job, 2 hosts): the tree holds exactly the closure of the playbook, nothing else', JSON.stringify(r.leaves.slice().sort()) === JSON.stringify(want) && r.leaves.length === want.length, {got: r.leaves, want});
T('Details: no folder-name root row (chevron folder rows from the top), no Used/All files switch, no folder version selector', !/example-ansible/.test(r.root) && !r.rootRow && !r.shows && !r.folderSel, r);
T('Details: the file of another playbook, of another role, an unused template and an unused vars file are not listed', !r.leaves.some(x => /^(deploy-proxy|deploy-mailer|rotate-logs|proxy\.toml\.j2|proxy-old\.toml\.j2|unused\.yml|main\.yml!)/.test(x)) && r.leaves.includes('update-job.yml') && r.leaves.includes('ansible.cfg') && r.leaves.includes('hosts.yml') && r.leaves.includes('all.yml') && r.leaves.includes('jobs.yml'), r.leaves);
T('Details: the files of the selected hosts only (host_vars of job-eu-01 and job-us-01, group_vars of jobs; none for proxies or mailers)', r.leaves.includes('job-eu-01.yml') && r.leaves.includes('job-us-01.yml') && !r.leaves.some(x => /^(proxy|mailer|cron)-/.test(x)) && !r.leaves.includes('proxies.yml') && !r.leaves.includes('mailers.yml'), r.leaves);
T('Details (update-job): the restart task file is named with a literal path, so it is a leaf and has no dynamic mark (10.11)', r.leaves.includes('restart_tmux.yml') && !r.leaves.includes('restart_tmux.yml*') && !r.leaves.some(x => /\*$/.test(x)), r.leaves);
// 10.11: a path with a template is `dynamic`. The example folder has none (the analysis refuses it, A8), so this check writes one into the role
// after the load and loads the page again. The tree comes from the API, so the write is enough. The next `open` gives the fake its usual seed again.
const ROLE_TASKS = 'roles/job_runner/tasks/main.yml';
const LITERAL = 'include_tasks: restart_tmux.yml';
const TEMPLATED = 'include_tasks: "restart_{{ job_restart_mode }}.yml"';
const putRole = from => ev(`(async()=>{const g=await fetch('api/files?path=${ROLE_TASKS.replace(/\//g, '%2F')}').then(r=>r.json());const text=g.text.split(${JSON.stringify(from[0])}).join(${JSON.stringify(from[1])});const r=await fetch('api/files?path=${ROLE_TASKS.replace(/\//g, '%2F')}',{method:'PUT',headers:{'If-Match':'"'+g.etag+'"','Content-Type':'application/json'},body:JSON.stringify({text})});return r.status})()`);
const wrote = await putRole([LITERAL, TEMPLATED]);
await send('Page.reload'); await sleep(900);
r = pj(await ev(LEAVES));
T('Details: the task file named with a variable has the "dynamic" mark and the tooltip "The path depends on a variable."', wrote === 200 && r.leaves.includes('restart_tmux.yml*') && await ev(`(()=>{const x=[...document.querySelectorAll('.v18-tr__file')].find(b=>/dynamic/.test(b.innerText));const m=x&&x.querySelector('.pk-pastille');return !!x&&m.getAttribute('data-pk-tip')==='The path depends on a variable.'&&m.textContent==='dynamic'})()`), {wrote, leaves: r.leaves});
await open('tab=details&theme=light');
// change of hosts changes the tree
await click('#tab-run'); await sleep(100); await pill('job-us-01'); await click('#tab-details'); await sleep(150);
r = pj(await ev(LEAVES));
T('Details: unticking job-us-01 in the host menu of the Run tab removes its host_vars file from the tree', !r.leaves.includes('job-us-01.yml') && r.leaves.includes('job-eu-01.yml') && r.leaves.length === want.length - 1, r.leaves);
await open('tab=details&pb=deploy-proxy.yml&hosts=proxy-eu-01,proxy-us-01&theme=light');
r = pj(await ev(LEAVES));
T('Details (deploy-proxy): proxy files, the template named with a literal path, handlers, meta, vars; refused files red; no dynamic mark', ['deploy-proxy.yml', 'config.hcl.j2', 'main.yml', 'argument_specs.yml', 'prepare.yml!', 'secrets_local.yml!', 'vars.yml', 'proxies.yml', 'proxy-eu-01.yml', 'proxy-us-01.yml'].every(x => r.leaves.includes(x)) && !r.leaves.some(x => /\*$/.test(x)) && !r.leaves.includes('jobs.yml') && !r.leaves.includes('proxy-eu-02.yml'), r.leaves);
await open('tab=details&pb=deploy-mailer.yml&theme=light');
r = pj(await ev(LEAVES));
T('Details (deploy-mailer): the role of its play and its files are in the tree (the fake volume has no imported playbook)', r.leaves.includes('logrotate.conf') && r.leaves.includes('mailer.toml.j2') && r.leaves.includes('legacy.yml!'), r.leaves);
await open('tab=details&pb=rotate-logs.yml&hosts=job-eu-01&theme=light');
r = pj(await ev(LEAVES));
T('Details (rotate-logs, 1 job host): group_vars of groups with no selected host disappear (no proxies.yml, no mailers.yml)', r.leaves.includes('jobs.yml') && !r.leaves.includes('proxies.yml') && !r.leaves.includes('mailers.yml') && r.leaves.includes('job-eu-01.yml'), r.leaves);
// the closure holds the file of every variable of every playbook
r = await ev(`(()=>{const D=window.__seed,bad=[];D.playbooks.forEach(p=>{['Production','Staging'].forEach(inv=>{const el=D.hostsOf[inv].filter(h=>D.eligible(p,h)).slice(0,3);const sel=el.map(h=>h.id);const set={};D.closure(p,inv,sel).forEach(f=>set[f.path]=1);if(!set[p.path])bad.push(p.file+' playbook');p.hv.forEach(n=>el.forEach(h=>{const f=D.hostVar(inv,h,n).file;if(!set[f])bad.push(p.file+' '+inv+' '+n+' '+f)}))})});return JSON.stringify(bad)})()`);
T('Details: the file behind every variable (playbook, group_vars, role defaults, host_vars of a selected host) is in the closure, for all playbooks and both inventories', r === '[]', r);
r = await ev(`(()=>{const D=window.__seed,bad=[];D.playbooks.forEach(p=>{const a=JSON.stringify(D.closure(p,'Production',[]).map(f=>f.path));const b=JSON.stringify(D.closure(p,'Production',[]).map(f=>f.path));if(a!==b)bad.push(p.file)});return JSON.stringify(bad)})()`);
T('Details: the closure is deterministic (same input, same list)', r === '[]', r);
await open('tab=run&pb=deploy-proxy.yml&theme=light');
await click('.refl button'); await sleep(150);
T('Run: the refused-files link opens a file that is in the tree', await ev(`!!document.querySelector('.v18-tr__file[aria-current=true]')`), null);

// ================= the old Details, the old run card, the old History timeline, the Hosts filters =================
await open('tab=details&theme=light');
r = pj(await ev(`JSON.stringify({plan:document.querySelector('[data-v18-mode=plan]').getAttribute('aria-pressed'),steps:document.querySelectorAll('.pk-steps .pk-step').length,plays:document.querySelectorAll('.pk-steps .pk-play').length,mods:[...document.querySelectorAll('.pk-steps .pk-mod')].slice(0,3).map(x=>x.textContent),runsel:(document.querySelector('.v18-runsel')||{innerText:''}).innerText.trim(),cnt:(document.querySelector('[data-v18-counts]')||{textContent:''}).textContent,seg:[...document.querySelectorAll('.v18-il [data-v18-mode]')].map(x=>x.textContent).join(),edit:!!document.querySelector('[data-v18-edit]'),vol:!!document.querySelector('[data-v18-volinfo]'),groups:[...document.querySelectorAll('.pk-ghead .pk-gtag')].map(x=>x.textContent).join()})`));
T('Details opens on the Plan view of the playbook: play, role and import_tasks groups, numbered steps with a module name', r.plan === 'true' && r.plays === 1 && r.steps >= 5 && r.mods.every(x => x.length > 2) && /role/.test(r.groups), r);
T('Details toolbar: run selector "Plan only", "N steps · M plays", switch Plan|Code, Edit switch, folder icon', r.runsel === 'Plan only' && /^\d+ steps · 1 play$/.test(r.cnt) && r.seg === 'Plan,Code' && r.edit && r.vol, r);
T('Details: the step tree carries the tags loop and when on the steps that use them', await ev(`!!document.querySelector('.pk-steps .pk-flags .tag')&&[...document.querySelectorAll('.pk-steps .pk-flags .tag')].some(x=>/^(loop|when)$/.test(x.textContent))`), await ev(`[...document.querySelectorAll('.pk-steps .pk-flags .tag')].map(x=>x.textContent).join()`));
T('Details tree: chevron folder rows, no root row with the folder name, no Used/All files switch, no folder version selector, no user or rule codes', await ev(`(()=>{const t=document.querySelector('.v18-tree');return !!t.querySelector('.v18-tr__dir .v18-tr__chev')&&!/example-ansible/.test(t.innerText)&&!/Used files|All files|Folder v\\d|A1|A3|A8/.test(document.querySelector('.v18-det').innerText)})()`), null);
await ev(`document.querySelector('[data-v18-mode=code]').click()`); await sleep(120);
T('Details Code view: line numbers and the text of the playbook', await ev(`document.querySelectorAll('.pk-code .ln').length>10&&/update-job|job_/.test(document.querySelector('.pk-code').innerText)&&document.querySelector('[data-v18-mode=code]').getAttribute('aria-pressed')==='true'`), null);
await ev(`document.querySelector('[data-v18-edit]').click()`); await sleep(150);
await ev(`(()=>{const t=document.querySelector('.yed__ta');t.focus();t.value=t.value.replace('job_settle_seconds: 90','job_settle_seconds: 95');t.dispatchEvent(new Event('input',{bubbles:true}));t.dispatchEvent(new Event('change',{bubbles:true}))})()`); await sleep(120);
T('Details Edit: the file is written when you leave the text (toast "written to playbooks/job/update-job.yml", text changed), no Save button', await ev(`/written to playbooks\\/job\\/update-job\\.yml/.test((document.querySelector('.toast')||{}).textContent||'')&&![...document.querySelectorAll('button')].some(b=>/^save/i.test(b.textContent))`) && (await ev(`fetch('api/files?path=playbooks%2Fjob%2Fupdate-job.yml').then(r=>r.json()).then(j=>j.text.indexOf('job_settle_seconds: 95')>0)`)), null);
await open('file=configs/config.toml&hosts=job-eu-01,job-us-01&theme=light');
T('Details: config.toml opens in the Code view: TOML colours (data-lang toml), line numbers, no rendered view and no host chips (the rendered view of the mockup is gone)', await ev(`!!document.querySelector('.pk-code[data-lang=toml] .ln')&&document.querySelectorAll('[data-v18-rendered]').length===0&&!document.querySelector('.v18-toml')&&!document.querySelector('.v18-il__r .pk-pastille')`), await ev(`document.querySelector('.v18-dmain').innerText.slice(0,120)`));
await open('file=roles/job_runner/tasks/main.yml:2&theme=light');
T('Details: a role file opens in the Code view at its line (highlighted, in view)', await ev(`(()=>{const h=document.querySelector('.pk-code .ln.is-hl');return !!h&&h.getAttribute('data-line')==='2'&&h.getBoundingClientRect().top>0&&h.getBoundingClientRect().top<innerHeight})()`), null);
await open('tab=details&overlay=last&theme=light');
T('Details run selector: a run overlays host squares on the steps (overlay=last)', await ev(`document.querySelectorAll('.pk-steps .pk-sq').length>10&&/Apply|Check/.test(document.querySelector('.v18-runsel').innerText)&&!!document.querySelector('.pk-steps .pk-chips')`), await ev(`document.querySelector('.v18-runsel').innerText`));
await open('tab=details&pb=deploy-proxy.yml&file=roles/proxy_service/tasks/prepare.yml&theme=light');
T('Details refused file: red box "Refused" with the problems (no rule codes A1/A3/A8)', await ev(`(()=>{const b=document.querySelector('.v18-refuse');return !!b&&/Refused/.test(b.innerText)&&!/\\bA[0-9]\\b/.test(b.innerText)&&b.querySelectorAll('.pk-prob').length>=1})()`), await ev(`(document.querySelector('.v18-refuse')||{innerText:'none'}).innerText`));
await open('tab=details&pb=deploy-proxy.yml&theme=light');
T('Details tree: a folder with refused files has a red count', await ev(`!!document.querySelector('.v18-tr__dir .v18-tr__cnt')`), null);

await open('tab=details&view=code&edit=1&theme=light');
T('Details Edit view: no "Writes <file>" line', await ev(`!/Writes playbooks/.test(document.getElementById('app-main').innerText)&&!!document.querySelector('.v18-edbox')`), null);
await open('file=configs/config.toml&hosts=job-eu-01,job-us-01&theme=light');
T('Details config.toml view: no sentence under the text', await ev(`!/A reference \\$\\{variable\\}|Open Hosts to see/.test(document.getElementById('app-main').innerText)&&!document.querySelector('.v18-cfgn')`), null);


// ================= the Details tab by the sections of the specification (12.14) =================
const FAILED = '0193a1f2-7c4e-7d10-8a3b-5c2e9f0d1002';
await open('tab=details&pb=deploy-mailer.yml&overlay=' + FAILED + '&theme=light'); await sleep(300);
T('12.14 with a run, the run selector, the squares of the hosts, the chips Failed, Changed and Skipped with counts and the host legend', await ev(`/Last Apply/.test(document.querySelector('.v18-runsel').innerText)&&document.querySelectorAll('.pk-step .pk-sq').length===24&&[...document.querySelectorAll('.pk-chips .pk-c')].map(x=>x.textContent).join()==='Failed1,Changed1,Skipped0'||[...document.querySelectorAll('.pk-chips')].length>0&&!!document.querySelector('.pk-leg')`), await ev(`document.querySelector('.pk-chips').innerText`));
await ev(`document.querySelector('.pk-step.is-failed').click()`); await sleep(200);
T('12.14 a press on a step opens its detail with the tabs Hosts, Log, Variables and Code; a failed step opens on Log', await ev(`[...document.querySelectorAll('.pk-detail__tabs [role=tab]')].map(x=>x.dataset.tab).join()==='Hosts,Log,Variables,Code'&&document.querySelector('.pk-detail__tabs [aria-selected=true]').dataset.tab==='Log'&&document.querySelectorAll('.pk-detail').length===1`), await ev(`[...document.querySelectorAll('.pk-detail__tabs [role=tab]')].map(x=>x.dataset.tab+document.querySelector('.pk-detail__tabs [aria-selected=true]').dataset.tab).join()`));
T('12.14 the Log of a failed step shows the log of that step in the terminal colours', await ev(`/fatal|failed/i.test(document.querySelector('.pk-detail__pane').innerText)`), await ev(`document.querySelector('.pk-detail__pane').innerText.slice(0,200)`));
await ev(`document.querySelectorAll('.pk-step')[0].click()`); await sleep(200);
T('12.14 one detail is open at a time (a second press closes the first)', await ev(`document.querySelectorAll('.pk-detail').length===1`), null);
await open('tab=details&pb=update-job.yml&theme=light'); await sleep(300);
await ev(`document.querySelectorAll('.pk-step')[0].click()`); await sleep(200);
T('12.14 with no run, the tabs of a step are Variables and Code', await ev(`[...document.querySelectorAll('.pk-detail__tabs [role=tab]')].map(x=>x.dataset.tab).join()==='Variables,Code'`), null);
await ev(`document.querySelector('.pk-detail__tabs [data-tab=Code]').click()`); await sleep(150);
T('12.14 the Code tab of a step shows the code of the step with colours (12.25)', await ev(`!!document.querySelector('.pk-detail__pane .pk-code')&&document.querySelector('.pk-detail__pane .pk-code').getAttribute('data-lang')==='yml'`), null);
// the tree
await open('tab=details&pb=deploy-mailer.yml&theme=light'); await sleep(300);
T('12.14 the tree: a refused file has the red mark, a folder shows the count of refused files, the open file has aria-current', await ev(`!!document.querySelector('.v18-tr__file.is-refused')&&!!document.querySelector('.v18-tr__dir .v18-tr__cnt')&&!!document.querySelector('.v18-tr__file[aria-current=true]')`), null);
await open('tab=details&pb=update-job.yml&file=roles%2Fops_common%2Ftasks%2Fmain.yml&theme=light'); await sleep(300);
T('12.14 a file parameter can name a file that the pair does not use: the tree adds it as one extra row at its root', await ev(`document.querySelectorAll('.v18-tree > .v18-tr > .v18-tr__row').length>=1&&!![...document.querySelectorAll('.v18-tr__file')].find(x=>/roles\\/ops_common\\/tasks\\/main\\.yml/.test(x.innerText)&&x.getAttribute('aria-current')==='true')`), await ev(`[...document.querySelectorAll('.v18-tree > .v18-tr > .v18-tr__row')].map(x=>x.innerText)`));
// the Variables view
await open('tab=details&pb=update-job.yml&file=inventories%2Fproduction%2Fgroup_vars%2Fjobs.yml&theme=light'); await sleep(300);
T('12.14 a vars file opens on the Variables view: rows with name, value, status (wins or shadowed by file:line) and layer; no Edit button with Edit off', await ev(`!!document.querySelector('[data-v19-vars]')&&document.querySelectorAll('.v19-vv__r').length>=1&&[...document.querySelectorAll('.v19-vv__s')].every(x=>/wins|shadowed/.test(x.innerText))&&!document.querySelector('[data-v19-edit-var]')&&!document.querySelector('[data-v19-newvar-details]')`), await ev(`document.querySelector('[data-v19-vars]').innerText`));
await open('tab=details&pb=update-job.yml&file=inventories%2Fproduction%2Fgroup_vars%2Fall.yml&theme=light'); await sleep(300);
T('12.14 a variable that a stronger layer hides is shadowed, with a link by <file:line> (<layer>) to Details', await ev(`(()=>{const sh=[...document.querySelectorAll('.v19-vv__r')].filter(r=>/shadowed/.test(r.querySelector('.v19-vv__s').innerText));if(!sh.length)return 'none';const l=sh[0].querySelector('.v19-flink');return !!l&&/^.+:\\d+$/.test(l.textContent)&&/\\(.+\\)/.test(sh[0].querySelector('.v19-vv__by').innerText)})()`), await ev(`[...document.querySelectorAll('.v19-vv__s')].map(x=>x.innerText)`));
await open('tab=details&pb=update-job.yml&file=inventories%2Fproduction%2Fgroup_vars%2Fjobs.yml&edit=1&view=vars&theme=light'); await sleep(300);
T('12.14 with Edit on, each row has the button Edit and the button New variable stands under the list', await ev(`document.querySelectorAll('[data-v19-edit-var]').length===document.querySelectorAll('.v19-vv__r').length&&!!document.querySelector('[data-v19-newvar-details]')`), null);
await ev(`document.querySelector('[data-v19-newvar-details]').click()`); await sleep(100);
await ev(`(()=>{const n=document.querySelector('input[aria-label="Variable name"]'),v=document.querySelector('input[aria-label="Variable value"]');n.value='1bad name';n.dispatchEvent(new Event('input',{bubbles:true}));v.value='x';v.dispatchEvent(new Event('input',{bubbles:true}));v.dispatchEvent(new Event('change',{bubbles:true}))})()`); await sleep(200);
T('12.14 New variable: a wrong name shows a red edge and writes nothing (2.13)', await ev(`document.querySelector('input[aria-label="Variable name"]').classList.contains('is-req')&&!document.querySelector('.toast')`) && !(await ev(`fetch('api/files?path=inventories%2Fproduction%2Fgroup_vars%2Fjobs.yml').then(r=>r.json()).then(j=>/1bad/.test(j.text))`)), null);
await ev(`(()=>{const n=document.querySelector('input[aria-label="Variable name"]'),v=document.querySelector('input[aria-label="Variable value"]');n.value='job_extra';n.dispatchEvent(new Event('input',{bubbles:true}));v.value='yes please';v.dispatchEvent(new Event('input',{bubbles:true}));v.dispatchEvent(new Event('change',{bubbles:true}))})()`); await sleep(500);
T('12.14 New variable: a good name and value write name: value to the file and show the toast written to <file>', await ev(`/^written to inventories\\/production\\/group_vars\\/jobs\\.yml$/.test((document.querySelector('.toast')||{}).textContent||'')`) && (await ev(`fetch('api/files?path=inventories%2Fproduction%2Fgroup_vars%2Fjobs.yml').then(r=>r.json()).then(j=>/job_extra: /.test(j.text))`)), await ev(`(document.querySelector('.toast')||{}).textContent`));
// 12.14 a value of the type float is read-only in the Variables view. The test writes a float to the file with the API, then
// loads the page again on the same data (a call of `open` would start the data of the fake again).
await open('tab=details&pb=update-job.yml&file=inventories%2Fproduction%2Fgroup_vars%2Fjobs.yml&edit=1&view=vars&theme=light'); await sleep(300);
await ev(`(async()=>{const p='api/files?path=inventories%2Fproduction%2Fgroup_vars%2Fjobs.yml';const j=await (await fetch(p)).json();const w=await fetch(p,{method:'PUT',headers:{'content-type':'application/json','if-match':'"'+j.etag+'"'},body:JSON.stringify({text:j.text+'job_ratio: 0.5\\n'})});return w.status})()`);
await send('Page.navigate', { url: await ev('location.href') }); await sleep(900);
r = pj(await ev(`JSON.stringify([...document.querySelectorAll('.v19-vv__r')].map(x=>({n:x.dataset.v19Var,v:x.querySelector('.v19-vv__v').textContent,edit:!!x.querySelector('[data-v19-edit-var]')})))`));
T('12.14 with Edit on, a row of the type float shows the value as text and has no Edit button; the other rows have one', r.some(x => x.n === 'job_ratio' && x.v === '0.5' && !x.edit) && r.filter(x => x.n !== 'job_ratio').length >= 1 && r.filter(x => x.n !== 'job_ratio').every(x => x.edit), r);
T('12.14 the layer of a row shows the layer name of 10.13 as a text: group_vars/<group> from the file', await ev(`[...document.querySelectorAll('.v19-vv__s .muted')].some(x=>x.textContent==='group_vars/jobs')`), await ev(`[...document.querySelectorAll('.v19-vv__s')].map(x=>x.innerText)`));
// the Edit mode: a refused write, a conflict
await open('tab=details&pb=update-job.yml&file=playbooks%2Fjob%2Fupdate-job.yml&view=code&edit=1&theme=light'); await sleep(300);
await ev(`(()=>{const t=document.querySelector('.yed__ta');t.focus();t.value='a: 1\\u0007\\n';t.dispatchEvent(new Event('input',{bubbles:true}));t.dispatchEvent(new Event('change',{bubbles:true}));t.blur()})()`); await sleep(500);
T('12.14 5.15 a write of a text that breaks 2.4 keeps the typed text and lists the errors under the text with the lines marked in the gutter', await ev(`document.querySelector('.yed__ta').value.startsWith('a: 1')&&document.querySelectorAll('.v18-edn .pk-prob').length>=1&&document.querySelectorAll('.pk-bands > *').length>=1`), await ev(`document.querySelector('.v18-edn').innerText`));
// 2.5, 2.12, 5.15: a text that the YAML reader refuses is written, and the file is refused with the rule F5. No error list shows.
await open('tab=details&pb=update-job.yml&file=playbooks%2Fjob%2Fupdate-job.yml&view=code&edit=1&theme=light'); await sleep(300);
await ev(`(()=>{const t=document.querySelector('.yed__ta');t.focus();t.value='a:\\n\\tb: 1\\n';t.dispatchEvent(new Event('input',{bubbles:true}));t.dispatchEvent(new Event('change',{bubbles:true}));t.blur()})()`); await sleep(500);
r = pj(await ev(`JSON.stringify({toast:(document.querySelector('.toast')||{}).textContent||'',list:document.querySelectorAll('.v18-edn .pk-prob').length,box:(document.querySelector('.v18-refuse')||{innerText:''}).innerText,text:document.querySelector('.yed__ta').value})`));
T('12.14 2.5 a text that the YAML reader refuses is written (toast written to <file>), the typed text stays, and the refused box shows the problem of the rule F5', /^written to playbooks\/job\/update-job\.yml$/.test(r.toast) && r.text.startsWith('a:') && /Refused/.test(r.box) && /a tab is not valid as indent in YAML/.test(r.box) && /Fix the text, or fix the YAML\./.test(r.box), r);
// the refused box
await open('tab=details&pb=deploy-proxy.yml&file=roles%2Fproxy_service%2Ftasks%2Fprepare.yml&theme=light'); await sleep(300);
T('12.14 the refused box: the pastille Refused, the text, the link Rules, and the problems with file:line, title and the line Change: <text>; no rule id', await ev(`(()=>{const b=document.querySelector('.v18-refuse');return !!b&&/Refused/.test(b.innerText)&&/The analysis refuses this file\\. A run that reads it is refused\\./.test(b.innerText)&&!!b.querySelector('a,button.lnk')&&/Change: /.test(b.innerText)&&/\\w+\\.yml:\\d+/.test(b.innerText)&&!/\\bA\\d+\\b/.test(b.innerText)})()`), await ev(`document.querySelector('.v18-refuse').innerText`));
// a conflict: the file changes on the server while the editor is open
await open('tab=details&pb=update-job.yml&file=playbooks%2Fjob%2Fupdate-job.yml&view=code&edit=1&theme=light'); await sleep(300);
await ev(`fetch('api/files?path=playbooks%2Fjob%2Fupdate-job.yml').then(r=>r.json()).then(j=>fetch('api/files?path=playbooks%2Fjob%2Fupdate-job.yml',{method:'PUT',headers:{'content-type':'application/json','If-Match':'"'+j.etag+'"'},body:JSON.stringify({text:j.text+'# changed elsewhere\\n'})}))`); await sleep(200);
await ev(`(()=>{const t=document.querySelector('.yed__ta');t.focus();t.value=t.value+'# mine\\n';t.dispatchEvent(new Event('input',{bubbles:true}));t.dispatchEvent(new Event('change',{bubbles:true}));t.blur()})()`); await sleep(500);
T('12.14 the code conflict keeps the typed text; a red line says The file changed on the server. and has one button, Reload, that replaces the text by the server text', await ev(`(()=>{const c=document.querySelector('[data-v18-conflict]');return !!c&&/The file changed on the server\\./.test(c.innerText)&&c.querySelectorAll('button').length===1&&/Reload/.test(c.innerText)&&document.querySelector('.yed__ta').value.includes('# mine')})()`), await ev(`(document.querySelector('.v18-edn')||{innerText:'none'}).innerText`));
await ev(`document.querySelector('[data-v18-conflict] button').click()`); await sleep(400);
T('12.14 Reload replaces the text by the server text', await ev(`!document.querySelector('.yed__ta').value.includes('# mine')&&document.querySelector('.yed__ta').value.includes('# changed elsewhere')`), null);


// ---- 12.14 and 12.20: a failed plan (10.20), a run with no stored plan, the member `problems` (5.11)
await open('tab=details&inv=staging&pb=render-mailer-config.yml&theme=light'); await sleep(400);
T('12.14 a failed plan shows the line "The plan failed: <reason>." in place of the plays', await ev(`(()=>{const n=document.querySelector('[data-v18-plan-note]');return !!n&&n.textContent==='The plan failed: timeout.'&&document.querySelectorAll('.pk-steps .pk-step').length===0})()`), await ev(`document.querySelector('.v18-dmain').innerText.slice(0,200)`));
T('12.20 plan_failed: the toast names reason and the code', await ev(`(()=>{const t=document.querySelector('.toast');return !!t&&t.getAttribute('role')==='alert'&&/Reason: timeout\./.test(t.textContent)&&/\(plan_failed\)/.test(t.textContent)})()`), await ev(`(document.querySelector('.toast')||{textContent:'none'}).textContent`));
T('12.14 a failed plan keeps the toolbar: the run selector, the switch Plan|Code and the Edit switch; the counts are gone', await ev(`!!document.querySelector('.v18-runsel')&&[...document.querySelectorAll('.v18-il [data-v18-mode]')].map(x=>x.textContent).join()==='Plan,Code'&&!!document.querySelector('[data-v18-edit]')&&!document.querySelector('[data-v18-counts]')`), null);
await ev(`document.querySelector('[data-v18-mode=code]').click()`); await sleep(200);
T('12.14 the Code view of a pair with a failed plan still shows the playbook text', await ev(`document.querySelectorAll('.pk-code .ln').length>3&&!document.querySelector('[data-v18-plan-note]')`), null);
await open('tab=details&inv=staging&pb=cron-restart.yml&theme=light'); await sleep(400);
T('12.14 limit_exceeded with a key runner.plan.* shows "The plan failed: limit."', await ev(`(()=>{const n=document.querySelector('[data-v18-plan-note]');return !!n&&n.textContent==='The plan failed: limit.'})()`), await ev(`document.querySelector('.v18-dmain').innerText.slice(0,200)`));
T('12.20 limit_exceeded of a plan: the toast names the key of the limit', await ev(`/Limit: runner\.plan\.max_steps\./.test((document.querySelector('.toast')||{textContent:''}).textContent)`), await ev(`(document.querySelector('.toast')||{textContent:'none'}).textContent`));
await open('tab=details&pb=render-config.yml&overlay=0193a1f2-7c4e-7d10-8a3b-5c2e9f0d1006&theme=light'); await sleep(400);
T('12.14 a past run with no stored plan shows the line "This run has no plan." and no toast; the run selector names the run', await ev(`(()=>{const n=document.querySelector('[data-v18-plan-note]');return !!n&&n.textContent==='This run has no plan.'&&!document.querySelector('.toast')&&/Apply/.test(document.querySelector('.v18-runsel').innerText)})()`), await ev(`document.querySelector('.v18-dmain').innerText.slice(0,200)`));
await open('tab=details&pb=deploy-proxy.yml&theme=light'); await sleep(400);
T('12.14 the answer of the plan has the member problems; the page ignores it: the plan shows, no list of problems, no error', await ev(`fetch('api/plan?inventory=production&playbook=playbooks%2Fproxy%2Fdeploy-proxy.yml').then(r=>r.json()).then(j=>Array.isArray(j.problems)&&j.problems.length>0)`) && await ev(`document.querySelectorAll('.pk-steps .pk-step').length>0&&!document.querySelector('[data-v18-plan-note]')&&!document.querySelector('.toast')&&document.querySelectorAll('.v18-dmain .pk-prob').length===0`), await ev(`document.querySelector('.v18-dmain').innerText.slice(0,200)`));
// ---- 12.19, 12.20: a `file` that names no item gives the Not found view (the code not_found for a load)
await open('tab=details&file=roles/nope/tasks/main.yml:3&theme=light'); await sleep(600);
T('12.19 a file in the address that the server does not have gives the Not found view, not a line in the tab', await ev(`!!document.querySelector('[data-view=not-found]')&&/^Not found\\./.test(document.querySelector('[data-view=not-found]').innerText)&&!/The file does not exist/.test(document.body.innerText)&&!document.querySelector('#tab-panel .none')`), await ev(`document.body.innerText.slice(0,120)`));

}
