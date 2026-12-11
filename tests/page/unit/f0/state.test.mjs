// Tests of web/js/state.js: each row and each rule of 12.19.
import test from "node:test";
import assert from "node:assert/strict";
import { installDom } from "./fakedom.mjs";

const dom = installDom();
const S = await import("../../../../web/js/state.js");

const RUN_ID = "0193a1f2-7c4e-7d10-8a3b-5c2e9f0d1a42";
const on = { runnerEnabled: true };
const off = { runnerEnabled: false };
const parse = (q, o = on) => S.parseAddress(q, o);
const ok = (q, o = on) => {
  const r = parse(q, o);
  assert.equal(r.ok, true, `${q}: ${r.reason}`);
  return r.state;
};
const bad = (q, o = on) => {
  const r = parse(q, o);
  assert.equal(r.ok, false, `${q} must give the Not found view`);
  return r.reason;
};

test("p12_19_the_parameters_are_the_fifteen_of_the_table", () => {
  assert.deepEqual([...S.PARAMS], ["inv", "pb", "tab", "hosts", "sel", "host", "file", "view", "edit", "opts", "page", "theme", "thost", "overlay", "run"]);
});

test("p12_19_an_empty_address_gives_the_default_state", () => {
  const s = ok("");
  assert.equal(s.tab, "run");
  assert.equal(s.inv, null);
  assert.equal(s.hosts, null);
  assert.equal(s.notFound, false);
  assert.equal(ok("?").tab, "run");
});

test("p12_19_inv_and_pb_are_read", () => {
  const s = ok("?inv=production&pb=playbooks%2Fsite.yml");
  assert.equal(s.inv, "production");
  assert.equal(s.pb, "playbooks/site.yml");
  assert.equal(ok("inv=staging&pb=playbooks/site.yml").pb, "playbooks/site.yml");
});

test("p12_19_tab_has_four_values_and_the_default_is_run", () => {
  for (const t of ["run", "details", "history", "hosts"]) assert.equal(ok(`tab=${t}`).tab, t);
  bad("tab=other");
  bad("tab=");
  bad("tab=Run");
});

test("p12_19_hosts_is_a_comma_list_of_host_names", () => {
  assert.deepEqual([...ok("hosts=web-01,db-01").hosts], ["web-01", "db-01"]);
  assert.deepEqual([...ok("hosts=web-01%2Cdb-01").hosts], ["web-01", "db-01"]);
  bad("hosts=");
  bad("hosts=web-01,");
  bad("hosts=web-01,web-01");
  bad("hosts=web 01");
  bad("hosts=all");
  bad("hosts=ungrouped");
  bad("hosts=-web");
});

test("p12_19_sel_none_means_no_host_and_no_other_value_is_allowed", () => {
  assert.equal(ok("sel=none").sel, "none");
  bad("sel=all");
  bad("sel=");
  bad("sel=1");
});

test("p12_19_hosts_and_sel_together_give_not_found", () => {
  assert.match(bad("hosts=web-01&sel=none"), /hosts and sel/);
});

test("p12_19_host_is_a_host_name_and_it_selects_the_hosts_tab", () => {
  const s = ok("host=web-01");
  assert.equal(s.host, "web-01");
  assert.equal(s.tab, "hosts");
  assert.equal(ok("tab=hosts&host=web-01").tab, "hosts");
  bad("host=");
  bad("host=a/b");
});

test("p12_19_file_is_a_path_or_a_path_and_a_line", () => {
  let s = ok("file=playbooks/site.yml");
  assert.deepEqual({ ...s.file }, { path: "playbooks/site.yml", line: 0 });
  assert.equal(s.tab, "details");
  s = ok("file=playbooks%2Fsite.yml:42");
  assert.deepEqual({ ...s.file }, { path: "playbooks/site.yml", line: 42 });
  bad("file=");
  bad("file=a.yml:0");
  bad("file=a.yml:x");
  bad("file=a.yml:1:2");
  bad("file=/etc/passwd");
  bad("file=../x.yml");
  bad("file=a//b.yml");
  bad("file=.hidden");
  bad("file=a.yml:");
});

test("p12_19_view_has_three_values_and_selects_details", () => {
  for (const v of ["plan", "code", "vars"]) {
    const s = ok(`view=${v}`);
    assert.equal(s.view, v);
    assert.equal(s.tab, "details");
  }
  bad("view=tree");
});

test("p12_19_edit_is_1_and_selects_details", () => {
  const s = ok("edit=1");
  assert.equal(s.edit, true);
  assert.equal(s.tab, "details");
  bad("edit=0");
  bad("edit=true");
  bad("edit=");
});

