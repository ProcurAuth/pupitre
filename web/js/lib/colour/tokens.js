// The tokenizers of the text editors (12.25). One tokenizer for each language. A tokenizer reads one line at a time, with the state at the
// start of the line, and it gives the tokens of the line and the state at its end. It never fails: a line that it cannot read gives no
// token, so the text shows as plain text. This module has no DOM code. The colour view (view.js) draws the tokens.
//
// A token is [from, to, kind]. The offsets count UTF-16 code units of the line. The kinds are:
//   k  key or directive            s  string or plain value        n  number, boolean, null or date
//   c  comment                     h  section, table, block name or heading
//   p  punctuation or separator    j  template part or variable reference
//   a  anchor, tag, block scalar header or link

export const KINDS = Object.freeze(["k", "s", "n", "c", "h", "p", "j", "a"]);

// The language of a file, by its name (12.25). A name that ends in `.j2` is `j2`: the language of the name before `.j2`, with the template
// parts. A name that the table does not know is `text`.
const BY_EXTENSION = [
  [/\.ya?ml$/, "yml"],
  [/\.(cfg|ini)$/, "cfg"],
  [/\.conf$/, "conf"],
  [/\.toml$/, "toml"],
  [/\.json$/, "json"],
  [/\.md$/, "md"],
  [/\.sh$/, "sh"],
];

export function baseLangOf(path) {
  const name = String(path || "").split("/").pop();
  if (name === "ansible.cfg") return "cfg";
  for (const [re, lang] of BY_EXTENSION) if (re.test(name)) return lang;
  return "text";
}

export function langOf(path) {
  const name = String(path || "").split("/").pop();
  if (name.length > 3 && name.endsWith(".j2")) return "j2";
  return baseLangOf(path);
}

// The language that the tokenizer reads for a language name and a path: `j2` reads the language of the name before `.j2`.
export function readerOf(lang, path) {
  if (lang !== "j2") return lang;
  return baseLangOf(String(path || "").replace(/\.j2$/, ""));
}

const push = (out, from, to, kind) => {
  if (to > from && kind) out.push([from, to, kind]);
};

