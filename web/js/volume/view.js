// The Volume view (12.17). It is read-only: it has no path field and no button. The data come from GET /api/tree (5.9).

import { clear, el } from "../kit.js";
import { reportError } from "../errors.js";
import { getTree, onTree, refreshTree } from "../selector/tree.js";
import { readOnly } from "../session.js";
import { getState, setState, stateHref } from "../state.js";
import { detailsPatch, refusedText, volumeFacts } from "./model.js";

// A link that opens Details on a file. It is a real link, so the browser can open it in a new tab.
export function fileLink(tree, path, text, extra) {
  const patch = detailsPatch(tree, getState(), path);
  const link = el("a", "lnk", { href: stateHref(patch), title: `Open ${path}` }, text === undefined ? path : text);
  if (extra) for (const [k, v] of Object.entries(extra)) link.setAttribute(k, v);
  link.addEventListener("click", (event) => {
    if (event.defaultPrevented || event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
    event.preventDefault();
    setState(patch, { push: true });
  });
  return link;
}

function section(title, count) {
  const head = el("div", "v19-sec__h", el("h3", null, title));
  if (count !== null && count !== undefined) head.appendChild(el("span", "badge", String(count)));
  const body = el("div", "v19-sec__b");
  return { node: el("section", "v19-sec", head, body), body };
}

function factsTable(tree) {
  const readOnlyStore = readOnly();
  const table = el("div", "v19-tb", { role: "table", "aria-label": "Volume" });
  table.style.setProperty("--cols", "200px minmax(0,1fr)");
  for (const fact of volumeFacts(tree, readOnlyStore)) {
    table.appendChild(
      el("div", "v19-tb__r", { role: "row" }, el("div", "v19-tb__c muted", { role: "rowheader" }, fact.label), el("div", "v19-tb__c mono", { role: "cell", "data-fact": fact.label }, fact.value)),
    );
  }
  return table;
}

function build(tree) {
  const page = el("div", "v19-pg", { "data-volume-page": "" }, el("div", "v19-pg__h", el("h2", "v19-pg__t", "Volume")));
  const facts = section("Facts");
  facts.body.appendChild(factsTable(tree));
  const refused = tree.volume.refused_files;
  const list = section("Refused files", refused.length);
  if (!refused.length) {
    list.body.appendChild(el("div", "muted", "No refused file."));
  } else {
    const ul = el("ul", "v19-ul mono");
    for (const file of refused) ul.appendChild(el("li", null, fileLink(tree, file.path, refusedText(file), { "data-refused-file": file.path })));
    list.body.appendChild(ul);
  }
  page.append(facts.node, list.node);
  return page;
}

// Fill the node of the view. The view reads the tree again when it opens and follows a change of the tree while it stays on screen.
export function mountVolumeView(node) {
  const draw = (tree) => {
    clear(node);
    node.appendChild(build(tree));
  };
  const known = getTree();
  if (known) draw(known);
  const off = onTree((tree) => {
    if (!node.isConnected) off();
    else draw(tree);
  });
  refreshTree().then((tree) => {
    if (!known && node.isConnected) draw(tree);
  }).catch((error) => {
    if (!known) reportError(error, { load: true });
  });
}
