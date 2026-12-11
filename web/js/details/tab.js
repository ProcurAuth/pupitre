// The Details tab (12.14): a file tree and one file. A playbook shows the Plan view or the Code view. A vars file shows the Variables
// view or the Code view. Any other file shows the Code view. The `Edit` mode shows a text area with colours (12.25).

import { ApiError, api, ifMatch } from "../api.js";
import { reportError } from "../errors.js";
import { getPair, onPair, selectedHosts } from "../hostmenu/pair.js";
import { createCodeView, createEditor } from "../lib/colour/view.js";
import { langOf } from "../lib/colour/tokens.js";
import { clear, el, ico } from "../kit.js";
import { startPoll, stopPoll } from "../poll.js";
import { getTree, onTree, refreshTree } from "../selector/tree.js";
import { readOnly, session } from "../session.js";
import { getState, markNotFound, onState, setState } from "../state.js";
import { toast } from "../toast.js";
import { closePopover, menuItem, popover } from "../ui.js";
import { volumeFacts } from "../volume/model.js";
import { ageText, createdMs } from "../history/model.js";
import { countText, contextHost, isVarsPath, planFailureText, runLabel, viewOf } from "./model.js";
import { createPlanView } from "./plan.js";
import { pastille, pkTipRows } from "./tips.js";
import { createTree } from "./tree.js";
import { createVarsView } from "./vars.js";

const POLL_MS = 2000;
let teardown = null;

const sameRun = (a, b) => JSON.stringify(a) === JSON.stringify(b);

