// The contract of the key module with the popups, the panel and the kebab menu (12.9, 12.10, 12.16): the functions exist and the module loads with no page.
import assert from "node:assert/strict";
import test from "node:test";
import { installDom } from "../f0/fakedom.mjs";

installDom();
const W = "../../../../web/js/";

test("p12_9_the_key_block_gives_mountKeyBlock", async () => {
  const mod = await import(W + "keys/key_block.js");
  assert.equal(typeof mod.mountKeyBlock, "function");
});

test("p12_10_the_signing_module_gives_startSigning_and_signingState", async () => {
  const mod = await import(W + "keys/signing.js");
  assert.equal(typeof mod.startSigning, "function");
  assert.equal(typeof mod.signingState, "function");
  assert.equal(mod.signingState("0193a1f2-7c4e-7d10-8a3b-5c2e9f0d1a42"), null);
});

test("p12_16_the_keys_dialog_registers_with_the_kebab_menu", async () => {
  const mod = await import(W + "keys/keys_dialog.js");
  assert.equal(typeof mod.openKeysDialog, "function");
});
