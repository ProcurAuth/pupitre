// Tests of web/js/details/model.js (12.14, 10.8): the views of a file, the tree, the plan groups, the results of a run.
import test from "node:test";
import assert from "node:assert/strict";
import * as M from "../../../../web/js/details/model.js";

const PB = "playbooks/site.yml";

test("12.14 the view of a file: Plan or Code for a playbook, Variables or Code for a vars file, Code for the rest", () => {
  assert.equal(M.viewOf(PB, PB, null), "plan");
  assert.equal(M.viewOf(PB, PB, "code"), "code");
  assert.equal(M.viewOf("inventories/p/group_vars/all.yml", PB, null), "vars");
  assert.equal(M.viewOf("inventories/p/group_vars/all.yml", PB, "code"), "code");
  assert.equal(M.viewOf("roles/app/defaults/main.yml", PB, "vars"), "vars");
  assert.equal(M.viewOf("roles/app/tasks/main.yml", PB, "vars"), "code");
  assert.equal(M.viewOf("inventories/p/group_vars/all.yml", PB, null, 3), "code", "a link with a line opens the code");
  assert.equal(M.viewOf(PB, PB, null, 12), "code");
  assert.equal(M.viewOf("inventories/p/group_vars/all.yml", PB, "vars", 3), "vars", "the address can name the view");
});

test("12.14 the host that a vars file is seen from", () => {
  const targeted = [{ host: "web-01", groups: ["web"] }, { host: "db-01", groups: ["db"] }];
  assert.equal(M.contextHost("inventories/p/host_vars/db-01.yml", targeted, ["web-01"]), "db-01");
  assert.equal(M.contextHost("inventories/p/group_vars/db.yml", targeted, ["web-01"]), "db-01");
  assert.equal(M.contextHost("inventories/p/group_vars/all.yml", targeted, ["web-01"]), "web-01");
  assert.equal(M.contextHost("inventories/p/group_vars/all.yml", targeted, []), "web-01");
});

test("12.14 the tree: folders first, an extra file at the root, the count of refused files", () => {
  const files = [{ path: "a/b.yml", dynamic: false, refused: true }, { path: "a/c.yml", dynamic: false, refused: false }, { path: "z.yml", dynamic: true, refused: false }];
  const root = M.buildTree(files, "other/file.yml");
  assert.deepEqual(M.sortedChildren(root).map((n) => n.name), ["a", "z.yml", "other/file.yml"].sort((x, y) => (x === "z.yml" || x === "other/file.yml" ? 1 : 0) - (y === "z.yml" || y === "other/file.yml" ? 1 : 0) || (x < y ? -1 : 1)));
  assert.equal(M.refusedCount(root.children.get("a")), 1);
  assert.equal(M.sortedChildren(root).find((n) => n.name === "other/file.yml").file.extra, true);
  assert.equal(M.buildTree(files, "z.yml").children.size, 2, "a used file is not added again");
});

test("12.14 the plan groups the steps of one role in the order of the play", () => {
  const steps = [{ name: "1" }, { name: "2", role: "app" }, { name: "3", role: "app" }, { name: "4", role: "db" }, { name: "5", role: "app" }];
  assert.deepEqual(M.groupSteps(steps).map((g) => g.kind + (g.role || "") + (g.steps ? g.steps.length : "")), ["step", "roleapp2", "roledb1", "roleapp1"]);
});

test("12.14 the tags of a step row: loop, when, check and dynamic", () => {
  assert.deepEqual(M.flagTags({ flags: ["notify", "loop", "when", "check_mode_off", "dynamic"] }), ["loop", "when", "check", "dynamic"]);
  assert.deepEqual(M.flagTags({ flags: ["handler"] }), []);
  const plan = { plays: [{ steps: [1, 2, 3] }, { steps: [1] }] };
  assert.equal(M.countText(plan), "4 steps \u00b7 2 plays");
  assert.equal(M.countText({ plays: [{ steps: [1] }] }), "1 step \u00b7 1 play");
});

test("12.14 the state of each step on each host comes from the events of the run", () => {
  const ev = [
    { kind: "task_start", step: "k1", t: "2026-12-06T09:00:00.000Z" },
    { kind: "host_result", step: "k1", host: "a", status: "changed", t: "2026-12-06T09:00:02.000Z" },
    { kind: "host_result", step: "k1", host: "b", status: "failed", t: "2026-12-06T09:00:03.000Z" },
    { kind: "task_start", step: "k2", t: "2026-12-06T09:00:04.000Z" },
    { kind: "host_result", step: "k2", host: "a", status: "ok", t: "2026-12-06T09:00:05.000Z" },
  ];
  const hosts = [{ host: "a", state: "changed" }, { host: "b", state: "failed" }];
  const done = M.resultsOf(ev, hosts, false, ["k1", "k2", "k3"]);
  assert.equal(done.get("k1").get("a").s, "changed");
  assert.equal(done.get("k1").get("a").d, 2);
  assert.equal(done.get("k2").get("b").s, "not_run", "a failed host does not reach the step");
  assert.equal(done.get("k3").get("a").s, "pending");
  const live = M.resultsOf(ev, hosts, true, ["k1", "k2"]);
  assert.equal(live.get("k2").get("b").s, "running", "the last step that started runs on a host with no result");
  assert.equal(M.worstOf(done.get("k1")).state, "failed");
  const t = M.tally(done);
  assert.equal(t.failed, 1);
  assert.equal(t.changed, 1);
});

