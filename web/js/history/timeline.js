// The timeline of the History tab (12.12). Two lanes, `Check` with circles and `Apply` with squares. One column for each day, the newest
// at the right. A mark is one bar with one small square for each host. The layout comes from model.js. This module draws it.
//
//   const tl = createTimeline(runs, nowMs, onPick)
//   tl.el           the box
//   tl.scroll       the scroll box of the lanes
//   tl.sync(ids)    mark the bars that hold none of the listed runs as faded
//   tl.select(id)   mark the bar that holds the run as selected

import { el } from "../kit.js";
import { pkCard } from "../details/tips.js";
import { SQUARE_CLASS, SQUARE_WORD, TL, ageText, createdMs, dayLabel, durationSeconds, markKey, marksOf, squareState, strongest, timelineLayout } from "./model.js";
import { durationText } from "../run/panel.js";

const LANES = [["check", "Check"], ["apply", "Apply"]];
const SQUARE_RANK = { failed: 8, unreachable: 8, interrupted: 7, refused: 6, running: 5, waiting: 4, not_reached: 3, rescued: 2, changed: 1, ignored: 1, ok: 0 };
const WORD = { passed: "Passed", failed: "Failed", running: "Running", canceled: "Stopped", lost: "Lost", refused: "Refused", waiting: "Waiting" };
const COUNT_WORD = { passed: "passed", failed: "failed", running: "running", canceled: "stopped", lost: "lost" };

function square(state, host, withTip) {
  const cls = SQUARE_CLASS[state] || "nr";
  const c = el("span", `v18-hc v18-hc--${cls}`, { "data-host": host, "data-state": state, tabindex: "-1" });
  if (withTip) pkCard(c, { head: host, rows: [["State", SQUARE_WORD[state] || state, cls]] }, `${host} \u00b7 ${SQUARE_WORD[state] || state}`);
  return c;
}

function bar(group, lane, day, nowMs) {
  const newest = group[group.length - 1];
  const key = strongest(group);
  const count = group.length > 1;
  const b = el("div", `v18-tm v18-tm--${lane[0] === "check" ? "check" : "apply"} v18-tm--${key}${count ? " is-count" : ""}`, {
    role: "group",
    "data-run": newest.id,
    "data-runs": group.map((r) => r.id).join(" "),
    "data-status": key,
    "data-count": String(group.length),
    "data-kind": lane[0],
    "data-day": String(day),
  });
  const when = day === 0 ? "today" : `${day}d ago`;
  let line;
  let card;
  if (count) {
    const tally = {};
    for (const r of group) tally[markKey(r)] = (tally[markKey(r)] || 0) + 1;
    const keys = Object.keys(tally);
    line = `${group.length} ${lane[1]} runs ${when} \u00b7 ${keys.map((k) => `${tally[k]} ${COUNT_WORD[k] || k}`).join(", ")}. Open the newest.`;
    card = { head: `${group.length} ${lane[1]} runs \u00b7 ${when}`, rows: keys.map((k) => [String(tally[k]), COUNT_WORD[k] || k, k]), note: "Open the newest." };
  } else {
    const live = key === "running";
    const age = live ? "now" : ageText(createdMs(newest), nowMs);
    const dur = durationText(durationSeconds(newest, nowMs));
    line = `${lane[1]} \u00b7 ${WORD[key] || key} \u00b7 ${live ? "now" : `${age} \u00b7 ${dur}`}`;
    card = { head: `${lane[1]} \u00b7 ${age}`, rows: [["Status", WORD[key] || key, key]].concat(live ? [] : [["Duration", dur]]) };
  }
  const glyph = el("button", "v18-tm__g", { type: "button", tabindex: "-1" });
  pkCard(glyph, card, line);
  if (count) glyph.appendChild(el("span", "v18-tm__n", String(group.length)));
  b.appendChild(glyph);
  const hostNames = newest.hosts.map((h) => h.host);
  const worst = new Map();
  for (const h of newest.hosts) worst.set(h.host, squareState(h.state));
  if (count) {
    for (const r of group) {
      for (const h of r.hosts) {
        const s = squareState(h.state);
        if (!worst.has(h.host) || SQUARE_RANK[s] > SQUARE_RANK[worst.get(h.host)]) worst.set(h.host, s);
      }
    }
  }
  const many = hostNames.length > TL.many;
  const cells = el("span", "v18-hcs");
  const shown = many ? hostNames.slice(0, TL.cells) : hostNames;
  for (const h of shown) cells.appendChild(square(worst.get(h), h, !count));
  if (many) {
    const rest = hostNames.slice(TL.cells);
    let worstRest = "ok";
    for (const h of rest) if (SQUARE_RANK[worst.get(h)] > SQUARE_RANK[worstRest]) worstRest = worst.get(h);
    const agg = el("span", `v18-hc v18-hc--agg v18-hc--${SQUARE_CLASS[worstRest] || "nr"}`, { "data-host": "*", "data-state": worstRest, tabindex: "-1" }, `+${rest.length}`);
    const word = (h) => SQUARE_WORD[worst.get(h)] || worst.get(h);
    const text = `${rest.length} more hosts \u00b7 ${rest.slice(0, 20).map((h) => `${h} \u00b7 ${word(h)}`).join("; ")}${rest.length > 20 ? `; and ${rest.length - 20} more` : ""}`;
    pkCard(agg, {
      head: `+${rest.length} more hosts`,
      rows: rest.slice(0, 20).map((h) => [h, word(h), SQUARE_CLASS[worst.get(h)] || "nr"]).concat(rest.length > 20 ? [[`and ${rest.length - 20} more`, ""]] : []),
    }, text);
    cells.appendChild(agg);
  }
  b.appendChild(cells);
  return { node: b, key, count };
}

