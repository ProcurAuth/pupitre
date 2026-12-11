// The Hosts tab (12.13): the host variables that the playbook uses, for the selected hosts. The data come from GET /api/matrix (5.12).
// The sub-tabs are `All` and one tab for each selected host. `All` shows the matrix, one column for each host. A host tab shows the
// same rows with one column. A cell write goes to the target of 10.14 (PATCH /api/files, 5.16).

import { ApiError, api } from "../api.js";
import { reportError } from "../errors.js";
import { getPair, onPair, selectedHosts } from "../hostmenu/pair.js";
import { clear, el, ic } from "../kit.js";
import { readOnly } from "../session.js";
import { getState, onState, setState } from "../state.js";
import { toast } from "../toast.js";
import { infoButton, popover, closePopover } from "../ui.js";
import { getTree, refreshTree } from "../selector/tree.js";
import { patchValue } from "../run/write.js";
import { chipText, differing, dotOf, stateWord, parseCell, playMark, precedenceLayers, readOnlyType, sectionLink, showCell, summaryText, tabSplit, writeTarget } from "./model.js";
import { hasMarker } from "../run/model.js";

// The controls stay for the life of the page, like the filter of a list.
const S = { query: "", differs: false };
let teardown = null;

// A state dot with its word (12.21).
function dotNode(state) {
  const word = stateWord(state);
  return el("span", `dot ${dotOf(state)}`, { role: "img", title: word, "aria-label": word });
}

function openDetails(path, line) {
  setState({ tab: "details", file: { path, line: line || 0 } });
}

