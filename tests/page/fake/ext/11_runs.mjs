// SPDX-License-Identifier: MIT OR Apache-2.0
// Extension of the fake API for the checks of the Run tab. It adds test-only routes under `/api/run-test/`. The page never calls them.
//
//   POST /api/run-test/run      Make a run of the pair at once, in a known shape (`kind`), as if another page had started it.
//   POST /api/run-test/speed    Set the step of the simulated runs, in milliseconds (the fake keeps it until the next call).
//   POST /api/run-test/outcome  Set the host states and the failing step of the next runs that the page starts.
//
// A run of the kind `running` stays frozen in the middle of its work. A run of another kind moves on with the clock and ends. The
// page that shows it as a live run keeps it in the panel after its end (12.6).
import * as dom from '../domain.mjs';
import { demoKey } from '../sshkey.mjs';
import crypto from 'node:crypto';

const sha = s => crypto.createHash('sha256').update(s).digest('hex');

/** The state of each host of a run, by the kind of the run: the distribution of the host states of the first design. */
function statesOf(kind, hosts) {
  const states = {};
  hosts.forEach((h, i) => {
    if (kind === 'running') states[h] = i === 0 ? 'changed' : i === 1 ? 'running' : 'pending';
    else if (kind === 'failed') states[h] = i === 0 && hosts.length > 1 ? 'changed' : i === 0 || i === 1 ? 'failed' : i === 2 ? 'unreachable' : 'skipped';
    else states[h] = i === 0 && kind !== 'check' ? 'changed' : (i === hosts.length - 1 && hosts.length >= 4 ? 'skipped' : 'ok');
  });
  if (hosts.length === 1 && kind === 'running') states[hosts[0]] = 'running';
  return states;
}

export default function (fake) {
  let counter = 0xc000;
  fake.route('POST', '/api/run-test/run', (ctx) => {
    const { body, state: st } = ctx;
    const inv = dom.invName(st, body.inventory);
    const pb = dom.playbookOf(st, body.playbook);
    const kind = body.kind;
    const hosts = body.hosts || dom.targetedHosts(st, inv, pb, dom.fileValues(st, pb)).slice(0, 3).map(h => h.id);
    const states = statesOf(kind, hosts);
    const id = `0193a1f2-7c4e-7d10-8a3b-5c2e9f0d${(++counter).toString(16).padStart(4, '0')}`;
    const run = {
      id, mode: kind === 'check' ? 'check' : 'apply', inventory: inv.toLowerCase(), playbook: pb.path, hosts, states, fail: null,
      vars: dom.runVariableRows(st, pb, null).filter(x => x.value != null && x.value !== '' && !(Array.isArray(x.value) && !x.value.length)).map(x => ({ name: x.name, value: x.value })),
      created_at: st.iso(), status: 'starting', live_key: true,
    };
    if (kind === 'failed') {
      const failHost = hosts.length > 1 ? hosts[1] : hosts[0];
      const steps = st.D.planOf(pb).steps.length;
      run.fail = { host: failHost, step: Math.max(1, Math.min(steps - 2, 4)) };
    }
    if (hosts.some(h => (st.D.hostObj(inv, h) || {}).conn === 'ssh')) {
      const k = demoKey(11);
      run.key = { type: 'ed25519', public_key: k.text, fingerprint: k.fingerprint, place: 'page' };
      run.channel_hash = sha('channel:' + id);
    } else run.live_key = false;
    if (kind === 'running') { run.live = true; run.frozen = true; run.stepSeed = body.step || 2; run.status = 'running'; run.started_at = st.iso(); run.node = 'node-1'; }
    st.runs.set(id, run);
    return { body: { id, hosts, states } };
  });

  fake.route('POST', '/api/run-test/speed', (ctx) => {
    ctx.config.run_step_ms = ctx.body.ms;
    return { body: { ok: true, ms: ctx.config.run_step_ms } };
  });

  fake.route('POST', '/api/run-test/outcome', (ctx) => {
    const o = ctx.body;
    fake.hooks.outcome = o.clear ? null : () => ({ states: o.states, fail: o.fail || null, startFail: o.startFail || null });
    return { body: { ok: true } };
  });
}
