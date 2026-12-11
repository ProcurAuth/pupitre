// The block `Ansible options` of the Run tab (12.7). It shows the options in effect for the inventory (5.13, 10.17), as cards by section.
//
//   const block = createOptionsBlock(node, { model, onChange })
//   block.load()       read the options again (after a change of the hosts or of a write)
//   block.destroy()

import { ApiError, api } from "../api.js";
import { reportError } from "../errors.js";
import { el, ic, ico } from "../kit.js";
import { readOnly, session } from "../session.js";
import { getState, setState } from "../state.js";
import { toast } from "../toast.js";
import { infoButton, popover, tip } from "../ui.js";
import { patchValue } from "../run/write.js";

const HOST_CARD = "host connection";
const BIG = 24;

// The controls of the block stay for the life of the page, like the filter of a list.
const O = { secs: [], unset: false, edit: false, q: "" };

// The kind of a value from the type name that ansible-core gives (5.13). The names `integer` and `int`, `boolean` and `bool` both occur.
export const kindOf = (type) => (/^bool/i.test(type || "") ? "b" : /^(int|float|num)/i.test(type || "") ? "n" : /list/i.test(type || "") ? "l" : "t");

// The text of a value, in its look: a boolean is blue, a number is green, a list is chips (12.7).
function valueNode(row) {
  const v = String(row.value === null || row.value === undefined ? "" : row.value);
  const kind = kindOf(row.type);
  const box = el("span", `oval${row.set || row.forced ? "" : " odef"}`);
  if (kind === "b") box.appendChild(el("span", "val--b", v));
  else if (kind === "n") box.appendChild(el("span", "val--n", v));
  else if (kind === "l" && !row.choices) {
    if (v === "") box.appendChild(el("span", "val--e", "[]"));
    else for (const x of v.split(/,\s*/)) box.appendChild(el("span", "vchip", x));
  } else box.appendChild(document.createTextNode(v));
  return box;
}

function fileLink(label, path, line, cls) {
  const b = el("button", `lnk mono ${cls || ""}`.trim(), { type: "button", title: `Open ${path}${line ? ` at line ${line}` : ""}` }, label);
  b.addEventListener("click", () => setState({ tab: "details", file: { path, line: line || 0 } }));
  return b;
}

// One row of the menu of sections: a check box, the name and the count (12.7).
function sectionItem(label, meta, { checked = false, current = false, all = false }) {
  const item = el("button", `menu__item${current ? " is-current" : ""}${checked ? " is-checked" : ""}`, { type: "button", role: all ? "menuitem" : "menuitemcheckbox", tabindex: "-1" });
  if (!all) item.setAttribute("aria-checked", checked ? "true" : "false");
  const box = el("span", `cbx${all ? " cbx--all" : ""}`, { "aria-hidden": "true" });
  box.appendChild(ico("h-check"));
  item.append(box, el("span", "menu__text", label), el("span", "menu__meta", meta));
  return item;
}