test("p12_19_opts_has_open_and_unset_and_belongs_to_the_run_tab", () => {
  assert.equal(ok("opts=open").opts, "open");
  assert.equal(ok("opts=unset").opts, "unset");
  assert.equal(ok("opts=open").tab, "run");
  bad("opts=closed");
  bad("tab=details&opts=open");
});

test("p12_19_page_is_rules_or_volume_and_takes_only_theme", () => {
  assert.equal(ok("page=rules").page, "rules");
  assert.equal(ok("page=volume&theme=dark").page, "volume");
  assert.equal(ok("theme=dark&page=rules").theme, "dark");
  bad("page=other");
  bad("page=rules&inv=production");
  bad("page=rules&tab=details");
  bad("page=volume&hosts=web-01");
});

test("p12_19_theme_has_three_values", () => {
  for (const t of ["light", "dark", "system"]) assert.equal(ok(`theme=${t}`).theme, t);
  bad("theme=blue");
  bad("theme=");
});

test("p12_19_thost_is_a_host_name_of_the_run_tab", () => {
  const s = ok("thost=web-01");
  assert.equal(s.thost, "web-01");
  assert.equal(s.tab, "run");
  bad("tab=hosts&thost=web-01");
  bad("thost=");
});

test("p12_19_overlay_has_three_words_or_a_run_id_and_selects_details", () => {
  for (const o of ["plan", "last", "live", RUN_ID]) {
    const s = ok(`overlay=${o}`);
    assert.equal(s.overlay, o);
    assert.equal(s.tab, "details");
  }
  bad("overlay=first");
  bad("overlay=0193a1f2");
  bad("overlay=0193A1F2-7C4E-7D10-8A3B-5C2E9F0D1A42");
});

test("p12_19_run_is_a_run_id_and_selects_history", () => {
  const s = ok(`run=${RUN_ID}`);
  assert.equal(s.run, RUN_ID);
  assert.equal(s.tab, "history");
  bad("run=last");
  bad("run=0193a1f2-7c4e-4d10-8a3b-5c2e9f0d1a42"); // a UUID of version 4 is not a run id (2.1)
});

test("p12_19_a_parameter_of_a_tab_with_another_tab_gives_not_found", () => {
  bad("tab=run&file=a.yml");
  bad("tab=hosts&view=plan");
  bad("tab=details&host=web-01");
  bad(`tab=details&run=${RUN_ID}`);
  bad("tab=history&edit=1");
  bad("tab=run&overlay=plan");
  assert.equal(ok("tab=details&file=a.yml").tab, "details");
});

test("p12_19_parameters_of_two_tabs_together_give_not_found", () => {
  bad("file=a.yml&host=web-01");
  bad(`run=${RUN_ID}&view=plan`);
  bad("opts=open&file=a.yml");
});

test("p12_19_an_unknown_parameter_gives_not_found", () => {
  assert.match(bad("foo=1"), /foo/);
  bad("inv=production&x=1");
  bad("Inv=production");
  bad("confirm=1");
  bad("scale=many");
  bad("runner=down");
  bad("inv");
  bad("tab");
});

test("p12_19_a_repeated_parameter_gives_not_found", () => {
  assert.match(bad("tab=run&tab=run"), /repeated/);
  bad("inv=a&inv=b");
  bad("hosts=a&hosts=b");
});

test("p12_19_a_value_of_another_form_gives_not_found", () => {
  bad("inv=");
  bad("inv=a b");
  bad("inv=%zz");
  bad("inv=-x");
  bad("pb=");
  bad("pb=a%2F%2Fb.yml");
  bad("inv=" + "a".repeat(65));
  bad("&");
  bad("inv=a&");
  bad("&inv=a");
});

test("p12_19_the_runner_off_makes_details_the_default_tab", () => {
  assert.equal(ok("", off).tab, "details");
  assert.equal(ok("inv=production", off).tab, "details");
  assert.equal(ok("tab=hosts", off).tab, "hosts");
  assert.equal(ok("file=a.yml", off).tab, "details");
  assert.equal(ok("host=web-01", off).tab, "hosts");
});

test("p12_19_the_runner_off_gives_not_found_for_run_and_history_and_their_parameters", () => {
  bad("tab=run", off);
  bad("tab=history", off);
  bad("opts=open", off);
  bad("thost=web-01", off);
  bad(`run=${RUN_ID}`, off);
  assert.equal(ok("page=rules", off).page, "rules");
});

