// The file tree of the Details tab (12.14). It shows the used files of the pair (10.11). A folder has a chevron and the count of the
// refused files in it. A file whose path depends on a variable has the mark `dynamic`. A refused file has the red mark `refused`.

import { el, ico } from "../kit.js";
import { pastille, pkTip } from "./tips.js";
import { buildTree, refusedCount, sortedChildren } from "./model.js";

const open = {}; // the folders that the user closed or opened, for the life of the page

const pkIco = (id, cls) => {
  const i = ico(id);
  i.setAttribute("class", `icon h-icon ${cls}`);
  return i;
};

// `files` is `used_files`. `extra` is a path of the address that the pair does not use. `current` is the open path.
export function createTree(files, extra, current, onOpen) {
  const box = el("div", "v18-files");
  const head = el("button", "v18-files__h", { type: "button", "aria-expanded": "false" });
  head.append(pkIco("h-chevron-right", "v18-files__chev"), el("span", "v18-files__t", "Files"), el("span", "v18-files__cur mono", current));
  head.addEventListener("click", () => {
    const o = head.getAttribute("aria-expanded") !== "true";
    head.setAttribute("aria-expanded", String(o));
    box.classList.toggle("is-open", o);
  });
  const wrap = el("div", "v18-files__b");
  const body = el("div", "v18-tree", { role: "tree", "aria-label": "Files used by the playbook" });
  const root = buildTree(files, extra);

  function row(node, depth) {
    const w = el("div", "v18-tr");
    if (!node.file) {
      const isOpen = open[node.key] !== undefined ? open[node.key] : true;
      const r = el("button", "v18-tr__row v18-tr__dir", { type: "button", role: "treeitem", "aria-expanded": String(isOpen), "data-dir": node.key });
      r.style.setProperty("--d", String(depth));
      r.append(pkIco("h-chevron-right", "v18-tr__chev"), pkIco("h-folder", "v18-tr__ico"), el("span", "v18-tr__n mono", node.name));
      const refused = refusedCount(node);
      if (refused) {
        const c = el("span", "v18-tr__cnt", { role: "img", "aria-label": `${refused} refused ${refused === 1 ? "file" : "files"}` }, String(refused));
        pkTip(c, `${refused} ${refused === 1 ? "file" : "files"} refused`, false);
        r.appendChild(c);
      }
      const kids = el("div", "v18-tr__kids", { role: "group" });
      kids.hidden = !isOpen;
      for (const k of sortedChildren(node)) kids.appendChild(row(k, depth + 1));
      r.addEventListener("click", () => {
        const o = r.getAttribute("aria-expanded") !== "true";
        r.setAttribute("aria-expanded", String(o));
        kids.hidden = !o;
        open[node.key] = o;
      });
      w.append(r, kids);
      return w;
    }
    const f = node.file;
    const on = f.path === current;
    const r = el("button", `v18-tr__row v18-tr__file${on ? " is-selected" : ""}${f.refused ? " is-refused" : ""}`, {
      type: "button", role: "treeitem", "aria-selected": on ? "true" : "false", "data-path": f.path,
    });
    r.style.setProperty("--d", String(depth));
    if (on) r.setAttribute("aria-current", "true");
    r.append(pkIco("i-file", "v18-tr__ico"), el("span", "v18-tr__n mono", node.name));
    if (f.dynamic) r.appendChild(pastille("dynamic", "neutral", "The path depends on a variable."));
    if (!f.extra) {
      const used = el("span", "v18-tr__u", { role: "img", "aria-label": "Read by this playbook" });
      pkTip(used, "This playbook reads this file.", false);
      r.appendChild(used);
    }
    if (f.refused) {
      const rf = el("span", "v18-tr__rf");
      rf.append(el("span", "dot dot--bad"), document.createTextNode("refused"));
      pkTip(rf, "The analysis refuses this file.", false);
      r.appendChild(rf);
    }
    r.addEventListener("click", () => onOpen(f.path));
    w.appendChild(r);
    return w;
  }

  for (const k of sortedChildren(root)) body.appendChild(row(k, 0));
  wrap.appendChild(body);
  box.append(head, wrap);
  return box;
}

