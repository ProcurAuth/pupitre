// Tests of web/js/volume/model.js and web/js/rules/model.js: the Volume view and the Rules page (12.17, 12.18).
import test from "node:test";
import assert from "node:assert/strict";
import * as V from "../../../../web/js/volume/model.js";
import * as R from "../../../../web/js/rules/model.js";

const tree = (profile = "volume") => ({
  volume: { id: "main", profile, ...(profile === "volume" ? { path: "/srv/ansible", rescan_interval_s: 5 } : {}), history_keep: 100, counts: { playbooks: 8, inventories: 2, roles: 5, refused: 1 }, refused_files: [{ path: "roles/x/tasks/a.yml", rules: ["A1", "A3"] }] },
  inventories: [{ name: "production", hosts_file: "inventories/production/hosts.yml" }],
  playbooks: [{ path: "playbooks/a.yml" }],
});

test("12.17 the facts: name, profile, path, counts, refused count, history_keep, read-only line, rescan interval (profile volume)", () => {
  assert.deepEqual(V.volumeFacts(tree()).map((f) => [f.label, f.value]), [
    ["Volume", "main"], ["Profile", "volume"], ["Path", "/srv/ansible"], ["Playbooks", "8"], ["Inventories", "2"], ["Roles", "5"], ["Refused files", "1"], ["History kept", "100"], ["Read-only", "no"], ["Rescan interval", "5 s"],
  ]);
});

test("12.17 with a read-only store the view has the line Read-only: yes and no history_keep", () => {
  const ro = tree();
  delete ro.volume.history_keep;
  const facts = V.volumeFacts(ro, true).map((f) => [f.label, f.value]);
  assert.deepEqual(facts.filter(([l]) => l === "Read-only"), [["Read-only", "yes"]]);
  assert.ok(!facts.some(([l]) => l === "History kept"));
  assert.ok(V.volumeTip(ro, true).split("\n").includes("Read-only: yes"));
  assert.ok(V.volumeTip(tree()).split("\n").includes("Read-only: no"));
});

test("12.17 the path and the rescan interval exist in the profile volume only", () => {
  const labels = V.volumeFacts(tree("postgres")).map((f) => f.label);
  assert.ok(!labels.includes("Path"));
  assert.ok(!labels.includes("Rescan interval"));
  assert.ok(labels.includes("History kept"));
});

test("12.17 the tooltip of the folder button has the same facts, one for each line", () => {
  const tip = V.volumeTip(tree());
  assert.equal(tip.split("\n").length, 10);
  assert.ok(tip.startsWith("Volume: main\nProfile: volume\nPath: /srv/ansible"));
});

test("12.17 a link of the list opens Details on the file and keeps the pair; with no pair, the first pair of the tree", () => {
  assert.deepEqual(V.detailsPatch(tree(), { inv: "staging", pb: "playbooks/z.yml" }, "f.yml"), { page: null, tab: "details", file: { path: "f.yml", line: 0 }, inv: "staging", pb: "playbooks/z.yml" });
  assert.deepEqual(V.detailsPatch(tree(), {}, "f.yml"), { page: null, tab: "details", file: { path: "f.yml", line: 0 }, inv: "production", pb: "playbooks/a.yml" });
  assert.deepEqual(V.detailsPatch({ inventories: [], playbooks: [] }, {}, "f.yml"), { page: null, tab: "details", file: { path: "f.yml", line: 0 } });
});

test("12.17 a refused file line: the path and the rule ids", () => {
  assert.equal(V.refusedText({ path: "a.yml", rules: ["A1", "A3"] }), "a.yml (A1, A3)");
});

const data = {
  rules: [{ id: "A1", name: "Allowed modules", why: "w", change: "c", files: ["f1.yml", "f2.yml"] }, { id: "A2", name: "No local_action", why: "w2", change: "c2", files: [] }],
  modules: ["ansible.builtin.copy", { name: "ansible.builtin.file" }],
  lookups: ["env"],
  forbidden_keywords: [{ keyword: "delegate_to", why: "x" }],
  refused_variables: [{ name: "ansible_host", why: "y" }],
  pupitre_variables: [{ name: "pupitre_run_id", type: "text", meaning: "m", read: "r" }],
  layout: { entries: [{ path: "ansible.cfg", meaning: "settings" }] },
};

test("12.18 the table of rules: name, id, reason, change and the files that fail the rule", () => {
  const rows = R.ruleRows(data);
  assert.deepEqual(rows.map((r) => [r.id, r.name, r.why, r.change, r.files.length]), [["A1", "Allowed modules", "w", "c", 2], ["A2", "No local_action", "w2", "c2", 0]]);
});

test("12.18 the count of a rule is a link to its first file; a rule with no file has no link", () => {
  const rows = R.ruleRows(data);
  assert.equal(R.firstFile(rows[0]), "f1.yml");
  assert.equal(R.firstFile(rows[1]), null);
});

test("12.18 the chips take the names of the modules and of the lookups, as text or as an object", () => {
  assert.deepEqual(R.chipNames(data.modules), ["ansible.builtin.copy", "ansible.builtin.file"]);
  assert.deepEqual(R.chipNames(data.lookups), ["env"]);
  assert.deepEqual(R.chipNames(undefined), []);
});

test("12.18 the tables of keywords, variables, reserved names and layout", () => {
  assert.deepEqual(R.keywordRows(data), [{ keyword: "delegate_to", rule: "", why: "x" }]);
  assert.deepEqual(R.variableRows(data), [{ name: "ansible_host", why: "y" }]);
  assert.deepEqual(R.reservedRows(data), [{ name: "pupitre_run_id", type: "text", meaning: "m", read: "r" }]);
  assert.deepEqual(R.layoutRows(data), [{ path: "ansible.cfg", meaning: "settings" }]);
  assert.deepEqual(R.layoutRows({}), []);
});

test("12.18 the sentence under the lists", () => {
  assert.equal(R.NOTE, "They come from the configuration of Pupitre.");
});
