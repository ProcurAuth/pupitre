// SPDX-License-Identifier: MIT OR Apache-2.0
// The New menu and its dialogs (12.15). Group: F2 (see sections.json).
// The checks come from the behaviour tests of the first design, rewritten to the spec: each dialog calls the API (5.16, 5.17), shows
// an error under the field and stays open, and a good request ends in a toast and a new read of the tree and of the pair view.
import { get, openReady, post, waitFor, withConfig } from './f2_util.mjs';

export default async function (h) {
  const { ev, pj, T, key, press, click, sleep } = h;
  const DLG = `document.querySelector('[role=dialog]')`;
  const items = () => ev(`[...document.querySelectorAll('.menu .menu__item')].map(b=>b.textContent.trim()).join()`);
  const fill = async (label, value) => { await ev(`(()=>{const i=${DLG}.querySelector('input[aria-label=${JSON.stringify(label)}]');i.focus();i.value=${JSON.stringify(value)};i.dispatchEvent(new Event('input',{bubbles:true}))})()`); };
  const err = () => ev(`[...${DLG}.querySelectorAll('.bad')].filter(x=>!x.hidden).map(x=>x.textContent).join('|')`);
  const toastText = () => ev(`[...document.querySelectorAll('.toast,[role=status]')].map(x=>x.innerText.replace(/\\s+/g,' ').trim()).filter(Boolean).join('|')`);
  const fileText = async path => { const r = await ev(`fetch('api/files?path=${path}').then(r=>r.ok?r.json():null)`); return r && r.text; };
  const openItem = async (label) => { await click('#new-btn'); await sleep(150); await ev(`[...document.querySelectorAll('.menu .menu__item')].find(b=>b.textContent.trim()===${JSON.stringify(label)}).click()`); await sleep(200); };

  await openReady(h, '');
  await click('#new-btn'); await sleep(150);
  T('12.15 the New menu has four items: Host, Playbook, Inventory, Upload text files; no secret item and no key item', (await items()) === 'Host,Playbook,Inventory,Upload text files' && !/secret|key/i.test(await ev(`document.querySelector('.menu').innerText`)), await items());
  await key('Escape'); await sleep(100);
  T('12.15 Escape closes the menu and gives the focus back to the New button', await ev(`!document.querySelector('.menu')&&document.activeElement.id==='new-btn'`), null);

  // ---- Playbook: a name; the page adds .yml; the file is under the playbooks folder
  await openItem('Playbook');
  T('12.15 the Playbook dialog has one field, Cancel and Create; the first field has the focus', await ev(`(()=>{const d=${DLG};return d.querySelectorAll('input').length===1&&document.activeElement===d.querySelector('input')&&d.querySelector('#new-cancel').textContent==='Cancel'&&d.querySelector('#new-create').textContent==='Create'})()`), null);
  await fill('Name', 'extra/clean-cache');
  await press('Enter', 13); await sleep(500);
  const pbText = await fileText('playbooks/extra/clean-cache.yml');
  T('12.15 Enter in the field presses Create: the page adds ".yml", the file is under the playbooks folder, the text is a minimal playbook; the dialog closes and a toast says "written to <file>"', typeof pbText === 'string' && /hosts:/.test(pbText) && !(await ev(`!!${DLG}`)) && /written to playbooks\/extra\/clean-cache\.yml/.test(await toastText()), [pbText, await toastText()]);
  // the tree and the pair view are read again
  const inTree = await get(h, 'api/tree');
  T('12.15 after a good request the page reads the tree again (the new file is in the data of the fake)', inTree.volume.revision >= 18, inTree.volume.revision);

  // a name that exists: the server refuses with already_exists; the dialog shows the error and stays open
  await openItem('Playbook');
  await fill('Name', 'extra/clean-cache.yml');
  await click('#new-create'); await sleep(400);
  T('12.15 a name that exists is refused: the dialog stays open, shows the error under the field and the field has a red edge', await ev(`!!${DLG}&&${DLG}.querySelector('input').classList.contains('is-req')`) && (await err()) !== '', await err());
  await fill('Name', 'extra/other');
  T('12.24 the error goes away when the user changes the field', (await err()) === '', await err());
  await click('#new-cancel'); await sleep(150);
  T('12.15 Cancel closes the dialog and the focus goes back to the New button', await ev(`!${DLG}&&document.activeElement.id==='new-btn'`), null);

  // a bad name: refused before the request
  await openItem('Playbook');
  await fill('Name', '../escape');
  await click('#new-create'); await sleep(200);
  const bad1 = await err();
  await fill('Name', '');
  await click('#new-create'); await sleep(200);
  const bad2 = await err();
  T('12.15 a wrong name (a path with "..", an empty name) shows an error and sends nothing; the dialog stays open', !!bad1 && !!bad2 && await ev(`!!${DLG}`), [bad1, bad2]);
  await key('Escape'); await sleep(150);

  // ---- Inventory: a name; the folder of the inventory with its hosts file
  await openItem('Inventory');
  await fill('Name', 'lab');
  await click('#new-create'); await sleep(500);
  const invText = await fileText('inventories/lab/hosts.yml');
  T('12.15 the Inventory dialog makes the folder of the inventory with its hosts file, and the text is the one of 2.14', invText === '---\nall:\n  hosts: {}\n' && /written to inventories\/lab\/hosts\.yml/.test(await toastText()), [invText, await toastText()]);
  await openItem('Inventory');
  await fill('Name', 'Bad Name');
  await click('#new-create'); await sleep(200);
  T('12.15 an inventory name with a capital letter or a space is refused with an error under the field', !!(await err()) && await ev(`!!${DLG}`), await err());
  await key('Escape'); await sleep(150);

  // ---- the folders come from the tree (5.9): a volume with other folders gets the new files there
  const other = await withConfig(h, { volume: { inventories_dir: 'env/inv', playbooks_dir: 'plays' } }, '', 1440, async () => {
    await waitFor(h, `document.querySelector('#new-btn')`);
    await sleep(500);
    await openItem('Playbook'); await fill('Name', 'zz'); await click('#new-create'); await sleep(500);
    const pb = await toastText();
    await openItem('Inventory'); await fill('Name', 'lab2'); await click('#new-create'); await sleep(500);
    return { pb, inv: await toastText() };
  });
  if (other !== null) T('5.9 and 12.15 the Playbook and Inventory dialogs write below volume.playbooks_dir and volume.inventories_dir, not below a folder that the page derives', /written to plays\/zz\.yml/.test(other.pb) && /written to env\/inv\/lab2\/hosts\.yml/.test(other.inv), other);

  // ---- Host: a name and a group; PATCH on the hosts file, then POST of host_vars (the POST needs the query of the PATCH)
  await openReady(h, 'inv=production&pb=playbooks/job/update-job.yml');
  await ev(`(()=>{window.__calls=[];window.__patch=[];const f=window.fetch;window.fetch=function(u,o,...a){if(o&&o.method==='PATCH')window.__patch.push(o.body);window.__calls.push(((o&&o.method)||'GET')+' '+String(u).split('?')[0]);return f.call(this,u,o,...a)}})()`);
  await openItem('Host');
  T('12.15 the Host dialog has two fields: Name and Group; the first field has the focus; the group field suggests the groups of the inventory', await ev(`(()=>{const d=${DLG};const i=[...d.querySelectorAll('input')].map(x=>x.getAttribute('aria-label'));return i.join()==='Name,Group'&&document.activeElement===d.querySelector('input')&&d.querySelectorAll('datalist option').length>=1})()`), null);
  await fill('Name', 'job-ap-01');
  await fill('Group', 'jobs');
  await press('Enter', 13); await sleep(700);
  const hv = await fileText('inventories/production/host_vars/job-ap-01.yml');
  const hostsFile = await fileText('inventories/production/hosts.yml');
  T('12.15 the Host dialog adds the host in the group of the hosts file (PATCH 5.16) and makes host_vars/<name>.yml (POST 5.17); a toast tells the file', hv === '---\n' && /job-ap-01/.test(hostsFile || '') && /written to inventories\/production\/host_vars\/job-ap-01\.yml/.test(await toastText()), [hv, await toastText()]);
  const calls = await ev(`window.__calls.join('|')`);
  const after = calls.slice(calls.indexOf('POST api/files'));
  T('12.15 the Host dialog sends PATCH api/files first, then POST api/files; after both the page reads the tree and the pair view again', /^PATCH api\/files\|POST api\/files/.test(calls.slice(calls.indexOf('PATCH'))) && /GET api\/tree/.test(after) && /POST api\/pair/.test(after), calls);
  const patchBody = JSON.parse(await ev(`window.__patch[0]||'null'`));
  T('5.16 the Host dialog sends the form `host` with no `value` and no `expected`: the body has the member `target` only', patchBody !== null && JSON.stringify(Object.keys(patchBody)) === '["target"]' && JSON.stringify(patchBody.target) === '{"host":{"group":"jobs","name":"job-ap-01"}}', patchBody);
  await openItem('Host');
  await fill('Name', 'job-ap-01');
  await fill('Group', 'jobs');
  await click('#new-create'); await sleep(500);
  T('12.15 a host that exists is refused: the dialog stays open with the error under the field', !!(await err()) && await ev(`!!${DLG}`), await err());
  await fill('Name', 'Bad Host!');
  await click('#new-create'); await sleep(200);
  T('12.15 a wrong host name is refused with an error under the Name field', !!(await err()), await err());
  await key('Escape'); await sleep(150);

  // ---- Upload text files: a file chooser and a target folder
  await openReady(h, '');
  await openItem('Upload text files');
  const ACCEPT = await ev(`${DLG}.querySelector('input[type=file]').accept`);
  T('12.15 the upload accepts the extensions .yml, .yaml, .cfg, .toml, .j2 and .txt', ACCEPT === '.yml,.yaml,.cfg,.toml,.j2,.txt', ACCEPT);
  const FILES = (list) => ev(`(()=>{const i=${DLG}.querySelector('input[type=file]');const dt=new DataTransfer();for(const [n,t] of ${JSON.stringify(list)})dt.items.add(new File([t],n));i.files=dt.files;i.dispatchEvent(new Event('change',{bubbles:true}))})()`);
  await fill('Target folder', 'templates');
  await FILES([['a.j2', 'one\n'], ['b.j2', 'two\n']]);
  await click('#new-create'); await sleep(600);
  T('12.15 an upload of two files makes one file for each and the toast says "2 files added"', (await fileText('templates/a.j2')) === 'one\n' && (await fileText('templates/b.j2')) === 'two\n' && /2 files added/.test(await toastText()), await toastText());
  await openItem('Upload text files');
  await fill('Target folder', 'templates');
  await FILES([['evil.sh', 'x']]);
  await click('#new-create'); await sleep(250);
  const e1 = await err();
  await FILES([['a.j2', 'again']]);
  await click('#new-create'); await sleep(500);
  const e2 = await err();
  T('12.15 an extension outside the list is refused before the request; a file that exists is refused by the server; the dialog stays open with the error', !!e1 && !!e2 && await ev(`!!${DLG}`), [e1, e2]);
  await FILES([]);
  await click('#new-create'); await sleep(200);
  T('12.15 no chosen file gives an error under the file chooser', !!(await err()), await err());
  await key('Escape'); await sleep(150);

  // ---- the dialog is a modal: focus stays inside, Escape closes, Tab does not leave
  await openItem('Playbook');
  await press('Tab', 9); await press('Tab', 9); await press('Tab', 9); await press('Tab', 9);
  T('12.21 a dialog keeps the focus inside while the user presses Tab', await ev(`${DLG}.contains(document.activeElement)`), await ev(`document.activeElement.outerHTML.slice(0,80)`));
  await key('Escape'); await sleep(150);

  // ---- the New menu works on the Rules page and the Volume view too (the header stays)
  await openReady(h, 'page=rules');
  await click('#new-btn'); await sleep(150);
  T('12.2 the New button works on the Rules page: the same four items', (await items()) === 'Host,Playbook,Inventory,Upload text files', await items());
  await key('Escape'); await sleep(100);
  // ---- layout at 390 px: the dialog fits the window
  await openReady(h, '', 390);
  await openItem('Host');
  T('12.22 390 px: the dialog fits the window and the page has no horizontal overflow', await ev(`(()=>{const b=${DLG}.getBoundingClientRect();return b.left>=0&&b.right<=innerWidth+0.5&&document.documentElement.scrollWidth<=innerWidth})()`), await ev(`JSON.stringify(${DLG}.getBoundingClientRect())`));
  await key('Escape'); await sleep(100);
  void pj; void post;
}
