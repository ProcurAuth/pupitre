// SPDX-License-Identifier: MIT OR Apache-2.0
// The helpers of the F4 sections (History, Hosts, Details, editor colours). Group: F4.
// The checks of these sections come from the behaviour tests of the first design. The page takes the full path of a playbook in the
// address (12.19), the real run ids are v7 UUIDs (2.1) and the inventory names are the names of the volume. `adapt` rewrites the short
// names of the mockup to these forms, so a check can keep its text.
import { waitFor } from './f2_util.mjs';

export { waitFor };

/** The full path of each playbook of the fake volume, by its file name. */
export const PB = {
  'update-job.yml': 'playbooks/job/update-job.yml',
  'deploy-proxy.yml': 'playbooks/proxy/deploy-proxy.yml',
  'render-config.yml': 'playbooks/proxy/render-config.yml',
  'deploy-mailer.yml': 'playbooks/mailer/deploy-mailer.yml',
  'render-mailer-config.yml': 'playbooks/mailer/render-mailer-config.yml',
  'cron-restart.yml': 'playbooks/ops/cron-restart.yml',
  'rotate-logs.yml': 'playbooks/ops/rotate-logs.yml',
  'restart-service.yml': 'playbooks/ops/restart-service.yml',
};

/** The real run ids of the seed of the pair update-job on production. The id ends with the number of the run. */
export const RUN = n => `0193a1f2-7c4e-7d10-8a3b-5c2e9f0d${n}`;
export const R_APPLY = RUN('1000');
export const R_CHECK = RUN('1001');

/** Rewrite an address of the mockup to an address of the page. */
export function fix(query) {
  let q = String(query || '');
  // The page needs the inventory with the playbook (12.19). The mockup had one inventory by default.
  if (/(^|&)pb=/.test(q) && !/(^|&)inv=/.test(q)) q += '&inv=production';
  // At the size `many` the page starts on the first playbook of the volume. The checks of the mockup start on update-job.
  if (/(^|&)scale=many(&|$)/.test(q) && !/(^|&)pb=/.test(q)) q += '&inv=production&pb=update-job.yml';
  return q
    .replace(/(^|&)pb=([^&]+)/g, (m, a, name) => `${a}pb=${PB[name] || name}`)
    .replace(/(^|&)run=r100(?=&|$)/g, `$1run=${R_APPLY}`)
    .replace(/(^|&)inv=(Production|Staging)/g, (m, a, name) => `${a}inv=${name.toLowerCase()}`);
}

/** The `open` and `openH` of the harness, with the address rewritten. They wait until the pair view has come. */
export function adapt(h) {
  const open = async (q, w = 1440, theme) => {
    await h.open(fix(q), w, theme);
    await waitFor(h, `document.querySelector('#tab-panel')&&!/Loading/.test(document.querySelector('#tab-panel').innerText)&&document.querySelector('[role=tab][aria-selected=true]')`, 4000);
    await h.sleep(80);
  };
  const openH = async (q, w, hh, theme) => {
    await h.openH(fix(q), w, hh, theme);
    await waitFor(h, `document.querySelector('#tab-panel')&&!/Loading/.test(document.querySelector('#tab-panel').innerText)&&document.querySelector('[role=tab][aria-selected=true]')`, 4000);
    await h.sleep(80);
  };
  return { open, openH, ev: h.ev, T: h.T };
}

/** Call a route of the fake API from the page and give its JSON answer. */
export const get = (h, path) => h.ev(`fetch(${JSON.stringify(path)}).then(r=>r.json())`);
