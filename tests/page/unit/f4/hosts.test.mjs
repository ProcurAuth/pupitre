// Tests of web/js/hosts/model.js (12.13, 10.13, 10.14): the layers, the differs mark, the write target.
import test from "node:test";
import assert from "node:assert/strict";
import * as M from "../../../../web/js/hosts/model.js";

test("10.13 the layers come in the order of Ansible and the precedence line names only the layers of the cells", () => {
  const cell = (layer) => ({ value: 1, layer, file: "f", line: 1, overrides: false });
  const matrix = { hosts: ["a"], sections: [{ rows: [{ cells: { a: cell("host_vars") } }, { cells: { a: cell("role_defaults") } }, { cells: { a: cell("group_vars") } }, { cells: { a: cell("group_vars") } }] }] };
  assert.deepEqual(M.precedenceLayers(matrix).map((l) => l.label), ["role defaults", "group_vars/<group>", "host_vars"]);
  assert.ok(M.layerOf("role_defaults").rank < M.layerOf("group_vars_all").rank);
  assert.ok(M.layerOf("group_vars_all").rank < M.layerOf("group_vars").rank);
  assert.ok(M.layerOf("group_vars").rank < M.layerOf("host_vars").rank);
});

test("10.13 the page knows the 14 layer names of the table and no other form", () => {
  const names = ["role_defaults", "inventory_group_vars", "group_vars_all", "group_vars", "inventory_host_vars", "host_vars", "play_vars", "play_vars_files", "role_vars", "block_task_vars", "include_vars", "role_params", "include_params", "extra_vars"];
  names.forEach((name, i) => {
    assert.equal(M.layerOf(name).key, name);
    assert.equal(M.layerOf(name).rank, i, `${name} has the rank of its row`);
  });
  // The old forms are not names of 10.13: the layer has the rank of the strongest layer and its own text.
  for (const old of ["group_vars/all", "group_vars/web", "role defaults", "host_vars/web-01"]) assert.equal(M.layerOf(old).rank, names.length, old);
});

test("12.13 the origin chip: overrides, secret, the layer", () => {
  assert.equal(M.chipText({ layer: "host_vars", overrides: true }, false), "overrides");
  assert.equal(M.chipText({ layer: "host_vars" }, true), "secret");
  assert.equal(M.chipText({ layer: "role_defaults" }, false), "role defaults");
  assert.equal(M.chipText({ layer: "group_vars_all", file: "inventories/p/group_vars/all.yml" }, false), "group_vars/all");
});

test("12.13 the chip of group_vars and host_vars shows the group or the host, from the file of the cell", () => {
  const chip = (layer, file) => M.chipText({ layer, file }, false);
  assert.equal(chip("group_vars", "inventories/production/group_vars/proxies.yml"), "group_vars/proxies");
  assert.equal(chip("group_vars", "inventories/production/group_vars/proxies.yaml"), "group_vars/proxies");
  assert.equal(chip("group_vars", "inventories/production/group_vars/proxies/main.yml"), "group_vars/proxies");
  assert.equal(chip("host_vars", "inventories/production/host_vars/web-01.yml"), "host_vars/web-01");
  assert.equal(chip("host_vars", "inventories/production/host_vars/web-01/vars.yml"), "host_vars/web-01");
  assert.equal(chip("host_vars", "env/inv/lab/host_vars/db-01.yml"), "host_vars/db-01", "the inventories folder can be any folder");
  assert.equal(chip("group_vars", "inventories/production/group_vars/a.b.yml"), "group_vars/a.b");
  // No file, or a file with no such folder: the label of the layer.
  assert.equal(chip("group_vars", null), "group_vars/<group>");
  assert.equal(chip("host_vars", "elsewhere/x.yml"), "host_vars");
  // The other layers show their label, whatever the file is.
  assert.equal(chip("role_defaults", "roles/app/defaults/main.yml"), "role defaults");
  assert.equal(chip("play_vars", "playbooks/site.yml"), "play vars");
  assert.equal(M.layerText("group_vars_all", "inventories/p/group_vars/all.yml"), "group_vars/all");
});

test("12.13 a cell with play_wins has the mark play and its title", () => {
  assert.deepEqual(M.playMark({ value: 1, layer: "host_vars", overrides: false, play_wins: true }), { text: "play", title: "A play sets this variable. A task sees the value of the play." });
  assert.equal(M.playMark({ value: 1, layer: "host_vars", overrides: false, play_wins: false }), null);
  assert.equal(M.playMark({ value: 1, layer: "host_vars" }), null, "a cell with no member play_wins has no mark");
  assert.equal(M.playMark(undefined), null);
});

