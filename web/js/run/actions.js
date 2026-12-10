// The buttons of the tab row that start and stop a run (12.5, 12.9, 12.10). The tab row (F2) builds the buttons and calls this module:
//
//   actionsState()        {live, why, missing}: `live` is the live LiveRun or null; `why` is the title that turns Check and Apply off, or "";
//                         `missing` is the name of the first Run variable that blocks a run, or null.
//   onActions(fn)         fn() after each change of that state; it gives a function that removes the listener.
//   pressRun(mode, node)  the press of Check or Apply: focus a missing variable, or open the popup, or start a Check at once.
//   hoverCheck(on)        the command preview shows the Check form while Check has the pointer or the focus (12.8).
//   stopRun()             the press of Stop (5.23).

import { currentModel } from "./model.js";
import { openRunPopup } from "./popup.js";

const hoverListeners = new Set();
let hovering = false;

export function actionsState() {
  const model = currentModel();
  const live = model.run && model.run.live ? model.run : null;
  return { live, why: model.whyOff(), missing: model.firstMissing() };
}

export function onActions(fn) {
  const model = currentModel();
  const off = model.on(fn);
  model.discover();
  if (!model.pair) model.refresh().catch(() => {});
  return off;
}

export function hoverCheck(on) {
  hovering = on;
  for (const fn of [...hoverListeners]) fn(on);
}
export const isHoverCheck = () => hovering;
export function onHoverCheck(fn) {
  hoverListeners.add(fn);
  return () => hoverListeners.delete(fn);
}

// Focus the field of a variable that blocks a run.
function focusMissing(name) {
  const field = document.querySelector(`#tab-panel [data-var="${CSS.escape(name)}"] .fld, #tab-panel [data-var="${CSS.escape(name)}"] .sw`);
  if (field) field.focus();
}

export function pressRun(mode, opener) {
  const model = currentModel();
  if (model.whyOff()) return;
  const missing = model.firstMissing();
  if (missing) {
    focusMissing(missing);
    return;
  }
  openRunPopup(mode, opener);
}

export async function stopRun() {
  const model = currentModel();
  if (model.run && model.run.live) await model.run.stop();
}
