// The dialog `Manage saved keys` of the kebab menu (11.7, 12.16). It lists the keys of the open places and deletes them.
// A row has the name, the type, the place and the button `Delete`. The dialog never shows a blob, a private value or a passphrase.
// This module calls `registerKeysDialog` of the kebab menu when it loads.

import { ApiError } from "../api.js";
import { reportError } from "../errors.js";
import { el } from "../kit.js";
import { registerKeysDialog } from "../kebab.js";
import { PLACE_TEXT, deleteKey, listKeys } from "./places.js";
import { closeModal, openModal } from "../ui.js";
import { errorToast } from "../toast.js";

export function openKeysDialog(opener) {
  const list = el("div", "kl", { role: "list" });
  const body = el("div", null, list);
  let keys = [];
  function fill() {
    list.textContent = "";
    if (!keys.length) list.appendChild(el("div", "none", "No keys"));
    for (const k of keys) {
      const row = el("div", "kl__r", { role: "listitem" });
      row.append(el("span", "mono", k.name), el("span", "muted", k.type), el("span", "muted kl__w", PLACE_TEXT[k.place]));
      const del = el("button", "btn btn--sm", { type: "button", "aria-label": `Delete ${k.name}` }, "Delete");
      del.addEventListener("click", async () => {
        del.disabled = true;
        try {
          await deleteKey(k);
          keys = keys.filter((x) => x !== k);
          fill();
        } catch (error) {
          del.disabled = false;
          if (error instanceof ApiError) reportError(error);
          else errorToast(error.message || "The key was not deleted.");
        }
      });
      row.appendChild(del);
      list.appendChild(row);
    }
  }
  fill();
  const close = el("button", "btn", { type: "button" }, "Close");
  close.addEventListener("click", closeModal);
  openModal("Keys", body, [close], opener);
  listKeys().then((answer) => {
    keys = answer.keys;
    fill();
  }).catch((error) => {
    if (error instanceof ApiError) reportError(error);
    else errorToast(error.message || "The list of keys did not load.");
  });
}

registerKeysDialog(openKeysDialog);
