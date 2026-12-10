// The view of a finished run inside an open History row (12.12): the values that the run had, the terminal of the run, the key
// exchange line and the closed block `Ansible options`. The data come from the run record (5.19) and the output (5.20). A record of
// a finished run does not change, so the page keeps it.

import { ApiError, api } from "../api.js";
import { reportError } from "../errors.js";
import { el, ic, ico } from "../kit.js";
import { currentModel } from "../run/model.js";
import { createTerminal } from "../terminal/view.js";
import { setState } from "../state.js";
import { toast } from "../toast.js";
import { infoButton } from "../ui.js";
import { copyPlan, copyToast, kexParts, optionGroups, recordedRows } from "./model.js";

const cache = new Map(); // run id -> {record, text}

// The record and the whole output of a run. A final run is read one time.
export async function loadRun(id) {
  if (cache.has(id)) return cache.get(id);
  const record = await api.get(`api/runs/${id}`);
  let text = "";
  let length = 0;
  const decoder = new TextDecoder("utf-8");
  for (let more = true; more;) {
    const answer = await api.get(`api/runs/${id}/output`, { offset: length }, undefined, { raw: true });
    const total = Number(answer.headers.get("X-Pupitre-Output-Length"));
    if (answer.bytes.length) {
      text += decoder.decode(answer.bytes, { stream: true });
      length += answer.bytes.length;
    }
    more = answer.bytes.length > 0 && length < total;
  }
  const out = { record, text };
  if (["passed", "failed", "canceled", "lost"].includes(record.status)) cache.set(id, out);
  return out;
}

export function forgetRuns() {
  cache.clear();
}

// A field with the value that the run had: disabled and grey (12.12). A variable with no value shows `not set`.
function valueField(row) {
  let field;
  if (row.hidden) {
    field = el("input", "fld is-hid", { type: "text" });
    field.value = "hidden";
  } else if (row.type === "boolean" && row.value !== null && row.value !== undefined) {
    field = el("button", "sw", { type: "button", role: "switch", "aria-checked": row.value ? "true" : "false" });
  } else {
    field = el("input", "fld", { type: "text" });
    const v = row.value;
    if (v === null || v === undefined) field.placeholder = "not set";
    else field.value = Array.isArray(v) ? v.join(", ") : typeof v === "object" ? JSON.stringify(v) : String(v);
  }
  field.disabled = true;
  if (field.tagName === "INPUT") field.readOnly = true;
  field.setAttribute("aria-label", row.name);
  return field;
}

function varRow(row) {
  const wrap = el("div", `vr vr--ro${row.gone ? " is-gone" : ""}`, { "data-var": row.name });
  const name = el("div", "vr__n");
  let a;
  if (!row.gone && row.file) {
    const target = { path: row.file, line: row.line || 0 };
    a = el("button", "vr__a mono", { type: "button", title: "Open in Details" });
    a.append(el("span", null, row.name), ic("i-link"));
    a.addEventListener("click", () => setState({ tab: "details", file: target }));
  } else {
    a = el("span", "vr__a vr__a--off mono", { title: row.gone ? "No longer in this playbook" : null });
    a.appendChild(el("span", null, row.name));
  }
  name.appendChild(a);
  if (row.description) name.appendChild(infoButton(row.name, row.description));
  wrap.append(name, valueField(row));
  return wrap;
}

const kindOf = (value) => (/^(true|false)$/i.test(value) ? "b" : /^-?\d+(\.\d+)?$/.test(value) ? "n" : "t");

function optionsBlock(record) {
  const groups = optionGroups(record.options);
  const total = (record.options || []).length;
  const id = `fropts-${record.id}`;
  const sec = el("section", "optsec fr19__o", { "aria-label": "Ansible options", "data-open": "0" });
  const bar = el("div", "optbar");
  const title = el("div", "optbar__title");
  const h2 = el("h2", "sec");
  const toggle = el("button", "otoggle", { type: "button", "aria-expanded": "false", "aria-controls": id });
  const label = el("span", "ogt ogt--title");
  label.append(el("span", null, "Ansible options"), el("span", "og og--hv", String(total)));
  toggle.append(ico("i-chev-down"), label);
  h2.appendChild(toggle);
  title.appendChild(h2);
  bar.appendChild(title);
  sec.appendChild(bar);
  const opts = el("div", "opts", { id });
  for (const g of groups) {
    const group = el("div", "ogrp");
    const head = el("div", "area__head ogrp__head");
    const gt = el("span", "ogt");
    gt.append(el("span", "mono", g.name), el("span", "og og--hv", String(g.rows.length)));
    head.appendChild(gt);
    group.appendChild(head);
    const body = el("div", "area__body");
    for (const o of g.rows) {
      const row = el("div", "orow");
      const k = el("div", "ocell-k");
      k.appendChild(el("span", "okk", null, el("span", "okey mono", o.key)));
      const v = el("div", "ocell-v", { title: String(o.value) });
      const text = String(o.value);
      const kind = kindOf(text);
      const val = el("span", "oval");
      if (kind === "b") val.appendChild(el("span", "val--b", text));
      else if (kind === "n") val.appendChild(el("span", "val--n", text));
      else val.appendChild(document.createTextNode(text));
      v.appendChild(val);
      row.append(k, v);
      body.appendChild(row);
    }
    group.appendChild(body);
    opts.appendChild(group);
  }
  sec.appendChild(opts);
  title.addEventListener("click", () => {
    const on = sec.getAttribute("data-open") !== "1";
    sec.setAttribute("data-open", on ? "1" : "0");
    toggle.setAttribute("aria-expanded", on ? "true" : "false");
  });
  return sec;
}

