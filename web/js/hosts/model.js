// The pure parts of the Hosts tab (12.13): the layers of 10.13, the shown text of a cell, the `differs` mark and the write target of 10.14.
// Nothing here touches the document.

// The layers of 10.13, weakest first. `key` is the name of the layer on the wire (5.12, 5.14), which is the first column of the table of
// 10.13. `label` is the text of the chip in the precedence line.
const LAYERS = [
  { key: "role_defaults", label: "role defaults" },
  { key: "inventory_group_vars", label: "inventory group vars" },
  { key: "group_vars_all", label: "group_vars/all" },
  { key: "group_vars", label: "group_vars/<group>" },
  { key: "inventory_host_vars", label: "inventory host vars" },
  { key: "host_vars", label: "host_vars" },
  { key: "play_vars", label: "play vars" },
  { key: "play_vars_files", label: "vars_files" },
  { key: "role_vars", label: "role vars" },
  { key: "block_task_vars", label: "block vars" },
  { key: "include_vars", label: "include_vars" },
  { key: "role_params", label: "role parameters" },
  { key: "include_params", label: "include parameters" },
  { key: "extra_vars", label: "extra variables" },
];

// The layer of a cell: {key, label, rank}. `name` is the layer name of 10.13. A name that 10.13 does not list gets the rank of the
// strongest layer and its own text.
export function layerOf(name) {
  const text = String(name || "");
  const at = LAYERS.findIndex((l) => l.key === text);
  if (at >= 0) return { key: LAYERS[at].key, label: LAYERS[at].label, rank: at };
  return { key: text, label: text, rank: LAYERS.length };
}

// The text of a layer for a file (12.13). For the layers `group_vars` and `host_vars`, the text is `group_vars/<group>` or
// `host_vars/<host>`, read from the `file`: the segment after the folder `group_vars` or `host_vars`, with no file extension. Any
// other layer, and a file that has no such folder, gives the label of the layer.
export function layerText(name, file) {
  const layer = layerOf(name);
  if ((layer.key === "group_vars" || layer.key === "host_vars") && typeof file === "string") {
    const parts = file.split("/");
    const at = parts.lastIndexOf(layer.key);
    if (at >= 0 && at + 1 < parts.length) {
      const last = at + 1 === parts.length - 1;
      const name2 = last ? parts[at + 1].replace(/\.(ya?ml|json)$/, "") : parts[at + 1];
      if (name2) return `${layer.key}/${name2}`;
    }
  }
  return layer.label;
}

// The text of a chip: the layer, as `layerText` gives it. A secret shows `secret`. A host layer value over a role default shows `overrides`.
export function chipText(cell, hidden) {
  if (hidden) return "secret";
  if (cell.overrides) return "overrides";
  return layerText(cell.layer, cell.file);
}

// The text and the title of the mark `play` of a cell (12.13, 5.12): a layer of the play also defines the variable, so a task sees the
// value of the play. It gives null for a cell with no `play_wins`.
export const PLAY_MARK = Object.freeze({ text: "play", title: "A play sets this variable. A task sees the value of the play." });
export const playMark = (cell) => (cell && cell.play_wins === true ? PLAY_MARK : null);

// The layers of the precedence line: the layers that at least one cell has, in the order of 10.13.
export function precedenceLayers(matrix) {
  const seen = new Map();
  for (const section of matrix.sections) {
    for (const row of section.rows) {
      for (const cell of Object.values(row.cells)) {
        const layer = layerOf(cell.layer);
        if (!seen.has(layer.key)) seen.set(layer.key, layer);
      }
    }
  }
  return [...seen.values()].sort((a, b) => a.rank - b.rank);
}

// The text that a field shows for a value of a type (12.6, 12.13).
export function showCell(type, value) {
  if (value === null || value === undefined) return "";
  if (type === "list" && Array.isArray(value)) return value.join(", ");
  if (value !== null && typeof value === "object") return JSON.stringify(value);
  return String(value);
}

