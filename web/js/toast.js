// The toast (12.20, 12.23). One toast shows at a time. It stays for 4 s. A toast uses role="status", or role="alert" for an error.
// The toast sits at a fixed place and takes no pointer event that the page needs. It never changes the layout.

import { el } from "./kit.js";

export const TOAST_MS = 4000;

let node = null;
let timer = 0;

function remove() {
  clearTimeout(timer);
  timer = 0;
  if (node) {
    node.remove();
    node = null;
  }
}

// Show a toast. `options.link` is {text, href, onClick}: it adds a link to the toast (for example the link that opens a file in Details).
function show(text, role, cls, options) {
  remove();
  const link = options && options.link;
  node = el("div", cls, { role }, String(text));
  if (link) {
    const a = el("a", "toast__link", { href: link.href || "#" }, link.text);
    if (link.onClick) {
      a.addEventListener("click", (event) => {
        event.preventDefault();
        link.onClick(event);
      });
    }
    node.appendChild(a);
  }
  document.body.appendChild(node);
  timer = setTimeout(remove, TOAST_MS);
  return node;
}

export function toast(text, options) {
  return show(text, "status", "toast", options);
}

export function errorToast(text, options) {
  return show(text, "alert", "toast toast--error", options);
}

// The toast on screen, or null.
export function currentToast() {
  return node;
}

export function clearToast() {
  remove();
}
