// Tests of web/js/api.js: the error form of 5.4, the routes of 5.7, the rules of 12.1, 12.20 and 12.24.
import test from "node:test";
import assert from "node:assert/strict";
import { installDom } from "./fakedom.mjs";

installDom();
const A = await import("../../../../web/js/api.js");
const { api, ApiError } = A;

const RUN = "0193a1f2-7c4e-7d10-8a3b-5c2e9f0d1a42";

function respond(status, body, headers = {}) {
  const h = new Map(Object.entries(headers));
  const text = typeof body === "string" ? body : JSON.stringify(body);
  return {
    ok: status >= 200 && status < 300,
    status,
    headers: { get: (k) => (h.has(k) ? h.get(k) : null) },
    json: async () => JSON.parse(text),
    arrayBuffer: async () => new TextEncoder().encode(text).buffer,
  };
}

let calls;
function mockFetch(handler) {
  calls = [];
  globalThis.fetch = async (url, init) => {
    calls.push({ url, init });
    return handler(url, init);
  };
}

function reset() {
  A.resetClient();
  A.setSessionLoaded(true);
}

async function fails(promise) {
  try {
    await promise;
  } catch (error) {
    assert.ok(error instanceof ApiError, `an ApiError, got ${error}`);
    return error;
  }
  assert.fail("the call must fail");
}

test("p5_4_an_error_body_becomes_an_apierror_with_each_member", async () => {
  reset();
  mockFetch(() => respond(409, { error: "conflict", message: "The file changed after your read.", retryable: false, etag: "e1", value: "x" }, { "X-Request-Id": "r1" }));
  const e = await fails(api.put("api/files", { text: "a" }, A.ifMatch("e0")));
  assert.equal(e.status, 409);
  assert.equal(e.code, "conflict");
  assert.equal(e.message, "The file changed after your read.");
  assert.equal(e.retryable, false);
  assert.deepEqual(e.extra, { etag: "e1", value: "x" });
  assert.equal(e.requestId, "r1");
});

test("p5_4_retryable_is_true_only_when_the_body_says_so", async () => {
  reset();
  mockFetch(() => respond(503, { error: "server_busy", message: "Busy.", retryable: true }));
  assert.equal((await fails(api.get("api/tree"))).retryable, true);
  mockFetch(() => respond(503, { error: "store_over_limit", message: "Over.", retryable: false, limit: "limits.max_files" }));
  const e = await fails(api.get("api/tree"));
  assert.equal(e.retryable, false);
  assert.deepEqual(e.extra, { limit: "limits.max_files" });
});

test("p5_4_forbidden_keeps_the_action_and_ceiling_keeps_ceiling_and_limit", async () => {
  reset();
  mockFetch(() => respond(403, { error: "forbidden", message: "No.", retryable: false, action: "run.apply" }));
  assert.equal((await fails(api.get("api/tree"))).extra.action, "run.apply");
  mockFetch(() => respond(403, { error: "ceiling_exceeded", message: "Too many.", retryable: false, ceiling: "max_hosts", limit: 50 }));
  const e = await fails(api.post("api/runs", {}));
  assert.deepEqual(e.extra, { ceiling: "max_hosts", limit: 50 });
});

test("p5_4_approval_cannot_wait_has_no_message_and_the_page_gives_one", async () => {
  reset();
  mockFetch(() => respond(403, { error: "approval_cannot_wait" }));
  const e = await fails(api.post("api/runs", {}));
  assert.equal(e.code, "approval_cannot_wait");
  assert.equal(typeof e.message, "string");
  assert.ok(e.message.length > 0);
});

test("p5_4_an_error_answer_without_the_error_form_keeps_the_status_as_a_code", async () => {
  reset();
  mockFetch(() => respond(431, ""));
  assert.equal((await fails(api.get("api/tree"))).code, "headers_too_large");
  mockFetch(() => respond(400, "not json"));
  assert.equal((await fails(api.get("api/tree"))).code, "bad_request");
  mockFetch(() => respond(502, "<html>"));
  assert.equal((await fails(api.get("api/tree"))).code, "internal_error");
  mockFetch(() => respond(503, ""));
  const e = await fails(api.get("api/tree"));
  assert.equal(e.code, "server_busy");
  assert.equal(e.retryable, true);
  mockFetch(() => respond(500, { error: 5 }));
  assert.equal((await fails(api.get("api/tree"))).code, "internal_error");
});

