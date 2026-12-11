// The state of the page in the address (12.19). This module is the only module that reads or writes the query string.
// The query string is a closed list of 15 parameters. An unknown parameter, a repeated parameter, a value of another form
// and a mix of parameters that do not fit give the Not found view. Nothing here changes a value to make it fit.
//
// The state is a plain object:
//   inv, pb          the pair, or null (the selector then takes the first inventory and the first playbook, see fillPair)
//   tab              the tab: "run", "details", "history" or "hosts" (always set, with the default when the address has none)
//   hosts, sel       the selected hosts: `hosts` is a list or null, `sel` is "none" or null. They never both hold a value.
//   host, file, view, edit, opts, thost, overlay, run   the parameters of the tabs (null or false when absent)
//   page             "rules", "volume" or null
//   theme            the choice for this load only, or null
//   notFound, reason the Not found view and its cause

export const PARAMS = Object.freeze(["inv", "pb", "tab", "hosts", "sel", "host", "file", "view", "edit", "opts", "page", "theme", "thost", "overlay", "run"]);
export const TABS = Object.freeze(["run", "details", "history", "hosts"]);

// The tab that each tab parameter belongs to (12.19).
export const TAB_OF = Object.freeze({ file: "details", view: "details", edit: "details", overlay: "details", host: "hosts", run: "history", opts: "run", thost: "run" });