test("p12_19_buildquery_writes_inv_pb_and_the_selection_and_tab_only_when_it_is_not_the_default", () => {
  const base = ok("");
  assert.equal(S.buildQuery({ ...base, inv: "production", pb: "playbooks/site.yml", hosts: ["web-01", "db-01"] }, on), "inv=production&pb=playbooks/site.yml&hosts=web-01,db-01");
  assert.equal(S.buildQuery({ ...base, inv: "production", pb: "a.yml", sel: "none" }, on), "inv=production&pb=a.yml&sel=none");
  assert.equal(S.buildQuery({ ...base, inv: "p", pb: "a.yml", tab: "details" }, on), "inv=p&pb=a.yml&tab=details");
  assert.equal(S.buildQuery({ ...base, inv: "p", pb: "a.yml", tab: "details" }, off), "inv=p&pb=a.yml");
  assert.equal(S.buildQuery({ ...base, inv: "p", pb: "a.yml", tab: "run" }, off), "inv=p&pb=a.yml&tab=run");
  assert.equal(S.buildQuery({ ...base, tab: "details", file: { path: "a.yml", line: 3 } }, on), "tab=details&file=a.yml:3");
});

test("p12_19_a_page_view_has_only_page_and_theme_in_the_address", () => {
  const base = ok("");
  assert.equal(S.buildQuery({ ...base, inv: "production", pb: "a.yml", hosts: ["web-01"], page: "rules" }, on), "page=rules");
  assert.equal(S.buildQuery({ ...base, inv: "production", page: "volume", theme: "dark" }, on), "page=volume&theme=dark");
});

test("p12_19_each_state_that_the_page_writes_reads_back_the_same", () => {
  const cases = [
    "inv=production&pb=playbooks/site.yml",
    "inv=production&pb=playbooks/site.yml&hosts=web-01,db-01",
    "inv=production&pb=a.yml&sel=none&opts=unset",
    "inv=production&pb=a.yml&tab=details&file=roles/web/tasks/main.yml:12&view=code&edit=1",
    "inv=production&pb=a.yml&tab=hosts&host=web-01",
    `inv=production&pb=a.yml&tab=history&run=${RUN_ID}`,
    `inv=production&pb=a.yml&tab=details&overlay=${RUN_ID}`,
    "inv=production&pb=a.yml&thost=web-01",
    "page=rules",
    "page=volume&theme=light",
  ];
  for (const q of cases) {
    const s = ok(q);
    assert.equal(S.buildQuery(s, on), q);
  }
});

// --- the live state -----------------------------------------------------------------------------------------------------------------

function fresh(search = "", o = on) {
  dom.history.calls.length = 0;
  dom.setLocation(`/${search}`);
  return S.initState(o);
}

test("p12_19_initstate_reads_the_address_one_time", () => {
  const s = fresh("?inv=production&pb=a.yml&tab=hosts");
  assert.equal(S.getState(), s);
  assert.equal(s.tab, "hosts");
  assert.equal(Object.isFrozen(s), true);
  assert.equal(dom.history.calls.length, 0);
});

test("p12_19_a_bad_address_gives_the_not_found_state", () => {
  const s = fresh("?foo=1");
  assert.equal(s.notFound, true);
  assert.match(s.reason, /foo/);
});

test("p12_19_setstate_replaces_the_address_at_each_change", () => {
  fresh("?inv=production&pb=a.yml");
  S.setState({ tab: "details" });
  assert.deepEqual(dom.history.calls.at(-1), ["replace", "/?inv=production&pb=a.yml&tab=details"]);
  S.setState({ hosts: ["web-01", "db-01"] });
  assert.deepEqual(dom.history.calls.at(-1), ["replace", "/?inv=production&pb=a.yml&tab=details&hosts=web-01,db-01"]);
  assert.equal(dom.history.calls.every((c) => c[0] === "replace"), true);
});

test("p12_19_a_press_on_rules_or_volume_adds_one_entry_so_back_returns", () => {
  fresh("?inv=production&pb=a.yml&hosts=web-01");
  S.setState({ page: "rules" }, { push: true });
  assert.deepEqual(dom.history.calls.at(-1), ["push", "/?page=rules"]);
  assert.equal(S.getState().inv, "production"); // the state in memory keeps the pair
  S.setState({ page: null }, { push: true });
  assert.deepEqual(dom.history.calls.at(-1), ["push", "/?inv=production&pb=a.yml&hosts=web-01"]);
});

