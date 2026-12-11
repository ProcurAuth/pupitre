// Tests of web/js/session.js (5.8, 12.1): the session is read one time at load.
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { installDom } from "./fakedom.mjs";

const dom = installDom();
const A = await import("../../../../web/js/api.js");
const S = await import("../../../../web/js/session.js");

const example = JSON.parse(readFileSync(new URL("../../../api/examples/session.json", import.meta.url), "utf8"));
const answer = (body) => async () => ({ ok: true, status: 200, headers: { get: () => null }, json: async () => body });

test("p5_8_the_session_is_not_available_before_the_load", () => {
  S.resetSession();
  assert.throws(() => S.session(), /not loaded/);
});

test("p5_8_loadsession_reads_the_example_of_the_spec_and_freezes_it", async () => {
  S.resetSession();
  const calls = [];
  globalThis.fetch = async (url, init) => {
    calls.push(url);
    return answer(structuredClone(example))(url, init);
  };
  const s = await S.loadSession();
  assert.equal(S.session(), s);
  assert.equal(calls[0], "api/session");
  assert.equal(s.runner.enabled, true);
  assert.equal(Object.isFrozen(s), true);
  assert.equal(Object.isFrozen(s.runner), true);
  assert.equal(Object.isFrozen(s.keys.types), true);
  await S.loadSession();
  assert.equal(calls.length, 1, "the session is read one time");
});

test("p12_1_the_page_sends_no_write_before_the_session_answers_and_may_after", async () => {
  S.resetSession();
  globalThis.fetch = answer({});
  await assert.rejects(A.api.put("api/files", {}, A.ifNoneMatch()), { code: "no_session" });
  globalThis.fetch = answer(structuredClone(example));
  await S.loadSession();
  globalThis.fetch = answer({});
  await A.api.put("api/files", {}, A.ifNoneMatch());
});

test("p12_1_a_failed_session_leaves_the_page_without_a_session_and_without_writes", async () => {
  S.resetSession();
  globalThis.fetch = async () => ({ ok: false, status: 503, headers: { get: () => null }, json: async () => ({ error: "server_busy", message: "Busy.", retryable: true }) });
  await assert.rejects(S.loadSession(), { code: "server_busy" });
  assert.throws(() => S.session(), /not loaded/);
  await assert.rejects(A.api.post("api/runs", {}), { code: "no_session" });
});

test("p5_8_the_runner_off_session_has_only_runner_enabled_false_and_no_keys", async () => {
  S.resetSession();
  const body = structuredClone(example);
  body.runner = { enabled: false };
  delete body.keys;
  globalThis.fetch = answer(body);
  const s = await S.loadSession();
  assert.deepEqual({ ...s.runner }, { enabled: false });
  assert.equal(s.keys, undefined);
});

test("p5_8_a_wrong_member_stops_the_load", async () => {
  const cases = [
    (b) => delete b.version,
    (b) => (b.profile = "files"),
    (b) => (b.mode = "closed"),
    (b) => (b.now = "tomorrow"),
    (b) => (b.runner.enabled = "yes"),
    (b) => (b.runner.forks = "5"),
    (b) => delete b.runner.allow_apply,
    (b) => (b.runner.allow_apply = "true"),
    (b) => delete b.keys,
    (b) => delete b.limits,
    (b) => delete b.read_only,
    (b) => (b.read_only = "false"),
    (b) => (b.read_only = 0),
    (b) => (b.read_only = null),
  ];
  for (const mutate of cases) {
    S.resetSession();
    const body = structuredClone(example);
    mutate(body);
    globalThis.fetch = answer(body);
    await assert.rejects(S.loadSession(), /session:/);
    assert.throws(() => S.session(), /not loaded/);
  }
  S.resetSession();
  globalThis.fetch = answer([1]);
  await assert.rejects(S.loadSession(), /not an object/);
});

test("p11_12_sessionready_waits_with_no_bound_for_a_session_that_loads_late", async () => {
  S.resetSession();
  let settled = false;
  const ready = S.sessionReady().then((s) => {
    settled = true;
    return s;
  });
  // Many failed loads come first, as when the server is down for a long time. The promise stays open.
  globalThis.fetch = async () => ({ ok: false, status: 503, headers: { get: () => null }, json: async () => ({ error: "server_busy", message: "Busy.", retryable: true }) });
  for (let i = 0; i < 5; i++) await assert.rejects(S.loadSession(), { code: "server_busy" });
  await new Promise((resolve) => setTimeout(resolve, 30));
  assert.equal(settled, false, "no time bound: the promise waits for the session");
  globalThis.fetch = answer(structuredClone(example));
  const s = await S.loadSession();
  assert.equal(await ready, s);
  assert.equal(await S.sessionReady(), s, "after the load the promise is ready at once");
});

test("p12_12_servernow_follows_the_time_of_the_server", async () => {
  S.resetSession();
  const body = structuredClone(example);
  body.now = new Date(Date.now() + 3_600_000).toISOString();
  globalThis.fetch = answer(body);
  await S.loadSession();
  const delta = S.serverNow() - Date.now();
  assert.ok(Math.abs(delta - 3_600_000) < 2000, `delta ${delta}`);
});

test("p5_28_assetUrl_uses_the_build_id_of_the_shell", () => {
  const meta = dom.doc.createElement("meta");
  meta.setAttribute("name", "pupitre-build");
  meta.setAttribute("content", "4e1c7a0b93d2");
  dom.doc.body.appendChild(meta);
  assert.equal(S.buildId(), "4e1c7a0b93d2");
  assert.equal(S.assetUrl("icons.svg"), "static/4e1c7a0b93d2/icons.svg");
});

test("p5_8_the_session_gives_read_only_and_readonly_reads_it", async () => {
  for (const value of [false, true]) {
    S.resetSession();
    const body = structuredClone(example);
    body.read_only = value;
    globalThis.fetch = answer(body);
    const s = await S.loadSession();
    assert.equal(s.read_only, value);
    assert.equal(S.readOnly(), value);
  }
  S.resetSession();
  assert.throws(() => S.readOnly(), /not loaded/);
});
