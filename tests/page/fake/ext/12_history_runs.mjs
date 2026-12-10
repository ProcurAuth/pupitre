// SPDX-License-Identifier: MIT OR Apache-2.0
// Extension of the fake API for the History tab. The built-in record of a run takes its variables and options from the volume of
// today. A real record keeps the values that the run had. The last Apply of update-job on production ran with other values than
// the values of today, and with a variable that the playbook no longer has. This extension gives that record those values.
import { commandOf } from '../runs.mjs';
import { ApiError } from '../errors.mjs';

const RUN = '0193a1f2-7c4e-7d10-8a3b-5c2e9f0d1000';
const VARS = [
  { name: 'job_image', value: 'registry.example.test/job' },
  { name: 'job_build', value: true },
  { name: 'restart', value: true },
  { name: 'job_rustflags', value: '-C target-cpu=native' },
  { name: 'job_settle_seconds', value: 60 },
  { name: 'job_log_level', value: 'debug' },
  { name: 'job_features', value: ['metrics'] },
  { name: 'job_legacy_flag', value: true },
];
const OPTIONS = [
  { section: 'defaults', key: 'forks', value: '10', source: 'file' },
  { section: 'defaults', key: 'host_key_checking', value: 'True', source: 'pupitre' },
];

export default function (fake) {
  addFixtureRoute(fake);
  fake.route('GET', '/api/runs/{r}', (ctx) => {
    const run = ctx.state.runs.get(ctx.params.r);
    if (!run) throw new ApiError(404, 'not_found');
    const rec = ctx.state.runs_.record(run);
    if (run.id === RUN) {
      rec.vars = VARS.map((v) => ({ ...v }));
      rec.options = OPTIONS.map((o) => ({ ...o }));
      rec.command = commandOf({ mode: run.mode, inventory: run.inventory, hosts: run.hosts, vars: rec.vars, playbook: run.playbook });
    }
    return { body: rec };
  }, { runner: true });
}

// A fixture route for the checks of the timeline: it adds finished runs to the store, as if they were in the seed. The body is
// {mode, inventory, playbook, hosts, statuses}: one run for each item of `statuses`, from the newest to the oldest, 7 minutes apart. An item is a status, or `status:reason`.
export function addFixtureRoute(fake) {
  fake.route('POST', '/api/f4-fixture/runs', (ctx) => {
    const { state, body } = ctx;
    const t0 = Date.parse('2026-12-06T09:55:00.000Z');
    const made = [];
    body.statuses.forEach((item, i) => {
      const [status, reason] = item.split(':');
      const id = `0193a1f2-7c4e-7d10-8a3b-5c2e9f0d${(0x3000 + i).toString(16).padStart(4, '0')}`;
      const at = (ms) => new Date(ms).toISOString();
      const created = t0 - i * 7 * 60_000;
      const states = Object.fromEntries(body.hosts.map((h) => [h, status === 'failed' ? 'failed' : 'ok']));
      state.runs.set(id, {
        id, mode: body.mode, inventory: body.inventory, playbook: body.playbook, hosts: [...body.hosts], states, fail: null, vars: [],
        created_at: at(created), started_at: at(created + 1000), finished_at: at(created + 60_000), status, reason,
        node: 'node-1', final: true, exit_code: status === 'passed' ? 0 : 2,
      });
      made.push(id);
    });
    return { body: { made } };
  }, { runner: true });
}
