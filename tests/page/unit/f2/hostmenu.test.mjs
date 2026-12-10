// Tests of web/js/hostmenu/model.js: the chip, the groups of the host menu and the buttons of the tab row (12.4, 12.5).
import test from "node:test";
import assert from "node:assert/strict";
import * as M from "../../../../web/js/hostmenu/model.js";

const host = (name, ...groups) => ({ host: name, groups });
const T6 = [host("a1", "g1"), host("a2", "g1"), host("b1", "g2"), host("b2", "g2"), host("c1", "g3"), host("c2", "g3")];

test("12.4 the default selection is the first three targeted hosts in inventory order", () => {
  assert.deepEqual(M.defaultSelection(T6), ["a1", "a2", "b1"]);
  assert.deepEqual(M.defaultSelection([host("x", "g")]), ["x"]);
  assert.deepEqual(M.defaultSelection([]), []);
});

test("12.4 the selection reads hosts, sel=none and the default, and drops a name that the pair does not target", () => {
  assert.deepEqual(M.selectedHosts({ hosts: ["b1", "a2", "zz"], sel: null }, T6), ["a2", "b1"]);
  assert.deepEqual(M.selectedHosts({ hosts: null, sel: "none" }, T6), []);
  assert.deepEqual(M.selectedHosts({ hosts: null, sel: null }, T6), ["a1", "a2", "b1"]);
  assert.deepEqual(M.selectedHosts({ hosts: [], sel: null }, T6), []);
});

test("12.4 a host in two groups shows once, under the first group in inventory order", () => {
  const groups = M.groupsOf([host("x", "g1", "g2"), host("y", "g2"), host("z", "g1")]);
  assert.deepEqual(groups, [{ name: "g1", hosts: ["x", "z"] }, { name: "g2", hosts: ["y"] }]);
  assert.equal(groups.flatMap((g) => g.hosts).filter((n) => n === "x").length, 1);
});

test("12.4 a host with no group is listed under the group `ungrouped`", () => {
  assert.deepEqual(M.groupsOf([host("x")]), [{ name: "ungrouped", hosts: ["x"] }]);
});

test("12.4 the tri-state box of a group is clear, partial or full, with the count n / m", () => {
  const g = { name: "g", hosts: ["a", "b", "c"] };
  assert.deepEqual(M.groupState(g, []), { n: 0, m: 3, checked: false, indeterminate: false });
  assert.deepEqual(M.groupState(g, ["a"]), { n: 1, m: 3, checked: false, indeterminate: true });
  assert.deepEqual(M.groupState(g, ["a", "b", "c", "z"]), { n: 3, m: 3, checked: true, indeterminate: false });
});

test("12.4 a tick or a clear keeps the order of the inventory", () => {
  assert.deepEqual(M.toggled(["b1"], T6, ["a1", "c1"], true), ["a1", "b1", "c1"]);
  assert.deepEqual(M.toggled(["a1", "b1"], T6, ["a1"], false), ["b1"]);
  assert.deepEqual(M.toggled(["a1"], T6, ["a1"], false), []);
});

test("12.4 a group is open at first when it holds a selected host", () => {
  const groups = M.groupsOf(T6);
  assert.deepEqual(M.initialOpen(groups, ["a1", "b1"]), { g1: true, g2: true });
  assert.deepEqual(M.initialOpen(groups, []), {});
});

test("12.4 the chip text and label: n / N hosts, N is the targeted count", () => {
  const c = M.chipModel({ targeted: T6, selected: ["a1", "a2"], unreadable: false, live: false });
  assert.equal(c.text, "2 / 6");
  assert.equal(c.label, "2 of 6 hosts");
  assert.equal(c.disabled, false);
  assert.equal(c.warnNone, false);
  assert.equal(c.title, M.CHIP_TITLE);
});