test("p12_19_setstate_with_no_change_writes_nothing", () => {
  fresh("?inv=production&pb=a.yml");
  S.setState({ inv: "production" });
  S.setState({ inv: "production" }, { push: true });
  assert.equal(dom.history.calls.length, 0);
});

test("p12_19_a_change_of_the_tab_clears_the_parameters_of_the_other_tabs", () => {
  fresh("?inv=p&pb=a.yml&tab=details&file=a.yml:3&view=code&edit=1");
  const s = S.setState({ tab: "hosts" });
  assert.equal(s.file, null);
  assert.equal(s.view, null);
  assert.equal(s.edit, false);
  assert.equal(dom.history.calls.at(-1)[1], "/?inv=p&pb=a.yml&tab=hosts");
  S.setState({ tab: "run", opts: "open" });
  assert.equal(dom.history.calls.at(-1)[1], "/?inv=p&pb=a.yml&opts=open");
  const t = S.setState({ tab: "details", file: { path: "b.yml", line: 0 } });
  assert.equal(t.opts, null);
  assert.equal(dom.history.calls.at(-1)[1], "/?inv=p&pb=a.yml&tab=details&file=b.yml");
});

test("p12_19_hosts_and_sel_never_both_hold_a_value", () => {
  fresh("?inv=p&pb=a.yml&hosts=web-01");
  let s = S.setState({ sel: "none" });
  assert.equal(s.hosts, null);
  assert.equal(s.sel, "none");
  s = S.setState({ hosts: ["db-01"] });
  assert.equal(s.sel, null);
  assert.deepEqual([...s.hosts], ["db-01"]);
  s = S.setState({ hosts: [] });
  assert.equal(s.hosts, null);
  assert.equal(s.sel, "none");
  assert.match(dom.history.calls.at(-1)[1], /sel=none/);
  s = S.setState({ hosts: null, sel: null });
  assert.equal(s.sel, null);
  assert.equal(dom.history.calls.at(-1)[1], "/?inv=p&pb=a.yml");
});

test("p12_19_setstate_throws_for_a_state_that_the_address_cannot_hold", () => {
  fresh("?inv=p&pb=a.yml");
  const before = S.getState();
  assert.throws(() => S.setState({ hosts: ["a b"] }), /setState/);
  assert.throws(() => S.setState({ tab: "details", host: "web-01" }), /setState/);
  assert.throws(() => S.setState({ view: "tree" }), /setState/);
  assert.equal(S.getState(), before);
});

test("p12_19_the_runner_off_state_cannot_go_to_the_run_tab", () => {
  fresh("?inv=p&pb=a.yml", off);
  assert.equal(S.getState().tab, "details");
  assert.throws(() => S.setState({ tab: "run" }), /setState/);
  S.setState({ tab: "hosts" });
  assert.equal(dom.history.calls.at(-1)[1], "/?inv=p&pb=a.yml&tab=hosts");
  S.setState({ tab: "details" });
  assert.equal(dom.history.calls.at(-1)[1], "/?inv=p&pb=a.yml");
});

test("p12_19_onstate_tells_each_change_and_can_stop", () => {
  fresh("?inv=p&pb=a.yml");
  const seen = [];
  const stop = S.onState((n, p) => seen.push([p.tab, n.tab]));
  S.setState({ tab: "hosts" });
  S.setState({ tab: "hosts" }); // no change
  assert.deepEqual(seen, [["run", "hosts"]]);
  stop();
  S.setState({ tab: "details" });
  assert.equal(seen.length, 1);
});

test("p12_19_back_and_forward_read_the_address_again", () => {
  fresh("?inv=p&pb=a.yml");
  const seen = [];
  S.onState((n) => seen.push(n));
  dom.setLocation("/?inv=p&pb=a.yml&tab=hosts");
  dom.fire("popstate");
  assert.equal(S.getState().tab, "hosts");
  dom.setLocation("/?inv=p&bad=1");
  dom.fire("popstate");
  assert.equal(S.getState().notFound, true);
  assert.equal(seen.length, 2);
});

test("p12_19_a_load_of_the_address_keeps_theme_for_this_load_and_a_press_drops_it", () => {
  fresh("?inv=p&pb=a.yml&theme=dark");
  assert.equal(S.getState().theme, "dark");
  S.setState({ tab: "details" });
  assert.match(dom.history.calls.at(-1)[1], /theme=dark$/);
  S.setState({ theme: null });
  assert.equal(dom.history.calls.at(-1)[1], "/?inv=p&pb=a.yml&tab=details");
});

