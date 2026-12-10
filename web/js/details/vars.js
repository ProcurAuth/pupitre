// The Variables view of the Details tab (12.14). It lists the variables of a vars file that the playbook uses, from `vars_view` of
// GET /api/files (5.14). With `Edit` on, each row has the button `Edit` and the view has the button `New variable`.

import { ApiError } from "../api.js";
import { reportError } from "../errors.js";
import { clear, el } from "../kit.js";
import { parseCell, readOnlyType, showCell } from "../hosts/model.js";
import { hasMarker } from "../run/model.js";
import { patchValue } from "../run/write.js";
import { toast } from "../toast.js";
import { layerWord } from "./model.js";
import { pastille } from "./tips.js";

const NAME = /^[A-Za-z_][A-Za-z0-9_]*$/;

export const validName = (text) => NAME.test(text);

// `file` is the answer of GET /api/files with `vars_view`. `edit` tells if the Edit mode is on. `open(path, line)` opens a file.
// `after()` runs after a write.
export function createVarsView(file, edit, open, after) {
  const view = file.vars_view;
  const box = el("div", "v19-vv", { "data-v19-vars": file.path });
  const items = view.items;
  const head = el("div", "v19-vv__h");
  head.appendChild(el("span", "v19-vv__t", `${items.length} ${items.length === 1 ? "variable" : "variables"}`));
  head.appendChild(el("span", "muted", `used by this playbook \u00b7 seen from ${view.host}`));
  box.appendChild(head);
  const table = el("div", "v19-vv__tb", { role: "table", "aria-label": `Variables of ${file.path}` });
  const slot = el("div", "v19-vv__slot");

  for (const item of items) {
    const row = el("div", "v19-vv__r", { role: "row", "data-v19-var": item.name });
    const key = el("div", "v19-vv__k mono", { title: item.name }, item.name);
    const value = el("div", "v19-vv__v mono", item.hidden ? "hidden" : showCell(item.type, item.value));
    const status = el("div", "v19-vv__s");
    const actions = el("div", "v19-vv__a");
    if (item.wins) {
      status.append(pastille("wins", "ok", `This definition wins for ${view.host}.`), el("span", "muted", layerWord(item.layer, file.path)));
    } else {
      const by = item.shadowed_by;
      status.appendChild(pastille("shadowed", "warn", `A stronger definition hides this one for ${view.host}.`));
      const text = el("span", "v19-vv__by");
      text.appendChild(document.createTextNode("by "));
      const link = el("button", "v19-flink mono", { type: "button" }, `${by.file}:${by.line}`);
      link.addEventListener("click", () => open(by.file, by.line));
      text.append(link, el("span", "muted", ` (${layerWord(by.layer, by.file)})`));
      status.appendChild(text);
    }
    // A secret and a value of the type `float` are read-only (12.14). So are the types that have no typed field (12.13).
    if (edit && !item.hidden && !readOnlyType(item.type)) {
      const button = el("button", "btn btn--sm", { type: "button", "data-v19-edit-var": item.name }, "Edit");
      button.addEventListener("click", () => editRow(item, value));
      actions.appendChild(button);
    }
    row.append(key, value, status, actions);
    table.appendChild(row);
  }
  if (!items.length) table.appendChild(el("div", "pk-empty", "This file defines no variable that the playbook uses."));
  box.append(table, slot);

  // The write goes to the file where the variable wins, or to the file that shadows it (10.14).
  function editRow(item, valueNode) {
    const target = item.wins ? file.path : item.shadowed_by.file;
    clear(valueNode);
    const input = el("input", "input mono", { "aria-label": `Value of ${item.name}`, "data-v19-var-input": "", spellcheck: "false" });
    input.value = showCell(item.type, item.value);
    valueNode.appendChild(input);
    input.focus();
    let done = false;
    const finish = (changed) => {
      if (done) return;
      done = true;
      if (!changed) after();
    };
    async function commit() {
      if (done) return;
      const parsed = parseCell(item.type, input.value);
      let error = parsed.error || null;
      if (!error && hasMarker(parsed.value)) error = "A value with a template marker is not permitted.";
      if (error) {
        input.classList.add("is-req");
        input.title = error;
        done = false;
        return;
      }
      if (showCell(item.type, parsed.value) === showCell(item.type, item.value)) {
        finish(false);
        return;
      }
      done = true;
      try {
        await patchValue(target, { yaml: [item.name] }, parsed.value, item.wins ? item.value : undefined);
      } catch (err) {
        if (!(err instanceof ApiError)) throw err;
        reportError(err);
        after();
        return;
      }
      toast(`written to ${target}`);
      after();
    }
    input.addEventListener("change", commit);
    input.addEventListener("blur", commit);
    input.addEventListener("keydown", (e) => {
      if (e.key === "Enter") input.blur();
      else if (e.key === "Escape") {
        done = true;
        after();
      }
    });
  }

  if (edit) {
    const button = el("button", "btn btn--sm", { type: "button", "data-v19-newvar-details": "" }, "New variable");
    button.addEventListener("click", () => {
      clear(slot);
      const q = el("div", "v19-nv");
      const name = el("input", "input mono", { placeholder: "name", "aria-label": "Variable name", spellcheck: "false" });
      const value = el("input", "input mono", { placeholder: "value", "aria-label": "Variable value", spellcheck: "false" });
      q.append(name, value, el("div", "v19-wr", `Writes ${file.path}`));
      slot.appendChild(q);
      name.focus();
      const check = () => {
        const badName = !validName(name.value.trim());
        const badValue = value.value === "" || hasMarker(value.value);
        name.classList.toggle("is-req", badName && name.value !== "");
        value.classList.toggle("is-req", badValue && value.value !== "");
        return !badName && !badValue;
      };
      name.addEventListener("input", check);
      value.addEventListener("input", check);
      value.addEventListener("keydown", (e) => {
        if (e.key === "Enter") value.blur();
      });
      value.addEventListener("change", async () => {
        if (!check()) {
          if (value.value === "") value.classList.add("is-req");
          if (!validName(name.value.trim())) name.classList.add("is-req");
          return;
        }
        const n = name.value.trim();
        try {
          await patchValue(file.path, { yaml: [n] }, value.value, undefined);
        } catch (err) {
          if (!(err instanceof ApiError)) throw err;
          reportError(err);
          return;
        }
        toast(`written to ${file.path}`);
        after();
      });
    });
    box.appendChild(button);
  }
  return box;
}
