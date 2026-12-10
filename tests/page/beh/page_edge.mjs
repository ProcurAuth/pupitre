// SPDX-License-Identifier: MIT OR Apache-2.0
// Checks of edge cases of the page. Group: extra (see sections.json).
// Part 1: five checks of the layout (the Run tab gap, Unticking Store, the Rules links),
// the host mark of 12.6 and the line `runner_busy` of 12.9. Part 2: the count of steps of the Details toolbar (10.2, 12.14).
// The checks of restart-service, New host, the refused file, apply_disabled and the host menu at 390 px are in
// tabs.mjs, new.mjs and host-menu.mjs, next to the checks of the same screens.
import { get, openReady, waitFor, withConfig } from './f2_util.mjs';
import { KB, f5, newKey, pasteKey, typePassphrase } from './keys_util.mjs';

export default async function (h) {
  const { ev, pj, T, click, sleep } = h;
  let r;

  // ---- the Run tab starts right under the tab row: nothing sits above the two columns (12.6)
  await openReady(h, 'tab=run&theme=light');
  r = pj(await ev(`(()=>{const t=document.querySelector('.v18-tabs').getBoundingClientRect(),c=document.querySelector('.rn19').getBoundingClientRect();return JSON.stringify({tabBottom:t.bottom,cardTop:c.top,gap:c.top-t.bottom})})()`));
  T('12.6 Run tab layout: nothing sits above the two columns, the card starts right under the tab row (a gap of 0 to 16 px)', r.gap >= -1 && r.gap <= 16, r);

  // ---- the Rules link of the files line opens the Rules page (12.6, 12.17)
  await openReady(h, 'inv=production&pb=playbooks/proxy/deploy-proxy.yml&tab=run&theme=light');
  T('12.6 the files line of a pair with refused files has the links Details and Rules', await ev(`(()=>{const r=document.querySelector('.refl');return !!r&&/^\\d+ files? refused/.test(r.innerText)&&[...r.querySelectorAll('button')].map(b=>b.textContent).join()==='Details,Rules'})()`), await ev(`(document.querySelector('.refl')||{}).innerText`));
  await click('.refl [data-v19-rules-link]'); await sleep(600);
  T('12.6 the link Rules of the files line opens the Rules page', await waitFor(h, `!!document.querySelector('[data-v19-rules-page]')`, 3000), null);

  // ---- the Rules link of the Refused box of Details opens the Rules page (12.14)
  const pair = await ev(`fetch('api/pair',{method:'POST',headers:{'content-type':'application/json'},body:JSON.stringify({inventory:'production',playbook:'playbooks/proxy/deploy-proxy.yml'})}).then(x=>x.json())`);
  const refusedPath = pair.refused_files && pair.refused_files[0] && pair.refused_files[0].path;
  await openReady(h, `inv=production&pb=playbooks/proxy/deploy-proxy.yml&tab=details&file=${refusedPath}:1&theme=light`);
  T('12.14 the Refused box of a refused file has a Rules link', !!refusedPath && await waitFor(h, `!!document.querySelector('.v18-refuse [data-v19-rules-link]')`, 3000), refusedPath);
  await click('.v18-refuse [data-v19-rules-link]'); await sleep(600);
  T('12.14 the link Rules of the Refused box opens the Rules page', await waitFor(h, `!!document.querySelector('[data-v19-rules-page]')`, 3000), null);

  // ---- 11.3 unticking Store the key: the name field, the line and the badge go, and Apply is on again (the run goes on unstored)
  const { open } = f5(h);
  await open('inv=production&pb=playbooks/job/update-job.yml&tab=run&theme=light&confirm=1&key=none');
  const k = newKey();
  await pasteKey(h, k.text); await sleep(1000);
  await typePassphrase(h, k.passphrase);
  const stored0 = (await get(h, 'api/keys')).items.length;
  await ev(`document.querySelector('.kb__c input').click()`); await sleep(150);
  r = pj(await ev(KB));
  T('11.3 Store the key ticked with no name: Apply is off, the name field and the badge show', r.disabled && await ev(`!document.querySelector('.kb__n').hidden&&!document.querySelector('.kb__st').hidden`), r);
  await ev(`document.querySelector('.kb__c input').click()`); await sleep(150);
  r = pj(await ev(KB));
  T('11.3 unticking Store the key clears the name field, the line and the badge, and Apply is on again', !r.disabled && await ev(`document.querySelector('.kb__n').hidden&&getComputedStyle(document.querySelector('.kb__st')).display==='none'`) && !r.err.length, r);
  await click('#confirm-run');
  T('11.3 after the untick the run goes on with the key unstored: the run starts and the server holds no new key', await waitFor(h, `!document.querySelector('[role=dialog]')&&!!document.querySelector('.rp19__h [data-signer=ok]')`, 20000) && (await get(h, 'api/keys')).items.length === stored0, [stored0, (await get(h, 'api/keys')).items.length]);
  await click('.acts .btn--danger'); await sleep(600);

  // ---- a Run variable that a host file of a selected host also defines has the mark `-e` with a tooltip that names the file (12.6)
  if (h.mode === 'fake') {
    await openReady(h, 'inv=production&pb=playbooks/job/update-job.yml&tab=run&theme=light');
    await waitFor(h, `!!document.querySelector('.vr[data-var=job_image]')`, 4000);
    T('12.6 a Run variable that no host file defines has no mark', await ev(`document.querySelectorAll('.vr [data-host-mark]').length===0`), null);
    const put = await ev(`fetch('api/files?path=inventories/production/host_vars/job-us-01.yml').then(x=>x.json()).then(f=>fetch('api/files?path=inventories/production/host_vars/job-us-01.yml',{method:'PUT',headers:{'content-type':'application/json','if-match':'"'+f.etag+'"'},body:JSON.stringify({text:f.text+'job_image: host.example.test/job\\n'})}).then(x=>x.status))`);
    // A load through `h.open` makes the state of the fake again, so the page loads the same address again with the new file.
    await h.send('Page.navigate', { url: await ev('location.href') }); await sleep(700);
    await waitFor(h, `!!document.querySelector('.vr [data-host-mark]')`, 4000);
    r = pj(await ev(`JSON.stringify([...document.querySelectorAll('.vr')].filter(v=>v.querySelector('[data-host-mark]')).map(v=>({name:v.dataset.var,host:v.querySelector('[data-host-mark]').dataset.hostMark,txt:v.querySelector('[data-host-mark]').textContent,label:v.querySelector('[data-host-mark]').getAttribute('aria-label')})))`));
    T('12.6 a Run variable that a host file of a selected host also defines has the mark "-e" and a tooltip that names the host file', put === 200 && r.length === 1 && r[0].name === 'job_image' && r[0].host === 'job-us-01' && r[0].txt === '-e' && /inventories\/production\/host_vars\/job-us-01\.yml/.test(r[0].label), [put, r]);
    await ev(`(()=>{const m=document.querySelector('[data-host-mark]');m.dispatchEvent(new Event('mouseenter'));})()`); await sleep(150);
    T('12.6 the tooltip of the mark says that the run value wins', /The run value wins/.test(await ev(`(document.querySelector('.tip')||{textContent:''}).textContent`)), await ev(`(document.querySelector('.tip')||{textContent:'none'}).textContent`));
    await h.send('Page.navigate', { url: (await ev('location.origin')) + '/?inv=production&pb=playbooks/job/update-job.yml&tab=run&hosts=job-eu-01&theme=light' }); await sleep(700);
    await waitFor(h, `!!document.querySelector('.vr[data-var=job_image]')`, 4000); await sleep(300);
    T('12.6 the mark follows the selected hosts: with only job-eu-01 selected the variable has no mark', await ev(`document.querySelectorAll('.vr [data-host-mark]').length===0`), null);

    // ---- the code runner_busy gives the red line "<limit> runs are running." in the popup, and the popup stays open (12.9)
    const busy = await withConfig(h, { server: { max_runs: 1 } }, 'inv=staging&pb=playbooks/job/update-job.yml', 1440, async (fake) => {
      // One live run of another pair fills the cap.
      await fetch(`${fake.url}/api/run-test/run`, { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ inventory: 'production', playbook: 'playbooks/proxy/render-config.yml', kind: 'running' }) });
      await waitFor(h, `document.querySelector('#btn-apply')&&!document.querySelector('#btn-apply').disabled`);
      await click('#btn-apply');
      await waitFor(h, `!!document.querySelector('#confirm-run')&&document.querySelector('#confirm-run').getAttribute('aria-disabled')!=='true'`, 4000);
      await click('#confirm-run');
      await waitFor(h, `!!document.querySelector('[role=dialog] [data-refusal]')`, 4000);
      const apply = pj(await ev(`JSON.stringify({open:!!document.querySelector('[role=dialog]'),lines:[...document.querySelectorAll('[role=dialog] [data-refusal]')].map(x=>x.textContent)})`));
      await h.key('Escape'); await sleep(200);
      await click('#btn-check');
      await waitFor(h, `[...document.querySelectorAll('.toast,[role=alert]')].some(x=>/runs are running/.test(x.innerText))`, 4000);
      const check = await ev(`[...document.querySelectorAll('.toast,[role=alert]')].map(x=>x.innerText.replace(/\\s+/g,' ').trim()).join('|')`);
      return { apply, check };
    });
    if (busy) {
      T('12.9 runner_busy: the popup of Apply stays open and shows the red line "1 runs are running."', busy.apply.open && busy.apply.lines.join('|') === '1 runs are running.', busy.apply);
      T('12.9 runner_busy on a Check with no popup: the error toast shows the line "1 runs are running." with the code', /1 runs are running\. \(runner_busy\)/.test(busy.check), busy.check);
    }
  }

  // ---- 12.14 and 10.2: a handler is a step, so the toolbar counts the handlers as the head of the play does
  await openReady(h, 'inv=production&pb=playbooks/proxy/deploy-proxy.yml&tab=details&theme=light');
  await waitFor(h, `!!document.querySelector('[data-v18-counts]')`, 4000);
  r = pj(await ev(`JSON.stringify({bar:document.querySelector('[data-v18-counts]').textContent,heads:[...document.querySelectorAll('.pk-phead .pk-c--mut')].map(x=>x.textContent),rows:document.querySelectorAll('.pk-steps .pk-step').length,handlers:!!document.querySelector('.pk-steps [data-step]')})`));
  const total = r.heads.reduce((n, x) => n + parseInt(x, 10), 0);
  T('12.14 10.2 the toolbar count of steps equals the count of the play heads, and each handler is one of them (the plan has handlers)', /^(\d+) steps · \d+ plays?$/.test(r.bar) && parseInt(r.bar, 10) === total && total === r.rows && total > 0, r);
  const plan = await get(h, 'api/plan?inventory=production&playbook=playbooks/proxy/deploy-proxy.yml');
  const nHandlers = plan.plays.reduce((n, p) => n + p.handlers.length, 0);
  T('12.14 10.8 the outline of deploy-proxy has handlers, and the toolbar counts them (steps + handlers)', nHandlers > 0 && parseInt(r.bar, 10) === plan.plays.reduce((n, p) => n + p.steps.length + p.handlers.length, 0), [nHandlers, r.bar]);
}
