// The body of the Run tab (12.6). Two columns above two full-width rows: the card of the Run variables with the SSH note, the run
// panel, the Rollout row and the block `Ansible options`. The model (run/model.js) holds the data. This module draws it.

import { ApiError } from "../api.js";
import { reportError } from "../errors.js";
import { el, ico } from "../kit.js";
import { displayCommand } from "../command/grammar.js";
import { setPairVars } from "../hostmenu/pair.js";
import { onHoverCheck, isHoverCheck } from "./actions.js";
import { createOptionsBlock } from "../options/block.js";
import { onState, setState } from "../state.js";
import { currentModel } from "./model.js";
import { createPanel } from "./panel.js";
import { rolloutBlock } from "./rollout.js";
import { varRow } from "./vars.js";

let teardown = null;

const SSH_TEXT = "An SSH key is needed for the hosts that connect over SSH. You choose it when you click Check or Apply. It never leaves this page in clear.";

// The parts of the pair view that decide the rows of the card. A change of another part keeps the fields (and the focus).
const signature = (rows) => JSON.stringify(rows.map((r) => [r.name, r.type, r.read_only, r.hidden, r.file, r.line, r.required, r.kind, r.description, r.host_mark]));

export function mountRun(node) {
  if (teardown) teardown();
  const model = currentModel();
  // The frozen CSS styles the Run tab through this class of the tab panel.
  node.classList.add("is-run");
  const grid = el("div", "rn19");
  const left = el("div", "rn19__l");
  const right = el("div", "rn19__r");
  const card = el("div", "card");
  left.appendChild(card);
  const panel = createPanel(right);
  grid.append(left, right);
  const low = el("div", "rn19__b");
  const rolloutSlot = el("div", "rn19__a");
  const optionsSlot = el("div", "rn19__o");
  low.append(rolloutSlot, optionsSlot);
  node.append(grid, low);
  const options = createOptionsBlock(optionsSlot, { model, onChange: () => model.refresh().catch(() => {}) });

  let sig = "";
  let optionsKey = null; // null: the options are not read yet (an empty selection is a key too)

  const hooks = {
    // A key press changes the preview only (12.6).
    onInput: (row) => {
      paintPanel();
      if (model.pair && model.pair.hosts_vars.includes(row.name)) {
        // The tab row follows the typed value too (12.4): its pair view gets the same values as the Run tab.
        setPairVars(model.hostVars()).catch(() => {});
        model.refresh().catch(() => {});
      }
    },
    // After a write the pair view is read again (12.10).
    onWrite: () => model.refresh().catch(() => {}),
  };

  function paintCard() {
    const rows = model.pair ? model.pair.variables : [];
    const next = signature(rows);
    if (next !== sig) {
      sig = next;
      card.replaceChildren();
      if (!rows.length) card.appendChild(el("div", "none", "No variables"));
      for (const row of rows) card.appendChild(varRow(model, row, hooks));
    }
    card.querySelector(".refl")?.remove();
    const refused = model.pair ? model.pair.refused_files : [];
    if (refused.length) {
      const line = el("div", "refl", { role: "alert" });
      line.appendChild(el("span", null, `${refused.length} ${refused.length === 1 ? "file" : "files"} refused`));
      const details = el("button", null, { type: "button" }, "Details");
      details.addEventListener("click", () => setState({ tab: "details", file: { path: refused[0].path, line: 0 } }));
      const rules = el("button", null, { type: "button", "data-v19-rules-link": "" }, "Rules");
      rules.addEventListener("click", () => setState({ page: "rules" }, { push: true }));
      line.append(details, rules);
      card.appendChild(line);
    }
  }

  // The note is the last child of the left column, so it follows the last row (12.6).
  function paintSsh() {
    left.querySelector("[data-ssh-note]")?.remove();
    if (!model.pair) return;
    const hosts = model.selected();
    if (!model.pair.targeted.some((t) => hosts.includes(t.host) && t.connection === "ssh")) return;
    const note = el("div", "rn19__ssh muted", { role: "note", "data-ssh-note": "" });
    note.append(ico("i-key"), el("p", null, SSH_TEXT));
    left.appendChild(note);
  }

  function paintRollout() {
    rolloutSlot.replaceChildren(rolloutBlock(model.pair, model.selected()));
  }

  function paintPanel() {
    if (model.run && model.run.record) {
      panel.run(model.run);
      return;
    }
    if (!model.pair) return;
    const hosts = model.selected();
    panel.idle({
      text: displayCommand({ mode: isHoverCheck() ? "check" : "apply", inventory: model.inventoryPath(), hosts, vars: model.requestVars(), playbook: model.pb }),
      pairKey: `${model.inv}\n${model.pb}`,
    });
  }

  let lastPair = null;
  function paintAll() {
    paintCard();
    paintSsh();
    if (model.pair !== lastPair) {
      lastPair = model.pair;
      paintRollout();
      const key = `${model.selected().join(",")}`;
      if (key !== optionsKey) {
        optionsKey = key;
        options.load();
      }
    }
    paintPanel();
  }

  const offModel = model.on(paintAll);
  const offHover = onHoverCheck(paintPanel);
  const offState = onState((next, prev) => {
    if (next.tab !== "run") return;
    if (JSON.stringify(next.hosts) !== JSON.stringify(prev.hosts) || next.sel !== prev.sel) model.refresh().catch(fail);
  });
  function fail(error) {
    if (error instanceof ApiError) reportError(error, { load: true });
    else throw error;
  }
  teardown = () => {
    offModel();
    offHover();
    offState();
    options.destroy();
    panel.destroy();
    node.classList.remove("is-run");
    teardown = null;
  };
  model.refresh().catch(fail);
  model.discover();
  if (model.pair) paintAll();
}
