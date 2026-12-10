// Tests of web/js/newmenu/model.js: the checks of the New dialogs, the paths and the texts of the files (12.15).
import test from "node:test";
import assert from "node:assert/strict";
import * as N from "../../../../web/js/newmenu/model.js";

test("12.15 a host name: letters, digits, dot, dash and underscore; not empty; not all or ungrouped", () => {
  assert.equal(N.checkHostName("job-eu-01"), "");
  assert.equal(N.checkHostName("db1.example"), "");
  for (const bad of ["", "-x", "a b", "a/b", "all", "ungrouped", "é", "x".repeat(101)]) assert.notEqual(N.checkHostName(bad), "", bad);
});

test("12.15 a group name", () => {
  assert.equal(N.checkGroupName("jobs"), "");
  assert.equal(N.checkGroupName("_g1"), "");
  for (const bad of ["", "a b", "a.b", "-x"]) assert.notEqual(N.checkGroupName(bad), "", bad);
});

test("12.15 an inventory name is a lower or upper case segment with no slash", () => {
  assert.equal(N.checkInventoryName("lab-2"), "");
  for (const bad of ["", "a/b", "Bad Name", ".x", "x".repeat(65)]) assert.notEqual(N.checkInventoryName(bad), "", bad);
});

test("12.15 a path below a folder: no empty segment, no dot segment, no leading dot", () => {
  assert.equal(N.checkSegments("extra/clean"), "");
  assert.equal(N.checkSegments("a.yml"), "");
  for (const bad of ["", "../x", "a//b", "/a", "a/", ".hidden", "a/./b", "a\\b", "a b"]) assert.notEqual(N.checkSegments(bad), "", bad);
});

test("12.15 the page adds .yml to a playbook name that lacks it, and builds the path under the playbooks folder", () => {
  assert.equal(N.playbookPath("playbooks", "clean"), "playbooks/clean.yml");
  assert.equal(N.playbookPath("playbooks", "clean.yml"), "playbooks/clean.yml");
  assert.equal(N.playbookPath("playbooks", "clean.yaml"), "playbooks/clean.yaml");
  assert.equal(N.playbookPath("playbooks", "ops/clean"), "playbooks/ops/clean.yml");
});

test("12.15 the inventories folder is volume.inventories_dir of the tree (5.9)", () => {
  assert.equal(N.inventoriesDir({ volume: { inventories_dir: "inventories", playbooks_dir: "playbooks" }, inventories: [] }), "inventories");
  assert.equal(N.inventoriesDir({ volume: { inventories_dir: "env/inv", playbooks_dir: "playbooks" }, inventories: [{ name: "p", hosts_file: "inventories/p/hosts.yml" }] }), "env/inv");
});

test("12.15 the paths of a new host and of a new inventory", () => {
  assert.equal(N.hostVarsPath("inventories/production/hosts.yml", "web-03"), "inventories/production/host_vars/web-03.yml");
  assert.equal(N.inventoryPath("inventories", "lab"), "inventories/lab/hosts.yml");
});

test("2.14 the texts of the files that the page makes end each line with a line feed", () => {
  assert.equal(N.hostVarsText(), "---\n");
  assert.equal(N.hostsFileText(), "---\nall:\n  hosts: {}\n");
  assert.equal(N.playbookText("playbooks/ops/clean-cache.yml"), "---\n- name: clean-cache\n  hosts: all\n  tasks: []\n");
});

test("12.15 the upload accepts .yml, .yaml, .cfg, .toml, .j2 and .txt, in any case, and refuses a larger file", () => {
  assert.deepEqual([...N.UPLOAD_EXTENSIONS], [".yml", ".yaml", ".cfg", ".toml", ".j2", ".txt"]);
  for (const ok of ["a.yml", "a.YAML", "b.cfg", "c.toml", "d.j2", "e.txt"]) assert.equal(N.checkUploadFile(ok, 10, 100), "", ok);
  assert.match(N.checkUploadFile("run.sh", 10, 100), /extension/);
  assert.match(N.checkUploadFile("a.yml", 101, 100), /larger/);
  assert.equal(N.checkUploadFile("a.yml", 100, 100), "");
});

test("12.15 the target folder of an upload: empty is the root, else a path of segments", () => {
  assert.equal(N.checkFolder(""), "");
  assert.equal(N.checkFolder("templates"), "");
  assert.notEqual(N.checkFolder("../x"), "");
  assert.equal(N.uploadPath("templates", "a.j2"), "templates/a.j2");
  assert.equal(N.uploadPath("", "a.j2"), "a.j2");
});

test("12.23 the toast: written to <file> for one file, N files added for several", () => {
  assert.equal(N.createdToast(["a/b.yml"]), "written to a/b.yml");
  assert.equal(N.createdToast(["a", "b", "c"]), "3 files added");
});

test("12.15 the groups that the Host dialog suggests are the groups of the targeted hosts, with no repeat", () => {
  assert.deepEqual(N.knownGroups([{ groups: ["a", "b"] }, { groups: ["b", "c"] }, { groups: [] }]), ["a", "b", "c"]);
  assert.deepEqual(N.knownGroups(undefined), []);
});
