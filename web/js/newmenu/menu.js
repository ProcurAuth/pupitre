// The New menu and its dialogs (12.15). The menu has four items: Host, Playbook, Inventory and Upload text files.
// The dialog has `Cancel` and `Create`. Enter in a field presses `Create`. The first field takes the focus.
// A name that exists is refused with `already_exists`: the dialog shows the error under the field and stays open.

import { ApiError, api } from "../api.js";
import { planFor, reportError } from "../errors.js";
import { refreshPair, getPair } from "../hostmenu/pair.js";
import { el, ico } from "../kit.js";
import { playbooksDir } from "../selector/model.js";
import { getTree, refreshTree } from "../selector/tree.js";
import { session } from "../session.js";
import { getState } from "../state.js";
import { toast } from "../toast.js";
import { closeModal, closePopover, openModal, popover } from "../ui.js";
import * as M from "./model.js";

// A refusal that the dialog shows under a field. `key` names the field.
class FormError extends Error {
  constructor(key, message) {
    super(message);
    this.key = key;
  }
}

// One row of the dialog: a label, a field and the place for the error under it.
function field(key, label, input) {
  const id = `nd-${key}`;
  input.id = id;
  const error = el("div", "bad", { role: "alert", "data-error-for": key });
  error.hidden = true;
  const row = el("div", "nd__f", el("label", "nd__l", { for: id }, label), input, error);
  return { key, input, error, row };
}

const textInput = (label) => el("input", "fi", { type: "text", "aria-label": label, spellcheck: "false", autocomplete: "off" });

// Open a dialog. `fields` are the rows. `submit()` does the work; it gives the paths that it wrote, or throws a FormError or an ApiError.
function dialog({ title, fields, opener, submit, primary }) {
  const body = el("div", "nd");
  for (const f of fields) body.appendChild(f.row);
  const byKey = new Map(fields.map((f) => [f.key, f]));
  const clearErrors = () => {
    for (const f of fields) {
      f.error.hidden = true;
      f.error.textContent = "";
      f.input.classList.remove("is-req");
    }
  };
  const show = (key, message) => {
    const f = byKey.get(key) || byKey.get(primary);
    f.error.hidden = false;
    f.error.textContent = message;
    f.input.classList.add("is-req");
  };
  for (const f of fields) {
    // The error stays until the user changes the field (12.24).
    const off = () => {
      f.error.hidden = true;
      f.error.textContent = "";
      f.input.classList.remove("is-req");
    };
    f.input.addEventListener("input", off);
    f.input.addEventListener("change", off);
  }
  let busy = false;
  const create = el("button", "btn btn--primary", { type: "button", id: "new-create" }, "Create");
  const cancel = el("button", "btn", { type: "button", id: "new-cancel" }, "Cancel");
  cancel.addEventListener("click", closeModal);
  async function press() {
    if (busy) return;
    busy = true;
    create.setAttribute("aria-disabled", "true");
    clearErrors();
    try {
      const paths = await submit();
      closeModal();
      toast(M.createdToast(paths));
      refreshTree().catch(() => {});
      refreshPair();
    } catch (error) {
      if (error instanceof FormError) {
        show(error.key, error.message);
        const f = byKey.get(error.key);
        if (f) f.input.focus();
      } else if (error instanceof ApiError) {
        const plan = planFor(error, {});
        if (error.code === "already_exists") show(primary, error.message || "The name exists already.");
        else if (error.code === "invalid_file" && Array.isArray(error.extra.errors)) show(primary, error.extra.errors.map((e) => e.message).join(" "));
        else if (plan.inline) show(primary, error.message);
        else reportError(error, {});
      } else {
        throw error;
      }
    } finally {
      busy = false;
      create.removeAttribute("aria-disabled");
    }
  }
  create.addEventListener("click", press);
  body.addEventListener("keydown", (event) => {
    if (event.key === "Enter" && event.target.tagName === "INPUT" && event.target.type !== "file") {
      event.preventDefault();
      press();
    }
  });
  return openModal(title, body, [cancel, create], opener);
}

// The inventory that the Host dialog writes to: the inventory of the pair, else the first inventory of the tree (the pages Rules and Volume
// have no pair).
function targetInventory() {
  const tree = getTree();
  const name = getState().inv;
  const items = tree ? tree.inventories : [];
  return items.find((i) => i.name === name) || items[0] || null;
}

function hostDialog(opener) {
  const inv = targetInventory();
  const groups = el("datalist", null, { id: "nd-groups" }, M.knownGroups(getPair() ? getPair().data.targeted : []).map((g) => el("option", null, { value: g })));
  const name = field("name", "Name", textInput("Name"));
  const group = field("group", "Group", textInput("Group"));
  group.input.setAttribute("list", "nd-groups");
  group.row.appendChild(groups);
  let hostAdded = false;
  dialog({
    title: "New host",
    fields: [name, group],
    opener,
    primary: "name",
    async submit() {
      if (!inv) throw new FormError("name", "The volume has no inventory.");
      const host = name.input.value.trim();
      const g = group.input.value.trim();
      const e1 = M.checkHostName(host);
      if (e1) throw new FormError("name", e1);
      const e2 = M.checkGroupName(g);
      if (e2) throw new FormError("group", e2);
      // Two requests: the host in a group of the hosts file (5.16), then its vars file (5.17). The form `host` has no `value` and no `expected` (5.16). A retry after the second failed skips the first.
      if (!hostAdded) {
        await api.patch("api/files", { target: { host: { group: g, name: host } } }, undefined, { query: { path: inv.hosts_file } });
        hostAdded = true;
      }
      const path = M.hostVarsPath(inv.hosts_file, host);
      await api.post("api/files", { files: [{ path, text: M.hostVarsText() }] });
      return [path];
    },
  });
}

