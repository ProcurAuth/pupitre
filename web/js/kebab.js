// The kebab menu (12.16). The button has the label `More actions`. The menu has these items: `Rules`, `Volume` and `Manage saved keys`.
// `Manage saved keys` is absent when no key place is open (11.6) or when the runner is off (12.5).

import { el, ico } from "./kit.js";
import { session } from "./session.js";
import { setState } from "./state.js";
import { closePopover, popover } from "./ui.js";

// The dialog of 11.7 belongs to the key module (`keys/keys_dialog.js`). It calls registerKeysDialog(open) when it loads; `open(opener)` opens the dialog.
let keysDialog = null;
export function registerKeysDialog(open) {
  keysDialog = open;
}

// The items of the menu for a session (5.8). A key place is open when `keys.server_store` or `keys.browser_store` is true (11.6).
export function kebabItems(s) {
  const items = [
    { id: "rules", label: "Rules", icon: "i-file" },
    { id: "volume", label: "Volume", icon: "h-folder" },
  ];
  if (s.runner.enabled && s.keys && (s.keys.server_store || s.keys.browser_store)) items.push({ id: "keys", label: "Manage saved keys", icon: "i-key" });
  return items;
}

function run(id, button) {
  if (id === "rules" || id === "volume") {
    // A press adds one entry to the history, so Back returns (12.19).
    setState({ page: id }, { push: true });
  } else if (keysDialog) {
    keysDialog(button);
  } else {
    throw new Error("F5 11.7");
  }
}

// Open the menu under the button.
export function openKebab(button) {
  return popover(
    button,
    "menu v19-dd",
    (menu) => {
      for (const item of kebabItems(session())) {
        const row = el("button", "menu__item", { type: "button", role: "menuitem", "data-item": item.id }, ico(item.icon), el("span", "menu__text", item.label));
        row.addEventListener("click", () => {
          closePopover();
          run(item.id, button);
        });
        menu.appendChild(row);
      }
    },
    { right: true },
  );
}
