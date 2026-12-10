// The colour views of the text editors (12.25). A colour view shows a text and draws its tokens with the CSS Custom Highlight API: each
// token with a colour is a range of a highlight, so the text stays in one text node. A browser with no such API shows the text with no
// colour. The Code view draws one text node for each line (a line can carry a mark and a link). The `Edit` mode uses one text node for
// the whole text, below a text area that holds the text, the cursor, the selection and the undo list.
//
// The bounds of 12.25: a view draws the visible lines and MARGIN_LINES lines above and below them. A line has MAX_LINE_TOKENS coloured
// tokens at most. The drawn part has MAX_DRAWN_TOKENS at most. The rest of the text stays plain.

import { clear, el } from "../../kit.js";
import { KINDS, langOf, readerOf, tokenizeLine } from "./tokens.js";

export const MARGIN_LINES = 100;
export const MAX_LINE_TOKENS = 400;
export const MAX_DRAWN_TOKENS = 12000;
export const LINE_HEIGHT = 18;

// --- the pure part ---------------------------------------------------------------------------------------------------------------

// The lines to draw: [from, to) with the visible lines [first, last] and the margin, inside [0, total).
export function drawWindow(first, last, total, margin = MARGIN_LINES) {
  const from = Math.max(0, Math.min(total, first - margin));
  const to = Math.max(from, Math.min(total, last + 1 + margin));
  return [from, to];
}

// The visible lines of a scroll box: the first line and the last line, from the scroll offset, the height and the line height.
export function visibleLines(scrollTop, clientHeight, total, lineHeight = LINE_HEIGHT, top = 0) {
  const first = Math.max(0, Math.min(total - 1, Math.floor((scrollTop - top) / lineHeight)));
  const last = Math.max(first, Math.min(total - 1, Math.ceil((scrollTop - top + clientHeight) / lineHeight)));
  return [first, last];
}

// The tokens to draw for the lines of the window. `lineTokens(i)` gives the tokens of the line i. The bounds cut the list: a line gives
// 400 tokens at most and the whole list 12,000 at most. It gives [{line, from, to, kind}].
export function planDraw(from, to, lineTokens, maxLine = MAX_LINE_TOKENS, maxAll = MAX_DRAWN_TOKENS) {
  const plan = [];
  for (let i = from; i < to; i += 1) {
    const tokens = lineTokens(i);
    for (let k = 0; k < tokens.length && k < maxLine; k += 1) {
      if (plan.length >= maxAll) return plan;
      plan.push({ line: i, from: tokens[k][0], to: tokens[k][1], kind: tokens[k][2] });
    }
  }
  return plan;
}

// The text of a language: its tokens, one line at a time. The states stay for each line, so a redraw reads from the line that changed.
export class Tokens {
  constructor(lang, path) {
    this.lang = lang;
    this.reader = readerOf(lang, path);
    this.template = lang === "j2" || lang === "text";
    this.lines = [];
    this.tokens = [];
    this.states = [null];
  }

  // Set the text. Each line from `from` on is read again when it is needed.
  setText(text, from = 0) {
    this.lines = String(text).split("\n");
    this.tokens.length = Math.min(this.tokens.length, from);
    this.states.length = Math.min(this.states.length, from + 1);
  }

  // The tokens of the line i. It reads the lines before it, in order, when they have not been read.
  at(i) {
    while (this.tokens.length <= i && this.tokens.length < this.lines.length) {
      const n = this.tokens.length;
      const r = tokenizeLine(this.reader, this.lines[n], this.states[n], this.template);
      this.tokens.push(r.tokens);
      this.states[n + 1] = r.state;
    }
    return this.tokens[i] || [];
  }
}

// --- the highlights --------------------------------------------------------------------------------------------------------------

export const highlightSupported = () => typeof globalThis.CSS !== "undefined" && !!globalThis.CSS.highlights && typeof globalThis.Highlight === "function";

const shared = new Map();
function highlightOf(kind) {
  let h = shared.get(kind);
  if (!h) {
    h = new globalThis.Highlight();
    globalThis.CSS.highlights.set(`pk-${kind}`, h);
    shared.set(kind, h);
  }
  return h;
}

// The ranges that one view holds. `clear()` removes them from the highlights, so two views do not share a range.
class Painter {
  constructor() {
    this.ranges = [];
  }

  add(kind, node, from, to) {
    if (!highlightSupported() || !KINDS.includes(kind)) return;
    const range = document.createRange();
    try {
      range.setStart(node, from);
      range.setEnd(node, to);
    } catch (error) {
      return;
    }
    highlightOf(kind).add(range);
    this.ranges.push([kind, range]);
  }

  clear() {
    if (!highlightSupported()) return;
    for (const [kind, range] of this.ranges) highlightOf(kind).delete(range);
    this.ranges = [];
  }
}

// --- the Code view ---------------------------------------------------------------------------------------------------------------

