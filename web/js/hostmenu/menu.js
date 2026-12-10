// The host chip and the host menu (12.4). The chip is one button at the right end of the tab row. The menu is a popover under the chip.
// The data come from the pair view (pair.js). A tick or a clear writes `hosts` in the address (12.19); the tabs follow the address.

import { clear, el, ic, ico } from "../kit.js";
import { getState, onState, setState } from "../state.js";
import { placePopover, popover, popoverOpen } from "../ui.js";
import { CHIP_TITLE, NO_SELECTION_TITLE, PATTERN_TITLE, chipModel, groupsOf, groupState, initialOpen, isLive, selectedHosts, toggled } from "./model.js";
import { getPair, onPair } from "./pair.js";

// The model of the chip now. `unreadable` and `live` come from the pair view.
export function currentChip() {
  const pair = getPair();
  // Before the first answer of the pair view, the chip waits: it shows an ellipsis and is off.
  if (!pair) return { total: 0, count: 0, text: "\u2026", label: "Hosts", warnNone: false, warnPattern: false, disabled: true, title: CHIP_TITLE, loading: true };
  const { targeted, hosts_unreadable: unreadable, state, refused_files: refusedFiles } = pair.data;
  return chipModel({ targeted, selected: selectedHosts(getState(), targeted), unreadable, live: isLive(state), refused: refusedFiles.length });
}

// Write the chip: the amber dots, the text `n / N hosts`, the chevron. The text of `hm` goes away on a phone (12.22).
export function paintChip(chip, model) {
  clear(chip);
  if (model.warnNone) chip.appendChild(el("span", "dt dt--warn", { title: NO_SELECTION_TITLE, "data-hosts-warn": "none" }));
  if (model.warnPattern) chip.appendChild(el("span", "dt dt--warn", { title: PATTERN_TITLE, "data-hosts-warn": "pattern" }));
  chip.append(el("span", null, model.text), el("span", "hm", " hosts"), ico("h-chevron-down"));
  chip.setAttribute("aria-label", model.label);
  chip.title = model.title;
  chip.disabled = model.disabled;
}

// Make the chip button. The caller puts it in the tab row and calls paintChip() when the data change.
export function buildChip() {
  const chip = el("button", "btn btn--hosts", { type: "button", id: "host-chip", "aria-haspopup": "true", "aria-expanded": "false" });
  chip.addEventListener("click", () => openHostMenu(chip));
  paintChip(chip, currentChip());
  return chip;
}

// The open groups of the menu. A group that holds a selected host is open when the menu opens (12.4).
let openGroups = {};

// The keys that move the focus between the boxes and the group buttons of the menu (12.21). A host row is a label: the popover
// cannot focus it, so the menu moves the focus itself.
export function moveFocus(event, box) {
  const items = [...box.querySelectorAll("input[type=checkbox],button[aria-expanded]")];
  if (!items.length) return false;
  const at = items.indexOf(document.activeElement);
  let to = -1;
  if (event.key === "ArrowDown") to = at < 0 ? 0 : (at + 1) % items.length;
  else if (event.key === "ArrowUp") to = at < 0 ? items.length - 1 : (at - 1 + items.length) % items.length;
  else if (event.key === "Home") to = 0;
  else if (event.key === "End") to = items.length - 1;
  if (to < 0) return false;
  event.preventDefault();
  items[to].focus();
  return true;
}

function hostRow(host, selected, depth, write) {
  const row = el("label", "mi");
  row.style.paddingLeft = `${8 + depth * 16}px`;
  const check = el("input", null, { type: "checkbox", "aria-label": host.host });
  check.checked = selected.has(host.host);
  check.addEventListener("change", () => write([host.host], check.checked));
  const dots = el("span", "r");
  if (host.held_by) dots.appendChild(el("span", "dt dt--running", { title: "A live run holds this host" }));
  if (host.last_failed) dots.appendChild(el("span", "dt dt--failed", { title: "The newest run failed on this host" }));
  row.append(check, el("span", "n mono", host.host), dots);
  return row;
}

function groupRow(group, selected, write, reopen) {
  const state = groupState(group, [...selected]);
  const isOpen = !!openGroups[group.name];
  const row = el("div", "mi");
  row.style.paddingLeft = "8px";
  const arrow = el("button", "mi", { type: "button", "aria-expanded": String(isOpen), "aria-label": `Show ${group.name}` }, ic(isOpen ? "i-down" : "i-right"));
  arrow.style.width = "auto";
  arrow.style.minHeight = "26px";
  arrow.style.padding = "0 2px";
  arrow.addEventListener("click", () => {
    openGroups[group.name] = !isOpen;
    reopen(arrow.getAttribute("aria-label"));
  });
  const check = el("input", null, { type: "checkbox", "aria-label": group.name });
  check.checked = state.checked;
  check.indeterminate = state.indeterminate;
  check.addEventListener("change", () => write(group.hosts, check.checked));
  row.append(arrow, check, el("span", "n mono", group.name), el("span", "r", `${state.n} / ${state.m}`));
  return row;
}

// Open the menu under the chip. A second press on the chip closes it.
export function openHostMenu(chip) {
  const pair = getPair();
  if (!pair || chip.disabled) return null;
  let list = null;
  const start = pair.data.targeted;
  openGroups = initialOpen(groupsOf(start), selectedHosts(getState(), start));

  // A tick or a clear of some hosts writes the new list. An empty list is `sel=none` in the address.
  function write(names, on) {
    const { targeted } = getPair().data;
    setState({ hosts: toggled(selectedHosts(getState(), targeted), targeted, names, on) });
  }

  // Build the rows. `keep` is the aria-label of the control that gets the focus again (12.4).
  function fill(keep) {
    const live = getPair();
    if (!live) return;
    const { targeted } = live.data;
    const selected = new Set(selectedHosts(getState(), targeted));
    const byName = new Map(targeted.map((h) => [h.host, h]));
    const groups = groupsOf(targeted);
    clear(list);
    if (groups.length <= 1) {
      for (const g of groups) for (const name of g.hosts) list.appendChild(hostRow(byName.get(name), selected, 0, write));
    } else {
      for (const g of groups) {
        list.appendChild(groupRow(g, selected, write, fill));
        if (openGroups[g.name]) for (const name of g.hosts) list.appendChild(hostRow(byName.get(name), selected, 1, write));
      }
    }
    if (keep) {
      const again = [...list.querySelectorAll("input,button")].find((x) => x.getAttribute("aria-label") === keep);
      if (again) again.focus();
    }
    // A change of the rows changes the height: a box above the chip keeps its bottom edge (12.22).
    placePopover();
  }

  // The rows come before the box is placed: the place of the box (below the chip, or above it in the bottom bar of a phone, 12.22)
  // depends on its height. A later change of the rows places the box again.
  const box = popover(chip, "pop--hosts", (pop) => {
    pop.setAttribute("role", "group");
    pop.setAttribute("aria-label", "Hosts");
    list = el("div", "pop__l");
    pop.appendChild(list);
    fill(null);
  });
  if (!box) return null;
  const first = list.querySelector("input[type=checkbox],button[aria-expanded]");
  if (first) first.focus();
  box.addEventListener("keydown", (event) => moveFocus(event, box));

  // The menu follows the pair view and the address while it stays open. The focus stays on the control that changed.
  const offs = [];
  const follow = () => {
    if (popoverOpen() !== box) {
      offs.forEach((off) => off());
      return;
    }
    const active = document.activeElement;
    fill(active && box.contains(active) ? active.getAttribute("aria-label") : null);
  };
  offs.push(onPair(follow), onState(follow));
  return box;
}
