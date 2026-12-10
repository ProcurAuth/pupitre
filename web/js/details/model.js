// The pure parts of the Details tab (12.14): the kind of a file, the tree, the groups of the plan, the state of each step on each host
// from the events of a run, and the labels. Nothing here touches the document.

import { layerText } from "../hosts/model.js";
import { durationText } from "../run/panel.js";

// --- the files -----------------------------------------------------------------------------------------------------------------

// A file that holds variables (12.14): a vars file of the inventory or a role, or a vars file that a play names. The Variables view
// shows it, when the server gives `vars_view` (5.14).
export const isVarsPath = (path) => /(^|\/)(group_vars|host_vars)\/[^/]+\.(ya?ml|json)$/.test(path) || /^roles\/[^/]+\/(defaults|vars)\/main\.ya?ml$/.test(path);

export const isPlaybookPath = (path, playbook) => path === playbook;

// The view of a file: the address `view`, or the default of the kind of file (12.14, 12.19).
export function viewOf(path, playbook, requested, line = 0) {
  // A link `file:line` opens the code with the line marked (12.14), unless the address names the view.
  if (line > 0 && !requested) return "code";
  if (path === playbook) return requested === "code" ? "code" : "plan";
  if (isVarsPath(path)) return requested === "code" ? "code" : "vars";
  return "code";
}

// The host that a vars file is seen from: the host of a `host_vars` file, a selected host of the group of a `group_vars` file, or the
// first selected host. `targeted` is the list of the pair (5.10). `selected` is the list of selected hosts.
export function contextHost(path, targeted, selected) {
  let m = /host_vars\/([^/.]+)(\.[a-z]+)?$/.exec(path);
  if (m && targeted.some((t) => t.host === m[1])) return m[1];
  m = /group_vars\/([^/.]+)(\.[a-z]+)?$/.exec(path);
  if (m && m[1] !== "all") {
    const inGroup = targeted.filter((t) => (t.groups || []).includes(m[1])).map((t) => t.host);
    return inGroup.find((h) => selected.includes(h)) || inGroup[0] || selected[0] || (targeted[0] && targeted[0].host) || null;
  }
  return selected[0] || (targeted[0] && targeted[0].host) || null;
}

// The word for a layer of a variable in the Variables view (12.14). `layer` is a layer name of 10.13. `file` is the file of the layer: the
// layers `group_vars` and `host_vars` show `group_vars/<group>` and `host_vars/<host>` from it, as the Hosts tab does (12.13).
export function layerWord(layer, file) {
  return layerText(layer, file);
}

// --- the tree ---------------------------------------------------------------------------------------------------------------------

// The tree of the used files (10.11, 12.14). `files` is `used_files` of the pair. `extra` is a path of the address that the pair does not
// use: the tree adds it as one row at its root. It gives {dirs, files}: a folder has `children`; a file has `path`, `dynamic`, `refused`.
export function buildTree(files, extra) {
  const root = { name: "", key: "", children: new Map(), file: null };
  const add = (item, isExtra) => {
    let node = root;
    const parts = isExtra ? [item.path] : item.path.split("/");
    parts.forEach((part, i) => {
      if (!node.children.has(part)) node.children.set(part, { name: part, key: parts.slice(0, i + 1).join("/"), children: new Map(), file: null });
      node = node.children.get(part);
      if (i === parts.length - 1) node.file = item;
    });
  };
  for (const f of files) add(f, false);
  if (extra && !files.some((f) => f.path === extra)) add({ path: extra, dynamic: false, refused: false, extra: true }, true);
  return root;
}

// The children of a node: folders first, then files, each in byte order.
export function sortedChildren(node) {
  return [...node.children.values()].sort((a, b) => {
    const fa = a.file ? 1 : 0;
    const fb = b.file ? 1 : 0;
    return fa - fb || (a.name < b.name ? -1 : a.name > b.name ? 1 : 0);
  });
}

export function leaves(node) {
  if (node.file) return [node];
  return [...node.children.values()].flatMap(leaves);
}

export const refusedCount = (node) => leaves(node).filter((l) => l.file.refused).length;

// --- the plan ---------------------------------------------------------------------------------------------------------------------

