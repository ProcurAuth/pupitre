// The pure parts of the History tab (12.12). Nothing here reads the clock of the page or touches the document. The age of a run comes
// from `now`, the time that the server gives with the list of runs (5.19). A run is a run summary of 5.19.

export const PAGE = 20;
export const MAX_COMPARE_ROWS = 12;
export const MINUTE = 60000;
export const DAY = 86400000;

// The post-quantum method of 4.22. A method with another name is a classical method (12.12).
export const PQ_METHOD = "mlkem768x25519-sha256";

const LIVE = new Set(["starting", "running"]);
export const isLiveStatus = (status) => LIVE.has(status);

// The age of a run (12.12): `now`, `Nm ago`, `Nh ago` or `Nd ago`. Both times are in milliseconds.
export function ageText(thenMs, nowMs) {
  const m = Math.max(0, Math.floor((nowMs - thenMs) / MINUTE));
  if (m < 1) return "now";
  if (m < 60) return `${m}m ago`;
  if (m < 1440) return `${Math.floor(m / 60)}h ago`;
  return `${Math.floor(m / 1440)}d ago`;
}

// The key of a status for the colour and the counts: `passed`, `failed`, `running`, `canceled` or `lost` (12.12).
export const statusKey = (run) => (LIVE.has(run.status) ? "running" : run.status);

// The key of the timeline mark and of its colour.
export const markKey = (run) => statusKey(run);

// The word of a status (12.10, 12.12). A run that stopped with the reason `signer_lost` is `Stopped: page lost`.
export function runWord(run) {
  const key = statusKey(run);
  if (key === "passed") return "Passed";
  if (key === "running") return run.status === "starting" ? "Starting" : "Running";
  if (key === "canceled") return run.reason === "signer_lost" ? "Stopped: page lost" : "Stopped";
  if (key === "lost") return "Lost";
  const bad = (run.hosts || []).filter((h) => h.state === "failed" || h.state === "unreachable").map((h) => h.host);
  return bad.length ? `Failed on ${bad.join(", ")}` : "Failed";
}

// The tone of the type pastille.
export const toneOf = (run) => ({ passed: "ok", failed: "bad", lost: "bad", running: "run", canceled: "muted" })[statusKey(run)];

export const createdMs = (run) => Date.parse(run.created_at);

// The duration of a run in seconds: from the start to the end, or to `now` while the run is live. A run that never started has 0.
export function durationSeconds(run, nowMs) {
  if (!run.started_at) return 0;
  const end = run.finished_at ? Date.parse(run.finished_at) : nowMs;
  return Math.max(0, (end - Date.parse(run.started_at)) / 1000);
}

// The squares of the timeline: `pending` is `waiting`, `skipped` is `not_reached`.
export function squareState(state) {
  if (state === "pending") return "waiting";
  if (state === "skipped") return "not_reached";
  return state;
}

export const SQUARE_CLASS = { ok: "ok", changed: "ok", failed: "bad", unreachable: "bad", running: "run", waiting: "wait", not_reached: "nr" };
export const SQUARE_WORD = { ok: "passed", changed: "changed", failed: "failed", unreachable: "unreachable", running: "running", waiting: "waits", not_reached: "not started" };
export const MARK_RANK = { lost: 6, failed: 5, refused: 4, running: 3, waiting: 2, canceled: 1, passed: 0 };

// The word of a host state in the row of a run (12.10).
export const HOST_STATE_WORD = { ok: "Passed", changed: "Changed", failed: "Failed", unreachable: "Unreachable", running: "Running", pending: "Waits", skipped: "Not started" };
export const DOT_OF = { failed: "dot--bad", unreachable: "dot--bad", running: "dot--run dot--pulse", changed: "dot--warn", ok: "dot--ok", pending: "dot--idle pk-dim", skipped: "dot--idle" };

// The runs that touched a selected host. A past run that the selection hides leaves the list (12.12).
export const sharesHost = (run, selected) => (run.hosts || []).some((h) => selected.includes(h.host));

