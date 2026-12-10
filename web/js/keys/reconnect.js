// The Reconnect dialog (11.12). After a reload the tab holds the channel of a live run but not the key. The dialog asks the key and
// the passphrase again. The unlocked key MUST have the fingerprint of the member `key` of the run: the key block refuses another key.

import { el } from "../kit.js";
import { closeModal, openModal } from "../ui.js";
import { errorToast } from "../toast.js";
import { mountKeyBlock } from "./key_block.js";

/**
 * Open the dialog for a run of this tab. `options.expectFp` is the fingerprint of the key of the run.
 * `options.resume(handle)` starts the loop with the unlocked key. It gives true when the loop started.
 */
export function openReconnectDialog(entry, options) {
  return new Promise((resolve) => {
    const body = el("div");
    body.appendChild(el("div", "kb__n2 muted", "This page stopped signing for the run. Give the key of the run again."));
    const host = el("div", "kb-host");
    body.appendChild(host);
    const block = mountKeyBlock(host, { hosts: entry.hosts, users: entry.users, needsVault: false, mode: "reconnect", fingerprint: options.expectFp });
    const ok = el("button", "btn btn--primary", { type: "button", id: "confirm-reconnect" }, "Reconnect");
    const cancel = el("button", "btn", { type: "button" }, "Cancel");
    const paint = () => (block.ready() ? ok.removeAttribute("aria-disabled") : ok.setAttribute("aria-disabled", "true"));
    block.onChange(paint);
    paint();
    cancel.addEventListener("click", () => {
      closeModal();
      resolve(false);
    });
    ok.addEventListener("click", async () => {
      if (ok.getAttribute("aria-disabled") === "true") return;
      ok.setAttribute("aria-disabled", "true");
      const result = await block.collect();
      try {
        await options.resume(result.approved.handle);
      } catch (error) {
        errorToast(error.message || "The page could not reconnect.");
        closeModal();
        resolve(false);
        return;
      }
      closeModal();
      resolve(true);
    });
    openModal("Reconnect", body, [cancel, ok], null);
  });
}
