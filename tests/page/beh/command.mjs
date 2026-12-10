// SPDX-License-Identifier: MIT OR Apache-2.0
// The command preview. Group: F3 (see sections.json).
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
// ================= rounds 14b, 17 and 18: the command of the terminal follows the page in real time, ONE inline -e JSON line for all the variables =================
const EJL = `(document.querySelector('[data-tm-cmd] [data-tk="e:vars"]')||{}).textContent||null`;
const FLASH = `[...document.querySelectorAll('[data-tm-cmd] .t-flash')].map(e=>e.textContent)`;
const ENAMES = `[...document.querySelectorAll('[data-tm-cmd] [data-tk^="e:"]')].map(e=>e.getAttribute('data-tk').slice(2))`;
const UBO = (o = {}) => { const d = { job_image: 'registry.example.test/job', job_build: true, restart: true, job_rustflags: '-C target-cpu=native', job_settle_seconds: 90, job_log_level: 'info', job_features: ['metrics'], ...o }; Object.keys(d).forEach(k => { if (d[k] === null) delete d[k]; }); return d; };
// the exact command of each demo playbook, as a user would read it
const EXPECT = {
  'update-job.yml': ['ansible-playbook', '  -i inventories/production/hosts.yml', '  --limit job-eu-01,job-us-01', EJ({"job_image": "registry.example.test/job", "job_build": true, "restart": true, "job_rustflags": "-C target-cpu=native", "job_settle_seconds": 90, "job_log_level": "info", "job_features": ["metrics"]}), '  playbooks/job/update-job.yml'],
  'cron-restart.yml': ['ansible-playbook', '  -i inventories/production/hosts.yml', '  --limit cron-eu-01', EJ({"cron_schedule": "0 0,12 * * *", "cron_user": "job"}), '  playbooks/ops/cron-restart.yml'],
  'deploy-mailer.yml': ['ansible-playbook', '  -i inventories/production/hosts.yml', '  --limit mailer-eu-01,mailer-us-01', EJ({"mailer_start_timeout": 60}), '  playbooks/mailer/deploy-mailer.yml'],
  'deploy-proxy.yml': ['ansible-playbook', '  -i inventories/production/hosts.yml', '  --limit proxy-eu-01,proxy-eu-02,proxy-eu-03', EJ({"proxy_drain_seconds": 30, "proxy_restart": true}), '  playbooks/proxy/deploy-proxy.yml'],
  'render-mailer-config.yml': ['ansible-playbook', '  -i inventories/production/hosts.yml', '  --limit mailer-eu-01,mailer-us-01', EJ({"mailer_config_template": "mailer.toml.j2"}), '  playbooks/mailer/render-mailer-config.yml'],
  'rotate-logs.yml': ['ansible-playbook', '  -i inventories/production/hosts.yml', '  --limit proxy-eu-01,proxy-eu-02,proxy-eu-03', EJ({"log_keep_days": 14}), '  playbooks/ops/rotate-logs.yml'],
  'restart-service.yml': ['ansible-playbook', '  -i inventories/production/hosts.yml', '  --limit job-eu-01,job-us-01', EJ({"target_group": "jobs", "restart_wait": 10}), '  playbooks/ops/restart-service.yml'],
};
for (const [f, L] of Object.entries(EXPECT)) {
  await open('tab=run&pb=' + f + '&theme=light');
  const got = await ev(CMD);
  T('One -e JSON line (' + f + '): the command of the idle preview is exactly the expected block (one argument per line, ONE -e \'{...}\' line for all the variables, playbook last)', got === L.join(' \\\n'), got);
}
await open('tab=run&theme=light');
// ONE JSON object for all the variables: exact types, table order; a POSIX shell and python read it back to the same value
await open('tab=run&theme=light');
{
  const c = await ev(CMD), a = ARGV(c), py = PYRT(c);
  const exp = ['-i', 'inventories/production/hosts.yml', '--limit', 'job-eu-01,job-us-01', '-e', JSON.stringify(UBO()).replace(/","/g, '", "'), 'playbooks/job/update-job.yml'];
  T('One -e JSON line: a POSIX shell (bash) reads the idle command back to 7 arguments, the -e argument is the JSON object', a.st === 0 && a.a.length === 7 && JSON.stringify(a.a.slice(0, 5)) === JSON.stringify(exp.slice(0, 5)) && JSON.stringify(JSON.parse(a.a[5])) === JSON.stringify(UBO()) && a.a[6] === exp[6], a);
  const ty = Object.entries(py.e || {}).map(([k, v]) => k + ':' + (Array.isArray(v) ? 'array' : typeof v));
  T('One -e JSON line: python shlex.split + json.loads give the expected dict (defaults), keys in table order, exact types (text string, bool, number, list); exactly one -e JSON argument', py.n === 1 && JSON.stringify(py.e) === JSON.stringify(UBO()) && ty.join() === 'job_image:string,job_build:boolean,restart:boolean,job_rustflags:string,job_settle_seconds:number,job_log_level:string,job_features:array', [py, ty]);
  T('One -e JSON line: no "-e name=value" line any more (every -e argument is the one JSON object)', !/ -e [^'@]/.test(c) && (c.match(/^ {2}-e /gm) || []).length === 1, c);
}

// quoting: a value with a space, a single quote, double quotes, a backslash, a dollar sign and non-ASCII characters
await inp('job_commit', 'a b'); await inp('job_note', `it's a "note" $HOME \\ é✓`); await sleep(60);
{
  const c = await ev(CMD), a = ARGV(c), py = PYRT(c), want = { job_commit: 'a b', ...UBO(), job_note: `it's a "note" $HOME \\ é✓` };
  T('One -e JSON line (edited: a space, a single quote, double quotes, a backslash, a dollar sign, non-ASCII): python shlex.split + json.loads give the expected dict', py.n === 1 && JSON.stringify(py.e) === JSON.stringify(want) && py.e.job_note === `it's a "note" $HOME \\ é✓`, [c, py]);
  T('One -e JSON line (edited): bash reads the line back to the same JSON, nothing expands ($HOME stays), the single quote is written as \'\\\'\' in the shown text', a.st === 0 && JSON.stringify(JSON.parse(a.a[5])) === JSON.stringify(want) && /it'\\''s a \\"note\\" \$HOME/.test(c), [c, a]);
  const keys = Object.keys(py.e || {});
  T('One -e JSON line (edited): the keys follow the order of the variable table (job_commit first, job_note last)', keys.join() === 'job_commit,job_image,job_build,restart,job_rustflags,job_settle_seconds,job_log_level,job_features,job_note', keys);
  T('One -e JSON line (edited): the JSON block is one line for each key (no newline inside a value) and the non-ASCII characters are written as they are, not as \\u escapes', c.split('\n').length === Object.keys(py.e).length + 6 && /é✓/.test(c) && !/\\u00e9/.test(c), c);
}
await inp('job_commit', ''); await inp('job_note', ''); await sleep(60);
{
  const c = await ev(CMD), py = PYRT(c);
  T('One -e JSON line (empty values omitted): emptying the variables gives the default object again, without job_commit and job_note (no empty value, no stray comma)', c === EXPECT['update-job.yml'].join(' \\\n') && py.n === 1 && JSON.stringify(py.e) === JSON.stringify(UBO()) && !/job_commit|job_note|""/.test(c), [c, py]);
}
await open('tab=run&pb=render-mailer-config.yml&theme=light');
await inp('mailer_config_template', ''); await sleep(60);
{
  const c = await ev(CMD);
  T('One -e JSON line: when no variable has a value there is no -e line at all', !/-e /.test(c) && c === ['ansible-playbook', '  -i inventories/production/hosts.yml', '  --limit mailer-eu-01,mailer-us-01', '  playbooks/mailer/render-mailer-config.yml'].join(' \\\n') && (await ev(ENAMES)).length === 0, c);
}

// realtime typing and flash
await open('tab=run&theme=light');
await inp('job_settle_seconds', '1'); await sleep(40);
let v1 = await ev(EJL); await inp('job_settle_seconds', '12'); await sleep(40);
let v2 = await ev(EJL); await inp('job_settle_seconds', '123'); await sleep(40);
let v3 = await ev(EJL);
T('Realtime: typing in a field updates the -e JSON line on each input event (3 successive events, no change event)', v1 === EJ(UBO({ job_settle_seconds: 1 })) && v2 === EJ(UBO({ job_settle_seconds: 12 })) && v3 === EJ(UBO({ job_settle_seconds: 123 })), [v1, v2, v3]);
T('Realtime: the changed variable flashes the -e JSON line (indent, -e and the whole object are one flashing group), and nothing else flashes', JSON.stringify(await ev(FLASH)) === JSON.stringify([EJ(UBO({ job_settle_seconds: 123 }))]), await ev(FLASH));
T('Realtime: the flash lasts 600 ms (animation tmflash) and the class goes at the next rebuild', await ev(`(()=>{const e=document.querySelector('[data-tm-cmd] .t-flash');return !!e&&getComputedStyle(e).animationDuration==='0.6s'&&getComputedStyle(e).animationName==='tmflash'})()`), null);
await sleep(700);
await inp('job_log_level', ''); await sleep(40);
T('Realtime: an empty variable is not sent: its key leaves the JSON line at once and the line flashes (it changed)', !/job_log_level/.test(await ev(CMD)) && JSON.stringify(await ev(FLASH)) === JSON.stringify([EJ(UBO({ job_settle_seconds: 123, job_log_level: null }))]), [await ev(CMD), await ev(FLASH)]);
await inp('job_log_level', 'debug'); await sleep(40);
T('Realtime: a text value appears in the JSON line as a string, the line flashes', (await ev(EJL)) === EJ(UBO({ job_settle_seconds: 123, job_log_level: 'debug' })) && (await ev(FLASH)).length === 1, [await ev(EJL), await ev(FLASH)]);
await click('[role=switch][aria-label=restart]'); await sleep(60);
T('Realtime: a toggle updates the line at once (restart is false, a JSON boolean) and the line flashes', (await ev(EJL)) === EJ(UBO({ job_settle_seconds: 123, job_log_level: 'debug', restart: false })) && (await ev(FLASH)).length === 1, [await ev(EJL), await ev(FLASH)]);
await inp('job_features', 'metrics, traces'); await sleep(60);
T('Realtime: a list field updates the line (JSON array)', (await ev(EJL)) === EJ(UBO({ job_settle_seconds: 123, job_log_level: 'debug', restart: false, job_features: ['metrics', 'traces'] })), await ev(EJL));
await sleep(700);
const EDITED = UBO({ restart: false, job_settle_seconds: 123, job_log_level: 'debug', job_features: ['metrics', 'traces'] });
await untick('job-eu-01');
T('Realtime: a host menu change updates --limit and flashes it, nothing else flashes in the command', (await ev(CMD)) === MC('production', 'job-us-01', 'playbooks/job/update-job.yml', false, EDITED) && await ev(`(()=>{const f=[...document.querySelectorAll('[data-tm-cmd] .t-flash')];return f.length===1&&f[0].getAttribute('data-tk')==='limit'})()`), [await ev(CMD), await ev(`[...document.querySelectorAll('.t-flash')].map(e=>e.getAttribute('data-tk')).join()`)]);
await untick('job-eu-01');
T('Realtime: adding the host again puts it back in --limit', (await ev(CMD)) === MC('production', 'job-eu-01,job-us-01', 'playbooks/job/update-job.yml', false, EDITED), await ev(CMD));
// check form on hover and focus
T('Check form: by default the command is the Apply form, without --check and --diff', !/--check|--diff/.test(await ev(CMD)), await ev(CMD));
await hostCheck(true); await sleep(60);
T('Check form: hover on Check puts `--check --diff` on the FIRST line, after `ansible-playbook` (one space between each word); the playbook stays the last line; the -e line is unchanged', (await ev(CMD)) === MC('production', 'job-eu-01,job-us-01', 'playbooks/job/update-job.yml', true, EDITED), await ev(CMD));
await hostCheck(false); await sleep(60);
T('Check form: leaving Check removes --check and --diff', !/--check|--diff/.test(await ev(CMD)), await ev(CMD));
await ev(`document.querySelector('#btn-check').focus()`); await sleep(60);
T('Check form: keyboard focus on Check shows --check and --diff, blur removes them', /--check/.test(await ev(CMD)) && /--diff/.test(await ev(CMD)) && (await ev(`document.querySelector('#btn-check').blur()`), await sleep(60), !/--check|--diff/.test(await ev(CMD))), await ev(CMD));
T('Check form: the --check and --diff tokens do not flash, the colours stay (flag cyan)', await ev(`(()=>{document.querySelector('#btn-check').dispatchEvent(new MouseEvent('mouseenter'));const f=['--check','--diff'].map(t=>[...document.querySelectorAll('[data-tm-cmd] span')].find(x=>x.textContent===t));const ok=f.every(e=>!!e&&getComputedStyle(e).color==='${RGB.cyan}'&&!e.classList.contains('t-flash'));document.querySelector('#btn-check').dispatchEvent(new MouseEvent('mouseleave'));return ok})()`), null);
// selectors
await click('#v18-sel'); await sleep(150);
await ev(`(()=>{const m=document.querySelector('.v18-menu');[...m.querySelectorAll('.menu__group')].forEach(b=>{if(b.getAttribute('aria-expanded')!=='true')b.click()});[...m.querySelectorAll('.menu__item')].find(b=>/deploy-mailer/.test(b.dataset.pb)).click()})()`); await sleep(200);
T('Realtime: the playbook selector changes the playbook path and the -e JSON line in the command and flashes the path', (await ev(CMD)) === EXPECT['deploy-mailer.yml'].join(' \\\n') && await ev(`!!document.querySelector('[data-tm-cmd] [data-tk=pb].t-flash')`), await ev(CMD));
await click('#v18-sel'); await sleep(150);
await ev(`(()=>{const m=document.querySelector('.v18-menu');[...m.querySelectorAll('.menu__group')].forEach(b=>{if(b.getAttribute('aria-expanded')!=='true')b.click()});const g=[...m.querySelectorAll('.menu__group')].find(b=>/staging|test/.test(b.querySelector('.menu__text').textContent));const t=g&&g.nextElementSibling.querySelector('.menu__item');if(t)t.click();else document.body.click()})()`); await sleep(200);
T('Realtime: the inventory selector changes the inventory path in the command (when another inventory exists)', await ev(`/inventories\\/(production|staging|test)\\//.test(${CMD})`), await ev(CMD));
// secret: never inline
await open('tab=run&pb=update-job.yml&theme=light');
T('Secret: with no secret variable the command has no -e @secrets.json, and no key, passphrase or vault password', !/secrets\.json|passphrase|vault|BEGIN|PRIVATE/i.test(await ev(CMD)), await ev(CMD));
// The three checks "Secret: ..." of the mockup are removed. They test a Run variable that the demo data marks as secret and a line `-e @secrets.json`.
// The specification has neither (12.8 says that the command shows no key, no passphrase and no vault password).
// frozen command
// The pair of Staging has one host that connects with `local`: a Check on it starts at once, with no popup and no key (12.9).
await open('inv=staging&pb=update-job.yml&theme=light');
await inp('job_settle_seconds', '45'); await sleep(40);
await click('#btn-check'); await sleep(900);
const FROZEN = MC('staging', 'job-stg-01', 'playbooks/job/update-job.yml', true, UBO({ job_settle_seconds: 45 }));
r = pj(await ev(`JSON.stringify({l:[...document.querySelectorAll('#tm-scr .tml--cmd')].map(x=>x.innerText),n:document.querySelectorAll('#tm-scr .tml--cmdv').length})`));
T('Frozen: at the start of a Check the command of that run is in the panel: --check and --diff, the -e JSON line of that moment, no vars.json', r.l[0] === FROZEN && r.n === 0 && !/vars\.json/.test(r.l.join('\n')), r);
await inp('job_settle_seconds', '99'); await sleep(100);
r = pj(await ev(`JSON.stringify({l:[...document.querySelectorAll('#tm-scr .tml--cmd')].map(x=>x.innerText),pv:!!document.querySelector('[data-tm-cmd]')})`));
T('Frozen: while the run is displayed the command no longer follows the form (a new value does not change it; the host chip is off during a run, so a host cannot change)', r.l[0] === FROZEN && !r.pv && await ev(`document.querySelector('#host-chip').disabled||document.querySelector('#host-chip').getAttribute('aria-disabled')==='true'`), r);
await click('#btn-stop'); await sleep(900);
T('Frozen: the command stays after the run ends (Stop), the Run panel still shows the run', await ev(`/--check/.test(document.querySelector('#tm-scr .tml').innerText)&&!!document.querySelector('.rp19__h')`), null);
// the command of a past run in the History view
// The History tab belongs to F4. A past run shows the `command` member of its record (12.8, 4.35).
const REC = await (await fetch(h.base + '/api/runs/0193a1f2-7c4e-7d10-8a3b-5c2e9f0d1001')).json();
await open('tab=history&run=0193a1f2-7c4e-7d10-8a3b-5c2e9f0d1001&theme=light'); await sleep(400);
r = pj(await ev(`JSON.stringify({full:document.querySelector('.fr19 .tm19__scr .tml--cmd').innerText})`));
T('Past run in the History view: shows its own recorded command (its inventory, playbook, hosts, type, its own -e values), not the form', r.full === REC.command && REC.mode === 'check', [r, REC.command]);

T('No vars.json anywhere: the page text and the terminal never say "vars.json"', !/vars\.json/.test(await ev(`document.body.innerText`)) && !/vars\.json/.test(html), null);

// ================= the command as a shell command, one argument per line =================
await open('tab=run&theme=light');
let cm = await ev(CMD); let cl = cm.split('\n');
T('Command lines (idle): the program on the first line, then -i, --limit, the ONE -e JSON line, the playbook path last (13 lines: the JSON block is 9 lines, 7 keys); two-space indent; only the program, -i, --limit and the closing }\' lines end with " \\", no backslash inside the block', cl.length === 13 && cl[0] === 'ansible-playbook \\' && /^ {2}-i inventories\/production\/hosts\.yml \\$/.test(cl[1]) && /^ {2}--limit job-eu-01,job-us-01 \\$/.test(cl[2]) && cl[3] === "  -e '{" && cl.slice(4, 11).every((x, i) => /^ {4}"[a-z_]+": .*[^\\\\]$/.test(x) && (i < 6 ? /,$/.test(x) : !/,$/.test(x))) && cl[11] === "  }' \\" && cl[12] === '  playbooks/job/update-job.yml', cl);
await hostCheck(true); await sleep(60);
cl = (await ev(CMD)).split('\n');
T('Command lines (Check form): the first line is exactly `ansible-playbook --check --diff \`, the playbook is the last line with no backslash (13 lines, same count as Apply)', cl.length === 13 && cl[0] === 'ansible-playbook --check --diff \\' && /^ {2}-i inventories\/production\/hosts\.yml \\$/.test(cl[1]) && /^ {2}--limit /.test(cl[2]) && cl[3] === "  -e '{" && cl[11] === "  }' \\" && cl[12] === '  playbooks/job/update-job.yml', cl);
await hostCheck(false); await sleep(60);
T('Command lines: the backslash is a separate dim grey token, not in the colour of the argument before it (limit yellow, flag cyan, path white)', await ev(`(()=>{const c=e=>getComputedStyle(e).color,sp=[...document.querySelectorAll('[data-tm-cmd] span')],bs=sp.filter(x=>x.textContent==='\\\\');const lim=document.querySelector('[data-tk=limit]'),pb=document.querySelector('[data-tk=inv]');return bs.length===4&&bs.every(x=>c(x)==='${RGB.dim}')&&c(lim)==='${RGB.ch}'&&c(pb)==='${RGB.white}'&&!lim.textContent.includes('\\\\')&&!pb.textContent.includes('\\\\')})()`), await ev(`[...document.querySelectorAll('[data-tm-cmd] span')].map(x=>x.textContent).join('|')`));
T('Command lines: no blank line, no "# vars.json", no JSON block under the command', await ev(`(()=>{const c=document.querySelector('[data-tm-cmd]'),b=c.nextElementSibling;return !document.querySelector('[data-tm-vars]')&&b&&b.textContent.trim()===''&&b.nextElementSibling.textContent==='No output yet'&&!/#/.test(c.textContent)})()`), null);
await inp('job_log_level', ''); await sleep(60);
cl = (await ev(CMD)).split('\n');
T('Command lines: an empty variable leaves the line count and the backslashes as they are (12 lines, 6 keys; 4 lines end with " \\", the last does not) and no empty value in the JSON', cl.length === 12 && cl.filter(x => / \\$/.test(x)).length === 4 && !/\\$/.test(cl[11]) && !cl.some(x => /job_log_level/.test(x)), cl);
// The key of an empty variable is not in the JSON line (above), so the variable gets a value again: the check reads the colour of its key.
await inp('job_log_level', 'info'); await sleep(60);
T('Colours: the -e flag is cyan; in the JSON line the keys are cyan, the strings green, the numbers orange, the booleans magenta, the punctuation dim grey, the quotes around the JSON dim grey', await ev(`(()=>{const c=e=>getComputedStyle(e).color,g=document.querySelector('[data-tm-cmd] [data-tk="e:vars"]'),k=[...g.children],f=t=>k.find(x=>x.textContent===t);return c(f('-e'))==='${RGB.cyan}'&&c(f('"job_image"'))==='${RGB.cyan}'&&c(f('"registry.example.test/job"'))==='${RGB.str}'&&c(f('90'))==='rgb(255, 166, 87)'&&c(f('true'))==='${RGB.mag}'&&c(f('"metrics"'))==='${RGB.str}'&&c(f('{'))==='${RGB.dim}'&&c(f(','))==='${RGB.dim}'&&c(f("'"))==='${RGB.dim}'&&c(f('"job_log_level"'))==='${RGB.cyan}'})()`), await ev(`document.querySelector('[data-tm-cmd] [data-tk="e:vars"]').innerHTML.slice(0,400)`));
// the same text in the frozen run, in the idle preview and in the copy
await open('pb=deploy-proxy.yml&hosts=proxy-eu-01,proxy-eu-02,proxy-eu-03&theme=light', 390);
r = pj(await ev(`JSON.stringify((()=>{const l=document.querySelector('[data-tk=limit]'),rg=document.createRange(),br=[];let top=null,prev='';const tw=document.createTreeWalker(l,4);let n;while((n=tw.nextNode())){for(let i=0;i<n.length;i++){rg.setStart(n,i);rg.setEnd(n,i+1);const t=Math.round(rg.getBoundingClientRect().top);if(top!==null&&t>top+2)br.push(prev);top=t;prev=n.data[i]}}return {wbr:l.querySelectorAll('wbr').length,lines:l.getClientRects().length,br,sw:document.documentElement.scrollWidth,iw:innerWidth,bs:[...document.querySelectorAll('[data-tm-cmd] span')].filter(x=>x.textContent==='\\\\').length,nl:document.querySelector('[data-tm-cmd]').textContent.split('\\n').length}})())`));
T('Long --limit (390): the list wraps inside its line at the commas (break opportunity after each comma, the wrap happens after a comma), no new backslash, no page overflow', r.wbr === 2 && r.lines > 1 && r.br.length >= 1 && r.br.every(c => c === ',') && r.bs === 4 && r.nl === 8 && r.sw <= r.iw, r);
await open('state=failed&pb=deploy-proxy.yml&theme=light', 390);
await click('[data-tm-wrap]'); await sleep(150);
T('390 with Wrap off: the long command lines scroll inside the terminal, the page does not overflow', await ev(`(()=>{const s=document.querySelector('#tm-scr');return s.scrollWidth>s.clientWidth+10&&document.documentElement.scrollWidth<=innerWidth+1})()`), null);
// copy and download
await open('inv=staging&pb=update-job.yml&theme=light');
await inp('job_settle_seconds', '45'); await inp('job_commit', 'a b'); await inp('job_note', `it's a "note" $HOME é✓`); await inp('job_log_level', ''); await sleep(40);
await click('#btn-check'); await sleep(900);
await ev(`(()=>{window.__cp=[];window.__dl=[];Object.defineProperty(navigator,'clipboard',{value:{writeText:t=>{window.__cp.push(t);return Promise.resolve()}},configurable:true});HTMLAnchorElement.prototype.click=function(){window.__dl.push(decodeURIComponent((this.href||'').replace(/^data:[^,]*,/,'')));};})()`);
await click('[data-tm-copy]'); await click('[data-tm-download]'); await sleep(150);
r = pj(await ev(`JSON.stringify({cp:window.__cp[0]||'',dl:window.__dl[0]||'',shown:document.querySelector('#tm-scr .tml--cmd').innerText})`));
const cmdBlock = r.shown;
const sh = spawnSync('bash', ['-n'], { input: cmdBlock + '\n' });
T('Copy: the copied text starts with the command exactly as shown (with its backslashes), and bash accepts it as one valid multi-line command', r.cp.startsWith(cmdBlock + '\n') && /^ansible-playbook --check --diff \\\n {2}-i /.test(r.cp) && /\n {2}playbooks\/job\/update-job\.yml\n/.test(r.cp) && sh.status === 0, { cmdBlock, st: sh.status, err: String(sh.stderr) });
{
  const a = ARGV(cmdBlock);
  const py = PYRT(cmdBlock), want = { job_commit: 'a b', ...UBO({ job_settle_seconds: 45, job_log_level: null }), job_note: `it's a "note" $HOME é✓` };
  T('Copy (edited state: a space, a single quote, double quotes, a dollar sign, non-ASCII; log level empty): python shlex.split of the copied command + json.loads of the -e argument give the expected dict, bash gives the same argv, --check and --diff are arguments', a.st === 0 && py.n === 1 && JSON.stringify(py.e) === JSON.stringify(want) && JSON.stringify(JSON.parse(a.a[7])) === JSON.stringify(want) && py.argv.includes('--check') && py.argv.includes('--diff') && !('job_log_level' in py.e), { a, py, want });
  T('Copy: no -e @vars.json, no vars.json block, no "-e name=value" line and no secret in the copied text', !/vars\.json|hunter2|BEGIN/.test(r.cp) && !/ -e [^'@]/.test(cmdBlock), r.cp.slice(0, 300));
}
T('Download .log: the command is the first block of the file (the same text as Copy), and no escape code', r.dl.startsWith(cmdBlock + '\n') && !/\x1b/.test(r.dl), r.dl.slice(0, 120));
// a text selection is copied as it is
await ev(`(()=>{const e=document.querySelector('#tm-scr .tml--cmd'),rg=document.createRange();rg.setStart(e.querySelector('span'),0);rg.setEnd(e.childNodes[3],e.childNodes[3].childNodes.length||1);const s=getSelection();s.removeAllRanges();s.addRange(rg);window.__cp=[]})()`);
const selT = await ev(`getSelection().toString()`);
await click('[data-tm-copy]'); await sleep(100);
T('Copy with a selection in the terminal: only the selected text is copied', selT.length > 5 && (await ev(`window.__cp[0]`)) === selT && selT.length < cmdBlock.length, [selT, await ev(`window.__cp[0]`)]);
// recorded run
await open('state=check&theme=light');
T('Past run: the recorded command has the same line structure (backslashes, the -e JSON block over several lines, the playbook last; a Check has --check --diff on the first line)', await ev(`(()=>{const L=document.querySelector('#tm-scr .tml--cmd').innerText.split('\\n'),j=L.indexOf("  }' \\\\");return L[0]==='ansible-playbook --check --diff \\\\'&&/^ {2}-i inventories\\//.test(L[1])&&/^ {2}--limit /.test(L[2])&&L[3]==="  -e '{"&&j>4&&L.slice(4,j).every(x=>/^ {4}"/.test(x)&&!/\\\\$/.test(x))&&/^ {2}playbooks\\/.*\\.yml$/.test(L[j+1])&&j===L.length-2})()`), await ev(`document.querySelector('#tm-scr .tml--cmd').innerText`));
T('Past run: the backslash tokens are dim grey, the program bold white', await ev(`(()=>{const e=document.querySelector('#tm-scr .tml--cmd'),b=[...e.querySelectorAll('span')].filter(x=>x.textContent==='\\\\');return b.length>=4&&b.every(x=>getComputedStyle(x).color==='${RGB.dim}')&&getComputedStyle(e.firstChild).color==='${RGB.white}'&&+getComputedStyle(e.firstChild).fontWeight>=700})()`), null);

// ================= no host selected never prints an empty --limit =================
await open('tab=run&sel=none&theme=light');
{
  const c0 = await ev(CMD);
  r = pj(await ev(`JSON.stringify({chip:document.querySelector('#host-chip').innerText.replace(/\\s+/g,' ').trim(),dot:(document.querySelector('#host-chip [data-hosts-warn=none]')||{}).title||null,dotc:(()=>{const d=document.querySelector('#host-chip .dt--warn');return d?getComputedStyle(d).backgroundColor:null})(),c:[document.querySelector('#btn-check').disabled,document.querySelector('#btn-check').title],a:[document.querySelector('#btn-apply').disabled,document.querySelector('#btn-apply').title],warn:(()=>{const w=document.querySelector('[data-tm-cmd] .t-warn');return w?[w.textContent,getComputedStyle(w).color]:null})(),copy:!!document.querySelector('[data-tm-copy]')})`));
  T('No host selected: the command has no --limit at all (an empty limit would mean every host); one amber comment line "# select at least one host" replaces it', !/--limit/.test(c0) && /^# {3}select at least one host$/m.test(c0) && r.warn && /select at least one host/.test(r.warn[0]) && r.warn[1] === 'rgb(255, 180, 84)' && !/ \\$/.test(c0.split('\n').find(x => /select at least one/.test(x))), [c0, r.warn]);
  const lines = c0.split('\n'), argv = ARGV(c0);
  T('No host selected: the whole block is a comment: every line starts with #, a paste runs nothing (no output, no command on any host)', lines.every(x => x.charAt(0) === '#') && !/\\$/.test(lines[lines.length - 1]) && argv.st === 0 && argv.a.length === 0 && !c0.split('\n').some(x => /^ansible-playbook/.test(x)), [c0, argv]);
  T('No host selected: the chip says "0 / 2 hosts" with an amber dot titled "Select at least one host"', r.chip === '0 / 2 hosts' && r.dot === 'Select at least one host' && r.dotc !== null, r);
  T('No host selected: Check and Apply are disabled with the title "Select at least one host"', r.c[0] && r.a[0] && r.c[1] === 'Select at least one host' && r.a[1] === 'Select at least one host', r);
}
// untick by hand, then reselect
await open('tab=run&theme=light');
await untick('job-eu-01'); await untick('job-us-01');
T('No host selected (unticked by hand in the host menu): the amber comment replaces --limit and Check and Apply are disabled', !/--limit/.test(await ev(CMD)) && /select at least one host/.test(await ev(CMD)) && await ev(`document.querySelector('#btn-check').disabled&&document.querySelector('#btn-apply').disabled`), await ev(CMD));
await untick('job-us-01');
T('Reselecting one host restores --limit at once and enables Check and Apply', (await ev(CMD)) === MC('production', 'job-us-01', 'playbooks/job/update-job.yml') && await ev(`!document.querySelector('#btn-check').disabled&&!document.querySelector('#btn-apply').disabled&&document.querySelector('#btn-check').title===''`), await ev(CMD));
await untick('job-eu-01');
T('All targeted hosts selected: --limit lists them all explicitly (never omitted, never "all")', (await ev(CMD)) === MC('production', 'job-eu-01,job-us-01', 'playbooks/job/update-job.yml') && !/--limit all\b/.test(await ev(CMD)), await ev(CMD));
await open('tab=hosts&sel=none&theme=light');
T('Hosts tab with no host selected: one line "No host selected" and no host table', await ev(`!document.querySelector('.mx,.ht,.hfind,.hseg')&&/No host selected/.test(document.getElementById('app-main').innerText)`), await ev(`document.getElementById('app-main').innerText.slice(0,300)`));
await open('tab=run&sel=none&theme=light', 390);
T('No host selected (390): the phone bar chip says 0 / 2 hosts and Check and Apply are disabled with the title', await ev(`/^0 \\/ 2( hosts)?$/.test(document.querySelector('#host-chip').innerText.replace(/\\s+/g,' ').trim())&&document.querySelector('#btn-check').disabled&&document.querySelector('#btn-apply').disabled&&document.querySelector('#btn-apply').title==='Select at least one host'&&document.documentElement.scrollWidth<=innerWidth+1`), await ev(`document.querySelector('#host-chip').innerText`));
await open('tab=run&scale=many&sel=none&theme=light');
await click('#host-chip'); await sleep(150);
for (let k = 0; k < 12; k++) { if (await ev(`(()=>{const cb=[...document.querySelectorAll('.pop .mi')].filter(r=>r.style.paddingLeft==='8px').map(r=>r.querySelector('input[type=checkbox]')).find(c=>c&&!c.checked);if(!cb)return true;cb.click();return false})()`)) break; await sleep(60); } await sleep(200);
r = pj(await ev(`JSON.stringify({chip:document.querySelector('#host-chip').innerText.replace(/\\s+/g,' ').trim(),cmd:${CMD}})`));
{
  const m = /^(\d+) \/ (\d+) hosts$/.exec(r.chip), lim = (/--limit (\S+)/.exec(r.cmd) || [])[1] || '';
  T('Many hosts: selecting every targeted host lists each of them in --limit (the count in --limit equals the chip), never "all"', !!m && m[1] === m[2] && lim.split(',').length === +m[1] && lim !== 'all' && +m[1] >= 6, r.chip + ' ' + lim.slice(0, 80));
}
await key('Escape'); await sleep(100);


// ================= the inventory path and the playbook path of the command are links to Details =================
const LK = `[...document.querySelectorAll('[data-tm-cmd] a.tm19__lk')].map(a=>({t:a.textContent,file:new URL(a.href,location.href).searchParams.get('file'),tab:new URL(a.href,location.href).searchParams.get('tab'),title:a.title,pb:new URL(a.href,location.href).searchParams.get('pb'),hosts:new URL(a.href,location.href).searchParams.get('hosts')}))`;
await open('tab=run&theme=light');
{
  const lk = await ev(LK), cmd = await ev(CMD);
  T('Links: the command has exactly 2 links, the inventory path (after -i) and the playbook path (last line), each with the href tab=details&file=<path> that keeps the playbook and the host selection, and the title "Open in Details"', lk.length === 2 && lk[0].t === 'inventories/production/hosts.yml' && lk[0].file === 'inventories/production/hosts.yml' && lk[1].t === 'playbooks/job/update-job.yml' && lk[1].file === 'playbooks/job/update-job.yml' && lk.every(x => x.tab === 'details' && x.title === 'Open in Details' && x.pb === 'playbooks/job/update-job.yml' && x.hosts === 'job-eu-01,job-us-01'), lk);
  T('Links: the other parts of the command are not links (no program, no -i, no --limit, no hosts, no -e block, no flag)', await ev(`[...document.querySelectorAll('[data-tm-cmd] a')].every(a=>/^(inventories\\/production\\/hosts\\.yml|playbooks\\/job\\/update-job\\.yml)$/.test(a.textContent))&&!!document.querySelector('[data-tm-cmd] [data-tk=limit]')&&!document.querySelector('[data-tm-cmd] [data-tk=limit] a')&&!document.querySelector('[data-tm-cmd] [data-tk="e:vars"] a')`), null);
  T('Links: the text of the command is unchanged (still exactly the expected multi-line command, Copy gives the same plain text)', cmd === MC('production', 'job-eu-01,job-us-01', 'playbooks/job/update-job.yml'), cmd);
  T('Links: dotted underline in the normal colour; solid underline and the accent colour on hover and on focus; focus ring of 2 px (rules in the CSS)', await ev(`(()=>{const a=document.querySelector('[data-tm-cmd] a.tm19__lk'),cs=getComputedStyle(a),rules=[...document.styleSheets].flatMap(x=>[...x.cssRules]).filter(r=>r.selectorText&&/tm19__lk/.test(r.selectorText)).map(r=>r.selectorText+'{'+r.style.cssText+'}').join(' ');return cs.textDecorationLine==='underline'&&cs.textDecorationStyle==='dotted'&&/a\\.tm19__lk:hover[^{]*\\{[^}]*solid/.test(rules)&&/focus-visible[^{]*\\{[^}]*2px solid/.test(rules)&&/--t-link/.test(rules)})()`), await ev(`getComputedStyle(document.querySelector('[data-tm-cmd] a.tm19__lk')).textDecoration`));
  T('Links: the mouse can still select the text of the command (user-select is not none, a selection over the command contains both paths)', await ev(`(()=>{const c=document.querySelector('[data-tm-cmd]'),r=document.createRange();r.selectNodeContents(c);const s=getSelection();s.removeAllRanges();s.addRange(r);const t=s.toString();s.removeAllRanges();return getComputedStyle(c.querySelector('a')).userSelect!=='none'&&t.includes('inventories/production/hosts.yml')&&t.includes('playbooks/job/update-job.yml')&&t.includes('--limit job-eu-01,job-us-01')})()`), null);
  await pill('job-eu-01');
  const lk2 = await ev(LK);
  T('Links: after a host menu change the href follows the selection at once (hosts=job-us-01)', lk2.every(x => x.hosts === 'job-us-01'), lk2);
  await click('[data-tm-cmd] a.tm19__lk'); await sleep(200);
  r = pj(await ev(DET));
  T('Links: a click on the inventory path opens the Details tab on inventories/production/hosts.yml', r.tab === 'details' && r.path === 'inventories/production/hosts.yml', r);
  T('Links: the Details tab shows the file as plain code (not a past-run view, no version drawn)', await ev(`!!document.querySelector('.pk-code')&&/hosts\\.yml/.test(document.querySelector('.v18-files__cur').textContent)`), null);
  await click('#tab-run'); await sleep(200);
  T('Links: back on the Run tab the selection is kept (1 / 2 hosts, job-us-01) and the command is the same', (await ev(CHIPTXT)) === '1 / 2 hosts' && /--limit job-us-01 /.test(await ev(CMD)), [await ev(CHIPTXT)]);
  await ev(`document.querySelectorAll('[data-tm-cmd] a.tm19__lk')[1].focus()`);
  await press('Enter', 13, '\r'); await sleep(250);
  r = pj(await ev(DET));
  T('Links: the Enter key on the focused playbook link opens Details on playbooks/job/update-job.yml', r.tab === 'details' && r.path === 'playbooks/job/update-job.yml', r);
  await click('#tab-run'); await sleep(150);
  await pill('job-eu-01');
}
// the zero-host comment version keeps the links
await open('tab=run&sel=none&theme=light');
{
  const c0 = await ev(CMD), lk = await ev(LK);
  T('Links: in the zero-host comment version (every line starts with "# ") the two paths are still links and the comment text is unchanged', lk.length === 2 && lk[0].file === 'inventories/production/hosts.yml' && lk[1].file === 'playbooks/job/update-job.yml' && c0.split('\n').every(x => /^# /.test(x)) && lk.every(x => x.hosts === null), [lk, c0.slice(0, 80)]);
  await click('[data-tm-cmd] a.tm19__lk'); await sleep(200);
  r = pj(await ev(DET));
  T('Links: the link of the zero-host version opens the file in Details too', r.tab === 'details' && r.path === 'inventories/production/hosts.yml', r);
}
// a live run: the click changes the tab only, the run goes on, the state and the scroll are kept
// A live run of the pair that another page started: the key block of the popup is not needed to look at it.
await open('state=running&theme=light');
{
  const lk = await ev(`[...document.querySelectorAll('#tm-scr .tml--cmd a.tm19__lk')].map(a=>a.textContent)`);
  T('Links: in a live (frozen) run the command keeps its two links', lk.length === 2 && lk[0] === 'inventories/production/hosts.yml' && lk[1] === 'playbooks/job/update-job.yml', lk);
  await ev(`(()=>{const f=document.querySelector('[data-tm-follow]');if(f.getAttribute('aria-pressed')==='true')f.click();const s=document.querySelector('#tm-scr');s.scrollTop=40})()`); await sleep(250);
  const before = await ev(`document.querySelector('#tm-scr').scrollTop`);
  await ev(`document.querySelectorAll('#tm-scr .tml--cmd a.tm19__lk')[1].click()`); await sleep(250);
  r = pj(await ev(DET));
  T('Links: during a live run a click only changes the tab (Details on the playbook)', r.tab === 'details' && r.path === 'playbooks/job/update-job.yml', r);
  await click('#tab-run'); await sleep(400);
  T('Links: back on the Run tab the run is still running (Stop is there, a running dot)', await ev(`!!document.querySelector('#btn-stop')`), await ev(`document.querySelector('.acts').innerText`));
  T('Links: back on the Run tab the scroll position of the terminal is kept (' + before + ' px)', Math.abs((await ev(`document.querySelector('#tm-scr').scrollTop`)) - before) <= 2, [before, await ev(`document.querySelector('#tm-scr').scrollTop`)]);
  await click('#btn-stop'); await sleep(500);
}

// ---- Check: `--check --diff` on the first line after ansible-playbook (after the playbook), Apply unchanged; bash accepts the text, a stub prints the argv
{
  const STUB = txt => { const s = spawnSync('bash', ['-c', 'ansible-playbook() { printf \'%s\\0\' "$@"; }\n' + txt]); return { st: s.status, a: String(s.stdout).split('\0').slice(0, -1), err: String(s.stderr) }; };
  const SYN = txt => spawnSync('bash', ['-n'], { input: txt + '\n' }).status;
  const PB = 'playbooks/job/update-job.yml', INV = 'inventories/production/hosts.yml';
  const JSON1 = '{"job_image": "registry.example.test/job", "job_build": true, "restart": true, "job_rustflags": "-C target-cpu=native", "job_settle_seconds": 90, "job_log_level": "info", "job_features": ["metrics"]}';
  const copyCmd = async (hosts, kind) => {
    // The run is made by the fake API (as another page would): the key block of the popup is not needed. The command is the one of the run record.
    await open('tab=run&pb=update-job.yml&hosts=' + hosts + '&theme=light&state=' + (kind === 'check' ? 'check' : 'done'));
    await ev(`(()=>{window.__cp=[];Object.defineProperty(navigator,'clipboard',{value:{writeText:t=>{window.__cp.push(t);return Promise.resolve()}},configurable:true})})()`);
    await click('[data-tm-copy]'); await sleep(150);
    return pj(await ev(`JSON.stringify({cp:window.__cp[0]||'',shown:document.querySelector('#tm-scr .tml--cmd').innerText})`));
  };
  for (const [hosts, lim] of [['job-eu-01', 'job-eu-01'], ['job-eu-01,job-us-01', 'job-eu-01,job-us-01']]) {
    for (const kind of ['check', 'apply']) {
      const c = await copyCmd(hosts, kind);
      const cmd = c.shown;
      const want = (kind === 'check' ? ['--check', '--diff'] : []).concat(['-i', INV, '--limit', lim, '-e', '<json>', PB]);
      const got = STUB(cmd); const gj = got.a.slice(); const ji = gj.indexOf('-e') + 1; let jok = false; try { jok = JSON.stringify(JSON.parse(gj[ji])) === JSON.stringify(JSON.parse(JSON1)); } catch (e) {} gj[ji] = '<json>';
      if (process.env.PROOF) console.log('PROOF-COPY ' + kind + ' ' + hosts + '\n' + c.cp.split('\n').slice(0, cmd.split('\n').length).join('\n') + '\nPROOF-ARGV (one per line, the -e JSON compacted)\n' + got.a.map(x => x.startsWith('{') ? JSON.stringify(JSON.parse(x)) : x).join('\n') + '\nPROOF-END');
      T(`Argv proof (${kind}, ${hosts.split(',').length} host${hosts.includes(',') ? 's' : ''}): the shown command passes bash -n, and with ansible-playbook as a stub that prints its argv the list is exactly ${kind === 'check' ? '--check, --diff, -i, path, --limit, hosts, -e, json, playbook' : '-i, path, --limit, hosts, -e, json, playbook'}; the copied text starts with the shown command`,
        SYN(cmd) === 0 && got.st === 0 && jok && JSON.stringify(gj) === JSON.stringify(want) && c.cp.startsWith(cmd + '\n') && (kind === 'check' ? cmd.split('\n')[0] === 'ansible-playbook --check --diff \\' && /\n {2}playbooks\/job\/update-job\.yml$/.test(cmd) && (cmd.match(/--check/g) || []).length === 1 : cmd.split('\n')[0] === 'ansible-playbook \\' && /\n {2}playbooks\/job\/update-job\.yml$/.test(cmd) && !/--check|--diff/.test(cmd)), { got: got.a, want, err: got.err, cmd });
    }
  }
  // The two checks "Argv proof (check, secret variable)" and "Check with a secret" of the mockup are removed: the specification has no secret Run variable and no `-e @secrets.json`.
  // zero host: every line is a comment, one # each, the same new order, the limit line amber
  await open('tab=run&sel=none&theme=light');
  await hostCheck(true); await sleep(80);
  const z = (await ev(CMD)).split('\n'); const zl = await ev(`(()=>{const w=[...document.querySelectorAll('[data-tm-cmd] .t-warn')];return w.map(x=>x.textContent)})()`); await hostCheck(false);
  T('Zero host, Check form: every line is a "# " comment (single #), same layout: first line `# ansible-playbook --check --diff \`, -i, amber "select at least one host", -e block, playbook last (no backslash)', z.every(x => /^# [^#]/.test(x) || x === '#') && z[0] === '# ansible-playbook --check --diff \\' && z[1] === '#   -i inventories/production/hosts.yml \\' && z[2] === '#   select at least one host' && z[3] === "#   -e '{" && z[z.length - 2] === "#   }' \\" && z[z.length - 1] === '#   playbooks/job/update-job.yml' && JSON.stringify(zl) === JSON.stringify(['select at least one host']), { z, zl });
  await open('tab=run&sel=none&theme=light');
  const z2 = (await ev(CMD)).split('\n');
  T('Zero host, Apply form: every line is a "# " comment, the playbook is the last line, no --check, no --diff', z2.every(x => /^# [^#]/.test(x) || x === '#') && z2[z2.length - 1] === '#   playbooks/job/update-job.yml' && !/--check|--diff/.test(z2.join('\n')), z2);
}

// ---- the prompt marker `$> ` before the first line of the command. It is drawn by CSS (::before): it is not in the text, in a selection or in the copy.
{
  const P1 = `JSON.stringify((()=>{const all=[...document.querySelectorAll('.tml--p1')],e=all[0],cs=e?getComputedStyle(e,'::before'):null,others=[...document.querySelectorAll('.tml')].filter(x=>x!==e&&getComputedStyle(x,'::before').content!=='none'&&getComputedStyle(x,'::before').content!=='normal').length;
    return {n:all.length,content:cs&&cs.content,us:cs&&(cs.userSelect||cs.webkitUserSelect),color:cs&&cs.color,txt:e?e.textContent:'',inner:e?e.innerText:'',others,link:e?(e.firstElementChild.closest('a')?1:0):-1,flash:e?(e.classList.contains('t-flash')||e.firstElementChild.classList.contains('t-flash')?1:0):-1,cmd:e&&e.hasAttribute('data-tm-cmd')}})())`;
  const first = x => x.txt.split('\n')[0];
  await open('tab=run&theme=light');
  let q = pj(await ev(P1));
  T('Prompt marker, idle Apply: exactly one first command line has ::before content "$> ", user-select none, dim colour; no other line has a marker; the text starts with "ansible-playbook \\" and has no "$>"', q.n === 1 && q.content === '"$> "' && q.us === 'none' && q.color === RGB.dim && q.others === 0 && first(q) === 'ansible-playbook \\' && !/\$>/.test(q.txt) && !/\$>/.test(q.inner) && q.link === 0 && q.cmd, q);
  await hostCheck(true); await sleep(80);
  q = pj(await ev(P1));
  T('Prompt marker, Check form (hover): the marker stays, the first line reads "ansible-playbook --check --diff \\" (the marker is not in the text)', q.content === '"$> "' && first(q) === 'ansible-playbook --check --diff \\' && !/\$>/.test(q.txt) && q.n === 1, q);
  await hostCheck(false);
  await inp('job_settle_seconds', '45'); await sleep(80);
  q = pj(await ev(P1));
  T('Prompt marker: not part of any flash (a changed value flashes its own tokens only, the first line has no flash)', q.flash === 0, q);
  T('Prompt marker: a selection of the whole command has no "$>" and starts with "ansible-playbook"', await ev(`(()=>{const e=document.querySelector('[data-tm-cmd]'),r=document.createRange();r.selectNodeContents(e);const s=getSelection();s.removeAllRanges();s.addRange(r);const t=s.toString();s.removeAllRanges();return t.indexOf('ansible-playbook')===0&&t.indexOf('$>')<0})()`), null);
  await open('state=running&theme=light');
  q = pj(await ev(P1));
  T('Prompt marker, frozen command of a live run: one marker, first line "ansible-playbook \\", the text has no "$>"', q.n === 1 && q.content === '"$> "' && q.us === 'none' && q.color === RGB.dim && first(q) === 'ansible-playbook \\' && !/\$>/.test(q.txt) && q.others === 0, q);
  await open('state=check&theme=light');
  q = pj(await ev(P1));
  T('Prompt marker, recorded command of a past run (run=r101, a Check run): one marker, first line "ansible-playbook --check --diff \\"', q.n === 1 && q.content === '"$> "' && first(q) === 'ansible-playbook --check --diff \\' && !/\$>/.test(q.txt) && q.others === 0, q);
  await open('state=done&theme=light');
  q = pj(await ev(P1));
  T('Prompt marker, done run: one marker, first line "ansible-playbook \\"', q.n === 1 && q.content === '"$> "' && first(q) === 'ansible-playbook \\' && q.others === 0, q);
  await open('tab=run&sel=none&theme=light');
  q = pj(await ev(P1));
  T('Prompt marker, no host selected: the marker is on line 1 in front of the comment "# ansible-playbook \\", the other lines are "# " comments as before, no "$>" in the text', q.n === 1 && q.content === '"$> "' && first(q) === '# ansible-playbook \\' && !/\$>/.test(q.txt) && q.txt.split('\n').every(x => /^# [^#]/.test(x) || x === '#'), q);
  q = pj(await ev(P1));
  T('Prompt marker, no host: the second line is the comment "#   -i ..." with its own indent (the marker does not shift it)', q.txt.split('\n')[1] === '#   -i inventories/production/hosts.yml \\', q.txt);
  await open('tab=run&theme=light');
  const cpy = async kind => { await ev(`(()=>{window.__cp=[];Object.defineProperty(navigator,'clipboard',{value:{writeText:t=>{window.__cp.push(t);return Promise.resolve()}},configurable:true})})()`); await click('[data-tm-copy]'); await sleep(150); return pj(await ev(`JSON.stringify({cp:window.__cp[0]||'',shown:document.querySelector('#tm-scr .tml--cmd').textContent})`)); };
  for (const kind of ['apply', 'check']) {
    await open('tab=run&pb=update-job.yml&hosts=job-eu-01,job-us-01&theme=light&state=' + (kind === 'check' ? 'check' : 'done'));
    const c = await cpy(kind);
    const head = kind === 'check' ? 'ansible-playbook --check --diff \\\n' : 'ansible-playbook \\\n';
    const cmdText = c.shown;
    const sh = spawnSync('sh', ['-n'], { input: cmdText + '\n' }), bh = spawnSync('bash', ['-n'], { input: cmdText + '\n' });
    const stubDir = fs.mkdtempSync(os.tmpdir() + '/pupitre-stub-'); fs.writeFileSync(stubDir + '/ansible-playbook', '#!/bin/sh\nfor a in "$@"; do printf \'%s\\n\' "$a"; done\n', { mode: 0o755 });
    const stubOut = spawnSync('sh', ['-c', cmdText], { env: { PATH: stubDir + ':/usr/bin:/bin' } });
    const args = String(stubOut.stdout).split('\n').filter(Boolean).filter(x => !x.startsWith('{') && !x.startsWith('"'));
    T(`Copy (${kind}): the copied text starts with "${head.replace('\n', '\\n')}" and has no "$>"; the shown command text equals the start of the copy; sh -n and bash -n accept it; with a stub ansible-playbook under sh the first argument is ${kind === 'check' ? '--check' : '-i'}`,
      c.cp.startsWith(head) && c.cp.indexOf('$>') < 0 && c.cp.startsWith(cmdText + '\n') && sh.status === 0 && bh.status === 0 && stubOut.status === 0 && args[0] === (kind === 'check' ? '--check' : '-i'), { cp: c.cp.slice(0, 80), sh: sh.status, bh: bh.status, args: args.slice(0, 4) });
  }
  await open('tab=run&theme=light');
  const idle = await ev(CMD);
  T('Prompt marker: the idle command read from the page is the valid command (sh -n and bash -n accept it), it starts with "ansible-playbook \\" and the 13 lines are unchanged', spawnSync('sh', ['-n'], { input: idle + '\n' }).status === 0 && spawnSync('bash', ['-n'], { input: idle + '\n' }).status === 0 && idle.split('\n').length === 13 && idle.startsWith('ansible-playbook \\\n  -i '), idle);
  T('Prompt marker: the marker colour is the dim terminal token (same value as the trailing backslash), AA contrast 6.5:1 or more on the terminal background', await ev(`(()=>{const e=document.querySelector('[data-tm-cmd]'),bs=[...e.querySelectorAll('span')].find(x=>x.textContent==='\\\\'),m=getComputedStyle(e,'::before').color,b=getComputedStyle(bs).color,bg=getComputedStyle(document.querySelector('.tm19__scr')).backgroundColor;const L=c=>{const v=c.match(/\\d+/g).slice(0,3).map(x=>{x/=255;return x<=.03928?x/12.92:Math.pow((x+.055)/1.055,2.4)});return .2126*v[0]+.7152*v[1]+.0722*v[2]};const l1=L(m),l2=L(bg),r=(Math.max(l1,l2)+.05)/(Math.min(l1,l2)+.05);return m===b&&r>=6.5})()`), null);
}


}
