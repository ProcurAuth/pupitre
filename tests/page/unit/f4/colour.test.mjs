// Tests of web/js/lib/colour/ (12.25): the languages, the tokenizers, the bounds of the colour view.
import test from "node:test";
import assert from "node:assert/strict";
import { baseLangOf, langOf, readerOf, tokenizeLine, tokenizeText } from "../../../../web/js/lib/colour/tokens.js";
import { MARGIN_LINES, MAX_DRAWN_TOKENS, MAX_LINE_TOKENS, Tokens, drawWindow, planDraw, visibleLines } from "../../../../web/js/lib/colour/view.js";

// The text of each token, as "kind:text" in one list for the whole text.
function kinds(lang, path, text) {
  const lines = text.split("\n");
  return tokenizeText(lang, path, text).flatMap((ts, i) => ts.map(([a, b, k]) => `${k}:${lines[i].slice(a, b)}`));
}

test("12.25 the language of a file name", () => {
  assert.equal(langOf("a/b.yml"), "yml");
  assert.equal(langOf("a/b.yaml"), "yml");
  assert.equal(langOf("ansible.cfg"), "cfg");
  assert.equal(langOf("x.ini"), "cfg");
  assert.equal(langOf("x.cfg"), "cfg");
  assert.equal(langOf("x.conf"), "conf");
  assert.equal(langOf("x.toml"), "toml");
  assert.equal(langOf("x.json"), "json");
  assert.equal(langOf("x.md"), "md");
  assert.equal(langOf("x.sh"), "sh");
  assert.equal(langOf("hosts"), "text");
  assert.equal(langOf("a/app.conf.j2"), "j2");
  assert.equal(baseLangOf("a/app.conf.j2".replace(/\.j2$/, "")), "conf");
  assert.equal(readerOf("j2", "a/x.yml.j2"), "yml");
  assert.equal(readerOf("j2", "a/x.service.j2"), "text");
});

test("12.25 yml: comments, keys, strings, numbers, booleans, anchors, block scalars", () => {
  const out = kinds("yml", "a.yml", "- name: Do it  # note\n  vars:\n    a: 1\n    b: yes\n    c: &x [1, \"z\"]\n    d: |\n      text {{ y }}\n    e: null");
  assert.deepEqual(out.slice(0, 3), ["k:name", "s:Do it", "c:# note"]);
  assert.ok(out.includes("n:1"));
  assert.ok(out.includes("n:yes"), "a YAML 1.1 boolean");
  assert.ok(out.includes("a:&x"));
  assert.ok(out.includes("a:|"));
  assert.ok(out.includes("s:text {{ y }}"), "a line of a block scalar is a string");
  assert.ok(out.includes("n:null"));
});

test("12.25 cfg: sections, keys, equals, values, comments with # or ;", () => {
  const out = kinds("cfg", "ansible.cfg", "# top\n[defaults]\nforks = 5\nname = a ; note\n; end");
  assert.deepEqual(out, ["c:# top", "h:[defaults]", "k:forks", "p:=", "n:5", "k:name", "p:=", "s:a", "c:; note", "c:; end"]);
});

test("12.25 conf: block names, braces, directives, numbers, comments", () => {
  const out = kinds("conf", "a.conf", "/var/log/*.log {\n  rotate 4 # c\n}");
  assert.deepEqual(out, ["h:/var/log/*.log", "p:{", "k:rotate", "n:4", "c:# c", "p:}"]);
});

test("12.25 toml: tables, keys, strings, dates, booleans, comments", () => {
  const out = kinds("toml", "a.toml", "[job]\nzone = \"eu\"\nd = 1979-05-27\nf = true # c");
  assert.deepEqual(out, ["h:[job]", "k:zone", "p:=", "s:\"eu\"", "k:d", "p:=", "n:1979-05-27", "k:f", "p:=", "n:true", "c:# c"]);
});

test("12.25 json: keys, strings, numbers, booleans, null, punctuation", () => {
  const out = kinds("json", "a.json", "{\"a\": [1, true, null], \"b\": \"x\"}");
  assert.ok(out.includes("k:\"a\"") && out.includes("n:1") && out.includes("n:true") && out.includes("n:null") && out.includes("s:\"x\""));
});