// The groups of the steps of a play (12.14). The outline of 10.8 has a flat list of steps. A group is a run of steps of one role, in
// the order of the play. A step with no role stands alone. It gives [{kind: "role", role, steps} | {kind: "step", step}].
export function groupSteps(steps) {
  const out = [];
  for (const step of steps) {
    const last = out[out.length - 1];
    if (step.role && last && last.kind === "role" && last.role === step.role) last.steps.push(step);
    else if (step.role) out.push({ kind: "role", role: step.role, steps: [step] });
    else out.push({ kind: "step", step });
  }
  return out;
}

// The flags that a step row shows (12.14): `loop`, `when`, `check` and `dynamic`.
export function flagTags(step) {
  const flags = step.flags || [];
  const out = [];
  if (flags.includes("loop")) out.push("loop");
  if (flags.includes("when")) out.push("when");
  if (flags.includes("check_mode_off") || flags.includes("check_mode_on")) out.push("check");
  if (flags.includes("dynamic")) out.push("dynamic");
  return out;
}

// A handler is a step (10.2): the count of the toolbar adds the handlers of each play, as the head of the play does.
export const stepTotal = (plan) => plan.plays.reduce((n, p) => n + p.steps.length + (p.handlers || []).length, 0);

// The line that the Plan view shows in place of the plays when `GET /api/plan` fails (12.14, 10.20), or null for another failure.
// `plan_failed` and the limits `runner.plan.*` of `limit_exceeded` mean a failed plan. For the limits, the reason is `limit`.
// `not_found` with a run in the query means a past run that has no stored plan. `error` has `code` and `extra` (5.4).
export function planFailureText(error, withRun) {
  const extra = error.extra || {};
  if (error.code === "plan_failed" && typeof extra.reason === "string") return `The plan failed: ${extra.reason}.`;
  if (error.code === "limit_exceeded" && typeof extra.limit === "string" && extra.limit.startsWith("runner.plan.")) return "The plan failed: limit.";
  if (error.code === "not_found" && withRun) return "This run has no plan.";
  return null;
}

export function countText(plan) {
  const steps = stepTotal(plan);
  const plays = plan.plays.length;
  return `${steps} ${steps === 1 ? "step" : "steps"} \u00b7 ${plays} ${plays === 1 ? "play" : "plays"}`;
}

// --- the results of a run ---------------------------------------------------------------------------------------------------------

export const PRIO = ["failed", "unreachable", "running", "changed", "ok", "pending", "skipped", "not_run"];
export const DOT_OF = { failed: "dot--bad", unreachable: "dot--bad", running: "dot--run dot--pulse", changed: "dot--warn", ok: "dot--ok", pending: "dot--idle pk-dim", skipped: "dot--idle", not_run: "dot--idle pk-dim" };
export const WORD = { ok: "ok", changed: "changed", failed: "failed", skipped: "skipped", unreachable: "unreachable", running: "running", pending: "waits", not_run: "not run" };

// The state of each step on each host from the events of a run (5.20, 4.27). `events` is the list of event lines. `hosts` is the hosts of
// the run with their final state: [{host, state}]. `live` tells if the run goes on. It gives {cells, order} where cells is
// Map(step key -> Map(host -> {s, d})). A step with no result on a host is `pending`, or `not_run` when the host ended.
export function resultsOf(events, hosts, live, stepKeys) {
  const cells = new Map();
  const started = new Map();
  let lastStart = null;
  for (const ev of events) {
    if (ev.kind === "task_start") {
      const key = ev.step;
      if (!key) continue;
      started.set(key, Date.parse(ev.t));
      lastStart = key;
    } else if (ev.kind === "host_result" && ev.step) {
      const key = ev.step;
      if (!cells.has(key)) cells.set(key, new Map());
      const start = started.get(key);
      cells.get(key).set(ev.host, { s: ev.status, d: start ? Math.max(0, (Date.parse(ev.t) - start) / 1000) : 0 });
    }
  }
  const final = new Map(hosts.map((h) => [h.host, h.state]));
  const out = new Map();
  for (const key of stepKeys) {
    const per = new Map();
    for (const h of hosts) {
      const got = cells.get(key) && cells.get(key).get(h.host);
      if (got) per.set(h.host, got);
      else if (live && key === lastStart) per.set(h.host, { s: "running", d: 0 });
      else if (!live && ["failed", "unreachable", "skipped"].includes(final.get(h.host))) per.set(h.host, { s: "not_run", d: 0 });
      else per.set(h.host, { s: "pending", d: 0 });
    }
    out.set(key, per);
  }
  return out;
}

