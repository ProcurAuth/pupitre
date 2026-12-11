// The entry of the page (12.1). The shell holds no data. The page shows nothing until GET /api/session answers (5.8).
// Order: the sprite of the icons, the session, the address (12.19), the tree (for the names of the address), then the views.

import { ApiError, api } from "./api.js";
import { OFFLINE_TEXT, installOfflineLine, notFoundView, reportError, setTopLine } from "./errors.js";
import { clear, el } from "./kit.js";
import { mountDetailsTab, mountHeader, mountHistoryTab, mountHostsTab, mountRules, mountRunTab, mountTabs, mountVolume } from "./mount.js";
import { assetUrl, loadSession } from "./session.js";
import { checkItems, fillPair, getState, initState, markNotFound, onState, setState } from "./state.js";
import { startPoll } from "./poll.js";
import { closeOverlays } from "./ui.js";

const SESSION_RETRY_MS = 3000;
const SVG_NS = "http://www.w3.org/2000/svg";

// The symbols of icons.svg go in the page as one hidden svg, so each icon uses a local reference (<use href="#i-key">).
async function loadSprite() {
  try {
    const answer = await fetch(assetUrl("icons.svg"), { credentials: "same-origin" });
    if (!answer.ok) return;
    const doc = new DOMParser().parseFromString(await answer.text(), "image/svg+xml");
    if (doc.documentElement.nodeName !== "svg") return;
    const sprite = document.createElementNS(SVG_NS, "svg");
    sprite.setAttribute("aria-hidden", "true");
    sprite.setAttribute("focusable", "false");
    sprite.setAttribute("width", "0");
    sprite.setAttribute("height", "0");
    sprite.setAttribute("id", "sprite");
    sprite.style.position = "absolute";
    for (const symbol of doc.querySelectorAll("symbol")) sprite.appendChild(document.importNode(symbol, true));
    document.body.prepend(sprite);
  } catch (error) {
    console.error(error);
  }
}

// Fetch the session. A lost network or a busy server (503) is polled again until an answer comes. Another error stops the load:
// the page shows the error line and sends no write (12.1, 12.20).
function waitForSession() {
  return new Promise((resolve) => {
    let handle = null;
    async function attempt() {
      try {
        const session = await loadSession();
        if (handle) handle.stop();
        setTopLine(null);
        resolve(session);
      } catch (error) {
        if (!(error instanceof ApiError)) {
          // The answer is not the session of 5.8: the page stops.
          setTopLine(`The page cannot start. ${error.message}`, "alert");
          if (handle) handle.stop();
          resolve(null);
        } else if (error.code === "network_error") {
          setTopLine(OFFLINE_TEXT);
        } else if (error.retryable) {
          setTopLine(`${error.message} (${error.code})`, "alert");
        } else {
          const plan = reportError(error, { load: true });
          setTopLine(plan.toast || `${error.message} (${error.code})`, "alert");
          if (handle) handle.stop();
          resolve(null);
        }
      }
    }
    handle = startPoll("session", attempt, { intervalMs: SESSION_RETRY_MS });
  });
}

// The names of the address (12.19): an inventory or a playbook that the tree does not have gives the Not found view.
// With no `inv` and no `pb`, the page selects the first of each.
async function resolveAddress() {
  const state = getState();
  if (state.notFound || state.page) return;
  try {
    const tree = await api.get("api/tree");
    const reason = checkItems(state, tree);
    if (reason) {
      markNotFound(reason);
      return;
    }
    const patch = fillPair(state, tree);
    if (Object.keys(patch).length) setState(patch);
  } catch (error) {
    reportError(error, { load: true });
  }
}

const key = (s) => (s.notFound ? "not-found" : s.page ? `page:${s.page}` : `tab:${s.tab}|${s.inv}|${s.pb}`);

const TAB_MOUNTS = { run: mountRunTab, details: mountDetailsTab, history: mountHistoryTab, hosts: mountHostsTab };

function showDefect(error) {
  console.error(error);
  setTopLine(`The page has a defect: ${error.message}`, "alert");
}

// Build the view of the current state in main#app-main. The header stays.
function renderView(main) {
  closeOverlays();
  clear(main);
  const state = getState();
  try {
    if (state.notFound) {
      main.appendChild(notFoundView());
    } else if (state.page === "rules") {
      mountRules(main);
    } else if (state.page === "volume") {
      mountVolume(main);
    } else {
      const row = el("div", "v18-tabs", { id: "tab-row" });
      const panel = el("div", "v18-mpanel", { id: "tab-panel", role: "tabpanel" });
      main.appendChild(el("div", "page", null, row, panel));
      mountTabs(row);
      TAB_MOUNTS[state.tab](panel);
    }
  } catch (error) {
    showDefect(error);
  }
}

async function start() {
  installOfflineLine();
  await loadSprite();
  const session = await waitForSession();
  if (!session) return;
  document.title = "Pupitre";
  const icon = document.querySelector('link[rel="icon"]');
  if (icon) {
    icon.setAttribute("type", "image/svg+xml");
    icon.setAttribute("href", assetUrl("favicon.svg"));
  }
  initState({ runnerEnabled: session.runner.enabled, readOnly: session.read_only });
  const app = document.getElementById("app");
  const header = el("header", null, { id: "app-header" });
  const main = el("main", null, { id: "app-main", tabIndex: -1 });
  app.append(header, main);
  try {
    mountHeader(header);
  } catch (error) {
    showDefect(error);
  }
  await resolveAddress();
  renderView(main);
  onState((next, prev) => {
    if (key(next) !== key(prev)) renderView(main);
  });
}

start().catch((error) => showDefect(error));
