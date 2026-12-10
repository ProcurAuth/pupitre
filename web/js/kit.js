// The element kit of the page (12.24). It builds each element with createElement, createElementNS, textContent and setAttribute.
// No function here makes a node from a string of HTML. A text goes in as a text node.

export const SVG_NS = "http://www.w3.org/2000/svg";

const TAG = /^[A-Za-z][A-Za-z0-9-]*$/;
const ATTR = /^[A-Za-z_][A-Za-z0-9_.:-]*$/;
// These keys are set as properties of the element, not as attributes.
const PROPERTIES = new Set(["value", "checked", "disabled", "hidden", "readOnly", "required", "selected", "indeterminate", "tabIndex"]);

// Add the children to a node. A child is a Node, a text, a number, or an array of these. null, undefined and false are skipped.
function append(node, children) {
  for (const child of children) {
    if (child === null || child === undefined || child === false) continue;
    if (Array.isArray(child)) append(node, child);
    else if (typeof child === "object" && child !== null && typeof child.nodeType === "number") node.appendChild(child);
    else node.appendChild(document.createTextNode(String(child)));
  }
}

function isNode(value) {
  return typeof value === "object" && value !== null && typeof value.nodeType === "number";
}

// el(tag, cls?, attrs?, ...children)
// `cls` is the class text. `attrs` is a plain object. A text, a node or an array in place of `attrs` is the first child, so
// el("div", "x", "text") works. In `attrs`: `dataset` is an object, `on` is an object of listeners, a key of PROPERTIES is a
// property, the other keys are attributes (`true` gives an empty attribute; null, undefined and false give none).
// The attribute `style` and each attribute that starts with `on` are refused: the CSP of 7.5 forbids them.
export function el(tag, cls, attrs, ...children) {
  if (typeof tag !== "string" || !TAG.test(tag)) throw new Error(`el: the tag ${JSON.stringify(tag)} is not valid.`);
  const node = document.createElement(tag);
  if (cls !== null && cls !== undefined && cls !== false) node.className = String(cls);
  let rest = children;
  if (attrs !== null && attrs !== undefined && attrs !== false) {
    if (typeof attrs === "object" && !Array.isArray(attrs) && !isNode(attrs)) {
      for (const [key, value] of Object.entries(attrs)) setAttr(node, key, value);
    } else {
      rest = [attrs, ...children];
    }
  }
  append(node, rest);
  return node;
}

function setAttr(node, key, value) {
  if (key === "dataset") {
    for (const [name, v] of Object.entries(value || {})) node.setAttribute(`data-${name.replace(/[A-Z]/g, (c) => `-${c.toLowerCase()}`)}`, String(v));
    return;
  }
  if (key === "on") {
    for (const [name, fn] of Object.entries(value || {})) node.addEventListener(name, fn);
    return;
  }
  if (!ATTR.test(key)) throw new Error(`el: the attribute ${JSON.stringify(key)} is not valid.`);
  const lower = key.toLowerCase();
  if (lower === "style" || lower.startsWith("on")) throw new Error(`el: the attribute ${key} is not allowed.`);
  if (value === null || value === undefined || value === false) return;
  if (PROPERTIES.has(key)) node[key] = value;
  else node.setAttribute(key, value === true ? "" : String(value));
}

// An SVG element of the sprite (id of icons.svg). `cls` is the class of the svg element.
function sprite(id, cls) {
  const svg = document.createElementNS(SVG_NS, "svg");
  svg.setAttribute("class", cls);
  svg.setAttribute("aria-hidden", "true");
  svg.setAttribute("focusable", "false");
  const use = document.createElementNS(SVG_NS, "use");
  use.setAttribute("href", `#${id}`);
  svg.appendChild(use);
  return svg;
}

// The icon of the header and of the buttons: 16 px by the class `h-icon`.
export function ico(id) {
  return sprite(id, "icon h-icon");
}

// The small icon of a row: 14 px by the class `ic`.
export function ic(id) {
  return sprite(id, "ic");
}

// Put a text in a node. It replaces the children. It never reads the text as HTML.
export function text(node, s) {
  node.textContent = s === null || s === undefined ? "" : String(s);
  return node;
}

// Remove each child of a node.
export function clear(node) {
  while (node.firstChild) node.removeChild(node.firstChild);
  return node;
}