// The day of a run counted back from the day of `now`, both in UTC: 0 is today.
export function dayOf(run, nowMs) {
  const a = new Date(createdMs(run));
  const b = new Date(nowMs);
  return Math.round((Date.UTC(b.getUTCFullYear(), b.getUTCMonth(), b.getUTCDate()) - Date.UTC(a.getUTCFullYear(), a.getUTCMonth(), a.getUTCDate())) / DAY);
}

const pad = (n) => String(n).padStart(2, "0");

// The label of a day column: `MM-DD`, in UTC.
export function dayLabel(daysBack, nowMs) {
  const t = new Date(nowMs - daysBack * DAY);
  return `${pad(t.getUTCMonth() + 1)}-${pad(t.getUTCDate())}`;
}

// --- the filters -----------------------------------------------------------------------------------------------------------------

export const emptyFilter = () => ({ types: { check: false, apply: false }, status: "", date: "" });

export const STATUS_OPTIONS = [
  ["", "All statuses"],
  ["passed", "Passed"],
  ["failed", "Failed"],
  ["canceled", "Stopped"],
  ["running", "Running"],
];
export const DATE_OPTIONS = [
  ["", "Any date"],
  ["1", "Last 24 hours"],
  ["7", "Last 7 days"],
];

// A run matches a status of the filter. `Failed` also matches `lost`. `Running` also matches `starting`.
export function matchesStatus(run, status) {
  if (!status) return true;
  const key = statusKey(run);
  if (status === "failed") return key === "failed" || key === "lost";
  return key === status;
}

export function filterRuns(runs, filter, nowMs) {
  const anyType = filter.types.check || filter.types.apply;
  return runs.filter((r) => {
    if (anyType && !filter.types[r.mode]) return false;
    if (!matchesStatus(r, filter.status)) return false;
    if (filter.date && !isLiveStatus(r.status) && nowMs - createdMs(r) > Number(filter.date) * DAY) return false;
    return true;
  });
}

export const pageCount = (n) => Math.max(1, Math.ceil(n / PAGE));
export const pageOf = (index) => Math.floor(index / PAGE);

// The range text `a-b of c` (with an en dash).
export const rangeText = (page, n) => `${page * PAGE + 1}\u2013${Math.min(n, page * PAGE + PAGE)} of ${n}`;

// --- the compare card ------------------------------------------------------------------------------------------------------------

// The rows of the compare card for two runs: one row for each host of A then of B, 12 rows at most, and the count of hosts that differ.
export function compareRows(a, b) {
  const stateIn = (run, host) => {
    const found = (run.hosts || []).find((h) => h.host === host);
    return found ? found.state : "";
  };
  const hosts = [];
  for (const h of [...a.hosts, ...b.hosts]) if (!hosts.includes(h.host)) hosts.push(h.host);
  const rows = hosts.map((host) => ({ host, a: stateIn(a, host), b: stateIn(b, host) }));
  rows.forEach((r) => {
    r.differs = r.a !== r.b;
  });
  return { rows: rows.slice(0, MAX_COMPARE_ROWS), differ: rows.filter((r) => r.differs).length, total: rows.length };
}

// --- the timeline ----------------------------------------------------------------------------------------------------------------

export const TL = { minDays: 7, stack: 3, cells: 5, many: 6, colWidth: 56, steps: [1, 2, 3, 5, 7, 14], tickWidth: 42 };

// The width of a mark: the room of its squares.
export function markWidth(hostCount, many) {
  const cells = many ? TL.cells : hostCount;
  return 2 + 6 + 10 + 6 + 6 + cells * 8 + Math.max(0, cells - 1) * 2 + (many ? 2 + 26 : 0) + 3;
}

// The layout of the timeline for a list of runs: the count of days, the width of a column, the step of the labels and the groups.
// A group is the runs of one lane in one day. More than TL.stack runs in a group make one mark with a count (12.12).
export function timelineLayout(runs, nowMs) {
  const maxDay = Math.max(0, ...runs.map((r) => dayOf(r, nowMs)));
  const days = Math.max(maxDay + 1, TL.minDays);
  let colWidth = TL.colWidth;
  for (const r of runs) colWidth = Math.max(colWidth, markWidth(r.hosts.length, r.hosts.length > TL.many) + 8);
  const step = TL.steps.find((x) => x * colWidth >= TL.tickWidth) || 14;
  const groups = new Map();
  for (const r of runs) {
    const lane = r.mode === "check" ? 0 : 1;
    const column = days - 1 - dayOf(r, nowMs);
    const key = `${lane}:${column}`;
    if (!groups.has(key)) groups.set(key, []);
    groups.get(key).push(r);
  }
  for (const g of groups.values()) g.sort((a, b) => createdMs(a) - createdMs(b) || (a.id < b.id ? -1 : 1));
  return { days, colWidth, step, groups };
}