// The line `SSH key exchange: <method> on <hosts>` (12.12). It is absent when the record has no `kex`.
export function kexLine(record) {
  if (!record.kex) return null;
  const parts = kexParts(record.kex);
  if (!parts.length) return null;
  const line = el("div", "fr19__k", { "data-fr-kex": "" });
  line.appendChild(el("span", "fr19__kl", "SSH key exchange: "));
  parts.forEach((p, i) => {
    if (i > 0) line.appendChild(el("span", "fr19__ks", " \u00b7 "));
    const part = el("span", `fr19__kp${p.classical ? " is-classical" : ""}`, { "data-kex": p.method });
    part.appendChild(el("span", "mono", p.method));
    if (p.classical) part.appendChild(document.createTextNode(" (classical)"));
    part.appendChild(document.createTextNode(` on ${p.hosts.join(", ")}${p.more ? ` +${p.more}` : ""}`));
    line.appendChild(part);
  });
  return line;
}

// What `Copy params` does (12.12). It writes nothing: it fills the typed values of the Run tab and opens it.
export function copyParams(rows, record) {
  const plan = copyPlan(rows, record.vars);
  const model = currentModel();
  for (const v of plan.copy) model.setTyped(v.name, v.value, null);
  toast(copyToast(plan.copy.length, plan.skipped));
  setState({ tab: "run" });
  // The changed fields flash when the Run tab shows them.
  const names = plan.copy.filter((v) => JSON.stringify(v.value) !== JSON.stringify((rows.find((r) => r.name === v.name) || {}).value)).map((v) => v.name);
  globalThis.requestAnimationFrame(() => {
    for (const name of names) {
      const field = document.querySelector(`#tab-panel .vr[data-var="${CSS.escape(name)}"] .fld, #tab-panel .vr[data-var="${CSS.escape(name)}"] .sw`);
      if (field) field.classList.add("t-flash");
    }
  });
  return plan;
}

// The box of a finished run. `rows` are the Run variables of the pair (5.10). It fills itself when the record comes.
export function createRunView(run, rows) {
  const box = el("div", "hrun__det fr19", { role: "region", "aria-label": `Run ${run.id}`, "data-fr": run.id });
  let term = null;
  let dead = false;
  loadRun(run.id).then(({ record, text }) => {
    if (dead) return;
    const grid = el("div", "fr19__g");
    const left = el("div", "fr19__l");
    const right = el("div", "fr19__r");
    const list = el("div", "fr19__p");
    const snap = recordedRows(rows, record.vars);
    for (const row of snap) list.appendChild(varRow(row));
    if (!list.firstChild) list.appendChild(el("div", "none", "No variables"));
    left.appendChild(list);
    const cp = el("div", "fr19__cp");
    const button = el("button", "btn", { type: "button", "aria-label": "Copy params", title: "Copy the values of this run to the inputs of the Run tab", "data-fr-copy-params": "" }, "Copy params");
    button.addEventListener("click", () => copyParams(rows, record));
    cp.appendChild(button);
    left.appendChild(cp);
    grid.append(left, right);
    box.appendChild(grid);
    term = createTerminal(right, { mode: "recorded", runId: run.id });
    term.setCommand(record.command || "");
    term.setOutput(text);
    term.setLive(false);
    const kex = kexLine(record);
    if (kex) box.appendChild(kex);
    box.appendChild(optionsBlock(record));
  }).catch((error) => {
    if (dead) return;
    if (error instanceof ApiError) {
      reportError(error, {});
      box.appendChild(el("div", "none", "The run could not be read."));
    } else throw error;
  });
  box.pk = {
    destroy() {
      dead = true;
      if (term) term.destroy();
    },
  };
  return box;
}


