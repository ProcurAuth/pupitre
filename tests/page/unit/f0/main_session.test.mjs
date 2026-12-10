// The load of main.js when the session does not answer (12.1, 12.20): the page shows the line, sends no write, and shows nothing else.
import test, { mock } from "node:test";
import assert from "node:assert/strict";
import { installDom } from "./fakedom.mjs";

const dom = installDom({ search: "?inv=production&pb=a.yml" });
const { doc } = dom;
doc.body.appendChild(Object.assign(doc.createElement("div"), {}));
doc.body.firstChild.setAttribute("id", "app");
globalThis.DOMParser = class {
  parseFromString() {
    return { documentElement: { nodeName: "svg" }, querySelectorAll: () => [] };
  }
};
const meta = doc.createElement("meta");
meta.setAttribute("name", "pupitre-build");
meta.setAttribute("content", "abc");
doc.body.appendChild(meta);

const flush = () => new Promise((resolve) => setImmediate(resolve));
let sessionAnswers = [];
const fetched = [];
globalThis.fetch = async (url) => {
  fetched.push(url);
  if (String(url).startsWith("static/")) return { ok: false, status: 404 };
  const next = sessionAnswers.shift();
  if (next === "network") throw new TypeError("Failed to fetch");
  return next;
};
const json = (status, body) => ({ ok: status < 300, status, headers: { get: () => null }, json: async () => body });

test("p12_1_with_no_answer_of_the_session_the_page_shows_the_error_line_and_nothing_else", async () => {
  mock.timers.enable({ apis: ["setTimeout"] });
  try {
    sessionAnswers = ["network", "network", json(503, { error: "server_busy", message: "The server has no room.", retryable: true }), json(401, { error: "unauthenticated", message: "No valid token.", retryable: false })];
    await import("../../../../web/js/main.js");
    await flush();
    await flush();
    const line = () => doc.body.querySelector(".topline");
    assert.equal(line().textContent, "The server is not reachable.");
    assert.equal(doc.getElementById("app-header"), null, "the page shows nothing before the session");
    assert.equal(doc.getElementById("app-main"), null);
    mock.timers.tick(3000);
    await flush();
    assert.equal(line().textContent, "The server is not reachable.");
    mock.timers.tick(3000);
    await flush();
    assert.equal(line().textContent, "The server has no room. (server_busy)");
    assert.equal(line().getAttribute("role"), "alert");
    mock.timers.tick(3000);
    await flush();
    await flush();
    assert.equal(line().textContent, "No valid token. (unauthenticated)");
    assert.equal(doc.body.querySelector(".toast--error").textContent, "No valid token. (unauthenticated)");
    const count = fetched.length;
    mock.timers.tick(30000);
    await flush();
    assert.equal(fetched.length, count, "a 401 stops the poll of the session");
    const { api } = await import("../../../../web/js/api.js");
    await assert.rejects(api.put("api/files", {}, { "If-None-Match": "*" }), { code: "no_session" });
    assert.equal(doc.getElementById("app-header"), null);
  } finally {
    mock.timers.reset();
  }
});