export function createTimeline(runs, nowMs, onPick) {
  const layout = timelineLayout(runs, nowMs);
  const { days, colWidth, step, groups } = layout;
  const box = el("div", "v18-tl", { "data-v18-timeline": "" });
  const scroll = el("div", "v18-tl__s");
  const inner = el("div", "v18-tl__i");
  scroll.appendChild(inner);
  const LABEL = 84;
  inner.style.minWidth = `${LABEL + days * colWidth + 12}px`;
  inner.style.gridTemplateColumns = `${LABEL}px repeat(${days}, minmax(${colWidth}px, 1fr)) 12px`;
  const heights = LANES.map((l, li) => {
    let rows = 1;
    let live = false;
    for (let c = 0; c < days; c += 1) {
      const g = groups.get(`${li}:${c}`);
      if (!g) continue;
      rows = Math.max(rows, g.length > TL.stack ? 1 : g.length);
      if (g.length === 1 && markKey(g[0]) === "running") live = true;
    }
    return rows * 24 + (rows - 1) * 4 + 20 + (live ? 14 : 0);
  });
  const laneHeight = Math.max(...heights);
  inner.style.gridTemplateRows = `${LANES.map(() => `${laneHeight}px`).join(" ")} 26px`;
  const place = (n, row, col) => {
    n.style.gridRow = String(row);
    n.style.gridColumn = String(col);
    return n;
  };
  const order = [];
  LANES.forEach((lane, li) => {
    const label = el("div", `v18-tl__lab v18-tl__l${li}`, { "data-v18-tllane": lane[0] });
    label.append(el("span", `v18-tl__sh v18-tl__sh--${lane[0] === "check" ? "check" : "sq"}`), el("span", null, lane[1]));
    inner.appendChild(place(label, li + 1, 1));
    for (let c = 0; c < days; c += 1) {
      const dd = days - 1 - c;
      const cell = el("div", `v18-tl__cell${dd % step === 0 ? " is-tick" : ""}${dd === 0 ? " is-today" : ""}`, { "data-v18-tlcell": `${lane[0]}:${dd}` });
      const g = groups.get(`${li}:${c}`);
      if (g) {
        for (const items of marksOf(g)) {
          const made = bar(items, lane, dd, nowMs);
          order.push(made.node);
          cell.appendChild(made.node);
          if (!made.count && made.key === "running") cell.appendChild(el("span", "v18-tm__live", "live"));
        }
      }
      inner.appendChild(place(cell, li + 1, c + 2));
    }
    inner.appendChild(place(el("div", `v18-tl__cell v18-tl__end`), li + 1, days + 2));
  });
  const axisRow = LANES.length + 1;
  inner.appendChild(place(el("div", "v18-tl__lab v18-tl__axl"), axisRow, 1));
  for (let c = 0; c < days; c += 1) {
    const d = days - 1 - c;
    const tick = d % step === 0;
    const cell = el("div", `v18-tl__dayc${tick ? " is-tick" : ""}${d === 0 ? " is-today" : ""}`, { "aria-hidden": "true" });
    if (tick) cell.appendChild(el("span", "v18-tl__dl", d === 0 ? "today" : dayLabel(d, nowMs)));
    inner.appendChild(place(cell, axisRow, c + 2));
  }
  inner.appendChild(place(el("div", "v18-tl__dayc v18-tl__end"), axisRow, days + 2));
  const hair = el("div", "v18-tl__hair");
  hair.hidden = true;
  inner.appendChild(hair);
  box.appendChild(scroll);

  const api = { el: box, inner, scroll, sync() {}, select() {} };
  if (!runs.length) {
    box.setAttribute("data-empty", "");
    return api;
  }

  // The count line and the legend.
  const tally = {};
  for (const r of runs) tally[markKey(r)] = (tally[markKey(r)] || 0) + 1;
  const counts = el("div", "v18-tl__c", { "data-v18-tlcount": "" });
  const total = el("span", "v18-tl__cn");
  total.append(el("b", null, String(runs.length)), document.createTextNode(runs.length === 1 ? " run" : " runs"));
  counts.appendChild(total);
  for (const k of ["passed", "failed", "lost", "running", "canceled"]) {
    if (!tally[k]) continue;
    counts.appendChild(el("span", "v18-tl__sep", "\u00b7"));
    const part = el("span", "v18-tl__cs");
    part.append(el("span", `v18-tl__d v18-tl__d--${k}`), el("b", null, String(tally[k])), document.createTextNode(` ${COUNT_WORD[k]}`));
    counts.appendChild(part);
  }
  const legend = el("span", "v18-tl__lg", { "data-v18-tllegend": "" });
  const item = (node, text) => legend.appendChild(el("span", "v18-tl__li", node, el("span", null, text)));
  item(el("span", "v18-tl__sh v18-tl__sh--check"), "Check");
  item(el("span", "v18-tl__sh v18-tl__sh--sq"), "Apply");
  for (const k of ["passed", "failed", "lost", "running", "canceled"]) if (tally[k]) item(el("span", `tl-pill tl-pill--${k}`), COUNT_WORD[k]);
  legend.appendChild(el("span", "muted", "cells = hosts in rollout order"));
  legend.hidden = true;
  const legendButton = el("button", "btn btn--sm v19-legbtn v18-tl__lgb", { type: "button", "aria-expanded": "false", "data-v18-tllegbtn": "" }, "Legend");
  legendButton.addEventListener("click", () => {
    legend.hidden = !legend.hidden;
    legendButton.setAttribute("aria-expanded", legend.hidden ? "false" : "true");
  });
  counts.append(legendButton, legend);
  box.appendChild(counts);

  const glyphOf = (b) => b.querySelector(".v18-tm__g");
  const live = () => order.filter((b) => !b.classList.contains("is-faded"));
  const rove = (to) => {
    for (const b of order) glyphOf(b).tabIndex = b === to ? 0 : -1;
  };
  const showHair = (b) => {
    const ir = inner.getBoundingClientRect();
    const br = b.getBoundingClientRect();
    const axis = inner.querySelector(".v18-tl__dayc").getBoundingClientRect();
    hair.style.left = `${Math.round(br.left + br.width / 2 - ir.left)}px`;
    hair.style.top = `${Math.round(br.bottom - ir.top)}px`;
    hair.style.height = `${Math.max(0, Math.round(axis.top - br.bottom))}px`;
    hair.hidden = false;
  };
  let hostHl = null;
  const paintHosts = () => {
    box.classList.toggle("has-host", !!hostHl);
    for (const c of inner.querySelectorAll(".v18-hc")) {
      const h = c.getAttribute("data-host");
      c.classList.toggle("is-dim", !!hostHl && h !== hostHl);
      c.classList.toggle("is-hl", !!hostHl && h === hostHl);
    }
  };
  api.sync = (ids) => {
    const set = new Set(ids);
    for (const b of order) {
      const on = b.getAttribute("data-runs").split(" ").some((i) => set.has(i));
      b.classList.toggle("is-faded", !on);
      b.setAttribute("aria-disabled", on ? "false" : "true");
      if (!on) glyphOf(b).tabIndex = -1;
    }
    const alive = live();
    if (alive.length && !alive.some((b) => glyphOf(b).tabIndex === 0)) rove(alive[0]);
  };
  api.select = (id) => {
    for (const b of order) {
      const on = b.getAttribute("data-runs").split(" ").includes(id);
      b.classList.toggle("is-sel", on);
      glyphOf(b).setAttribute("aria-pressed", on ? "true" : "false");
    }
  };
  for (const c of inner.querySelectorAll(".v18-hc")) {
    const on = () => {
      hostHl = c.getAttribute("data-host") === "*" ? null : c.getAttribute("data-host");
      paintHosts();
    };
    const off = () => {
      hostHl = null;
      paintHosts();
    };
    c.addEventListener("pointerenter", on);
    c.addEventListener("pointerleave", off);
    c.addEventListener("focus", on);
    c.addEventListener("blur", off);
    c.addEventListener("keydown", (e) => {
      const mark = c.closest(".v18-tm");
      const cs = [...mark.querySelectorAll(".v18-hc")];
      const i = cs.indexOf(c);
      if (e.key === "ArrowRight" && i < cs.length - 1) {
        e.preventDefault();
        cs[i + 1].focus();
      } else if (e.key === "ArrowLeft" && i > 0) {
        e.preventDefault();
        cs[i - 1].focus();
      } else if (e.key === "ArrowUp" || e.key === "Escape") {
        e.preventDefault();
        glyphOf(mark).focus();
      } else if (e.key === "Enter") {
        e.preventDefault();
        mark.click();
      }
    });
  }
  for (const b of order) {
    b.addEventListener("click", () => {
      if (b.classList.contains("is-faded")) return;
      rove(b);
      if (onPick) onPick(b.getAttribute("data-run"));
    });
    b.addEventListener("pointerenter", () => showHair(b));
    b.addEventListener("pointerleave", () => {
      hair.hidden = true;
    });
    const g = glyphOf(b);
    g.addEventListener("focus", () => showHair(b));
    g.addEventListener("blur", () => {
      hair.hidden = true;
    });
    g.addEventListener("keydown", (e) => {
      if (e.key === "ArrowDown") {
        const first = b.querySelector(".v18-hc");
        if (first) {
          e.preventDefault();
          first.focus();
        }
        return;
      }
      if (!["ArrowRight", "ArrowLeft", "Home", "End"].includes(e.key)) return;
      const list = live().sort((x, y) => {
        const dx = Number(x.getAttribute("data-day"));
        const dy = Number(y.getAttribute("data-day"));
        return dx !== dy ? dy - dx : x.getBoundingClientRect().top - y.getBoundingClientRect().top;
      });
      const i = list.indexOf(b);
      const n = e.key === "ArrowRight" ? i + 1 : e.key === "ArrowLeft" ? i - 1 : e.key === "Home" ? 0 : list.length - 1;
      if (n < 0 || n >= list.length) return;
      e.preventDefault();
      rove(list[n]);
      glyphOf(list[n]).focus();
    });
  }
  if (order.length) rove(order[order.length - 1]);
  return api;
}
