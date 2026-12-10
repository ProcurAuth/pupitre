// The Plan view of the Details tab (12.14). The page reads the plan with GET /api/plan (5.11). Each play is a block. A group (a role)
// can open and close. A step row has its number, a state dot, the module, the name and its tags. A press on a step opens its detail.
// With a run, a square for each host stands on each step (from the events of the run, 5.20).

import { api } from "../api.js";
import { createCodeView } from "../lib/colour/view.js";
import { clear, el, ico } from "../kit.js";
import { loadRun } from "../history/runview.js";
import {
  DOT_OF, WORD, codeOfStep, flagTags, groupSteps, isFailedState, logOfStep, resultsOf, stepDuration, tally, valueFromSets, worstOf,
} from "./model.js";
import { pkTip } from "./tips.js";

const folds = {}; // the groups that the user opened or closed, for the life of the page

// `o.plan` is the outline. `o.run` is null, or {record, events, live}. `o.maxHeight` is a CSS length.
export function createPlanView(o) {
  const { plan, run } = o;
  const hosts = run ? run.record.counts.map((c) => ({ host: c.host, state: c.state })) : [];
  const allSteps = [];
  const play = plan.plays.map((p) => {
    const rows = p.steps.concat(p.handlers || []);
    return { p, rows };
  });
  for (const pl of play) for (const s of pl.rows) allSteps.push(s);
  const numberOf = new Map(allSteps.map((s, i) => [s.key, i + 1]));
  const cells = run ? resultsOf(run.events, hosts, run.live, allSteps.map((s) => s.key)) : null;
  const info = new Map();
  for (const s of allSteps) {
    const per = cells ? cells.get(s.key) : null;
    const w = per ? worstOf(per) : { state: null, d: 0 };
    info.set(s.key, {
      per, state: w.state, dur: w.d,
      failed: isFailedState(w.state), running: w.state === "running",
      changed: !!per && [...per.values()].some((c) => c.s === "changed"),
      skipped: !!per && per.size > 0 && [...per.values()].every((c) => c.s === "skipped"),
    });
  }

  const root = el("div", `pk-steps${run ? "" : " is-plan"}`);
  const head = el("div", "pk-steps__head");
  const body = el("div", "pk-steps__body", { role: "tree", "aria-label": `Steps of ${plan.playbook}` });
  if (o.maxHeight) {
    body.style.maxHeight = o.maxHeight;
    body.classList.add("is-scroll");
  }
  root.append(head, body);
  const filt = { failed: false, changed: false, skipped: false };
  const elements = new Map(); // step key -> {row, wrap}
  const groupEls = [];
  let openKey = null;

  function paintHead() {
    clear(head);
    if (!run) {
      head.hidden = true;
      return;
    }
    head.hidden = false;
    const t = tally(cells);
    const rec = run.record;
    const bad = hosts.some((h) => ["failed", "unreachable"].includes(h.state));
    const text = run.live ? "Running" : bad || rec.status === "failed" ? "Failed" : rec.status === "canceled" ? "Stopped" : `Passed \u00b7 ${hosts.length} ${hosts.length === 1 ? "host" : "hosts"}`;
    const sum = el("span", "pk-sum", text);
    sum.title = text;
    head.append(sum, el("span", "spacer"));
    const chips = el("span", "pk-chips");
    for (const [key, label] of [["failed", "Failed"], ["changed", "Changed"], ["skipped", "Skipped"]]) {
      const b = el("button", "fchip pk-fchip", { type: "button", "aria-pressed": filt[key] ? "true" : "false", "data-filter": key }, label);
      b.appendChild(el("span", "badge", String(t[key])));
      b.addEventListener("click", () => {
        filt[key] = !filt[key];
        paintHead();
        applyFilter();
      });
      chips.appendChild(b);
    }
    head.appendChild(chips);
    const legend = el("span", "pk-leg");
    for (const h of hosts) {
      const l = el("span", "pk-leg__h mono", { tabindex: "0", "aria-label": h.host }, h.host.slice(-2));
      pkTip(l, h.host, false);
      legend.appendChild(l);
    }
    head.appendChild(legend);
    root.classList.toggle("pk-filtering", filt.failed || filt.changed || filt.skipped);
  }

  function applyFilter() {
    const any = filt.failed || filt.changed || filt.skipped;
    for (const [key, e] of elements) {
      const i = info.get(key);
      const ok = !any || (filt.failed && i.failed) || (filt.changed && i.changed) || (filt.skipped && i.skipped);
      e.wrap.classList.toggle("is-hidden", !ok);
    }
    for (const g of groupEls) g.node.classList.toggle("is-hidden", any && !g.keys.some((k) => !elements.get(k).wrap.classList.contains("is-hidden")));
  }

  function square(host, c) {
    const s = el("i", "pk-sq", { "data-s": c ? c.s : "none", "data-host": host, role: "img" });
    const tip = `${host} \u00b7 ${c ? WORD[c.s] || c.s : "no run"}${c && c.d ? ` \u00b7 ${stepDuration(c.d)}` : ""}`;
    s.setAttribute("aria-label", tip);
    pkTip(s, tip, false);
    return s;
  }

  function stepRow(step, lv) {
    const i = info.get(step.key);
    const row = el("div", `pk-row pk-step${i.running ? " is-running" : ""}${i.failed ? " is-failed" : ""}${i.skipped ? " is-skipped" : ""}`, {
      role: "treeitem", "data-step": String(numberOf.get(step.key)), tabindex: "0", "aria-expanded": "false",
    });
    row.style.setProperty("--lv", String(lv));
    row.style.setProperty("--hn", String(hosts.length));
    row.setAttribute("aria-label", `Step ${numberOf.get(step.key)}, ${step.name}${i.state ? `, ${WORD[i.state] || i.state}` : ""}`);
    row.append(el("span", "pk-idx num", String(numberOf.get(step.key))), el("span", `dot pk-dot ${i.state ? DOT_OF[i.state] : "dot--idle pk-dim"}`));
    row.appendChild(el("span", "pk-mod mono", step.action.replace(/^ansible\.builtin\./, "")));
    row.appendChild(el("span", "pk-nm", { title: step.name }, step.name));
    const sqs = el("span", "pk-sqs");
    for (const h of hosts) sqs.appendChild(square(h.host, i.per ? i.per.get(h.host) : null));
    row.appendChild(sqs);
    row.appendChild(el("span", "pk-du num", run && i.dur ? stepDuration(i.dur) : ""));
    const flags = el("span", "pk-flags");
    for (const f of flagTags(step)) flags.appendChild(el("span", "tag", f));
    row.appendChild(flags);
    row.addEventListener("click", () => select(step));
    row.addEventListener("keydown", (e) => {
      if (e.key === "Enter" || e.key === " ") {
        e.preventDefault();
        select(step);
      }
    });
    return row;
  }

  function stepWrap(step, lv) {
    const wrap = el("div", "pk-stepwrap");
    const row = stepRow(step, lv);
    wrap.appendChild(row);
    elements.set(step.key, { row, wrap, step, detail: null });
    return wrap;
  }

  function counts(keys) {
    const st = el("span", "pk-gstat");
    const failed = keys.filter((k) => info.get(k).failed).length;
    const changed = keys.filter((k) => info.get(k).changed).length;
    if (failed) st.appendChild(el("span", "pk-c pk-c--bad", `${failed} failed`));
    if (changed) st.appendChild(el("span", "pk-c pk-c--chg", `${changed} changed`));
    st.appendChild(el("span", "pk-c pk-c--mut", `${keys.length} ${keys.length === 1 ? "step" : "steps"}`));
    return st;
  }

  function group(g, path, lv, label, gtype, hint) {
    const isOpen = folds[path] !== undefined ? folds[path] : true;
    const node = el("div", "pk-grp", { "data-open": isOpen ? "1" : "0", "data-gtype": gtype });
    const h = el("div", "pk-row pk-ghead");
    h.style.setProperty("--lv", String(lv));
    const tg = el("button", "pk-gtg", { type: "button", "aria-expanded": isOpen ? "true" : "false" });
    tg.append(ico("h-chevron-down"), el("span", "tag pk-gtag", gtype), el("span", "pk-gt mono", { title: label }, label), el("span", "pk-gs", { title: hint }, hint));
    h.appendChild(tg);
    const keys = g.steps.map((s) => s.key);
    h.appendChild(counts(keys));
    const kids = el("div", "pk-grp__body");
    for (const s of g.steps) kids.appendChild(stepWrap(s, lv + 1));
    tg.addEventListener("click", () => {
      const next = node.getAttribute("data-open") !== "1";
      folds[path] = next;
      node.setAttribute("data-open", next ? "1" : "0");
      tg.setAttribute("aria-expanded", next ? "true" : "false");
    });
    node.append(h, kids);
    groupEls.push({ node, keys });
    return node;
  }

  play.forEach(({ p }, pi) => {
    const w = el("div", "pk-play");
    const h = el("div", "pk-row pk-phead");
    h.append(el("span", "tag pk-gtag", `play ${p.play}`), el("span", "pk-pn", { title: p.name }, p.name), el("span", "pk-pm", p.hosts), el("span", "spacer"));
    h.appendChild(counts(p.steps.concat(p.handlers || []).map((s) => s.key)));
    w.appendChild(h);
    groupSteps(p.steps).forEach((g, gi) => {
      if (g.kind === "role") w.appendChild(group(g, `p${pi}/g${gi}/${g.role}`, 1, g.role, "role", g.steps[0].file));
      else w.appendChild(stepWrap(g.step, 1));
    });
    if ((p.handlers || []).length) w.appendChild(group({ steps: p.handlers }, `p${pi}/handlers`, 1, "handlers", "handlers", ""));
    body.appendChild(w);
  });
  paintHead();
  applyFilter();

  // --- the detail of a step ---------------------------------------------------------------------------------------------------------

  function detail(step) {
    const i = info.get(step.key);
    const box = el("div", "pk-detail", { "data-step": String(numberOf.get(step.key)) });
    const names = run ? ["Hosts", "Log", "Variables", "Code"] : ["Variables", "Code"];
    const bar = el("div", "pk-detail__tabs", { role: "tablist" });
    const pane = el("div", "pk-detail__pane");
    let current = run && i.state === "failed" ? "Log" : names[0];

    function hostsTab() {
      const list = el("div", "pk-dhosts");
      for (const h of hosts) {
        const c = i.per.get(h.host) || null;
        const r = el("div", "pk-dh");
        r.append(square(h.host, c), el("span", "mono pk-dh__h", h.host), el("span", "num pk-dh__a"), el("span", "num pk-dh__d", c && c.d ? stepDuration(c.d) : ""));
        list.appendChild(r);
      }
      return list;
    }

    function logTab() {
      const wrap = el("div");
      const chips = el("div", "pk-dlog__f");
      const con = el("div", "console pk-console", { role: "log", tabindex: "0", "aria-label": "Log of the step" });
      const off = new Set();
      let lines = [];
      const paint = () => {
        clear(con);
        if (!lines.length) {
          con.appendChild(el("span", "l dim", "No output for this step."));
          return;
        }
        for (const line of lines) {
          const h = hosts.find((x) => line.includes(`[${x.host}]`));
          if (h && off.has(h.host)) continue;
          const kind = /^fatal:|FAILED!|UNREACHABLE/.test(line) ? "bad" : /^changed:/.test(line) ? "chg" : /^ok:/.test(line) ? "ok" : /^skipping:/.test(line) ? "dim" : "task";
          con.appendChild(el("span", `l ${kind}`, line));
        }
      };
      for (const h of hosts) {
        const b = el("button", "fchip", { type: "button", "aria-pressed": "true" }, h.host);
        b.addEventListener("click", () => {
          if (off.has(h.host)) off.delete(h.host);
          else off.add(h.host);
          b.setAttribute("aria-pressed", off.has(h.host) ? "false" : "true");
          paint();
        });
        chips.appendChild(b);
      }
      wrap.append(chips, con);
      paint();
      const nth = run.events.filter((e) => e.kind === "task_start" && e.task === step.name).findIndex((e) => e.step === step.key);
      loadRun(run.record.id).then(({ text }) => {
        lines = logOfStep(text, step.name, Math.max(0, nth)).split("\n").filter((l) => l !== "");
        paint();
      }).catch(() => {});
      return wrap;
    }

    function varsTab() {
      const wrap = el("div", "pk-dvars");
      const uses = step.uses || [];
      if (!uses.length) {
        wrap.appendChild(el("div", "pk-empty", "No variable."));
        return wrap;
      }
      const list = el("div", "pk-dvars__l");
      for (const u of uses) {
        const found = valueFromSets(plan, step, u.name);
        const r = el("div", "pk-dv");
        r.append(el("span", "mono pk-dv__n", u.name), el("span", "mono pk-dv__v", found ? found.text : ""), el("span", "og og--group", found ? found.source.replace(/_/g, " ") : "not in the plan"));
        list.appendChild(r);
      }
      wrap.appendChild(list);
      return wrap;
    }

    function codeTab() {
      const wrap = el("div", "pk-dcode");
      const cap = el("div", "pk-dcode__c");
      cap.append(el("span", "mono", `${step.file}:${step.line}`), el("span", "muted", step.action));
      wrap.appendChild(cap);
      api.get("api/files", { path: step.file }).then((file) => {
        const part = codeOfStep(file.text, step.line);
        wrap.appendChild(createCodeView(part.text, "yml", { maxHeight: "230px", label: "Code of the step", first: part.first, path: step.file }));
      }).catch(() => wrap.appendChild(el("div", "pk-empty", "The file could not be read.")));
      return wrap;
    }

    function show(name) {
      current = name;
      for (const b of bar.children) {
        const on = b.getAttribute("data-tab") === name;
        b.setAttribute("aria-selected", on ? "true" : "false");
        b.tabIndex = on ? 0 : -1;
      }
      clear(pane);
      pane.appendChild(name === "Hosts" ? hostsTab() : name === "Log" ? logTab() : name === "Variables" ? varsTab() : codeTab());
    }
    for (const n of names) {
      const b = el("button", null, { type: "button", role: "tab", "data-tab": n }, n);
      b.addEventListener("click", () => show(n));
      bar.appendChild(b);
    }
    box.append(bar, pane);
    show(current);
    return box;
  }

  function select(step) {
    const e = elements.get(step.key);
    if (e.detail) {
      e.detail.remove();
      e.detail = null;
      e.row.classList.remove("is-open");
      e.row.setAttribute("aria-expanded", "false");
      if (openKey === step.key) {
        openKey = null;
        return;
      }
    }
    if (openKey && openKey !== step.key && elements.get(openKey) && elements.get(openKey).detail) {
      const o = elements.get(openKey);
      o.detail.remove();
      o.detail = null;
      o.row.classList.remove("is-open");
      o.row.setAttribute("aria-expanded", "false");
    }
    const row = el("div", "pk-detailrow");
    row.appendChild(detail(step));
    e.wrap.appendChild(row);
    e.detail = row;
    e.row.classList.add("is-open");
    e.row.setAttribute("aria-expanded", "true");
    openKey = step.key;
  }

  root.pk = { select: (n) => allSteps.filter((s) => numberOf.get(s.key) === n).forEach(select) };
  return root;
}
