// The display grammar of the command (4.16, 12.8) against the shared vectors of tests/vectors/command (the file of the server).
// 12.8 and 4.16: the page and the server build the same display form for the same input.
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { displayCommand, jsonText, shellQuote } from "../../../../web/js/command/grammar.js";

const here = path.dirname(fileURLToPath(import.meta.url));
const FILE = path.join(here, "..", "..", "..", "vectors", "command", "vectors.json");

// The vector file comes from the server (4.16). The test reads it from the tree and never from the environment. A missing file is a failure.
const vectors = JSON.parse(fs.readFileSync(FILE, "utf8"));

test("12.8 the vector file has the cases and the zero-host form", () => {
  assert.ok(vectors.cases.length >= 10);
  assert.ok(vectors.zero_host.length >= 2);
});

for (const c of vectors.cases) {
  test(`4.16 vector ${c.name}: the display form is the vector text`, () => {
    const got = displayCommand({ mode: c.input.mode, inventory: c.input.inventory, hosts: c.input.hosts, vars: c.input.vars, playbook: c.input.playbook });
    assert.equal(got, c.display);
  });
}

for (const c of vectors.zero_host) {
  test(`4.16 zero-host vector ${c.name}: the page form is the vector text`, () => {
    const got = displayCommand({ mode: c.input.mode, inventory: c.input.inventory, hosts: c.input.hosts, vars: c.input.vars, playbook: c.input.playbook });
    assert.equal(got, c.display);
  });
}

test("4.16 the Check form has --check --diff after the program", () => {
  const text = displayCommand({ mode: "check", inventory: "inventories/production/hosts.yml", hosts: ["web-01"], vars: [], playbook: "playbooks/site.yml" });
  assert.equal(text.split("\n")[0], "ansible-playbook --check --diff \\");
});

test("4.16 the Apply form has no option after the program, no final line end and no final backslash", () => {
  const text = displayCommand({ mode: "apply", inventory: "inventories/production/hosts.yml", hosts: ["web-01", "web-02"], vars: [], playbook: "playbooks/site.yml" });
  assert.equal(text, "ansible-playbook \\\n  -i inventories/production/hosts.yml \\\n  --limit web-01,web-02 \\\n  playbooks/site.yml");
});

test("4.16 the zero-host form is a comment and has no --limit", () => {
  const text = displayCommand({ mode: "apply", inventory: "inventories/production/hosts.yml", hosts: [], vars: [{ name: "a", value: true }], playbook: "playbooks/site.yml" });
  assert.ok(text.split("\n").every((l) => l.startsWith("# ")));
  assert.ok(!text.includes("--limit"));
  assert.ok(text.includes("#   select at least one host\n"));
});

test("4.16 a single quote in a value is written as '\\'' and a $ stays literal", () => {
  const text = displayCommand({ mode: "apply", inventory: "i/hosts.yml", hosts: ["a"], vars: [{ name: "x", value: "it's $HOME" }], playbook: "p.yml" });
  assert.ok(text.includes(`"x": "it'\\''s $HOME"`));
});

test("4.16 jsonText uses the separators of Python json.dumps and keeps non-ASCII text", () => {
  assert.equal(jsonText({ b: [1, "é"], a: true }), `{"a": true, "b": [1, "é"]}`);
});

test("4.16 jsonText puts the members of an object in the byte order of the UTF-8 names", () => {
  // U+FF5E (3 bytes, EF BD 9E) is after U+1F600 (4 bytes, F0 9F 98 80) in UTF-16 order but before it in byte order.
  assert.equal(jsonText({ "\u{1F600}": 1, "\uFF5E": 2, B: 3, a: 4, aa: 5 }), `{"B": 3, "a": 4, "aa": 5, "\uFF5E": 2, "\u{1F600}": 1}`);
});

test("4.16 shellQuote quotes an argument outside the safe set", () => {
  assert.equal(shellQuote("a/b-c.yml"), "a/b-c.yml");
  assert.equal(shellQuote("a b"), "'a b'");
});
