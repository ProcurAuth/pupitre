// The two storage places of the stored keys (11.6) and the list that merges them.
//
//   openPlaces()           {server, browser}: the places that the session opens
//   purgeClosedBrowserStore()   delete each blob of `this browser` when `runner.enabled` or `runner.browser_key_store` is false
//   listKeys()             {keys, serverDenied}: the merged list. A key is {name, type, place, fingerprint, public_key, created_at}
//   readBlob(key)          the blob of a listed key, as bytes
//   storeKey(place, item)  keep a new blob in a place
//   deleteKey(key)         delete a key of its place
//
// A place is `server` (the routes of 5.25) or `browser` (the IndexedDB of the page origin). The blob is the same in both (11.5).
// The page never keeps a blob in `localStorage` or in `sessionStorage`.

import { ApiError, api } from "../api.js";
import { readHeader } from "../lib/keybox/key_vault.js";
import { fromBase64, toBase64 } from "../lib/keybox/wire.js";
import { serverNow, session } from "../session.js";

/** The names of the two places, as the page shows them (11.6). */
export const PLACE_TEXT = Object.freeze({ browser: "this browser", server: "server (encrypted)" });
/** The value of `key.place` in the run request (5.21). */
export const PLACE_REQUEST = Object.freeze({ browser: "this browser", server: "server", page: "page" });
/** The most blobs in `this browser` (11.6, 7.10). */
export const BROWSER_MAX_KEYS = 64;

const DB_NAME = "pupitre-keys";
const STORE = "keys";

/** The open places of a session (11.6). With the runner off, no place is open (12.16). */
export function openPlaces(s = session()) {
  if (!s.runner || !s.runner.enabled || !s.keys) return { server: false, browser: false };
  return { server: s.keys.server_store === true, browser: s.keys.browser_store === true && typeof globalThis.indexedDB !== "undefined" };
}

// --- IndexedDB ------------------------------------------------------------------------------------------------------------------

function wrap(request) {
  return new Promise((resolve, reject) => {
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error || new Error("The browser store failed."));
  });
}

function openDb() {
  return new Promise((resolve, reject) => {
    if (typeof globalThis.indexedDB === "undefined") {
      reject(new Error("This browser has no store for keys."));
      return;
    }
    const request = globalThis.indexedDB.open(DB_NAME, 1);
    request.onupgradeneeded = () => {
      if (!request.result.objectStoreNames.contains(STORE)) request.result.createObjectStore(STORE, { keyPath: "name" });
    };
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error || new Error("The browser store failed."));
    request.onblocked = () => reject(new Error("The browser store is busy."));
  });
}

// Run one transaction. `work(store)` gives a request or a promise; the answer is its result after the transaction completes.
async function withStore(mode, work) {
  const db = await openDb();
  try {
    return await new Promise((resolve, reject) => {
      const tx = db.transaction(STORE, mode);
      let result;
      Promise.resolve(work(tx.objectStore(STORE))).then((value) => {
        result = value;
      }, reject);
      tx.oncomplete = () => resolve(result);
      tx.onerror = () => reject(tx.error || new Error("The browser store failed."));
      tx.onabort = () => reject(tx.error || new Error("The browser store failed."));
    });
  } finally {
    db.close();
  }
}

const allBrowserRecords = () => withStore("readonly", (store) => wrap(store.getAll()));

// --- the age and the purge ------------------------------------------------------------------------------------------------------

/** True when a blob is older than `keys.stored_max_age_s` (11.6). A blob with no valid header counts as old. */
export function tooOld(blob, s = session(), now = serverNow()) {
  try {
    const created = readHeader(blob).createdAt * 1000;
    return now - created > s.keys.stored_max_age_s * 1000;
  } catch {
    return true;
  }
}

/**
 * With `runner.enabled = false` or `runner.browser_key_store = false` the page keeps no blob (11.6). It deletes each blob of
 * `this browser` at once. It purges unless the runner is on and the session says that the browser store is open.
 * It gives the number of deleted blobs. An absent store is not an error.
 */
