// The model of the Run tab (12.6). One model lives for one pair. It holds the view of the pair (5.10), the values that the user typed,
// the selected hosts and the run that the page shows. The Run tab, the tab row buttons (run/actions.js) and the popups read it.
//
//   const model = currentModel()           the model of the pair in the address (it makes a new one when the pair changes)
//   model.on(fn)                           fn() after each change; it gives a function that removes the listener
//   model.refresh()                        read the pair view again (5.10), one request at a time

import { ApiError, api } from "../api.js";
import { REFUSED_TITLE } from "../hostmenu/model.js";
import { getState } from "../state.js";
import { coalesce } from "../poll.js";
import { LiveRun, findLiveRun } from "./live.js";

const DEFAULT_COUNT = 3;
const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);

// The text of a field for a value, and the value for a text (12.6): a list is written as text, items joined with ", ".
export function showValue(type, value) {
  if (value === null || value === undefined) return "";
  if (type === "list") return value.join(", ");
  return String(value);
}

// The value of a typed text. It gives {value} or {error}. The page never changes a text to make it fit (12.24).
export function parseValue(type, text) {
  if (type === "integer") {
    if (!/^-?\d+$/.test(text.trim())) return { error: "Enter a whole number." };
    const n = Number(text.trim());
    return Number.isSafeInteger(n) ? { value: n } : { error: "Enter a whole number." };
  }
  if (type === "list") return { value: text.split(",").map((x) => x.trim()).filter(Boolean) };
  return { value: text };
}

