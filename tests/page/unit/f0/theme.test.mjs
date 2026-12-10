// Tests of web/js/boot_theme.js and web/js/theme.js (12.26).
import test from "node:test";
import assert from "node:assert/strict";
import vm from "node:vm";
import { readFileSync } from "node:fs";
import { installDom } from "./fakedom.mjs";

const dom = installDom();
const BOOT = readFileSync(new URL("../../../../web/js/boot_theme.js", import.meta.url), "utf8");

// Run the boot script in its own context, with a fake window.
function boot({ search = "", stored = null, dark = false, blocked = false } = {}) {
  const attrs = new Map();
  const store = new Map(stored === null ? [] : [["pupitre.theme", stored]]);
  const media = { matches: dark, listeners: [], addEventListener(_t, fn) { this.listeners.push(fn); } };
  const winListeners = new Map();
  const events = [];
  const window = {
    location: { search },
    localStorage: {
      getItem: (k) => {
        if (blocked) throw new Error("blocked");
        return store.has(k) ? store.get(k) : null;
      },
      setItem: (k, v) => {
        if (blocked) throw new Error("blocked");
        store.set(k, v);
      },
    },
    matchMedia: () => media,
    addEventListener: (t, fn) => winListeners.set(t, fn),
  };
  const document = {
    documentElement: { setAttribute: (k, v) => attrs.set(k, v), getAttribute: (k) => attrs.get(k) ?? null },
    dispatchEvent: (e) => events.push(e.type),
  };
  vm.runInNewContext(BOOT, { window, document, Event: class { constructor(t) { this.type = t; } } });
  return { window, attrs, store, media, events, storage: (key) => winListeners.get("storage")({ key }) };
}

test("p12_26_the_default_choice_is_system_and_follows_the_system_theme", () => {
  let b = boot({ dark: true });
  assert.equal(b.attrs.get("data-theme-choice"), "system");
  assert.equal(b.attrs.get("data-theme"), "dark");
  b = boot({ dark: false });
  assert.equal(b.attrs.get("data-theme"), "light");
});

test("p12_26_a_stored_choice_sets_both_attributes_before_the_first_paint", () => {
  let b = boot({ stored: "light", dark: true });
  assert.equal(b.attrs.get("data-theme-choice"), "light");
  assert.equal(b.attrs.get("data-theme"), "light");
  b = boot({ stored: "dark", dark: false });
  assert.equal(b.attrs.get("data-theme"), "dark");
});

test("p12_26_a_stored_value_that_is_not_a_choice_gives_system", () => {
  const b = boot({ stored: "blue" });
  assert.equal(b.attrs.get("data-theme-choice"), "system");
});

test("p12_26_blocked_storage_gives_system", () => {
  const b = boot({ blocked: true });
  assert.equal(b.attrs.get("data-theme-choice"), "system");
  b.window.__theme.set("dark");
  assert.equal(b.attrs.get("data-theme-choice"), "dark");
  assert.equal(b.window.__theme.get(), "dark");
});

test("p12_26_system_follows_a_change_of_the_system_theme", () => {
  const b = boot({ dark: false });
  b.media.matches = true;
  b.media.listeners[0]();
  assert.equal(b.attrs.get("data-theme"), "dark");
});

test("p12_26_the_address_parameter_wins_for_this_load_and_stores_nothing", () => {
  const b = boot({ search: "?inv=p&theme=dark", stored: "light" });
  assert.equal(b.attrs.get("data-theme-choice"), "dark");
  assert.equal(b.attrs.get("data-theme"), "dark");
  assert.equal(b.window.__theme.get(), "dark");
  assert.equal(b.store.get("pupitre.theme"), "light");
  const s = boot({ search: "?theme=system", stored: "dark", dark: false });
  assert.equal(s.attrs.get("data-theme"), "light");
});

test("p12_26_an_address_parameter_that_is_not_a_choice_is_ignored_by_the_boot_script", () => {
  const b = boot({ search: "?theme=blue", stored: "light" });
  assert.equal(b.attrs.get("data-theme-choice"), "light");
});

test("p12_26_a_press_stores_the_choice_applies_it_and_sends_the_event", () => {
  const b = boot({ search: "?theme=dark" });
  b.window.__theme.set("light");
  assert.equal(b.store.get("pupitre.theme"), "light");
  assert.equal(b.attrs.get("data-theme"), "light");
  assert.deepEqual(b.events, ["pupitre-theme"]);
  assert.equal(b.window.__theme.get(), "light", "the address parameter stops to win");
});

