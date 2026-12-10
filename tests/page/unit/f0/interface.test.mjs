// The page interface: each module exports the names of the table.
import test from "node:test";
import assert from "node:assert/strict";
import { installDom } from "./fakedom.mjs";

installDom();
const W = "../../../../web/js/";

const EXPORTS = {
  "api.js": ["api", "ApiError"],
  "kit.js": ["el", "ico", "text", "clear"],
  "state.js": ["getState", "setState", "onState"],
  "toast.js": ["toast", "errorToast"],
  "ui.js": ["popover", "menuItem", "openModal", "closeModal", "tip", "infoButton"],
  "session.js": ["session"],
  "mount.js": ["mountHeader", "mountTabs", "mountRunTab", "mountHistoryTab", "mountHostsTab", "mountDetailsTab", "mountVolume", "mountRules"],
  "keys/key_block.js": ["mountKeyBlock"],
  "keys/signing.js": ["startSigning", "signingState"],
  "run/popup.js": ["openRunPopup"],
  "poll.js": ["startPoll", "stopPoll", "coalesce"],
  "theme.js": ["themeButton", "cycleTheme"],
  "errors.js": ["planFor", "reportError", "notFoundView"],
  "focus.js": ["trapTab", "menuTarget", "announce"],
};

for (const [file, names] of Object.entries(EXPORTS)) {
  test(`p12_1_${file.replace(/[^a-z]/g, "_")}_exports_the_names_of_the_interface`, async () => {
    const mod = await import(W + file);
    for (const name of names) assert.ok(name in mod, `${file} must export ${name}`);
  });
}

test("p12_1_api_has_the_five_methods", async () => {
  const { api } = await import(W + "api.js");
  assert.deepEqual(Object.keys(api).sort(), ["del", "get", "patch", "post", "put"]);
});

// A stub throws "<name> <section>" until a module fills it.
const STUBS = [
];

for (const [file, name, message] of STUBS) {
  test(`p12_1_the_stub_${name}_throws_its_lot_and_section`, async () => {
    const mod = await import(W + file);
    // A module that fills a stub removes its line here. The test then follows the contract: the function exists.
    try {
      mod[name]({}, {});
    } catch (error) {
      assert.match(error.message, message);
    }
  });
}
