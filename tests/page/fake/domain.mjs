// SPDX-License-Identifier: MIT OR Apache-2.0
// The views of the fake API: the tree (5.9), the pair (5.10), the plan (5.11), the host variables (5.12), the options (5.13),
// the files (5.14 to 5.17) and the rules (5.18). Each view reads the model (model.cjs), that is the seed and the text of the files.
import crypto from 'node:crypto';
import { ApiError } from './errors.mjs';
import * as yp from './yamlpath.mjs';

const TYPE = { text: 'text', num: 'integer', bool: 'boolean', list: 'list' };
const sha = s => crypto.createHash('sha256').update(s).digest('hex');
const byteOrder = (a, b) => Buffer.compare(Buffer.from(a), Buffer.from(b));

/** The etag of a text (2.8): the SHA-256 in 64 lower-case hexadecimal characters. */
export const etagOf = text => sha(text);

// ---- names and paths --------------------------------------------------------------------------------------------

/** The display name of an inventory (`Production`) from its name in the API (`production`). */
export function invName(st, name) {
  const d = st.D.inventories.find(i => i.toLowerCase() === name);
  if (!d) throw new ApiError(404, 'not_found');
  return d;
}
/** Check a path of the volume (2.1). A path that breaks the rule gives `400 bad_request`. */
export function checkPath(p) {
  if (typeof p !== 'string' || !p || p.length > 1024 || p.startsWith('/') || p.includes('\\') || /[\u0000-\u001f]/.test(p)) throw new ApiError(400, 'bad_request');
  for (const seg of p.split('/')) if (seg === '' || seg === '.' || seg === '..') throw new ApiError(400, 'bad_request');
  return p;
}
/** A path in an excluded folder, or with a name that starts with `.`, is never listed (2.2). */
export const isExcluded = p => p.split('/').some(s => s.startsWith('.'));
export function playbookOf(st, path) {
  checkPath(path);
  const p = st.D.playbooks.find(x => x.path === path);
  if (!p) throw new ApiError(404, 'not_found');
  return p;
}
export const hostsFileOf = inv => `inventories/${inv.toLowerCase()}/hosts.yml`;