// A read-only view of a text with line numbers. `o.line` marks a line and brings it into view. `o.maxHeight` is a CSS length.
export function createCodeView(text, lang, o = {}) {
  const root = el("div", "code pk-code", { role: "region", tabindex: "0", "aria-label": o.label || "Code", "data-lang": lang });
  if (o.maxHeight) root.style.maxHeight = o.maxHeight;
  const tokens = new Tokens(lang, o.path || "");
  const body = String(text).replace(/\n$/, "");
  const first = o.first || 1;
  tokens.setText(body);
  const rows = [];
  const painter = new Painter();
  body.split("\n").forEach((line, i) => {
    const row = el("span", `ln${o.line === i + first ? " is-hl" : ""}`);
    if (o.line === i + first) row.setAttribute("data-line", String(i + first));
    const content = el("span");
    content.appendChild(document.createTextNode(line === "" ? " " : line));
    row.append(el("b", null, String(i + first)), content);
    root.appendChild(row);
    rows.push(content);
  });
  let scheduled = false;
  function draw() {
    scheduled = false;
    painter.clear();
    if (!highlightSupported() || !root.isConnected) return;
    const [first, last] = visibleLines(root.scrollTop, root.clientHeight || 600, rows.length, LINE_HEIGHT, 8);
    const [from, to] = drawWindow(first, last, rows.length);
    for (const t of planDraw(from, to, (i) => tokens.at(i))) painter.add(t.kind, rows[t.line].firstChild, t.from, t.to);
  }
  function redraw() {
    if (scheduled) return;
    scheduled = true;
    globalThis.requestAnimationFrame(draw);
  }
  root.addEventListener("scroll", redraw);
  root.pk = {
    redraw,
    // Scroll the row of a line to the middle of the box.
    goto(line) {
      const row = rows[line - 1] && rows[line - 1].parentElement;
      if (!row) return;
      root.scrollTop = Math.max(0, row.offsetTop - root.offsetTop - root.clientHeight / 2);
    },
    destroy() {
      painter.clear();
    },
    painted: () => painter.ranges.length,
  };
  // The rows join the document after this call. Draw when they are in it.
  globalThis.requestAnimationFrame(() => {
    if (o.line) root.pk.goto(o.line - first + 1);
    draw();
  });
  return root;
}

// --- the editor ------------------------------------------------------------------------------------------------------------------

// A text area with a colour view below it. `o.text`, `o.lang`, `o.path`, `o.label`, `o.height`, `o.marks` (a list of line numbers that
// the gutter marks), `o.onChange(text)` (the user left the field). The page never catches the key Tab.
export function createEditor(o) {
  const root = el("div", "yed pk-yed", { "data-lang": o.lang });
  const gutter = el("div", "yed__gut");
  const wrap = el("div", "yed__wrap");
  const bands = el("div", "pk-bands");
  const view = el("pre", "yed__hl");
  const area = el("textarea", "yed__ta", { spellcheck: "false", wrap: "off", "aria-label": o.label || "Code" });
  wrap.append(bands, view, area);
  root.append(gutter, wrap);
  if (o.height) root.style.maxHeight = o.height;
  const tokens = new Tokens(o.lang, o.path || "");
  const painter = new Painter();
  let marks = o.marks || [];
  let node = document.createTextNode("");
  view.appendChild(node);
  let lineStarts = [0];
  let lineCount = 0;
  let scheduled = false;

  function paintGutter() {
    const n = area.value.split("\n").length;
    if (n !== lineCount || gutter.childElementCount !== n) {
      clear(gutter);
      for (let i = 1; i <= n; i += 1) gutter.appendChild(el("i", marks.includes(i) ? "err" : "", String(i)));
      lineCount = n;
    } else {
      [...gutter.children].forEach((g, i) => g.classList.toggle("err", marks.includes(i + 1)));
    }
    clear(bands);
    for (const ln of marks) {
      const band = el("div", "yed__band");
      band.style.top = `${8 + (ln - 1) * LINE_HEIGHT}px`;
      bands.appendChild(band);
    }
  }

  function setText(text) {
    // The text of the view is the text of the area and one more line end, so the last line has its height.
    node.nodeValue = `${text}\n`;
    tokens.setText(text);
    lineStarts = [0];
    for (let i = 0; i < text.length; i += 1) if (text[i] === "\n") lineStarts.push(i + 1);
  }

  function draw() {
    scheduled = false;
    painter.clear();
    if (!highlightSupported() || !root.isConnected) return;
    const total = lineStarts.length;
    const [first, last] = visibleLines(root.scrollTop, root.clientHeight || 520, total, LINE_HEIGHT, 8);
    const [from, to] = drawWindow(first, last, total);
    for (const t of planDraw(from, to, (i) => tokens.at(i))) painter.add(t.kind, node, lineStarts[t.line] + t.from, lineStarts[t.line] + t.to);
  }
  function redraw() {
    if (scheduled) return;
    scheduled = true;
    globalThis.requestAnimationFrame(draw);
  }

  area.value = o.text || "";
  setText(area.value);
  paintGutter();
  area.addEventListener("input", () => {
    setText(area.value);
    paintGutter();
    // The tokens show at once: the draw does not wait for a frame.
    draw();
  });
  area.addEventListener("change", () => {
    if (o.onChange) o.onChange(area.value);
  });
  root.addEventListener("scroll", redraw);
  root.pk = {
    textarea: area,
    redraw,
    goto(line) {
      root.scrollTop = Math.max(0, (line - 3) * LINE_HEIGHT);
    },
    // Replace the text, for example after a Reload.
    setValue(text) {
      area.value = text;
      setText(text);
      paintGutter();
      draw();
    },
    setMarks(list) {
      marks = list;
      paintGutter();
    },
    destroy() {
      painter.clear();
    },
    painted: () => painter.ranges.length,
  };
  globalThis.requestAnimationFrame(draw);
  return root;
}

export { langOf };
