// The pure parts of the selector (12.3): the folder of the playbooks, the rows of the tree menu and the text of the button.
// `tree` is the answer of GET /api/tree (5.9).

export const VOLUME_TAG = "writable";
export const VOLUME_TAG_READ_ONLY = "read-only";

// The folder of the playbooks: `volume.playbooks_dir` of the tree (5.9). It is a relative path with no `/` at the end (6.6), and each
// playbook is below it (2.2).
export const playbooksDir = (tree) => tree.volume.playbooks_dir;

// The file name of a path, for the text of the selector button.
export const baseName = (path) => path.slice(path.lastIndexOf("/") + 1);

// The text of the selector button: `<inventory> / <playbook file>`.
export function selectorText(inv, pb) {
  return { inv: `${inv} / `, file: baseName(pb) };
}

const byName = (a, b) => (a < b ? -1 : a > b ? 1 : 0);

// The rows below one folder. `entries` are {rel, path}: the path below the folder and the full path.
// A folder with two playbooks or more is a row with children. A folder with one playbook is one row `folder/file.yml`, at each depth.
function rowsOf(entries, keyPrefix) {
  const files = [];
  const dirs = new Map();
  for (const entry of entries) {
    const at = entry.rel.indexOf("/");
    if (at < 0) {
      files.push(entry);
    } else {
      const name = entry.rel.slice(0, at);
      if (!dirs.has(name)) dirs.set(name, []);
      dirs.get(name).push({ rel: entry.rel.slice(at + 1), path: entry.path });
    }
  }
  const rows = [];
  for (const entry of files.sort((a, b) => byName(a.rel, b.rel))) rows.push({ kind: "playbook", label: entry.rel, path: entry.path });
  for (const name of [...dirs.keys()].sort(byName)) {
    const inner = dirs.get(name);
    if (inner.length === 1) {
      rows.push({ kind: "playbook", label: `${name}/${inner[0].rel}`, path: inner[0].path });
    } else {
      const key = `${keyPrefix}/${name}`;
      rows.push({ kind: "folder", label: name, key, dir: key, children: rowsOf(inner, key) });
    }
  }
  return rows;
}

// The whole menu: the volume row, its inventories, and for each inventory the playbooks and folders (12.3).
// Each inventory lists every playbook of the volume. A folder row has the key `<inventory>/<folder path>`; the volume row has the key `vol`.
// The tag of the volume row is `read-only` when `readOnly` is true (the member `read_only` of the session, 5.8), else `writable`.
export function selectorModel(tree, readOnly = false) {
  const dir = playbooksDir(tree);
  const entries = tree.playbooks.map((p) => ({ rel: p.path.slice(dir.length + 1), path: p.path }));
  return {
    key: "vol",
    label: tree.volume.id,
    tag: readOnly ? VOLUME_TAG_READ_ONLY : VOLUME_TAG,
    inventories: tree.inventories.map((inv) => ({ key: `inv:${inv.name}`, label: inv.name, name: inv.name, children: rowsOf(entries, inv.name) })),
  };
}

// The path of the folder rows that hold a playbook, from the root down: the keys that must be open to show the playbook.
export function keysToShow(model, invName, path) {
  const out = [];
  const inv = model.inventories.find((i) => i.name === invName);
  if (!inv) return out;
  out.push("vol", inv.key);
  const walk = (rows, trail) => {
    for (const row of rows) {
      if (row.kind === "playbook" && row.path === path) return trail;
      if (row.kind === "folder") {
        const found = walk(row.children, [...trail, row.key]);
        if (found) return found;
      }
    }
    return null;
  };
  return [...out, ...(walk(inv.children, []) || [])];
}

// The names of the playbook rows, in menu order, for each inventory. The tests use it to check that each inventory lists each playbook.
export function playbookPaths(rows) {
  const out = [];
  for (const row of rows) {
    if (row.kind === "playbook") out.push(row.path);
    else out.push(...playbookPaths(row.children));
  }
  return out;
}
