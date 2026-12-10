// Tests of web/js/focus.js and web/js/ui.js (12.21, 12.23): menus, popovers, popups, tooltips, tab lists and the live region.
import test from "node:test";
import assert from "node:assert/strict";
import { installDom, key } from "./fakedom.mjs";

const dom = installDom();
const { doc } = dom;
const { el } = await import("../../../../web/js/kit.js");
const F = await import("../../../../web/js/focus.js");
const U = await import("../../../../web/js/ui.js");

function press(node, k, init) {
  const ev = key(k, init);
  node.dispatchEvent(ev);
  return ev;
}

function app() {
  for (const c of [...doc.body.childNodes]) c.remove();
  const root = el("div", null, { id: "app" });
  doc.body.appendChild(root);
  return root;
}

test("p12_21_menutarget_moves_with_arrow_keys_and_wraps", () => {
  assert.equal(F.menuTarget("ArrowDown", -1, 3), 0);
  assert.equal(F.menuTarget("ArrowDown", 0, 3), 1);
  assert.equal(F.menuTarget("ArrowDown", 2, 3), 0);
  assert.equal(F.menuTarget("ArrowUp", -1, 3), 2);
  assert.equal(F.menuTarget("ArrowUp", 0, 3), 2);
  assert.equal(F.menuTarget("ArrowUp", 2, 3), 1);
  assert.equal(F.menuTarget("Home", 2, 3), 0);
  assert.equal(F.menuTarget("End", 0, 3), 2);
  assert.equal(F.menuTarget("a", 0, 3), -1);
  assert.equal(F.menuTarget("ArrowDown", 0, 0), -1);
});

test("p12_21_tabtarget_moves_with_left_and_right_and_wraps", () => {
  assert.equal(F.tabTarget("ArrowRight", 0, 4), 1);
  assert.equal(F.tabTarget("ArrowRight", 3, 4), 0);
  assert.equal(F.tabTarget("ArrowLeft", 0, 4), 3);
  assert.equal(F.tabTarget("Home", 2, 4), 0);
  assert.equal(F.tabTarget("End", 0, 4), 3);
  assert.equal(F.tabTarget("ArrowDown", 0, 4), -1);
});

test("p12_21_only_the_active_tab_is_in_the_tab_order", () => {
  const root = app();
  const tabs = ["run", "details", "history", "hosts"].map((t) => el("button", null, { role: "tab", id: `tab-${t}` }));
  tabs.forEach((t) => root.appendChild(t));
  F.setActiveTab(tabs, 1);
  assert.deepEqual(tabs.map((t) => t.getAttribute("aria-selected")), ["false", "true", "false", "false"]);
  assert.deepEqual(tabs.map((t) => t.getAttribute("tabindex")), ["-1", "0", "-1", "-1"]);
  assert.deepEqual(F.focusables(root), [tabs[1]]);
});

test("p12_21_the_arrow_keys_of_a_tab_list_move_the_focus_and_select", () => {
  const root = app();
  const tabs = [0, 1, 2].map(() => el("button", null, { role: "tab" }));
  tabs.forEach((t) => root.appendChild(t));
  F.setActiveTab(tabs, 0);
  tabs[0].focus();
  const picked = [];
  const ev = key("ArrowRight");
  assert.equal(F.tabListKeys(ev, tabs, (i) => picked.push(i)), true);
  assert.equal(ev.defaultPrevented, true);
  assert.equal(doc.activeElement, tabs[1]);
  assert.deepEqual(picked, [1]);
  assert.equal(F.tabListKeys(key("x"), tabs, () => assert.fail("no select")), false);
});

test("p12_21_focusables_skips_disabled_hidden_and_tabindex_minus_one", () => {
  const root = app();
  const a = el("button");
  const b = el("button", null, { disabled: true });
  const c = el("button", null, { hidden: true });
  const d = el("input", null, { type: "hidden" });
  const e = el("a", null, { href: "#x", tabindex: "-1" });
  const f = el("input", null, { type: "text" });
  const g = el("div", null, { tabindex: "0" });
  [a, b, c, d, e, f, g].forEach((n) => root.appendChild(n));
  assert.deepEqual(F.focusables(root), [a, f, g]);
});