// A cell of the type `float` or of a type with no typed field is read-only (12.13).
export const readOnlyType = (type) => type === "float" || type === "object";

// The value of a typed text. It gives {value} or {error}. The page never changes a text to make it fit.
export function parseCell(type, text) {
  if (type === "integer") {
    if (!/^-?\d+$/.test(text.trim())) return { error: "Enter a whole number." };
    const n = Number(text.trim());
    return Number.isSafeInteger(n) ? { value: n } : { error: "Enter a whole number." };
  }
  if (type === "boolean") {
    const t = text.trim();
    if (t === "true" || t === "false") return { value: t === "true" };
    return { error: "Enter true or false." };
  }
  if (type === "list") return { value: text.split(",").map((x) => x.trim()).filter(Boolean) };
  return { value: text };
}

// The cells of a row that differ from the others (12.13). `texts` is the shown text of each cell, or null for a secret. The page
// computes it from the shown values. A cell differs when the row has more than one text and the cell is not the common one (a tie marks all).
export function differing(texts) {
  const count = new Map();
  let best = 0;
  for (const t of texts) {
    if (t === null) continue;
    count.set(t, (count.get(t) || 0) + 1);
    if (count.get(t) > best) best = count.get(t);
  }
  const distinct = count.size > 1;
  const tie = [...count.values()].filter((n) => n === best).length > 1;
  return texts.map((t) => distinct && t !== null && (tie || count.get(t) < best));
}

// The summary line `N hosts - M variables - K differ`.
export function summaryText(hosts, variables, differ) {
  return `${hosts} ${hosts === 1 ? "host" : "hosts"} \u00b7 ${variables} ${variables === 1 ? "variable" : "variables"} \u00b7 ${differ} differ`;
}

// The write target of a cell (10.14). It gives {path, form, expected}. `dir` is `volume.inventories_dir` of the tree (5.9). A cell of a
// host_vars file writes into that file. Any other cell adds the line to `host_vars/<host>.yml` of the inventory, which is the strongest
// of the inventory layers. `expected` is the value that the
// page read at the target: absent when the target does not hold the value.
export function writeTarget(dir, inv, host, name, cell) {
  if (cell && cell.file && /(^|\/)host_vars\//.test(cell.file) && /\.ya?ml$/.test(cell.file)) {
    return { path: cell.file, form: { yaml: [name] }, expected: cell.value };
  }
  return { path: `${dir}/${inv}/host_vars/${host}.yml`, form: { yaml: [name] }, expected: undefined };
}

// The file that the link of a section opens. The text of the link is the file or the folder of the section (5.12). Details opens a file,
// so a folder gives the file of the first cell: the host file of the first host for a host section.
export function sectionLink(section, firstHost) {
  if (!/\/$/.test(section.path)) return section.path;
  if (section.kind === "host") return `${section.path}${firstHost}.yml`;
  for (const row of section.rows || []) {
    for (const cell of Object.values(row.cells || {})) if (cell && cell.file) return cell.file;
  }
  return null;
}

// The dot class of a host state (12.13).
export function dotOf(state) {
  if (state === "running") return "dot--run";
  if (state === "failed" || state === "unreachable") return "dot--bad";
  if (state === "changed") return "dot--warn";
  if (state === "ok") return "dot--ok";
  return "dot--idle";
}

// The word of a host state: a state is never only a colour (12.21).
export function stateWord(state) {
  if (state === "running") return "running";
  if (state === "failed") return "failed";
  if (state === "unreachable") return "unreachable";
  if (state === "changed") return "changed";
  if (state === "ok") return "passed";
  return "no run";
}

export const MAX_TABS = 8;

// The host tabs shown and the hosts in the overflow: the open host is always shown.
export function tabSplit(hosts, current) {
  const shown = hosts.slice(0, MAX_TABS);
  if (current && hosts.includes(current) && !shown.includes(current)) shown[shown.length - 1] = current;
  return { shown, rest: hosts.filter((h) => !shown.includes(h)) };
}
