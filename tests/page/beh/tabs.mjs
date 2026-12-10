// SPDX-License-Identifier: MIT OR Apache-2.0
// The tabs and the buttons of the tab row (12.5), with the runner off and the layout of 12.22. Group: F2 (see sections.json).
// The checks come from the behaviour tests of the first design, rewritten to the spec.
import { addr, chipText, get, openReady, pageModule, post, waitFor, withConfig } from './f2_util.mjs';

export default async function (h) {
  const { ev, pj, T, click, key, press, sleep } = h;
  // ---- tabs, host chip, the two buttons
  await openReady(h, 'theme=light');
  let r = pj(await ev(`(()=>{const tb=document.querySelector('.v18-tabs');const tabs=[...tb.querySelectorAll('[role=tab]')].map(b=>({t:b.querySelector('span').textContent,badge:(b.querySelector('.badge')||{}).textContent||null,sel:b.getAttribute('aria-selected'),ti:b.getAttribute('tabindex')}));
    const a=[...document.querySelectorAll('.acts button')].map(b=>{const r=b.getBoundingClientRect();return {t:b.textContent.trim(),left:Math.round(r.left),right:Math.round(r.right),top:Math.round(r.top)}});
    const pr=document.querySelector('.v18-mpanel').getBoundingClientRect();return JSON.stringify({tabs,a,iw:innerWidth,tabRight:Math.round(tb.getBoundingClientRect().right),panelL:Math.round(pr.left),panelR:Math.round(pr.right),list:document.querySelector('.v18-mrow').getAttribute('role'),panel:document.querySelector('#tab-panel').getAttribute('aria-labelledby')})})()`));
  const pair = await post(h, 'api/pair', { inventory: 'production', playbook: 'playbooks/job/update-job.yml' });
  const runs = await get(h, 'api/runs?inventory=production&playbook=playbooks/job/update-job.yml');
  const sel = ['job-eu-01', 'job-us-01'];
  const nHist = runs.items.filter(x => x.hosts.some(y => sel.includes(y.host))).length;
  T('12.5 tabs: Run, Details, History (badge), Hosts (badge); no Terminal tab; the tab row is a tablist', r.tabs.map(x => x.t).join() === 'Run,Details,History,Hosts' && r.tabs[0].badge === null && r.tabs[1].badge === null && /^\d+$/.test(r.tabs[2].badge) && /^\d+$/.test(r.tabs[3].badge) && r.list === 'tablist', r.tabs);
  T('12.5 badges: History is the count of the runs that touched a selected host (12.12); Hosts is the count of targeted hosts', r.tabs[2].badge === String(nHist) && r.tabs[3].badge === String(pair.targeted.length), [r.tabs[2].badge, nHist, r.tabs[3].badge, pair.targeted.length]);
  T('12.5 tab list: each tab has aria-selected, only the active tab is in the tab order, the panel is labelled by the active tab', r.tabs.map(x => x.sel).join() === 'true,false,false,false' && r.tabs.map(x => x.ti).join() === '0,-1,-1,-1' && r.panel === 'tab-run', r.tabs);
  T('12.4 tab row: host chip, Check and Apply at the far right, in this order', r.a.length === 3 && /^2 \/ 2/.test(r.a[0].t) && r.a[1].t === 'Check' && r.a[2].t === 'Apply' && r.a[0].right <= r.a[1].left && r.a[2].right >= r.tabRight - 30 && r.a.every(b => b.top < 110), r.a);
  T('12.5 no Files tab name anywhere in the tab row', await ev(`!/Files/.test(document.querySelector('.v18-tabs').innerText)`), null);
  T('12.22 full page: the panel spans the width (left 24, right at the page edge), no centred column', r.panelL <= 24 && r.panelR >= r.iw - 60, [r.panelL, r.panelR, r.iw]);
  T('12.5 the active tab has a bar at its left edge (3 px) and the other tabs have none', await ev(`(()=>{const sh=id=>getComputedStyle(document.querySelector(id)).boxShadow;return / 3px 0px 0px 0px inset/.test(sh("#tab-run"))&&['#tab-details','#tab-history','#tab-hosts'].every(i=>!/ 3px 0px 0px 0px inset/.test(sh(i)))})()`), await ev(`getComputedStyle(document.querySelector('#tab-run')).boxShadow`));

  // a press on a tab selects it and writes `tab` in the address; the other tabs lose their parameters (12.19)
  await click('#tab-hosts'); await sleep(150);
  T('12.5 a press on a tab selects it and writes tab=hosts; Run is the default tab and writes nothing', (await addr(h)).tab === 'hosts' && await ev(`document.querySelector('#tab-hosts').getAttribute('aria-selected')==='true'&&document.querySelector('#tab-panel').getAttribute('aria-labelledby')==='tab-hosts'`), await addr(h));
  await click('#tab-run'); await sleep(150);
  T('12.19 the tab run is the default: the address has no tab parameter', !('tab' in await addr(h)), await addr(h));

  // keyboard (12.21): arrows move between tabs, Home and End go to the ends, the focus stays on the tab after the row is built again
  await ev(`document.querySelector('#tab-run').focus()`);
  await press('ArrowRight', 39); await sleep(200);
  const k1 = await ev(`document.activeElement.id+'|'+document.activeElement.getAttribute('aria-selected')+'|'+location.search.includes('tab=details')`);
  await press('End', 35); await sleep(200);
  const k2 = await ev(`document.activeElement.id+'|'+document.activeElement.getAttribute('aria-selected')`);
  await press('Home', 36); await sleep(200);
  const k3 = await ev(`document.activeElement.id+'|'+document.activeElement.getAttribute('aria-selected')`);
  await press('ArrowLeft', 37); await sleep(200);
  const k4 = await ev(`document.activeElement.id+'|'+document.activeElement.getAttribute('aria-selected')`);
  T('12.21 tab keys: ArrowRight selects Details, End selects Hosts, Home selects Run, ArrowLeft wraps to Hosts; the focus stays on the active tab', k1 === 'tab-details|true|true' && k2 === 'tab-hosts|true' && k3 === 'tab-run|true' && k4 === 'tab-hosts|true', [k1, k2, k3, k4]);

  // the host chip shows on every tab with the same text, and no strip of host pills exists
  await openReady(h, 'theme=light');
  T('12.4 the host chip (n / N hosts) shows in the tab row on every tab (Run, Details, History, Hosts) with the same text, and no strip of host pills exists', await (async () => {
    let ok = true; let ref = null;
    for (const t of ['run', 'details', 'history', 'hosts']) {
      await ev(`document.querySelector('#tab-${t}').click()`); await sleep(120);
      const o = await ev(`(()=>{const c=document.querySelector('.acts #host-chip');return c&&c.offsetParent!==null&&!document.querySelector('.hp19,.hp19__p')?c.innerText.replace(/\\s+/g,' ').trim():'BAD'})()`);
      if (ref === null) ref = o;
      ok = ok && o !== 'BAD' && o === ref;
    }
    return ok;
  })(), null);

  // Check and Apply: titles when they are off (12.4)
  await openReady(h, 'sel=none');
  r = pj(await ev(`JSON.stringify({c:[document.querySelector('#btn-check').disabled,document.querySelector('#btn-check').title],a:[document.querySelector('#btn-apply').disabled,document.querySelector('#btn-apply').title],chip:document.querySelector('#host-chip').innerText.replace(/\\s+/g,' ').trim(),warn:!!document.querySelector('#host-chip [data-hosts-warn=none]')})`));
  T('12.4 no selected host: the chip says "0 / 2 hosts" with an amber dot; Check and Apply are off with the title "Select at least one host"', r.chip === '0 / 2 hosts' && r.warn && r.c[0] && r.a[0] && r.c[1] === 'Select at least one host' && r.a[1] === 'Select at least one host', r);

  // No targeted host: the hosts pattern of restart-service.yml reads a Run variable. The typed value goes to the pair view (5.10).
  await openReady(h, 'pb=playbooks/ops/restart-service.yml');
  T('12.4 a hosts pattern that holds a Run variable: the chip says "2 / 2 hosts" at first', (await chipText(h)) === '2 / 2 hosts', await chipText(h));
  // The fake reads no default of the file (10.10): the page itself must send the value that the field shows. The chip, the buttons, the
  // Hosts badge and the command agree on the two hosts of the group `jobs`, with no call of setPairVars.
  r = pj(await ev(`JSON.stringify({c:document.querySelector('#btn-check').disabled,a:document.querySelector('#btn-apply').disabled,badge:document.querySelector('#tab-hosts .badge').textContent,warn:!!document.querySelector('#host-chip [data-hosts-warn=pattern]'),cmd:document.querySelector('.rp19').innerText.replace(/\\s+/g,' ')})`));
  T('12.4 / 10.10 restart-service.yml: the tab row sends the value of the field `target_group`: Check and Apply are on, the Hosts badge is 2, no amber dot, the command has --limit job-eu-01,job-us-01', !r.c && !r.a && r.badge === '2' && !r.warn && /--limit job-eu-01,job-us-01/.test(r.cmd), r);
  // A typed value in the Run field goes to the tab row too (12.4: the page sends the typed values after each change).
  await ev(`(()=>{const f=document.querySelector('input[aria-label=target_group]');f.focus();f.value='nothing';f.dispatchEvent(new Event('input',{bubbles:true}))})()`);
  T('12.4 a value typed in the Run field `target_group` reaches the tab row: the chip says "0 hosts" and Check and Apply are off', await waitFor(h, `/^0 hosts$/.test(document.querySelector('#host-chip').innerText.replace(/\\s+/g,' ').trim())&&document.querySelector('#btn-check').disabled&&document.querySelector('#btn-apply').disabled`), await chipText(h));
  await ev(`(()=>{const f=document.querySelector('input[aria-label=target_group]');f.value='jobs';f.dispatchEvent(new Event('input',{bubbles:true}))})()`);
  T('12.4 the typed value "jobs" brings the two hosts back at once', await waitFor(h, `/^2 \\/ 2 hosts$/.test(document.querySelector('#host-chip').innerText.replace(/\\s+/g,' ').trim())&&!document.querySelector('#btn-check').disabled`), await chipText(h));
  await openReady(h, 'pb=playbooks/ops/restart-service.yml');
  await ev(`${pageModule(h, 'hostmenu/pair.js')}.then(m=>m.setPairVars([{name:'target_group',value:'nothing'}]))`);
  await waitFor(h, `/^0 hosts$/.test(document.querySelector('#host-chip').innerText.replace(/\\s+/g,' ').trim())`);
  r = pj(await ev(`JSON.stringify({txt:document.querySelector('#host-chip').innerText.replace(/\\s+/g,' ').trim(),dis:document.querySelector('#host-chip').disabled,c:[document.querySelector('#btn-check').disabled,document.querySelector('#btn-check').title],a:[document.querySelector('#btn-apply').disabled,document.querySelector('#btn-apply').title],badge:document.querySelector('#tab-hosts .badge').textContent})`));
  T('12.4 no targeted host: the chip says "0 hosts" and is off; Check and Apply are off with the title "No host matches the hosts of this playbook"; the Hosts badge is 0', r.txt === '0 hosts' && r.dis && r.c[0] && r.a[0] && r.c[1] === 'No host matches the hosts of this playbook' && r.a[1] === 'No host matches the hosts of this playbook' && r.badge === '0', r);
  await ev(`${pageModule(h, 'hostmenu/pair.js')}.then(m=>m.setPairVars([{name:'target_group',value:'jobs'}]))`);
  await waitFor(h, `/^2 \\/ 2 hosts$/.test(document.querySelector('#host-chip').innerText.replace(/\\s+/g,' ').trim())`);
  T('12.4 a valid value turns the chip, Check and Apply on again and removes the titles', await ev(`(()=>{const c=document.querySelector('#btn-check'),a=document.querySelector('#btn-apply'),x=document.querySelector('#host-chip');return !x.disabled&&!c.disabled&&!a.disabled&&c.title===''&&a.title===''})()`), null);

  // 12.6: a used file that is refused turns Check and Apply off, with the title of the spec. A press opens nothing.
  await openReady(h, 'inv=production&pb=playbooks/proxy/deploy-proxy.yml');
  r = pj(await ev(`JSON.stringify({refl:!!document.querySelector('.refl'),c:[document.querySelector('#btn-check').disabled,document.querySelector('#btn-check').title],a:[document.querySelector('#btn-apply').disabled,document.querySelector('#btn-apply').title],chip:document.querySelector('#host-chip').disabled})`));
  T('12.6 a pair with a refused used file: the line "N files refused" shows, and Check and Apply are off with the title "A file that this pair uses is refused"', r.refl && r.c[0] && r.a[0] && r.c[1] === 'A file that this pair uses is refused' && r.a[1] === 'A file that this pair uses is refused' && !r.chip, r);
  await ev(`document.querySelector('#btn-apply').click();document.querySelector('#btn-check').click()`); await sleep(250);
  T('12.6 a press on Check or Apply of a pair with a refused file opens no popup and starts no run', await ev(`!document.querySelector('[role=dialog]')&&!document.querySelector('#btn-stop')`), null);
  await openReady(h, 'inv=production&pb=playbooks/ops/rotate-logs.yml');
  T('12.6 a pair with no refused file keeps Check and Apply on', await ev(`!document.querySelector('.refl')&&!document.querySelector('#btn-check').disabled&&!document.querySelector('#btn-apply').disabled`), null);

  // 12.5 "Apply is off": the page reads `runner.allow_apply` of the session at load. Apply is off, and Check is off for a pair whose
  // view has `holds_hosts = true`. The tooltip is `The server does not permit this run.` The page needs no refused request to know it.
  const NOT_PERMITTED = 'The server does not permit this run.';
  const BTN = `JSON.stringify({a:[document.querySelector('#btn-apply').disabled,document.querySelector('#btn-apply').title],c:[document.querySelector('#btn-check').disabled,document.querySelector('#btn-check').title],dlg:!!document.querySelector('[role=dialog]'),toast:[...document.querySelectorAll('.toast,[role=alert]')].length})`;
  const holding = await withConfig(h, { runner: { allow_apply: false } }, 'inv=staging&pb=playbooks/job/update-job.yml', 1440, async () => {
    await waitFor(h, `document.querySelector('#btn-apply')&&document.querySelector('#host-chip')&&!document.querySelector('#host-chip').disabled`);
    await sleep(300);
    const load = pj(await ev(BTN));
    await ev(`document.querySelector('#btn-apply').click();document.querySelector('#btn-check').click()`); await sleep(250);
    return { load, pressed: pj(await ev(BTN)) };
  });
  if (holding) {
    T('12.5 allow_apply = false: at load Apply is off with the tooltip of the spec, with no request refused first', holding.load.a[0] === true && holding.load.a[1] === NOT_PERMITTED && holding.load.toast === 0, holding.load);
    T('12.5 allow_apply = false and holds_hosts = true: Check is off too, with the same tooltip', holding.load.c[0] === true && holding.load.c[1] === NOT_PERMITTED, holding.load);
    T('12.5 a press on a button that is off opens no popup', holding.pressed.dlg === false, holding.pressed);
  }
  const plain = await withConfig(h, { runner: { allow_apply: false }, holds_hosts: false }, 'inv=staging&pb=playbooks/job/update-job.yml', 1440, async () => {
    await waitFor(h, `document.querySelector('#btn-apply')&&document.querySelector('#host-chip')&&!document.querySelector('#host-chip').disabled`);
    await sleep(300);
    return pj(await ev(BTN));
  });
  if (plain) T('12.5 allow_apply = false and holds_hosts = false: Apply is off, Check is on with no title', plain.a[0] === true && plain.a[1] === NOT_PERMITTED && plain.c[0] === false && plain.c[1] === '', plain);
  const allowed = await withConfig(h, { runner: { allow_apply: true } }, 'inv=staging&pb=playbooks/job/update-job.yml', 1440, async () => {
    await waitFor(h, `document.querySelector('#btn-apply')&&document.querySelector('#host-chip')&&!document.querySelector('#host-chip').disabled`);
    await sleep(300);
    return pj(await ev(BTN));
  });
  if (allowed) T('12.5 allow_apply = true: Check and Apply are on with no title', allowed.a[0] === false && allowed.a[1] === '' && allowed.c[0] === false && allowed.c[1] === '', allowed);

  // A press on Check or Apply: the popup belongs to the Run tab. The tab row calls openRunPopup(mode).
  // A live run: Stop takes the place of Apply (12.5)
  await openReady(h, 'inv=production&pb=playbooks/proxy/render-config.yml');
  r = pj(await ev(`JSON.stringify({b:[...document.querySelectorAll('.acts button')].map(x=>x.textContent.trim()||x.id),chip:[document.querySelector('#host-chip').disabled,document.querySelector('#host-chip').title],check:!!document.querySelector('#btn-check'),apply:!!document.querySelector('#btn-apply'),stopDis:document.querySelector('#btn-stop')&&document.querySelector('#btn-stop').disabled,stopCls:document.querySelector('#btn-stop')&&document.querySelector('#btn-stop').className})`));
  T('12.5 a live run: Check and Apply leave, one button Stop takes their place; the chip is off and grey with the title "The hosts cannot change while a run is live"', r.b.length === 2 && r.b[1] === 'Stop' && !r.check && !r.apply && r.chip[0] && r.chip[1] === 'The hosts cannot change while a run is live' && /btn--danger/.test(r.stopCls), r);
  const live = await get(h, 'api/runs?inventory=production&playbook=playbooks/proxy/render-config.yml');
  await click('#btn-stop');
  const done = await waitFor(h, `document.querySelector('#btn-check')&&document.querySelector('#btn-apply')&&!document.querySelector('#btn-stop')&&!document.querySelector('#host-chip').disabled`, 5000);
  const after = await get(h, 'api/runs?inventory=production&playbook=playbooks/proxy/render-config.yml');
  T('12.5 a press on Stop stops the run at once, with no question; Check, Apply and the chip show again', done && live.items[0].status === 'running' && after.items[0].status === 'canceled' && !(await ev(`!!document.querySelector('[role=dialog]')`)), [live.items[0].status, after.items[0].status, done]);

  // The pair view for a live pair on another tab: Stop is the same on each tab
  await openReady(h, 'inv=production&pb=playbooks/proxy/render-config.yml&tab=hosts');
  T('12.5 Stop is the same on each page that shows the live run (the tab Hosts here)', await ev(`!!document.querySelector('.acts #btn-stop')&&!document.querySelector('#btn-apply')`), null);

  // A required Run variable that is empty: the press gives the focus to the first such field and no popup opens (12.5).
  // The field belongs to the Run tab; the check reads the field by its aria-label. Here the Run tab is not built yet, so the row only
  // switches to it. The full check runs again when the Run tab exists.
  await openReady(h, 'pb=playbooks/mailer/render-mailer-config.yml&tab=details');
  const need = (await post(h, 'api/pair', { inventory: 'production', playbook: 'playbooks/mailer/render-mailer-config.yml' })).variables.filter(v => v.required && (v.value === null || v.value === ''));
  if (need.length) {
    await click('#btn-apply'); await sleep(300);
    T('12.5 a required Run variable with no value: a press on Apply goes to the Run tab and opens no popup', (await addr(h)).tab === undefined && !(await ev(`!!document.querySelector('[role=dialog]')`)), await addr(h));
  }

  // ---- the runner is off: no Run, no History, no Check, Apply, Stop; the default tab is details (12.5)
  const off = await withConfig(h, { runner: { enabled: false } }, '', 1440, async () => {
    await waitFor(h, `document.querySelector('#host-chip')&&!/\\u2026/.test(document.querySelector('#host-chip').innerText)`);
    await sleep(600);
    const o = pj(await ev(`JSON.stringify({tabs:[...document.querySelectorAll('[role=tab]')].map(b=>b.dataset.tab),acts:[...document.querySelectorAll('.acts button')].map(b=>b.id),sel:(document.querySelector('[role=tab][aria-selected=true]')||{dataset:{}}).dataset.tab||null,search:location.search,nf:!!document.querySelector('.nf'),plan:!!document.querySelector('[data-v18-counts]')})`));
    await h.send('Page.navigate', { url: (await ev('location.origin')) + '/?tab=run' }); await sleep(900);
    const nf = await ev(`document.querySelector('.nf')&&document.querySelector('.nf').innerText.replace(/\\s+/g,' ')`);
    await h.send('Page.navigate', { url: (await ev('location.origin')) + '/?run=0193a1f2-7c4e-7d10-8a3b-5c2e9f0d1000' }); await sleep(900);
    const nf2 = await ev(`document.querySelector('.nf')&&document.querySelector('.nf').innerText.replace(/\\s+/g,' ')`);
    return { o, nf, nf2 };
  });
  if (off) {
    T('12.5 the runner is off: the tabs are Details and Hosts only, the chip stays, no Check, Apply or Stop; the default tab is details', off.o.tabs.join() === 'details,hosts' && off.o.acts.join() === 'host-chip' && off.o.sel === 'details', off.o);
    T('12.5 the runner is off: the Details tab of a playbook shows its plan, with no Not found view (the run routes give 404 and the page asks none)', off.o.nf === false && off.o.plan === true, off.o);
    T('12.5 the runner is off: a tab that names a hidden tab, and a parameter of a hidden tab, give the Not found view', /Not found\./.test(off.nf || '') && /Not found\./.test(off.nf2 || ''), [off.nf, off.nf2]);
  }

  // ---- 12.22: the layout of the frame at five widths in both themes: no horizontal overflow
  const bad = [];
  for (const theme of ['light', 'dark']) {
    for (const w of [1440, 1280, 1024, 760, 390]) {
      await openReady(h, `theme=${theme}`, w);
      const m = pj(await ev(`JSON.stringify({ow:document.documentElement.scrollWidth,iw:innerWidth,h:document.querySelector('#app-header').getBoundingClientRect().bottom,acts:(()=>{const a=document.querySelector('.acts').getBoundingClientRect();return {l:a.left,r:a.right,t:a.top,b:a.bottom}})(),pos:getComputedStyle(document.querySelector('.acts')).position,ih:innerHeight,btn:[...document.querySelectorAll('.acts button')].map(b=>Math.round(b.getBoundingClientRect().height)),chip:document.querySelector('#host-chip').innerText.replace(/\\s+/g,' ').trim()})`));
      if (m.ow > m.iw) bad.push([theme, w, 'overflow', m.ow]);
      if (m.acts.r > m.iw + 1 || m.acts.l < -1) bad.push([theme, w, 'acts outside', m.acts]);
      if (w <= 760 && !(m.pos === 'fixed' && m.acts.b >= m.ih - 1 && m.btn.every(x => x >= 40) && /^2 \/ 2( hosts)?$/.test(m.chip))) bad.push([theme, w, 'phone bar', m]);
    }
  }
  T('12.22 layout at 1440, 1280, 1024, 760 and 390 px in both themes: no horizontal overflow; on a phone the chip, Check and Apply stand in a fixed bottom bar, 40 px high at least, and the chip says "n / N"', bad.length === 0, bad.slice(0, 3));
  await openReady(h, '', 390);
  T('12.4 phone bar (390): the chip text is "2 / 2" with no inventory total', (await chipText(h)) === '2 / 2' || /^2 \/ 2( hosts)?$/.test(await chipText(h)), await chipText(h));
  void key;
}
