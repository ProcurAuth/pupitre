// The command preview (12.8). While the run panel is idle, the terminal shows the command of the next press. This module builds that
// terminal and puts the colour parts in it. A token that changes flashes for 600 ms: the `--limit` value, the playbook path, the
// inventory path and the whole `-e` block (the block flashes once, also when only one value of it changes).
//
//   const preview = createPreview(parent)
//   preview.update(text, pairKey)   `pairKey` names the pair: the `-e` block makes no flash when the pair changes (its keys are other keys).

import { el } from "../kit.js";
import { partSpan } from "../terminal/dom.js";
import { prefs } from "../terminal/view.js";
import { commandParts } from "./parts.js";

export const FLASH_MS = 600;

// The tokens of the last preview, with the time of their last flash. It lives for the page, so a rebuild of the tab keeps a flash that began.
let memory = null;

export function createPreview(parent) {
  const root = el("div", "tm19", { "data-tm": "none" });
  const box = el("div", "tm19__box");
  const scr = el("div", "tm19__scr", { role: "log", "aria-label": "Output of ansible-playbook", tabindex: "0", id: "tm-scr" });
  scr.classList.toggle("is-wrap", prefs.wrap);
  const inner = el("div", "tm19__in");
  const first = el("div", "tml tml--cmd tml--p1", { "data-tm-cmd": "" });
  inner.append(first, el("div", "tml tml--cmd", " "), el("div", "tml tml--cmd t-dim", "No output yet"));
  scr.appendChild(inner);
  box.appendChild(scr);
  root.appendChild(box);
  parent.appendChild(root);

  function update(text, pairKey) {
    const mem = memory;
    const same = !!mem && mem.pair === pairKey;
    const next = { pair: pairKey, tokens: {}, groups: {}, flashed: {} };
    const now = Date.now();
    const flash = (node, key, changed) => {
      if (changed) next.flashed[key] = now;
      else if (mem && mem.flashed[key] && now - mem.flashed[key] < FLASH_MS) next.flashed[key] = mem.flashed[key];
      else return;
      node.classList.add("t-flash");
      node.style.animationDelay = `-${now - next.flashed[key]}ms`;
    };
    while (first.firstChild) first.removeChild(first.firstChild);
    let group = null;
    let groupKey = "";
    for (const [piece, cls, token, groupName, path] of commandParts(text)) {
      const node = partSpan(cls, piece, path);
      if (groupName) {
        if (!group || groupKey !== groupName) {
          group = el("span", "t-var", { "data-tk": groupName });
          groupKey = groupName;
          first.appendChild(group);
        }
        group.appendChild(node);
        continue;
      }
      group = null;
      groupKey = "";
      if (token && token !== "check") {
        node.setAttribute("data-tk", token);
        next.tokens[token] = piece;
        flash(node, token, !!mem && mem.tokens[token] !== undefined && mem.tokens[token] !== piece);
      }
      first.appendChild(node);
    }
    for (const g of first.querySelectorAll(".t-var")) {
      const key = g.getAttribute("data-tk");
      const value = g.textContent;
      next.groups[key] = value;
      flash(g, key, same && mem.groups[key] !== value);
    }
    memory = next;
  }

  return { root, scr, first, update, destroy: () => root.remove() };
}

// For the tests: forget the tokens of the last preview.
export function resetPreviewMemory() {
  memory = null;
}
