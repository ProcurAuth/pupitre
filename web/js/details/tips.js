// The tooltips of the History, Hosts and Details tabs. A node with the attribute `data-pk-tip` shows its text on hover and on focus.
// A node can also keep a card (a head, rows with an optional status pill and a note) or a list of rows. The tooltip has `role="tooltip"`.
// One set of listeners serves the whole page. Escape, a scroll or a press elsewhere hides the tooltip.

import { el } from "../kit.js";

let tipEl = null;
let tipFor = null;
let lastPointer = "mouse";
let wired = false;

function tipNode() {
  if (!tipEl) {
    tipEl = el("div", "pk-tip", { role: "tooltip", id: "pk-tip" });
    tipEl.hidden = true;
    document.body.appendChild(tipEl);
  }
  return tipEl;
}

function place(target) {
  const tip = tipNode();
  const rect = target.getBoundingClientRect();
  tip.style.left = "0px";
  tip.style.top = "0px";
  tip.style.width = "";
  tip.hidden = false;
  const w = tip.offsetWidth;
  const h = tip.offsetHeight;
  const vw = document.documentElement.clientWidth;
  const vh = globalThis.innerHeight;
  const x = Math.max(8, Math.min(rect.left + rect.width / 2 - w / 2, vw - w - 8));
  const below = rect.bottom + 6 + h <= vh - 8;
  let above = rect.top - 6 - h >= 8;
  if ((target._pkRows || target._pkCard) && below) above = false;
  const y = above ? rect.top - 6 - h : below ? rect.bottom + 6 : Math.max(8, Math.min(rect.bottom + 6, vh - h - 8));
  if (target._pkRows) tip.style.width = `${w}px`;
  tip.style.left = `${Math.round(x)}px`;
  tip.style.top = `${Math.round(y)}px`;
}

function show(target) {
  wire();
  const tip = tipNode();
  tipFor = target;
  tip.replaceChildren();
  tip.classList.remove("pk-tip--rows", "pk-tip--card");
  if (target._pkCard) {
    const card = target._pkCard;
    tip.classList.add("pk-tip--card");
    tip.appendChild(el("div", "pk-tip__hd", card.head));
    for (const row of card.rows) {
      const line = el("div", "pk-tip__row", null, el("span", "pk-tip__k", row[0]), el("span", "pk-tip__v", row[1]));
      if (row[2]) line.appendChild(el("span", `tl-pill tl-pill--${row[2]}`, { "aria-hidden": "true" }));
      tip.appendChild(line);
    }
    if (card.note) tip.appendChild(el("div", "pk-tip__note", card.note));
  } else if (target._pkRows) {
    tip.classList.add("pk-tip--rows");
    const list = el("dl", "pk-tip__rows");
    for (const row of target._pkRows) list.append(el("dt", null, row[0]), el("dd", "mono", row[1]));
    tip.appendChild(list);
  } else {
    tip.textContent = target.getAttribute("data-pk-tip");
  }
  place(target);
}

function hide() {
  tipFor = null;
  if (tipEl) tipEl.hidden = true;
}

function wire() {
  if (wired) return;
  wired = true;
  document.addEventListener("pointerdown", (e) => {
    lastPointer = e.pointerType || "mouse";
  }, true);
  document.addEventListener("mouseover", (e) => {
    const t = e.target.closest && e.target.closest("[data-pk-tip]");
    if (t && t !== tipFor && lastPointer === "mouse") show(t);
  });
  document.addEventListener("mouseout", (e) => {
    const t = e.target.closest && e.target.closest("[data-pk-tip]");
    if (t && t === tipFor && !t.contains(e.relatedTarget)) hide();
  });
  document.addEventListener("focusin", (e) => {
    const t = e.target.closest && e.target.closest("[data-pk-tip]");
    if (t && lastPointer !== "touch") show(t);
  });
  document.addEventListener("focusout", (e) => {
    const t = e.target.closest && e.target.closest("[data-pk-tip]");
    if (t && t === tipFor) hide();
  });
  document.addEventListener("click", (e) => {
    const t = e.target.closest && e.target.closest("[data-pk-tip]");
    if (t && (lastPointer === "touch" || lastPointer === "pen")) {
      if (tipFor === t) hide();
      else show(t);
    } else if (!t && tipFor && lastPointer !== "mouse") hide();
  });
  document.addEventListener("keydown", (e) => {
    if (e.key === "Escape") hide();
  }, true);
  globalThis.addEventListener("scroll", () => {
    if (tipFor) hide();
  }, true);
}

export const hidePkTip = hide;

// A tooltip text on a node. With no `aria` false, a node with no text of its own gets it as its `aria-label`.
export function pkTip(node, text, aria) {
  wire();
  if (text) node.setAttribute("data-pk-tip", text);
  else node.removeAttribute("data-pk-tip");
  if (aria !== false && text && !node.getAttribute("aria-label") && !node.textContent.trim()) node.setAttribute("aria-label", text);
  return node;
}

// A tooltip card. `line` is the one-line text for a screen reader.
export function pkCard(node, card, line) {
  wire();
  node._pkCard = card;
  node.setAttribute("data-pk-tip", line);
  node.setAttribute("aria-label", line);
  return node;
}

// A tooltip with rows of a name and a value.
export function pkTipRows(node, rows, label) {
  wire();
  node._pkRows = rows;
  const text = rows.map((r) => `${r[0]} ${r[1]}`).join(", ");
  node.setAttribute("data-pk-tip", text);
  node.setAttribute("aria-label", `${label || "Details"}: ${text}`);
  return node;
}

const TONES = { neutral: "", ok: " badge--ok", bad: " badge--bad", warn: " badge--warn", muted: " pk-muted", run: " badge--run" };

// A pastille: a small badge with a tone and a tooltip.
export function pastille(text, tone, tipText) {
  const s = el("span", `badge pk-pastille${TONES[tone || "neutral"] || ""}`, text);
  if (tipText) {
    pkTip(s, tipText, false);
    s.setAttribute("aria-label", tipText);
  }
  return s;
}