test("12.13 a cell differs from the other cells of its row, from the shown values", () => {
  assert.deepEqual(M.differing(["a", "a", "b"]), [false, false, true]);
  assert.deepEqual(M.differing(["a", "a", "a"]), [false, false, false]);
  assert.deepEqual(M.differing(["a", "b"]), [true, true]);
  assert.deepEqual(M.differing(["a", null, "b", "b"]), [true, false, false, false]);
  assert.deepEqual(M.differing(["x"]), [false]);
});

test("12.13 the summary line", () => {
  assert.equal(M.summaryText(3, 5, 4), "3 hosts \u00b7 5 variables \u00b7 4 differ");
  assert.equal(M.summaryText(1, 1, 0), "1 host \u00b7 1 variable \u00b7 0 differ");
});

test("12.13 a typed cell is parsed by its type and never changed to fit", () => {
  assert.deepEqual(M.parseCell("integer", " 12 "), { value: 12 });
  assert.ok(M.parseCell("integer", "1.5").error);
  assert.deepEqual(M.parseCell("boolean", "true"), { value: true });
  assert.ok(M.parseCell("boolean", "yes").error);
  assert.deepEqual(M.parseCell("list", "a, b,,c"), { value: ["a", "b", "c"] });
  assert.deepEqual(M.parseCell("text", " x "), { value: " x " });
  assert.equal(M.readOnlyType("float"), true);
  assert.equal(M.readOnlyType("text"), false);
  assert.equal(M.showCell("list", ["a", "b"]), "a, b");
  assert.equal(M.showCell("text", null), "");
});

test("10.14 the write target of a cell: its own host_vars file, else host_vars/<host>.yml", () => {
  const own = M.writeTarget("inventories", "production", "web-01", "port", { file: "inventories/production/host_vars/web-01.yml", value: 1, layer: "host_vars" });
  assert.deepEqual(own, { path: "inventories/production/host_vars/web-01.yml", form: { yaml: ["port"] }, expected: 1 });
  const group = M.writeTarget("inventories", "production", "web-01", "port", { file: "inventories/production/group_vars/web.yml", value: 1, layer: "group_vars" });
  assert.deepEqual(group, { path: "inventories/production/host_vars/web-01.yml", form: { yaml: ["port"] }, expected: undefined });
  assert.equal(M.writeTarget("inventories", "production", "web-01", "port", undefined).path, "inventories/production/host_vars/web-01.yml");
  assert.equal(M.writeTarget("env/inv", "lab", "db-01", "port", undefined).path, "env/inv/lab/host_vars/db-01.yml", "the folder comes from volume.inventories_dir (5.9)");
});

test("12.13 the host tabs: 8 at most and the open host stays", () => {
  const hosts = Array.from({ length: 12 }, (_, i) => `h${i}`);
  assert.equal(M.tabSplit(hosts, null).shown.length, 8);
  assert.equal(M.tabSplit(hosts, null).rest.length, 4);
  const s = M.tabSplit(hosts, "h11");
  assert.ok(s.shown.includes("h11"));
  assert.equal(s.shown.length, 8);
  assert.equal(s.rest.length, 4);
});

test("12.13 the link of a section: a host section opens the file of the first host", () => {
  assert.equal(M.sectionLink({ kind: "host", path: "inventories/production/host_vars/" }, "web-01"), "inventories/production/host_vars/web-01.yml");
  assert.equal(M.sectionLink({ kind: "group", path: "inventories/production/group_vars/web.yml" }, "web-01"), "inventories/production/group_vars/web.yml");
  const grp = { kind: "group", path: "inventories/production/group_vars/", rows: [{ cells: { a: { file: "inventories/production/group_vars/web.yml" } } }] };
  assert.equal(M.sectionLink(grp, "web-01"), "inventories/production/group_vars/web.yml", "a folder gives the file of the first cell");
  assert.equal(M.sectionLink({ kind: "group", path: "inventories/production/group_vars/", rows: [] }, "web-01"), null);
  assert.equal(M.stateWord("ok"), "passed");
  assert.equal(M.stateWord(null), "no run");
  assert.equal(M.dotOf("failed"), "dot--bad");
  assert.equal(M.dotOf(null), "dot--idle");
});