test("p12_26_a_value_that_is_not_a_choice_changes_nothing", () => {
  const b = boot({ stored: "dark" });
  b.window.__theme.set("blue");
  assert.equal(b.window.__theme.get(), "dark");
  assert.deepEqual(b.events, []);
});

test("p12_26_a_storage_event_from_another_tab_updates_the_theme", () => {
  const b = boot({ stored: "light" });
  b.store.set("pupitre.theme", "dark");
  b.storage("pupitre.theme");
  assert.equal(b.attrs.get("data-theme"), "dark");
  assert.deepEqual(b.events, ["pupitre-theme"]);
  b.storage("other.key");
  assert.deepEqual(b.events, ["pupitre-theme"]);
});

// --- theme.js --------------------------------------------------------------------------------------------------------------------------------

const S = await import("../../../../web/js/state.js");
const TH = await import("../../../../web/js/theme.js");

function installBridge(initial = "system") {
  let choice = initial;
  const sets = [];
  globalThis.__theme = {
    get: () => choice,
    set: (v) => {
      choice = v;
      sets.push(v);
      dom.doc.dispatchEvent({ type: "pupitre-theme" });
    },
  };
  return sets;
}

test("p12_26_a_press_goes_to_the_next_choice_in_the_order_system_dark_light_system", () => {
  assert.equal(TH.nextChoice("system"), "dark");
  assert.equal(TH.nextChoice("dark"), "light");
  assert.equal(TH.nextChoice("light"), "system");
  assert.deepEqual([...TH.THEME_CHOICES], ["system", "dark", "light"]);
});

test("p12_26_the_tooltip_and_the_aria_label_are_theme_system_dark_or_light", () => {
  assert.equal(TH.themeLabel("system"), "Theme: System");
  assert.equal(TH.themeLabel("dark"), "Theme: Dark");
  assert.equal(TH.themeLabel("light"), "Theme: Light");
  assert.throws(() => TH.themeLabel("blue"), /not a choice/);
});

test("p12_26_the_button_is_one_icon_button_with_the_three_icons_and_a_label", () => {
  installBridge("system");
  S.initState({ runnerEnabled: true });
  const button = TH.themeButton();
  assert.equal(button.tagName, "BUTTON");
  assert.equal(button.getAttribute("type"), "button");
  assert.equal(button.getAttribute("id"), "theme-btn");
  assert.equal(button.getAttribute("aria-label"), "Theme: System");
  assert.equal(button.querySelectorAll(".theme-icon").length, 3);
  for (const c of ["system", "dark", "light"]) assert.equal(button.querySelectorAll(`.theme-icon--${c}`).length, 1);
  assert.equal(button.querySelectorAll("use")[0].getAttribute("href"), "#h-monitor");
  assert.equal(button.querySelectorAll("use")[1].getAttribute("href"), "#h-moon");
  assert.equal(button.querySelectorAll("use")[2].getAttribute("href"), "#h-sun");
});

test("p12_26_a_press_cycles_the_choice_and_the_label_follows", () => {
  const sets = installBridge("system");
  S.initState({ runnerEnabled: true });
  const button = TH.themeButton();
  button.dispatchEvent({ type: "click" });
  assert.equal(button.getAttribute("aria-label"), "Theme: Dark");
  button.dispatchEvent({ type: "click" });
  assert.equal(button.getAttribute("aria-label"), "Theme: Light");
  button.dispatchEvent({ type: "click" });
  assert.equal(button.getAttribute("aria-label"), "Theme: System");
  assert.deepEqual(sets, ["dark", "light", "system"]);
});

test("p12_26_a_change_in_another_tab_updates_the_label", () => {
  installBridge("system");
  S.initState({ runnerEnabled: true });
  const button = TH.themeButton();
  globalThis.__theme.set("light");
  assert.equal(button.getAttribute("aria-label"), "Theme: Light");
});

test("p12_26_a_press_after_a_load_with_the_theme_parameter_cycles_from_that_choice_and_drops_the_parameter", () => {
  installBridge("dark"); // the address says theme=dark
  dom.setLocation("/?inv=p&pb=a.yml&theme=dark");
  S.initState({ runnerEnabled: true });
  assert.equal(S.getState().theme, "dark");
  assert.equal(TH.cycleTheme(), "light");
  assert.equal(S.getState().theme, null);
  assert.equal(dom.loc.search, "?inv=p&pb=a.yml");
});

test("p12_26_the_choice_is_read_from_the_boot_script", () => {
  installBridge("light");
  assert.equal(TH.themeChoice(), "light");
  delete globalThis.__theme;
  assert.throws(() => TH.themeChoice(), /boot_theme/);
});
