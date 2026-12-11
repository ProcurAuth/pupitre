// SPDX-License-Identifier: MIT OR Apache-2.0
// The read-only store (12.3, 12.6, 12.7, 12.13 to 12.15, 12.17, 12.20). Group: readonly (see sections.json).
// The fake API serves the variant `read_only` (query `read_only=1` of a load): the session has `read_only = true`, each write route of a
// file gives `403 read_only_store` and the tree has no `history_keep`. The request log of the fake proves that the page sends no write.
import { addr, get, openReady, waitFor } from './f2_util.mjs';

const RUN = 'inv=staging&pb=playbooks/job/update-job.yml&tab=run';
const HOSTS = 'tab=hosts&pb=playbooks/proxy/deploy-proxy.yml';
const VARS_FILE = 'inventories/production/group_vars/jobs.yml';
const PLAYBOOK = 'playbooks/job/update-job.yml';

export default async function (h) {
  const { ev, pj, T, click, sleep } = h;
  if (h.mode !== 'fake') { console.log('readonly: the section needs the variants of the fake API and does not run on a real binary'); return; }

  const requests = () => get(h, '__fake/requests');
  const fileWrites = async () => (await requests()).filter(r => r.method !== 'GET' && /\/api\/files/.test(r.path));
  const toasts = () => ev(`[...document.querySelectorAll('.toast,[role=alert],[role=status]')].map(x=>x.innerText.replace(/\\s+/g,' ').trim()).filter(Boolean).join('|')`);
  const typeInto = (label, value) => ev(`(()=>{const f=document.querySelector('input[aria-label=${label}]');f.focus();f.value=${JSON.stringify(value)};f.dispatchEvent(new Event('input',{bubbles:true}));f.dispatchEvent(new Event('change',{bubbles:true}))})()`);
  const cmd = () => ev(`document.querySelector('#tm-scr .tml--cmd').innerText.replace(/\\s+/g,' ')`);
  const setVariant = body => ev(`fetch('/__fake/variant',{method:'POST',headers:{'content-type':'application/json'},body:${JSON.stringify(JSON.stringify(body))}}).then(r=>r.status)`);

  // ---- the session and the header: no button New (12.3, 12.15)
  await openReady(h, `${RUN}&read_only=1`);
  T('5.8 the fake gives read_only = true to the session of the variant', (await get(h, 'api/session')).read_only === true, null);
  T('12.3 12.15 with read_only = true the header has no button New and no New menu', await ev(`!document.querySelector('#new-btn')&&![...document.querySelectorAll('#app-header button')].some(b=>/New/.test(b.innerText))`), await ev(`document.querySelector('#app-header').innerText`));
  T('12.3 the header keeps the selector, the theme button and the kebab menu', await ev(`!!document.querySelector('#v18-sel')&&!!document.querySelector('#more-btn')&&!!document.querySelector('#app-header .header-theme button')`), null);

  // ---- the tag of the volume row (12.3)
  await click('#v18-sel'); await sleep(200);
  T('12.3 the volume row of the selector has the tag "read-only"', await ev(`document.querySelector('.v18-menu .menu__group .v18-vtag').textContent==='read-only'`), await ev(`document.querySelector('.v18-menu .menu__group .v18-vtag').textContent`));
  await h.key('Escape'); await sleep(100);

  // ---- the Run tab: the field keeps the page value for the run and sends no write (12.3, 12.6)
  await typeInto('job_commit', 'abc123def456'); await sleep(300);
  T('12.6 with read_only = true a field of the Run tab sets the page value: the preview shows it', /"job_commit": "abc123def456"/.test(await cmd()), await cmd());
  T('12.6 12.3 the field shows no toast "written to <file>" and no red edge, and the page sends no write', !/written to/.test(await toasts()) && await ev(`!document.querySelector('input[aria-label=job_commit]').classList.contains('is-req')`) && (await fileWrites()).length === 0, [await toasts(), await fileWrites()]);
  T('12.6 the field keeps the typed text', await ev(`document.querySelector('input[aria-label=job_commit]').value`) === 'abc123def456', null);
  await ev(`document.querySelector('.sw[aria-label=restart]').click()`); await sleep(300);
  T('12.6 a switch of the Run tab changes the preview and sends no write', /"restart": (true|false)/.test(await cmd()) && (await fileWrites()).length === 0, [await cmd(), await fileWrites()]);
  await typeInto('job_commit', '{{ x }}'); await sleep(200);
  T('12.6 a value with a template marker keeps its red edge: the check of the page does not depend on the store', await ev(`document.querySelector('input[aria-label=job_commit]').classList.contains('is-req')`), null);

  // ---- the block Ansible options: no switch Edit, the switch Unset stays (12.3, 12.7)
  await openReady(h, `${RUN}&opts=open&read_only=1`);
  await waitFor(h, `document.querySelector('.optsec .ogrp')`);
  T('12.7 12.3 the block Ansible options has no switch Edit and keeps the switch Unset', await ev(`!document.querySelector('[data-edit-switch]')&&!!document.querySelector('[data-unset-switch]')&&!!document.querySelector('.optsec .ogrp')`), null);
  await click('[data-unset-switch]'); await sleep(200);
  T('12.7 with Unset on, no field of a row is visible', await ev(`document.querySelectorAll('.orow[data-cfgid]').length>0&&[...document.querySelectorAll('.optsec .oed')].every(e=>e.offsetParent===null)&&!document.querySelector('.optsec.is-edit')`), null);
  T('12.3 the block sent no write', (await fileWrites()).length === 0, await fileWrites());

  // ---- the Hosts tab: a cell is read-only (12.13)
  await openReady(h, `${HOSTS}&read_only=1`);
  await waitFor(h, `document.querySelector('.mx__f')`);
  {
    const cells = pj(await ev(`JSON.stringify([...document.querySelectorAll('.mx__f')].map(f=>({ro:f.readOnly,hidden:f.classList.contains('is-hid')})))`));
    T('12.13 12.3 each cell of the Hosts tab is read-only', cells.length > 0 && cells.every(c => c.ro), cells.filter(c => !c.ro).length);
    await ev(`(()=>{const f=[...document.querySelectorAll('.mx__f')].find(x=>!x.classList.contains('is-hid'));f.value='changed';f.dispatchEvent(new Event('change',{bubbles:true}))})()`); await sleep(300);
    T('12.13 a change event on a cell sends no write and shows no toast', (await fileWrites()).length === 0 && !/written to/.test(await toasts()), [await fileWrites(), await toasts()]);
  }
  await click('.v18-t1[data-host="proxy-eu-01"]'); await sleep(200);
  T('12.13 a host tab has read-only fields too', await ev(`(()=>{const f=[...document.querySelectorAll('[role=tabpanel] .vr input.fld')];return f.length>0&&f.every(x=>x.readOnly)})()`), null);

  // ---- the Details tab: no switch Edit; the address parameter edit=1 has no effect (12.3, 12.14, 12.19)
  await openReady(h, `tab=details&pb=${PLAYBOOK}&file=${PLAYBOOK}&view=code&edit=1&read_only=1`);
  await waitFor(h, `document.querySelector('[data-v18-info]')`);
  T('12.14 12.3 the Details toolbar has no switch Edit', await ev(`!document.querySelector('[data-v18-edit]')&&!!document.querySelector('[data-v18-volinfo]')`), null);
  T('12.19 12.3 the address parameter edit=1 is ignored: the code shows as a read-only view, with no editor', await ev(`!document.querySelector('.v18-edbox')&&!document.querySelector('.yed__ta')&&!!document.querySelector('.pk-code')`), await ev(`document.querySelector('#app-main').innerText.slice(0,80)`));
  T('12.3 the Details tab sent no write', (await fileWrites()).length === 0, await fileWrites());
  await openReady(h, `tab=details&pb=${PLAYBOOK}&file=${VARS_FILE}&view=vars&edit=1&read_only=1`);
  await waitFor(h, `document.querySelector('[data-v19-vars]')`);
  T('12.14 12.3 the Variables view with edit=1 has no button Edit and no button New variable', await ev(`document.querySelectorAll('.v19-vv__r').length>=1&&!document.querySelector('[data-v19-edit-var]')&&!document.querySelector('[data-v19-newvar-details]')`), null);
  T('12.3 a press on the tab Details keeps the parameter edit out of the address', !('edit' in await ev(`(async()=>{document.querySelector('[role=tab][data-tab=run]').click();await new Promise(r=>setTimeout(r,200));document.querySelector('[role=tab][data-tab=details]').click();await new Promise(r=>setTimeout(r,200));return Object.fromEntries(new URLSearchParams(location.search))})()`)), null);
  T('12.17 the tooltip of the folder button has the line Read-only yes', await ev(`document.querySelector('[data-v18-volinfo]').getAttribute('data-pk-tip')`).then(t => /Read-only yes/.test(t) && !/History kept/.test(t)), await ev(`document.querySelector('[data-v18-volinfo]').getAttribute('data-pk-tip')`));

  // ---- the Volume view: the line Read-only, no history_keep (12.17, 5.9)
  await openReady(h, 'page=volume&read_only=1');
  await waitFor(h, `document.querySelector('[data-volume-page] h2')`);
  const FACTS = `JSON.stringify(Object.fromEntries([...document.querySelectorAll('[data-volume-page] [data-fact]')].map(x=>[x.getAttribute('data-fact'),x.textContent.trim()])))`;
  let facts = pj(await ev(FACTS));
  T('12.17 the Volume view shows "Read-only: yes" and no "History kept"', facts['Read-only'] === 'yes' && !('History kept' in facts), facts);
  T('12.17 the view stays read-only: no input and no button', await ev(`document.querySelectorAll('#app-main input,#app-main button:not(.lnk)').length===0`), null);
  T('5.9 the tree of the variant has no history_keep', !('history_keep' in (await get(h, 'api/tree')).volume), null);
  T('12.3 on the Volume view the selector and the header have no button New', await ev(`!document.querySelector('#new-btn')`), null);

  // ---- a writable store: each control is present (12.3)
  await openReady(h, `${RUN}&opts=open`);
  await waitFor(h, `document.querySelector('.optsec .ogrp')`);
  T('12.3 with read_only = false the header has the button New and the block Ansible options has the switch Edit', await ev(`!!document.querySelector('#new-btn')&&!!document.querySelector('[data-edit-switch]')`), null);
  await click('#v18-sel'); await sleep(200);
  T('12.3 with read_only = false the tag of the volume row is "writable"', await ev(`document.querySelector('.v18-menu .menu__group .v18-vtag').textContent==='writable'`), null);
  await h.key('Escape'); await sleep(100);
  await openReady(h, `tab=details&pb=${PLAYBOOK}&file=${PLAYBOOK}&view=code&edit=1`);
  await waitFor(h, `document.querySelector('[data-v18-info]')`);
  T('12.3 12.14 with read_only = false the Details tab has the switch Edit, and edit=1 opens the editor', await ev(`!!document.querySelector('[data-v18-edit]')&&document.querySelector('[data-v18-edit]').checked&&!!document.querySelector('.v18-edbox')`), null);
  await openReady(h, `${HOSTS}`);
  await waitFor(h, `document.querySelector('.mx__f')`);
  T('12.13 with read_only = false a cell of the Hosts tab is a field that writes', await ev(`[...document.querySelectorAll('.mx__f')].some(f=>!f.readOnly)`), null);
  await openReady(h, 'page=volume');
  await waitFor(h, `document.querySelector('[data-volume-page] h2')`);
  facts = pj(await ev(FACTS));
  T('12.17 with read_only = false the Volume view shows "Read-only: no" and "History kept"', facts['Read-only'] === 'no' && 'History kept' in facts, facts);

  // ---- a stale page: the server became read-only after the load, a write is refused (12.20)
  await openReady(h, RUN);
  await waitFor(h, `document.querySelector('input[aria-label=job_commit]')`);
  await setVariant({ read_only: true });
  await typeInto('job_commit', 'late-value'); await sleep(400);
  const refused = (await requests()).filter(r => r.method === 'PATCH');
  T('12.20 a write that the server refuses with read_only_store shows the toast with the message and the code', refused.length === 1 && refused[0].status === 403 && /The store is read-only\. \(read_only_store\)/.test(await toasts()), [refused, await toasts()]);
  T('12.20 the field keeps the text that the user typed and the page keeps its state', await ev(`document.querySelector('input[aria-label=job_commit]').value`) === 'late-value' && !(await addr(h)).tab && (await addr(h)).inv === 'staging' && /"job_commit": "late-value"/.test(await cmd()), [await addr(h), await cmd()]);
  await ev(`document.querySelector('#new-btn').click()`); await sleep(150);
  await ev(`[...document.querySelectorAll('.menu .menu__item')].find(b=>b.textContent.trim()==='Playbook').click()`); await sleep(200);
  await ev(`(()=>{const i=document.querySelector('[role=dialog] input[aria-label=Name]');i.focus();i.value='late-one';i.dispatchEvent(new Event('input',{bubbles:true}))})()`);
  await click('#new-create'); await sleep(400);
  T('12.20 12.15 a dialog of the New menu that the server refuses keeps its text, stays open and shows the toast of read_only_store', await ev(`!!document.querySelector('[role=dialog] input[aria-label=Name]')&&document.querySelector('[role=dialog] input[aria-label=Name]').value==='late-one'`) && /The store is read-only\. \(read_only_store\)/.test(await toasts()), await toasts());
  T('12.20 the refused write changed nothing in the store', !('playbooks/late-one.yml' in (await get(h, '__fake/state')).files), null);
}