export function classOf(st, path) {
  const text = st.D.files[path];
  if (text !== undefined && text.startsWith('$ANSIBLE_VAULT;')) return 'vault';
  if (path === 'ansible.cfg') return 'ansible_cfg';
  if (/^inventories\/[^/]+\/hosts(\.ya?ml|\.ini)?$/.test(path)) return 'inventory';
  if (/^inventories\/[^/]+\/group_vars\//.test(path)) return 'group_vars';
  if (/^inventories\/[^/]+\/host_vars\//.test(path)) return 'host_vars';
  if (/^playbooks\/.*\.ya?ml$/.test(path)) return 'playbook';
  if (/^templates\//.test(path) || /^roles\/[^/]+\/templates\//.test(path)) return 'template';
  if (/^roles\//.test(path)) return 'role';
  return 'other';
}

// ---- problems and refused files ---------------------------------------------------------------------------------

/**
 * The problems of a file (9.12). A file that still has its text of the seed has the problems of the seed.
 * Another text gets the few checks that the fake can make: `delegate_to`, `local_action` and `connection` on a task.
 */
export function problemsOf(st, path) {
  const text = st.D.files[path];
  if (text === undefined) return [];
  if (text === st.seed.files[path]) return (st.D.problems[path] || []).map(p => ({ ...p }));
  // A text that the YAML reader of 2.5 refuses is a refused file, not an invalid write (2.12, 9.12): the rule F5.
  const out = yamlFailures(path, text).map(f => ({ file: path, line: f.line, rule: 'F5', title: f.message, change: 'Fix the text, or fix the YAML.' }));
  text.split('\n').forEach((l, i) => {
    const m = /^\s+(delegate_to|local_action|connection):/.exec(l);
    if (m) out.push({ file: path, line: i + 1, rule: m[1] === 'local_action' ? 'A2' : 'A3', title: `${m[1]} is refused`, change: `Remove ${m[1]}.` });
  });
  return out;
}
export const refusedOf = (st, path) => problemsOf(st, path).length > 0;
const rulesOf = (st, path) => [...new Set(problemsOf(st, path).map(p => p.rule))].sort();

// ---- the tree ---------------------------------------------------------------------------------------------------

export function tree(st) {
  const D = st.D, cfg = st.config;
  const files = Object.keys(D.files).filter(p => !isExcluded(p));
  const refused = files.filter(p => refusedOf(st, p)).sort(byteOrder);
  const volume = {
    id: cfg.volume.id, profile: cfg.profile, path: cfg.volume.path, rescan_interval_s: cfg.volume.rescan_interval_s,
    history_keep: cfg.volume.history_keep, inventories_dir: cfg.volume.inventories_dir, playbooks_dir: cfg.volume.playbooks_dir, revision: st.revision,
    counts: { playbooks: D.playbooks.length, inventories: D.inventories.length, roles: Object.keys(D.roles).length, files: files.length, refused: refused.length },
    refused_files: refused.map(p => ({ path: p, rules: rulesOf(st, p) })),
  };
  if (cfg.profile !== 'volume') { delete volume.path; delete volume.rescan_interval_s; }
  // 5.9: a read-only store keeps no version, so the tree has no `history_keep`.
  if (st.variant.read_only) delete volume.history_keep;
  return {
    volume,
    inventories: D.inventories.map(i => i.toLowerCase()).sort(byteOrder).map(n => ({ name: n, hosts_file: hostsFileOf(n) })),
    playbooks: D.playbooks.map(p => ({ path: p.path })).sort((a, b) => byteOrder(a.path, b.path)),
  };
}

// ---- the plays, the targeted hosts, the variables ---------------------------------------------------------------

/** The pattern of a `hosts:` of a play as text, and the groups that it names (a template is read from the typed values). */
function playHosts(st, play, typed) {
  const raw = (play.keys.hosts || '').replace(/^"(.*)"$/, '$1');
  const m = /^\{\{\s*(\w+)\s*\}\}$/.exec(raw);
  if (!m) return { expr: raw, groups: raw.split(/[:,]/).map(x => x.trim()).filter(Boolean), unreadable: false, feeds: null };
  // The values come from the pair request (10.10), never from the file: while the request has no value, the pattern is unreadable.
  const v = typed && typed[m[1]] !== undefined ? typed[m[1]] : null;
  const text = v == null ? '' : String(v);
  return { expr: raw, groups: text.split(/[:,]/).map(x => x.trim()).filter(Boolean), unreadable: !text, feeds: m[1] };
}
const matches = (groups, h) => groups.includes('all') || groups.includes(h.group);

/** The values that the files give to the Run variables of a pair, as the page sends them in `vars` (10.10): the non-empty ones. */
export function fileValues(st, pb) {
  const out = {};
  for (const r of runVariableRows(st, pb, null)) if (r.value != null && r.value !== '' && !(Array.isArray(r.value) && !r.value.length)) out[r.name] = r.value;
  return out;
}

function typedOf(vars) { const o = {}; for (const v of vars || []) o[v.name] = v.value; return o; }

/** The targeted hosts of a pair: the hosts of the inventory that a `hosts:` of a play matches, in the order of the inventory. */
export function targetedHosts(st, inv, pb, typed) {
  const plays = st.D.playsOf(pb).map(pl => playHosts(st, pl, typed));
  return st.D.hostsOf[inv].filter(h => plays.some(x => matches(x.groups, h)));
}

const STATE_OF = { running: 'running', pending: 'pending', ok: 'ok', changed: 'changed', failed: 'failed', unreachable: 'unreachable', skipped: 'skipped' };

/** The user of the connection of a host: `ansible_user` of the file group_vars/all, with its place. */
function sshUser(st, inv, h) {
  if (h.conn === 'local') return { user: null, source: null };
  const file = `inventories/${inv.toLowerCase()}/group_vars/all.yml`;
  const m = /^ansible_user:\s*(\S+)/m.exec(st.D.files[file] || '');
  return m ? { user: m[1], source: { file, line: st.D.locate(file, 'ansible_user') } } : { user: null, source: null };
}

function playOutline(st, inv, pb, selected, typed) {
  const D = st.D;
  const forks = D.cfgGet('forks');
  const line = D.locate('ansible.cfg', 'forks');
  return D.playsOf(pb).map(pl => {
    const ph = playHosts(st, pl, typed);
    const hs = D.hostsOf[inv].filter(h => matches(ph.groups, h) && selected.includes(h.id)).map(h => h.id);
    const serial = pl.keys.serial;
    let size = hs.length || 1;
    if (serial !== undefined && serial !== '') size = /%$/.test(serial) ? Math.max(1, Math.ceil(hs.length * parseInt(serial, 10) / 100)) : Math.max(1, parseInt(serial, 10) || hs.length || 1);
    const batches = []; for (let i = 0; i < hs.length; i += size) batches.push(hs.slice(i, i + size));
    const keys = {};
    for (const k of ['serial', 'max_fail_percentage', 'strategy', 'order']) if (pl.keys[k] !== undefined && pl.keys[k] !== '') keys[k] = String(pl.keys[k]);
    return { name: pl.name, file: pl.file, line: pl.line, keys, hosts_expr: ph.expr, batches, forks: parseInt(forks, 10) || 5, forks_source: line ? { source: 'file', file: 'ansible.cfg', line } : { source: 'pupitre', file: null, line: null } };
  });
}

/** The newest run of a pair, or of an inventory. */
function newestRun(st, pred) {
  return [...st.runs.values()].filter(pred).sort((a, b) => (b.created_at < a.created_at ? -1 : b.created_at > a.created_at ? 1 : b.id < a.id ? -1 : 1))[0] || null;
}

/**
 * The key path of the value of a Run variable in its playbook (5.10, 10.14): `[0, "vars", name]` for a `play` or a `spec` variable,
 * `[0, "vars_prompt", i, "default"]` for a `prompt` variable. A read-only row has none (the fake has no such row). The page sends this path and makes no path.
 */
function runVarPath(st, pb, name, kind) {
  if (kind !== 'prompt') return [0, 'vars', name];
  const at = yp.locate(st.D.files[pb.path] || '', [0, 'vars_prompt']);
  const items = at.state === 'found' && at.node.kind === 'seq' ? at.node.items : [];
  const index = items.findIndex(it => it.kind === 'map' && it.entries.some(e => e.key === 'name' && e.value.kind === 'scalar' && yp.scalarValue(e.value.inline) === name));
  return [0, 'vars_prompt', index < 0 ? 0 : index, 'default'];
}

export function runVariableRows(st, pb, typed) {
  const D = st.D;
  return pb.vars.map(n => {
    const v = D.vars[n];
    const kind = v.at === 'prompt' ? 'prompt' : v.at === 'play' ? 'play' : 'spec';
    const role = kind === 'spec' ? v.at.slice(5) : null;
    // The server gives the playbook as `file` for each kind, and no line for a `spec` variable (5.10).
    const file = pb.path;
    const line = kind === 'spec' ? null : D.locate(file, n) || null;
    const value = typed && typed[n] !== undefined ? typed[n] : v.value;
    const empty = value == null || value === '' || (Array.isArray(value) && !value.length);
    return {
      name: n, type: TYPE[v.t] || 'text', value: kind === 'spec' ? (empty ? null : value) : kind === 'prompt' ? (value === undefined ? null : value) : value, default: v.def === '' ? null : (v.def ?? null),
      required: !!v.req, read_only: false, hidden: false, kind, role, description: v.d || null, file, line, path: runVarPath(st, pb, n, kind), host_mark: null,
    };
  });
}

/**
 * The mark of a Run variable that a host layer also defines (5.10 `host_mark`, 10.13): the first selected host, in inventory order,
 * whose file `host_vars/<host>.yml` has a key of this name. It gives {host, file, line} or null.
 */
function hostMark(st, inv, name, hosts) {
  for (const host of hosts) {
    const file = `inventories/${inv.toLowerCase()}/host_vars/${host}.yml`;
    const lines = (st.D.files[file] || '').split('\n');
    const at = lines.findIndex(l => l.startsWith(`${name}:`));
    if (at >= 0) return { host, file, line: at + 1 };
  }
  return null;
}

export function pair(st, body) {
  const D = st.D, cfg = st.config;
  const inv = invName(st, body.inventory); const pb = playbookOf(st, body.playbook);
  for (const h of body.hosts || []) if (!D.hostObj(inv, h)) throw new ApiError(400, 'bad_request');
  const typed = typedOf(body.vars);
  for (const v of body.vars || []) if (v.name !== pb.hostsVar) throw new ApiError(400, 'bad_request');
  if ((body.vars || []).length > cfg.limits.max_run_vars) throw new ApiError(422, 'limit_exceeded', { limit: 'limits.max_run_vars' });
  const tg = targetedHosts(st, inv, pb, typed);
  if (tg.length > cfg.limits.max_hosts_per_inventory) throw new ApiError(422, 'limit_exceeded', { limit: 'limits.max_hosts_per_inventory' });
  const selected = body.hosts ? body.hosts : tg.map(h => h.id);
  const live = st.runs_.live();
  const targeted = tg.map(h => {
    const u = sshUser(st, inv, h);
    const last = newestRun(st, r => r.inventory === inv.toLowerCase() && r.states && r.states[h.id] !== undefined);
    const holder = live.find(r => r.inventory === inv.toLowerCase() && r.hosts.includes(h.id));
    return {
      host: h.id, groups: [h.group], connection: h.conn, user: u.user, user_source: u.source,
      state: last ? STATE_OF[st.runs_.hostState(last, h.id)] || null : null, held_by: holder ? holder.id : null,
      last_failed: !!last && ['failed', 'unreachable'].includes(st.runs_.hostState(last, h.id)),
    };
  });
  const sel = D.closure(pb, inv, selected.filter(h => tg.some(t => t.id === h)));
  const used = sel.map(f => ({ path: f.path, dynamic: !!f.dynamic, refused: refusedOf(st, f.path) })).sort((a, b) => byteOrder(a.path, b.path));
  const newest = newestRun(st, r => r.inventory === inv.toLowerCase() && r.playbook === pb.path);
  const hp = D.playsOf(pb).map(pl => playHosts(st, pl, typed));
  const problems = used.reduce((n, f) => n + problemsOf(st, f.path).length, 0);
  return {
    state: newest ? newest.status : 'idle', targeted,
    hosts_vars: [...new Set(hp.map(x => x.feeds).filter(Boolean))], hosts_unreadable: hp.some(x => x.unreadable),
    vault_needed: !!pb.vault, holds_hosts: holdsHosts(st, pb),
    variables: runVariableRows(st, pb, typed).map(r => ({ ...r, host_mark: hostMark(st, inv, r.name, tg.map(h => h.id).filter(h => selected.includes(h))) })), plays: playOutline(st, inv, pb, selected, typed), used_files: used,
    refused_files: used.filter(f => f.refused).map(f => ({ path: f.path, rules: rulesOf(st, f.path) })), problems_count: problems,
  };
}

/** A Check holds its hosts when a step turns the check mode off or writes a template (4.5). */
export function holdsHosts(st, pb) {
  // The config member `holds_hosts` is a test variant: a boolean forces the answer, `null` computes it from the plan.
  if (typeof st.config.holds_hosts === 'boolean') return st.config.holds_hosts;
  return st.D.planOf(pb).steps.some(s => s.flags.includes('check_mode:false') || s.module === 'template');
}

// ---- the plan ---------------------------------------------------------------------------------------------------

const stepKey = (pbPath, n, step) => sha(`${n}\n${step.path}\n${step.line}\n${pbPath}`);

/**
 * The pairs whose plan fails, by `inventory/playbook` (10.20). A reason other than `limit` gives `422 plan_failed` with `reason`.
 * The reason `limit` gives `422 limit_exceeded` with the key of the limit.
 */
const PLAN_FAILURES = {
  'staging/playbooks/mailer/render-mailer-config.yml': { reason: 'timeout' },
  'staging/playbooks/ops/cron-restart.yml': { reason: 'limit', limit: 'runner.plan.max_steps' },
};
/** The runs that have no stored plan: the run did not reach the step 5 of 4.8, so the route gives `404 not_found`. */
const RUNS_WITHOUT_PLAN = new Set(['0193a1f2-7c4e-7d10-8a3b-5c2e9f0d1006']);

/**
 * The handlers of a play (10.8): the steps with the flag `handler`, in the order of the roles. The seed has one handler file for
 * each role that has handlers: `roles/<role>/handlers/main.yml`. A handler is a step, so the page counts it with the steps (10.2).
 */
function handlersOf(st, pb, play, roles) {
  const out = [];
  for (const role of roles) {
    const path = `roles/${role}/handlers/main.yml`;
    const lines = (st.D.files[path] || '').split('\n');
    lines.forEach((text, at) => {
      const name = /^- name:\s*(.+)$/.exec(text);
      if (!name) return;
      const mod = /^ {2}([a-z_.]+):\s*$/.exec(lines[at + 1] || '');
      if (!mod) return;
      const step = { path, line: at + 1 };
      out.push({
        action: mod[1].includes('.') ? mod[1] : `ansible.builtin.${mod[1]}`, defines: [], file: path, flags: ['handler'],
        key: stepKey(pb.path, play, step), line: at + 1, name: name[1], role, sets: [], unknown: [],
      });
    });
  }
  return out;
}

export function plan(st, q) {
  const D = st.D;
  const inv = invName(st, q.inventory); const pb = playbookOf(st, q.playbook);
  if (q.host !== undefined && !D.hostObj(inv, q.host)) throw new ApiError(400, 'bad_request');
  if (q.run !== undefined) {
    const r = st.runs.get(q.run);
    if (!r || r.playbook !== pb.path || r.inventory !== inv.toLowerCase() || RUNS_WITHOUT_PLAN.has(q.run)) throw new ApiError(404, 'not_found');
  }
  const failure = PLAN_FAILURES[`${inv.toLowerCase()}/${pb.path}`];
  if (failure) {
    if (failure.reason === 'limit') throw new ApiError(422, 'limit_exceeded', { limit: failure.limit });
    throw new ApiError(422, 'plan_failed', { reason: failure.reason });
  }
  const model = D.planOf(pb);
  const sets = []; const playsOut = [];
  const walk = (nodes, acc) => nodes.forEach(n => (n.kind === 'step' ? acc.push(n) : walk(n.children, acc)));
  const playsRaw = D.playsOf(pb);
  model.plays.forEach((pl, i) => {
    const setIds = [];
    const raw = playsRaw[i];
    const mk = (source, file, role, variables) => { const id = sets.length + 1; sets.push({ id, source, file, ...(role ? { role } : {}), variables }); setIds.push(id); };
    const vars = pb.vars.filter(n => D.vars[n].at === 'play' && i === 0);
    if (vars.length) mk('play_vars', pb.path, null, vars.map(n => ({ name: n, line: D.locate(pb.path, n) || 1, value: scalar(D.vars[n]) })));
    for (const role of raw.roles) {
      const f = `roles/${role}/defaults/main.yml`;
      if (D.files[f]) mk('role_default', f, role, Object.keys(D.hostVarDefs).filter(n => D.hostVarDefs[n].where === 'role' && D.hostVarDefs[n].role === role).map(n => ({ name: n, line: D.locate(f, n) || 1, value: scalar({ t: D.hostVarDefs[n].t, value: D.hostVarDefs[n].def }) })));
    }
    const steps = []; walk(pl.children, steps);
    playsOut.push({
      check_mode_off: steps.some(s => s.flags.includes('check_mode:false') || s.module === 'template'), controller: raw.keys.connection === 'local', facts: raw.keys.gather_facts === 'false' ? 'no' : 'yes',
      handlers: handlersOf(st, pb, i + 1, raw.roles), hosts: (raw.keys.hosts || '').replace(/^"(.*)"$/, '$1'), name: pl.name, play: i + 1, sets: setIds,
      steps: steps.map(s => {
        const role = (/^roles\/([^/]+)\//.exec(s.path) || [])[1];
        const out = {
          action: s.module.includes('.') ? s.module : `ansible.builtin.${s.module}`, defines: [], file: s.path, flags: s.flags.map(f => (f === 'check_mode:false' ? 'check_mode_off' : f)).sort(),
          key: stepKey(pb.path, i + 1, s), line: s.line, name: s.name, ...(role ? { role } : {}), sets: setIds, unknown: [],
        };
        if (q.host !== undefined) out.uses = s.uses.map(n => ({ fields: ['args'], name: n }));
        return out;
      }),
      unknown: [],
    });
  });
  const files = {};
  for (const f of D.closure(pb, inv, [])) if (!f.path.startsWith('inventories/')) files[f.path] = sha(D.files[f.path]);
  // The problems of the plan (5.11, 10.19) in the form of 9.12. The page does not show them in 0.1.1.
  const problems = D.closure(pb, inv, []).flatMap(f => problemsOf(st, f.path));
  return { ansible: '2.19.4', files, format: 1, playbook: pb.path, plays: playsOut, problems, reserved: ['group_names', 'groups', 'hostvars', 'inventory_hostname', 'omit'], sets, status: 'complete' };
}
function scalar(v) {
  const x = v.value;
  const kind = v.t === 'bool' ? 'boolean' : v.t === 'num' ? 'integer' : v.t === 'list' ? 'list' : 'text';
  if (kind === 'list') return { kind, paths: [] };
  const text = D_yval(v.t, x);
  return text.length <= 256 ? { kind, text } : { kind };
}
function D_yval(t, v) {
  if (t === 'bool') return v ? 'true' : 'false';
  if (t === 'num') return String(v);
  return String(v == null ? '' : v);
}

// ---- the host variables -----------------------------------------------------------------------------------------

export function matrix(st, q) {
  const D = st.D, cfg = st.config;
  const inv = invName(st, q.inventory); const pb = playbookOf(st, q.playbook);
  const hosts = q.hosts.split(',');
  if (!q.hosts || hosts.some(h => !h) || new Set(hosts).size !== hosts.length) throw new ApiError(400, 'bad_request');
  for (const h of hosts) if (!D.hostObj(inv, h)) throw new ApiError(400, 'bad_request');
  const cap = cfg.runner.enabled ? cfg.runner.max_hosts : cfg.limits.max_hosts_per_inventory;
  if (hosts.length > cap) throw new ApiError(422, 'limit_exceeded', { limit: cfg.runner.enabled ? 'runner.max_hosts' : 'limits.max_hosts_per_inventory' });
  const sections = new Map();
  for (const name of pb.hv) {
    const def = D.hostVarDefs[name];
    const cells = {};
    for (const hid of hosts) {
      const hv = D.hostVar(inv, D.hostObj(inv, hid), name);
      if (!hv.defined) continue;
      cells[hid] = { value: hv.secret ? null : hv.value, layer: hv.layer, file: hv.file, line: hv.line || 1, overrides: hv.layer === 'host_vars' && def.where === 'role', play_wins: def.play_wins === true };
    }
    if (!Object.keys(cells).length) continue;
    const g = def.where === 'host' ? { kind: 'host', label: 'host_vars', path: `inventories/${inv.toLowerCase()}/host_vars/` }
      : def.where === 'group' ? { kind: 'group', label: `group_vars/${def.group}`, path: `inventories/${inv.toLowerCase()}/group_vars/` }
        : { kind: 'role', label: `${def.role} defaults`, path: `roles/${def.role}/defaults/` };
    const key = g.kind + '|' + g.label;
    if (!sections.has(key)) sections.set(key, { ...g, rows: [] });
    sections.get(key).rows.push({ name, type: TYPE[def.t] || 'text', description: def.d || null, hidden: !!def.secret, cells });
  }
  return { hosts, sections: [...sections.values()] };
}

// ---- the Ansible options ----------------------------------------------------------------------------------------

// The type name is the text that ansible-core gives, with no change (5.13, 10.17).
const OPT_TYPE = { b: 'boolean', n: 'integer', s: 'string', l: 'list' };

export function options(st, q) {
  const D = st.D;
  const inv = invName(st, q.inventory); playbookOf(st, q.playbook);
  const hosts = q.hosts === undefined ? [] : q.hosts.split(',');
  if (q.hosts !== undefined && (!q.hosts || hosts.some(h => !h) || new Set(hosts).size !== hosts.length)) throw new ApiError(400, 'bad_request');
  for (const h of hosts) if (!D.hostObj(inv, h)) throw new ApiError(400, 'bad_request');
  const cap = st.config.runner.enabled ? st.config.runner.max_hosts : st.config.limits.max_hosts_per_inventory;
  if (hosts.length > cap) throw new ApiError(422, 'limit_exceeded', { limit: st.config.runner.enabled ? 'runner.max_hosts' : 'limits.max_hosts_per_inventory' });
  const rows = D.cfgAll(inv).map(r => {
    let source = 'default', file = null, line = null, value = r.value;
    if (r.fixed) { source = 'pupitre'; if (r.line) { file = 'ansible.cfg'; line = r.line; } } else if (r.set) { source = 'file'; file = 'ansible.cfg'; line = r.line || null; }
    if (r.k === 'forks' && !r.set) { source = 'pupitre'; value = String(st.config.runner.forks); }
    if (source === 'pupitre') file = null, line = null;
    return {
      section: r.s, key: r.k, type: OPT_TYPE[r.t] || 'string', choices: r.c || null, default: String(r.v), meaning: r.m, value: String(value ?? ''), set: !!r.set || r.fixed,
      source, file, line, forced: !!r.fixed, why: r.fixed ? r.why || null : null, in_effect: source === 'file' || source === 'pupitre',
    };
  });
  const connection = hosts.map(h => D.hostObj(inv, h)).filter(h => h.conn === 'ssh').map(h => {
    const u = sshUser(st, inv, h);
    return { host: h.id, user: u.user, user_source: u.source, key: 'the key of the run' };
  });
  return { options: rows, connection };
}

// ---- the files --------------------------------------------------------------------------------------------------

// The layer names of 10.13 and their rank, weakest first (the fake knows four of them).
const LAYER_RANK = { role_defaults: 0, group_vars_all: 1, group_vars: 2, host_vars: 3 };

function layerOfPath(path) {
  if (/^roles\/[^/]+\/defaults\//.test(path)) return { name: 'role_defaults', rank: LAYER_RANK.role_defaults };
  if (/\/group_vars\/all\.ya?ml$/.test(path)) return { name: 'group_vars_all', rank: LAYER_RANK.group_vars_all };
  const g = /\/group_vars\/([^/.]+)\.ya?ml$/.exec(path); if (g) return { name: 'group_vars', rank: LAYER_RANK.group_vars };
  if (/\/host_vars\//.test(path)) return { name: 'host_vars', rank: LAYER_RANK.host_vars };
  return null;
}

function varsView(st, path, text, q) {
  const D = st.D;
  const layer = layerOfPath(path);
  if (!layer) return undefined;
  const inv = invName(st, q.inventory); playbookOf(st, q.playbook);
  const h = D.hostObj(inv, q.host);
  if (!h) throw new ApiError(400, 'bad_request');
  const items = [];
  text.split('\n').forEach((l, i) => {
    const m = /^([A-Za-z_][A-Za-z0-9_]*):\s*(.*)$/.exec(l);
    if (!m) return;
    const name = m[1]; const def = D.hostVarDefs[name];
    const val = def ? D.parse(def.t, m[2]) : m[2].replace(/^"(.*)"$/, '$1');
    const hidden = /^\{\{\s*vault_/.test(String(val)) || (def && def.secret);
    // The other layers that define the same name for this host.
    const others = [];
    const base = `inventories/${inv.toLowerCase()}/`;
    const cands = [`${base}group_vars/all.yml`, `${base}group_vars/${h.group}.yml`, `${base}host_vars/${h.id}.yml`];
    for (const c of D.hostVarDefs[name] && D.hostVarDefs[name].where === 'role' ? [`roles/${D.hostVarDefs[name].role}/defaults/main.yml`, ...cands] : cands) {
      if (c === path || D.files[c] === undefined) continue;
      const ln = D.locate(c, name);
      if (ln) others.push({ file: c, line: ln, layer: layerOfPath(c) });
    }
    const stronger = others.filter(o => o.layer && o.layer.rank > layer.rank).sort((a, b) => b.layer.rank - a.layer.rank)[0];
    items.push({
      name, line: i + 1, type: def ? TYPE[def.t] || 'text' : (/^-?\d+$/.test(m[2]) ? 'integer' : /^-?\d+\.\d+$/.test(m[2]) ? 'float' : /^(true|false)$/.test(m[2]) ? 'boolean' : 'text'),
      value: hidden ? null : val, hidden: !!hidden, wins: !stronger, layer: layer.name, shadowed_by: stronger ? { file: stronger.file, line: stronger.line, layer: stronger.layer.name } : null,
    });
  });
  return { host: h.id, items };
}

export function readFile(st, q) {
  const path = checkPath(q.path);
  const hasAll = q.inventory !== undefined && q.playbook !== undefined && q.host !== undefined;
  const some = q.inventory !== undefined || q.playbook !== undefined || q.host !== undefined;
  if (some && !hasAll) throw new ApiError(400, 'bad_request');
  const text = st.D.files[path];
  if (text === undefined || isExcluded(path)) throw new ApiError(404, 'not_found');
  const out = { path, class: classOf(st, path), text, etag: etagOf(text), refused: refusedOf(st, path), problems: problemsOf(st, path) };
  if (hasAll) { const v = varsView(st, path, text, q); if (v) out.vars_view = v; }
  return out;
}

/**
 * The failures of the YAML reader (2.5) that the fake can see: a tab in the indent, a double quote with no end. The reader of the server
 * reads the file at each write, and a failure makes the file refused with the rule F5 (9.3). It never refuses the write.
 */
function yamlFailures(path, text) {
  const out = [];
  if (!/\.ya?ml$/.test(path)) return out;
  text.split('\n').forEach((l, i) => {
    if (/^ *\t/.test(l)) out.push({ line: i + 1, message: 'a tab is not valid as indent in YAML' });
    else if ((l.match(/(?<!\\)"/g) || []).length % 2 === 1 && !/#/.test(l)) out.push({ line: i + 1, message: 'a double quote has no end' });
  });
  return out;
}

/** Check the text of a file against 2.4: the size and the characters. A text that breaks 2.4 gives `invalid_file` (5.15). 2.5 is not checked here. */
export function checkText(st, path, text) {
  if (typeof text !== 'string') throw new ApiError(400, 'bad_request');
  if (Buffer.byteLength(text) > st.config.limits.max_file_bytes) throw new ApiError(422, 'limit_exceeded', { limit: 'limits.max_file_bytes' });
  const errors = [];
  const BAD = /[\u0000-\u0008\u000B-\u001F\u007F-\u009F\u2028\u2029\uFFFE\uFFFF]/;
  text.split('\n').forEach((l, i) => {
    const m = BAD.exec(l);
    if (m) errors.push({ path, message: `the character U+${m[0].charCodeAt(0).toString(16).toUpperCase().padStart(4, '0')} is not permitted in a text`, line: i + 1 });
  });
  if (errors.length) throw new ApiError(422, 'invalid_file', { errors: capErrors(errors) });
}
function capErrors(errors) {
  if (errors.length <= 100) return errors;
  return [...errors.slice(0, 99), { path: '', message: `and ${errors.length - 99} more errors` }];
}

/** A write of a file with a read-only store gives `403 read_only_store` (2.32, 3.13). It comes after the checks of the shape and of the node. */
function refuseWhenReadOnly(st) {
  if (st.variant.read_only) throw new ApiError(403, 'read_only_store');
}

export function writeFile(st, q, body, headers) {
  const path = checkPath(q.path);
  if (isExcluded(path)) throw new ApiError(404, 'not_found');
  if (Object.keys(body).some(k => k !== 'text')) throw new ApiError(400, 'bad_request');
  const im = headers['if-match'], inm = headers['if-none-match'];
  if (im === undefined && inm === undefined) throw new ApiError(428, 'precondition_required');
  if (im !== undefined && inm !== undefined) throw new ApiError(400, 'bad_request');
  refuseWhenReadOnly(st);
  const cur = st.D.files[path];
  let create = false;
  if (inm !== undefined) {
    if (inm !== '*') throw new ApiError(400, 'bad_request');
    if (cur !== undefined) throw new ApiError(409, 'already_exists');
    create = true;
  } else {
    const m = /^"([0-9a-f]{64})"$/.exec(im);
    if (!m) throw new ApiError(400, 'bad_request');
    if (cur === undefined) throw new ApiError(404, 'not_found');
    if (m[1] !== etagOf(cur)) throw new ApiError(409, 'conflict', { etag: etagOf(cur) });
  }
  checkText(st, path, body.text);
  if (create && Object.keys(st.D.files).length >= st.config.limits.max_volume_files) throw new ApiError(422, 'limit_exceeded', { limit: 'limits.max_volume_files' });
  st.D.files[path] = body.text; st.revision++; st.D.rev++;
  return { status: create ? 201 : 200, body: { etag: etagOf(body.text), refused: refusedOf(st, path), problems: problemsOf(st, path) } };
}

export function createFiles(st, body) {
  if (Object.keys(body).some(k => k !== 'files') || !Array.isArray(body.files) || !body.files.length) throw new ApiError(400, 'bad_request');
  for (const f of body.files) {
    if (!f || typeof f !== 'object' || Object.keys(f).some(k => k !== 'path' && k !== 'text') || typeof f.path !== 'string' || typeof f.text !== 'string') throw new ApiError(400, 'bad_request');
  }
  refuseWhenReadOnly(st);
  if (body.files.length > st.config.limits.max_create_files) throw new ApiError(422, 'limit_exceeded', { limit: 'limits.max_create_files' });
  const seen = new Set(); const errors = [];
  for (const f of body.files) {
    try { checkPath(f.path); } catch { errors.push({ path: f.path, message: 'the path is not valid' }); continue; }
    if (seen.has(f.path)) errors.push({ path: f.path, message: 'the path comes two times in the request' });
    seen.add(f.path);
  }
  if (errors.length) throw new ApiError(422, 'invalid_file', { errors: capErrors(errors) });
  for (const f of body.files) if (st.D.files[f.path] !== undefined) throw new ApiError(409, 'already_exists');
  for (const f of body.files) checkText(st, f.path, f.text);
  if (Object.keys(st.D.files).length + body.files.length > st.config.limits.max_volume_files) throw new ApiError(422, 'limit_exceeded', { limit: 'limits.max_volume_files' });
  const created = body.files.map(f => { st.D.files[f.path] = f.text; return { path: f.path, etag: etagOf(f.text), refused: refusedOf(st, f.path) }; });
  st.revision++; st.D.rev++;
  return { created };
}

// ---- the edit of one value (5.16, 2.13) -------------------------------------------------------------------------

function jsonKind(v) { return typeof v === 'string' ? 'text' : typeof v === 'boolean' ? 'bool' : typeof v === 'number' ? 'num' : Array.isArray(v) ? 'list' : null; }
const hasMarker = v => (typeof v === 'string' && /\{\{|\{%|\{#/.test(v)) || (Array.isArray(v) && v.some(hasMarker));

export function patchFile(st, q, body, headers) {
  const D = st.D;
  const path = checkPath(q.path);
  if (headers['if-match'] !== undefined || headers['if-none-match'] !== undefined) throw new ApiError(400, 'bad_request');
  for (const k of Object.keys(body)) if (!['target', 'value', 'expected', 'if_match'].includes(k)) throw new ApiError(400, 'bad_request');
  const { target } = body;
  if (!target || typeof target !== 'object' || Object.keys(target).length !== 1) throw new ApiError(400, 'bad_request');
  // The form `host` has no `value` and no `expected`: such a member gives 400 (5.16). Each other form needs `value`.
  if (Object.keys(target)[0] === 'host' ? ('value' in body || 'expected' in body) : !('value' in body)) throw new ApiError(400, 'bad_request');
  if (isExcluded(path)) throw new ApiError(404, 'not_found');
  refuseWhenReadOnly(st);
  // A file that is absent: a YAML edit with a one-segment target makes the file with one key (2.13). Any other edit finds no file.
  const absent = D.files[path] === undefined;
  if (absent && !(Object.keys(target)[0] === 'yaml' && Array.isArray(target.yaml) && target.yaml.length === 1 && /\.ya?ml$/.test(path))) throw new ApiError(404, 'not_found');
  const text = absent ? '' : D.files[path];
  const cls = classOf(st, path);
  if (!['inventory', 'group_vars', 'host_vars', 'playbook', 'role', 'ansible_cfg'].includes(cls)) throw new ApiError(422, 'edit_unsupported', { reason: 'class' });
  if (text.startsWith('$ANSIBLE_VAULT;')) throw new ApiError(422, 'edit_unsupported', { reason: 'vault' });
  const form = Object.keys(target)[0];
  const etag = etagOf(text);
  const value = body.value;
  if (form !== 'host') {
    if (jsonKind(value) === null || (Array.isArray(value) && value.some(x => jsonKind(x) === null || Array.isArray(x)))) throw new ApiError(422, 'edit_unsupported', { reason: 'value_kind' });
    if (hasMarker(value)) throw new ApiError(422, 'invalid_file', { errors: [{ path: 'value', message: 'a value with a template marker is not permitted' }] });
  }
  let cur; let spliced = null; let yamlAt = null;
  if (form === 'yaml') {
    const keys = target.yaml;
    // A text step is the key of a map. An integer step from 0 is the index of a list (5.16).
    if (!Array.isArray(keys) || !keys.length || keys.some(k => !(typeof k === 'string' && k) && !(Number.isInteger(k) && k >= 0))) throw new ApiError(400, 'bad_request');
    if (!/\.ya?ml$/.test(path)) throw new ApiError(422, 'edit_unsupported', { reason: 'not_yaml' });
    const at = yp.locate(text, keys);
    if (at.state === 'blocked') throw new ApiError(422, 'edit_unsupported', { reason: 'path' });
    yamlAt = at;
    cur = at.state === 'found' ? { found: true, value: at.value, line: at.line } : { found: false };
  } else if (form === 'cfg') {
    if (path !== 'ansible.cfg') throw new ApiError(422, 'edit_unsupported', { reason: 'not_cfg' });
    const { section, key } = target.cfg || {};
    if (typeof section !== 'string' || typeof key !== 'string') throw new ApiError(400, 'bad_request');
    const m = new RegExp('^' + key + '\\s*=\\s*(.*)$', 'm');
    const sec = new RegExp('^\\[' + section + '\\]([\\s\\S]*?)(?=^\\[|$(?![\\s\\S]))', 'm').exec(text);
    const hit = sec && m.exec(sec[1]);
    cur = hit ? { found: true, value: hit[1].trim(), line: text.slice(0, text.indexOf(sec[0]) + sec[0].indexOf(hit[0])).split('\n').length } : { found: false };
  } else if (form === 'ini_host' || form === 'ini_group') {
    throw new ApiError(422, 'edit_unsupported', { reason: 'not_ini' });
  } else if (form === 'host') {
    const { group, name } = target.host || {};
    if (typeof group !== 'string' || typeof name !== 'string' || !/^[A-Za-z0-9._-]+$/.test(name) || cls !== 'inventory') throw new ApiError(400, 'bad_request');
    if (new RegExp('^\\s+' + name.replace(/[.]/g, '\\.') + ':\\s*$', 'm').test(text)) throw new ApiError(409, 'already_exists');
    const lines = text.replace(/\n$/, '').split('\n');
    const gi = lines.findIndex(l => l === `    ${group}:`);
    if (gi < 0) throw new ApiError(422, 'edit_unsupported', { reason: 'group_absent' });
    let j = gi + 2; while (j < lines.length && /^ {8,}/.test(lines[j])) j++;
    lines.splice(j, 0, `        ${name}:`);
    const out = lines.join('\n') + '\n';
    D.files[path] = out; st.revision++; D.rev++;
    return { etag: etagOf(out), line: j + 1, unchanged: false };
  } else throw new ApiError(400, 'bad_request');

  const same = cur.found && JSON.stringify(cur.value) === JSON.stringify(value) || (cur.found && String(cur.value) === String(value) && form === 'cfg');
  const staleEtag = body.if_match === undefined || body.if_match !== etag;
  if (staleEtag) {
    const exp = body.expected;
    const matches = exp === undefined ? !cur.found || cur.value === null : cur.found && JSON.stringify(cur.value) === JSON.stringify(exp);
    if (!same && !matches) throw new ApiError(409, 'conflict', { etag, ...(cur.found ? { value: cur.value } : {}) });
  }
  if (same) return { etag, line: cur.line, unchanged: true };
  if (form === 'yaml') {
    const done = yp.splice(text, target.yaml, yamlAt, value);
    if (done.reason) throw new ApiError(422, 'edit_unsupported', { reason: done.reason });
    spliced = done;
  }
  else {
    const { section, key } = target.cfg; const before = D.files['ansible.cfg'];
    D.cfgSet(key, String(value), section);
    const after = D.files['ansible.cfg']; D.files['ansible.cfg'] = before;
    spliced = { text: after, line: after.split('\n').findIndex(l => new RegExp('^' + key + '\\s*=').test(l)) + 1 };
  }
  if (!spliced) throw new ApiError(422, 'edit_unsupported', { reason: 'parent_absent' });
  D.files[path] = spliced.text; st.revision++; D.rev++;
  return { etag: etagOf(spliced.text), line: spliced.line, unchanged: false };
}

// ---- the rules --------------------------------------------------------------------------------------------------

export function rules(st) {
  const r = st.D.rules || st.seed.rules;
  const refused = Object.keys(st.D.files).filter(p => !isExcluded(p) && refusedOf(st, p));
  return {
    rules: r.rules.map(x => ({ id: x.id, name: x.name, why: x.why, change: x.change, files: refused.filter(p => problemsOf(st, p).some(pr => pr.rule === x.id)).sort(byteOrder) })),
    modules: r.modules, lookups: r.lookups, forbidden_keywords: r.forbidden_keywords, refused_variables: r.refused_variables, pupitre_variables: r.pupitre_variables, layout: r.layout,
  };
}
