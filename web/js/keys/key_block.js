// The key block of the Check and Apply popup (11.3). It holds the key choice, the passphrase, the box `Store the key`, the place, and the
// vault password field. The private key and the passphrase never leave the page: the key worker opens the key (11.4).
//
//   const block = mountKeyBlock(node, {hosts, users, needsVault, mode})
//   block.ready()        true when the confirm button can start
//   block.onChange(fn)   call fn() after each change of the state of the block
//   block.collect()      open the key, seal the vault password, and give {request, channel, approved}
//
// `request` holds the members `key`, `channel_hash` and `sealed` of the run request (5.21). `channel` is the channel as base64: the page
// keeps it in `sessionStorage` (11.8). `approved` is {hosts, users, handle, fingerprint}: `startSigning` gets it with the start answer.
// `collect(body, {again: true})` makes the vault seal again with the key that is open already: the popup calls it after `seal_key_changed` (11.11).
// A refused input (a wrong passphrase, a store error, a seal error) shows its line in the block and the promise of `collect` stays
// pending: the popup stays open and the user changes the input. A later `collect` then starts a new try.
//
// The mode `reconnect` is for the Reconnect dialog (11.12). It asks the key and the passphrase only. `options.fingerprint` is the
// fingerprint of the key of the run: another key is refused. A fingerprint that is not a text `SHA256:...` refuses each key.

import { ApiError, api } from "../api.js";
import { el } from "../kit.js";
import { validKeyName } from "../lib/keybox/key_vault.js";
import { MIN_SECRET_BYTES, sealSecret, vaultPasswordBytes } from "../lib/keybox/seal.js";
import { MAX_KEY_TEXT_BYTES } from "../lib/keybox/openssh.js";
import { sha256, toBase64, toHex } from "../lib/keybox/wire.js";
import { currentModel } from "../run/model.js";
import { serverNow } from "../session.js";
import { tip } from "../ui.js";
import { KeyError, cryptoReady, keyPolicy, keyService } from "./key_client.js";
import { PLACE_REQUEST, PLACE_TEXT, listKeys, openPlaces, readBlob, storeKey } from "./places.js";
import { isHandleInUse } from "./signing.js";
import "./keys_dialog.js";

export const NO_RUN_KEY_TEXT = "This page does not know the key of the run. It cannot check the key.";
export const KEY_LINE = "The key never leaves this page in clear. This page signs. Keep it open until the run ends.";
export const VAULT_LINE = "Sent sealed to the runner for this run only. Never stored in clear.";
export const BADGE_TEXT = "Argon2id + AES-256-GCM";
export const BADGE_TIP = "The passphrase protects the stored key.";
export const PASS_TIP = "Stays in this page. Never sent to the server.";
export const HTTPS_LINE = "This page needs HTTPS to hold a key or a vault password. Open Pupitre over HTTPS.";
const NAME_HINT = "A name has 1 to 64 letters, digits, dots, dashes or underscores. It starts with a letter or a digit.";
const PASTE = "";

// A fingerprint of the run record has the form `SHA256:<base64>` (4.35). Another value gives no check, so the block refuses it.
const hasRunKeyId = (fp) => typeof fp === "string" && fp.startsWith("SHA256:");

const keyId = (k) => `${k.place}:${k.name}`;

