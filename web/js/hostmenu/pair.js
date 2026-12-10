// The pair view of the page (5.10) and what the frame of the page reads from it: the targeted hosts, the state dot, the live run and
// the count of the History badge. One module holds one copy for the whole page. It reads the view again each POLL_MS and after
// each call of refreshPair(). It keeps one request in flight (12.4, 12.24).
//
// The functions for the tabs:
//   getPair()            the copy of the current pair, or null while the first answer has not come
//   onPair(fn)           call fn(copy) after each change of the copy; gives a function that removes the listener
//   refreshPair()        read the pair view and the runs again now (after a write, a start or an end of a run)
//   setPairVars(list)    the typed values of the variables that feed a `hosts:` pattern, as [{name, value}] (12.4). Until the first call for
//                        a pair, the values of the files stand in: the request carries the value that each field shows (10.10)
//   selectedHosts()      the selected hosts of the current state and pair, in inventory order
//   liveRun()            {id} of the live run of the pair, or null

import { api } from "../api.js";
import { reportError } from "../errors.js";
import { coalesce, startPoll, stopPoll } from "../poll.js";
import { session } from "../session.js";
import { checkHosts, getState, markNotFound, onState, setState } from "../state.js";
import { defaultSelection, isLive, namesOf, selectedHosts as pick } from "./model.js";

export const POLL_MS = 3000;
// The runs that the badge counts: 5 pages at most. A pair with more runs shows a count with a plus sign.
const RUN_PAGES = 5;

const listeners = new Set();
let cur = null; // the copy: { inv, pb, data, runs, runsCapped, liveId }
let wanted = { inv: null, pb: null };
let vars = [];
let varsTyped = false; // true after setPairVars: the list is then the typed values, and the values of the files do not stand in
let started = false;
let failing = false;
let runsKey = "";
let sentHosts = ""; // the selection that the last request carried, as JSON: "null" for the request with no `hosts`
let sentVars = ""; // the `vars` that the last request carried, as JSON

const keyOf = (s) => `${s.inv}\n${s.pb}`;
const active = (s) => !s.notFound && !s.page && !!s.inv && !!s.pb;

function notify() {
  const copy = cur;
  for (const fn of [...listeners]) fn(copy);
}

export function getPair() {
  return cur && cur.data ? cur : null;
}

export function onPair(fn) {
  listeners.add(fn);
  return () => listeners.delete(fn);
}

export function selectedHosts() {
  const pair = getPair();
  return pair ? pick(getState(), pair.data.targeted) : [];
}

export function liveRun() {
  return cur && cur.data && isLive(cur.data.state) && cur.liveId ? { id: cur.liveId } : null;
}

export function setPairVars(list) {
  vars = Array.isArray(list) ? list.map((v) => ({ name: v.name, value: v.value })) : [];
  varsTyped = true;
  return refreshPair();
}

const hasValue = (value) => !(value === null || value === undefined || value === "" || (Array.isArray(value) && value.length === 0));

// The `vars` that the request carries (5.10, 10.10): only the names that feed a `hosts:` pattern, so the first request of a pair has none.
// The server reads the values from the request, not from the files. Before the page has typed values, each field shows the value
// of its file, so the request carries that value too: the chip and the Run tab then agree.
function feedVars() {
  const feeds = cur && cur.data ? new Set(cur.data.hosts_vars) : null;
  if (!feeds) return [];
  if (varsTyped) return vars.filter((v) => feeds.has(v.name));
  return cur.data.variables.filter((row) => feeds.has(row.name) && hasValue(row.value)).map((row) => ({ name: row.name, value: row.value }));
}

// The selection that the request carries (5.10): a list, or none when all targeted hosts are selected. The first request of a pair
// carries none: the answer tells the targeted hosts, and a name of the address that is not one of them gives the Not found view (12.19).
function selection() {
  if (!cur || !cur.data) return null;
  const st = getState();
  if (st.sel === "none") return [];
  if (!st.hosts) return null;
  // All targeted hosts selected is the same as no list: the request is the same, and no second request is needed.
  const names = namesOf(cur.data.targeted);
  return st.hosts.length === names.length && names.every((n) => st.hosts.includes(n)) ? null : st.hosts;
}

function body() {
  const out = { inventory: wanted.inv, playbook: wanted.pb };
  const hosts = selection();
  if (hosts) out.hosts = hosts;
  sentHosts = JSON.stringify(hosts);
  const list = feedVars();
  if (list.length) out.vars = list;
  sentVars = JSON.stringify(list);
  return out;
}

