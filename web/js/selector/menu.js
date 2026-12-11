// The menu of the selector (12.3): one popover under the button, with the tree volume > inventory > folders > playbooks.
// A press on a playbook row closes the menu and selects the pair. A change of the pair resets the selection of hosts (12.3).

import { reportError } from "../errors.js";
import { clear, el, ico } from "../kit.js";
import { readOnly } from "../session.js";
import { getState, setState } from "../state.js";
import { closePopover, popover, popoverOpen } from "../ui.js";
import { keysToShow, selectorModel } from "./model.js";
import { getTree, onTree, refreshTree } from "./tree.js";

// The state of the groups of the menu, kept from one opening to the next: key -> true or false.
const openState = {};

// The patch that the state takes when the pair changes: the selection of hosts is the default selection, the sub-tab of the Hosts tab is
// `All`, and the run of the pair is the live run or none (12.3).
export function pairPatch(inv, pb) {
  return { inv, pb, hosts: null, sel: null, host: null, thost: null, run: null, overlay: null };
}

function groupRow(key, label, isOpen, level, tag) {
  const row = el("button", `menu__item menu__group v18-g${level}`, { type: "button", role: "menuitem", "aria-expanded": String(isOpen), "data-key": key });
  row.append(el("span", "menu__chevron", ico("h-chevron-right")), ico("h-folder"), el("span", "menu__text mono", label));
  if (tag) row.appendChild(el("span", "v18-vtag", tag));
  return row;
}

function playbookRow(inv, row, current) {
  const on = current.inv === inv && current.pb === row.path;
  const item = el("button", `menu__item v18-opt${on ? " is-current" : ""}`, { type: "button", role: "menuitem", "data-pb": row.path, "data-key": `${inv}|${row.path}` });
  if (on) item.setAttribute("aria-current", "true");
  item.appendChild(el("span", "menu__text mono", { title: row.path }, row.label));
  if (on) item.appendChild(el("span", "menu__check", ico("h-check")));
  item.addEventListener("click", () => {
    closePopover();
    setState(pairPatch(inv, row.path));
  });
  return item;
}

// Fill the tree node. A press on a group row opens or closes it: `refill(key)` builds the rows again with the focus on that row.
function fillTree(tree, model, refill) {
  const current = getState();
  clear(tree);
  const group = (host, key, label, level, tag) => {
    const isOpen = !!openState[key];
    const head = groupRow(key, label, isOpen, level, tag);
    head.addEventListener("click", () => {
      openState[key] = !isOpen;
      refill(key);
    });
    const kids = el("div", "menu__children", { role: "group", "aria-label": label });
    kids.hidden = !isOpen;
    host.append(head, kids);
    return isOpen ? kids : null;
  };
  const walk = (host, inv, rows, level) => {
    for (const row of rows) {
      if (row.kind === "playbook") {
        host.appendChild(playbookRow(inv, row, current));
      } else {
        const kids = group(host, row.key, row.label, level);
        if (kids) walk(kids, inv, row.children, level + 1);
      }
    }
  };
  const volumeKids = group(tree, "vol", model.label, 1, model.tag);
  if (!volumeKids) return;
  for (const inv of model.inventories) {
    const kids = group(volumeKids, inv.key, inv.label, 2);
    if (kids) walk(kids, inv.name, inv.children, 3);
  }
}

// Open the menu. The first press reads the tree; the next presses use the copy and read it again in the background.
export async function openSelector(button) {
  let tree = getTree();
  if (!tree) {
    try {
      tree = await refreshTree();
    } catch (error) {
      reportError(error, {});
      return null;
    }
  } else {
    refreshTree().catch(() => {});
  }
  const state = getState();
  if (state.inv && state.pb) {
    for (const key of keysToShow(selectorModel(tree, readOnly()), state.inv, state.pb)) if (openState[key] === undefined) openState[key] = true;
  }
  if (openState.vol === undefined) openState.vol = true;
  let node = null;
  const refill = (focusKey) => {
    fillTree(node, selectorModel(getTree(), readOnly()), refill);
    if (!focusKey) return;
    const again = [...node.querySelectorAll(".menu__item")].find((x) => x.getAttribute("data-key") === focusKey);
    if (again) again.focus();
  };
  const box = popover(
    button,
    "menu menu--joined swmenu v18-menu",
    (menu) => {
      menu.setAttribute("aria-label", "Playbooks");
      node = el("div", "v18-mtree");
      menu.appendChild(node);
      refill(null);
    },
    { joined: true },
  );
  if (!box) return null;
  const off = onTree(() => {
    if (popoverOpen() !== box) {
      off();
      return;
    }
    const active = document.activeElement;
    refill(active && box.contains(active) ? active.getAttribute("data-key") : null);
  });
  return box;
}