test("p12_21_trapTab_keeps_tab_and_shift_tab_inside_the_root", () => {
  const root = app();
  const outside = el("button", null, { id: "outside" });
  const box = el("div");
  const first = el("button", null, { id: "first" });
  const last = el("button", null, { id: "last" });
  box.append(first, last);
  root.append(outside, box);
  last.focus();
  let ev = key("Tab");
  assert.equal(F.trapTab(ev, box), true);
  assert.equal(ev.defaultPrevented, true);
  assert.equal(doc.activeElement, first);
  ev = key("Tab", { shiftKey: true });
  assert.equal(F.trapTab(ev, box), true);
  assert.equal(doc.activeElement, last);
  first.focus();
  ev = key("Tab");
  assert.equal(F.trapTab(ev, box), false, "the middle of the list: the browser moves the focus");
  assert.equal(ev.defaultPrevented, false);
  outside.focus();
  ev = key("Tab");
  assert.equal(F.trapTab(ev, box), true);
  assert.equal(doc.activeElement, first, "a focus outside comes back in");
  assert.equal(F.trapTab(key("a"), box), false);
  const empty = el("div");
  root.appendChild(empty);
  ev = key("Tab");
  assert.equal(F.trapTab(ev, empty), true);
  assert.equal(ev.defaultPrevented, true);
});

test("p12_21_announce_uses_one_polite_live_region", () => {
  app();
  const r = F.announce("Run started");
  assert.equal(r.getAttribute("role"), "status");
  assert.equal(r.getAttribute("aria-live"), "polite");
  assert.equal(r.textContent, "Run started");
  F.announce("Run passed");
  assert.equal(doc.body.querySelectorAll("#announcer").length, 1);
  assert.equal(doc.getElementById("announcer").textContent, "Run passed");
});

// --- popover and menu ---------------------------------------------------------------------------------------------------------------

function menu(root, n = 3, cls = "menu") {
  const btn = el("button", null, { type: "button", id: "btn" }, "Open");
  root.appendChild(btn);
  const items = [];
  const box = U.popover(btn, cls, (b) => {
    for (let i = 0; i < n; i += 1) {
      const it = U.menuItem(`Item ${i}`);
      items.push(it);
      b.appendChild(it);
    }
  });
  return { btn, box, items };
}

test("p12_21_a_menu_opens_with_the_focus_on_the_first_item", () => {
  const root = app();
  const { btn, box, items } = menu(root);
  assert.equal(box.getAttribute("role"), "menu");
  assert.equal(btn.getAttribute("aria-expanded"), "true");
  assert.equal(doc.activeElement, items[0]);
  assert.equal(items[0].getAttribute("role"), "menuitem");
  assert.equal(U.popoverOpen(), box);
  U.closePopover();
});

test("p12_21_arrow_down_and_arrow_up_move_the_focus_in_a_menu", () => {
  const root = app();
  const { box, items } = menu(root);
  press(box, "ArrowDown");
  assert.equal(doc.activeElement, items[1]);
  press(box, "ArrowDown");
  press(box, "ArrowDown");
  assert.equal(doc.activeElement, items[0]);
  press(box, "ArrowUp");
  assert.equal(doc.activeElement, items[2]);
  U.closePopover();
});

test("p12_21_escape_closes_the_menu_and_gives_the_focus_back_to_its_button", () => {
  const root = app();
  const { btn, box } = menu(root);
  press(doc.rootElement, "Escape");
  assert.equal(U.popoverOpen(), null);
  assert.equal(box.parentNode, null);
  assert.equal(btn.getAttribute("aria-expanded"), "false");
  assert.equal(doc.activeElement, btn);
});

test("p12_3_tab_also_closes_a_menu_and_the_focus_goes_to_the_button", () => {
  const root = app();
  const { btn, box } = menu(root);
  press(box, "Tab");
  assert.equal(U.popoverOpen(), null);
  assert.equal(doc.activeElement, btn);
});

test("p12_21_a_popover_that_is_not_a_menu_stays_open_on_tab_unless_asked", () => {
  const root = app();
  const { box } = menu(root, 2, "hostpop");
  assert.equal(box.getAttribute("role"), null);
  assert.equal(box.classList.contains("pop"), true);
  press(box, "Tab");
  assert.ok(U.popoverOpen());
  U.closePopover();
  const btn = el("button", null, { type: "button" });
  root.appendChild(btn);
  U.popover(btn, "x", (b) => b.appendChild(U.menuItem("a")), { closeOnTab: true });
  press(U.popoverOpen(), "Tab");
  assert.equal(U.popoverOpen(), null);
});

test("p12_21_a_press_elsewhere_closes_the_popover_and_a_second_press_on_the_button_closes_it", () => {
  const root = app();
  const { btn } = menu(root);
  const other = el("div", null, { id: "other" });
  root.appendChild(other);
  other.dispatchEvent({ type: "mousedown", target: other, bubbles: true });
  assert.equal(U.popoverOpen(), null);
  U.popover(btn, "menu", (b) => b.appendChild(U.menuItem("a")));
  assert.ok(U.popoverOpen());
  assert.equal(U.popover(btn, "menu", () => assert.fail("closed")), null);
  assert.equal(U.popoverOpen(), null);
});

