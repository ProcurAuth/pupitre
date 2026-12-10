// Tests of web/js/history/model.js (12.12): the ages, the filters, the timeline layout, the compare rows, the key exchange line.
import test from "node:test";
import assert from "node:assert/strict";
import * as M from "../../../../web/js/history/model.js";

const NOW = Date.parse("2026-12-06T10:00:00.000Z");
const run = (over) => ({ id: "0193a1f2-7c4e-7d10-8a3b-5c2e9f0d1000", mode: "apply", status: "passed", created_at: "2026-12-06T09:12:00.000Z", started_at: "2026-12-06T09:12:01.000Z", finished_at: "2026-12-06T09:15:05.000Z", hosts: [{ host: "web-01", state: "ok" }], ...over });

test("12.12 the age comes from the server time: now, Nm ago, Nh ago, Nd ago", () => {
  assert.equal(M.ageText(NOW - 20_000, NOW), "now");
  assert.equal(M.ageText(NOW - 48 * 60_000, NOW), "48m ago");
  assert.equal(M.ageText(NOW - 5 * 3600_000, NOW), "5h ago");
  assert.equal(M.ageText(NOW - 2 * 86400_000, NOW), "2d ago");
  assert.equal(M.ageText(NOW + 5000, NOW), "now");
});

test("12.12 the status words and the lost page", () => {
  assert.equal(M.runWord(run()), "Passed");
  assert.equal(M.runWord(run({ status: "running" })), "Running");
  assert.equal(M.runWord(run({ status: "starting" })), "Starting");
  assert.equal(M.runWord(run({ status: "canceled" })), "Stopped");
  assert.equal(M.runWord(run({ status: "canceled", reason: "signer_lost" })), "Stopped: page lost");
  assert.equal(M.runWord(run({ status: "lost" })), "Lost");
  assert.equal(M.runWord(run({ status: "failed", hosts: [{ host: "a", state: "failed" }, { host: "b", state: "ok" }] })), "Failed on a");
  assert.equal(M.statusKey(run({ status: "starting" })), "running");
});

test("12.12 the filters: types, status (Failed also lost, Running also starting) and date", () => {
  const runs = [run({ id: "1", mode: "check" }), run({ id: "2", status: "failed" }), run({ id: "3", status: "lost" }), run({ id: "4", status: "starting", created_at: "2026-11-01T00:00:00.000Z" }), run({ id: "5", status: "canceled", created_at: "2026-12-01T00:00:00.000Z" })];
  const f = M.emptyFilter();
  assert.equal(M.filterRuns(runs, f, NOW).length, 5);
  f.types.check = true;
  assert.deepEqual(M.filterRuns(runs, f, NOW).map((r) => r.id), ["1"]);
  f.types.check = false;
  f.status = "failed";
  assert.deepEqual(M.filterRuns(runs, f, NOW).map((r) => r.id), ["2", "3"]);
  f.status = "running";
  assert.deepEqual(M.filterRuns(runs, f, NOW).map((r) => r.id), ["4"]);
  f.status = "canceled";
  assert.deepEqual(M.filterRuns(runs, f, NOW).map((r) => r.id), ["5"]);
  f.status = "";
  f.date = "7";
  assert.deepEqual(M.filterRuns(runs, f, NOW).map((r) => r.id), ["1", "2", "3", "4", "5"], "a live run is always in the date range");
  f.date = "1";
  assert.deepEqual(M.filterRuns(runs, f, NOW).map((r) => r.id), ["1", "2", "3", "4"]);
});

test("12.12 the list has 20 rows in a page and the range uses an en dash", () => {
  assert.equal(M.PAGE, 20);
  assert.equal(M.pageCount(0), 1);
  assert.equal(M.pageCount(32), 2);
  assert.equal(M.rangeText(0, 32), "1\u201320 of 32");
  assert.equal(M.rangeText(1, 32), "21\u201332 of 32");
  assert.equal(M.pageOf(25), 1);
});

test("12.12 a run that no selected host touched leaves the list", () => {
  assert.equal(M.sharesHost(run(), ["web-01"]), true);
  assert.equal(M.sharesHost(run(), ["db-01"]), false);
});