test("12.25 md: headings, fences, comments, links", () => {
  const out = kinds("md", "a.md", "# T\n```\ncode\n```\nsee [l](u) <!-- c -->");
  assert.deepEqual(out, ["h:# T", "p:```", "s:code", "p:```", "a:[l](u)", "c:<!-- c -->"]);
});

test("12.25 sh: comments, assignments, $VAR", () => {
  const out = kinds("sh", "a.sh", "#!/bin/sh\nFOO=bar\necho \"$X\" ${Y}");
  assert.ok(out.includes("c:#!/bin/sh") && out.includes("k:FOO") && out.includes("j:$X") && out.includes("j:${Y}"));
});

test("12.25 j2: the language before .j2 plus the template parts, also over lines", () => {
  const out = kinds("j2", "a.toml.j2", "{# one\n two #}\nname = \"{{ n }}\"\n{% if x %}");
  assert.deepEqual(out.filter((x) => x.startsWith("c:")), ["c:{# one", "c: two #}"]);
  assert.ok(out.includes("j:{{ n }}") && out.includes("j:{% if x %}"));
});

test("12.25 a file with another name is plain text with comments and template parts", () => {
  assert.deepEqual(kinds("text", "hosts", "# c\nplain {{ v }}"), ["c:# c", "j:{{ v }}"]);
});

test("12.25 a tokenizer never fails: a line that it cannot read gives no token", () => {
  for (const lang of ["yml", "cfg", "conf", "toml", "json", "md", "sh", "text"]) {
    for (const line of ["", "\u0000\u0001", "\"unterminated", "{{ {{ {% {#", "x".repeat(5000), "[[[", "<!-- "]) {
      const r = tokenizeLine(lang, line, null, true);
      assert.ok(Array.isArray(r.tokens));
      for (const [a, b] of r.tokens) assert.ok(a >= 0 && b > a && b <= line.length);
    }
  }
});

test("12.25 a tokenizer reads one line with the state at the start of the line", () => {
  const first = tokenizeLine("yml", "d: |", null, false);
  const second = tokenizeLine("yml", "  a: 1", first.state, false);
  assert.deepEqual(second.tokens, [[2, 6, "s"]], "a line of a block scalar is one string");
  const plain = tokenizeLine("yml", "  a: 1", null, false);
  assert.deepEqual(plain.tokens, [[2, 3, "k"], [5, 6, "n"]]);
});

test("12.25 the window is the visible lines and 100 lines above and below", () => {
  assert.equal(MARGIN_LINES, 100);
  assert.deepEqual(drawWindow(150, 170, 1000), [50, 271]);
  assert.deepEqual(drawWindow(0, 10, 1000), [0, 111]);
  assert.deepEqual(drawWindow(990, 999, 1000), [890, 1000]);
  assert.deepEqual(visibleLines(0, 360, 1000, 18), [0, 20]);
});

test("12.25 a line has 400 coloured tokens at most and the drawn part 12,000 at most", () => {
  assert.equal(MAX_LINE_TOKENS, 400);
  assert.equal(MAX_DRAWN_TOKENS, 12000);
  const many = Array.from({ length: 1000 }, (_, i) => [i * 2, i * 2 + 1, "k"]);
  assert.equal(planDraw(0, 1, () => many).length, 400);
  assert.equal(planDraw(0, 100, () => many).length, 12000 > 100 * 400 ? 100 * 400 : 12000);
  const wide = Array.from({ length: 400 }, (_, i) => [i, i + 1, "k"]);
  assert.equal(planDraw(0, 100, () => wide).length, 12000);
});

test("12.25 the tokens of lines are read one time and in order", () => {
  const t = new Tokens("yml", "a.yml");
  t.setText("a: 1\nb: |\n  x\nc: 2");
  assert.deepEqual(t.at(2), [[2, 3, "s"]]);
  assert.deepEqual(t.at(3), [[0, 1, "k"], [3, 4, "n"]]);
  assert.equal(t.tokens.length, 4);
  t.setText("a: 1\nb: 2", 1);
  assert.equal(t.tokens.length, 1);
  assert.deepEqual(t.at(1), [[0, 1, "k"], [3, 4, "n"]]);
});
