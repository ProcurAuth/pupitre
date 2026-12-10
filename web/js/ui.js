// The shared controls (12.21, 12.23): the popover and its menu item, the modal dialog, the tooltip and the info button.
// The look is in design.css (.pop, .mi, .back, .dlg, .tip, .i). Each element comes from the kit: no HTML string.

import { el, ic } from "./kit.js";
import { focusables, moveInList, trapTab } from "./focus.js";

let tipEl = null;
let tipFor = null;
let openPop = null; // { el, btn }
let modal = null; // { back, opener }
let wired = false;

function ensureGlobalListeners() {
  if (wired) return;
  wired = true;
  document.addEventListener("mousedown", (event) => {
    if (openPop && !openPop.el.contains(event.target) && !openPop.btn.contains(event.target)) closePopover();
    if (tipEl && tipFor && !tipFor.contains(event.target)) hideTip();
  });
  document.addEventListener("keydown", (event) => {
    if (event.key !== "Escape") return;
    if (modal) {
      closeModal();
    } else if (tipEl) {
      hideTip();
    } else if (openPop) {
      const btn = closePopover();
      if (btn) btn.focus();
    }
  });
  let width = globalThis.innerWidth;
  globalThis.addEventListener("resize", () => {
    if (globalThis.innerWidth === width) return;
    width = globalThis.innerWidth;
    closePopover();
    hideTip();
  });
}

// --- tooltip --------------------------------------------------------------------------------------------------------------------------------

const NATIVE_FOCUS = new Set(["BUTTON", "INPUT", "SELECT", "TEXTAREA", "A"]);

// Show a tooltip under a node. The node gets aria-describedby while the tooltip shows (12.21).
export function showTip(node, text) {
  ensureGlobalListeners();
  hideTip();
  tipEl = el("div", "tip", { role: "tooltip", id: "tip" }, String(text));
  document.body.appendChild(tipEl);
  const rect = node.getBoundingClientRect();
  const width = tipEl.offsetWidth;
  tipEl.style.left = `${Math.max(8, Math.min(globalThis.innerWidth - width - 8, rect.left - 4))}px`;
  tipEl.style.top = `${rect.bottom + 6}px`;
  node.setAttribute("aria-describedby", "tip");
  tipFor = node;
}

export function hideTip() {
  if (tipEl) {
    tipEl.remove();
    tipEl = null;
  }
  if (tipFor) {
    tipFor.removeAttribute("aria-describedby");
    tipFor = null;
  }
}

// A tooltip on hover and on focus (12.21). `text` is a text or a function that gives the text. A node that is not a button, a field or a
// link gets tabindex 0, so the keyboard reaches the tooltip.
export function tip(node, text) {
  ensureGlobalListeners();
  if (!NATIVE_FOCUS.has(node.tagName) && !node.hasAttribute("tabindex")) node.setAttribute("tabindex", "0");
  const show = () => showTip(node, typeof text === "function" ? text() : text);
  node.addEventListener("mouseenter", show);
  node.addEventListener("focus", show);
  node.addEventListener("mouseleave", hideTip);
  node.addEventListener("blur", hideTip);
  return node;
}

// The info button of a label that needs an explanation (12.23). A hover, a focus or a press shows the text. Escape or a press elsewhere hides it.
export function infoButton(name, text) {
  const button = el("button", "i", { type: "button", "aria-label": `Description of ${name}` }, "i");
  button.addEventListener("mouseenter", () => showTip(button, text));
  button.addEventListener("focus", () => showTip(button, text));
  button.addEventListener("mouseleave", hideTip);
  button.addEventListener("blur", hideTip);
  button.addEventListener("click", () => {
    if (tipFor === button) hideTip();
    else showTip(button, text);
  });
  return button;
}

// --- popover and menu item ----------------------------------------------------------------------------------------------------

// Close the open popover. It gives the button that opened it, or undefined.
export function closePopover() {
  if (!openPop) return undefined;
  const { el: node, btn } = openPop;
  openPop = null;
  node.remove();
  btn.setAttribute("aria-expanded", "false");
  btn.classList.remove("is-joined-open");
  return btn;
}

export function popoverOpen() {
  return openPop ? openPop.el : null;
}

const ITEMS = ".mi,.menu__item";
const FIRST = `input[type=text],input:not([type]),${ITEMS}`;

// Put a box under its button, or above it when it does not fit below and fits above (12.22: a button in the bottom bar).
function placeBox(box, btn, right) {
  const rect = btn.getBoundingClientRect();
  const vw = globalThis.innerWidth;
  const vh = globalThis.innerHeight;
  const width = box.offsetWidth;
  box.style.left = `${Math.max(8, Math.min(vw - width - 8, right ? rect.right - width : rect.left))}px`;
  const height = box.offsetHeight;
  if (rect.bottom + 4 + height > vh - 8 && rect.top - 4 - height >= 8) box.style.top = `${rect.top - 4 - height}px`;
  else box.style.top = `${rect.bottom + 4}px`;
}

// Place the open popover again. A caller that changes the rows of its box calls it, so that a box above its button keeps its bottom edge.
export function placePopover() {
  if (openPop && !openPop.joined) placeBox(openPop.el, openPop.btn, openPop.right);
}