const TEMPLATE = /\{\{.*?\}\}|\{%.*?%\}|\{#.*?#\}/g;

// A span of the line with a kind. The template parts inside it take the kind `j`, or `c` for a `{# #}` comment.
function spanWithTemplates(out, line, from, to, kind) {
  const text = line.slice(from, to);
  let last = 0;
  for (const m of text.matchAll(TEMPLATE)) {
    push(out, from + last, from + m.index, kind);
    push(out, from + m.index, from + m.index + m[0].length, m[0].startsWith("{#") ? "c" : "j");
    last = m.index + m[0].length;
  }
  push(out, from + last, to, kind);
}

const BOOL = /^(?:true|false|yes|no|on|off|null|none|True|False|None|Yes|No|On|Off|TRUE|FALSE|NULL)$/;
const NUMBER = /^[-+]?\d+(?:\.\d+)?(?:[eE][-+]?\d+)?$/;
const DATE = /^\d{4}-\d\d-\d\d(?:[Tt ]\d\d:\d\d(?::\d\d(?:\.\d+)?)?(?:[Zz]|[-+]\d\d:\d\d)?)?$/;
const isScalarN = (word) => NUMBER.test(word) || BOOL.test(word) || DATE.test(word);

// The value of a `key = value` line, or a free line: quoted strings, numbers, booleans, punctuation and a comment at the end.
// It reads `line` from the offset `from`. The tokens have offsets of the whole line.
function scanValue(line, from, out, semi) {
  const re = /(\{\{.*?\}\}|\{%.*?%\}|\{#.*?#\})|("(?:[^"\\]|\\.)*"|'[^']*')|(\s+)|([[\],{}])|([^\s"',[\]{}]+|["'])/g;
  re.lastIndex = from;
  let ws = true;
  for (let m = re.exec(line); m; m = re.exec(line)) {
    const at = m.index;
    if (m[1]) {
      push(out, at, at + m[1].length, m[1].startsWith("{#") ? "c" : "j");
      ws = false;
    } else if (m[2]) {
      spanWithTemplates(out, line, at, at + m[2].length, "s");
      ws = false;
    } else if (m[3]) {
      ws = true;
    } else if (m[4]) {
      push(out, at, at + 1, "p");
      ws = false;
    } else if (ws && (m[5][0] === "#" || (semi && m[5][0] === ";"))) {
      spanWithTemplates(out, line, at, line.length, "c");
      break;
    } else {
      if (isScalarN(m[5])) push(out, at, at + m[5].length, "n");
      else spanWithTemplates(out, line, at, at + m[5].length, "s");
      ws = false;
    }
  }
}

// --- INI, conf and TOML ---------------------------------------------------------------------------------------------------------

function iniLine(line, o) {
  const out = [];
  const comment = o.semi ? /^\s*[#;]/ : /^\s*#/;
  if (comment.test(line)) {
    spanWithTemplates(out, line, 0, line.length, "c");
    return out;
  }
  let m = (o.semi ? /^(\s*)(\[\[?[^[\]]+\]\]?)(\s*)((?:[#;].*)?)$/ : /^(\s*)(\[\[?[^[\]]+\]\]?)(\s*)((?:#.*)?)$/).exec(line);
  if (m) {
    const a = m[1].length;
    push(out, a, a + m[2].length, "h");
    push(out, a + m[2].length + m[3].length, line.length, "c");
    return out;
  }
  if (/^\s*[}\]]+\s*$/.test(line)) {
    push(out, line.search(/\S/), line.search(/\s*$/), "p");
    return out;
  }
  m = /^(\s*)("[^"]*"|'[^']*'|[A-Za-z_][\w.-]*)(\s*)(=|:(?=\s|$))(.*)$/.exec(line);
  if (m) {
    const a = m[1].length;
    push(out, a, a + m[2].length, "k");
    const eq = a + m[2].length + m[3].length;
    push(out, eq, eq + m[4].length, "p");
    scanValue(line, eq + m[4].length, out, o.semi);
    return out;
  }
  if (o.conf) {
    m = /^(\s*)(.*?\S)(\s*)\{(\s*)((?:#.*)?)$/.exec(line);
    if (m) {
      const a = m[1].length;
      push(out, a, a + m[2].length, "h");
      const brace = a + m[2].length + m[3].length;
      push(out, brace, brace + 1, "p");
      push(out, brace + 1 + m[4].length, line.length, "c");
      return out;
    }
    m = /^(\s*)([A-Za-z_][\w-]*)(\s.*)?$/.exec(line);
    if (m) {
      const a = m[1].length;
      push(out, a, a + m[2].length, "k");
      if (m[3]) scanValue(line, a + m[2].length, out, o.semi);
      return out;
    }
  }
  scanValue(line, 0, out, o.semi);
  return out;
}

// --- YAML -----------------------------------------------------------------------------------------------------------------------

const YAML_NULL_BOOL = /^(?:y|Y|yes|Yes|YES|n|N|no|No|NO|true|True|TRUE|false|False|FALSE|on|On|ON|off|Off|OFF|null|Null|NULL|~)$/;
const YAML_NUMBER = /^[-+]?(?:\d[\d_]*(?:\.\d*)?|\.\d+)(?:[eE][-+]?\d+)?$|^0x[0-9a-fA-F]+$|^0o?[0-7]+$|^[-+]?\.(?:inf|Inf|INF)$|^\.(?:nan|NaN|NAN)$/;

// The index of a comment mark in a YAML line, or -1. A `#` starts a comment when a space comes before it and no quote is open.
function yamlCommentAt(line) {
  let quote = null;
  for (let i = 0; i < line.length; i += 1) {
    const c = line[i];
    if (quote) {
      if (c === "\\" && quote === '"') i += 1;
      else if (c === quote) quote = null;
    } else if (c === '"' || c === "'") {
      if (i === 0 || /[\s:\-[{,]/.test(line[i - 1])) quote = c;
    } else if (c === "#" && i > 0 && /\s/.test(line[i - 1])) return i;
  }
  return -1;
}

function yamlValue(line, from, to, out) {
  let text = line.slice(from, to);
  let at = from;
  // anchors and tags before the value
  for (;;) {
    const m = /^(\s*)((?:&|!)[^\s]*)/.exec(text);
    if (!m) break;
    push(out, at + m[1].length, at + m[0].length, "a");
    at += m[0].length;
    text = text.slice(m[0].length);
  }
  const lead = /^\s*/.exec(text)[0].length;
  const v = text.slice(lead).replace(/\s+$/, "");
  const start = at + lead;
  if (v === "") return null;
  if (/^[|>][-+0-9]*$/.test(v)) {
    push(out, start, start + v.length, "a");
    return "block";
  }
  if (v[0] === "*") push(out, start, start + v.length, "a");
  else if (v[0] === "[" || v[0] === "{") scanFlow(v, start, out);
  else if (YAML_NULL_BOOL.test(v) || YAML_NUMBER.test(v)) push(out, start, start + v.length, "n");
  else push(out, start, start + v.length, "s");
  return null;
}

// A flow collection on one line: quoted strings, numbers, booleans and the rest as strings. The brackets stay plain.
function scanFlow(text, base, out) {
  const re = /("(?:[^"\\]|\\.)*"|'[^']*')|([[\]{},:])|(\s+)|([^\s"',[\]{}:]+)/g;
  for (let m = re.exec(text); m; m = re.exec(text)) {
    const at = base + m.index;
    if (m[1]) push(out, at, at + m[1].length, "s");
    else if (m[4]) push(out, at, at + m[4].length, YAML_NULL_BOOL.test(m[4]) || YAML_NUMBER.test(m[4]) ? "n" : "s");
  }
}

function yamlLine(line, state) {
  const out = [];
  let st = state;
  if (st && st.block !== undefined) {
    if (line.trim() === "") return { tokens: out, state: st };
    const indent = /^\s*/.exec(line)[0].length;
    if (indent > st.block) {
      push(out, indent, line.length, "s");
      return { tokens: out, state: st };
    }
    st = null;
  }
  const whole = /^(\s*(?:-\s+)*)(#.*)$/.exec(line);
  if (whole) {
    push(out, whole[1].length, line.length, "c");
    return { tokens: out, state: null };
  }
  const ci = yamlCommentAt(line);
  const main = ci >= 0 ? line.slice(0, ci) : line;
  let next = null;
  const km = /^(\s*(?:-\s+)*)("[^"]*"|'[^']*'|[A-Za-z_][\w./-]*)\s*:(?=\s|$)/.exec(main);
  if (km) {
    const from = km[1].length;
    push(out, from, from + km[2].length, "k");
    const blockAt = yamlValue(line, km[0].length, main.length, out);
    if (blockAt === "block") next = { block: km[1].length };
  } else {
    const lm = /^(\s*-\s+)(.*)$/.exec(main);
    if (lm) {
      const r = yamlValue(line, lm[1].length, main.length, out);
      if (r === "block") next = { block: lm[1].indexOf("-") };
    } else if (main.trim() !== "" && !/^\s*(---|\.\.\.)\s*$/.test(main)) {
      yamlValue(line, 0, main.length, out);
    }
  }
  if (ci >= 0) push(out, ci, line.length, "c");
  return { tokens: out, state: next };
}

// --- JSON -----------------------------------------------------------------------------------------------------------------------

function jsonLine(line) {
  const out = [];
  const re = /("(?:[^"\\]|\\.)*")(\s*:)?|(-?\d+(?:\.\d+)?(?:[eE][-+]?\d+)?\b|\btrue\b|\bfalse\b|\bnull\b)|([[\]{},:])/g;
  for (let m = re.exec(line); m; m = re.exec(line)) {
    const at = m.index;
    if (m[1]) {
      if (m[2]) {
        push(out, at, at + m[1].length, "k");
        push(out, at + m[1].length + m[2].indexOf(":"), at + m[0].length, "p");
      } else push(out, at, at + m[1].length, "s");
    } else if (m[3]) push(out, at, at + m[3].length, "n");
    else push(out, at, at + 1, "p");
  }
  return out;
}

// --- shell ----------------------------------------------------------------------------------------------------------------------

const SH_KEYWORD = /^(?:if|then|else|elif|fi|for|while|until|do|done|case|esac|in|function|return|exit|export|local|set|source|unset)$/;

function shLine(line) {
  const out = [];
  if (/^\s*#/.test(line)) {
    push(out, line.search(/\S/), line.length, "c");
    return out;
  }
  let from = 0;
  const m = /^(\s*(?:export\s+)?)([A-Za-z_]\w*)(\+?=)/.exec(line);
  if (m) {
    push(out, m[1].length, m[1].length + m[2].length, "k");
    push(out, m[1].length + m[2].length, m[0].length, "p");
    from = m[0].length;
  }
  const re = /("(?:[^"\\]|\\.)*"|'[^']*')|(\s+)|([^\s"']+|["'])/g;
  re.lastIndex = from;
  let ws = true;
  for (let t = re.exec(line); t; t = re.exec(line)) {
    const at = t.index;
    if (t[1]) {
      shString(out, line, at, at + t[1].length, t[1][0] === "'");
      ws = false;
    } else if (t[2]) ws = true;
    else if (ws && t[3][0] === "#") {
      push(out, at, line.length, "c");
      break;
    } else {
      if (SH_KEYWORD.test(t[3])) push(out, at, at + t[3].length, "h");
      else shString(out, line, at, at + t[3].length, false, null);
      ws = false;
    }
  }
  return out;
}

// A shell word. A `$VAR` or `${VAR}` takes the kind `j`. A single-quoted string has no reference.
function shString(out, line, from, to, literal, kind = "s") {
  if (literal) {
    push(out, from, to, kind);
    return;
  }
  let last = from;
  const text = line.slice(from, to);
  for (const m of text.matchAll(/\$\{[^}]*\}|\$[A-Za-z_]\w*/g)) {
    push(out, last, from + m.index, kind);
    push(out, from + m.index, from + m.index + m[0].length, "j");
    last = from + m.index + m[0].length;
  }
  push(out, last, to, kind);
}

// --- Markdown -------------------------------------------------------------------------------------------------------------------

function mdLine(line, state) {
  const out = [];
  let st = state || { fence: false, comment: false };
  if (st.comment) {
    const end = line.indexOf("-->");
    if (end < 0) {
      push(out, 0, line.length, "c");
      return { tokens: out, state: st };
    }
    push(out, 0, end + 3, "c");
    st = { ...st, comment: false };
    markInline(out, line, end + 3);
    return { tokens: out, state: st };
  }
  if (/^\s*(```|~~~)/.test(line)) {
    push(out, 0, line.length, "p");
    return { tokens: out, state: { ...st, fence: !st.fence } };
  }
  if (st.fence) {
    push(out, 0, line.length, "s");
    return { tokens: out, state: st };
  }
  if (/^#{1,6}\s/.test(line)) {
    push(out, 0, line.length, "h");
    return { tokens: out, state: st };
  }
  const open = line.indexOf("<!--");
  if (open >= 0 && line.indexOf("-->", open) < 0) {
    markInline(out, line.slice(0, open), 0);
    push(out, open, line.length, "c");
    return { tokens: out, state: { ...st, comment: true } };
  }
  markInline(out, line, 0);
  return { tokens: out, state: st };
}

// Comments on one line, links and code spans of a Markdown line.
function markInline(out, line, from) {
  const re = /<!--.*?-->|\[[^\]]*\]\([^)]*\)|`[^`]*`/g;
  re.lastIndex = from;
  for (let m = re.exec(line); m; m = re.exec(line)) {
    push(out, m.index, m.index + m[0].length, m[0].startsWith("<!--") ? "c" : m[0][0] === "`" ? "s" : "a");
  }
}

// --- plain text and template parts ----------------------------------------------------------------------------------------------

function textLine(line) {
  const out = [];
  if (/^\s*#/.test(line)) push(out, line.search(/\S/), line.length, "c");
  return out;
}

// Remove the part of each base token that a template part covers, then add the template parts. The state tells if a `{# #}` comment
// is open at the start of the line.
function overlayTemplates(line, base, state) {
  const parts = [];
  let jc = !!(state && state.jc);
  let i = 0;
  if (jc) {
    const end = line.indexOf("#}");
    if (end < 0) return { tokens: [[0, line.length, "c"]], state: { ...state, jc: true } };
    parts.push([0, end + 2, "c"]);
    i = end + 2;
    jc = false;
  }
  const re = /\{\{.*?\}\}|\{%.*?%\}|\{#.*?#\}|\{#/g;
  re.lastIndex = i;
  for (let m = re.exec(line); m; m = re.exec(line)) {
    if (m[0] === "{#") {
      parts.push([m.index, line.length, "c"]);
      jc = true;
      break;
    }
    parts.push([m.index, m.index + m[0].length, m[0].startsWith("{#") ? "c" : "j"]);
  }
  if (!parts.length) return { tokens: base, state: { ...(state || {}), jc: false } };
  const out = [];
  for (const [from, to, kind] of base) {
    let cur = from;
    for (const [pf, pt] of parts) {
      if (pt <= cur || pf >= to) continue;
      if (pf > cur) out.push([cur, pf, kind]);
      cur = Math.max(cur, pt);
    }
    if (cur < to) out.push([cur, to, kind]);
  }
  out.push(...parts);
  out.sort((a, b) => a[0] - b[0] || a[1] - b[1]);
  return { tokens: out, state: { ...(state || {}), jc } };
}

// --- the entry ----------------------------------------------------------------------------------------------------------------------

// The state at the start of a text.
export const startState = () => null;

// Read one line. `reader` is a language of BY_EXTENSION or `text`. `template` is true for a `j2` file and for a plain text file.
export function tokenizeLine(reader, line, state, template = false) {
  try {
    const st = state || {};
    let tokens;
    let inner = st.inner || null;
    if (reader === "yml") {
      const r = yamlLine(line, inner);
      tokens = r.tokens;
      inner = r.state;
    } else if (reader === "md") {
      const r = mdLine(line, inner);
      tokens = r.tokens;
      inner = r.state;
    } else if (reader === "cfg") tokens = iniLine(line, { semi: true, conf: false });
    else if (reader === "conf") tokens = iniLine(line, { semi: true, conf: true });
    else if (reader === "toml") tokens = iniLine(line, { semi: false, conf: false });
    else if (reader === "json") tokens = jsonLine(line);
    else if (reader === "sh") tokens = shLine(line);
    else tokens = textLine(line);
    if (template) {
      const r = overlayTemplates(line, tokens, st);
      return { tokens: r.tokens, state: { jc: r.state.jc, inner } };
    }
    return { tokens, state: inner ? { jc: false, inner } : null };
  } catch (error) {
    return { tokens: [], state: null };
  }
}

// Read a whole text. It gives one list of tokens for each line. The text splits at U+000A, and a last empty line is kept.
export function tokenizeText(lang, path, text) {
  const reader = readerOf(lang, path);
  const template = lang === "j2" || lang === "text";
  const lines = String(text).split("\n");
  const result = [];
  let state = startState();
  for (const line of lines) {
    const r = tokenizeLine(reader, line, state, template);
    result.push(r.tokens);
    state = r.state;
  }
  return result;
}
