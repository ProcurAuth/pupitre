// A small DOM for the unit tests of the page foundation. It has only what the modules of the page use. No HTML parser: a test builds nodes the
// same way the page does. Install it with installDom(), which sets the globals document, window functions, location and history.

class FakeEvent {
  constructor(type, init = {}) {
    this.type = type;
    this.defaultPrevented = false;
    Object.assign(this, init);
  }
  preventDefault() {
    this.defaultPrevented = true;
  }
}

function parseSimple(sel) {
  // tag#id.class[attr=val]:not([attr])
  const out = { tag: null, id: null, classes: [], attrs: [], notAttrs: [] };
  let rest = sel.trim();
  const tag = /^[A-Za-z][A-Za-z0-9-]*/.exec(rest);
  if (tag) {
    out.tag = tag[0].toUpperCase();
    rest = rest.slice(tag[0].length);
  }
  while (rest.length) {
    let m;
    if ((m = /^#([\w-]+)/.exec(rest))) out.id = m[1];
    else if ((m = /^\.([\w-]+)/.exec(rest))) out.classes.push(m[1]);
    else if ((m = /^:not\(\[([\w-]+)\]\)/.exec(rest))) out.notAttrs.push(m[1]);
    else if ((m = /^\[([\w-]+)(?:=["']?([^\]"']*)["']?)?\]/.exec(rest))) out.attrs.push([m[1], m[2]]);
    else throw new Error(`fakedom: selector ${sel} is not supported.`);
    rest = rest.slice(m[0].length);
  }
  return out;
}

function matches(node, selector) {
  return selector.split(",").some((part) => {
    const s = parseSimple(part);
    if (s.tag && node.tagName !== s.tag) return false;
    if (s.id && node.getAttribute("id") !== s.id) return false;
    if (!s.classes.every((c) => node.classList.contains(c))) return false;
    if (!s.attrs.every(([k, v]) => node.hasAttribute(k) && (v === undefined || node.getAttribute(k) === v))) return false;
    if (s.notAttrs.some((k) => node.hasAttribute(k))) return false;
    return true;
  });
}

export class FakeNode {
  constructor(doc, tagName, ns = null) {
    this.ownerDocument = doc;
    this.nodeType = 1;
    this.tagName = tagName.toUpperCase();
    this.namespaceURI = ns;
    this._attrs = new Map();
    this.childNodes = [];
    this.parentNode = null;
    this._listeners = new Map();
    this.style = {};
    this.value = "";
    this.tabIndexProp = undefined;
    const self = this;
    this.classList = {
      add: (...names) => {
        const set = new Set(self.className.split(/\s+/).filter(Boolean));
        for (const n of names) set.add(n);
        self.className = [...set].join(" ");
      },
      remove: (...names) => {
        self.className = self.className.split(/\s+/).filter((c) => c && !names.includes(c)).join(" ");
      },
      contains: (name) => self.className.split(/\s+/).includes(name),
    };
  }
  get className() {
    return this._attrs.get("class") || "";
  }
  set className(v) {
    this._attrs.set("class", String(v));
  }
  get id() {
    return this._attrs.get("id") || "";
  }
  get type() {
    return this._attrs.get("type") || (this.tagName === "INPUT" ? "text" : "");
  }
  get hidden() {
    return this._attrs.has("hidden");
  }
  set hidden(v) {
    if (v) this._attrs.set("hidden", "");
    else this._attrs.delete("hidden");
  }
  get disabled() {
    return this._attrs.has("disabled");
  }
  set disabled(v) {
    if (v) this._attrs.set("disabled", "");
    else this._attrs.delete("disabled");
  }
  get tabIndex() {
    return this._attrs.has("tabindex") ? Number(this._attrs.get("tabindex")) : ["BUTTON", "INPUT", "SELECT", "TEXTAREA", "A"].includes(this.tagName) ? 0 : -1;
  }
  set tabIndex(v) {
    this._attrs.set("tabindex", String(v));
  }
  setAttribute(k, v) {
    this._attrs.set(k, String(v));
  }
  getAttribute(k) {
    return this._attrs.has(k) ? this._attrs.get(k) : null;
  }
  hasAttribute(k) {
    return this._attrs.has(k);
  }
  removeAttribute(k) {
    this._attrs.delete(k);
  }
  get firstChild() {
    return this.childNodes[0] || null;
  }
  get children() {
    return this.childNodes.filter((n) => n.nodeType === 1);
  }
  appendChild(child) {
    if (child.parentNode) child.parentNode.removeChild(child);
    child.parentNode = this;
    this.childNodes.push(child);
    return child;
  }
  append(...nodes) {
    for (const n of nodes) this.appendChild(typeof n === "string" ? this.ownerDocument.createTextNode(n) : n);
  }
  prepend(node) {
    this.insertBefore(node, this.firstChild);
  }
  insertBefore(node, ref) {
    if (node.parentNode) node.parentNode.removeChild(node);
    node.parentNode = this;
    const at = ref ? this.childNodes.indexOf(ref) : -1;
    if (at < 0) this.childNodes.push(node);
    else this.childNodes.splice(at, 0, node);
    return node;
  }
  removeChild(child) {
    const at = this.childNodes.indexOf(child);
    if (at >= 0) this.childNodes.splice(at, 1);
    child.parentNode = null;
    return child;
  }
  remove() {
    if (this.parentNode) this.parentNode.removeChild(this);
  }
  contains(node) {
    for (let n = node; n; n = n.parentNode) if (n === this) return true;
    return false;
  }
  get textContent() {
    return this.childNodes.map((n) => (n.nodeType === 3 ? n.data : n.textContent)).join("");
  }
  set textContent(v) {
    for (const c of this.childNodes) c.parentNode = null;
    this.childNodes = [];
    if (v !== "") this.appendChild(this.ownerDocument.createTextNode(String(v)));
  }
  get innerHTML() {
    throw new Error("fakedom: innerHTML is read by a test, which the page never does.");
  }
  set innerHTML(v) {
    throw new Error("fakedom: the page must not set innerHTML.");
  }
  querySelectorAll(sel) {
    const out = [];
    const walk = (n) => {
      for (const c of n.childNodes) {
        if (c.nodeType !== 1) continue;
        if (matches(c, sel)) out.push(c);
        walk(c);
      }
    };
    walk(this);
    return out;
  }
  querySelector(sel) {
    return this.querySelectorAll(sel)[0] || null;
  }
  addEventListener(type, fn) {
    if (!this._listeners.has(type)) this._listeners.set(type, []);
    this._listeners.get(type).push(fn);
  }
  removeEventListener(type, fn) {
    const list = this._listeners.get(type) || [];
    const at = list.indexOf(fn);
    if (at >= 0) list.splice(at, 1);
  }
  dispatchEvent(event) {
    if (!event.target) event.target = this;
    for (const fn of [...(this._listeners.get(event.type) || [])]) fn(event);
    // The event bubbles to the parents, then from the root element to the document.
    if (event.bubbles !== false) {
      if (this.parentNode) this.parentNode.dispatchEvent(event);
      else if (this === this.ownerDocument.rootElement) this.ownerDocument.dispatchEvent(event);
    }
    return !event.defaultPrevented;
  }
  focus() {
    const doc = this.ownerDocument;
    if (doc.activeElement && doc.activeElement !== this) doc.activeElement.dispatchEvent(new FakeEvent("blur", { bubbles: false }));
    doc.activeElement = this;
    this.dispatchEvent(new FakeEvent("focus", { bubbles: false }));
  }
  getBoundingClientRect() {
    return { left: 100, right: 160, top: 50, bottom: 80, width: 60, height: 30 };
  }
  getClientRects() {
    return this.isConnected ? [{}] : [];
  }
  get isConnected() {
    for (let n = this; n; n = n.parentNode) if (n === this.ownerDocument.rootElement) return true;
    return false;
  }
  get offsetWidth() {
    return 120;
  }
  get offsetHeight() {
    return 80;
  }
}

class FakeText {
  constructor(doc, data) {
    this.ownerDocument = doc;
    this.nodeType = 3;
    this.data = data;
    this.parentNode = null;
  }
  remove() {
    if (this.parentNode) this.parentNode.removeChild(this);
  }
}

export function makeDocument() {
  const doc = {};
  doc.rootElement = new FakeNode(doc, "html");
  doc.documentElement = doc.rootElement;
  doc.body = new FakeNode(doc, "body");
  doc.rootElement.appendChild(doc.body);
  doc.activeElement = doc.body;
  doc.createElement = (tag) => new FakeNode(doc, tag);
  doc.createElementNS = (ns, tag) => new FakeNode(doc, tag, ns);
  doc.createTextNode = (s) => new FakeText(doc, s);
  doc.getElementById = (id) => doc.rootElement.querySelector(`#${id}`);
  doc.querySelector = (sel) => doc.rootElement.querySelector(sel);
  doc._listeners = new Map();
  doc.addEventListener = (type, fn) => {
    if (!doc._listeners.has(type)) doc._listeners.set(type, []);
    doc._listeners.get(type).push(fn);
  };
  doc.dispatchEvent = (ev) => {
    for (const fn of [...(doc._listeners.get(ev.type) || [])]) fn(ev);
  };
  return doc;
}

export const Event = FakeEvent;

// Install the globals that the modules of the page read. It gives the handles for the test.
export function installDom({ search = "", pathname = "/" } = {}) {
  const doc = makeDocument();
  const calls = [];
  const loc = { search, pathname };
  const history = {
    calls,
    replaceState: (_s, _t, url) => {
      calls.push(["replace", url]);
      setLocation(url);
    },
    pushState: (_s, _t, url) => {
      calls.push(["push", url]);
      setLocation(url);
    },
  };
  function setLocation(url) {
    const q = url.indexOf("?");
    loc.pathname = q < 0 ? url : url.slice(0, q);
    loc.search = q < 0 ? "" : url.slice(q);
  }
  const winListeners = new Map();
  globalThis.document = doc;
  globalThis.location = loc;
  globalThis.history = history;
  globalThis.Event = FakeEvent;
  globalThis.innerWidth = 1440;
  globalThis.innerHeight = 900;
  globalThis.addEventListener = (type, fn) => {
    if (!winListeners.has(type)) winListeners.set(type, []);
    winListeners.get(type).push(fn);
  };
  const fire = (type, ev = new FakeEvent(type)) => {
    for (const fn of winListeners.get(type) || []) fn(ev);
  };
  return { doc, loc, history, calls, fire, setLocation, winListeners };
}

export function key(k, init = {}) {
  return new FakeEvent("keydown", { key: k, bubbles: true, ...init });
}
