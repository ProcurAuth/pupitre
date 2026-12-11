// Tests of web/js/errors.js and web/js/toast.js: the table of 12.20 and the rules of the toast (12.21, 12.23).
import test, { mock } from "node:test";
import assert from "node:assert/strict";
import { installDom } from "./fakedom.mjs";

const dom = installDom();
const { ApiError, resetClient } = await import("../../../../web/js/api.js");
const E = await import("../../../../web/js/errors.js");
const T = await import("../../../../web/js/toast.js");

const err = (code, extra = {}, message = `Message of ${code}.`) => new ApiError({ status: 400, code, message, extra });
const plan = (code, extra, ctx) => E.planFor(err(code, extra), ctx);

test("p12_20_these_codes_show_the_toast_only", () => {
  for (const code of ["bad_request", "invalid_options_request", "uri_too_long", "headers_too_large", "unsupported_media_type", "method_not_allowed", "request_timeout", "payload_too_large", "precondition_required", "internal_error", "misdirected_request", "cross_site_request", "approval_cannot_wait"]) {
    const p = plan(code);
    assert.equal(p.toast, `Message of ${code}. (${code})`, code);
    assert.equal(p.notFound || p.inline || p.reload || p.stopRelay || p.sealAgain || p.readOnly, false, code);
  }
});

test("p12_20_the_toast_has_the_message_and_the_code", () => {
  assert.match(plan("bad_request").toast, /Message of bad_request\./);
  assert.match(plan("bad_request").toast, /\(bad_request\)/);
});

test("p12_20_unauthenticated_gives_the_toast", () => {
  assert.equal(plan("unauthenticated").toast, "Message of unauthenticated. (unauthenticated)");
});

test("p12_20_forbidden_names_the_action_of_the_answer", () => {
  const p = plan("forbidden", { action: "run.apply" });
  assert.match(p.toast, /run\.apply/);
  assert.match(p.toast, /\(forbidden\)/);
});

test("p12_20_ceiling_exceeded_names_ceiling_and_limit_and_the_popup_stays_open", () => {
  const p = plan("ceiling_exceeded", { ceiling: "max_hosts", limit: 50 });
  assert.match(p.toast, /max_hosts/);
  assert.match(p.toast, /50/);
  assert.equal(p.keepOpen, true);
});

test("p12_20_apply_disabled_gives_the_toast_and_nothing_else", () => {
  const p = plan("apply_disabled");
  assert.equal(p.toast, "Message of apply_disabled. (apply_disabled)");
  assert.equal(p.notFound || p.inline || p.reload || p.stopRelay || p.sealAgain || p.readOnly || p.keepOpen, false);
  // 12.5, 12.20: the page decides Apply from the session at load. No state of the page changes after a refusal.
  assert.equal("disableApply" in p, false, "the plan has no member that turns Apply off");
  assert.equal("isApplyOff" in E || "onApplyOff" in E, false, "the module keeps no state that turns Apply off");
});

test("p12_20_wrong_channel_stops_the_relay_loop_with_no_toast", () => {
  const p = plan("wrong_channel");
  assert.equal(p.stopRelay, true);
  assert.equal(p.toast, null);
});

test("p12_20_not_found_is_the_not_found_view_for_a_load_and_a_toast_for_a_write", () => {
  const load = plan("not_found", {}, { load: true });
  assert.equal(load.notFound, true);
  assert.equal(load.toast, null);
  const write = plan("not_found", {}, { load: false });
  assert.equal(write.notFound, false);
  assert.ok(write.toast);
  assert.equal(plan("not_found").notFound, false);
});

test("p12_20_these_codes_show_in_the_place_of_the_screen_and_give_no_toast", () => {
  for (const code of ["conflict", "already_exists", "host_busy", "runner_busy", "file_refused", "invalid_run_request", "invalid_key", "invalid_file"]) {
    const p = plan(code, { value: "x" });
    assert.equal(p.inline, true, code);
    assert.equal(p.toast, null, code);
  }
});

test("p12_20_seal_key_changed_seals_again_one_time_then_shows_the_toast", () => {
  const first = plan("seal_key_changed");
  assert.equal(first.sealAgain, true);
  assert.equal(first.toast, null);
  const second = plan("seal_key_changed", {}, { secondRefusal: true });
  assert.equal(second.sealAgain, false);
  assert.ok(second.toast);
});

test("p12_20_run_finished_reads_the_run_again_and_shows_no_toast", () => {
  const p = plan("run_finished");
  assert.equal(p.reload, true);
  assert.equal(p.toast, null);
});

test("p12_20_edit_unsupported_makes_the_field_read_only_and_gives_the_reason_and_a_link", () => {
  const p = plan("edit_unsupported", { reason: "A block scalar." });
  assert.equal(p.readOnly, true);
  assert.match(p.toast, /A block scalar\./);
  assert.ok(p.toastLink);
});

test("p12_20_limit_exceeded_and_store_over_limit_name_the_limit", () => {
  assert.match(plan("limit_exceeded", { limit: "limits.max_run_vars" }).toast, /limits\.max_run_vars/);
  assert.match(plan("store_over_limit", { limit: "limits.max_files" }).toast, /limits\.max_files/);
});

test("p12_20_the_codes_of_503_show_the_toast_with_try_again", () => {
  for (const code of ["server_busy", "pdp_unavailable", "store_unavailable", "runner_unavailable"]) {
    assert.match(plan(code).toast, /Try again\./, code);
  }
});

test("p12_20_a_lost_network_and_an_abort_give_no_toast", () => {
  assert.equal(plan("network_error").toast, null);
  assert.equal(plan("aborted").toast, null);
});

test("p12_20_a_code_that_the_table_does_not_have_shows_the_toast", () => {
  assert.equal(plan("new_code").toast, "Message of new_code. (new_code)");
});