export function mountKeyBlock(node, { hosts, users, needsVault, mode, fingerprint = null }) {
  const expectedFp = fingerprint;
  const reconnect = mode === "reconnect";
  const needKey = reconnect || (users && users.length > 0);
  const vaultWanted = !!needsVault && !reconnect;
  const places = openPlaces();
  const canStore = !reconnect && (places.server || places.browser);
  const secure = cryptoReady();
  const listeners = [];
  const st = {
    list: [], loading: needKey, sel: PASTE, text: "", fileName: "", inspect: null, inspectError: "", pass: "", store: false, name: "", place: places.browser ? "browser" : "server",
    vault: "", error: "", busy: false, last: null, token: 0,
  };

  const box = el("div", "kb");
  const selRow = el("div", "kb__r");
  const sel = el("select", "fi kb__s", { "aria-label": "SSH key" });
  selRow.appendChild(sel);
  const never = el("div", "kb__n2 muted kb__never", KEY_LINE);
  const paste = el("div", "kb__p");
  const ta = el("textarea", "fi kb__t", { rows: 3, placeholder: "Paste a key", "aria-label": "Key text", autocomplete: "off", autocapitalize: "off", spellcheck: "false" });
  const fileRow = el("div", "kb__r");
  const fileInput = el("input", null, { type: "file", hidden: true, tabIndex: -1 });
  const fileButton = el("button", "btn btn--sm", { type: "button" }, "Choose file");
  const fileName = el("span", "muted kb__fn");
  fileRow.append(fileButton, fileName, fileInput);
  const storeBox = el("label", "kb__c");
  const storeCheck = el("input", null, { type: "checkbox" });
  storeBox.append(storeCheck, el("span", null, "Store the key"));
  const nameInput = el("input", "fi kb__n", { type: "text", placeholder: "name", "aria-label": "Key name", autocomplete: "off", spellcheck: "false" });
  const placeRow = el("div", "kb__r kb__pl");
  const placeSelect = el("select", "fi kb__ps", { "aria-label": "Place of the key" });
  const placeOne = el("span", "muted kb__p1");
  placeRow.append(placeSelect, placeOne);
  const storeInfo = el("div", "kb__r kb__st");
  const badge = el("span", "st st--ok kb__b", BADGE_TEXT);
  tip(badge, BADGE_TIP);
  storeInfo.append(badge);
  const keyMsg = el("div", "bad kb__msg", { role: "alert" });
  paste.append(ta, fileRow, storeBox, nameInput, placeRow, storeInfo, keyMsg);

  const passWrap = el("div", "kb__f");
  const passLabel = el("label", null, { for: "key-pass" }, "Key passphrase");
  const passInput = el("input", "fi", { type: "password", autocomplete: "off", id: "key-pass", name: "pupitre-key-passphrase" });
  tip(passInput, PASS_TIP);
  passWrap.append(passLabel, passInput);

  const vaultWrap = el("div", "kb__f kb__v");
  const vaultInput = el("input", "fi", { type: "password", autocomplete: "off", id: "vault-pass", name: "pupitre-vault-password" });
  vaultWrap.append(el("label", null, { for: "vault-pass" }, "Vault password"), vaultInput, el("div", "kb__n2 muted kb__vn", VAULT_LINE));
  const vaultMsg = el("div", "bad kb__vm", { role: "alert" });
  const busy = el("div", "muted kb__busy", { role: "status" });
  const err = el("div", "bad kb__err", { role: "alert" });

  const httpsLine = el("div", "bad kb__https", { role: "alert" }, HTTPS_LINE);
  if (needKey) box.append(selRow, never, paste, passWrap);
  if (vaultWanted) box.append(vaultWrap, vaultMsg);
  box.append(busy, err);
  if (!secure && (needKey || vaultWanted)) box.prepend(httpsLine);
  node.appendChild(box);

  // --- the state to the nodes -------------------------------------------------------------------------------------------------

  const chosen = () => st.list.find((k) => keyId(k) === st.sel) || null;
  const pasting = () => needKey && !chosen();
  const hasPassphrase = () => (chosen() ? true : !!(st.inspect && st.inspect.hasPassphrase));
  const nameState = () => {
    if (!st.name) return "empty";
    if (!validKeyName(st.name)) return "invalid";
    if (st.list.some((k) => k.place === st.place && k.name === st.name)) return "used";
    return "ok";
  };
  // The 8-byte rule counts the bytes after the ASCII white space at the two ends is removed (11.11): one function, in seal.js.
  const vaultBytes = () => vaultPasswordBytes(st.vault);

  function setLine(node2, text) {
    node2.textContent = text || "";
    node2.hidden = !text;
  }

  function notify() {
    for (const fn of listeners) fn();
  }

  function paint() {
    const k = chosen();
    paste.hidden = !needKey || !!k;
    passWrap.hidden = !needKey || !(k ? true : hasPassphrase());
    const canBox = canStore && pasting() && !!st.inspect && hasPassphrase();
    storeBox.hidden = !canBox;
    const on = canBox && st.store;
    nameInput.hidden = !on;
    const both = places.browser && places.server;
    placeRow.hidden = !on;
    placeSelect.hidden = !both;
    placeOne.hidden = both;
    if (!both) placeOne.textContent = PLACE_TEXT[places.browser ? "browser" : "server"];
    storeInfo.hidden = !on;
    passInput.classList.toggle("is-req", !!st.error && /passphrase/i.test(st.error));
    setLine(keyMsg, pasting() ? st.inspectError : "");
    const ns = on ? nameState() : "ok";
    let line = st.error;
    if (!line && on && ns === "invalid") line = NAME_HINT;
    if (!line && on && ns === "used") line = `A key named ${st.name} is in ${PLACE_TEXT[st.place]} already.`;
    setLine(err, line);
    setLine(vaultMsg, vaultWanted && st.vault && vaultBytes() < MIN_SECRET_BYTES ? `A vault password has ${MIN_SECRET_BYTES} bytes or more.` : "");
    setLine(busy, st.busy ? "Opening the key. This can take a few seconds." : "");
    fileName.textContent = st.fileName;
    fileName.hidden = !st.fileName;
  }

  function fillSelect() {
    sel.textContent = "";
    const count = new Map();
    for (const k of st.list) count.set(k.name, (count.get(k.name) || 0) + 1);
    for (const k of st.list) {
      const label = count.get(k.name) > 1 ? `${k.name} (${PLACE_TEXT[k.place]})` : k.name;
      sel.appendChild(el("option", null, { value: keyId(k) }, label));
    }
    sel.appendChild(el("option", null, { value: PASTE }, "Paste or choose a key file"));
    sel.value = st.sel;
  }

  function fillPlaces() {
    placeSelect.textContent = "";
    if (places.browser) placeSelect.appendChild(el("option", null, { value: "browser" }, PLACE_TEXT.browser));
    if (places.server) placeSelect.appendChild(el("option", null, { value: "server" }, PLACE_TEXT.server));
    placeSelect.value = st.place;
  }

  // Drop the key that an earlier `collect` opened and the run did not take.
  function dropLast() {
    const last = st.last;
    st.last = null;
    if (last && last.handle && !isHandleInUse(last.handle)) keyService().call("drop", { handle: last.handle }).catch(() => {});
  }

  function changed({ keepKey = false } = {}) {
    st.error = "";
    if (!keepKey) dropLast();
    paint();
    notify();
  }

  // --- the inputs -------------------------------------------------------------------------------------------------------------

  let timer = 0;
  function inspectLater() {
    clearTimeout(timer);
    st.inspect = null;
    st.inspectError = "";
    const text = st.text;
    if (!text.trim()) return;
    const token = ++st.token;
    timer = setTimeout(async () => {
      let result = null;
      let message = "";
      try {
        result = await keyService().call("inspect", { text, policy: keyPolicy() });
      } catch (error) {
        message = error instanceof KeyError ? error.message : "This key is not valid.";
      }
      if (token !== st.token) return;
      st.inspect = result;
      st.inspectError = message;
      paint();
      notify();
    }, 120);
  }

  sel.addEventListener("change", () => {
    st.sel = sel.value;
    st.pass = "";
    passInput.value = "";
    st.store = false;
    storeCheck.checked = false;
    changed();
  });
  ta.addEventListener("input", () => {
    st.text = ta.value;
    st.fileName = "";
    fileInput.value = "";
    inspectLater();
    changed();
  });
  fileButton.addEventListener("click", () => fileInput.click());
  fileInput.addEventListener("change", async () => {
    const file = fileInput.files && fileInput.files[0];
    if (!file) return;
    if (file.size > MAX_KEY_TEXT_BYTES) {
      st.text = "";
      st.fileName = file.name;
      st.inspectError = "This file is too large for a key.";
      st.inspect = null;
      fileInput.value = "";
      changed();
      return;
    }
    const text = await file.text();
    fileInput.value = ""; // the page clears the file input after it reads it (11.2)
    ta.value = "";
    st.text = text;
    st.fileName = file.name;
    inspectLater();
    changed();
  });
  storeCheck.addEventListener("change", () => {
    st.store = storeCheck.checked;
    changed();
  });
  nameInput.addEventListener("input", () => {
    st.name = nameInput.value.trim();
    changed();
  });
  placeSelect.addEventListener("change", () => {
    st.place = placeSelect.value;
    changed();
  });
  passInput.addEventListener("input", () => {
    st.pass = passInput.value;
    changed();
  });
  vaultInput.addEventListener("input", () => {
    st.vault = vaultInput.value;
    changed({ keepKey: true });
  });

  // --- ready ------------------------------------------------------------------------------------------------------------------

  function ready() {
    if (st.busy) return false;
    if (!secure && (needKey || vaultWanted)) return false;
    if (needKey) {
      if (st.loading) return false;
      if (!st.last) {
        const k = chosen();
        if (k) {
          if (!st.pass) return false;
        } else {
          if (!st.text.trim() || !st.inspect || st.inspectError) return false;
          if (st.inspect.hasPassphrase && !st.pass) return false;
          if (st.store && st.inspect.hasPassphrase && nameState() !== "ok") return false;
        }
      }
    }
    if (vaultWanted && vaultBytes() < MIN_SECRET_BYTES) return false;
    if (st.error) return false;
    return true;
  }

  // --- collect ----------------------------------------------------------------------------------------------------------------

  const refuse = (message, { clearPass = false } = {}) => {
    st.busy = false;
    st.error = message;
    if (clearPass) {
      st.pass = "";
      passInput.value = "";
    }
    paint();
    notify();
    // The promise of `collect` stays pending: the popup stays open until the user changes the input.
    return new Promise(() => {});
  };

  // Open the chosen key. It gives {handle, type, publicKey, fingerprint, place}, or throws a message for the user.
  async function openKey() {
    const policy = keyPolicy();
    const k = chosen();
    if (k) {
      const blob = await readBlob(k);
      const out = await keyService().call("unlock", { source: "stored", blob, name: k.name, passphrase: st.pass, policy });
      return { ...out, place: PLACE_REQUEST[k.place], stored: null };
    }
    const wantStore = canStore && st.store && st.inspect && st.inspect.hasPassphrase;
    const message = { source: "file", text: st.text, passphrase: st.inspect.hasPassphrase ? st.pass : "", policy };
    if (wantStore) message.store = { name: st.name, createdAt: Math.floor(serverNow() / 1000) };
    const out = await keyService().call("unlock", message);
    return { ...out, place: PLACE_REQUEST.page, stored: wantStore ? { place: st.place, name: st.name } : null };
  }

  function bodyOf(body) {
    if (body) return body;
    const model = currentModel();
    return { inventory: model.inv, playbook: model.pb, mode, hosts, vars: model.requestVars() };
  }

  async function sealOf(body, request) {
    let sealKey;
    try {
      sealKey = await api.get("api/seal-key");
    } catch (error) {
      if (error instanceof ApiError) throw new Error(`${error.message} (${error.code})`);
      throw error;
    }
    const members = { hosts: body.hosts, inventory: body.inventory, mode: body.mode, playbook: body.playbook, vars: body.vars };
    if (request.key) members.key = request.key;
    if (request.channel_hash) members.channel_hash = request.channel_hash;
    try {
      return await sealSecret(st.vault, sealKey, members);
    } catch (error) {
      throw new Error(error.message);
    }
  }

  async function run(body, again) {
    st.error = "";
    st.busy = true;
    paint();
    notify();
    let key = null;
    let request = {};
    let channel;
    if (needKey) {
      if (again && st.last) {
        key = st.last;
        request = { ...st.last.request };
        channel = st.last.channel;
      } else {
        dropLast();
        // 11.12: a reconnect is checked against the key of the run. With no fingerprint to check, no key is opened.
        if (reconnect && !hasRunKeyId(expectedFp)) return refuse(NO_RUN_KEY_TEXT);
        try {
          key = await openKey();
        } catch (error) {
          const wrong = error instanceof KeyError && error.code === "wrong_passphrase";
          return refuse(error instanceof KeyError || error instanceof ApiError || error instanceof Error ? error.message : "The key did not open.", { clearPass: wrong });
        }
        if (reconnect && !(key.fingerprint === expectedFp)) {
          await keyService().call("drop", { handle: key.handle }).catch(() => {});
          return refuse("This key is not the key of the run.", { clearPass: true });
        }
        if (key.stored && key.blob) {
          try {
            await storeKey(key.stored.place, { name: key.stored.name, type: key.type, public_key: key.publicKey, fingerprint: key.fingerprint, blob: key.blob });
          } catch (error) {
            await keyService().call("drop", { handle: key.handle }).catch(() => {});
            let message = error.message;
            if (error instanceof ApiError && error.code === "invalid_key") message = (error.extra.errors || []).map((e) => e.message).join(" ") || message;
            return refuse(message);
          }
          const reread = await listKeys().catch(() => null);
          if (reread) st.list = reread.keys;
        }
        const bytes = globalThis.crypto.getRandomValues(new Uint8Array(32));
        channel = toBase64(bytes);
        request = { key: { type: key.type, public_key: key.publicKey, place: key.place }, channel_hash: toHex(await sha256(bytes)) };
        key.channel = channel;
        key.request = { ...request };
        st.last = key;
        ta.value = ""; // the page clears the key text after it reads it (11.2)
        st.text = "";
        st.pass = "";
        passInput.value = "";
        st.fileName = "";
      }
    }
    if (vaultWanted) {
      const b = bodyOf(body);
      try {
        request.sealed = await sealOf(b, request);
      } catch (error) {
        return refuse(error.message);
      }
    }
    st.busy = false;
    paint();
    const users2 = (users || []).map((u) => ({ host: u.host, user: u.user }));
    return { request, channel, approved: { hosts: (hosts || []).slice(), users: users2, handle: key ? key.handle : null, fingerprint: key ? key.fingerprint : null } };
  }

  // The key that the run took is not the business of the block any more: forget it, so that it is never dropped by the block.
  const block = {
    ready,
    onChange(fn) {
      if (typeof fn === "function") listeners.push(fn);
    },
    collect(body, options) {
      return run(body, !!(options && options.again));
    },
  };

  // The block drops an open key that no run took when its popup goes away.
  let attached = false;
  const watch = new MutationObserver(() => {
    if (box.isConnected) attached = true;
    else if (attached) {
      watch.disconnect();
      dropLast();
    }
  });
  watch.observe(document.body, { childList: true });

  // --- the first load of the list ---------------------------------------------------------------------------------------------

  fillPlaces();
  fillSelect();
  paint();
  if (needKey && secure) {
    listKeys().then(({ keys }) => {
      st.list = keys;
      st.sel = keys.length ? keyId(keys[0]) : PASTE;
      st.loading = false;
      fillSelect();
      paint();
      notify();
    }).catch((error) => {
      st.loading = false;
      st.error = error instanceof Error ? error.message : "The list of keys did not load.";
      fillSelect();
      paint();
      notify();
    });
  } else {
    st.loading = false;
  }
  return block;
}
