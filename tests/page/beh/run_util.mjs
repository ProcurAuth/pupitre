// SPDX-License-Identifier: MIT OR Apache-2.0
// The helpers of the sections of the Run tab (run, popups, options, command, run-layout, live, terminal). Group: F3.
//
// The checks of the first design open it with the addresses of the mockup: `pb=update-job.yml`, `state=running`,
// `confirm=1`. The real page knows only the addresses of 12.19. This module turns the address of a check into a real one:
// - `pb=<file name>` becomes the playbook path of the volume (2.1).
// - `state=running|done|failed|check` makes the run in the fake API (extension `11_runs.mjs`), as if another page had started it.
//   The page shows it in the Run tab. A run that ends in the page stays in the panel (12.6). The helper waits for the end.
// - `confirm=1` opens the page and presses `Apply`.
import { waitFor } from './f2_util.mjs';
import { FAKE_PARAMS } from '../harness/index.mjs';

/** The playbook path of each demo playbook, by file name. */
export const PB = Object.freeze({
  'deploy-proxy.yml': 'playbooks/proxy/deploy-proxy.yml',
  'render-config.yml': 'playbooks/proxy/render-config.yml',
  'deploy-mailer.yml': 'playbooks/mailer/deploy-mailer.yml',
  'render-mailer-config.yml': 'playbooks/mailer/render-mailer-config.yml',
  'update-job.yml': 'playbooks/job/update-job.yml',
  'cron-restart.yml': 'playbooks/ops/cron-restart.yml',
  'rotate-logs.yml': 'playbooks/ops/rotate-logs.yml',
  'restart-service.yml': 'playbooks/ops/restart-service.yml',
});

/** The start of the run ids of the seed: the id of the run `r10N` of the mockup ends with the digit N. */
const RUN_ID_PREFIX = '0193a1f2-7c4e-7d10-8a3b-5c2e9f0d100';

/** The id of the seed run that the mockup names `r10N`. */
export const runId = (n) => RUN_ID_PREFIX + n;

/** The parameters of the mockup that the real page does not know. */
const MOCKUP_ONLY = ['state', 'signer', 'lines', 'confirm'];

/** The address of 12.19 for the address of a check. It gives `{query, mockup}`: `mockup` has the parameters that were removed. */
export function realAddress(q) {
  const sp = new URLSearchParams(q || '');
  const mockup = {};
  for (const k of MOCKUP_ONLY) if (sp.has(k)) { mockup[k] = sp.get(k); sp.delete(k); }
  if (sp.has('pb') && PB[sp.get('pb')]) sp.set('pb', PB[sp.get('pb')]);
  // The run ids of the mockup (`r100`) are the last digit of the run ids of the seed.
  const rid = /^r10([0-9a-f])$/.exec(sp.get('run') || '');
  if (rid) sp.set('run', RUN_ID_PREFIX + rid[1]);
  // URLSearchParams writes `/` and `,` in percent form. The page writes them as they are, and so do the checks.
  const query = sp.toString().replace(/%2F/gi, '/').replace(/%2C/gi, ',').replace(/%3A/gi, ':');
  return { query, mockup };
}

/** Call a test-only route of the fake API (extension `11_runs.mjs`) from the test process. It gives the JSON answer. */
async function post(h, name, body) {
  const res = await fetch(`${h.base}/api/run-test/${name}`, { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify(body) });
  return res.json();
}

/** Set the step of the simulated runs when it is not this value already. */
async function setSpeed(h, ms) {
  if (h.__f3speed === ms) return;
  await post(h, 'speed', { ms });
  h.__f3speed = ms;
}

/** Make a run in the fake API. It gives the answer of the route. */
export const makeRun = (h, body) => post(h, 'run', body);

/** Set the outcome of the next runs that the page starts: `{states, fail}` or `{clear:true}`. */
export const setOutcome = async (h, body) => { h.__f3out = !body.clear; return post(h, 'outcome', body); };

/** True when the panel shows a run that has ended. */
export const RUN_ENDED = `(()=>{const s=document.querySelector('.rp19 .v19-rh__s');return !!s&&!/^(Starting|Running)/.test(s.textContent.trim())})()`;