test("p12_20_an_answer_with_no_message_gets_a_fixed_text", () => {
  const e = new ApiError({ status: 403, code: "approval_cannot_wait", message: undefined });
  const p = E.planFor(e);
  assert.match(p.toast, /approval/);
});

test("p12_21_reporterror_shows_an_error_toast_with_role_alert", () => {
  T.clearToast();
  const p = E.reportError(err("bad_request"));
  assert.ok(p.toast);
  const node = T.currentToast();
  assert.equal(node.getAttribute("role"), "alert");
  assert.equal(node.textContent, "Message of bad_request. (bad_request)");
  assert.equal(node.classList.contains("toast--error"), true);
  T.clearToast();
});

test("p12_20_reporterror_shows_no_toast_for_run_finished", () => {
  T.clearToast();
  E.reportError(err("run_finished"));
  assert.equal(T.currentToast(), null);
});

test("p12_20_the_toast_link_of_edit_unsupported_runs_the_action_of_the_caller", () => {
  T.clearToast();
  let opened = 0;
  E.reportError(err("edit_unsupported", { reason: "r" }), {}, { link: { onClick: () => (opened += 1), href: "?file=a.yml" } });
  const link = T.currentToast().querySelector("a");
  assert.ok(link);
  assert.equal(link.getAttribute("href"), "?file=a.yml");
  const event = { type: "click", defaultPrevented: false, preventDefault() { this.defaultPrevented = true; } };
  link.dispatchEvent(event);
  assert.equal(opened, 1);
  assert.equal(event.defaultPrevented, true);
  T.clearToast();
});

test("p12_23_a_toast_stays_for_4_s_and_one_toast_shows_at_a_time", () => {
  mock.timers.enable({ apis: ["setTimeout"] });
  try {
    T.clearToast();
    assert.equal(T.TOAST_MS, 4000);
    const a = T.toast("written to a.yml");
    assert.equal(a.getAttribute("role"), "status");
    assert.equal(a.textContent, "written to a.yml");
    mock.timers.tick(3999);
    assert.equal(T.currentToast(), a);
    mock.timers.tick(1);
    assert.equal(T.currentToast(), null);
    assert.equal(dom.doc.body.querySelectorAll(".toast").length, 0);
    const b = T.toast("one");
    T.errorToast("two");
    assert.equal(dom.doc.body.querySelectorAll(".toast").length, 1);
    assert.equal(b.parentNode, null);
    mock.timers.tick(3999);
    assert.ok(T.currentToast());
    mock.timers.tick(1);
    assert.equal(T.currentToast(), null);
  } finally {
    mock.timers.reset();
  }
});

test("p12_23_a_new_toast_restarts_the_timer", () => {
  mock.timers.enable({ apis: ["setTimeout"] });
  try {
    T.clearToast();
    T.toast("one");
    mock.timers.tick(3000);
    const two = T.toast("two");
    mock.timers.tick(3000);
    assert.equal(T.currentToast(), two);
    mock.timers.tick(1000);
    assert.equal(T.currentToast(), null);
  } finally {
    mock.timers.reset();
  }
});

test("p12_20_the_lost_network_shows_one_line_at_the_top_and_the_line_goes_with_the_answer", async () => {
  resetClient();
  const A = await import("../../../../web/js/api.js");
  A.setSessionLoaded(true);
  E.installOfflineLine();
  globalThis.fetch = async () => {
    throw new TypeError("x");
  };
  await assert.rejects(A.api.get("api/tree"));
  const line = dom.doc.body.querySelector(".topline");
  assert.ok(line);
  assert.equal(line.textContent, "The server is not reachable.");
  assert.equal(dom.doc.body.firstChild, line);
  await assert.rejects(A.api.get("api/tree"));
  assert.equal(dom.doc.body.querySelectorAll(".topline").length, 1);
  globalThis.fetch = async () => ({ ok: true, status: 200, headers: { get: () => null }, json: async () => ({}) });
  await A.api.get("api/tree");
  assert.equal(dom.doc.body.querySelector(".topline"), null);
});

test("p12_20_the_top_line_takes_a_text_and_a_role_and_goes_with_null", () => {
  E.setTopLine("The page cannot start.", "alert");
  const line = dom.doc.body.querySelector(".topline");
  assert.equal(line.getAttribute("role"), "alert");
  assert.equal(line.textContent, "The page cannot start.");
  E.setTopLine("Other text.");
  assert.equal(dom.doc.body.querySelectorAll(".topline").length, 1);
  assert.equal(dom.doc.body.querySelector(".topline").getAttribute("role"), "status");
  E.setTopLine(null);
  assert.equal(dom.doc.body.querySelector(".topline"), null);
});

test("p12_19_the_not_found_view_has_the_line_and_a_link_to_the_start", () => {
  const view = E.notFoundView();
  assert.equal(view.textContent.includes("Not found."), true);
  const link = view.querySelector("a");
  assert.equal(link.getAttribute("href"), "./");
});

test("p12_20_plan_failed_names_the_reason", () => {
  const p = plan("plan_failed", { reason: "timeout" });
  assert.match(p.toast, /Reason: timeout\./);
  assert.match(p.toast, /\(plan_failed\)$/);
  assert.equal(p.notFound, false);
  assert.equal(p.inline, false);
});

test("p12_20_read_only_store_gives_the_toast_with_the_message_and_the_code_and_nothing_else", () => {
  const p = E.planFor(new ApiError({ status: 403, code: "read_only_store", message: "The store is read-only." }));
  assert.equal(p.toast, "The store is read-only. (read_only_store)");
  assert.equal(p.notFound || p.inline || p.reload || p.stopRelay || p.sealAgain || p.readOnly || p.keepOpen, false);
});
