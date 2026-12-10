// Tests of web/js/kit.js (12.24): the kit builds elements with createElement, createElementNS and textContent, and has no HTML string path.
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { installDom } from "./fakedom.mjs";

installDom();
const { el, ico, ic, text, clear, SVG_NS } = await import("../../../../web/js/kit.js");

test("p12_24_el_sets_the_class_the_attributes_and_the_children", () => {
  const node = el("div", "a b", { title: "t", "data-x": "1", dataset: { fooBar: "2" } }, "text", el("span", "c"), null, false, 7);
  assert.equal(node.tagName, "DIV");
  assert.equal(node.className, "a b");
  assert.equal(node.getAttribute("title"), "t");
  assert.equal(node.getAttribute("data-x"), "1");
  assert.equal(node.getAttribute("data-foo-bar"), "2");
  assert.equal(node.textContent, "text7");
  assert.equal(node.children.length, 1);
});

test("p12_24_el_takes_a_text_or_a_node_in_place_of_the_attributes", () => {
  assert.equal(el("p", "x", "hello").textContent, "hello");
  const child = el("i");
  assert.equal(el("p", "x", child).children[0], child);
  assert.equal(el("p", null, ["a", ["b"]], "c").textContent, "abc");
});

test("p12_24_el_never_reads_a_text_as_html", () => {
  const node = el("div", null, null, "<img src=x onerror=alert(1)>");
  assert.equal(node.children.length, 0);
  assert.equal(node.textContent, "<img src=x onerror=alert(1)>");
  assert.equal(text(el("div"), "<b>x</b>").children.length, 0);
});

test("p12_24_el_refuses_the_attributes_that_the_csp_forbids", () => {
  assert.throws(() => el("div", null, { style: "color:red" }), /not allowed/);
  assert.throws(() => el("div", null, { onclick: "x()" }), /not allowed/);
  assert.throws(() => el("div", null, { onerror: "x()" }), /not allowed/);
  assert.throws(() => el("div", null, { "bad name": "x" }), /not valid/);
  assert.throws(() => el("div onclick=x", null), /not valid/);
});

test("p12_24_el_sets_properties_and_skips_empty_values", () => {
  const b = el("button", null, { disabled: true, hidden: false, title: null, type: "button", tabIndex: -1 });
  assert.equal(b.disabled, true);
  assert.equal(b.hidden, false);
  assert.equal(b.hasAttribute("title"), false);
  assert.equal(b.getAttribute("type"), "button");
  assert.equal(b.getAttribute("tabindex"), "-1");
  const flag = el("div", null, { "aria-hidden": true });
  assert.equal(flag.getAttribute("aria-hidden"), "");
});

test("p12_24_el_adds_listeners_with_the_on_object", () => {
  let n = 0;
  const b = el("button", null, { on: { click: () => (n += 1) } });
  b.dispatchEvent({ type: "click" });
  assert.equal(n, 1);
});

test("p12_24_ico_and_ic_make_svg_elements_that_use_the_sprite", () => {
  const a = ico("i-key");
  assert.equal(a.namespaceURI, SVG_NS);
  assert.equal(a.getAttribute("class"), "icon h-icon");
  assert.equal(a.getAttribute("aria-hidden"), "true");
  assert.equal(a.children[0].getAttribute("href"), "#i-key");
  assert.equal(a.children[0].namespaceURI, SVG_NS);
  assert.equal(ic("i-link").getAttribute("class"), "ic");
});

test("p12_24_text_and_clear_change_the_children", () => {
  const n = el("div", null, null, el("b"), el("i"));
  clear(n);
  assert.equal(n.childNodes.length, 0);
  assert.equal(text(n, 5).textContent, "5");
  assert.equal(text(n, null).textContent, "");
});

test("p12_24_the_source_of_the_kit_has_no_html_string_path", () => {
  const source = readFileSync(new URL("../../../../web/js/kit.js", import.meta.url), "utf8").replace(/\/\/.*$/gm, "");
  for (const word of ["innerHTML", "outerHTML", "insertAdjacentHTML", "document.write", "createContextualFragment", "DOMParser", "template"]) {
    assert.equal(source.includes(word), false, `kit.js uses ${word}`);
  }
});