test("p12_1_get_sends_a_relative_url_with_the_query_and_accepts_json", async () => {
  reset();
  mockFetch(() => respond(200, { ok: 1 }));
  assert.deepEqual(await api.get("api/files", { path: "a/b.yml", inventory: "production", host: undefined, playbook: null, x: "" }), { ok: 1 });
  assert.equal(calls[0].url, "api/files?path=a%2Fb.yml&inventory=production");
  assert.equal(calls[0].init.method, "GET");
  assert.equal(calls[0].init.headers.Accept, "application/json");
  assert.equal(calls[0].init.credentials, "same-origin");
  assert.equal(calls[0].init.body, undefined);
  await api.get("api/matrix", { hosts: ["web-01", "db-01"] });
  assert.equal(calls[1].url, "api/matrix?hosts=web-01%2Cdb-01");
});

test("p12_1_a_write_appends_options_query_to_the_url_and_the_route_check_ignores_it", async () => {
  reset();
  mockFetch(() => respond(200, {}));
  await api.patch("api/files", { target: "t" }, undefined, { query: { path: "a/b.yml", x: "" } });
  assert.equal(calls[0].url, "api/files?path=a%2Fb.yml");
  assert.equal(calls[0].init.method, "PATCH");
  assert.equal(calls[0].init.body, '{"target":"t"}');
  await api.put("api/files", { text: "a" }, A.ifNoneMatch(), { query: { path: "c.yml" } });
  assert.equal(calls[1].url, "api/files?path=c.yml");
  await api.post("api/files", { files: [] }, undefined, { query: { dir: "d" } });
  assert.equal(calls[2].url, "api/files?dir=d");
  await api.del("api/keys/main", undefined, undefined, { query: { force: "1" } });
  assert.equal(calls[3].url, "api/keys/main?force=1");
  await api.patch("api/files", { target: "t" });
  assert.equal(calls[4].url, "api/files");
});

test("p12_24_each_write_sends_content_type_json_and_a_json_body", async () => {
  reset();
  mockFetch(() => respond(200, {}));
  await api.put("api/files", { text: "a" }, A.ifNoneMatch());
  assert.equal(calls[0].init.headers["Content-Type"], "application/json");
  assert.equal(calls[0].init.headers["If-None-Match"], "*");
  assert.equal(calls[0].init.body, '{"text":"a"}');
  await api.patch("api/files", { target: "t" });
  await api.post("api/files", { files: [] });
  await api.post(`api/runs/${RUN}/cancel`);
  await api.del("api/keys/deploy-key");
  for (const c of calls) assert.equal(c.init.headers["Content-Type"], "application/json", c.init.method);
  assert.equal(calls[3].init.body, undefined);
  assert.equal(calls[4].init.method, "DELETE");
});

test("p5_5_the_precondition_headers_have_the_form_of_5_5", () => {
  assert.deepEqual(A.ifMatch("abc"), { "If-Match": '"abc"' });
  assert.deepEqual(A.ifNoneMatch(), { "If-None-Match": "*" });
});

test("p12_1_the_page_calls_only_the_routes_of_5_7", async () => {
  reset();
  mockFetch(() => respond(200, {}));
  for (const [fn, path] of [
    ["get", "api/session"], ["get", "api/tree"], ["post", "api/pair"], ["get", "api/plan"], ["get", "api/matrix"], ["get", "api/options"], ["get", "api/files"],
    ["put", "api/files"], ["patch", "api/files"], ["post", "api/files"], ["get", "api/rules"], ["get", "api/runs"], ["post", "api/runs"], ["get", `api/runs/${RUN}`],
    ["get", `api/runs/${RUN}/events`], ["get", `api/runs/${RUN}/output`], ["post", `api/runs/${RUN}/signer`], ["post", `api/runs/${RUN}/cancel`],
    ["get", "api/seal-key"], ["get", "api/keys"], ["get", "api/keys/deploy-key"], ["put", "api/keys/deploy-key"], ["del", "api/keys/deploy-key"],
  ]) {
    await api[fn](path);
  }
  assert.equal(calls.length, 23);
});

test("p12_1_a_call_to_another_route_or_method_is_a_defect_and_sends_nothing", async () => {
  reset();
  mockFetch(() => respond(200, {}));
  await assert.rejects(api.get("api/other"), /not a route/);
  await assert.rejects(api.del("api/files"), /not a route/);
  await assert.rejects(api.put("api/tree"), /not a route/);
  await assert.rejects(api.get("api/runs/not-a-run-id"), /not a route/);
  await assert.rejects(api.get("/api/tree"), /relative/);
  await assert.rejects(api.get("api/tree?x=1"), /relative/);
  await assert.rejects(api.get("api/../api/tree"), /relative/);
  await assert.rejects(api.get("https://example.test/api/tree"), /not a route/);
  await assert.rejects(api.get(".well-known/procurauth/actions"), /not a route/);
  assert.equal(calls.length, 0);
});

