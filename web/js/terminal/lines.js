// The lines of the terminal (12.11). This module is pure. It turns the output text of ansible-playbook into a list of lines, each with
// a kind that the colours follow. The text of a line never holds a control character: each one is a visible symbol (12.24).
//
// A line is {k, t, h, b, n, p}:
//   k   the kind: cmd, play, task, recapb, ok, changed, skip, fatal, err, recap, blank, plain
//   t   the text (what the terminal shows, and what Copy writes; a banner keeps the star fill of the output)
//   h   the host of the line, or null (a line with no host shows with each host filter)
//   b   for a banner: the text before the star fill
//   n   for a banner: the name of the play or the task
//   p   for a recap line: the coloured parts

import { commandParts, jsonParts } from "../command/parts.js";

// Each control character is a visible symbol: U+0000 to U+001F give U+2400 to U+241F, and U+007F gives U+2421 (12.11, 12.24).
// eslint-disable-next-line no-control-regex
const CONTROL = /[\u0000-\u001f\u007f]/g;
export function visible(text) {
  return String(text).replace(CONTROL, (c) => String.fromCharCode(c === "\u007f" ? 0x2421 : 0x2400 + c.charCodeAt(0)));
}

export const HOST_WORD = Object.freeze({ ok: "Passed", changed: "Changed", failed: "Failed", unreachable: "Unreachable", running: "Running", pending: "Waits", skipped: "Not started" });

const line = (k, t, h = null, extra = {}) => ({ k, t, h, b: null, n: "", p: null, ...extra });

const STAR = /\s*\*{3,}\s*$/;
const RESULT = /^(ok|changed|skipping|fatal|rescued|ignored)(: )(\[[^\]]*\])(: )?(FAILED!|UNREACHABLE!)?( => )?([\s\S]*)$/;
const RECAP = /^(\S+)\s*:\s+ok=(\d+)\s+changed=(\d+)\s+unreachable=(\d+)\s+failed=(\d+)\s+skipped=(\d+)\s+rescued=(\d+)\s+ignored=(\d+)\s*$/;
const KIND_OF = { ok: "ok", changed: "changed", skipping: "skip", fatal: "fatal", rescued: "ok", ignored: "ok" };
const VALUE_CLASS = { ok: "t-ok", changed: "t-ch", skipping: "t-skip", fatal: "t-bad t-b", rescued: "t-blue", ignored: "t-blue" };

// The host of a result line: the first name inside the brackets (`[web-01 -> db-01]` gives `web-01`).
function hostOf(bracket) {
  const m = /^\[([^\]\s]+)/.exec(bracket);
  return m ? m[1] : null;
}

// `full` is the line as the output has it, with the star fill. A copy writes it: the terminal shows the same banner.
export function bannerLine(kind, name, full) {
  const head = kind === "PLAY RECAP" ? "PLAY RECAP " : `${kind} [${name}] `;
  return line(kind === "PLAY" ? "play" : kind === "TASK" ? "task" : "recapb", full ?? head, null, { b: head, n: name || "" });
}

// The parts of a result line: the status word and the host in one colour, the arrow and the JSON after it.
export function resultParts(t) {
  const m = RESULT.exec(t);
  if (!m) return [[t, ""]];
  let cls = VALUE_CLASS[m[1]];
  if (m[5] === "UNREACHABLE!") cls = "t-unr t-b";
  const out = [[m[1] + m[2] + m[3] + (m[4] || "") + (m[5] || ""), cls]];
  if (m[6]) out.push([m[6], "t-dim"]);
  if (m[7]) {
    if (m[7].charAt(0) === "{") jsonParts(m[7]).forEach((x) => out.push(x));
    else out.push([m[7], "t-dim"]);
  }
  return out;
}

// The lines of one output text. The text of the output can end with a partial line: the last line is kept as it is.
export function outputLines(text) {
  const out = [];
  const recapRows = [];
  const raw = String(text).split("\n");
  if (raw.length && raw[raw.length - 1] === "") raw.pop();
  for (const original of raw) {
    const t = visible(original);
    let m;
    if (t === "") out.push(line("blank", ""));
    else if ((m = /^PLAY RECAP\b/.exec(t))) out.push(bannerLine("PLAY RECAP", "", t));
    else if ((m = /^PLAY \[(.*)\]\s*\*{3,}\s*$/.exec(t))) out.push(bannerLine("PLAY", m[1], t));
    else if ((m = /^TASK \[(.*)\]\s*\*{3,}\s*$/.exec(t))) out.push(bannerLine("TASK", m[1], t));
    else if ((m = RECAP.exec(t))) {
      const row = line("recap", t, m[1], { p: null });
      row.counts = { ok: +m[2], changed: +m[3], unreachable: +m[4], failed: +m[5], skipped: +m[6], rescued: +m[7], ignored: +m[8] };
      recapRows.push(row);
      out.push(row);
    } else if ((m = RESULT.exec(t))) out.push(line(KIND_OF[m[1]], t, hostOf(m[3])));
    else if (/^(\[ERROR\]|ERROR!)/.test(t)) out.push(line("err", t));
    else out.push(line("plain", t));
  }
  finishRecap(recapRows);
  return out;
}

const FIELDS = [["ok", "t-ok"], ["changed", "t-ch"], ["unreachable", "t-unr"], ["failed", "t-bad"], ["skipped", "t-skip"], ["rescued", "t-blue"], ["ignored", "t-blue"]];

// The recap lines get one host column with the width of the longest host name (12.11), and a colour for each counter.
function finishRecap(rows) {
  if (!rows.length) return;
  const width = Math.max(9, ...rows.map((r) => r.h.length));
  for (const r of rows) {
    const c = r.counts;
    const hostClass = c.failed ? "t-bad t-b" : c.unreachable ? "t-unr t-b" : c.changed ? "t-ch t-b" : "t-ok t-b";
    const host = r.h + " ".repeat(width - r.h.length + 1);
    const parts = [[host, hostClass], [": ", ""]];
    let text = `${host}: `;
    FIELDS.forEach(([name, cls], i) => {
      let s = `${name}=${c[name]}`;
      s += " ".repeat(Math.max(1, 5 - String(c[name]).length));
      if (i === FIELDS.length - 1) s = s.replace(/\s+$/, "");
      parts.push([s, c[name] ? cls : "t-dim"]);
      text += s;
    });
    r.t = text;
    r.p = parts;
  }
}

// The lines of the command (12.8). The command is the first block of the terminal. It has the kind `cmd`, one line for each line of the text.
export function commandBlock(text) {
  return text.split("\n").map((t, i) => line("cmd", t, null, { first: i === 0 }));
}

// The parts of a command line are the parts of the whole command: the caller cuts them at each "\n" part.
export { commandParts };

// The text that a copy or a download writes (12.8, 12.11): the lines as the terminal shows them, with no colour code. `filter` is a
// host name or "". A line that names no host shows with each filter. Two blank lines in a row are one.
export function plainText(lines, filter = "") {
  const out = [];
  let lastBlank = true;
  for (const l of lines) {
    if (filter && l.h && l.h !== filter) continue;
    if (l.k === "blank") {
      if (lastBlank) continue;
      lastBlank = true;
    } else lastBlank = false;
    out.push(l.t);
  }
  return out.join("\n") + "\n";
}