// The runs of a lane and a day that make marks: a group of more than TL.stack runs is one mark.
export const marksOf = (group) => (group.length > TL.stack ? [group] : group.map((r) => [r]));

// The strongest status of the runs of a mark.
export function strongest(group) {
  let key = "passed";
  for (const r of group) if (MARK_RANK[markKey(r)] > MARK_RANK[key]) key = markKey(r);
  return key;
}

// --- the key exchange line (12.12, 4.35) -----------------------------------------------------------------------------------------

// The parts of the line `SSH key exchange: ...`: one part for each method, in the order of first use. A part has the method, whether it
// is classical, the first three hosts and the count of the other hosts. A record with no `kex`, or an empty one, gives no part.
export function kexParts(kex) {
  if (!kex || typeof kex !== "object") return [];
  const order = [];
  const byMethod = new Map();
  for (const host of Object.keys(kex)) {
    const method = kex[host];
    if (!byMethod.has(method)) {
      byMethod.set(method, []);
      order.push(method);
    }
    byMethod.get(method).push(host);
  }
  return order.map((method) => {
    const hosts = byMethod.get(method);
    return { method, classical: method !== PQ_METHOD, hosts: hosts.slice(0, 3), more: Math.max(0, hosts.length - 3) };
  });
}

// --- the values of a run --------------------------------------------------------------------------------------------------------

export function typeOfValue(value) {
  if (typeof value === "boolean") return "boolean";
  if (typeof value === "number") return Number.isInteger(value) ? "integer" : "float";
  if (Array.isArray(value)) return "list";
  if (value !== null && typeof value === "object") return "object";
  return "text";
}

// The rows of the left column of an open row (12.12): the variables that the playbook has, in order, with the value of the run or none,
// then the variables of the record that the playbook does not have, in the order of the record. `rows` are the Run variables (5.10).
export function recordedRows(rows, recordVars) {
  const had = new Map((recordVars || []).map((v) => [v.name, v.value]));
  const named = new Set(rows.map((r) => r.name));
  const out = rows.map((r) => ({ name: r.name, type: r.type, description: r.description, hidden: r.hidden, file: r.file, line: r.line, has: had.has(r.name), value: had.has(r.name) ? had.get(r.name) : null, gone: false }));
  for (const v of recordVars || []) if (!named.has(v.name)) out.push({ name: v.name, type: typeOfValue(v.value), description: null, hidden: false, file: null, line: null, has: true, value: v.value, gone: true });
  return out;
}

// What `Copy params` writes (12.12): the variables that the playbook has, with a value in the record, that the Run tab can edit. A variable
// of the record that it does not copy is skipped.
export function copyPlan(rows, recordVars) {
  const byName = new Map(rows.map((r) => [r.name, r]));
  const copy = [];
  let skipped = 0;
  for (const v of recordVars || []) {
    const row = byName.get(v.name);
    if (!row || row.read_only || row.hidden) skipped += 1;
    else copy.push({ name: v.name, value: v.value });
  }
  return { copy, skipped };
}

// The toast of `Copy params`.
export function copyToast(copied, skipped) {
  return `${copied} ${copied === 1 ? "value" : "values"} copied to the inputs${skipped ? `, ${skipped} skipped` : ""}`;
}

// The options of a record grouped by section, in the order of the record (4.35).
export function optionGroups(options) {
  const out = [];
  const by = new Map();
  for (const o of options || []) {
    if (!by.has(o.section)) {
      by.set(o.section, { name: o.section, rows: [] });
      out.push(by.get(o.section));
    }
    by.get(o.section).rows.push(o);
  }
  return out;
}