export function mountHosts(node) {
  if (teardown) teardown();
  let matrix = null;
  let matrixKey = "";
  let dead = false;
  let body = null;
  let strip = null;
  let summary = null;
  let applyFilters = () => {};
  let loadSeq = 0;

  const inv = () => getState().inv;
  const current = () => {
    const state = getState();
    const hosts = selectedHosts();
    return state.host && hosts.includes(state.host) ? state.host : "all";
  };
  const hostState = (host) => {
    const pair = getPair();
    const found = pair && pair.data.targeted.find((t) => t.host === host);
    return found ? found.state : null;
  };

  function stop() {
    dead = true;
    offPair();
    offState();
    closePopover();
    teardown = null;
  }
  teardown = stop;

  // --- the data ---------------------------------------------------------------------------------------------------------------------

  async function load() {
    const hosts = selectedHosts();
    const state = getState();
    if (!hosts.length) {
      matrix = null;
      matrixKey = "";
      return;
    }
    const key = `${state.inv}\n${state.pb}\n${hosts.join(",")}`;
    if (key === matrixKey && matrix) return;
    const seq = (loadSeq += 1);
    let answer;
    try {
      answer = await api.get("api/matrix", { inventory: state.inv, playbook: state.pb, hosts: hosts.join(",") });
    } catch (error) {
      if (!(error instanceof ApiError)) throw error;
      reportError(error, { load: !matrix });
      return;
    }
    if (dead || seq !== loadSeq) return;
    matrix = answer;
    matrixKey = key;
  }

  // --- the strip --------------------------------------------------------------------------------------------------------------------

  function paintStrip() {
    // A repaint keeps the focus on the tab that had it.
    const focused = strip.contains(document.activeElement) && document.activeElement.getAttribute("data-host");
    clear(strip);
    const hosts = selectedHosts();
    const now = current();
    const tab = (id, label, host) => {
      const b = el("button", "v18-t1", { type: "button", role: "tab", "data-host": id, "aria-selected": now === id ? "true" : "false", tabindex: now === id ? "0" : "-1" });
      if (host) b.append(dotNode(hostState(host)), el("span", "mono", label));
      else b.appendChild(el("span", null, label));
      b.addEventListener("click", () => {
        setState({ host: id === "all" ? null : id });
        paintAll();
      });
      // Only the active tab is in the tab order. The arrow keys move the focus and open the tab (12.21).
      b.addEventListener("keydown", (event) => {
        const tabs = [...strip.querySelectorAll('[role="tab"]')];
        const at = tabs.indexOf(b);
        let to = -1;
        if (event.key === "ArrowRight") to = (at + 1) % tabs.length;
        else if (event.key === "ArrowLeft") to = (at + tabs.length - 1) % tabs.length;
        else if (event.key === "Home") to = 0;
        else if (event.key === "End") to = tabs.length - 1;
        if (to < 0) return;
        event.preventDefault();
        const next = tabs[to].getAttribute("data-host");
        setState({ host: next === "all" ? null : next });
        paintAll();
        const again = strip.querySelector(`[role="tab"][data-host="${next}"]`);
        if (again) again.focus();
      });
      return b;
    };
    strip.appendChild(tab("all", "All", null));
    const { shown, rest } = tabSplit(hosts, now === "all" ? null : now);
    for (const h of shown) strip.appendChild(tab(h, h, h));
    if (rest.length) {
      const more = el("button", "v18-t1", { type: "button", "aria-haspopup": "listbox", "aria-expanded": "false", "aria-label": `${rest.length} more hosts` }, `+${rest.length}`);
      more.addEventListener("click", () => {
        popover(more, "w-sm", (box) => {
          const list = el("div", "pop__l", { role: "listbox" });
          for (const h of rest) {
            const b = el("button", "mi", { type: "button", role: "option" });
            b.append(dotNode(hostState(h)), el("span", "n mono", h));
            b.addEventListener("click", () => {
              closePopover();
              setState({ host: h });
              paintAll();
            });
            list.appendChild(b);
          }
          box.appendChild(list);
        });
      });
      strip.appendChild(more);
    }
    if (focused) {
      const again = strip.querySelector(`[role="tab"][data-host="${focused}"]`);
      if (again) again.focus();
    }
  }

  // --- the cells --------------------------------------------------------------------------------------------------------------------

  // A field for a cell. `after` runs after the shown value changes or a write ends.
  function cellField(row, host, cell, after) {
    const f = el("input", "fld mx__f", { type: "text", spellcheck: "false", autocomplete: "off", "aria-label": `${row.name} on ${host}` });
    if (row.hidden) {
      f.value = "hidden";
      f.readOnly = true;
      f.classList.add("is-hid");
      return f;
    }
    f.value = cell ? showCell(row.type, cell.value) : "";
    if (!cell || cell.value === null || cell.value === undefined) f.placeholder = "not set";
    // A cell is read-only for a type with no typed field (12.13), and with a read-only store (12.3).
    if (readOnlyType(row.type) || readOnly()) {
      f.readOnly = true;
      return f;
    }
    if (row.type === "integer") f.inputMode = "numeric";
    let known = cell ? cell.value : undefined;
    let known_cell = cell;
    f.addEventListener("input", () => {
      f.classList.remove("is-req");
      f.removeAttribute("aria-invalid");
      f.removeAttribute("title");
      after();
    });
    f.addEventListener("keydown", (event) => {
      if (event.key === "Enter") f.blur();
    });
    f.addEventListener("change", async () => {
      const parsed = parseCell(row.type, f.value);
      let error = parsed.error || null;
      if (!error && hasMarker(parsed.value)) error = "A value with a template marker is not permitted.";
      if (error) {
        f.classList.add("is-req");
        f.setAttribute("aria-invalid", "true");
        f.title = error;
        return;
      }
      const tree = getTree() || (await refreshTree());
      const target = writeTarget(tree.volume.inventories_dir, inv(), host, row.name, known_cell);
      const expected = target.path === (known_cell && known_cell.file) ? known : undefined;
      try {
        // A write to a file that does not exist makes the file (2.13).
        await patchValue(target.path, target.form, parsed.value, expected);
      } catch (error3) {
        if (!(error3 instanceof ApiError)) throw error3;
        const plan = reportError(error3);
        if (plan.readOnly) f.readOnly = true;
        f.classList.add("is-req");
        f.setAttribute("aria-invalid", "true");
        f.title = error3.message || "The value was not written.";
        after();
        return;
      }
      known = parsed.value;
      known_cell = { ...(known_cell || {}), file: target.path, value: parsed.value, layer: "host_vars" };
      toast(`written to ${target.path}`);
      after();
      // The layer of the value, the chips and the marks can change: the page reads the matrix again.
      matrixKey = "";
      await load();
      if (!dead) paintAll();
    });
    return f;
  }

  function nameCell(row, firstCell) {
    const cell = el("div", "mx__n");
    let a;
    if (firstCell && firstCell.file) {
      a = el("button", "vr__a mono", { type: "button", title: "Open in Details" });
      a.append(el("span", null, row.name), ic("i-link"));
      a.addEventListener("click", () => openDetails(firstCell.file, firstCell.line));
    } else {
      a = el("span", "vr__a vr__a--off mono");
      a.appendChild(el("span", null, row.name));
    }
    cell.appendChild(a);
    if (row.description) cell.appendChild(infoButton(row.name, row.description));
    return cell;
  }

  // The chip of the layer, and the mark `play` when a layer of the play also defines the variable (12.13). A cell with the mark has
  // both in one row.
  function originChip(row, cell) {
    const text = chipText(cell || {}, row.hidden);
    const kind = text === "overrides" ? " og--warn" : /^host_vars(\/|$)/.test(text) ? " og--host" : "";
    const chip = el("span", `og${kind}`, text);
    chip.title = text === "overrides" ? "host_vars value over a role default" : cell && cell.file ? `${cell.file}${cell.line ? `:${cell.line}` : ""}` : "";
    const mark = playMark(cell);
    if (!mark) return chip;
    const play = el("span", "og og--play", mark.text);
    play.title = mark.title;
    const both = el("div", "mx__og");
    both.style.display = "flex";
    both.style.flexWrap = "wrap";
    both.style.gap = "4px";
    both.append(chip, play);
    return both;
  }

  // --- the All view -----------------------------------------------------------------------------------------------------------------

  function allToolbar(wrap) {
    const bar = el("div", "vfrow");
    const query = el("input", "fld vfbar__q", { type: "search", placeholder: "Filter variables", "aria-label": "Filter variables", spellcheck: "false", autocomplete: "off" });
    query.value = S.query;
    const label = el("label", "vfsw");
    const sw = el("button", "sw", { type: "button", role: "switch", "aria-checked": S.differs ? "true" : "false", "data-vf-differs": "", id: "vf-differs", "aria-labelledby": "vf-differs-l" });
    const text = el("span", "vfsw__t", { id: "vf-differs-l" }, "Differs between hosts");
    const badge = el("span", "badge", "0");
    label.append(sw, text, badge);
    sw.addEventListener("click", () => {
      S.differs = !S.differs;
      sw.setAttribute("aria-checked", S.differs ? "true" : "false");
      applyFilters();
    });
    query.addEventListener("input", () => {
      S.query = query.value.trim().toLowerCase();
      applyFilters();
    });
    const prec = el("div", "vfprec");
    prec.appendChild(document.createTextNode("Weakest to strongest: "));
    precedenceLayers(matrix).forEach((layer, i) => {
      if (i) prec.append(document.createTextNode(" "), el("span", "muted", "<"), document.createTextNode(" "));
      prec.appendChild(el("span", `og${layer.key === "host_vars" ? " og--host" : ""}`, layer.label));
    });
    prec.appendChild(document.createTextNode(". Last one wins."));
    summary = el("div", "muted vfsum", { id: "mx-sum" });
    bar.append(query, label, prec, summary);
    wrap.appendChild(bar);
    return { badge };
  }

  function buildMatrix() {
    const hosts = matrix.hosts;
    const wrap = el("div", "mx");
    const inner = el("div", "mx__in");
    inner.style.setProperty("--n", String(hosts.length));
    const head = el("div", "mx__r mx__h");
    head.appendChild(el("span", "mx__n", "Variable"));
    for (const h of hosts) {
      const c = el("span", "mx__c mx__ch");
      c.append(dotNode(hostState(h)), el("span", "mono", h));
      head.appendChild(c);
    }
    inner.appendChild(head);
    const rows = [];
    let secNodes = [];
    const tally = () => {
      for (const s of secNodes) {
        const differ = s.rows.filter((r) => r.differs).length;
        s.bad.textContent = `${differ} differ`;
        s.bad.hidden = !differ;
        s.eq.textContent = `${s.rows.length - differ} equal`;
        s.eq.hidden = s.rows.length - differ === 0;
      }
      if (summary) summary.textContent = summaryText(hosts.length, rows.length, rows.filter((r) => r.differs).length);
      applyFilters();
    };
    for (const section of matrix.sections) {
      const head2 = el("div", "mx__s");
      const label = el("span", "mx__sl");
      const bad = el("span", "badge badge--warn");
      const eq = el("span", "badge");
      label.append(el("b", "mono", section.label), bad, eq);
      head2.appendChild(label);
      const target = sectionLink(section, hosts[0]);
      const link = el("button", "lnk mono", { type: "button", title: target ? `Opens ${target}` : null }, section.path);
      if (target) link.addEventListener("click", () => openDetails(target, 0));
      else link.disabled = true;
      head2.appendChild(link);
      inner.appendChild(head2);
      const node = { rows: [], bad, eq };
      secNodes.push(node);
      for (const row of section.rows) {
        const r = el("div", "mx__r");
        const firstCell = hosts.map((h) => row.cells[h]).find(Boolean) || null;
        r.appendChild(nameCell(row, firstCell));
        const entry = { node: r, differs: false, name: row.name, fields: [] };
        for (const h of hosts) {
          const cell = row.cells[h];
          const c = el("div", "mx__c");
          const f = cellField(row, h, cell, () => paintDiff(entry));
          c.append(f, originChip(row, cell));
          r.appendChild(c);
          entry.fields.push({ c, f, secret: !!row.hidden });
        }
        node.rows.push(entry);
        rows.push(entry);
        paintDiff(entry, true);
        inner.appendChild(r);
      }
    }
    function paintDiff(entry, quiet) {
      const flags = differing(entry.fields.map((x) => (x.secret ? null : x.f.value)));
      entry.fields.forEach((x, i) => x.c.classList.toggle("is-diff", flags[i]));
      entry.differs = flags.some(Boolean);
      if (!quiet) tally();
    }
    wrap.appendChild(inner);
    applyFilters = () => {
      let differs = 0;
      for (const r of rows) {
        if (r.differs) differs += 1;
        r.node.hidden = !!((S.query && !r.name.toLowerCase().includes(S.query)) || (S.differs && !r.differs));
      }
      for (const s of inner.querySelectorAll(".mx__s")) {
        let next = s.nextElementSibling;
        let any = false;
        while (next && !next.classList.contains("mx__s")) {
          if (next.classList.contains("mx__r") && !next.hidden) any = true;
          next = next.nextElementSibling;
        }
        s.hidden = !any;
      }
      if (badgeEl) badgeEl.textContent = String(differs);
    };
    tally();
    return wrap;
  }

  let badgeEl = null;

  function paintAll() {
    if (dead) return;
    paintStrip();
    clear(body);
    const hosts = selectedHosts();
    if (!hosts.length) {
      body.appendChild(el("div", "none", "No host selected"));
      return;
    }
    if (!matrix) {
      body.appendChild(el("div", "none", "Loading"));
      return;
    }
    const now = current();
    if (!matrix.sections.length) {
      body.appendChild(el("div", "none", "No host variables"));
      return;
    }
    if (now === "all") {
      summary = null;
      const { badge } = allToolbar(body);
      badgeEl = badge;
      body.appendChild(buildMatrix());
      const wrap = body.querySelector(".mx");
      watchWidth(wrap);
      return;
    }
    badgeEl = null;
    for (const section of matrix.sections) {
      for (const row of section.rows) {
        const cell = row.cells[now];
        const vr = el("div", "vr");
        vr.appendChild(nameCell(row, cell || null));
        const f = cellField(row, now, cell, () => {});
        f.classList.remove("mx__f");
        f.setAttribute("aria-label", row.name);
        vr.appendChild(f);
        body.appendChild(vr);
      }
    }
  }

  // The group rows take the visible width of the matrix. A width of 0 (not laid out yet) is never written.
  function watchWidth(wrap) {
    const inner = wrap.firstChild;
    if (!inner) return;
    const set = () => {
      if (wrap.clientWidth) inner.style.setProperty("--vw", `${wrap.clientWidth}px`);
    };
    set();
    if (typeof ResizeObserver === "function") new ResizeObserver(set).observe(wrap);
  }

  // --- the frame --------------------------------------------------------------------------------------------------------------------

  const bar = el("div", "v18-hbar");
  strip = el("div", "v18-hrow1", { role: "tablist", "aria-label": "Hosts" });
  bar.appendChild(strip);
  body = el("div", "hbody");
  node.append(bar, body);

  async function refresh() {
    if (dead || !node.isConnected) return;
    // The open host tab leaves with its host: the page goes back to `All`.
    const state = getState();
    if (state.host && getPair() && !selectedHosts().includes(state.host)) setState({ host: null });
    await load();
    paintAll();
  }

  const offPair = onPair(() => {
    refresh();
  });
  const offState = onState((next, prev) => {
    if (dead || !node.isConnected || next.tab !== "hosts") return;
    if (next.host !== prev.host || next.sel !== prev.sel || JSON.stringify(next.hosts) !== JSON.stringify(prev.hosts)) refresh();
  });
  if (getPair()) refresh();
  else paintAll();
}
