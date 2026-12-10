// SPDX-License-Identifier: MIT OR Apache-2.0
// The runs of the fake API: the seed runs, the runs that the page starts, their statuses (4.36), their events (4.27) and
// their output (5.20). A run has no timer. Each read of a run computes its status from the clock, so a run moves
// from `starting` to `running` and to its final status while the page polls.
import crypto from 'node:crypto';
import { ApiError } from './errors.mjs';
import { demoKey, fingerprint, parsePublicKey } from './sshkey.mjs';
import { hostsFileOf, holdsHosts, targetedHosts, refusedOf, problemsOf, runVariableRows, playbookOf, invName } from './domain.mjs';

const sha = s => crypto.createHash('sha256').update(s).digest('hex');
const COUNT0 = () => ({ ok: 0, changed: 0, unreachable: 0, failed: 0, skipped: 0, rescued: 0, ignored: 0 });
const SSH_KEX = ['mlkem768x25519-sha256', 'curve25519-sha256'];

// ---- the command line (4.16) ------------------------------------------------------------------------------------

const shq = s => (/^[A-Za-z0-9_@%+=:,.\/-]+$/.test(s) ? s : "'" + s.replace(/'/g, "'\\''") + "'");
/** A JSON value in the style of Python `json.dumps`: `, ` and `: ` as separators, on one line. */
function pyJson(v) {
  if (Array.isArray(v)) return '[' + v.map(pyJson).join(', ') + ']';
  if (v && typeof v === 'object') return '{' + Object.keys(v).map(k => JSON.stringify(k) + ': ' + pyJson(v[k])).join(', ') + '}';
  return JSON.stringify(v);
}
/** The display form of the command of a run (4.16). `vars` is a list of `{name, value}`. */
export function commandOf({ mode, inventory, hosts, vars, playbook }) {
  const lines = ['ansible-playbook' + (mode === 'check' ? ' --check --diff' : ''), '  -i ' + shq(hostsFileOf(inventory)), '  --limit ' + shq(hosts.join(','))];
  if (vars.length) {
    const rows = vars.map((v, i) => '    ' + (JSON.stringify(v.name) + ': ' + pyJson(v.value)).replace(/'/g, "'\\''") + (i < vars.length - 1 ? ',' : ''));
    lines.push(["  -e '{", ...rows, "  }'"].join('\n'));
  }
  lines.push('  ' + shq(playbook));
  return lines.join(' \\\n');
}

// ---- the timeline of a run --------------------------------------------------------------------------------------

const banner = (kind, name) => { const head = `${kind} [${name}] `; return head + '*'.repeat(Math.max(3, 79 - head.length)); };

/** The events and the output lines of a run, in order. Each item has `event` and `out` (the text that the output gets with it). */
function buildTimeline(st, run) {
  const D = st.D;
  const inv = invName(st, run.inventory); const pb = D.playbooks.find(p => p.path === run.playbook);
  const check = run.mode === 'check';
  const items = [];
  const t0 = Date.parse(run.created_at);
  const tAt = n => new Date(t0 + 1000 + n * 100).toISOString();
  const push = (event, out) => items.push({ event: { v: 1, ...event }, out });
  const plan = D.planOf(pb);
  push({ kind: 'playbook_start', playbook: pb.path, check }, '');
  const planned = run.states || {};
  const counts = {}; for (const h of run.hosts) counts[h] = COUNT0();
  const dead = new Set();
  const fail = run.fail || null;
  let taskNo = 0;
  const walk = (nodes, acc) => nodes.forEach(n => (n.kind === 'step' ? acc.push(n) : walk(n.children, acc)));
  const playsRaw = D.playsOf(pb);
  plan.plays.forEach((pl, pi) => {
    const raw = playsRaw[pi];
    const targets = run.hosts.filter(h => {
      const ph = (raw.keys.hosts || '').replace(/^"(.*)"$/, '$1');
      const m = /^\{\{\s*(\w+)\s*\}\}$/.exec(ph);
      const groups = (m ? String((run.vars.find(v => v.name === m[1]) || D.vars[m[1]] || {}).value || '') : ph).split(/[:,]/).map(x => x.trim());
      const ho = D.hostObj(inv, h);
      return groups.includes('all') || (ho && groups.includes(ho.group));
    });
    if (!targets.length) return;
    push({ kind: 'play_start', play: pl.name }, '\n' + banner('PLAY', pl.name) + '\n');
    const steps = []; walk(pl.children, steps);
    steps.forEach((s, si) => {
      taskNo++;
      const key = sha(`${pi + 1}\n${s.path}\n${s.line}\n${pb.path}`);
      push({ kind: 'task_start', task: s.name, action: s.module.includes('.') ? s.module : `ansible.builtin.${s.module}`, step: key }, '\n' + banner('TASK', s.name) + '\n');
      for (const h of targets) {
        if (dead.has(h)) continue;
        const want = planned[h] || 'ok';
        let status = 'ok';
        if (want === 'unreachable') status = 'unreachable';
        else if (want === 'failed' && (fail ? fail.host === h && fail.step === taskNo : si === steps.length - 1 && pi === plan.plays.length - 1)) status = 'failed';
        else if (want === 'changed' && taskNo === 1) status = 'changed';
        else if (want === 'skipped') status = 'skipped';
        else if (check && /^(command|shell|raw|script)$/.test(s.module) && !s.flags.includes('check_mode:false')) status = 'skipping';
        const ev = status === 'skipping' ? 'skipped' : status;
        const c = counts[h];
        if (ev === 'ok' || ev === 'changed') { c.ok++; if (ev === 'changed') c.changed++; } else c[ev]++;
        if (ev === 'failed' || ev === 'unreachable') dead.add(h);
        const line = ev === 'failed' ? `fatal: [${h}]: FAILED! => {"changed": false, "msg": "${s.name}: not ready after 60 s"}`
          : ev === 'unreachable' ? `fatal: [${h}]: UNREACHABLE! => {"changed": false, "msg": "Failed to connect to the host via ssh", "unreachable": true}`
            : ev === 'skipped' ? `skipping: [${h}]` : `${ev}: [${h}]`;
        push({ kind: 'host_result', host: h, task: s.name, status: ev, step: key }, line + '\n');
      }
    });
  });
  const recap = ['\n' + 'PLAY RECAP ' + '*'.repeat(68)];
  for (const h of run.hosts) { const c = counts[h]; recap.push(`${h.padEnd(24)}: ok=${c.ok}    changed=${c.changed}    unreachable=${c.unreachable}    failed=${c.failed}    skipped=${c.skipped}    rescued=${c.rescued}    ignored=${c.ignored}`); }
  push({ kind: 'stats', hosts: counts }, recap.join('\n') + '\n');
  items.forEach((it, i) => { it.event.seq = i + 1; it.event.t = tAt(i); });
  return { items, counts };
}

// ---- the store of runs ------------------------------------------------------------------------------------------

export function makeRuns(st) {
  const cfg = st.config;
  const runs = st.runs;
  const stepMs = () => cfg.run_step_ms;
  const created = ms => new Date(ms).toISOString();

  function ensureTimeline(run) {
    if (!run.timeline) {
      run.timeline = buildTimeline(st, run);
      if (run.frozen) run.dueCount = Math.max(1, Math.min(run.timeline.items.length - 1, (run.stepSeed || 1) * 3));
    }
    return run.timeline;
  }
  const hostUsesSsh = (inv, h) => { const o = st.D.hostObj(inv, h); return !!o && o.conn === 'ssh'; };

  /** How many items of the timeline are due, from the clock. */
  function due(run) {
    const tl = ensureTimeline(run);
    if (run.frozen) return run.dueCount;
    if (run.final) return tl.items.length;
    const el = st.now() - Date.parse(run.created_at) - stepMs();
    return Math.max(0, Math.min(tl.items.length, Math.floor(el / stepMs()) + 1));
  }

  /** Move a run along its statuses from the clock. */
  function sync(run) {
    if (run.final) return run;
    const el = st.now() - Date.parse(run.created_at);
    if (run.frozen) { run.status = 'running'; run.started_at ??= created(Date.parse(run.created_at) + 1000); return run; }
    if (run.startFail && el >= stepMs()) {
      run.final = true; run.status = 'failed'; run.reason = run.startFail; run.finished_at = created(Date.parse(run.created_at) + stepMs()); run.timeline = { items: [], counts: Object.fromEntries(run.hosts.map(h => [h, COUNT0()])) };
      return run;
    }
    if (el >= stepMs() && run.status === 'starting') { run.status = 'running'; run.started_at = created(Date.parse(run.created_at) + stepMs()); run.node = 'node-1'; }
    const tl = ensureTimeline(run);
    if (run.status === 'running' && due(run) >= tl.items.length && el >= (tl.items.length + 1) * stepMs()) finish(run);
    return run;
  }
  function finish(run) {
    const tl = ensureTimeline(run);
    const c = tl.counts;
    const bad = run.hosts.some(h => c[h].failed > 0 || c[h].unreachable > 0);
    run.final = true; run.status = bad ? 'failed' : 'passed';
    if (bad) run.reason = 'exit_code';
    run.exit_code = bad ? (run.hosts.some(h => c[h].unreachable > 0 && !run.hosts.some(x => c[x].failed > 0)) ? 4 : 2) : 0;
    run.finished_at = created(Date.parse(run.created_at) + (tl.items.length + 1) * stepMs());
    run.stats = c;
  }

  function hostState(run, h) {
    sync(run);
    if (run.frozen && !run.final && run.states && run.states[h]) return run.states[h];
    const tl = ensureTimeline(run); const n = due(run);
    const seen = tl.items.slice(0, n).filter(i => i.event.kind === 'host_result' && i.event.host === h).map(i => i.event.status);
    if (run.final && run.status !== 'canceled') {
      const c = tl.counts[h];
      return c.failed > 0 ? 'failed' : c.unreachable > 0 ? 'unreachable' : c.changed > 0 ? 'changed' : c.ok > 0 ? 'ok' : 'skipped';
    }
    if (run.status === 'canceled') return seen.length ? seen[seen.length - 1] : 'pending';
    return seen.length ? 'running' : 'pending';
  }

  /** The run record of 4.35 with the counts of 5.19. */
  function record(run) {
    sync(run);
    const D = st.D; const inv = invName(st, run.inventory);
    const pb = D.playbooks.find(p => p.path === run.playbook);
    const ssh = run.hosts.filter(h => hostUsesSsh(inv, h));
    const users = {}; for (const h of ssh) users[h] = userOf(inv, h);
    const rec = {
      id: run.id, mode: run.mode, volume: cfg.volume.id, inventory: run.inventory, playbook: run.playbook, inventory_path: hostsFileOf(inv), hosts: run.hosts, users,
      vars: run.vars, command: commandOf({ mode: run.mode, inventory: run.inventory, hosts: run.hosts, vars: run.vars, playbook: run.playbook }),
      options: effectiveOptions(), vault: !!pb.vault, created_at: run.created_at,
      versions: { ansible: '2.19.4', pupitre: cfg.version, callback: sha('callback'), sandbox: 'landlock' }, status: run.status,
    };
    if (ssh.length) { rec.key = run.key; rec.channel_hash = run.channel_hash; }
    if (run.reason) rec.reason = run.reason;
    if (run.final || run.status === 'running') rec.run_hash = 'sha256:' + sha(run.id);
    if (run.exit_code !== undefined) rec.exit_code = run.exit_code;
    if (run.final && run.status !== 'canceled' && !run.startFail) {
      rec.stats = ensureTimeline(run).counts;
      if (ssh.length) { rec.kex = {}; ssh.forEach((h, i) => { if (!rec.stats[h].unreachable) rec.kex[h] = SSH_KEX[i % 2]; }); if (!Object.keys(rec.kex).length) delete rec.kex; }
    }
    if (run.started_at) rec.started_at = run.started_at;
    if (run.finished_at) rec.finished_at = run.finished_at;
    if (run.started_at) rec.node = run.node || 'node-1';
    rec.mac = sha('mac1:' + run.id) + sha('mac2:' + run.id);
    const tl = ensureTimeline(run); const n = due(run);
    const tally = {}; for (const h of run.hosts) tally[h] = COUNT0();
    for (const it of tl.items.slice(0, n)) if (it.event.kind === 'host_result') { const c = tally[it.event.host]; const s = it.event.status; if (s === 'ok' || s === 'changed') { c.ok++; if (s === 'changed') c.changed++; } else c[s]++; }
    rec.counts = run.hosts.map(h => ({ host: h, state: hostState(run, h), counts: tally[h] }));
    if (run.live_key && !run.final) rec.relay = { state: 'attached' };
    return rec;
  }
  function userOf(inv, h) { const m = /^ansible_user:\s*(\S+)/m.exec(st.D.files[`inventories/${inv.toLowerCase()}/group_vars/all.yml`] || ''); return m ? m[1] : 'deploy'; }
  function effectiveOptions() {
    const out = [];
    const f = st.D.cfgGet('forks');
    out.push({ section: 'defaults', key: 'forks', value: String(f), source: st.D.locate('ansible.cfg', 'forks') ? 'file' : 'pupitre' });
    out.push({ section: 'defaults', key: 'host_key_checking', value: 'True', source: 'pupitre' });
    return out;
  }

  function summary(run) {
    sync(run);
    const it = { id: run.id, mode: run.mode, inventory: run.inventory, playbook: run.playbook, status: run.status, created_at: run.created_at, hosts: run.hosts.map(h => ({ host: h, state: hostState(run, h) })) };
    if (run.reason) it.reason = run.reason;
    if (run.started_at) it.started_at = run.started_at;
    if (run.finished_at) it.finished_at = run.finished_at;
    return it;
  }

  function events(run, after, limit) {
    sync(run);
    const tl = ensureTimeline(run); const n = due(run);
    const all = tl.items.slice(0, n).map(i => i.event).filter(e => e.seq > after);
    const items = all.slice(0, limit);
    const last = items.length ? items[items.length - 1].seq : after;
    return { items, last_seq: last, complete: !!run.final && items.length < limit, truncated: false };
  }
  function output(run, offset, limit) {
    sync(run);
    const tl = ensureTimeline(run); const n = due(run);
    const buf = Buffer.from(tl.items.slice(0, n).map(i => i.out).join(''), 'utf8');
    return { bytes: buf.subarray(Math.min(offset, buf.length), Math.min(offset + limit, buf.length)), length: buf.length, complete: !!run.final };
  }

  function cancel(run) {
    sync(run);
    if (run.final) throw new ApiError(409, 'run_finished');
    ensureTimeline(run); run.dueCount = due(run);
    run.frozen = true; run.final = true; run.status = 'canceled'; run.live = false;
    run.finished_at = st.iso(); run.exit_code = undefined;
    return run;
  }

  /** The hosts that a run holds (4.5): an Apply always, a Check when a step turns the check mode off. */
  const holds = run => run.mode === 'apply' || holdsHosts(st, st.D.playbooks.find(p => p.path === run.playbook));
  const live = () => [...runs.values()].filter(r => { sync(r); return !r.final; });

  function start(body) {
    const D = st.D;
    const inv = invName(st, body.inventory); const pb = playbookOf(st, body.playbook);
    const invl = inv.toLowerCase();
    const bad = []; const err = (path, message) => bad.push({ path, message });
    // 3.22: without `runner.allow_apply`, an Apply and a Check that holds hosts (4.5) give `403 apply_disabled`.
    if (!cfg.runner.allow_apply && (body.mode === 'apply' || holdsHosts(st, pb))) throw new ApiError(403, 'apply_disabled');
    // 1. shape and sizes
    const vars = body.vars;
    if (vars.length > cfg.limits.max_run_vars) throw new ApiError(422, 'limit_exceeded', { limit: 'limits.max_run_vars' });
    let total = 0;
    for (const v of vars) { const n = Buffer.byteLength(JSON.stringify(v.value)); total += n; if (n > cfg.limits.max_run_value_bytes) throw new ApiError(422, 'limit_exceeded', { limit: 'limits.max_run_value_bytes' }); }
    if (total > cfg.limits.max_run_vars_bytes) throw new ApiError(422, 'limit_exceeded', { limit: 'limits.max_run_vars_bytes' });
    // 2. names and types, 3. template markers
    const rows = new Map(runVariableRows(st, pb, null).map(r => [r.name, r]));
    const seen = new Set();
    for (const v of vars) {
      const r = rows.get(v.name);
      if (!r || r.read_only || /^pupitre_/.test(v.name)) { err(`vars.${v.name}`, 'the name is not a Run variable of the pair'); continue; }
      if (seen.has(v.name)) err(`vars.${v.name}`, 'the name comes two times');
      seen.add(v.name);
      const ok = r.type === 'text' ? typeof v.value === 'string' : r.type === 'integer' ? Number.isInteger(v.value) : r.type === 'boolean' ? typeof v.value === 'boolean' : Array.isArray(v.value);
      if (!ok) err(`vars.${v.name}`, `the value must have the type ${r.type}`);
      else if (v.value === '' || (Array.isArray(v.value) && !v.value.length)) err(`vars.${v.name}`, 'a value is never empty');
      else if ((typeof v.value === 'string' && /\{\{|\{%|\{#/.test(v.value)) || (Array.isArray(v.value) && v.value.some(x => typeof x === 'string' && /\{\{|\{%|\{#/.test(x)))) err(`vars.${v.name}`, 'a value has no template marker');
    }
    if (bad.length) throw new ApiError(422, 'invalid_run_request', { errors: bad });
    // 4. hosts
    const typed = Object.fromEntries(vars.map(v => [v.name, v.value]));
    const tg = new Set(targetedHosts(st, inv, pb, typed).map(h => h.id));
    if (!body.hosts.length) err('hosts', 'the request needs 1 host or more');
    if (new Set(body.hosts).size !== body.hosts.length) err('hosts', 'a host comes two times');
    for (const h of body.hosts) if (!tg.has(h)) err('hosts', `${h} is not a targeted host of the pair`);
    if (bad.length) throw new ApiError(422, 'invalid_run_request', { errors: bad });
    if (body.hosts.length > cfg.runner.max_hosts) throw new ApiError(403, 'ceiling_exceeded', { ceiling: 'max_hosts', limit: cfg.runner.max_hosts });
    // 5. refused files
    const used = D.closure(pb, inv, body.hosts).map(f => f.path);
    const refused = used.filter(p => refusedOf(st, p));
    if (refused.length) throw new ApiError(422, 'file_refused', { files: refused.map(p => ({ path: p, rules: [...new Set(problemsOf(st, p).map(x => x.rule))].sort() })) });
    // 6. SSH users, 8. run key
    const ssh = body.hosts.filter(h => hostUsesSsh(inv, h));
    const users = ssh.map(h => ({ host: h, user: userOf(inv, h) }));
    let key;
    if (ssh.length) {
      if (!body.key || !body.channel_hash) err('key', 'a key and a channel hash are necessary when a host uses SSH');
      else {
        const pk = parsePublicKey(body.key.public_key);
        if (!pk) err('key.public_key', 'the public key is not valid');
        else if (!cfg.keys.types.includes(pk.type) || pk.type !== body.key.type) err('key.type', `the type must be one of ${cfg.keys.types.join(', ')}`);
        else if (pk.type === 'rsa' && pk.bits < cfg.keys.rsa_min_bits) err('key.public_key', `an RSA key has ${cfg.keys.rsa_min_bits} bits or more`);
        else key = { type: pk.type, public_key: body.key.public_key, fingerprint: fingerprint(pk.blob), place: body.key.place };
        if (!/^[0-9a-f]{64}$/.test(body.channel_hash)) err('channel_hash', 'the channel hash has 64 lower-case hexadecimal characters');
      }
    } else if (body.key || body.channel_hash) err('key', 'a run with no SSH host has no key and no channel hash');
    if (bad.length) throw new ApiError(422, 'invalid_run_request', { errors: bad });
    // 9. seal key, 10. vault password
    if (body.sealed && st.hooks.sealKeyId && body.sealed.key_id !== st.hooks.sealKeyId) throw new ApiError(409, 'seal_key_changed');
    if (!!pb.vault !== !!body.sealed) throw new ApiError(422, 'invalid_run_request', { errors: [{ path: 'sealed', message: pb.vault ? 'the pair needs a vault password' : 'the pair needs no vault password' }] });
    // 11. holds and cap
    const probe = { mode: body.mode, playbook: pb.path };
    const liveRuns = live();
    if (holds(probe)) {
      const busy = [];
      for (const r of liveRuns) if (r.inventory === invl && holds(r)) for (const h of body.hosts) if (r.hosts.includes(h)) busy.push({ host: h, run: r.id });
      if (busy.length) throw new ApiError(409, 'host_busy', { hosts: busy });
    }
    if (liveRuns.length >= cfg.server.max_runs) throw new ApiError(409, 'runner_busy', { limit: cfg.server.max_runs });
    const id = newId(st);
    const outcome = st.hooks.outcome ? st.hooks.outcome({ hosts: body.hosts, mode: body.mode, playbook: pb.path }) : {};
    const states = {}; body.hosts.forEach((h, i) => { states[h] = (outcome.states && outcome.states[h]) || (i === 0 ? 'changed' : 'ok'); });
    const run = {
      id, mode: body.mode, inventory: invl, playbook: pb.path, hosts: body.hosts, states, fail: outcome.fail || null, vars: vars.map(v => ({ name: v.name, value: v.value })),
      created_at: st.iso(), status: 'starting', key, channel_hash: body.channel_hash, live_key: !!key, startFail: outcome.startFail || null,
    };
    runs.set(id, run);
    return { run, users };
  }

  return { sync, hostState, record, summary, events, output, cancel, start, live, ensureTimeline, commandOf };
}

/** A run id in the form of a UUID. The counter is per state, so each fake starts with the same ids. */
function newId(st) { st.idCounter = (st.idCounter || 0x2000) + 1; return `0193a1f2-7c4e-7d10-8a3b-5c2e9f0d${st.idCounter.toString(16).padStart(4, '0')}`; }

/** Turn the runs of the seed into runs of the store. */
export function loadSeedRuns(st) {
  for (const r of st.seed.runs) {
    const run = {
      id: r.id, mode: r.mode, inventory: r.inventory, playbook: r.playbook, hosts: [...r.hosts], states: { ...r.states }, fail: r.fail || null,
      vars: [], created_at: r.created_at, status: r.status, started_at: r.started_at, finished_at: r.finished_at, reason: r.reason, node: 'node-1',
    };
    const pb = st.D.playbooks.find(p => p.path === r.playbook);
    run.vars = runVariableRows(st, pb, null).filter(x => x.kind !== 'prompt' || x.value != null).filter(x => x.value != null && x.value !== '' && !(Array.isArray(x.value) && !x.value.length)).filter(x => !(st.D.vars[x.name] || {}).secret).map(x => ({ name: x.name, value: x.value }));
    const ssh = run.hosts.filter(h => (st.D.hostObj(r.inventory.charAt(0).toUpperCase() + r.inventory.slice(1), h) || {}).conn === 'ssh');
    if (ssh.length) { const k = demoKey(11); run.key = { type: 'ed25519', public_key: k.text, fingerprint: k.fingerprint, place: 'page' }; run.channel_hash = sha('channel:' + r.id); }
    if (r.live) { run.live = true; run.frozen = true; run.stepSeed = r.step || 2; run.live_key = true; run.status = 'running'; }
    else { run.final = true; run.exit_code = r.status === 'passed' ? 0 : r.status === 'failed' ? 2 : undefined; }
    st.runs.set(r.id, run);
  }
}
