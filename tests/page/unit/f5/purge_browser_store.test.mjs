// The purge of the browser store (11.6): with `runner.enabled = false` or `runner.browser_key_store = false` the page keeps no blob.
import assert from "node:assert/strict";
import test from "node:test";
import { installDom } from "../f0/fakedom.mjs";

installDom();
const { purgeClosedBrowserStore } = await import("../../../../web/js/keys/places.js");

// A small IndexedDB: one store of records with a `name`. It has only the calls that `places.js` makes.
function fakeIndexedDB(names) {
  const data = new Map(names.map((name) => [name, { name }]));
  const request = (result) => {
    const r = { result };
    queueMicrotask(() => r.onsuccess && r.onsuccess());
    return r;
  };
  const db = {
    objectStoreNames: { contains: () => true },
    close() {},
    transaction() {
      const tx = { objectStore: () => ({ getAll: () => request([...data.values()]), delete: (name) => request(data.delete(name)) }) };
      setTimeout(() => tx.oncomplete && tx.oncomplete(), 0);
      return tx;
    },
  };
  return { names: () => [...data.keys()].sort(), api: { open: () => request(db) } };
}

const session = (runner, keys) => ({ runner, keys });

async function purge(s, names) {
  const idb = fakeIndexedDB(names);
  globalThis.indexedDB = idb.api;
  try {
    const count = await purgeClosedBrowserStore(s);
    return { count, left: idb.names() };
  } finally {
    delete globalThis.indexedDB;
  }
}

test("p11_6_the_purge_deletes_each_blob_when_the_runner_is_off", async () => {
  const out = await purge(session({ enabled: false }), ["a", "b"]);
  assert.deepEqual(out, { count: 2, left: [] });
});

test("p11_6_the_purge_deletes_each_blob_when_the_session_has_no_runner_member", async () => {
  const out = await purge({}, ["a"]);
  assert.deepEqual(out, { count: 1, left: [] });
});

test("p11_6_the_purge_deletes_each_blob_when_the_browser_store_is_closed", async () => {
  const out = await purge(session({ enabled: true }, { browser_store: false }), ["a", "b"]);
  assert.deepEqual(out, { count: 2, left: [] });
});

test("p11_6_the_purge_keeps_the_blobs_when_the_runner_is_on_and_the_browser_store_is_open", async () => {
  const out = await purge(session({ enabled: true }, { browser_store: true }), ["a", "b"]);
  assert.deepEqual(out, { count: 0, left: ["a", "b"] });
});