// The worst state of a step over the hosts, and the longest duration.
export function worstOf(per) {
  let best = 99;
  let state = null;
  let d = 0;
  for (const c of per.values()) {
    const k = PRIO.indexOf(c.s);
    if (k >= 0 && k < best) {
      best = k;
      state = c.s;
    }
    d = Math.max(d, c.d || 0);
  }
  return { state, d };
}

export const isFailedState = (s) => s === "failed" || s === "unreachable";

// The short duration of a step: `0.4s`, `12s`, `3m 04s`.
export function stepDuration(x) {
  if (!x) return "";
  if (x < 10) return `${x.toFixed(1)}s`;
  return durationText(Math.round(x)).replace(/^0m /, "");
}

// The header counts of a run overlay: the steps that failed, changed or were skipped on all hosts.
export function tally(per) {
  let failed = 0;
  let changed = 0;
  let skipped = 0;
  for (const cells of per.values()) {
    const { state } = worstOf(cells);
    if (isFailedState(state)) failed += 1;
    if ([...cells.values()].some((c) => c.s === "changed")) changed += 1;
    if ([...cells.values()].every((c) => c.s === "skipped")) skipped += 1;
  }
  return { failed, changed, skipped };
}

// The text of the run selector for a run (12.14): `Last Apply - 48m ago`, `Live Check - now`.
export function runLabel(run, isLast, age) {
  const mode = run.mode === "apply" ? "Apply" : "Check";
  const word = ["starting", "running"].includes(run.status) ? "Live " : isLast ? "Last " : "";
  return `${word}${mode} \u00b7 ${age}`;
}

// The text of the log of one step in the output of a run: from its `TASK [name]` line to the next `TASK [` or `PLAY [` line. `nth` is the
// occurrence of the name, from 0.
export function logOfStep(output, name, nth = 0) {
  const lines = String(output).split("\n");
  const head = `TASK [${name}]`;
  let seen = 0;
  for (let i = 0; i < lines.length; i += 1) {
    if (!lines[i].startsWith(head)) continue;
    if (seen < nth) {
      seen += 1;
      continue;
    }
    let end = i + 1;
    while (end < lines.length && !/^(TASK|PLAY|RUNNING HANDLER)( \[| RECAP)/.test(lines[end])) end += 1;
    return lines.slice(i, end).join("\n").replace(/\s+$/, "");
  }
  return "";
}

// The code of a step: the lines of its file from its line to the line before the next list item of the same indent.
export function codeOfStep(text, line) {
  const lines = String(text).split("\n");
  const at = Math.max(0, line - 1);
  const indent = /^\s*/.exec(lines[at] || "")[0].length;
  let end = at + 1;
  while (end < lines.length && end - at < 60) {
    const l = lines[end];
    if (l.trim() !== "" && /^\s*/.exec(l)[0].length <= indent && /^\s*(- |\S)/.test(l)) break;
    end += 1;
  }
  return { first: at + 1, text: lines.slice(at, end).join("\n").replace(/\s+$/, "") };
}

// The value of a variable that a step uses, from the sets of the plan (10.8): the strongest set that the step sees. The sets come
// weakest first in `step.sets`. It gives {text, source} or null.
export function valueFromSets(plan, step, name) {
  const byId = new Map(plan.sets.map((s) => [s.id, s]));
  let found = null;
  for (const id of step.sets || []) {
    const set = byId.get(id);
    if (!set) continue;
    const v = set.variables.find((x) => x.name === name);
    if (v) found = { text: v.value.kind === "encrypted" ? "hidden" : v.value.text === undefined ? v.value.kind : v.value.text, source: set.source };
  }
  return found;
}
