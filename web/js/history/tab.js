// The History tab (12.12). It lists the runs of the pair that touched a selected host: the timeline, the filters, the list with its
// open row, and the compare card. The page reads the list with GET /api/runs (5.19) each POLL_MS. The age of a run comes from the
// answer `now`, never from the clock of the page.

import { ApiError, api } from "../api.js";
import { pastille, pkTip } from "../details/tips.js";
import { reportError } from "../errors.js";
import { onPair, selectedHosts, getPair } from "../hostmenu/pair.js";
import { clear, el, ico } from "../kit.js";
import { startPoll, stopPoll } from "../poll.js";
import { durationText, utcText } from "../run/panel.js";
import { getState, onState, setState } from "../state.js";
import {
  DATE_OPTIONS, DOT_OF, HOST_STATE_WORD, PAGE, STATUS_OPTIONS, ageText, compareRows, createdMs, durationSeconds, emptyFilter, filterRuns, isLiveStatus,
  pageCount, pageOf, rangeText, runWord, sharesHost, statusKey, toneOf,
} from "./model.js";
import { createRunView } from "./runview.js";
import { createTimeline } from "./timeline.js";

export const POLL_MS = 3000;
const MAX_PAGES = 10;

// The controls stay for the life of the page, like the filters of a list. A change of the pair makes them new.
let V = { key: "", filter: emptyFilter(), compare: [], show: false, page: 0, open: null, adopted: null };
let teardown = null;

const short = (id) => id.slice(0, 8);

function copyKey(state) {
  return `${state.inv}\n${state.pb}`;
}

