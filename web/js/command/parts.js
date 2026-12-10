// The colour parts of a display form (12.8, 12.11). The input is the text of 4.16. The output is a list of parts:
//   [text, class, key, group, path]
// `class` is the colour class of the terminal (term19s.css). `key` names a token that flashes when it changes: `limit`, `inv`, `pb`.
// `group` names a group of parts that flash together (the whole -e block, 12.8). `path` is the path of a file that the part links to
// (the inventory path and the playbook path, 12.8). A part with the text "\n" ends a line. This module is pure.

import { NO_HOST } from "./grammar.js";

const RJ = /("(?:[^"\\]|\\.)*")(\s*:)?|(-?\d+(?:\.\d+)?(?:[eE][+-]?\d+)?)(?![\w.])|\b(true|false|null)\b|([{}[\],:])|(\s+)|([^"\s{}[\],:]+)|(.)/g;

// The parts of a text that holds JSON: key, string, number, boolean or null, punctuation (12.11).
export function jsonParts(s) {
  const out = [];
  RJ.lastIndex = 0;
  let m;
  while ((m = RJ.exec(s))) {
    if (m[1]) {
      if (m[2]) {
        out.push([m[1], "t-key"]);
        out.push([m[2], "t-pun"]);
      } else out.push([m[1], "t-str"]);
    } else if (m[3] !== undefined) out.push([m[3], "t-num"]);
    else if (m[4]) out.push([m[4], "t-bool"]);
    else if (m[5]) out.push([m[5], "t-pun"]);
    else out.push([m[0], ""]);
  }
  return out;
}

// One line of the -e block. The text '\'' (a single quote in a value) is dim and the JSON keeps its colours.
function blockPieces(txt) {
  const out = [];
  jsonParts(txt.replace(/'\\''/g, "'")).forEach(([text, cls]) => {
    if (!text.includes("'")) {
      out.push([text, cls]);
      return;
    }
    text.split("'").forEach((piece, i) => {
      if (i) out.push(["'\\''", "t-dim"]);
      if (piece) out.push([piece, cls]);
    });
  });
  return out;
}

const BLOCK = "e:vars";

export function commandParts(text) {
  const out = [];
  let first = true;
  let inBlock = false;
  text.split("\n").forEach((line, li) => {
    // The lines of the -e block (opening, one key for each line, closing) are one group: they flash together.
    if (li) out.push(["\n", "", "", inBlock ? BLOCK : ""]);
    if (line.charAt(0) === "#") {
      // The zero-host form: the whole command is a comment, the line of the limit is amber, the inventory and the playbook stay links.
      const link = /^(#\s+-i )(\S+)( \\)?$/.exec(line) || /^(#\s+)(playbooks\/\S+)( \\)?$/.exec(line);
      if (link) {
        out.push([link[1], "t-dim"], [link[2], "t-dim", "", "", link[2]]);
        if (link[3]) out.push([link[3], "t-dim"]);
        first = false;
        return;
      }
      const at = line.indexOf(NO_HOST);
      if (at >= 0) out.push([line.slice(0, at), "t-dim"], [line.slice(at), "t-warn"]);
      else out.push([line, "t-dim"]);
      first = false;
      return;
    }
    const cont = / \\$/.test(line);
    const rest = cont ? line.slice(0, -2) : line;
    const m = /^( *)(.*)$/.exec(rest);
    const ind = m[1];
    const body = m[2];
    let g;
    if (inBlock) {
      if (body === "}'") {
        out.push([ind, "", "", BLOCK], ["}", "t-pun", "", BLOCK], ["'", "t-dim", "", BLOCK]);
        inBlock = false;
      } else {
        out.push([ind, "", "", BLOCK]);
        blockPieces(body).forEach(([t, c]) => out.push([t, c, "", BLOCK]));
      }
    } else if (first) {
      const fm = /^(ansible-playbook)( --check --diff)?$/.exec(body);
      if (fm && fm[2]) out.push([fm[1], "t-white t-b"], [" ", ""], ["--check", "t-flag", "check"], [" ", ""], ["--diff", "t-flag", "check"]);
      else out.push([body, "t-white t-b"]);
      first = false;
    } else if (body === "-e '{") {
      inBlock = true;
      out.push([ind, "", "", BLOCK], ["-e", "t-flag", "", BLOCK], [" ", "", "", BLOCK], ["'", "t-dim", "", BLOCK], ["{", "t-pun", "", BLOCK]);
    } else if ((g = /^-i (.*)$/.exec(body))) {
      out.push([ind, ""], ["-i", "t-flag"], [" ", ""], [g[1], "t-white", "inv", "", g[1]]);
    } else if ((g = /^--limit (.*)$/.exec(body))) {
      out.push([ind, ""], ["--limit", "t-flag"], [" ", ""], [g[1], "t-val", "limit"]);
    } else if (/^--[a-z]/.test(body)) {
      out.push([ind, ""], [body, "t-flag", "check"]);
    } else {
      out.push([ind, ""], [body, "t-white", "pb", "", body]);
    }
    if (cont) out.push([" ", ""], ["\\", "t-dim"]);
  });
  return out;
}
