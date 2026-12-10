// The Check and Apply popups (12.9). `openRunPopup(mode, opener)` opens the popup of the mode "check" or "apply", or starts a Check
// at once when no selected host uses SSH and the pair needs no vault password. The popup starts the run with POST /api/runs (5.21).

import { ApiError, api } from "../api.js";
import { reportError } from "../errors.js";
import { el } from "../kit.js";
import { setState, stateHref } from "../state.js";
import { errorToast } from "../toast.js";
import { closeModal, openModal } from "../ui.js";
import { mountKeyBlock } from "../keys/key_block.js";
import { startSigning } from "../keys/signing.js";
import { LiveRun } from "./live.js";
import { currentModel, showValue } from "./model.js";

const text = (value) => (typeof value === "boolean" ? String(value) : Array.isArray(value) ? value.join(", ") : String(value));

function kv(body, label, value) {
  const row = el("div", "kv");
  row.appendChild(el("span", null, label));
  row.appendChild(typeof value === "string" ? el("span", null, value) : value);
  body.appendChild(row);
}

// A refusal line: red, role alert (12.9).
const refusal = (message) => el("div", "bad", { role: "alert", "data-refusal": "" }, message);

// The users of the selected SSH hosts, for the key block (10.16).
function sshUsers(model, hosts) {
  return model.pair.targeted.filter((t) => hosts.includes(t.host) && t.connection === "ssh").map((t) => ({ host: t.host, user: t.user }));
}

export function openRunPopup(mode, opener) {
  const model = currentModel();
  const pair = model.pair;
  if (!pair) return;
  const hosts = model.selected();
  const users = sshUsers(model, hosts);
  const apply = mode === "apply";
  const needKey = users.length > 0 || pair.vault_needed;
  if (!apply && !needKey) {
    start(model, mode, hosts, null, null);
    return;
  }
  const body = el("div");
  if (apply) {
    kv(body, "Playbook", model.pb);
    kv(body, "Inventory", model.inv);
    const chips = el("div", "chips");
    for (const h of hosts) chips.appendChild(el("span", "chip mono", h));
    kv(body, `Hosts (${hosts.length})`, chips);
    const params = el("div", "par");
    for (const v of model.requestVars()) params.appendChild(el("span", "mono", `${v.name} = ${typeof v.value === "boolean" ? String(v.value) : showValue(Array.isArray(v.value) ? "list" : "text", v.value)}`));
    for (const row of model.rows()) if (row.type === "boolean" && !row.read_only && !row.hidden && !model.requestVars().some((v) => v.name === row.name)) params.appendChild(el("span", "mono", `${row.name} = ${text(row.current === true)}`));
    kv(body, "Parameters", params.childNodes.length ? params : el("span", "muted", "none"));
  }
  const lines = el("div", "rl", { "data-refusals": "" });
  const kb = el("div", "kb-host");
  body.append(kb, lines);
  const label = apply ? "Apply" : "Check";
  const ok = el("button", "btn btn--primary", { type: "button", id: "confirm-run" }, label);
  const cancel = el("button", "btn", { type: "button" }, "Cancel");
  cancel.addEventListener("click", closeModal);
  let block = null;
  let kept = [];
  const holds = apply || pair.holds_hosts;
  const busy = holds ? model.heldHosts(hosts) : [];
  // The refusal lines of the pair view and of the last answer. `kept` holds the lines of an answer.
  function paint() {
    lines.replaceChildren();
    for (const h of busy) lines.appendChild(refusal(`A run is already running on ${h}.`));
    for (const node of kept) lines.appendChild(node);
    const off = busy.length > 0 || !block || !block.ready();
    if (off) ok.setAttribute("aria-disabled", "true");
    else ok.removeAttribute("aria-disabled");
  }
  block = mountKeyBlock(kb, { hosts, users, needsVault: pair.vault_needed, mode });
  if (block && block.onChange) block.onChange(paint);
  paint();
  ok.addEventListener("click", async () => {
    if (ok.getAttribute("aria-disabled") === "true") return;
    ok.setAttribute("aria-disabled", "true");
    const result = await start(model, mode, hosts, block, (answerLines) => {
      kept = answerLines;
      paint();
    });
    if (result) closeModal();
    else paint();
  });
  openModal(label, body, [cancel, ok], opener);
}

// The lines of an error answer (12.9). It gives the nodes, or null when the error shows no line in the popup.
export function linesOf(error) {
  const extra = error.extra || {};
  if (error.code === "host_busy") return (extra.hosts || []).map((h) => refusal(`A run is already running on ${h.host}.`));
  if (error.code === "runner_busy" && Number.isInteger(extra.limit)) return [refusal(`${extra.limit} runs are running.`)];
  if (error.code === "file_refused") {
    const node = refusal("A file that this run reads is refused. ");
    const rules = el("a", "lnk", { href: stateHref({ page: "rules" }) }, "Rules");
    rules.addEventListener("click", (event) => {
      event.preventDefault();
      closeModal();
      setState({ page: "rules" }, { push: true });
    });
    node.appendChild(rules);
    return [node];
  }
  if (error.code === "invalid_run_request") return (extra.errors || []).map((e) => refusal(e.message || String(e)));
  return null;
}

// Start the run. It gives the LiveRun, or null after a refusal. `block` is the key block or null; `showLines(nodes)` paints the lines.
async function start(model, mode, hosts, block, showLines) {
  const body = { inventory: model.inv, playbook: model.pb, mode, hosts, vars: model.requestVars() };
  let collected = null;
  if (block) {
    collected = await block.collect(body);
    if (!collected) return null;
    Object.assign(body, collected.request || {});
  }
  let answer;
  let retried = false;
  for (;;) {
    try {
      answer = await api.post("api/runs", body);
      break;
    } catch (error) {
      if (error instanceof ApiError && error.code === "seal_key_changed" && !retried && block) {
        retried = true;
        collected = await block.collect(body, { again: true });
        if (!collected) return null;
        Object.assign(body, collected.request || {});
        continue;
      }
      return refused(error, model, showLines);
    }
  }
  return begin(model, answer, collected);
}

// The text of a refusal line without its links.
const lineText = (node) => [...node.childNodes].filter((c) => c.nodeType === 3).map((c) => c.textContent).join("").trim();

// Show a refusal of the start request. It gives null.
function refused(error, model, showLines) {
  if (!(error instanceof ApiError)) throw error;
  const nodes = linesOf(error);
  if (nodes && showLines) {
    showLines(nodes);
    return null;
  }
  // A Check that starts with no popup has no place for the lines: the error toast shows them (12.9).
  if (nodes) {
    for (const node of nodes) errorToast(`${lineText(node)} (${error.code})`);
    model.refresh().catch(() => {});
    return null;
  }
  reportError(error);
  model.refresh().catch(() => {});
  return null;
}

// Show the run that the server started.
function begin(model, answer, collected) {
  const live = new LiveRun(answer.id, { startedHere: true });
  live.command = answer.command;
  model.setRun(live);
  if (collected && collected.channel !== undefined) startSigning(answer, collected.channel, collected.approved);
  setState({ run: null, tab: "run" });
  return live;
}