export function mountHistory(node) {
  if (teardown) teardown();
  const state0 = getState();
  if (V.key !== copyKey(state0)) V = { key: copyKey(state0), filter: emptyFilter(), compare: [], show: false, page: 0, open: null, adopted: null };
  const kind = `history:${V.key}`;
  let data = null; // { items, now }
  let signature = "";
  let dead = false;
  let timeline = null;
  let listEl = null;
  let cmpText = null;
  let cmpButton = null;
  let openView = null;
  let scrolledTo = null;
  let allRuns = [];

  const nowMs = () => (data ? Date.parse(data.now) : 0);
  const openId = () => getState().run || V.open;

  async function fetchRuns() {
    const state = getState();
    const items = [];
    let now = null;
    let after;
    for (let p = 0; p < MAX_PAGES; p += 1) {
      const answer = await api.get("api/runs", { inventory: state.inv, playbook: state.pb, after });
      items.push(...answer.items);
      if (now === null) now = answer.now;
      if (!answer.next) break;
      after = answer.next;
    }
    return { items, now };
  }

  async function poll() {
    if (!node.isConnected) {
      stop();
      return;
    }
    let next;
    try {
      next = await fetchRuns();
    } catch (error) {
      if (!(error instanceof ApiError)) throw error;
      reportError(error, { load: !data });
      return;
    }
    if (dead) return;
    const sig = JSON.stringify(next.items.map((r) => [r.id, r.status, r.reason, r.started_at, r.finished_at, r.hosts])) + (next.items.some((r) => isLiveStatus(r.status)) ? next.now : "");
    const first = !data;
    data = next;
    if (first || sig !== signature) {
      signature = sig;
      paint();
    }
  }

  function stop() {
    dead = true;
    stopPoll(kind);
    offPair();
    offState();
    destroyParts();
    teardown = null;
  }
  teardown = stop;

  function destroyParts() {
    if (openView) {
      openView.pk.destroy();
      openView = null;
    }
  }

  // --- the list ---------------------------------------------------------------------------------------------------------------------

  const visible = () => filterRuns(allRuns, V.filter, nowMs());
  const byId = (id) => allRuns.find((r) => r.id === id);

  function toggleRun(run, on, how) {
    if (on) {
      const at = visible().indexOf(run);
      if (at < 0) return;
      V.page = pageOf(at);
    }
    V.open = on ? run.id : null;
    setState({ run: on ? run.id : null });
    paintList();
    const wrap = listEl.querySelector(`.hrun[data-run="${run.id}"]`);
    const toggle = wrap && wrap.querySelector(".hrun__tog");
    if (on && wrap) wrap.scrollIntoView({ block: how === "jump" ? "start" : "nearest" });
    if (toggle && how !== "jump") toggle.focus();
  }

  function checkBox(run) {
    const ck = el("input", "hrun__ck", { type: "checkbox", "aria-label": `Compare ${short(run.id)}` });
    ck.checked = V.compare.includes(run.id);
    ck.addEventListener("change", () => {
      const at = V.compare.indexOf(run.id);
      if (at >= 0) V.compare.splice(at, 1);
      else {
        V.compare.push(run.id);
        if (V.compare.length > 2) V.compare.shift();
      }
      V.show = false;
      paintList();
    });
    return ck;
  }

  function hostChip(run, h) {
    const chip = el("span", "hchip pk-hostchip", { "data-host": h.host, "data-state": h.state });
    chip.append(el("span", `dot ${DOT_OF[h.state] || "dot--idle"}`), el("span", "pk-hc-l", h.host));
    const text = `${h.host} \u00b7 ${HOST_STATE_WORD[h.state] || h.state}`;
    pkTip(chip, text, false);
    chip.setAttribute("aria-label", text);
    return chip;
  }

  function rowOf(run) {
    const key = statusKey(run);
    const open = openId() === run.id && !isLiveStatus(run.status);
    const wrap = el("div", "hrun hrun--ck", { "data-open": open ? "1" : "0", "data-run": run.id, "data-status": key });
    wrap.appendChild(checkBox(run));
    const head = el("div", "hrun__head");
    const tog = el("button", "hrun__tog", { type: "button", "aria-expanded": open ? "true" : "false" });
    tog.appendChild(ico("i-chev-down"));
    const type = run.mode === "apply" ? "Apply" : "Check";
    const og = el("span", `og og--${toneOf(run)}`, type);
    pkTip(og, runWord(run), false);
    og.setAttribute("role", "img");
    og.setAttribute("aria-label", `${type}, ${runWord(run)}`);
    tog.appendChild(og);
    const when = el("span", "hwhen hago");
    when.append(el("span", null, utcText(run.created_at)), el("span", "muted", ` \u00b7 ${ageText(createdMs(run), nowMs())}`));
    tog.appendChild(when);
    tog.appendChild(el("span", "hwhen hdur", durationText(durationSeconds(run, nowMs()))));
    const hosts = el("span", "hrun__hosts");
    for (const h of run.hosts.slice(0, 3)) hosts.appendChild(hostChip(run, h));
    if (run.hosts.length > 3) {
      const more = el("span", "hchip muted", `+${run.hosts.length - 3}`);
      pkTip(more, run.hosts.slice(3).map((h) => h.host).join(", "), false);
      hosts.appendChild(more);
    }
    head.append(tog, hosts);
    wrap.appendChild(head);
    if (open) {
      openView = createRunView(run, getPair() ? getPair().data.variables : []);
      wrap.appendChild(openView);
    }
    tog.addEventListener("click", () => toggleRun(run, openId() !== run.id, "click"));
    return wrap;
  }

  function compareCard() {
    const A = byId(V.compare[0]);
    const B = byId(V.compare[1]);
    const card = el("div", "hcc");
    const head = el("div", "hcc__h");
    const close = el("button", "btn btn--sm", { type: "button" }, "Close");
    close.addEventListener("click", () => {
      V.show = false;
      paintList();
    });
    head.append(el("b", null, "Compare"), el("span", "mono muted", `${short(A.id)} \u2192 ${short(B.id)}`), close);
    card.appendChild(head);
    card.appendChild(el("div", "cfg__n muted", `Run A: ${utcText(A.created_at)} \u00b7 Run B: ${utcText(B.created_at)}`));
    const table = el("div", "cfg__t hcc__t");
    const th = el("div", "cfg__r cfg__r--h");
    for (const x of ["Host", "Run A", "Run B"]) th.appendChild(el("div", null, x));
    table.appendChild(th);
    const c = compareRows(A, B);
    for (const r of c.rows) {
      const row = el("div", `cfg__r hcc__r${r.differs ? " is-diff" : ""}`);
      row.appendChild(el("div", "mono", r.host));
      for (const s of [r.a, r.b]) {
        const cell = el("div");
        if (s) cell.appendChild(el("span", `st st--${s}`, s));
        else cell.appendChild(el("span", "muted", "not in this run"));
        row.appendChild(cell);
      }
      table.appendChild(row);
    }
    card.appendChild(table);
    card.appendChild(el("div", "cfg__n muted", `${c.differ} of ${c.total} ${c.total === 1 ? "host differs." : "hosts differ."}${c.total > c.rows.length ? ` The table shows the first ${c.rows.length} hosts.` : ""}`));
    return card;
  }

  function paintList() {
    destroyParts();
    clear(listEl);
    V.compare = V.compare.filter((id) => byId(id));
    if (V.compare.length < 2) V.show = false;
    const ready = V.compare.length === 2;
    cmpButton.title = ready ? "Compare the two runs" : "Tick two runs to compare them";
    cmpButton.setAttribute("aria-disabled", ready ? "false" : "true");
    cmpButton.setAttribute("data-pk-tip", cmpButton.title);
    cmpText.textContent = "";
    if (V.show && ready) listEl.appendChild(compareCard());
    const runs = visible();
    const pages = pageCount(runs.length);
    if (V.page >= pages) V.page = pages - 1;
    if (!runs.length) {
      listEl.appendChild(el("div", "none", "No run matches the filters."));
      return;
    }
    timeline.sync(runs.map((r) => r.id));
    for (const run of runs.slice(V.page * PAGE, V.page * PAGE + PAGE)) listEl.appendChild(rowOf(run));
    timeline.select(openId() || "");
    if (pages > 1) {
      const pager = el("div", "pager");
      const prev = el("button", "btn btn--sm", { type: "button" }, "Previous");
      const next = el("button", "btn btn--sm", { type: "button" }, "Next");
      if (V.page === 0) prev.setAttribute("aria-disabled", "true");
      if (V.page >= pages - 1) next.setAttribute("aria-disabled", "true");
      prev.addEventListener("click", () => {
        if (V.page > 0) {
          V.page -= 1;
          paintList();
        }
      });
      next.addEventListener("click", () => {
        if (V.page < pages - 1) {
          V.page += 1;
          paintList();
        }
      });
      pager.append(el("span", "muted", rangeText(V.page, runs.length)), prev, next);
      listEl.appendChild(pager);
    }
  }

  function filters(card) {
    const F = V.filter;
    const bar = el("div", "hflt");
    const row = el("div", "hflt__r");
    for (const [key, label] of [["check", "Check"], ["apply", "Apply"]]) {
      const b = el("button", `chip${F.types[key] ? " is-on" : ""}`, { type: "button", "aria-pressed": F.types[key] ? "true" : "false" }, label);
      b.addEventListener("click", () => {
        F.types[key] = !F.types[key];
        V.page = 0;
        paint();
      });
      row.appendChild(b);
    }
    const select = (label, key, options) => {
      const s = el("select", "fld fld--sel", { "aria-label": label });
      for (const [value, text] of options) s.appendChild(el("option", null, { value }, text));
      s.value = F[key];
      s.addEventListener("change", () => {
        F[key] = s.value;
        V.page = 0;
        paintList();
      });
      return s;
    };
    row.append(select("Status", "status", STATUS_OPTIONS), select("Date", "date", DATE_OPTIONS));
    const clearButton = el("button", "btn btn--sm", { type: "button" }, "Clear");
    clearButton.addEventListener("click", () => {
      V.filter = emptyFilter();
      V.page = 0;
      paint();
    });
    row.appendChild(clearButton);
    bar.appendChild(row);
    const cmp = el("div", "hcmp");
    cmpText = el("span", "muted");
    cmpButton = el("button", "btn btn--sm", { type: "button", "aria-disabled": "true" }, "Compare");
    cmpButton.addEventListener("click", () => {
      if (V.compare.length === 2) {
        V.show = true;
        paintList();
      }
    });
    pkTip(cmpButton, "Tick two runs to compare them", false);
    cmp.append(cmpText, cmpButton);
    bar.appendChild(cmp);
    card.appendChild(bar);
  }

  // --- the whole tab ----------------------------------------------------------------------------------------------------------------

  // The run of the address, when the selection hides it: the page selects the hosts of the run (12.12).
  function adoptSelection(selected) {
    const id = getState().run;
    if (!id || V.adopted === id || !data) return;
    const run = data.items.find((r) => r.id === id);
    if (!run || sharesHost(run, selected)) return;
    V.adopted = id;
    const pair = getPair();
    const targeted = pair ? pair.data.targeted.map((t) => t.host) : [];
    const hosts = run.hosts.map((h) => h.host).filter((h) => targeted.includes(h));
    if (hosts.length) setState({ hosts });
  }

  function paint() {
    if (dead) return;
    destroyParts();
    clear(node);
    if (!data || !getPair()) return;
    const selected = selectedHosts();
    adoptSelection(selected);
    const card = el("div", "card hist19");
    node.appendChild(card);
    if (!data.items.length) {
      card.appendChild(el("div", "none", "No run yet."));
      return;
    }
    allRuns = data.items.filter((r) => sharesHost(r, selected));
    timeline = createTimeline(allRuns, nowMs(), (id) => {
      const run = byId(id);
      if (run && !isLiveStatus(run.status)) toggleRun(run, true, "jump");
    });
    const host = el("div", "hist19__tl");
    host.appendChild(timeline.el);
    card.appendChild(host);
    if (!allRuns.length) {
      card.appendChild(el("div", "none", selected.length ? "No run on these hosts" : "No host selected"));
      return;
    }
    filters(card);
    listEl = el("div", "hl2 pk-history");
    card.appendChild(listEl);
    paintList();
    timeline.scroll.scrollLeft = timeline.scroll.scrollWidth;
    timeline.sync(visible().map((r) => r.id));
    const wanted = getState().run;
    if (wanted && scrolledTo !== wanted) {
      scrolledTo = wanted;
      const run = byId(wanted);
      if (run && !isLiveStatus(run.status)) {
        const at = visible().indexOf(run);
        if (at >= 0 && pageOf(at) !== V.page) {
          V.page = pageOf(at);
          paintList();
        }
        const wrap = listEl.querySelector(`.hrun[data-run="${run.id}"]`);
        if (wrap) wrap.scrollIntoView({ block: "start" });
      }
    }
  }

  const offPair = onPair(() => paint());
  const offState = onState((next, prev) => {
    if (dead || !node.isConnected) return;
    if (next.tab !== "history") return;
    if (JSON.stringify(next.hosts) !== JSON.stringify(prev.hosts) || next.sel !== prev.sel) {
      paint();
      return;
    }
    if (next.run !== prev.run && next.run !== V.open && next.run) {
      V.open = next.run;
      paint();
    }
  });
  startPoll(kind, poll, { intervalMs: POLL_MS, onError: (error) => reportError(error, {}) });
}