test("p12_21_a_popover_with_a_text_field_gives_it_the_focus", () => {
  const root = app();
  const btn = el("button", null, { type: "button" });
  root.appendChild(btn);
  let input;
  U.popover(btn, "x", (b) => {
    input = el("input", null, { type: "text" });
    b.append(input, U.menuItem("a"));
  });
  assert.equal(doc.activeElement, input);
  U.closePopover();
});

test("p12_21_a_menu_item_takes_an_icon_a_label_and_a_click_handler", () => {
  let n = 0;
  const item = U.menuItem("Manage saved keys", { icon: "i-key", onClick: () => (n += 1), title: "t" });
  assert.equal(item.tagName, "BUTTON");
  assert.equal(item.querySelectorAll("use")[0].getAttribute("href"), "#i-key");
  assert.equal(item.textContent, "Manage saved keys");
  item.dispatchEvent({ type: "click" });
  assert.equal(n, 1);
  assert.equal(U.menuItem("x", { disabled: true }).disabled, true);
});

// --- modal ------------------------------------------------------------------------------------------------------------------------------

function modal(root, { withInput = true } = {}) {
  const opener = el("button", null, { type: "button", id: "opener" }, "Apply");
  root.appendChild(opener);
  opener.focus();
  const body = el("div");
  let input = null;
  if (withInput) {
    input = el("input", null, { type: "text", id: "field" });
    body.appendChild(input);
  }
  const ok = el("button", "btn btn--primary", { type: "button", id: "ok" }, "Apply");
  const cancel = el("button", "btn", { type: "button", id: "cancel" }, "Cancel");
  const dlg = U.openModal("Apply to 3 hosts", body, [cancel, ok], opener);
  return { opener, dlg, input, ok, cancel };
}

test("p12_21_a_popup_is_a_modal_dialog_labelled_by_its_title", () => {
  const root = app();
  const { dlg } = modal(root);
  assert.equal(dlg.getAttribute("role"), "dialog");
  assert.equal(dlg.getAttribute("aria-modal"), "true");
  assert.equal(dlg.getAttribute("aria-labelledby"), "dlg-t");
  const title = doc.getElementById("dlg-t");
  assert.equal(title.textContent, "Apply to 3 hosts");
  U.closeModal();
});

test("p12_21_the_page_under_a_popup_is_inert_and_not_after_it_closes", () => {
  const root = app();
  modal(root);
  assert.equal(root.hasAttribute("inert"), true);
  assert.ok(U.modalOpen());
  U.closeModal();
  assert.equal(root.hasAttribute("inert"), false);
  assert.equal(U.modalOpen(), null);
});

test("p12_21_the_focus_goes_to_the_first_field_when_a_popup_opens", () => {
  const root = app();
  const { input } = modal(root);
  assert.equal(doc.activeElement, input);
  U.closeModal();
});

test("p12_21_the_focus_goes_to_the_confirm_button_when_a_popup_has_no_field", () => {
  const root = app();
  const { ok } = modal(root, { withInput: false });
  assert.equal(doc.activeElement, ok);
  U.closeModal();
});

test("p12_21_the_focus_goes_back_to_the_control_that_opened_the_popup", () => {
  const root = app();
  const { opener } = modal(root);
  U.closeModal();
  assert.equal(doc.activeElement, opener);
});

test("p12_21_escape_closes_a_popup", () => {
  const root = app();
  const { opener } = modal(root);
  press(doc.rootElement, "Escape");
  assert.equal(U.modalOpen(), null);
  assert.equal(doc.activeElement, opener);
});

test("p12_21_tab_and_shift_tab_stay_in_the_popup", () => {
  const root = app();
  const { dlg, input, ok } = modal(root);
  ok.focus();
  let ev = press(dlg, "Tab");
  assert.equal(ev.defaultPrevented, true);
  assert.equal(doc.activeElement, input);
  input.focus();
  ev = press(dlg, "Tab", { shiftKey: true });
  assert.equal(ev.defaultPrevented, true);
  assert.equal(doc.activeElement, ok);
  U.closeModal();
});

test("p12_21_a_press_on_the_backdrop_closes_the_popup_and_a_press_inside_does_not", () => {
  const root = app();
  const { dlg } = modal(root);
  const back = U.modalOpen();
  dlg.dispatchEvent({ type: "mousedown", target: dlg, bubbles: true });
  assert.ok(U.modalOpen());
  back.dispatchEvent({ type: "mousedown", target: back, bubbles: false });
  assert.equal(U.modalOpen(), null);
});

test("p12_21_a_second_popup_replaces_the_first_and_closes_the_open_menu", () => {
  const root = app();
  const { btn } = menu(root);
  assert.ok(U.popoverOpen());
  const body = el("div");
  U.openModal("One", body, [el("button", "btn", { type: "button" }, "x")], btn);
  assert.equal(U.popoverOpen(), null);
  U.openModal("Two", el("div"), [el("button", "btn", { type: "button" }, "y")], btn);
  assert.equal(doc.body.querySelectorAll(".back").length, 1);
  assert.equal(doc.getElementById("dlg-t").textContent, "Two");
  U.closeModal();
  assert.equal(doc.body.querySelectorAll(".back").length, 0);
});