export function createOptionsBlock(node, { model, onChange }) {
  const sec = el("section", "optsec", { "aria-label": "Ansible options", "data-open": "0" });
  node.appendChild(sec);
  let data = null;
  let destroyed = false;
  let unsetSw = null;
  let editSw = null;

  const open = () => sec.getAttribute("data-open") === "1";

  function sections() {
    const by = new Map();
    for (const row of data.options) {
      if (!by.has(row.section)) by.set(row.section, []);
      by.get(row.section).push(row);
    }
    const out = [...by].map(([name, rows]) => ({ name, rows }));
    if (data.connection.length) out.unshift({ name: HOST_CARD, rows: [], hosts: data.connection });
    return out;
  }

  const effective = (row) => row.in_effect === true || row.set === true || row.forced === true;

  async function writeOption(row, field, value) {
    const forks = row.key === "forks" && row.section === "defaults";
    if (forks) {
      const limit = session().runner.forks;
      if (!/^\d+$/.test(value.trim()) || Number(value) > limit) {
        field.classList.add("is-req");
        field.setAttribute("aria-invalid", "true");
        field.title = `Use a whole number from 1 to ${limit}.`;
        return;
      }
    }
    field.classList.remove("is-req");
    field.removeAttribute("aria-invalid");
    field.removeAttribute("title");
    try {
      await patchValue("ansible.cfg", { cfg: { section: row.section, key: row.key } }, value, row.source === "file" ? row.value : undefined);
    } catch (error) {
      if (!(error instanceof ApiError)) throw error;
      reportError(error);
      field.classList.add("is-req");
      field.setAttribute("aria-invalid", "true");
      field.title = error.message || "The value was not written.";
      return;
    }
    toast("written to ansible.cfg");
    await load();
    if (onChange) onChange();
  }

  function rowNode(row, shown) {
    const r = el("div", `orow${shown ? "" : " is-hidden"}`, { "data-set": row.source === "file" ? "1" : "0", "data-eff": effective(row) ? "1" : "0", "data-cfgid": `${row.section}:${row.key}` });
    const k = el("div", "ocell-k");
    const kk = el("span", "okk");
    kk.appendChild(el("span", "okey mono", { title: row.key }, row.key));
    if (row.meaning) kk.appendChild(infoButton(row.key, row.meaning));
    if (row.forced) {
      const lock = el("span", "oi oi--fix", { tabindex: "0", role: "img", "aria-label": `Fixed by Pupitre: ${row.key}` });
      lock.appendChild(ic("i-lock"));
      tip(lock, `Fixed by Pupitre. ${row.why || ""}`.trim());
      kk.appendChild(lock);
    }
    k.appendChild(kk);
    r.appendChild(k);
    const v = el("div", "ocell-v", { title: String(row.value ?? "") });
    v.appendChild(valueNode(row));
    // Edit gives a field only to an option that the folder ansible.cfg can set and that Pupitre does not force (12.7, 10.17).
    if (row.permitted === true && !row.forced) {
      r.setAttribute("data-edit", "");
      const cur = String(row.value ?? "");
      let field;
      if (kindOf(row.type) === "b" || row.choices) {
        field = el("select", "input mono oed", { "aria-label": row.key });
        const opts = row.choices ? row.choices.slice() : /^[A-Z]/.test(cur) ? ["True", "False"] : ["true", "false"];
        if (!opts.includes(cur)) opts.unshift(cur);
        for (const o of opts) {
          const opt = el("option", null, o);
          opt.selected = o === cur;
          field.appendChild(opt);
        }
      } else {
        field = el("input", "input mono oed", { type: "text", "aria-label": row.key, spellcheck: "false" });
        field.value = cur;
        if (kindOf(row.type) === "l") field.placeholder = "[]";
        field.addEventListener("keydown", (event) => {
          if (event.key === "Enter") field.blur();
        });
      }
      field.addEventListener("change", () => {
        if (field.value === cur) return;
        writeOption(row, field, field.value);
      });
      v.appendChild(field);
    }
    if (row.forced) {
      const src = el("span", "osrc muted", { title: row.why || "" });
      src.append(ic("i-lock"), document.createTextNode("Pupitre"));
      v.appendChild(src);
    } else if (row.source === "file" && row.file) v.appendChild(fileLink(`${row.file}:${row.line}`, row.file, row.line, "osrc"));
    else v.appendChild(el("span", "osrc muted", "default"));
    r.appendChild(v);
    return r;
  }

  function connectionRow(c) {
    const r = el("div", "orow", { "data-set": "0", "data-eff": "1", "data-conn": c.host, "data-q": `${c.host} user key`.toLowerCase() });
    const k = el("div", "ocell-k");
    const kk = el("span", "okk");
    kk.appendChild(el("span", "okey mono", { title: c.host }, c.host));
    k.appendChild(kk);
    r.appendChild(k);
    const v = el("div", "ocell-v");
    const val = el("span", "oval");
    val.append(el("span", "muted", "user"), document.createTextNode(` ${c.user || "none"}`));
    v.appendChild(val);
    // The label drops the folder of the inventory, so that it fits a narrow window. The title keeps the full path.
    if (c.user_source) v.appendChild(fileLink(`${c.user_source.file.replace(/^inventories\/[^/]+\//, "")}:${c.user_source.line}`, c.user_source.file, c.user_source.line, "osrc"));
    v.appendChild(el("span", "osrc muted", "key of the run"));
    r.appendChild(v);
    return r;
  }

  function render() {
    sec.replaceChildren();
    if (!data) return;
    const secs = sections();
    O.secs = O.secs.filter((n) => secs.some((s) => s.name === n));
    const nSet = data.options.filter(effective).length;
    // The count is the number of options that show with Unset off (12.7). The switch does not change it.
    const count = nSet;

    const bar = el("div", "optbar");
    const title = el("div", "optbar__title");
    const h2 = el("h2", "sec");
    const toggle = el("button", "otoggle", { type: "button", id: "otoggle", "aria-expanded": open() ? "true" : "false", "aria-controls": "opts" });
    toggle.appendChild(ico("i-chev-down"));
    const gt = el("span", "ogt ogt--title");
    gt.append(el("span", null, "Ansible options"), el("span", "og og--hv", { title: `${count} options` }, String(count)));
    toggle.appendChild(gt);
    h2.appendChild(toggle);
    title.appendChild(h2);
    bar.appendChild(title);
    title.addEventListener("click", () => setOpen(!open()));

    const ctl = el("div", "optbar__ctl", { id: "octl" });
    const search = el("label", "search");
    search.appendChild(ico("h-search"));
    const filter = el("input", null, { type: "search", id: "oflt", placeholder: "Filter options", "aria-label": "Filter Ansible options" });
    filter.value = O.q;
    search.appendChild(filter);
    const label = O.secs.length === 0 ? "All sections" : O.secs.length === 1 ? O.secs[0] : `${O.secs.length} sections`;
    const secBtn = el("button", "selector optsel", { type: "button", id: "sec-btn", "aria-haspopup": "menu", "aria-expanded": "false", title: "Sections" });
    secBtn.append(ico("h-folder"), el("span", "selector__text", label), ico("h-chevron-down"));
    const sw = (text, on, attr, change) => {
      const lab = el("label", "check tgl");
      const input = el("input", "toggle", { type: "checkbox", role: "switch", [attr]: "" });
      input.checked = on;
      input.setAttribute("aria-checked", on ? "true" : "false");
      input.addEventListener("change", () => {
        input.setAttribute("aria-checked", input.checked ? "true" : "false");
        change(input.checked);
      });
      lab.append(el("span", null, text), input);
      return [lab, input];
    };
    let unsetLab;
    let editLab;
    [unsetLab, unsetSw] = sw("Unset", O.unset, "data-unset-switch", (on) => {
      O.unset = on;
      setState({ opts: on ? "unset" : "open" });
      render();
    });
    // With a read-only store the block has no switch `Edit` and the mode stays off (12.3, 12.7).
    if (readOnly()) {
      O.edit = false;
    } else {
      [editLab, editSw] = sw("Edit", O.edit, "data-edit-switch", (on) => {
        O.edit = on;
        render();
      });
    }
    const openCfg = el("button", "lnk mono oopen", { type: "button", "data-open-cfg": "" }, "Open ansible.cfg");
    openCfg.addEventListener("click", () => setState({ tab: "details", file: { path: "ansible.cfg", line: 0 } }));
    ctl.append(search, secBtn, unsetLab, el("span", "spacer"), ...(editLab ? [editLab] : []), openCfg);
    bar.appendChild(ctl);
    sec.appendChild(bar);

    const q = O.q.trim().toLowerCase();
    const opts = el("div", "opts", { id: "opts" });
    let any = false;
    for (const s of secs) {
      const picked = O.secs.length === 0 || O.secs.includes(s.name);
      const grp = el("div", "ogrp", { "data-sec": s.name, "data-open": "1" });
      const head = el("div", "area__head ogrp__head");
      const ogt = el("span", "ogt");
      const inEff = s.hosts ? s.hosts.length : s.rows.filter(effective).length;
      ogt.append(el("span", "mono", s.name), el("span", "og og--hv", { title: `${inEff} options in effect` }, String(inEff)));
      head.appendChild(ogt);
      grp.appendChild(head);
      const body = el("div", "area__body");
      let shown = 0;
      if (s.hosts) {
        for (const c of s.hosts) {
          if (!picked || (q && !`${c.host}`.toLowerCase().includes(q))) continue;
          body.appendChild(connectionRow(c));
          shown++;
        }
        const ssh = model.pair ? model.pair.targeted.filter((t) => model.selected().includes(t.host) && t.connection === "ssh").length : s.hosts.length;
        if (picked && !q && ssh > s.hosts.length) body.appendChild(el("div", "onote onote--more", `+ ${ssh - s.hosts.length} more hosts`));
      } else {
        for (const row of s.rows) {
          const text = `${row.key} ${row.section} ${row.meaning || ""} ${row.set ? "set" : ""}`.toLowerCase();
          const ok = picked && (q ? text.includes(q) : O.unset || effective(row));
          if (!ok) continue;
          body.appendChild(rowNode(row, true));
          shown++;
        }
        if (picked && !q && !O.unset && inEff === 0 && O.secs.length > 0) body.appendChild(el("div", "onote", "No option in effect. Turn on Unset to see the others."));
      }
      grp.appendChild(body);
      if (shown > BIG) grp.classList.add("is-big");
      if (!picked || (shown === 0 && !body.querySelector(".onote"))) grp.classList.add("is-hidden");
      else any = true;
      if (!s.hosts && body.firstChild && body.firstChild.getAttribute && body.firstChild.getAttribute("data-set") === "1") grp.classList.add("rail-top");
      opts.appendChild(grp);
    }
    sec.appendChild(opts);
    const none = el("div", "muted", { id: "empty-opts" }, "No option matches.");
    none.hidden = any;
    sec.appendChild(none);
    sec.classList.toggle("is-edit", O.edit);
    sec.setAttribute("data-open", open() ? "1" : "0");

    filter.addEventListener("input", () => {
      O.q = filter.value;
      const pos = filter.selectionStart;
      render();
      const again = sec.querySelector("#oflt");
      if (again) {
        again.focus();
        again.setSelectionRange(pos, pos);
      }
    });
    secBtn.addEventListener("click", () => {
      popover(secBtn, "menu menu--joined menu--multi", (box) => {
        box.setAttribute("aria-label", "Sections");
        const total = secs.reduce((n, s) => n + (s.hosts ? 0 : s.rows.length), 0);
        const all = sectionItem("All sections", String(total), { all: true, current: O.secs.length === 0 });
        all.setAttribute("data-sec-all", "");
        all.addEventListener("click", () => {
          O.secs = [];
          render();
        });
        box.appendChild(all);
        for (const s of secs) {
          const item = sectionItem(s.name, String(s.hosts ? s.hosts.length : s.rows.length), { checked: O.secs.includes(s.name) });
          item.setAttribute("data-sec-k", s.name);
          item.addEventListener("click", () => {
            O.secs = O.secs.includes(s.name) ? O.secs.filter((n) => n !== s.name) : [...O.secs, s.name];
            render();
          });
          box.appendChild(item);
        }
      }, { joined: true });
    });
  }

  function setOpen(on) {
    sec.setAttribute("data-open", on ? "1" : "0");
    const t = sec.querySelector("#otoggle");
    if (t) t.setAttribute("aria-expanded", on ? "true" : "false");
    setState({ opts: on ? (O.unset ? "unset" : "open") : null });
    if (on && !data) load();
  }

  async function load() {
    const hosts = model.selected();
    const query = { inventory: model.inv, playbook: model.pb };
    if (hosts.length) query.hosts = hosts;
    try {
      const answer = await api.get("api/options", query);
      if (destroyed) return;
      data = answer;
      render();
    } catch (error) {
      if (!(error instanceof ApiError)) throw error;
      reportError(error);
    }
  }

  const state = getState();
  if (state.opts) {
    O.unset = state.opts === "unset";
    sec.setAttribute("data-open", "1");
  }
  return {
    load,
    destroy() {
      destroyed = true;
      sec.remove();
    },
  };
}