export function mountDetails(node) {
  if (teardown) teardown();
  let dead = false;
  let seq = 0;
  let fileData = null;
  let planData = null;
  let planNote = null; // the line of a failed plan (12.14), or null
  let runData = null; // {record, events, live}
  let runList = [];
  let runsNow = null;
  let key = "";
  const kind = "details-run";

  const pair = () => getPair();
  const pathOf = () => {
    const s = getState();
    return s.file ? s.file.path : s.pb;
  };

  function stop() {
    dead = true;
    stopPoll(kind);
    offPair();
    offState();
    offTree();
    closePopover();
    teardown = null;
  }
  teardown = stop;

  // --- the data ---------------------------------------------------------------------------------------------------------------------

  async function loadRuns() {
    // With the runner off, the run routes give 404 (5.1): the page has no run to list (12.5).
    if (!session().runner.enabled) {
      runList = [];
      runsNow = null;
      return;
    }
    const s = getState();
    const answer = await api.get("api/runs", { inventory: s.inv, playbook: s.pb });
    runList = answer.items;
    runsNow = answer.now;
  }

  // The run that the overlay names, or null (12.14, 12.19).
  function overlayRun() {
    const s = getState();
    const o = s.overlay;
    if (!o || o === "plan") return null;
    if (o === "last") return runList.find((r) => !["starting", "running"].includes(r.status)) || null;
    if (o === "live") return runList.find((r) => ["starting", "running"].includes(r.status)) || null;
    return runList.find((r) => r.id === o) || { id: o, status: "passed" };
  }

  async function loadEvents(id, after, into) {
    let last = after;
    for (;;) {
      const answer = await api.get(`api/runs/${id}/events`, { after: last });
      into.push(...answer.items);
      last = answer.last_seq;
      if (answer.items.length === 0 || answer.complete) return { last, complete: answer.complete };
    }
  }

  async function loadRunData(run) {
    const record = await api.get(`api/runs/${run.id}`);
    const events = [];
    await loadEvents(run.id, 0, events);
    const live = ["starting", "running"].includes(record.status);
    return { record, events, live, last: events.length ? events[events.length - 1].seq : 0 };
  }

  async function tickRun() {
    if (dead || !runData || !runData.live) return;
    try {
      const record = await api.get(`api/runs/${runData.record.id}`);
      const added = [];
      await loadEvents(record.id, runData.last, added);
      if (dead) return;
      const live = ["starting", "running"].includes(record.status);
      const changed = added.length || live !== runData.live || !sameRun(record.counts, runData.record.counts);
      runData = { record, events: runData.events.concat(added), live, last: added.length ? added[added.length - 1].seq : runData.last };
      if (changed) render();
      if (!live) stopPoll(kind);
    } catch (error) {
      if (!(error instanceof ApiError)) throw error;
    }
  }

  async function reload(force) {
    if (dead) return;
    const p = pair();
    const s = getState();
    if (!p || !s.pb) return;
    const path = pathOf();
    const view = viewOf(path, s.pb, s.view, s.file ? s.file.line : 0);
    const here = (seq += 1);
    const nextKey = [path, view, s.edit, s.overlay, s.inv, s.pb].join("|");
    if (!force && nextKey === key && fileData) return;
    key = nextKey;
    stopPoll(kind);
    try {
      const wantsVars = isVarsPath(path) && view === "vars";
      const host = wantsVars ? contextHost(path, p.data.targeted, selectedHosts()) : null;
      const filePromise = api.get("api/files", wantsVars && host ? { path, inventory: s.inv, playbook: s.pb, host } : { path });
      let plan = null;
      let note = null;
      let run = null;
      if (path === s.pb && view === "plan" && !s.edit) {
        await loadRuns();
        const r = overlayRun();
        const query = { inventory: s.inv, playbook: s.pb };
        const h = selectedHosts()[0];
        if (h) query.host = h;
        if (r) query.run = r.id;
        try {
          plan = await api.get("api/plan", query);
        } catch (error) {
          const text = error instanceof ApiError ? planFailureText(error, !!r) : null;
          if (text === null) throw error;
          if (dead || here !== seq) return;
          note = text;
          reportError(error, { load: true });
        }
        if (r) run = await loadRunData(r);
      }
      const file = await filePromise;
      if (dead || here !== seq) return;
      fileData = file;
      planData = plan;
      planNote = note;
      runData = run;
      if (run && run.live) startPoll(kind, tickRun, { intervalMs: POLL_MS, immediate: false });
      render();
    } catch (error) {
      if (!(error instanceof ApiError)) throw error;
      if (dead || here !== seq) return;
      fileData = null;
      planData = null;
      planNote = null;
      runData = null;
      // A file that does not exist gives the Not found view (12.19, 12.20). Another error shows a line in the tab.
      const failure = reportError(error, { load: true });
      if (failure.notFound) markNotFound(`The file ${path} does not exist.`);
      else renderMessage("The file could not be read.");
    }
  }

  // --- the view ---------------------------------------------------------------------------------------------------------------------

  function renderMessage(text) {
    clear(node);
    node.appendChild(el("div", "none", text));
  }

  function filesOfPair() {
    const p = pair();
    const refused = new Set(p.data.refused_files.map((f) => f.path));
    return p.data.used_files.map((f) => ({ ...f, refused: f.refused || refused.has(f.path) }));
  }

  function openFile(path, line) {
    setState({ file: { path, line: line || 0 }, view: null, edit: false });
  }

  function seg(label, items, current, onPick) {
    const g = el("div", "seg", { role: "group", "aria-label": label });
    for (const [value, text] of items) {
      const b = el("button", "seg__b", { type: "button", "data-v18-mode": value, "aria-pressed": current === value ? "true" : "false" }, text);
      b.addEventListener("click", () => onPick(value));
      g.appendChild(b);
    }
    return g;
  }

  function runSelector(selected) {
    const b = el("button", "selector v18-runsel", { type: "button", "aria-haspopup": "menu", "aria-expanded": "false", "aria-label": "Run", "data-v18-runsel": "" });
    const text = el("span", "selector__text");
    b.append(ico("i-play"), text, ico("h-chevron-down"));
    const lastFinal = runList.find((r) => !["starting", "running"].includes(r.status));
    const labelOf = (r) => runLabel(r, r === lastFinal, ["starting", "running"].includes(r.status) ? "now" : ageText(createdMs(r), Date.parse(runsNow)));
    text.textContent = selected ? labelOf(runList.find((r) => r.id === selected.id) || selected) : "Plan only";
    text.title = text.textContent;
    b.addEventListener("click", () => {
      popover(b, "menu menu--joined", (box) => {
        box.appendChild(menuItem("Plan only", { onClick: () => pick("plan") }));
        if (runList.length) box.appendChild(el("div", "menu__sep"));
        for (const r of runList) {
          const item = menuItem(labelOf(r), { onClick: () => pick(r.id) });
          if (selected && selected.id === r.id) item.classList.add("is-current");
          box.appendChild(item);
        }
      }, { joined: true });
    });
    return b;
  }

  function pick(id) {
    closePopover();
    setState({ overlay: id === "plan" ? null : id });
    reload(true);
  }

  function refusalBox(file) {
    const box = el("div", "v18-refuse", { "data-v18-refusal": "" });
    const head = el("div", "v18-refuse__h");
    head.append(pastille("Refused", "bad", "The analysis refuses this file."), el("span", "v18-refuse__t", "The analysis refuses this file. A run that reads it is refused."));
    const rules = el("button", "lnk v18-refuse__r", { type: "button", "data-v19-rules-link": "" }, "Rules");
    rules.addEventListener("click", () => setState({ page: "rules" }, { push: true }));
    head.appendChild(rules);
    box.appendChild(head);
    const list = el("div", "pk-probs v18-probs", { role: "list" });
    for (const p of file.problems) {
      const row = el("div", "pk-prob", { role: "listitem" });
      row.append(el("span", "pk-prob__loc mono", `${p.file.split("/").pop()}:${p.line}`), el("span", "pk-prob__t", p.title));
      row.appendChild(el("span", "pk-prob__c", { title: `Change: ${p.change}` }, el("b", null, "Change: "), document.createTextNode(p.change)));
      list.appendChild(row);
    }
    box.appendChild(list);
    return box;
  }

  function volumeButton() {
    const b = el("button", "btn btn--sm btn--ghost btn--icon v18-vi", { type: "button", "data-v18-volinfo": "" });
    b.appendChild(ico("h-folder"));
    const tree = getTree();
    pkTipRows(b, tree ? volumeFacts(tree, readOnly()).map((f) => [f.label, f.value]) : [["Volume", "unknown"]], "Volume");
    if (!tree) refreshTree().catch(() => {});
    return b;
  }

  // The editor with its write (5.15). The page writes the whole file when the user leaves the text.
  function editorBox(file, main) {
    const holder = el("div", "v18-edbox");
    const notice = el("div", "v18-edn");
    const marks = file.problems.map((p) => p.line);
    const editor = createEditor({
      text: file.text.replace(/\n$/, ""),
      lang: langOf(file.path),
      path: file.path,
      label: `Text of ${file.path}`,
      marks,
      height: globalThis.innerWidth <= 760 ? "380px" : "520px",
      onChange: (text) => writeEdit(text),
    });
    holder.append(editor, notice);
    let etag = file.etag;
    async function writeEdit(text) {
      const body = text.replace(/\n*$/, "\n");
      if (body === file.text) return;
      clear(notice);
      editor.pk.setMarks(file.problems.map((p) => p.line));
      try {
        const answer = await api.put("api/files", { text: body }, ifMatch(etag), { query: { path: file.path } });
        etag = answer.etag;
        file.text = body;
        file.etag = etag;
        file.refused = answer.refused;
        file.problems = answer.problems || [];
        editor.pk.setMarks(file.problems.map((p) => p.line));
        toast(`written to ${file.path}`);
        refreshPair();
        const old = main.querySelector("[data-v18-refusal]");
        if (old) old.remove();
        if (file.refused) holder.before(refusalBox(file));
      } catch (error) {
        if (!(error instanceof ApiError)) throw error;
        if (error.code === "invalid_file") {
          const errors = error.extra.errors || [];
          editor.pk.setMarks(errors.filter((e) => e.line).map((e) => e.line));
          const list = el("div", "pk-probs v18-edn__l", { role: "list", "data-v18-errors": "" });
          for (const e of errors) {
            const row = el("div", "pk-prob", { role: "listitem" });
            row.append(el("span", "pk-prob__loc mono", e.line ? `${file.path.split("/").pop()}:${e.line}` : file.path.split("/").pop()), el("span", "pk-prob__t", e.message));
            list.appendChild(row);
          }
          notice.appendChild(list);
        } else if (error.code === "conflict") {
          const line = el("div", "v18-edn__c", { role: "alert", "data-v18-conflict": "" });
          line.appendChild(el("span", null, "The file changed on the server."));
          const reloadButton = el("button", "btn btn--sm", { type: "button" }, "Reload");
          reloadButton.addEventListener("click", () => reload(true));
          line.appendChild(reloadButton);
          notice.appendChild(line);
        } else reportError(error);
      }
    }
    return { holder, editor };
  }

  function refreshPair() {
    import("../hostmenu/pair.js").then((m) => m.refreshPair()).catch(() => {});
  }

  function render() {
    if (dead) return;
    clear(node);
    const p = pair();
    const s = getState();
    if (!p || !fileData) {
      node.appendChild(el("div", "none", "Loading"));
      return;
    }
    const path = fileData.path;
    const view = viewOf(path, s.pb, s.view, s.file ? s.file.line : 0);
    const isPb = path === s.pb;
    const vars = isVarsPath(path) && !!fileData.vars_view;
    const layout = el("div", "v18-det");
    const extra = s.file && !p.data.used_files.some((f) => f.path === path) ? path : null;
    const tree = createTree(filesOfPair(), extra, path, (to) => openFile(to, 0));
    const main = el("div", "v18-dmain");
    layout.append(tree, main);
    node.appendChild(layout);
    node.classList.add("is-det");

    const bar = el("div", "v18-il", { "data-v18-info": "" });
    const left = el("div", "v18-il__l");
    const right = el("div", "v18-il__r");
    const planOn = isPb && !s.edit && view === "plan" && (planData || planNote);
    if (planOn) {
      left.appendChild(runSelector(runData ? runData.record : null));
      if (planData) left.appendChild(el("span", "v18-il__cnt", { "data-v18-counts": "" }, countText(planData)));
    }
    if (isPb && !s.edit) right.appendChild(seg("View of the playbook", [["plan", "Plan"], ["code", "Code"]], view, (m) => setState({ view: m, file: s.file ? { path, line: 0 } : null })));
    if (isVarsPath(path) && !s.edit) right.appendChild(seg("View of the file", [["vars", "Variables"], ["code", "Code"]], view, (m) => setState({ view: m, file: { path, line: 0 } })));
    else if (isVarsPath(path) && s.edit) right.appendChild(seg("View of the file", [["vars", "Variables"], ["code", "Code"]], s.view === "code" ? "code" : "vars", (m) => setState({ view: m, file: { path, line: 0 } })));
    // With a read-only store the page has no switch `Edit` (12.3, 12.14).
    if (!readOnly()) {
      const edit = el("label", "check tgl");
      const sw = el("input", "toggle", { type: "checkbox", role: "switch", "data-v18-edit": "", "aria-checked": s.edit ? "true" : "false" });
      sw.checked = !!s.edit;
      sw.addEventListener("change", () => setState({ edit: sw.checked }));
      edit.append(el("span", null, "Edit"), sw);
      right.append(edit);
    }
    right.append(volumeButton());
    bar.append(left, right);
    main.appendChild(bar);

    if (fileData.refused) main.appendChild(refusalBox(fileData));

    const line = s.file ? s.file.line : 0;
    const height = globalThis.innerWidth <= 760 ? "520px" : "min(780px, max(440px, calc(100vh - 300px)))";
    const asVars = vars && (s.view === "code" ? "code" : "vars") === "vars";
    if (s.edit && !asVars) {
      const { holder, editor } = editorBox(fileData, main);
      main.appendChild(holder);
      if (line) editor.pk.goto(line);
    } else if (asVars) {
      main.appendChild(createVarsView(fileData, !!s.edit, openFile, () => reload(true)));
    } else if (planOn && !planData) {
      main.appendChild(el("div", "none", { role: "status", "data-v18-plan-note": "" }, planNote));
    } else if (planOn) {
      main.appendChild(createPlanView({ plan: planData, run: runData, maxHeight: height }));
    } else {
      main.appendChild(createCodeView(fileData.text, langOf(path), { maxHeight: height, label: `Code of ${path}`, line, path }));
    }
  }

  const offPair = onPair(() => {
    if (!dead && node.isConnected) reload(false);
  });
  const offTree = onTree(() => {
    if (!dead && node.isConnected && fileData) render();
  });
  const offState = onState((next, prev) => {
    if (dead || !node.isConnected || next.tab !== "details") return;
    const samePath = (next.file ? next.file.path : next.pb) === (prev.file ? prev.file.path : prev.pb);
    if (samePath && fileData && next.view === prev.view && next.edit === prev.edit && next.overlay === prev.overlay) {
      if (JSON.stringify(next.file) !== JSON.stringify(prev.file)) render();
      return;
    }
    if (JSON.stringify(next.file) !== JSON.stringify(prev.file) || next.view !== prev.view || next.edit !== prev.edit || next.overlay !== prev.overlay) reload(false);
  });
  if (pair()) reload(true);
  else node.appendChild(el("div", "none", "Loading"));
}