// A template marker in a typed text is refused before the request (2.13, 12.6).
export const hasMarker = (value) => (typeof value === "string" ? /\{\{|\{%|\{#/.test(value) : Array.isArray(value) && value.some(hasMarker));

export const isEmpty = (value) => value === null || value === undefined || value === "" || (Array.isArray(value) && value.length === 0);

class RunModel {
  constructor(inv, pb) {
    this.inv = inv;
    this.pb = pb;
    this.pair = null;
    this.tree = null;
    this.typed = new Map(); // name -> the typed value
    this.invalid = new Map(); // name -> the error text of a typed text that is not valid
    this.known = new Map(); // name -> the value that the page read in the file (the `expected` of a write)
    this.listeners = new Set();
    this.loading = null;
    this.refresh = coalesce(() => this.load());
    this.run = null; // the LiveRun that the Run tab shows, or null
    this.discovering = false;
  }

  // The run that the page shows (12.10). A new run replaces the old one. The pair view is read again after the end of a run.
  setRun(live) {
    if (this.run === live) return;
    if (this.run) this.run.destroy();
    this.run = live;
    if (live) {
      let wasLive = true;
      live.on(() => {
        const now = live.live;
        if (wasLive && !now && live.record) this.refresh().catch(() => {});
        wasLive = now;
        this.emit();
      });
      live.start();
    }
    this.emit();
  }

  // Find the run to show: the run of the address, else the live run of the pair (12.10).
  async discover() {
    if (this.run || this.discovering) return;
    this.discovering = true;
    try {
      const id = await findLiveRun(this.inv, this.pb);
      if (id && !this.run) this.setRun(new LiveRun(id));
    } catch (error) {
      if (!(error instanceof ApiError)) throw error;
    } finally {
      this.discovering = false;
    }
  }

  // The reason why Check and Apply are off (12.6, 12.7), or "".
  whyOff() {
    if (!this.pair) return "The pair is loading";
    if (!this.pair.targeted.length) return "No host matches the hosts of this playbook";
    if (!this.selected().length) return "Select at least one host";
    if (this.pair.refused_files.length) return REFUSED_TITLE;
    return "";
  }

  on(fn) {
    this.listeners.add(fn);
    return () => this.listeners.delete(fn);
  }

  emit() {
    for (const fn of [...this.listeners]) fn();
  }

  // The selected hosts (12.4): the hosts of the address that the pair targets, or the first three targeted hosts.
  selected() {
    const state = getState();
    const targeted = this.pair ? this.pair.targeted.map((t) => t.host) : [];
    if (state.sel === "none") return [];
    if (state.hosts) {
      const list = state.hosts.filter((h) => targeted.includes(h));
      if (list.length) return list;
    }
    return targeted.slice(0, DEFAULT_COUNT);
  }

  // The variable rows with the value that the page holds now: the typed value, else the value of the file.
  rows() {
    return (this.pair ? this.pair.variables : []).map((row) => ({ ...row, current: this.typed.has(row.name) ? this.typed.get(row.name) : row.value }));
  }

  // The variables of the run request and of the command (4.4, 4.16): in order, with a value, not read-only, not invalid.
  requestVars() {
    const out = [];
    for (const row of this.rows()) {
      if (row.read_only || row.hidden || this.invalid.has(row.name)) continue;
      if (isEmpty(row.current)) continue;
      out.push({ name: row.name, value: row.current });
    }
    return out;
  }

  // The first variable that blocks a run (12.5): a required variable with no value, or a typed text that is not valid.
  firstMissing() {
    for (const row of this.rows()) {
      if (this.invalid.has(row.name)) return row.name;
      if (row.required && !row.read_only && isEmpty(row.current)) return row.name;
    }
    return null;
  }

  inventoryPath() {
    const found = this.tree && this.tree.inventories.find((i) => i.name === this.inv);
    return found ? found.hosts_file : `inventories/${this.inv}/hosts.yml`;
  }

  // The typed values of the names that feed a `hosts:` pattern (12.4).
  hostVars() {
    const names = this.pair ? this.pair.hosts_vars : [];
    return this.rows().filter((r) => names.includes(r.name) && !isEmpty(r.current)).map((r) => ({ name: r.name, value: r.current }));
  }

  async load() {
    if (!this.tree) {
      try {
        this.tree = await api.get("api/tree");
      } catch (error) {
        if (!(error instanceof ApiError)) throw error;
      }
    }
    const first = !this.pair;
    const body = { inventory: this.inv, playbook: this.pb };
    const state = getState();
    if (this.pair) {
      const hosts = this.selected();
      body.hosts = hosts;
      const vars = this.hostVars();
      if (vars.length) body.vars = vars;
    } else if (state.sel === "none") {
      body.hosts = [];
    } else if (state.hosts) {
      body.hosts = state.hosts;
    }
    const pair = await api.post("api/pair", body);
    this.pair = pair;
    for (const row of pair.variables) if (!this.known.has(row.name)) this.known.set(row.name, row.value);
    this.emit();
    // With the default selection, the first answer has no hosts: read it again with the selected hosts for the plays and the batches.
    if (first && !body.hosts) {
      const hosts = this.selected();
      if (hosts.length !== pair.targeted.length || hosts.some((h, i) => h !== pair.targeted[i].host)) return this.load();
    }
    return pair;
  }

  // A typed value that changed (12.6). `error` is the text of a typed value that is not valid.
  setTyped(name, value, error) {
    this.typed.set(name, value);
    if (error) this.invalid.set(name, error);
    else this.invalid.delete(name);
  }

  // The value of a field after a good write: the file holds it now.
  wrote(name, value) {
    this.known.set(name, value);
    const row = this.pair && this.pair.variables.find((r) => r.name === name);
    if (row) row.value = value;
  }

  // The hosts that run now (a live run holds them) from the pair view.
  heldHosts(hosts) {
    return (this.pair ? this.pair.targeted : []).filter((t) => t.held_by && hosts.includes(t.host)).map((t) => t.host);
  }
}

let current = null;

// The model of the pair of the address. A change of the pair makes a new model: the typed values do not follow the pair.
export function currentModel() {
  const state = getState();
  if (!current || current.inv !== state.inv || current.pb !== state.pb) current = new RunModel(state.inv, state.pb);
  return current;
}

// For the tests: forget the model.
export function resetModel() {
  current = null;
}

export { same };
