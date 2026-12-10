// SPDX-License-Identifier: MIT OR Apache-2.0
// The Rules page (12.18). Group: F2 (see sections.json).
// The page shows what GET /api/rules gives (5.18), in six sections. The checks of the old page about links on the Run tab and in Details
// belong to the groups F3 and F4: they are in their sections.
import { addr, get, openReady, waitFor } from './f2_util.mjs';

export default async function (h) {
  const { ev, pj, T, click, sleep } = h;
  await openReady(h, 'page=rules&theme=light');
  const data = await get(h, 'api/rules');
  await waitFor(h, `document.querySelector('[data-v19-rules-page] h2')`);
  const r = pj(await ev(`JSON.stringify({h:document.querySelector('[data-v19-rules-page] .v19-pg__t').textContent,
    secs:[...document.querySelectorAll('[data-v19-rules-page] .v19-sec__h')].map(x=>({t:x.querySelector('h3').textContent,n:(x.querySelector('.badge')||{}).textContent||null})),
    ruleIds:[...document.querySelectorAll('[data-v19-rule] .v19-rule__c')].map(x=>x.textContent),ruleNames:[...document.querySelectorAll('[data-v19-rule] .v19-rule__n')].map(x=>x.textContent),
    files:[...document.querySelectorAll('[data-v19-rule]')].map(x=>x.closest('[role=row]').lastElementChild.innerText.trim()),
    chips:[...document.querySelectorAll('[data-section=modules] .v19-chips')].map(c=>c.children.length),note:document.querySelector('[data-section=modules] .v19-sec__t').textContent,
    tables:Object.fromEntries([...document.querySelectorAll('[data-v19-rules-page] [role=table]')].map(t=>[t.getAttribute('aria-label'),t.querySelectorAll('[role=row]').length-1])),
    tabs:!!document.querySelector('[role=tablist]'),sel:document.querySelector('#v18-sel').innerText.trim(),header:!!document.querySelector('#app-header #new-btn'),text:document.querySelector('#app-main').innerText})`));
  T('12.18 the page has the title Rules, no tab bar, the same header, and the selector shows "Rules"', r.h === 'Rules' && !r.tabs && r.header && r.sel === 'Rules', r);
  T('12.18 the six sections stand in this order: Rules that refuse a file, Allowed modules, Forbidden keywords, Refused variables, Reserved names, Expected layout', r.secs.map(x => x.t).join('|') === 'Rules that refuse a file|Allowed modules|Forbidden keywords|Refused variables|Reserved names|Expected layout', r.secs);
  T('12.18 the section 1 lists each rule with its name and its id, and the count in the section head is the number of rules (GET /api/rules)', r.ruleIds.join() === data.rules.map(x => x.id).join() && r.ruleNames.join() === data.rules.map(x => x.name).join() && r.secs[0].n === String(data.rules.length), [r.ruleIds, r.secs[0]]);
  T('12.18 the count of files of a rule is the number of files that fail it (A1 1, A3 2, A8 1) and a rule with no file shows 0', r.files.join() === data.rules.map(x => String(x.files.length)).join(), r.files);
  T('12.18 the section Allowed modules has the chips of the modules (with their count), the list of lookups, and the sentence "They come from the configuration of Pupitre."', r.chips.join() === `${data.modules.length},${data.lookups.length}` && r.secs[1].n === String(data.modules.length) && r.note === 'They come from the configuration of Pupitre.', [r.chips, r.note]);
  T('12.18 the tables of keywords, refused variables, reserved names and layout have one row for each item of the answer', r.tables['Forbidden keywords'] === data.forbidden_keywords.length && r.tables['Refused variables'] === data.refused_variables.length && r.tables['Reserved names'] === data.pupitre_variables.length && r.tables['Expected layout'] === data.layout.entries.length, r.tables);
  T('12.18 the sections 3 and 4 show the keyword or the variable and the reason in text', data.forbidden_keywords.every(k => r.text.includes(k.keyword) && r.text.includes(k.why)) && data.refused_variables.every(k => r.text.includes(k.name)), null);
  T('12.18 nothing about users, rights, a queue, versions or a gate shows (the old page had it)', !/\b(admin|user rights|queue|folder version|snapshot|gate|release record)\b/i.test(r.text), (r.text.match(/\b(admin|queue|folder version|snapshot|gate|release record)\b/i) || [])[0]);

  // the count of files of a rule is a link that opens the first such file in Details
  const first = data.rules.find(x => x.files.length);
  await ev(`document.querySelector('[data-v19-rulefiles=${first.id}]').click()`);
  await waitFor(h, `document.querySelector('[role=tablist]')`);
  const a = await addr(h);
  T('12.18 the count of files of a rule is a link that opens the first such file in Details (tab=details, file=<path>)', a.tab === 'details' && a.file === first.files[0] && !('page' in a), a);
  await ev(`history.back()`); await waitFor(h, `document.querySelector('[data-v19-rules-page]')`);
  T('12.18 the Back button returns to the Rules page', (await addr(h)).page === 'rules', await addr(h));
  T('12.18 a rule with no file has a count that is not a link', await ev(`(()=>{const c=document.querySelector('[data-v19-rule=A2]').closest('[role=row]').lastElementChild;return c.innerText.trim()==='0'&&!c.querySelector('a')})()`), null);

  // the kebab entry opens the page and Back returns (12.19)
  await openReady(h, 'tab=details&theme=light');
  await click('#more-btn'); await sleep(150);
  await ev(`[...document.querySelectorAll('.menu .menu__item')].find(b=>b.textContent.trim()==='Rules').click()`);
  await waitFor(h, `document.querySelector('[data-v19-rules-page] h2')`);
  T('12.18 the kebab item Rules opens the page; the Back button returns to the view before', (await addr(h)).page === 'rules', await addr(h));
  await ev(`history.back()`); await waitFor(h, `document.querySelector('[role=tablist]')`);
  T('12.19 Back returns to the view before the Rules page (the tab bar shows again)', await ev(`!document.querySelector('[data-v19-rules-page]')&&!!document.querySelector('[role=tablist]')`), null);

  // layout: five widths, two themes, no horizontal overflow (12.22)
  const bad = [];
  for (const theme of ['light', 'dark']) {
    for (const w of [1440, 1280, 1024, 760, 390]) {
      await openReady(h, `page=rules&theme=${theme}`, w);
      await waitFor(h, `document.querySelector('[data-v19-rules-page] h2')`);
      const m = pj(await ev(`JSON.stringify({ow:document.documentElement.scrollWidth,iw:innerWidth,cut:[...document.querySelectorAll('[data-v19-rules-page] [role=table]')].filter(t=>t.scrollWidth>t.clientWidth+1).length})`));
      if (m.ow > m.iw || m.cut) bad.push([theme, w, m]);
    }
  }
  T('12.22 the Rules page at 1440, 1280, 1024, 760 and 390 px in both themes: no horizontal overflow and no table that is wider than its box', bad.length === 0, bad.slice(0, 2));
}