const RE = {
  inventory: /^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$/,
  host: /^[A-Za-z0-9][A-Za-z0-9._-]{0,99}$/,
  segment: /^[A-Za-z0-9_][A-Za-z0-9_.+@=-]{0,127}$/,
  runId: /^[0-9a-f]{8}-[0-9a-f]{4}-7[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/,
  line: /^[1-9][0-9]{0,8}$/,
};

const isPath = (text) => text.length >= 1 && text.length <= 1024 && text.split("/").every((s) => RE.segment.test(s));
const isHost = (text) => RE.host.test(text) && text !== "all" && text !== "ungrouped";

export const defaultTab = (runnerEnabled) => (runnerEnabled ? "run" : "details");

// A parameter reader gives the parsed value, or `undefined` when the text has another form.
const READERS = {
  inv: (v) => (RE.inventory.test(v) ? v : undefined),
  pb: (v) => (isPath(v) ? v : undefined),
  tab: (v) => (TABS.includes(v) ? v : undefined),
  hosts: (v) => {
    const list = v.split(",");
    return list.every(isHost) && new Set(list).size === list.length ? list : undefined;
  },
  sel: (v) => (v === "none" ? "none" : undefined),
  host: (v) => (isHost(v) ? v : undefined),
  file: (v) => {
    const m = /^(.*?)(?::([^:]*))?$/.exec(v);
    if (!isPath(m[1])) return undefined;
    if (m[2] === undefined) return { path: m[1], line: 0 };
    return RE.line.test(m[2]) ? { path: m[1], line: Number(m[2]) } : undefined;
  },
  view: (v) => (["plan", "code", "vars"].includes(v) ? v : undefined),
  edit: (v) => (v === "1" ? true : undefined),
  opts: (v) => (v === "open" || v === "unset" ? v : undefined),
  page: (v) => (v === "rules" || v === "volume" ? v : undefined),
  theme: (v) => (v === "light" || v === "dark" || v === "system" ? v : undefined),
  thost: (v) => (isHost(v) ? v : undefined),
  overlay: (v) => (["plan", "last", "live"].includes(v) || RE.runId.test(v) ? v : undefined),
  run: (v) => (RE.runId.test(v) ? v : undefined),
};

const blank = (runnerEnabled) => ({
  inv: null, pb: null, tab: defaultTab(runnerEnabled), hosts: null, sel: null, host: null, file: null, view: null, edit: false,
  opts: null, page: null, theme: null, thost: null, overlay: null, run: null, notFound: false, reason: null,
});

function decode(text) {
  try {
    return decodeURIComponent(text);
  } catch (error) {
    return null;
  }
}

// Read a query string (with or without the first "?"). It gives {ok: true, state} or {ok: false, reason}.
// With `readOnly`, the parameter `edit` is valid and has no effect (12.3): the state keeps `edit` off.
export function parseAddress(search, { runnerEnabled, readOnly = false }) {
  const raw = String(search || "").replace(/^\?/, "");
  const found = new Map();
  if (raw !== "") {
    for (const part of raw.split("&")) {
      if (part === "") return { ok: false, reason: "The address has an empty parameter." };
      const at = part.indexOf("=");
      const key = decode(at < 0 ? part : part.slice(0, at));
      const value = decode(at < 0 ? "" : part.slice(at + 1));
      if (key === null || value === null) return { ok: false, reason: "The address has a text that is not valid." };
      if (!PARAMS.includes(key)) return { ok: false, reason: `The parameter ${key} is not known.` };
      if (found.has(key)) return { ok: false, reason: `The parameter ${key} is repeated.` };
      found.set(key, value);
    }
  }
  const state = blank(runnerEnabled);
  for (const [key, value] of found) {
    const parsed = READERS[key](value);
    if (parsed === undefined) return { ok: false, reason: `The value of ${key} is not valid.` };
    if (key === "hosts") state.hosts = parsed;
    else if (key === "edit") state.edit = !readOnly;
    else state[key] = parsed;
  }
  if (found.has("hosts") && found.has("sel")) return { ok: false, reason: "The parameters hosts and sel cannot go together." };
  if (state.page && [...found.keys()].some((k) => k !== "page" && k !== "theme")) {
    return { ok: false, reason: "The pages rules and volume take no other parameter than theme." };
  }
  const implied = new Set([...found.keys()].filter((k) => TAB_OF[k]).map((k) => TAB_OF[k]));
  if (implied.size > 1) return { ok: false, reason: "The parameters belong to different tabs." };
  const [owner] = implied;
  if (found.has("tab")) {
    if (owner && owner !== state.tab) return { ok: false, reason: `A parameter of the tab ${owner} does not go with the tab ${state.tab}.` };
  } else if (owner) {
    state.tab = owner;
  }
  if (!runnerEnabled && !state.page && (state.tab === "run" || state.tab === "history")) {
    return { ok: false, reason: `The tab ${state.tab} is not on this page.` };
  }
  return { ok: true, state };
}

const encode = (text) => encodeURIComponent(text).replace(/%2C/g, ",").replace(/%2F/g, "/").replace(/%3A/g, ":");

// The query string of a state, without the first "?", in the order of PARAMS. A page view (rules, volume) has only `page` and `theme`.
export function buildQuery(state, { runnerEnabled }) {
  const out = [];
  const add = (key, value) => out.push(`${key}=${encode(value)}`);
  if (!state.page) {
    if (state.inv) add("inv", state.inv);
    if (state.pb) add("pb", state.pb);
    if (state.tab !== defaultTab(runnerEnabled)) add("tab", state.tab);
    if (state.hosts && state.hosts.length) add("hosts", state.hosts.join(","));
    else if (state.sel === "none") add("sel", "none");
    if (state.host) add("host", state.host);
    if (state.file) add("file", state.file.line ? `${state.file.path}:${state.file.line}` : state.file.path);
    if (state.view) add("view", state.view);
    if (state.edit) add("edit", "1");
    if (state.opts) add("opts", state.opts);
  } else {
    add("page", state.page);
  }
  if (state.theme) add("theme", state.theme);
  if (!state.page) {
    if (state.thost) add("thost", state.thost);
    if (state.overlay) add("overlay", state.overlay);
    if (state.run) add("run", state.run);
  }
  return out.join("&");
}

// --- the live state ---------------------------------------------------------------------------------------------------------------------------

let current = null;
let runnerOn = true;
let readOnlyOn = false;
let wired = false;
const listeners = new Set();

const freeze = (state) => Object.freeze({ ...state, hosts: state.hosts ? Object.freeze([...state.hosts]) : null, file: state.file ? Object.freeze({ ...state.file }) : null });

function notify(next, prev) {
  for (const fn of [...listeners]) fn(next, prev);
}

function fromLocation() {
  const parsed = parseAddress(globalThis.location.search, { runnerEnabled: runnerOn, readOnly: readOnlyOn });
  if (parsed.ok) return freeze(parsed.state);
  return freeze({ ...blank(runnerOn), notFound: true, reason: parsed.reason });
}

// Read the address one time. main.js calls it after the session answers, because `runner.enabled` sets the default tab.
// It also listens to Back and Forward (popstate).
// `readOnly` is the member `read_only` of the session (5.8): the state never turns `edit` on (12.3).
export function initState({ runnerEnabled, readOnly = false }) {
  runnerOn = runnerEnabled === true;
  readOnlyOn = readOnly === true;
  current = fromLocation();
  if (!wired && typeof globalThis.addEventListener === "function") {
    wired = true;
    globalThis.addEventListener("popstate", () => {
      const prev = current;
      current = fromLocation();
      notify(current, prev);
    });
  }
  return current;
}

export function getState() {
  if (!current) throw new Error("state: initState has not run.");
  return current;
}

// Call `fn(state, previous)` after each change. It gives back a function that removes the listener.
export function onState(fn) {
  listeners.add(fn);
  return () => listeners.delete(fn);
}

// The parameters of the tabs that stay in the address only for their own tab.
const OWNED = { details: ["file", "view", "edit", "overlay"], hosts: ["host"], history: ["run"], run: ["opts", "thost"] };

// Make the next state from the current one and a patch. A change of the tab clears the parameters of the other tabs
// (unless the patch sets them). `hosts` and `sel` never both hold a value. A list of no host is `sel = "none"`.
function merge(base, patch) {
  const next = { ...base, ...patch };
  if (patch.tab !== undefined && patch.tab !== base.tab) {
    for (const [tab, keys] of Object.entries(OWNED)) {
      if (tab === patch.tab) continue;
      for (const key of keys) if (patch[key] === undefined) next[key] = key === "edit" ? false : null;
    }
  }
  if (Array.isArray(patch.hosts)) {
    if (patch.hosts.length === 0) {
      next.hosts = null;
      next.sel = "none";
    } else {
      next.sel = null;
    }
  } else if (patch.sel === "none") {
    next.hosts = null;
  } else if (patch.hosts === null && patch.sel === undefined) {
    next.sel = null;
  }
  if (typeof next.file === "string") {
    const read = READERS.file(next.file);
    next.file = read === undefined ? null : read;
  }
  if (readOnlyOn) next.edit = false;
  next.notFound = false;
  next.reason = null;
  return next;
}

// Set a part of the state and write the address. The address is replaced, or added to the history with `push: true`
// (a press on Rules or Volume, 12.19). A state that the address cannot hold is a defect of the caller: it throws and changes nothing.
export function setState(patch, { push = false } = {}) {
  const prev = getState();
  const next = merge(prev, patch || {});
  const query = buildQuery(next, { runnerEnabled: runnerOn });
  const check = parseAddress(query, { runnerEnabled: runnerOn, readOnly: readOnlyOn });
  if (!check.ok) throw new Error(`setState: ${check.reason}`);
  const url = globalThis.location.pathname + (query ? `?${query}` : "");
  const same = !prev.notFound && buildQuery(prev, { runnerEnabled: runnerOn }) === query;
  if (!same) {
    if (push) globalThis.history.pushState(null, "", url);
    else globalThis.history.replaceState(null, "", url);
  }
  current = freeze(next);
  if (JSON.stringify(current) !== JSON.stringify(prev)) notify(current, prev);
  return current;
}

// The address of a link: the query string of the state after `patch`, with the first "?". It changes nothing.
export function stateHref(patch) {
  const next = merge(getState(), patch || {});
  const query = buildQuery(next, { runnerEnabled: runnerOn });
  return `${globalThis.location.pathname}${query ? `?${query}` : ""}`;
}

// Show the Not found view for a cause that the page finds after the load (an item that the tree does not have). The address stays.
export function markNotFound(reason) {
  const prev = getState();
  current = freeze({ ...prev, notFound: true, reason: String(reason) });
  notify(current, prev);
  return current;
}

// --- the checks that need the tree or the pair ---------------------------------------------------------------------------------

// An `inv` or a `pb` that names no item gives the Not found view (12.19). `tree` is the answer of GET /api/tree (5.9).
// It gives the reason, or null when the names are right.
export function checkItems(state, tree) {
  if (state.inv && !tree.inventories.some((i) => i.name === state.inv)) return `The inventory ${state.inv} does not exist.`;
  if (state.pb && !tree.playbooks.some((p) => p.path === state.pb)) return `The playbook ${state.pb} does not exist.`;
  return null;
}

// A host of `hosts` that is not a targeted host gives the Not found view. `targeted` is the list of host names of the pair (5.10).
export function checkHosts(state, targeted) {
  const bad = (state.hosts || []).find((h) => !targeted.includes(h));
  return bad === undefined ? null : `The host ${bad} does not exist.`;
}

// With no `inv` and no `pb` in the address, the page selects the first inventory and the first playbook in tree order (12.3).
// It gives the patch for the missing parts, or an empty object.
export function fillPair(state, tree) {
  const patch = {};
  if (!state.inv && tree.inventories.length) patch.inv = tree.inventories[0].name;
  if (!state.pb && tree.playbooks.length) patch.pb = tree.playbooks[0].path;
  return patch;
}
