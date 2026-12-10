// The pure parts of the host chip, the host menu and the buttons of the tab row (12.4, 12.5). Nothing here touches the page.
// `targeted` is the list `targeted` of the pair view (5.10): one item for each targeted host, in inventory order.

export const DEFAULT_HOSTS = 3;
export const UNGROUPED = "ungrouped";

export const CHIP_TITLE = "Hosts matched by the hosts of the plays of this playbook";
export const LIVE_TITLE = "The hosts cannot change while a run is live";
export const PATTERN_TITLE = "A play has a hosts pattern that Pupitre cannot read";
export const NO_TARGET_TITLE = "No host matches the hosts of this playbook";
export const NO_SELECTION_TITLE = "Select at least one host";
export const REFUSED_TITLE = "A file that this pair uses is refused";
export const NOT_PERMITTED_TITLE = "The server does not permit this run.";

// The names of the targeted hosts, in inventory order.
export const namesOf = (targeted) => targeted.map((h) => h.host);

// The default selection: the first three targeted hosts in inventory order (12.4).
export function defaultSelection(targeted) {
  return namesOf(targeted).slice(0, DEFAULT_HOSTS);
}

// The selected hosts that the address and the pair give. `hosts` of the address is kept in targeted order and loses each name that
// the pair does not target. `sel = "none"` gives no host. With neither, the default selection applies.
export function selectedHosts({ hosts, sel }, targeted) {
  const names = namesOf(targeted);
  if (hosts) {
    const set = new Set(hosts);
    return names.filter((n) => set.has(n));
  }
  if (sel === "none") return [];
  return defaultSelection(targeted);
}

// The group of a host in the menu: the first group that the pair view lists for it, else `ungrouped` (12.4: a host shows once).
export const groupOf = (host) => (host.groups && host.groups.length ? host.groups[0] : UNGROUPED);

// The groups of the menu in inventory order. A group takes its place from its first host. Each item: {name, hosts: [names]}.
export function groupsOf(targeted) {
  const order = [];
  const byName = new Map();
  for (const host of targeted) {
    const name = groupOf(host);
    if (!byName.has(name)) {
      const group = { name, hosts: [] };
      byName.set(name, group);
      order.push(group);
    }
    byName.get(name).hosts.push(host.host);
  }
  return order;
}

// The state of the tri-state box of a group: {n, m, checked, indeterminate}.
export function groupState(group, selected) {
  const set = new Set(selected);
  const n = group.hosts.filter((h) => set.has(h)).length;
  const m = group.hosts.length;
  return { n, m, checked: m > 0 && n === m, indeterminate: n > 0 && n < m };
}

// The list after a tick or a clear of some hosts. The result is in targeted order, so the address keeps the order of the inventory.
export function toggled(selected, targeted, names, on) {
  const set = new Set(selected);
  for (const name of names) {
    if (on) set.add(name);
    else set.delete(name);
  }
  return namesOf(targeted).filter((n) => set.has(n));
}

// The groups that are open when the menu opens: each group that holds a selected host (12.4).
export function initialOpen(groups, selected) {
  const set = new Set(selected);
  const open = {};
  for (const group of groups) if (group.hosts.some((h) => set.has(h))) open[group.name] = true;
  return open;
}

// The chip (12.4). `live` is true while a live run holds the page. The text is `n / N hosts`; `0 hosts` when no host is targeted.
export function chipModel({ targeted, selected, unreadable, live, refused = 0 }) {
  const total = targeted.length;
  const count = selected.length;
  return {
    total,
    count,
    refused,
    text: total ? `${count} / ${total}` : "0",
    label: total ? `${count} of ${total} hosts` : "0 hosts",
    warnNone: total > 0 && count === 0,
    warnPattern: unreadable === true,
    disabled: total === 0 || live === true,
    title: live ? LIVE_TITLE : CHIP_TITLE,
  };
}

// The reason that Check and Apply are off, or "" (12.4, 12.6). `refused` is the count of refused files that the pair uses.
export function offReason({ total, count, refused = 0 }) {
  if (!total) return NO_TARGET_TITLE;
  if (!count) return NO_SELECTION_TITLE;
  if (refused) return REFUSED_TITLE;
  return "";
}

// Whether the server permits a run of the mode `check` or `apply` (12.5, 3.22). With `runner.allow_apply = false` (5.8), Apply is off, and so
// is Check for a pair whose view has `holds_hosts = true` (5.10). The page knows it at load, with no refused request.
export function runPermitted(mode, allowApply, holdsHosts) {
  if (allowApply) return true;
  return mode === "check" && holdsHosts !== true;
}

// The tabs of the row (12.5). With the runner off, `Run` and `History` are absent.
export function tabsFor(runnerEnabled) {
  const all = [["run", "Run"], ["details", "Details"], ["history", "History"], ["hosts", "Hosts"]];
  return all.filter(([id]) => runnerEnabled || (id !== "run" && id !== "history")).map(([id, label]) => ({ id, label }));
}

// The count of the History badge: the runs that share a host with the selection (12.12). `runs` come from GET /api/runs (5.19).
export function historyCount(runs, selected) {
  const set = new Set(selected);
  return runs.filter((r) => Array.isArray(r.hosts) && r.hosts.some((h) => set.has(h.host))).length;
}

// The first required Run variable that has no value, or null. `rows` are the variables of the pair view (5.10). `valueOf(name)` gives the
// text that the field holds now, or null when the field is not on the page.
export function firstMissing(rows, valueOf) {
  for (const row of rows) {
    if (!row.required || row.hidden || row.read_only) continue;
    const typed = valueOf(row.name);
    if (typed !== null) {
      if (typed.trim() === "") return row.name;
    } else if (row.value === null || row.value === undefined || row.value === "" || (Array.isArray(row.value) && row.value.length === 0)) {
      if (row.default === null || row.default === undefined || row.default === "") return row.name;
    }
  }
  return null;
}

// The state of the pair that means a live run (4.36).
export const isLive = (state) => state === "starting" || state === "running";