test("p12_1_before_the_session_the_page_sends_no_write", async () => {
  A.resetClient();
  mockFetch(() => respond(200, {}));
  const e = await fails(api.put("api/files", {}, A.ifNoneMatch()));
  assert.equal(e.code, "no_session");
  assert.equal(e.local, true);
  assert.equal((await fails(api.post("api/runs", {}))).code, "no_session");
  assert.equal((await fails(api.del("api/keys/k"))).code, "no_session");
  assert.equal(calls.length, 0);
  await api.get("api/session"); // a read is allowed
  await api.post("api/pair", {}); // a read with a body is allowed
  assert.equal(calls.length, 2);
  A.setSessionLoaded(true);
  await api.put("api/files", {}, A.ifNoneMatch());
  assert.equal(calls.length, 3);
});

test("p12_20_after_a_401_the_page_keeps_its_state_and_sends_no_write", async () => {
  reset();
  mockFetch(() => respond(401, { error: "unauthenticated", message: "No token.", retryable: false }));
  assert.equal((await fails(api.get("api/tree"))).code, "unauthenticated");
  mockFetch(() => respond(200, {}));
  const e = await fails(api.put("api/files", {}, A.ifNoneMatch()));
  assert.equal(e.code, "unauthenticated");
  assert.equal(e.local, true);
  assert.equal(calls.length, 0);
  await api.post("api/pair", {}); // the read with a body goes
  await api.get("api/tree"); // an answer with a success status lifts the stop
  await api.put("api/files", {}, A.ifNoneMatch());
  assert.equal(calls.length, 3);
});

test("p12_20_a_lost_network_gives_network_error_and_tells_the_listeners_once", async () => {
  reset();
  const seen = [];
  A.onNetwork((online) => seen.push(online));
  mockFetch(() => {
    throw new TypeError("Failed to fetch");
  });
  const e = await fails(api.get("api/tree"));
  assert.equal(e.code, "network_error");
  assert.equal(e.status, 0);
  assert.equal(e.retryable, true);
  await fails(api.get("api/tree"));
  assert.equal(A.isOnline(), false);
  assert.deepEqual(seen, [false]);
  mockFetch(() => respond(200, {}));
  await api.get("api/tree");
  assert.equal(A.isOnline(), true);
  assert.deepEqual(seen, [false, true]);
});

test("p12_20_an_error_answer_means_the_network_is_up", async () => {
  reset();
  const seen = [];
  A.onNetwork((online) => seen.push(online));
  mockFetch(() => {
    throw new TypeError("x");
  });
  await fails(api.get("api/tree"));
  mockFetch(() => respond(500, { error: "internal_error", message: "x", retryable: false }));
  await fails(api.get("api/tree"));
  assert.deepEqual(seen, [false, true]);
});

test("p12_24_an_aborted_call_is_not_a_lost_network", async () => {
  reset();
  const seen = [];
  A.onNetwork((online) => seen.push(online));
  mockFetch(() => {
    const e = new Error("aborted");
    e.name = "AbortError";
    throw e;
  });
  const e = await fails(api.get("api/tree"));
  assert.equal(e.code, "aborted");
  assert.equal(A.isAbort(e), true);
  assert.deepEqual(seen, []);
  assert.equal(A.isOnline(), true);
});

test("p12_1_an_answer_that_is_not_json_gives_bad_answer", async () => {
  reset();
  mockFetch(() => respond(200, "<html>"));
  assert.equal((await fails(api.get("api/tree"))).code, "bad_answer");
});

test("p5_20_the_raw_option_gives_the_bytes_and_the_headers", async () => {
  reset();
  mockFetch(() => respond(200, "hello", { "X-Pupitre-Run-Complete": "true" }));
  const out = await api.get(`api/runs/${RUN}/output`, { offset: 0 }, undefined, { raw: true });
  assert.equal(new TextDecoder().decode(out.bytes), "hello");
  assert.equal(out.headers.get("X-Pupitre-Run-Complete"), "true");
  assert.equal(calls[0].url, `api/runs/${RUN}/output?offset=0`);
});

test("p12_1_the_signal_goes_to_fetch", async () => {
  reset();
  mockFetch(() => respond(200, {}));
  const controller = new AbortController();
  await api.get("api/tree", undefined, undefined, { signal: controller.signal });
  assert.equal(calls[0].init.signal, controller.signal);
});

test("p12_1_querystring_encodes_each_name_and_value", () => {
  assert.equal(A.queryString({ a: "x y", "b&c": "1=2" }), "?a=x%20y&b%26c=1%3D2");
  assert.equal(A.queryString({}), "");
  assert.equal(A.queryString(undefined), "");
  assert.equal(A.queryString({ limit: 0 }), "?limit=0");
});