test("p12_19_marknotfound_shows_the_view_and_the_next_change_clears_it", () => {
  fresh("?inv=p&pb=a.yml");
  const seen = [];
  S.onState((n) => seen.push(n.notFound));
  S.markNotFound("The inventory p does not exist.");
  assert.equal(S.getState().notFound, true);
  assert.equal(dom.history.calls.length, 0);
  S.setState({ inv: "q" });
  assert.equal(S.getState().notFound, false);
  assert.deepEqual(seen, [true, false]);
});

test("p12_19_after_a_bad_address_the_next_setstate_writes_the_address", () => {
  fresh("?foo=1");
  S.setState({ inv: "production", pb: "a.yml" });
  assert.deepEqual(dom.history.calls.at(-1), ["replace", "/?inv=production&pb=a.yml"]);
  assert.equal(S.getState().notFound, false);
});

test("p12_19_statehref_gives_the_link_of_a_state_and_changes_nothing", () => {
  fresh("?inv=p&pb=a.yml");
  assert.equal(S.stateHref({ tab: "details", file: "roles/x.yml:5" }), "/?inv=p&pb=a.yml&tab=details&file=roles/x.yml:5");
  assert.equal(S.getState().tab, "run");
  assert.equal(dom.history.calls.length, 0);
});

test("p12_19_an_inv_or_a_pb_that_names_no_item_gives_not_found", () => {
  const tree = { inventories: [{ name: "production" }, { name: "staging" }], playbooks: [{ path: "playbooks/site.yml" }] };
  assert.equal(S.checkItems({ inv: "production", pb: "playbooks/site.yml" }, tree), null);
  assert.equal(S.checkItems({ inv: null, pb: null }, tree), null);
  assert.match(S.checkItems({ inv: "dev", pb: null }, tree), /inventory dev/);
  assert.match(S.checkItems({ inv: "staging", pb: "x.yml" }, tree), /playbook x.yml/);
});

test("p12_19_a_host_of_hosts_that_names_no_targeted_host_gives_not_found", () => {
  assert.equal(S.checkHosts({ hosts: ["web-01"] }, ["web-01", "db-01"]), null);
  assert.equal(S.checkHosts({ hosts: null }, ["web-01"]), null);
  assert.match(S.checkHosts({ hosts: ["web-01", "web-09"] }, ["web-01"]), /web-09/);
});

test("p12_3_with_no_inv_and_no_pb_the_page_selects_the_first_of_each_in_tree_order", () => {
  const tree = { inventories: [{ name: "production" }, { name: "staging" }], playbooks: [{ path: "playbooks/site.yml" }, { path: "b.yml" }] };
  assert.deepEqual(S.fillPair({ inv: null, pb: null }, tree), { inv: "production", pb: "playbooks/site.yml" });
  assert.deepEqual(S.fillPair({ inv: "staging", pb: null }, tree), { pb: "playbooks/site.yml" });
  assert.deepEqual(S.fillPair({ inv: "staging", pb: "b.yml" }, tree), {});
});

// --- the read-only store (12.3) ----------------------------------------------------------------------------------------------------

test("p12_3_with_a_read_only_store_the_parameter_edit_is_valid_and_has_no_effect", () => {
  const ro = { runnerEnabled: true, readOnly: true };
  const s = ok("inv=p&pb=a.yml&tab=details&file=a.yml&edit=1", ro);
  assert.equal(s.edit, false);
  assert.equal(s.tab, "details");
  assert.equal(S.buildQuery(s, ro), "inv=p&pb=a.yml&tab=details&file=a.yml");
  assert.equal(ok("edit=1", ro).tab, "details");
  assert.equal(ok("inv=p&pb=a.yml&tab=details&edit=1").edit, true, "a writable store keeps edit");
  assert.match(bad("inv=p&pb=a.yml&tab=hosts&edit=1", ro), /does not go/, "the other rules of the address still hold");
});

test("p12_3_with_a_read_only_store_the_state_never_turns_edit_on", () => {
  fresh("?inv=p&pb=a.yml&tab=details&file=a.yml&edit=1", { runnerEnabled: true, readOnly: true });
  assert.equal(S.getState().edit, false);
  const s = S.setState({ edit: true });
  assert.equal(s.edit, false);
  assert.equal(S.getState().edit, false);
  assert.doesNotMatch(S.stateHref({ edit: true }), /edit=/);
  fresh("?inv=p&pb=a.yml&tab=details&file=a.yml", { runnerEnabled: true });
  assert.equal(S.setState({ edit: true }).edit, true, "a writable store turns edit on");
});