/** Wait until the run of the panel has ended. */
export const waitEnded = (h, ms = 15000) => waitFor(h, RUN_ENDED, ms);

/** Press a button after the page is ready. */
async function ready(h) {
  await waitFor(h, `document.querySelector('#host-chip')&&!/\\u2026/.test(document.querySelector('#host-chip').innerText)||document.querySelector('[data-v19-rules-page],[data-volume-page],.nf')`);
}

/**
 * The `open` and `openH` of a section: the same as the harness, with the addresses of the checks turned into real ones.
 * `h.open(q, w, theme)` and `h.openH(q, w, hh, theme)`. Each gives after the page is ready.
 */
export function f3(h) {
  async function openH(q, w, hh, theme) {
    const { query, mockup } = realAddress(q);
    const kind = mockup.state;
    // A run of many hosts has a long timeline: its step is short, so it ends in a few seconds.
    const manyHosts = (new URLSearchParams(query).get('hosts') || '').split(',').length > 8;
    const speed = kind && kind !== 'running' ? (manyHosts ? 2 : 25) : 400;
    await setSpeed(h, 400);
    if (h.__f3out) await setOutcome(h, { clear: true });
    await h.openH(query, w, hh, theme);
    await ready(h);
    if (kind) {
      if (['running', 'done', 'failed', 'check', 'pageclosed'].includes(kind)) {
        const where = new URLSearchParams(await h.ev('location.search'));
        const body = { inventory: where.get('inv'), playbook: where.get('pb'), kind: kind === 'pageclosed' ? 'running' : kind };
        if (where.get('hosts')) body.hosts = where.get('hosts').split(',');
        await setSpeed(h, speed);
        await makeRun(h, body);
        // The parameters that only the fake API reads do not go to the page (the harness drops them in the same way).
        const pageQuery = new URLSearchParams(query);
        for (const k of FAKE_PARAMS) pageQuery.delete(k);
        const pq = pageQuery.toString().replace(/%2F/gi, '/').replace(/%2C/gi, ',').replace(/%3A/gi, ':');
        await h.send('Page.navigate', { url: h.base + '/' + (pq ? '?' + pq : '') });
        await h.sleep(600);
        if (theme) { await h.ev(`document.documentElement.setAttribute('data-theme','${theme}')`); await h.sleep(100); }
        await ready(h);
        await waitFor(h, `document.querySelector('.rp19 .v19-rh__s')`);
        if (kind !== 'running' && kind !== 'pageclosed') await waitEnded(h);
        await setSpeed(h, 400);
      }
    }
    if (mockup.confirm) {
      await h.click('#btn-apply'); await h.sleep(300);
    }
  }
  const open = (q, w = 1440, theme) => openH(q, w, 900, theme);
  // The result of an `ev` that failed is the text `EVAL-ERR ...`. It is a text, so it is true. A check never passes on it.
  const T = (name, ok, info) => h.T(name, typeof ok === 'string' && ok.startsWith('EVAL-ERR') ? false : ok, typeof ok === 'string' && ok.startsWith('EVAL-ERR') ? ok : info);
  return { open, openH, T };
}

/** The record of the run that the panel shows (`GET /api/runs/{id}`). */
export async function panelRun(h) {
  const id = await h.ev(`document.querySelector('[data-tm]').dataset.tm`);
  return (await fetch(`${h.base}/api/runs/${id}`)).json();
}

/** The plays and the step names of a plan, as the fake API gives them (`GET /api/plan`). */
export async function planOf(h, inventory, playbook) {
  const plan = await (await fetch(`${h.base}/api/plan?inventory=${encodeURIComponent(inventory)}&playbook=${encodeURIComponent(playbook)}`)).json();
  const steps = [];
  const walk = (nodes) => nodes.forEach((n) => (n.kind === 'step' ? steps.push(n.name) : walk(n.children || [])));
  plan.plays.forEach((p) => (p.steps || []).forEach((st) => steps.push(st.name)));
  return { plays: plan.plays.map((p) => p.name), steps };
}

/** The length of the output of a run, in bytes, as the fake API holds it now. */
export async function outLen(h, id) {
  const res = await fetch(`${h.base}/api/runs/${id}/output`);
  return Number(res.headers.get('x-pupitre-output-length'));
}
