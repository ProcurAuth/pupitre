// The card of the Run variables (12.6). One row for each variable of the pair (10.12). A key press changes the model and the preview.
// The change of a field writes the value (5.16). A switch writes at once.

import { el, ic } from "../kit.js";
import { reportError } from "../errors.js";
import { ApiError } from "../api.js";
import { readOnly } from "../session.js";
import { toast } from "../toast.js";
import { setState, stateHref } from "../state.js";
import { infoButton, tip } from "../ui.js";
import { hasMarker, isEmpty, parseValue, showValue } from "./model.js";
import { patchValue } from "./write.js";

const MARK_TEXT = (file) => `A host file also defines this value: ${file}. The run value wins for this run.`;

function nameCell(row, model) {
  const cell = el("div", "vr__n");
  let a;
  if (row.file) {
    const target = { path: row.file, line: row.line || 0 };
    a = el("a", "vr__a mono", { href: stateHref({ tab: "details", file: target }), title: "Open in Details" });
    a.appendChild(el("span", null, row.name));
    a.appendChild(ic("i-link"));
    a.addEventListener("click", (event) => {
      if (event.button || event.ctrlKey || event.metaKey || event.shiftKey) return;
      event.preventDefault();
      setState({ tab: "details", file: target });
    });
  } else {
    a = el("span", "vr__a vr__a--off mono");
    a.appendChild(el("span", null, row.name));
  }
  cell.appendChild(a);
  if (row.description) cell.appendChild(infoButton(row.name, row.description));
  if (row.host_mark) {
    const mark = el("span", "vr__m", { "data-host-mark": row.host_mark.host, role: "img", "aria-label": MARK_TEXT(row.host_mark.file) }, "-e");
    tip(mark, MARK_TEXT(row.host_mark.file));
    cell.appendChild(mark);
  }
  return cell;
}

// A field that failed: red edge, the text stays (12.6).
function failField(field, message) {
  field.classList.add("is-req");
  field.setAttribute("aria-invalid", "true");
  field.title = message;
}
function clearField(field) {
  field.classList.remove("is-req");
  field.removeAttribute("aria-invalid");
  field.removeAttribute("title");
}

// Write the value of a row. It gives true when the file holds the value. The target is the key path that the pair view gives (5.10, 10.14).
// The page makes no path itself.
// With a read-only store the field sets the page value only: the page sends no write and shows no toast (12.3, 12.6).
async function write(model, row, value, field, after) {
  if (readOnly()) return true;
  const path = row.file;
  try {
    await patchValue(path, { yaml: row.path }, value, model.known.get(row.name));
  } catch (error) {
    if (!(error instanceof ApiError)) throw error;
    const plan = reportError(error);
    if (plan.readOnly && field.tagName === "INPUT") field.readOnly = true;
    failField(field, error.message || "The value was not written.");
    after();
    return false;
  }
  clearField(field);
  model.wrote(row.name, value);
  toast(`written to ${path}`);
  after();
  return true;
}

// The row of one variable. `onInput` runs after each change of the typed value. `onWrite` runs after a write ends.
export function varRow(model, row, hooks) {
  const wrap = el("div", "vr", { "data-var": row.name });
  wrap.appendChild(nameCell(row, model));
  let field;
  let holder = null;
  const current = () => (model.typed.has(row.name) ? model.typed.get(row.name) : row.value);
  if (row.hidden) {
    field = el("input", "fld is-hid", { type: "text", "aria-label": row.name });
    field.value = "hidden";
    field.readOnly = true;
    holder = el("div", "fixw");
    holder.appendChild(field);
    if (row.file) {
      const lk = el("a", "lnk fixw__l", { href: stateHref({ tab: "details", file: { path: row.file, line: row.line || 0 } }), title: "Open the vault file in Details" }, "vault file");
      lk.addEventListener("click", (event) => {
        if (event.button || event.ctrlKey || event.metaKey || event.shiftKey) return;
        event.preventDefault();
        setState({ tab: "details", file: { path: row.file, line: row.line || 0 } });
      });
      holder.appendChild(lk);
    }
  } else if (row.read_only || !Array.isArray(row.path) || !row.file) {
    field = el("input", "fld", { type: "text", "aria-label": row.name });
    field.value = typeof row.value === "object" && row.value !== null && !Array.isArray(row.value) ? JSON.stringify(row.value) : showValue(row.type, row.value);
    field.readOnly = true;
    field.disabled = true;
    holder = el("div", "fixw");
    holder.appendChild(field);
  } else if (row.type === "boolean") {
    field = el("button", "sw", { type: "button", role: "switch", "aria-label": row.name });
    field.setAttribute("aria-checked", current() === true ? "true" : "false");
    field.addEventListener("click", async () => {
      const next = field.getAttribute("aria-checked") !== "true";
      field.setAttribute("aria-checked", next ? "true" : "false");
      model.setTyped(row.name, next, null);
      hooks.onInput(row);
      await write(model, row, next, field, () => hooks.onWrite(row));
    });
  } else {
    field = el("input", "fld", { type: "text", "aria-label": row.name, spellcheck: "false", autocomplete: "off" });
    field.value = showValue(row.type, current());
    if (isEmpty(current())) field.placeholder = "not set";
    if (row.required) {
      field.placeholder = "required";
      field.required = true;
      if (field.value.trim() === "") field.classList.add("is-req");
    }
    if (row.type === "integer") field.inputMode = "numeric";
    // Read the text of the field into the typed value. It gives false when the text is not valid.
    const take = () => {
      clearField(field);
      const parsed = parseValue(row.type, field.value);
      let error = parsed.error || null;
      if (!error && hasMarker(parsed.value)) error = "A value with a template marker is not permitted.";
      model.setTyped(row.name, error ? field.value : parsed.value, error);
      if (error) failField(field, error);
      else if (row.required) field.classList.toggle("is-req", field.value.trim() === "");
      return !error;
    };
    field.addEventListener("input", () => {
      take();
      hooks.onInput(row);
    });
    field.addEventListener("keydown", (event) => {
      if (event.key === "Enter") field.blur();
    });
    field.addEventListener("change", async () => {
      // A change always follows the text of the field, also when no input event came before it.
      const fresh = !model.typed.has(row.name);
      if (!take()) return;
      if (fresh) hooks.onInput(row);
      await write(model, row, model.typed.get(row.name), field, () => hooks.onWrite(row));
    });
  }
  wrap.appendChild(holder || field);
  return wrap;
}