// Open a popover under a button. `cls` is the class of the box (a class that starts with "menu" makes a menu). `build(box)` fills the box.
// `opts.right`: the right edge of the box follows the button. `opts.joined`: the box hangs under the button with its width.
// `opts.closeOnTab`: Tab closes the popover (the default for a menu). A second press on the same button closes the popover and gives null.
// The focus goes to the first field or the first item. ArrowDown and ArrowUp move the focus. Escape closes it and gives the focus back to the button (12.21).
export function popover(btn, cls, build, opts) {
  ensureGlobalListeners();
  const o = opts || {};
  const same = openPop && openPop.btn === btn;
  closePopover();
  hideTip();
  if (same) return null;
  const isMenu = !!cls && cls.indexOf("menu") === 0;
  const box = el("div", `${isMenu ? "" : "pop "}${cls || ""}`.trim());
  if (isMenu) box.setAttribute("role", "menu");
  build(box);
  if (isMenu && !o.joined) box.style.width = "max-content";
  document.body.appendChild(box);
  btn.setAttribute("aria-expanded", "true");
  const rect = btn.getBoundingClientRect();
  const vw = globalThis.innerWidth;
  const vh = globalThis.innerHeight;
  let width = box.offsetWidth;
  const phone = vw <= 760;
  if (o.joined) {
    width = phone ? vw - 8 : Math.min(Math.max(Math.round(rect.width), 300), vw - 8);
    box.style.width = `${width}px`;
    box.style.maxWidth = `${width}px`;
    btn.classList.add("is-joined-open");
    box.style.left = `${phone ? 4 : Math.max(4, Math.min(rect.left, vw - width - 4))}px`;
    box.style.top = `${rect.bottom - 1}px`;
    box.style.maxHeight = `${Math.max(200, Math.min(520, vh - rect.bottom - 12))}px`;
  } else {
    placeBox(box, btn, o.right === true);
  }
  openPop = { el: box, btn, right: o.right === true, joined: o.joined === true };
  const closeOnTab = o.closeOnTab === undefined ? isMenu : o.closeOnTab;
  box.addEventListener("keydown", (event) => {
    if (event.key === "Tab" && closeOnTab) {
      // Tab leaves the menu: the focus goes back to the button, and the Tab then moves on from it.
      const button = closePopover();
      if (button) button.focus();
      return;
    }
    const items = [...box.querySelectorAll(ITEMS)].filter((x) => !x.disabled && !x.hidden);
    if (items.length) moveInList(event, items);
  });
  const first = box.querySelector(FIRST);
  if (first) first.focus();
  return box;
}

// A row of a menu: a button with role="menuitem". `opts`: icon (an id of the sprite), disabled, title, onClick.
export function menuItem(label, opts) {
  const o = opts || {};
  const item = el("button", "mi", { type: "button", role: "menuitem" });
  if (o.icon) item.appendChild(ic(o.icon));
  item.appendChild(el("span", "n", String(label)));
  if (o.disabled) item.disabled = true;
  if (o.title) item.setAttribute("title", o.title);
  if (typeof o.onClick === "function") item.addEventListener("click", o.onClick);
  return item;
}

// --- modal dialog -------------------------------------------------------------------------------------------------------------------

function appRoot() {
  return document.getElementById("app");
}

// Open a modal dialog (12.21). `body` is a node, `foot` is a list of buttons, `opener` is the control that has the focus again at close.
// The page under the dialog is inert. Tab and Shift+Tab stay in the dialog. The focus goes to the first field, or to the primary button.
export function openModal(title, body, foot, opener) {
  ensureGlobalListeners();
  closeModal();
  closePopover();
  hideTip();
  const dlg = el("div", "dlg", { role: "dialog", "aria-modal": "true", "aria-labelledby": "dlg-t" });
  const head = el("div", "dlg__h", { id: "dlg-t" }, String(title));
  const main = el("div", "dlg__b");
  main.appendChild(body);
  const buttons = el("div", "dlg__f");
  for (const button of foot || []) buttons.appendChild(button);
  dlg.append(head, main, buttons);
  const back = el("div", "back");
  back.appendChild(dlg);
  document.body.appendChild(back);
  back.addEventListener("mousedown", (event) => {
    if (event.target === back) closeModal();
  });
  dlg.addEventListener("keydown", (event) => trapTab(event, dlg));
  const root = appRoot();
  if (root) root.setAttribute("inert", "");
  modal = { back, opener: opener || null };
  const fields = focusables(dlg).filter((x) => ["INPUT", "SELECT", "TEXTAREA"].includes(x.tagName));
  const target = fields[0] || buttons.querySelector(".btn--primary") || buttons.querySelector("button");
  if (target) target.focus();
  return dlg;
}

export function closeModal() {
  if (!modal) return;
  const { back, opener } = modal;
  modal = null;
  back.remove();
  const root = appRoot();
  if (root) root.removeAttribute("inert");
  if (opener && document.body.contains(opener)) opener.focus();
}

export function modalOpen() {
  return modal ? modal.back : null;
}

// Remove each popover, tooltip and modal. The page calls it when it shows another view.
export function closeOverlays() {
  closeModal();
  closePopover();
  hideTip();
}
