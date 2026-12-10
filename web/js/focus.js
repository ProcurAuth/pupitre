// Focus rules and screen reader helpers (12.21): the items of a menu, the trap of a popup, the tab order of a tab list, a live region.
// The functions that choose an index are pure. The functions that touch the page take the nodes as arguments.

import { el } from "./kit.js";

const FOCUSABLE = 'a[href],button,input,select,textarea,[tabindex]';

// A node that Tab can reach: not disabled, not hidden, not type=hidden, tabindex not -1, with a box on screen.
export function isTabbable(node) {
  if (node.disabled || node.hidden) return false;
  if (node.type === "hidden") return false;
  const tabindex = node.getAttribute("tabindex");
  if (tabindex !== null && Number(tabindex) < 0) return false;
  if (typeof node.getClientRects === "function" && node.getClientRects().length === 0) return false;
  return true;
}

// The nodes in the tab order inside a root, in document order.
export function focusables(root) {
  return [...root.querySelectorAll(FOCUSABLE)].filter(isTabbable);
}

// Tab and Shift+Tab stay in the root (12.21: a popup). It gives true when it handled the event.
export function trapTab(event, root) {
  if (event.key !== "Tab") return false;
  const list = focusables(root);
  if (list.length === 0) {
    event.preventDefault();
    return true;
  }
  const first = list[0];
  const last = list[list.length - 1];
  const active = document.activeElement;
  if (!root.contains(active)) {
    event.preventDefault();
    first.focus();
  } else if (event.shiftKey && active === first) {
    event.preventDefault();
    last.focus();
  } else if (!event.shiftKey && active === last) {
    event.preventDefault();
    first.focus();
  } else {
    return false;
  }
  return true;
}

// The index that an arrow key reaches in a menu (12.21). ArrowDown and ArrowUp wrap. Home and End go to the ends. -1: the key does not move.
export function menuTarget(key, at, count) {
  if (count <= 0) return -1;
  if (key === "Home") return 0;
  if (key === "End") return count - 1;
  if (key === "ArrowDown") return at < 0 ? 0 : (at + 1) % count;
  if (key === "ArrowUp") return at < 0 ? count - 1 : (at - 1 + count) % count;
  return -1;
}

// The index that a key reaches in a tab list. ArrowRight and ArrowLeft wrap. Home and End go to the ends. -1: the key does not move.
export function tabTarget(key, at, count) {
  if (count <= 0) return -1;
  if (key === "Home") return 0;
  if (key === "End") return count - 1;
  if (key === "ArrowRight") return (at + 1) % count;
  if (key === "ArrowLeft") return (at - 1 + count) % count;
  return -1;
}

// Move the focus in a list of nodes with an arrow key. It gives true when it moved the focus.
export function moveInList(event, items) {
  const at = items.indexOf(document.activeElement);
  const target = menuTarget(event.key, at, items.length);
  if (target < 0) return false;
  event.preventDefault();
  items[target].focus();
  return true;
}

// A tab list: only the active tab is in the tab order, and aria-selected follows it (12.21).
export function setActiveTab(tabs, activeIndex) {
  tabs.forEach((tab, i) => {
    tab.setAttribute("aria-selected", i === activeIndex ? "true" : "false");
    tab.setAttribute("tabindex", i === activeIndex ? "0" : "-1");
  });
}

// The arrow keys of a tab list. `select(i)` makes the tab i active. It gives true when it handled the event.
export function tabListKeys(event, tabs, select) {
  const at = tabs.indexOf(document.activeElement);
  const target = tabTarget(event.key, at < 0 ? 0 : at, tabs.length);
  if (target < 0) return false;
  event.preventDefault();
  tabs[target].focus();
  select(target);
  return true;
}

export function prefersReducedMotion() {
  try {
    return globalThis.matchMedia("(prefers-reduced-motion: reduce)").matches;
  } catch (error) {
    return false;
  }
}

let region = null;

// Tell a change to a screen reader through one live region that stays in the page (12.21: the status of a live run, a band, a refusal).
export function announce(message) {
  if (!region || !document.body.contains(region)) {
    region = el("div", "sr-only", { role: "status", "aria-live": "polite", "aria-atomic": "true", id: "announcer" });
    document.body.appendChild(region);
  }
  region.textContent = "";
  region.textContent = String(message);
  return region;
}