function playbookDialog(opener) {
  const name = field("name", "Name", textInput("Name"));
  dialog({
    title: "New playbook",
    fields: [name],
    opener,
    primary: "name",
    async submit() {
      const typed = name.input.value.trim();
      const bad = M.checkSegments(typed);
      if (bad) throw new FormError("name", bad);
      // The folders of the volume come from the tree (5.9). The tree is read first when the page has no copy.
      const tree = getTree() || (await refreshTree());
      const path = M.playbookPath(playbooksDir(tree), typed);
      await api.post("api/files", { files: [{ path, text: M.playbookText(path) }] });
      return [path];
    },
  });
}

function inventoryDialog(opener) {
  const name = field("name", "Name", textInput("Name"));
  dialog({
    title: "New inventory",
    fields: [name],
    opener,
    primary: "name",
    async submit() {
      const typed = name.input.value.trim();
      const bad = M.checkInventoryName(typed);
      if (bad) throw new FormError("name", bad);
      const tree = getTree() || (await refreshTree());
      const path = M.inventoryPath(M.inventoriesDir(tree), typed);
      await api.post("api/files", { files: [{ path, text: M.hostsFileText() }] });
      return [path];
    },
  });
}

// The folders that the upload dialog suggests: the folders of the layout of 2.2 that the tree shows.
function folderSuggestions(tree) {
  if (!tree) return [];
  const inventories = M.inventoriesDir(tree);
  const out = [playbooksDir(tree), "templates"];
  for (const inv of tree.inventories) out.push(`${inventories}/${inv.name}`, `${inventories}/${inv.name}/group_vars`, `${inventories}/${inv.name}/host_vars`);
  return out;
}

async function readText(file) {
  const bytes = await file.arrayBuffer();
  try {
    return new TextDecoder("utf-8", { fatal: true }).decode(bytes);
  } catch (error) {
    throw new FormError("files", `${file.name}: the file is not a text file.`);
  }
}

function uploadDialog(opener) {
  const folder = field("folder", "Folder", textInput("Target folder"));
  const datalist = el("datalist", null, { id: "nd-folders" }, folderSuggestions(getTree()).map((f) => el("option", null, { value: f })));
  folder.input.setAttribute("list", "nd-folders");
  folder.row.appendChild(datalist);
  const chooser = el("input", "nd__file", { type: "file", multiple: true, accept: M.UPLOAD_EXTENSIONS.join(","), "aria-label": "Files" });
  const files = field("files", "Files", chooser);
  const names = el("div", "nd__names muted");
  files.row.insertBefore(names, files.error);
  chooser.addEventListener("change", () => {
    names.textContent = [...chooser.files].map((f) => f.name).join(", ");
  });
  dialog({
    title: "Upload text files",
    fields: [folder, files],
    opener,
    primary: "files",
    async submit() {
      const target = folder.input.value.trim().replace(/\/+$/, "");
      const badFolder = M.checkFolder(target);
      if (badFolder) throw new FormError("folder", badFolder);
      const chosen = [...chooser.files];
      if (!chosen.length) throw new FormError("files", "Choose at least one file.");
      const limit = session().limits.max_file_bytes;
      for (const f of chosen) {
        const bad = M.checkUploadFile(f.name, f.size, limit);
        if (bad) throw new FormError("files", bad);
      }
      const list = [];
      for (const f of chosen) list.push({ path: M.uploadPath(target, f.name), text: await readText(f) });
      await api.post("api/files", { files: list });
      return list.map((f) => f.path);
    },
  });
}

const ITEMS = [
  { label: "Host", icon: "h-plus", open: hostDialog },
  { label: "Playbook", icon: "i-file", open: playbookDialog },
  { label: "Inventory", icon: "h-folder", open: inventoryDialog },
  { label: "Upload text files", icon: "i-download", open: uploadDialog },
];

// Open the New menu under the button. The menu has no secret item and no key item (12.15).
export function openNewMenu(button) {
  if (!getTree()) refreshTree().catch(() => {});
  return popover(
    button,
    "menu v19-dd",
    (menu) => {
      for (const item of ITEMS) {
        const row = el("button", "menu__item", { type: "button", role: "menuitem" }, ico(item.icon), el("span", "menu__text", item.label));
        row.addEventListener("click", () => {
          closePopover();
          item.open(button);
        });
        menu.appendChild(row);
      }
    },
    { right: true },
  );
}
