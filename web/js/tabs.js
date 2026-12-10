// The tab row (12.5): the tabs `Run`, `Details`, `History` and `Hosts`, the host chip, and `Check` and `Apply`, or `Stop` during a live run.
// With `runner.enabled = false`, the row has no tab `Run`, no tab `History`, and no `Check`, `Apply` or `Stop`.
//
// The row calls the module run/actions.js (the Run tab) for the press of `Check` and `Apply`, for `Stop`, and for the Check form of the
// command: `hoverCheck(on)` is true while `Check` has the pointer or the focus (12.5, 12.8).

import { clear, el, ic } from "./kit.js";
import { setActiveTab, tabListKeys } from "./focus.js";
import { buildChip, currentChip, paintChip } from "./hostmenu/menu.js";
import { NOT_PERMITTED_TITLE, historyCount, isLive, offReason, runPermitted, tabsFor } from "./hostmenu/model.js";
import { getPair, onPair, refreshPair, selectedHosts } from "./hostmenu/pair.js";
import { actionsState, hoverCheck, onActions, pressRun, stopRun } from "./run/actions.js";
import { session } from "./session.js";
import { getState, onState, setState } from "./state.js";

// The tab that gets the focus after the row is built again (a press of a key on a tab).
let focusTab = null;

// Wait for a node that a tab builds. The Run tab can need a request to show its fields.
function whenFound(find, ms) {
  return new Promise((resolve) => {
    const start = Date.now();
    const look = () => {
      const node = find();
      if (node || Date.now() - start > ms) resolve(node);
      else setTimeout(look, 50);
    };
    look();
  });
}

// A press on `Check` or `Apply` with a required Run variable that is empty gives the focus to the first such field. No popup opens (12.5).
// The Run tab holds the fields, so the row shows it first. The press itself is the work of run/actions.js.
async function press(mode, opener) {
  const missing = actionsState().missing;
  if (missing && getState().tab !== "run") {
    setState({ tab: "run" });
    await whenFound(() => document.querySelector(`#tab-panel [data-var="${CSS.escape(missing)}"]`), 3000);
  }
  pressRun(mode, opener);
}

function checkButton() {
  const button = el("button", "btn", { type: "button", id: "btn-check" }, "Check");
  button.addEventListener("click", () => press("check", button));
  button.addEventListener("mouseenter", () => hoverCheck(true));
  button.addEventListener("focus", () => hoverCheck(true));
  button.addEventListener("mouseleave", () => hoverCheck(false));
  button.addEventListener("blur", () => hoverCheck(false));
  return button;
}

function applyButton() {
  const button = el("button", "btn btn--primary", { type: "button", id: "btn-apply" }, "Apply");
  button.addEventListener("click", () => press("apply", button));
  return button;
}

function stopButton() {
  const button = el("button", "btn btn--danger", { type: "button", id: "btn-stop" }, ic("i-stop"), el("span", null, "Stop"));
  button.addEventListener("click", async () => {
    await stopRun();
    refreshPair();
  });
  return button;
}

// Build the tab row in `row` (div#tab-row). main.js builds it again when the page, the tab, the inventory or the playbook changes.
export function buildTabs(row) {
  const runner = session().runner.enabled;
  const state0 = getState();
  const list = el("div", "v18-mrow", { role: "tablist", "aria-label": "Playbook" });
  const buttons = tabsFor(runner).map((t) => {
    const button = el("button", null, { type: "button", role: "tab", id: `tab-${t.id}`, "data-tab": t.id, "aria-controls": "tab-panel" }, el("span", null, t.label));
    if (t.id === "history" || t.id === "hosts") button.appendChild(el("span", "badge", { "data-count": t.id }));
    return button;
  });
  buttons.forEach((b) => list.appendChild(b));
  const active = buttons.findIndex((b) => b.getAttribute("data-tab") === state0.tab);
  setActiveTab(buttons, active);
  const select = (i) => {
    const id = buttons[i].getAttribute("data-tab");
    if (id !== getState().tab) {
      focusTab = id;
      setState({ tab: id });
    }
  };
  buttons.forEach((b, i) => b.addEventListener("click", () => select(i)));
  list.addEventListener("keydown", (event) => tabListKeys(event, buttons, select));

  const acts = el("div", "acts");
  const chip = buildChip();
  row.append(list, acts);
  const panel = row.nextElementSibling;
  if (panel) panel.setAttribute("aria-labelledby", `tab-${state0.tab}`);
  if (focusTab) {
    const wanted = buttons.find((b) => b.getAttribute("data-tab") === focusTab);
    focusTab = null;
    if (wanted) wanted.focus();
  }

  let layout = null; // "idle", "live" or "off": the buttons that stand next to the chip
  let check = null;
  let apply = null;
  let stop = null;
  const badge = (id) => list.querySelector(`.badge[data-count="${id}"]`);

  function paint() {
    const pair = getPair();
    const model = currentChip();
    paintChip(chip, model);
    const hostsBadge = badge("hosts");
    if (hostsBadge) hostsBadge.textContent = pair ? String(model.total) : "";
    const historyBadge = badge("history");
    if (historyBadge) {
      historyBadge.textContent = pair ? `${historyCount(pair.runs, selectedHosts())}${pair.runsCapped ? "+" : ""}` : "";
    }
    if (!runner) {
      if (layout !== "off") {
        layout = "off";
        clear(acts);
        acts.appendChild(chip);
      }
      return;
    }
    const live = (!!pair && isLive(pair.data.state)) || actionsState().live !== null;
    const want = live ? "live" : "idle";
    if (layout !== want) {
      layout = want;
      clear(acts);
      acts.appendChild(chip);
      if (live) {
        stop = stopButton();
        acts.appendChild(stop);
      } else {
        check = checkButton();
        apply = applyButton();
        acts.append(check, apply);
      }
    }
    if (live) {
      stop.disabled = actionsState().live === null;
      return;
    }
    const why = model.loading ? "" : offReason(model);
    // The session says whether the server permits Apply, and a Check that holds hosts (12.5). The page knows it at load.
    const allowApply = session().runner.allow_apply === true;
    const holds = !!pair && pair.data.holds_hosts === true;
    for (const [b, mode] of [[check, "check"], [apply, "apply"]]) {
      const denied = !runPermitted(mode, allowApply, holds);
      b.disabled = model.loading === true || why !== "" || denied;
      const title = why || (denied ? NOT_PERMITTED_TITLE : "");
      if (title) b.title = title;
      else b.removeAttribute("title");
    }
  }

  paint();
  const subscribe = (on) => {
    const off = on(() => {
      if (!row.isConnected) off();
      else paint();
    });
    return off;
  };
  subscribe(onPair);
  subscribe(onState);
  // The Run tab starts and ends the runs that it shows. The row follows them and reads the pair view again at each change.
  let wasLive = actionsState().live !== null;
  subscribe((fn) =>
    onActions(() => {
      const now = actionsState().live !== null;
      if (now !== wasLive) {
        wasLive = now;
        refreshPair();
      }
      fn();
    }),
  );
}
