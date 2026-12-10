// SPDX-License-Identifier: MIT OR Apache-2.0
// A small reader and splicer of block YAML for the fake PATCH of /api/files (5.16, 2.13).
// A key path has text steps (the key of a map) and integer steps (the index of a list). A text step on a list, an integer step on a
// map, and an index outside a list are refused, as the real server refuses them (`edit_unsupported`). A playbook has a list at its
// root, so its paths start with the index of the play. The reader knows only the block style that the fixtures use.

const SIGNIFICANT = (line) => line.trim() !== '' && !/^\s*#/.test(line) && !/^---\s*$/.test(line) && !/^\.\.\.\s*$/.test(line);
const indentOf = (line) => /^ */.exec(line)[0].length;
const DASH = /^-(\s|$)/;
const KEY = /^([^:#\s-][^:]*|-[^\s:][^:]*):(?:\s+(.*)|)$/;

/** The rows of a region that carry text: {i, col, text}. `first` replaces the first row, for the content after `- `. */
function rowsOf(lines, from, to, first) {
  const out = [];
  for (let i = from; i < to; i++) {
    if (i === from && first) {
      out.push({ i, col: first.col, text: first.text });
      continue;
    }
    if (!SIGNIFICANT(lines[i])) continue;
    const col = indentOf(lines[i]);
    out.push({ i, col, text: lines[i].slice(col) });
  }
  return out;
}

/** Read one container of a region: a map, a list, a scalar or nothing. Each node has the line index `i` of its first row. */
function readContainer(lines, from, to, first) {
  const rows = rowsOf(lines, from, to, first);
  if (!rows.length) return { kind: 'empty', from, to, end: from };
  const col = rows[0].col;
  const end = rows[rows.length - 1].i + 1;
  if (DASH.test(rows[0].text)) {
    const starts = rows.filter((r) => r.col === col && DASH.test(r.text));
    const items = starts.map((r, k) => {
      const stop = k + 1 < starts.length ? starts[k + 1].i : to;
      const rest = r.text.slice(1);
      const lead = rest.length - rest.trimStart().length;
      const content = rest.trim();
      const item = content === '' || content.startsWith('#')
        ? readContainer(lines, r.i + 1, stop, null)
        : readContainer(lines, r.i, stop, { col: col + 1 + lead, text: rest.slice(lead) });
      return { ...item, itemLine: r.i };
    });
    return { kind: 'seq', col, from, to, end, items };
  }
  const starts = rows.filter((r) => r.col === col && !DASH.test(r.text) && KEY.test(r.text));
  if (!starts.length) return { kind: 'scalar', i: rows[0].i, col, end, inline: rows[0].text.trim(), whole: true };
  const entries = starts.map((r, k) => {
    const stop = k + 1 < starts.length ? starts[k + 1].i : to;
    const m = KEY.exec(r.text);
    const inline = (m[2] || '').replace(/\s+#.*$/, '').trim();
    const hasInline = inline !== '' && !inline.startsWith('#');
    const value = hasInline
      ? { kind: 'scalar', i: r.i, col, end: r.i + 1, inline }
      : readContainer(lines, r.i + 1, stop, null);
    return { key: m[1].trim().replace(/^["']|["']$/g, ''), i: r.i, col, value, end: Math.max(value.end, r.i + 1) };
  });
  return { kind: 'map', col, from, to, end, entries };
}

/** The value of the text of a scalar, as the page reads it. */
export function scalarValue(raw) {
  if (/^".*"$/.test(raw)) {
    try { return JSON.parse(raw); } catch { return raw.slice(1, -1); }
  }
  if (/^'.*'$/.test(raw)) return raw.slice(1, -1);
  if (raw === 'true' || raw === 'false') return raw === 'true';
  if (/^-?\d+(\.\d+)?$/.test(raw)) return Number(raw);
  if (/^\[.*\]$/.test(raw)) return raw.slice(1, -1).split(',').map((x) => x.trim()).filter(Boolean);
  return raw;
}

/**
 * Find a key path in a text. It gives one of these:
 *   {state: 'blocked', reason}                         the path cannot lead to a node
 *   {state: 'found', node, entry, value, line}         the node of the path. `entry` is the map entry that holds it, or null
 *   {state: 'missing', depth, parent, entry}           the step `depth` has no entry in `parent`. `entry` holds an empty parent
 */
export function locate(text, steps) {
  const lines = text.split('\n');
  const root = readContainer(lines, 0, lines.length, null);
  let node = root;
  let entry = null;
  for (let depth = 0; depth < steps.length; depth++) {
    const step = steps[depth];
    if (node.kind === 'empty') return { state: 'missing', depth, parent: node, entry };
    if (typeof step === 'string') {
      if (node.kind !== 'map') return { state: 'blocked', reason: 'a key step on a value that is not a map' };
      const hit = node.entries.find((e) => e.key === step);
      if (!hit) return { state: 'missing', depth, parent: node, entry };
      entry = hit;
      node = hit.value;
    } else {
      if (node.kind !== 'seq') return { state: 'blocked', reason: 'an index step on a value that is not a list' };
      if (step >= node.items.length) return { state: 'blocked', reason: 'the index is outside the list' };
      entry = null;
      node = node.items[step];
    }
  }
  const last = steps[steps.length - 1];
  if (typeof last !== 'string') return { state: 'blocked', reason: 'the target is an item of a list' };
  if (node.kind === 'scalar') return { state: 'found', node, entry, value: scalarValue(node.inline), line: node.i + 1 };
  if (node.kind === 'empty') return { state: 'found', node, entry, value: null, line: entry.i + 1 };
  return { state: 'found', node, entry, value: undefined, line: entry.i + 1 };
}

/** The text of a value in a YAML line. */
function yamlText(v) {
  if (typeof v === 'boolean' || typeof v === 'number') return String(v);
  if (Array.isArray(v)) return '[' + v.map(yamlText).join(', ') + ']';
  const s = String(v);
  return /^[A-Za-z0-9_.\/-]+$/.test(s) && !/^(true|false|null|yes|no|on|off|~|\d.*)$/i.test(s) ? s : JSON.stringify(s);
}

/**
 * Write one value. Everything else stays byte for byte. `at` is the answer of `locate`. It gives {text, line}, or {reason} when the
 * fake cannot write the value (the page then shows `edit_unsupported`).
 */
export function splice(text, steps, at, value) {
  const lines = text === '' ? [] : text.replace(/\n$/, '').split('\n');
  if (at.state === 'found') {
    if (at.value === undefined) return { reason: 'value_kind' };
    if (at.node.kind === 'scalar' && /^[|>]/.test(at.node.inline)) return { reason: 'value_kind' };
    const row = at.entry.i;
    lines[row] = lines[row].replace(/^(\s*[^:#\s][^:]*:\s*).*$/, (m, head) => head.replace(/:\s*$/, ': ') + yamlText(value));
    return { text: lines.join('\n') + '\n', line: row + 1 };
  }
  const rest = steps.slice(at.depth);
  if (rest.some((s) => typeof s !== 'string')) return { reason: 'parent_absent' };
  const make = (indent) => rest.map((key, k) => ' '.repeat(indent + 2 * k) + (k === rest.length - 1 ? `${key}: ${yamlText(value)}` : `${key}:`));
  const parent = at.parent;
  let insertAt;
  let made;
  if (parent.kind === 'map') {
    insertAt = parent.end;
    made = make(parent.col);
  } else if (parent.kind === 'empty' && at.entry) {
    // A key with no value: the new lines go under it.
    insertAt = at.entry.i + 1;
    made = make(at.entry.col + 2);
  } else if (parent.kind === 'empty' && at.depth === 0 && rest.length === 1) {
    insertAt = lines.length;
    while (insertAt > 0 && !lines[insertAt - 1].trim()) insertAt--;
    made = make(0);
  } else return { reason: 'parent_absent' };
  lines.splice(insertAt, 0, ...made);
  return { text: lines.join('\n') + '\n', line: insertAt + made.length };
}