export async function purgeClosedBrowserStore(s = session()) {
  if (s.runner && s.runner.enabled && s.keys && s.keys.browser_store === true) return 0;
  if (typeof globalThis.indexedDB === "undefined") return 0;
  try {
    const records = await allBrowserRecords();
    await withStore("readwrite", (store) => Promise.all(records.map((r) => wrap(store.delete(r.name)))));
    return records.length;
  } catch {
    return 0;
  }
}

// --- the list -------------------------------------------------------------------------------------------------------------------

const byName = (a, b) => (a.name < b.name ? -1 : a.name > b.name ? 1 : 0);

/**
 * The merged list of the open places (11.6): the keys of `this browser`, then the keys of the server, each in name order.
 * It deletes an old blob of `this browser` and never lists it. A `forbidden` answer of the server gives `serverDenied` (11.7).
 */
export async function listKeys(s = session()) {
  const places = openPlaces(s);
  const keys = [];
  let serverDenied = false;
  if (places.browser) {
    let records = [];
    try {
      records = await allBrowserRecords();
    } catch {
      records = [];
    }
    for (const r of records.sort(byName)) {
      const blob = r.blob instanceof Uint8Array ? r.blob : new Uint8Array(r.blob || 0);
      if (tooOld(blob, s)) {
        try {
          await withStore("readwrite", (store) => wrap(store.delete(r.name)));
        } catch {
          // A blob that stays is never used: the next list deletes it again.
        }
        continue;
      }
      keys.push({ name: r.name, type: r.type, place: "browser", fingerprint: r.fingerprint, public_key: r.public_key, created_at: r.created_at });
    }
  } else {
    await purgeClosedBrowserStore(s);
  }
  if (places.server) {
    try {
      const answer = await api.get("api/keys");
      for (const k of (answer.items || []).slice().sort(byName)) {
        keys.push({ name: k.name, type: k.type, place: "server", fingerprint: k.fingerprint, public_key: k.public_key, created_at: k.created_at });
      }
    } catch (error) {
      if (!(error instanceof ApiError)) throw error;
      if (error.code === "forbidden") serverDenied = true;
      else if (error.code !== "not_found") throw error;
    }
  }
  return { keys, serverDenied };
}

/** The blob of a listed key, as bytes. */
export async function readBlob(key) {
  if (key.place === "server") {
    const answer = await api.get(`api/keys/${key.name}`);
    return fromBase64(answer.blob);
  }
  const record = await withStore("readonly", (store) => wrap(store.get(key.name)));
  if (!record) throw new Error("The stored key is not in this browser any more.");
  return record.blob instanceof Uint8Array ? record.blob : new Uint8Array(record.blob);
}

/** Keep a new blob in a place. `item` is `{name, type, public_key, fingerprint, blob}`. A name in use or a cap gives an Error with a message for the popup. */
export async function storeKey(place, item) {
  if (place === "server") {
    await api.put(`api/keys/${item.name}`, { type: item.type, public_key: item.public_key, fingerprint: item.fingerprint, blob: toBase64(item.blob) }, { "If-None-Match": "*" });
    return;
  }
  const records = await allBrowserRecords();
  if (records.some((r) => r.name === item.name)) throw new Error(`A key named ${item.name} is in this browser already.`);
  if (records.length >= BROWSER_MAX_KEYS) throw new Error(`This browser holds ${BROWSER_MAX_KEYS} keys. Delete one first.`);
  const created = readHeader(item.blob).createdAt;
  await withStore("readwrite", (store) => wrap(store.add({
    name: item.name, type: item.type, public_key: item.public_key, fingerprint: item.fingerprint, created_at: new Date(created * 1000).toISOString(), blob: item.blob.slice(),
  })));
}

/** Delete a listed key from its place. A key of `this browser` needs no action (11.7). */
export async function deleteKey(key) {
  if (key.place === "server") {
    await api.del(`api/keys/${key.name}`);
    return;
  }
  await withStore("readwrite", (store) => wrap(store.delete(key.name)));
}