test("12.14 a step duration", () => {
  assert.equal(M.stepDuration(0), "");
  assert.equal(M.stepDuration(0.4), "0.4s");
  assert.equal(M.stepDuration(12), "12s");
  assert.equal(M.stepDuration(184), "3m 04s");
});

test("12.14 the run selector label", () => {
  assert.equal(M.runLabel({ mode: "apply", status: "passed" }, true, "48m ago"), "Last Apply \u00b7 48m ago");
  assert.equal(M.runLabel({ mode: "check", status: "running" }, false, "now"), "Live Check \u00b7 now");
  assert.equal(M.runLabel({ mode: "check", status: "passed" }, false, "1d ago"), "Check \u00b7 1d ago");
});

test("12.14 the log of a step and the code of a step come from the output and the file", () => {
  const out = "PLAY [x] ***\n\nTASK [a] ***\nok: [h1]\nTASK [b] ***\nchanged: [h1]\nTASK [a] ***\nfatal: [h2]\n\nPLAY RECAP ***";
  assert.equal(M.logOfStep(out, "a", 0), "TASK [a] ***\nok: [h1]");
  assert.equal(M.logOfStep(out, "a", 1), "TASK [a] ***\nfatal: [h2]");
  assert.equal(M.logOfStep(out, "zz", 0), "");
  const text = "- name: one\n  x: 1\n\n- name: two\n  y: 2\n";
  assert.deepEqual(M.codeOfStep(text, 1), { first: 1, text: "- name: one\n  x: 1" });
  assert.equal(M.codeOfStep(text, 4).first, 4);
});

test("10.8 the value of a variable that a step uses: the strongest set that the step sees", () => {
  const plan = { sets: [{ id: 1, source: "role_default", variables: [{ name: "p", value: { kind: "integer", text: "1" } }] }, { id: 2, source: "play_vars", variables: [{ name: "p", value: { kind: "integer", text: "2" } }, { name: "s", value: { kind: "encrypted" } }] }] };
  assert.deepEqual(M.valueFromSets(plan, { sets: [1, 2] }, "p"), { text: "2", source: "play_vars" });
  assert.deepEqual(M.valueFromSets(plan, { sets: [1] }, "p"), { text: "1", source: "role_default" });
  assert.equal(M.valueFromSets(plan, { sets: [2] }, "s").text, "hidden");
  assert.equal(M.valueFromSets(plan, { sets: [1] }, "s"), null);
});

test("12.14 the layer of a row in the Variables view shows group_vars/<group> and host_vars/<host> from the file, as the Hosts tab does", () => {
  assert.equal(M.layerWord("group_vars_all", "inventories/p/group_vars/all.yml"), "group_vars/all");
  assert.equal(M.layerWord("group_vars", "inventories/p/group_vars/db.yml"), "group_vars/db");
  assert.equal(M.layerWord("host_vars", "inventories/p/host_vars/web-01.yml"), "host_vars/web-01");
  assert.equal(M.layerWord("role_defaults", "roles/app/defaults/main.yml"), "role defaults");
  assert.equal(M.layerWord(null, null), "");
});

test("12.14 the line of a failed plan: plan_failed gives the reason, a limit of the plan gives limit, a run with no plan gives its line", () => {
  const e = (code, extra) => ({ code, extra });
  assert.equal(M.planFailureText(e("plan_failed", { reason: "timeout" }), false), "The plan failed: timeout.");
  assert.equal(M.planFailureText(e("plan_failed", { reason: "unsupported_ansible" }), true), "The plan failed: unsupported_ansible.");
  assert.equal(M.planFailureText(e("limit_exceeded", { limit: "runner.plan.max_steps" }), false), "The plan failed: limit.");
  assert.equal(M.planFailureText(e("limit_exceeded", { limit: "runner.plan.max_bytes" }), true), "The plan failed: limit.");
  assert.equal(M.planFailureText(e("not_found", {}), true), "This run has no plan.");
});

test("12.14 other failures of the plan route are not a failed plan", () => {
  const e = (code, extra) => ({ code, extra });
  assert.equal(M.planFailureText(e("not_found", {}), false), null, "no run: the pair is not found");
  assert.equal(M.planFailureText(e("limit_exceeded", { limit: "plays in a pair answer" }), false), null);
  assert.equal(M.planFailureText(e("limit_exceeded", { limit: "runner.max_hosts" }), false), null);
  assert.equal(M.planFailureText(e("plan_failed", {}), false), null, "a plan_failed with no reason is a defect of the server");
  assert.equal(M.planFailureText(e("runner_unavailable", {}), true), null);
  assert.equal(M.planFailureText({ code: "plan_failed" }, false), null);
});


test("10.2 12.14 a handler is a step: the toolbar count adds the handlers of each play, as the head of the play does", () => {
  const plan = { plays: [{ steps: [1, 2, 3], handlers: [4] }, { steps: [5], handlers: [] }] };
  assert.equal(M.stepTotal(plan), 5);
  assert.equal(M.countText(plan), "5 steps · 2 plays");
  assert.equal(M.countText({ plays: [{ steps: [1], handlers: [2] }] }), "2 steps · 1 play");
  assert.equal(M.countText({ plays: [{ steps: [], handlers: [2] }] }), "1 step · 1 play");
});
