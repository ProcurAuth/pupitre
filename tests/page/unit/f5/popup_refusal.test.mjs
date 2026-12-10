// The refusal lines of the run popup (12.9). The answer `host_busy` has `hosts` as a list of `{host, run}` (5.4).
import assert from "node:assert/strict";
import test from "node:test";
import { installDom } from "../f0/fakedom.mjs";

installDom();
const { ApiError } = await import("../../../../web/js/api.js");
const { linesOf } = await import("../../../../web/js/run/popup.js");
const { initState } = await import("../../../../web/js/state.js");

initState({ runnerEnabled: true });

const answer = (code, extra) => new ApiError({ status: 409, code, message: `Message of ${code}.`, extra });

test("p12_9_host_busy_prints_the_name_of_each_host", () => {
  const lines = linesOf(answer("host_busy", { hosts: [{ host: "web-01", run: "0193a1f2-7c4e-7d10-8a3b-5c2e9f0d1a42" }, { host: "db-01", run: "0193a1f2-7c4e-7d10-8a3b-5c2e9f0d1a43" }] }));
  assert.deepEqual(lines.map((n) => n.textContent), ["A run is already running on web-01.", "A run is already running on db-01."]);
  for (const line of lines) assert.doesNotMatch(line.textContent, /\[object Object\]/);
});

test("p12_9_host_busy_with_no_host_gives_no_line", () => {
  assert.deepEqual(linesOf(answer("host_busy", {})), []);
});

test("p12_9_runner_busy_prints_the_limit_and_nothing_else", () => {
  const lines = linesOf(answer("runner_busy", { limit: 4 }));
  assert.deepEqual(lines.map((n) => n.textContent), ["4 runs are running."]);
});

test("p12_9_runner_busy_with_no_limit_gives_no_line_and_no_made_up_text", () => {
  // The spec gives one text: `<limit> runs are running.` An answer with no limit shows the message of the server in a toast.
  assert.equal(linesOf(answer("runner_busy", {})), null);
});

test("p12_9_file_refused_gives_its_line_and_the_link_rules", () => {
  const lines = linesOf(answer("file_refused", { files: [] }));
  assert.equal(lines.length, 1);
  assert.equal(lines[0].textContent, "A file that this run reads is refused. Rules");
});