// After an answer: the selection follows the targeted hosts (12.4). The first answer for a pair checks the `hosts` of the address.
function reconcile(first, targeted) {
  const state = getState();
  const names = namesOf(targeted);
  if (first && state.hosts) {
    const reason = checkHosts(state, names);
    if (reason) {
      markNotFound(reason);
      return false;
    }
  }
  // No targeted host: the selection stays as it is. It applies again when a host is targeted again.
  if (!names.length) return true;
  if (state.hosts) {
    const kept = names.filter((n) => state.hosts.includes(n));
    if (kept.length !== state.hosts.length) setState({ hosts: kept.length ? kept : defaultSelection(targeted) });
  } else if (state.sel !== "none") {
    const picked = defaultSelection(targeted);
    if (picked.length) setState({ hosts: picked });
  }
  return true;
}

async function fetchRuns(pairKey) {
  if (!session().runner.enabled) return;
  const items = [];
  let capped = false;
  let after;
  for (let page = 0; page < RUN_PAGES; page += 1) {
    const answer = await api.get("api/runs", { inventory: wanted.inv, playbook: wanted.pb, after });
    items.push(...answer.items);
    if (!answer.next) break;
    after = answer.next;
    if (page === RUN_PAGES - 1) capped = true;
  }
  if (!cur || keyOf(wanted) !== pairKey) return;
  const liveId = items.length && isLive(items[0].status) ? items[0].id : null;
  cur = { ...cur, runs: items, runsCapped: capped, liveId };
  notify();
}

const load = coalesce(async (pairKey, first) => {
  if (keyOf(wanted) !== pairKey) return;
  let data;
  try {
    data = await api.post("api/pair", body());
  } catch (error) {
    if (keyOf(wanted) !== pairKey) return;
    // A poll that keeps failing shows its toast one time, not at each poll.
    if (!failing || first) {
      const plan = reportError(error, { load: first });
      if (plan.notFound) markNotFound("The pair does not exist.");
    }
    failing = true;
    return;
  }
  failing = false;
  if (keyOf(wanted) !== pairKey) return;
  const isFirst = !cur || !cur.data;
  const changed = !cur || !cur.data || JSON.stringify(cur.data) !== JSON.stringify(data);
  const stateChanged = !cur || !cur.data || cur.data.state !== data.state;
  if (isFirst && !reconcile(true, data.targeted)) return;
  if (!isFirst && changed) reconcile(false, data.targeted);
  const sent = sentHosts;
  const sentV = sentVars;
  cur = { ...(cur || { runs: [], runsCapped: false, liveId: null }), inv: wanted.inv, pb: wanted.pb, data };
  if (changed) notify();
  // The selection changed while the request ran, or the first answer made it: the answer must follow the selection (the files that
  // the pair uses depend on it). One more request reads it.
  // The same holds for the values of the `hosts:` patterns: the first answer tells which names feed a pattern (10.10).
  if (JSON.stringify(selection()) !== sent || JSON.stringify(feedVars()) !== sentV) Promise.resolve().then(() => load(pairKey, false));
  if (isFirst || stateChanged || runsKey !== pairKey) {
    runsKey = pairKey;
    try {
      await fetchRuns(pairKey);
    } catch (error) {
      if (keyOf(wanted) === pairKey && !failing) {
        failing = true;
        reportError(error, {});
      }
    }
  }
});

// Read the pair view and the runs again now.
export function refreshPair() {
  if (!active(getState()) || !wanted.inv) return Promise.resolve();
  runsKey = "";
  return load(keyOf(wanted), false);
}

function stop() {
  stopPoll("pair");
}

function begin(state) {
  wanted = { inv: state.inv, pb: state.pb };
  cur = null;
  vars = [];
  varsTyped = false;
  runsKey = "";
  failing = false;
  const pairKey = keyOf(wanted);
  startPoll("pair", () => load(pairKey, false), { intervalMs: POLL_MS, immediate: false });
  load(pairKey, true);
  notify();
}

// Start to follow the state of the page. mountHeader calls it one time.
export function startPairWatch() {
  if (started) return;
  started = true;
  onState((next, prev) => {
    const was = active(prev);
    const now = active(next);
    if (now && (!was || next.inv !== prev.inv || next.pb !== prev.pb)) {
      begin(next);
    } else if (now && JSON.stringify([next.hosts, next.sel]) !== JSON.stringify([prev.hosts, prev.sel])) {
      // A change of the selection reads the pair again (5.10). The runs stay as they are.
      load(keyOf(wanted), false);
    } else if (!now && was) {
      stop();
      wanted = { inv: null, pb: null };
      cur = null;
      notify();
    }
  });
  const state = getState();
  if (active(state)) begin(state);
}