test("12.12 the timeline: days, columns and groups of more than 3 runs", () => {
  const runs = [1, 2, 3, 4].map((i) => run({ id: String(i), created_at: `2026-12-06T09:0${i}:00.000Z` })).concat([run({ id: "old", mode: "check", created_at: "2026-11-30T09:00:00.000Z" })]);
  const layout = M.timelineLayout(runs, NOW);
  assert.equal(layout.days, 7);
  const today = layout.groups.get("1:6");
  assert.equal(today.length, 4);
  assert.deepEqual(M.marksOf(today).map((g) => g.length), [4]);
  assert.deepEqual(M.marksOf(today.slice(0, 3)).map((g) => g.length), [1, 1, 1]);
  assert.equal(layout.groups.get("0:0").length, 1);
  assert.equal(M.dayLabel(6, NOW), "11-30");
  assert.equal(M.dayOf(runs[4], NOW), 6);
});

test("12.12 the timeline: a mark of many hosts shows 5 squares and a chip", () => {
  assert.ok(M.markWidth(3, false) < M.markWidth(9, true));
  const many = Array.from({ length: 9 }, (_, i) => ({ host: `h-${i}`, state: "ok" }));
  assert.ok(M.timelineLayout([run({ hosts: many })], NOW).colWidth > M.TL.colWidth - 1);
});

test("12.12 the strongest status of a mark", () => {
  assert.equal(M.strongest([run(), run({ status: "failed" }), run({ status: "canceled" })]), "failed");
  assert.equal(M.strongest([run(), run({ status: "running" })]), "running");
  assert.equal(M.strongest([run({ status: "lost" }), run({ status: "failed" })]), "lost");
});

test("12.12 the compare card: 12 hosts at most and the count of hosts that differ", () => {
  const a = run({ hosts: Array.from({ length: 14 }, (_, i) => ({ host: `h${i}`, state: "ok" })) });
  const b = run({ hosts: [{ host: "h0", state: "failed" }, { host: "h1", state: "ok" }, { host: "x", state: "ok" }] });
  const c = M.compareRows(a, b);
  assert.equal(c.rows.length, 12);
  assert.equal(c.total, 15);
  assert.equal(c.rows[0].differs, true);
  assert.equal(c.rows[1].differs, false);
  assert.equal(c.rows[2].b, "");
  assert.equal(c.differ, 14);
});

test("12.12 the key exchange line: one part for each method, a classical method is marked", () => {
  assert.deepEqual(M.kexParts(undefined), []);
  assert.deepEqual(M.kexParts({}), []);
  const parts = M.kexParts({ a: "mlkem768x25519-sha256", b: "curve25519-sha256", c: "mlkem768x25519-sha256", d: "mlkem768x25519-sha256", e: "mlkem768x25519-sha256", f: "mlkem768x25519-sha256" });
  assert.equal(parts.length, 2);
  assert.deepEqual(parts[0], { method: "mlkem768x25519-sha256", classical: false, hosts: ["a", "c", "d"], more: 2 });
  assert.deepEqual(parts[1], { method: "curve25519-sha256", classical: true, hosts: ["b"], more: 0 });
});

test("12.12 the left column: the playbook variables first, then the variables that it no longer has", () => {
  const rows = [{ name: "a", type: "text", file: "p.yml", line: 3 }, { name: "b", type: "integer", file: "p.yml", line: 4 }];
  const out = M.recordedRows(rows, [{ name: "z", value: true }, { name: "a", value: "x" }]);
  assert.deepEqual(out.map((r) => [r.name, r.has, r.gone, r.value]), [["a", true, false, "x"], ["b", false, false, null], ["z", true, true, true]]);
  assert.equal(out[2].type, "boolean");
});

test("12.12 Copy params copies only the variables that the playbook has and the Run tab can edit", () => {
  const rows = [{ name: "a", read_only: false, hidden: false }, { name: "s", read_only: false, hidden: true }, { name: "r", read_only: true, hidden: false }];
  const plan = M.copyPlan(rows, [{ name: "a", value: 1 }, { name: "s", value: "x" }, { name: "r", value: 2 }, { name: "gone", value: 3 }]);
  assert.deepEqual(plan.copy, [{ name: "a", value: 1 }]);
  assert.equal(plan.skipped, 3);
  assert.equal(M.copyToast(1, 0), "1 value copied to the inputs");
  assert.equal(M.copyToast(3, 2), "3 values copied to the inputs, 2 skipped");
});

test("12.12 the options of a record are grouped by section in the order of the record", () => {
  const g = M.optionGroups([{ section: "defaults", key: "forks" }, { section: "ssh", key: "x" }, { section: "defaults", key: "y" }]);
  assert.deepEqual(g.map((x) => [x.name, x.rows.length]), [["defaults", 2], ["ssh", 1]]);
});
