// Tests of web/js/selector/model.js and web/js/header/model.js: the tree to menu model, the one-file folder rows, the state dot (12.2, 12.3).
import test from "node:test";
import assert from "node:assert/strict";
import * as S from "../../../../web/js/selector/model.js";
import * as H from "../../../../web/js/header/model.js";

const tree = (paths, invs = ["production", "staging"], dir = "playbooks") => ({
  volume: { id: "main", profile: "volume", inventories_dir: "inventories", playbooks_dir: dir },
  inventories: invs.map((name) => ({ name, hosts_file: `inventories/${name}/hosts.yml` })),
  playbooks: paths.map((path) => ({ path })),
});
const P = ["playbooks/job/update-job.yml", "playbooks/mailer/deploy-mailer.yml", "playbooks/mailer/render-mailer-config.yml", "playbooks/site.yml", "playbooks/proxy/a.yml", "playbooks/proxy/b.yml"];

test("5.9 the folder of the playbooks is volume.playbooks_dir, with one segment or more", () => {
  assert.equal(S.playbooksDir(tree(P)), "playbooks");
  assert.equal(S.playbooksDir(tree(["ops/pb/a.yml"], ["p"], "ops/pb")), "ops/pb");
});

test("12.3 the page strips the folder that the tree gives, not a folder that it derives from the paths (5.9)", () => {
  // One playbook only: the paths alone would name the folder `playbooks/ops`. The tree names `playbooks`.
  const one = S.selectorModel(tree(["playbooks/ops/a.yml"])).inventories[0].children;
  assert.deepEqual(one.map((r) => `${r.kind}:${r.label}`), ["playbook:ops/a.yml"]);
  // A folder of two segments.
  const deep = S.selectorModel(tree(["ops/pb/x.yml", "ops/pb/y/a.yml", "ops/pb/y/b.yml"], ["p"], "ops/pb")).inventories[0].children;
  assert.deepEqual(deep.map((r) => `${r.kind}:${r.label}`), ["playbook:x.yml", "folder:y"]);
});

test("12.3 the volume row has the tag writable and its children are the inventories", () => {
  const m = S.selectorModel(tree(P));
  assert.equal(m.label, "main");
  assert.equal(m.tag, "writable");
  assert.deepEqual(m.inventories.map((i) => i.name), ["production", "staging"]);
});

test("12.3 with a read-only store the tag of the volume row is read-only", () => {
  assert.equal(S.selectorModel(tree(P), true).tag, "read-only");
  assert.equal(S.selectorModel(tree(P), false).tag, "writable");
  assert.equal(S.selectorModel(tree(P)).tag, "writable");
});

test("12.3 a folder with ONE playbook is one row folder/file.yml; a folder with two is a row with a chevron; files of the root come first", () => {
  const rows = S.selectorModel(tree(P)).inventories[0].children;
  assert.deepEqual(rows.map((r) => `${r.kind}:${r.label}`), ["playbook:site.yml", "playbook:job/update-job.yml", "folder:mailer", "folder:proxy"]);
  const mailer = rows.find((r) => r.label === "mailer");
  assert.deepEqual(mailer.children.map((r) => r.label), ["deploy-mailer.yml", "render-mailer-config.yml"]);
});

test("12.3 the one-file rule holds at each depth", () => {
  const rows = S.selectorModel(tree(["p/ops/db/x.yml", "p/ops/net/a.yml", "p/ops/net/b.yml"], ["production", "staging"], "p")).inventories[0].children;
  assert.equal(rows.length, 1);
  assert.equal(rows[0].kind, "folder");
  assert.deepEqual(rows[0].children.map((r) => `${r.kind}:${r.label}`), ["playbook:db/x.yml", "folder:net"]);
});

test("12.3 each inventory lists every playbook of the volume, with the full path", () => {
  const m = S.selectorModel(tree(P));
  for (const inv of m.inventories) assert.deepEqual(S.playbookPaths(inv.children).sort(), [...P].sort());
});

test("12.3 a folder row has a key that holds the inventory, so two inventories keep their own open state", () => {
  const m = S.selectorModel(tree(P));
  const k = (i) => i.children.find((r) => r.label === "mailer").key;
  assert.notEqual(k(m.inventories[0]), k(m.inventories[1]));
});

test("12.3 the groups to open for the selected pair: the volume, the inventory and the folders on the way", () => {
  const m = S.selectorModel(tree(P));
  assert.deepEqual(S.keysToShow(m, "production", "playbooks/mailer/deploy-mailer.yml"), ["vol", "inv:production", "production/mailer"]);
  assert.deepEqual(S.keysToShow(m, "staging", "playbooks/site.yml"), ["vol", "inv:staging"]);
  assert.deepEqual(S.keysToShow(m, "nope", "x"), []);
});

test("12.3 the text of the selector button is <inventory> / <playbook file>", () => {
  assert.deepEqual(S.selectorText("production", "playbooks/job/update-job.yml"), { inv: "production / ", file: "update-job.yml" });
  assert.equal(S.baseName("a/b/c.yml"), "c.yml");
  assert.equal(S.baseName("c.yml"), "c.yml");
});

test("12.2 the dot follows the state of the pair (5.10): blue, red, green, grey, and always a word", () => {
  assert.equal(H.dotOf("running").cls, "dot dot--run dot--pulse");
  assert.equal(H.dotOf("starting").cls, "dot dot--run dot--pulse");
  assert.equal(H.dotOf("failed").cls, "dot dot--bad");
  assert.equal(H.dotOf("lost").cls, "dot dot--bad");
  assert.equal(H.dotOf("passed").cls, "dot dot--ok");
  assert.equal(H.dotOf("idle").cls, "dot dot--idle");
  assert.equal(H.dotOf("canceled").cls, "dot dot--idle");
  for (const s of H.DOT_STATES) assert.ok(H.dotOf(s).word.length > 0);
});

test("12.2 a state that the spec does not name gives a grey dot and its own word", () => {
  assert.deepEqual(H.dotOf("weird"), { cls: "dot dot--idle", word: "weird" });
});

test("12.2 the brand shows the version and the build of the session", () => {
  assert.equal(H.brandText({ version: "0.1.1", build: "abc123" }), "0.1.1:abc123");
});