test("12.4 the special states of the chip: no targeted host, no selected host, unreadable pattern, live run", () => {
  const none = M.chipModel({ targeted: [], selected: [], unreadable: false, live: false });
  assert.equal(none.label, "0 hosts");
  assert.equal(none.disabled, true);
  const empty = M.chipModel({ targeted: T6, selected: [], unreadable: false, live: false });
  assert.equal(empty.warnNone, true);
  assert.equal(empty.disabled, false);
  assert.equal(M.chipModel({ targeted: T6, selected: ["a1"], unreadable: true, live: false }).warnPattern, true);
  const live = M.chipModel({ targeted: T6, selected: ["a1"], unreadable: false, live: true });
  assert.equal(live.disabled, true);
  assert.equal(live.title, "The hosts cannot change while a run is live");
});

test("12.4 the reason that Check and Apply are off, with the titles of the spec", () => {
  assert.equal(M.offReason({ total: 0, count: 0 }), "No host matches the hosts of this playbook");
  assert.equal(M.offReason({ total: 5, count: 0 }), "Select at least one host");
  assert.equal(M.offReason({ total: 5, count: 1 }), "");
  // 12.6: a refused used file turns the buttons off, after the two reasons of the chip.
  assert.equal(M.offReason({ total: 5, count: 1, refused: 2 }), "A file that this pair uses is refused");
  assert.equal(M.offReason({ total: 5, count: 0, refused: 2 }), "Select at least one host");
  assert.equal(M.offReason({ total: 0, count: 0, refused: 2 }), "No host matches the hosts of this playbook");
});

test("12.5 Apply is off: the session decides Apply, and a Check that holds hosts", () => {
  assert.equal(M.NOT_PERMITTED_TITLE, "The server does not permit this run.");
  // `runner.allow_apply = true`: both runs are permitted.
  assert.equal(M.runPermitted("apply", true, true), true);
  assert.equal(M.runPermitted("check", true, true), true);
  // `runner.allow_apply = false`: Apply is off. Check is off only for a pair whose view gives `holds_hosts = true`.
  assert.equal(M.runPermitted("apply", false, false), false);
  assert.equal(M.runPermitted("apply", false, true), false);
  assert.equal(M.runPermitted("check", false, true), false);
  assert.equal(M.runPermitted("check", false, false), true);
});

test("12.5 the tabs: four with the runner on, Details and Hosts only with the runner off", () => {
  assert.deepEqual(M.tabsFor(true).map((t) => t.id), ["run", "details", "history", "hosts"]);
  assert.deepEqual(M.tabsFor(false).map((t) => t.id), ["details", "hosts"]);
  assert.deepEqual(M.tabsFor(true).map((t) => t.label), ["Run", "Details", "History", "Hosts"]);
});

test("12.12 the History badge counts the runs that share a host with the selection", () => {
  const runs = [{ hosts: [{ host: "a1" }] }, { hosts: [{ host: "b1" }, { host: "c1" }] }, { hosts: [{ host: "c2" }] }, {}];
  assert.equal(M.historyCount(runs, ["a1", "c1"]), 2);
  assert.equal(M.historyCount(runs, []), 0);
});

test("12.5 the first required Run variable with no value gets the focus; a typed value counts", () => {
  const rows = [
    { name: "a", required: true, value: "x" },
    { name: "b", required: true, value: null, default: null },
    { name: "c", required: true, value: null, default: null },
    { name: "d", required: false, value: null },
  ];
  assert.equal(M.firstMissing(rows, () => null), "b");
  assert.equal(M.firstMissing(rows, (n) => (n === "b" ? "typed" : null)), "c");
  assert.equal(M.firstMissing(rows, (n) => (n === "b" ? "  " : null)), "b");
  assert.equal(M.firstMissing([{ name: "z", required: true, value: null, default: "d" }], () => null), null);
  assert.equal(M.firstMissing([{ name: "z", required: true, value: null, hidden: true }], () => null), null);
});

test("12.5 a live pair is a pair in the state starting or running", () => {
  assert.equal(M.isLive("running"), true);
  assert.equal(M.isLive("starting"), true);
  assert.equal(M.isLive("passed"), false);
  assert.equal(M.isLive("idle"), false);
});
