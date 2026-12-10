// SPDX-License-Identifier: MIT OR Apache-2.0
// The header (12.2). Group: F2 (see sections.json).
// The checks come from the behaviour tests of the first design, rewritten to the spec: the version and the build come from the
// session, the selector reads `<inventory> / <playbook file>` with the inventory name of the API, and the dot follows the
// state of the pair view (5.10).
import { get, openReady, waitFor } from './f2_util.mjs';

export default async function (h) {
  const { ev, pj, T, click } = h;
  await openReady(h, '');
  const session = await get(h, 'api/session');
  const r = pj(await ev(`(()=>{const h=document.querySelector('#app-header');const q=s=>h.querySelector(s);const rect=e=>{const r=e.getBoundingClientRect();return [Math.round(r.left),Math.round(r.right),Math.round(r.top),Math.round(r.bottom)]};
    return JSON.stringify({h:h.offsetHeight,brand:q('.brand').innerText.replace(/\\s+/g,' '),title:q('.brand').title,logo:!!q('.brand svg.logo'),sel:q('#v18-sel').innerText.replace(/\\s+/g,' '),dot:!!q('#v18-sel .dot'),selCount:h.querySelectorAll('.selector').length,
      newTxt:q('#new-btn').innerText.trim(),newPrimary:q('#new-btn').classList.contains('btn--primary'),theme:!!q('#theme-btn .theme-icon--system'),user:!!q('#user-btn,.header-user,.v19-user,[data-user]'),more:q('#more-btn')&&q('#more-btn').getAttribute('aria-label'),
      order:[...h.querySelectorAll('#new-btn,#theme-btn,#user-btn,#more-btn')].map(x=>x.id),chip:!!q('#host-chip'),sels:!!q('.hd__sels'),right:rect(q('#more-btn'))[1],iw:innerWidth,text:h.innerText})})()`));
  T('12.2 header: the logo, the name Pupitre and the version and the build that the session gives', r.logo && r.brand === `Pupitre ${session.version}:${session.build}` && r.title === `Pupitre ${session.version}:${session.build}`, [r.brand, session.version, session.build]);
  T('12.2 header: ONE combined selector "production / update-job.yml" with a state dot at its start', r.selCount === 1 && r.sel === 'production / update-job.yml' && r.dot, r);
  T('12.2 header: the right part is New, the theme button (system icon) and the kebab menu "More actions"; no user chip, no user name', r.order.join() === 'new-btn,theme-btn,more-btn' && r.newTxt === 'New' && r.newPrimary && r.theme && r.more === 'More actions' && !r.user, r);
  T('12.2 header: no separate inventory selector, no playbook selector and no host chip in the header', !r.sels && !r.chip, r);
  T('12.2 header: 44 px high, full width (the last button ends inside the window)', r.h === 44 && r.right <= r.iw, [r.h, r.right, r.iw]);

  // The dot has the forms of the table of 12.2. The fake seed gives a passed pair, a failed pair, a live pair and a pair with no run.
  const PAIRS = [
    ['production', 'playbooks/job/update-job.yml', 'passed', 'dot--ok', 'Passed'],
    ['production', 'playbooks/mailer/deploy-mailer.yml', 'failed', 'dot--bad', 'Failed'],
    ['production', 'playbooks/proxy/render-config.yml', 'running', 'dot--run dot--pulse', 'Running'],
    ['production', 'playbooks/mailer/render-mailer-config.yml', 'idle', 'dot--idle', 'No run'],
  ];
  for (const [inv, pb, state, cls, word] of PAIRS) {
    await openReady(h, `inv=${inv}&pb=${pb}`);
    const pair = await h.ev(`fetch('api/pair',{method:'POST',headers:{'content-type':'application/json'},body:JSON.stringify({inventory:'${inv}',playbook:'${pb}'})}).then(r=>r.json()).then(p=>p.state)`);
    const d = pj(await ev(`(()=>{const d=document.querySelector('#v18-sel .dot');return JSON.stringify({cls:d.className,title:d.title,label:d.getAttribute('aria-label'),btn:document.querySelector('#v18-sel').getAttribute('aria-label')})})()`));
    T(`12.2 state dot: the pair state ${state} gives "${cls}", the word "${word}" in the title and in the label (a state is never only a colour)`, pair === state && d.cls === `dot ${cls}` && d.title === word && d.label === word && d.btn.endsWith(`, ${word}`), [pair, d]);
  }

  // On the Rules page and on the Volume view, the header stays: the selector shows the page name and is disabled.
  for (const [page, name] of [['rules', 'Rules'], ['volume', 'Volume']]) {
    await openReady(h, `page=${page}`);
    const p = pj(await ev(`JSON.stringify({sel:document.querySelector('#v18-sel').innerText.trim(),dis:document.querySelector('#v18-sel').disabled,dot:!!document.querySelector('#v18-sel .dot'),parts:['#new-btn','#theme-btn','#more-btn','.brand'].every(s=>!!document.querySelector('#app-header '+s)),tabs:!!document.querySelector('[role=tablist]')})`));
    T(`12.2 page ${page}: the header stays, the selector shows "${name}" and is disabled, there is no tab row`, p.sel === name && p.dis && !p.dot && p.parts && !p.tabs, p);
  }

  // The state of the pair moves the dot: a live pair turns grey after Stop (12.5). The pair view is read again at once.
  await openReady(h, 'inv=production&pb=playbooks/proxy/render-config.yml');
  await click('#btn-stop');
  T('12.2 state dot: Stop on a live run makes the dot leave blue (the pair is read again at once)', await waitFor(h, `!document.querySelector('#v18-sel .dot--run')`, 4000), await ev(`document.querySelector('#v18-sel').innerHTML`));

  // The theme button is the one of 12.26. The header keeps one row on a narrow window.
  await openReady(h, '', 390);
  T('12.2 header at 390 px: the buttons are inside the window and the header keeps its height', await ev(`(()=>{const h=document.querySelector('#app-header');const r=document.querySelector('#more-btn').getBoundingClientRect();return h.offsetHeight<=48&&r.right<=innerWidth&&document.documentElement.scrollWidth<=innerWidth})()`), await ev(`document.querySelector('#app-header').offsetHeight`));
}