// --- tooltip and info button ---------------------------------------------------------------------------------------------------

test("p12_21_a_tooltip_has_role_tooltip_and_the_node_uses_aria_describedby_while_it_shows", () => {
  const root = app();
  const btn = el("button", null, { type: "button" }, "x");
  root.appendChild(btn);
  U.tip(btn, "The hosts");
  btn.dispatchEvent({ type: "mouseenter", bubbles: false });
  const t = doc.getElementById("tip");
  assert.equal(t.getAttribute("role"), "tooltip");
  assert.equal(t.textContent, "The hosts");
  assert.equal(btn.getAttribute("aria-describedby"), "tip");
  btn.dispatchEvent({ type: "mouseleave", bubbles: false });
  assert.equal(doc.getElementById("tip"), null);
  assert.equal(btn.hasAttribute("aria-describedby"), false);
});

test("p12_21_a_tooltip_shows_on_focus_and_hides_on_blur", () => {
  const root = app();
  const btn = el("button", null, { type: "button" });
  root.appendChild(btn);
  U.tip(btn, () => "Dynamic text");
  btn.focus();
  assert.equal(doc.getElementById("tip").textContent, "Dynamic text");
  btn.dispatchEvent({ type: "blur", bubbles: false });
  assert.equal(doc.getElementById("tip"), null);
});

test("p12_21_a_node_that_is_not_a_control_gets_tabindex_0_for_its_tooltip", () => {
  const root = app();
  const span = el("span", null, null, "x");
  const link = el("a", null, { href: "#x" });
  root.append(span, link);
  U.tip(span, "t");
  U.tip(link, "t");
  assert.equal(span.getAttribute("tabindex"), "0");
  assert.equal(link.hasAttribute("tabindex"), false);
});

test("p12_23_escape_hides_a_tooltip_before_it_closes_a_menu", () => {
  const root = app();
  const { btn } = menu(root);
  U.showTip(btn, "t");
  press(doc.rootElement, "Escape");
  assert.equal(doc.getElementById("tip"), null);
  assert.ok(U.popoverOpen(), "the first Escape hides the tooltip only");
  press(doc.rootElement, "Escape");
  assert.equal(U.popoverOpen(), null);
});

test("p12_23_the_info_button_shows_its_text_on_hover_focus_and_press_and_hides_on_escape_or_a_press_elsewhere", () => {
  const root = app();
  const b = U.infoButton("rollout", "How many hosts run at one time.");
  root.appendChild(b);
  assert.equal(b.getAttribute("aria-label"), "Description of rollout");
  assert.equal(b.textContent, "i");
  b.dispatchEvent({ type: "mouseenter", bubbles: false });
  assert.equal(doc.getElementById("tip").textContent, "How many hosts run at one time.");
  b.dispatchEvent({ type: "mouseleave", bubbles: false });
  assert.equal(doc.getElementById("tip"), null);
  b.dispatchEvent({ type: "click" });
  assert.ok(doc.getElementById("tip"));
  b.dispatchEvent({ type: "click" });
  assert.equal(doc.getElementById("tip"), null);
  b.dispatchEvent({ type: "click" });
  press(doc.rootElement, "Escape");
  assert.equal(doc.getElementById("tip"), null);
  b.dispatchEvent({ type: "click" });
  const other = el("div");
  root.appendChild(other);
  other.dispatchEvent({ type: "mousedown", target: other, bubbles: true });
  assert.equal(doc.getElementById("tip"), null);
});

test("p12_26_the_theme_button_shows_its_tooltip_on_hover", async () => {
  const root = app();
  globalThis.__theme = { get: () => "dark", set() {} };
  const S = await import("../../../../web/js/state.js");
  S.initState({ runnerEnabled: true });
  const TH = await import("../../../../web/js/theme.js");
  const button = TH.themeButton();
  root.appendChild(button);
  button.dispatchEvent({ type: "mouseenter", bubbles: false });
  assert.equal(doc.getElementById("tip").textContent, "Theme: Dark");
  assert.equal(doc.getElementById("tip").getAttribute("role"), "tooltip");
});

test("p12_21_closeoverlays_closes_the_popover_the_popup_and_the_tooltip", () => {
  const root = app();
  const { btn } = menu(root);
  U.showTip(btn, "t");
  U.closeOverlays();
  assert.equal(U.popoverOpen(), null);
  assert.equal(doc.getElementById("tip"), null);
  modal(root);
  U.closeOverlays();
  assert.equal(U.modalOpen(), null);
});
