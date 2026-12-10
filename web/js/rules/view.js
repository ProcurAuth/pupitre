// The Rules page (12.18). The address is `page=rules`. The page shows what GET /api/rules gives (5.18). The tab bar does not show.
// Back in the browser returns to the previous view.

import { api } from "../api.js";
import { reportError } from "../errors.js";
import { clear, el } from "../kit.js";
import { getTree, refreshTree } from "../selector/tree.js";
import { fileLink } from "../volume/view.js";
import { NOTE, chipNames, firstFile, keywordRows, layoutRows, reservedRows, ruleRows, variableRows } from "./model.js";

function section(title, count, label) {
  const head = el("div", "v19-sec__h", el("h3", null, title));
  if (count !== null && count !== undefined) head.appendChild(el("span", "badge", String(count)));
  const body = el("div", "v19-sec__b");
  const node = el("section", "v19-sec", head, body);
  if (label) node.setAttribute("data-section", label);
  return { node, body };
}

// A table: `cols` are {h, w}; `rows` are lists of cells (a text or a node). An empty table is one line in its place (12.23).
function table(cols, rows, label, empty) {
  if (!rows.length) return el("div", "muted", empty);
  const box = el("div", "v19-tb", { role: "table", "aria-label": label });
  box.style.setProperty("--cols", cols.map((c) => c.w || "minmax(0,1fr)").join(" "));
  const head = el("div", "v19-tb__r v19-tb__r--h", { role: "row" });
  for (const c of cols) head.appendChild(el("div", "v19-tb__c", { role: "columnheader" }, c.h));
  box.appendChild(head);
  for (const cells of rows) {
    const row = el("div", "v19-tb__r", { role: "row" });
    cells.forEach((cell, i) => row.appendChild(el("div", "v19-tb__c", { role: "cell", "data-l": cols[i].h }, cell)));
    box.appendChild(row);
  }
  return box;
}

const code = (t) => el("code", "mono", t);

function chips(names, empty) {
  if (!names.length) return el("div", "muted", empty);
  const box = el("div", "v19-chips");
  for (const n of names) box.appendChild(el("span", "v19-chip mono", n));
  return box;
}

function build(data, tree) {
  const page = el("div", "v19-pg", { "data-v19-rules-page": "" }, el("div", "v19-pg__h", el("h2", "v19-pg__t", "Rules")));
  const rules = ruleRows(data);
  const s1 = section("Rules that refuse a file", rules.length, "rules");
  s1.body.appendChild(
    table(
      [{ h: "Rule", w: "230px" }, { h: "Why", w: "minmax(0,1.4fr)" }, { h: "Change", w: "minmax(0,1.4fr)" }, { h: "Files", w: "90px" }],
      rules.map((r) => {
        const id = el("span", "v19-rule", { "data-v19-rule": r.id }, el("span", "v19-rule__n", r.name), el("span", "v19-rule__c", r.id));
        const first = firstFile(r);
        const count = first ? fileLink(tree, first, String(r.files.length), { "data-v19-rulefiles": r.id }) : el("span", null, "0");
        return [id, r.why, r.change, count];
      }),
      "Rules that refuse a file",
      "No rule.",
    ),
  );
  const modules = chipNames(data.modules);
  const lookups = chipNames(data.lookups);
  const s2 = section("Allowed modules", modules.length, "modules");
  s2.body.appendChild(chips(modules, "No module."));
  s2.body.appendChild(el("div", "v19-sec__sub", el("span", "v19-sec__subt", "Allowed lookups"), el("span", "badge", String(lookups.length))));
  s2.body.appendChild(chips(lookups, "No lookup."));
  s2.body.appendChild(el("div", "muted v19-sec__t", NOTE));
  const keywords = keywordRows(data);
  const s3 = section("Forbidden keywords", keywords.length, "keywords");
  s3.body.appendChild(table([{ h: "Keyword", w: "200px" }, { h: "Reason" }], keywords.map((k) => [code(k.keyword), k.why]), "Forbidden keywords", "No keyword."));
  const variables = variableRows(data);
  const s4 = section("Refused variables", variables.length, "variables");
  s4.body.appendChild(table([{ h: "Variable", w: "260px" }, { h: "Reason" }], variables.map((v) => [code(v.name), v.why]), "Refused variables", "No variable."));
  const reserved = reservedRows(data);
  const s5 = section("Reserved names", reserved.length, "reserved");
  s5.body.appendChild(
    table(
      [{ h: "Name", w: "200px" }, { h: "Type", w: "90px" }, { h: "Holds" }, { h: "Where a play reads it" }],
      reserved.map((v) => [code(v.name), v.type, v.meaning, v.read]),
      "Reserved names",
      "No name.",
    ),
  );
  const layout = layoutRows(data);
  const s6 = section("Expected layout", null, "layout");
  s6.body.appendChild(table([{ h: "Path", w: "280px" }, { h: "Meaning" }], layout.map((e) => [code(e.path), e.meaning]), "Expected layout", "No entry."));
  page.append(s1.node, s2.node, s3.node, s4.node, s5.node, s6.node);
  return page;
}

// Fill the node of the page. The tree gives the pair of the links to Details; the rules give the rest.
export async function mountRulesPage(node) {
  try {
    const [data, tree] = await Promise.all([api.get("api/rules"), getTree() || refreshTree()]);
    if (!node.isConnected) return;
    clear(node);
    node.appendChild(build(data, tree));
  } catch (error) {
    reportError(error, { load: true });
  }
}
