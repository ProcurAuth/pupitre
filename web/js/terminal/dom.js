// The elements of the colour parts of a command and of a terminal line (12.8, 12.11). The parts come from command/parts.js and
// terminal/lines.js. A part with a path is a link that opens the file in Details (12.8). The link keeps the pair and the selection.

import { el } from "../kit.js";
import { setState, stateHref } from "../state.js";

// The link of a path: the address of the Details tab on the file, and a press that does the same with no reload (12.8, 12.19).
export function pathLink(cls, path) {
  const a = el("a", `${cls ? `${cls} ` : ""}tm19__lk`, { href: stateHref({ tab: "details", file: path }), title: "Open in Details", draggable: "false" });
  a.addEventListener("click", (event) => {
    if (event.button || event.ctrlKey || event.metaKey || event.shiftKey || event.altKey) return;
    event.preventDefault();
    setState({ tab: "details", file: path });
  });
  // The address of the link follows the state, so a copy of the link has the pair and the selection of the moment.
  for (const name of ["mouseenter", "focus", "mousedown", "contextmenu"]) a.addEventListener(name, () => a.setAttribute("href", stateHref({ tab: "details", file: path })));
  return a;
}

// One piece of text with its class. The value of --limit breaks after a comma: each host stays in one piece.
export function partSpan(cls, text, path) {
  const node = path ? pathLink(cls, path) : el("span", cls || null);
  if (cls && cls.includes("t-val") && text.includes(",")) {
    for (const piece of text.split(/(?<=,)/)) {
      node.appendChild(el("span", "tm19__nw", piece));
      if (piece.endsWith(",")) node.appendChild(document.createElement("wbr"));
    }
  } else node.textContent = text;
  return node;
}

// A piece of text with the find marks. `view.q` is the lower-case query and `view.marks` collects the mark elements.
export function highlighted(parent, text, view, cls, path) {
  const q = view.q;
  if (!q) {
    parent.appendChild(partSpan(cls, text, path));
    return;
  }
  const low = text.toLowerCase();
  const box = path ? pathLink(cls, path) : el("span", cls || null);
  let at = 0;
  let k;
  while ((k = low.indexOf(q, at)) >= 0) {
    if (k > at) box.appendChild(document.createTextNode(text.slice(at, k)));
    const mark = el("mark", null, text.slice(k, k + q.length));
    box.appendChild(mark);
    view.marks.push(mark);
    at = k + q.length;
  }
  box.appendChild(document.createTextNode(text.slice(at)));
  parent.appendChild(box);
}
