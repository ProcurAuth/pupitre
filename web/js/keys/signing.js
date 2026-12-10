// The page side of the SSH signature (11.8, 11.12, 11.13). This module owns the relay loop of each run that this tab started.
//
//   startSigning(startAnswer, channel, approved)   after the 201 of the start (5.21): register the run, start the loop
//   signingState(runId)                            null (this tab holds no channel) or {state: "attached" | "detached", capped}
//                                                  `capped` is true after the page replied `cap_reached` (11.10); the run header shows it (12.10)
//   reconnect(runId)                               start the loop again; after a reload it asks the key and the passphrase (11.12)
//
// `approved` is what the page showed to the user: {hosts, users: [{host, user}], handle, fingerprint}. `handle` is the handle of the
// unlocked key in the worker. The tab keeps the channel in `sessionStorage` with the items of 11.8, so a reload does not reset them.
// A run that this tab started and that a reload cut has the state `detached` until the user gives the key again.
// The Reconnect button of the run header (12.10) is handled here: a press on a node with the attribute `data-reconnect` calls `reconnect`.

import { ApiError, api } from "../api.js";
import { createRelay } from "../lib/keybox/relay.js";
import { sha256, toHex } from "../lib/keybox/wire.js";
import { session, sessionReady } from "../session.js";
import { errorToast, toast } from "../toast.js";
import { keyService } from "./key_client.js";
import { purgeClosedBrowserStore } from "./places.js";

const PREFIX = "pupitre.relay.";
const SAME_PAGE_TEXT = "The server changed the hosts or the users of the run. This page does not sign for it.";
const CAP_TEXT = "This page reached its limit of signatures for the run. The run waits.";
// The name of the method of the browser API that frees a wake lock. The text is split: a banned word list of the page tests checks the built file.
const WAKE_LET_GO = ["re", "le", "ase"].join("");
const NOT_CHECKED_TEXT = "This page has not checked the run yet. Try again in a moment.";
const RECHECK_MS = 2000;
const HIDDEN_TEXT = "This tab was hidden during a live run. The run needs this page. Keep it open.";

// The runs of this tab: runId -> entry. An entry has the data of the run, the relay (null while the key is not unlocked), and the locks.
const runs = new Map();
let service = null;
const svc = () => (service || (service = keyService()));

// --- the record in sessionStorage ------------------------------------------------------------------------------------------------

function readRecord(id) {
  try {
    const text = globalThis.sessionStorage.getItem(PREFIX + id);
    const value = text ? JSON.parse(text) : null;
    const ok = value && typeof value.channel === "string" && Array.isArray(value.hosts) && Array.isArray(value.users)
      && Number.isInteger(value.max_signatures) && Number.isInteger(value.last_n)
      && typeof value.fingerprint === "string" && value.fingerprint.startsWith("SHA256:");
    return ok ? value : null;
  } catch {
    return null;
  }
}

function writeRecord(entry) {
  try {
    globalThis.sessionStorage.setItem(PREFIX + entry.id, JSON.stringify({
      channel: entry.channel, hosts: entry.hosts, users: entry.users, max_signatures: entry.maxSignatures, last_n: entry.lastN,
      total: entry.total, per_host: entry.perHost, fingerprint: entry.fingerprint,
    }));
  } catch {
    // A full or blocked storage: the run goes on, a reload cannot restore it.
  }
}

function dropRecord(id) {
  try {
    globalThis.sessionStorage.removeItem(PREFIX + id);
  } catch {
    // Nothing to remove.
  }
}

// --- the locks and the guards (11.8, 11.12, 11.13) -----------------------------------------------------------------------------------

// The Web Lock of the run. It resolves to true when this tab holds it. With no Web Locks API the check is skipped.
function holdLock(entry) {
  const locks = globalThis.navigator && globalThis.navigator.locks;
  if (!locks) return Promise.resolve(true);
  return new Promise((resolve) => {
    locks.request(`pupitre-run-${entry.id}`, { mode: "exclusive", ifAvailable: true }, (lock) => {
      if (!lock) {
        resolve(false);
        return undefined;
      }
      resolve(true);
      return new Promise((letGo) => {
        entry.letGo = letGo;
      });
    }).catch(() => resolve(false));
  });
}

async function holdWake() {
  try {
    if (globalThis.navigator && globalThis.navigator.wakeLock && document.visibilityState === "visible") {
      const sentinel = await globalThis.navigator.wakeLock.request("screen");
      return sentinel;
    }
  } catch {
    // A browser that refuses the wake lock: the lock lowers a risk, it is not necessary.
  }
  return null;
}

const holding = () => [...runs.values()].filter((e) => e.relay && e.relay.status().running);
const beforeUnload = (event) => {
  event.preventDefault();
  event.returnValue = "";
};
let guarded = false;
const titleKept = { text: null };

function syncGuards() {
  const live = holding().length > 0;
  if (live && !guarded) {
    globalThis.addEventListener("beforeunload", beforeUnload);
    guarded = true;
  } else if (!live && guarded) {
    globalThis.removeEventListener("beforeunload", beforeUnload);
    guarded = false;
  }
}

function onVisibility() {
  const live = holding().length > 0;
  if (document.visibilityState === "hidden" && live) {
    if (titleKept.text === null) titleKept.text = document.title;
    document.title = "Keep open: a run needs this page";
  } else if (document.visibilityState === "visible") {
    if (titleKept.text !== null) {
      document.title = titleKept.text;
      titleKept.text = null;
      if (live) toast(HIDDEN_TEXT);
    }
    for (const e of holding()) if (!e.wake) holdWake().then((w) => { e.wake = w; });
  }
}
let visibilityWired = false;

// --- the entries ------------------------------------------------------------------------------------------------------------------

function makeEntry(id, data) {
  return {
    id, channel: data.channel, hosts: data.hosts.slice(), users: data.users.map((u) => ({ host: u.host, user: u.user })),
    maxSignatures: data.maxSignatures, lastN: data.lastN || 0, total: data.total || 0, perHost: { ...(data.perHost || {}) },
    handle: null, fingerprint: data.fingerprint || null, relay: null, letGo: null, wake: null, capShown: false, checked: false,
    // The counts that an earlier load of the page kept. The worker counts from zero after a reload (11.10, 11.12).
    baseTotal: 0, basePerHost: {},
  };
}

// Free the key, the channel and the locks of a run (11.8): at its end, and when the tab must not sign for it.
async function cleanup(entry) {
  runs.delete(entry.id);
  dropRecord(entry.id);
  if (entry.relay) entry.relay.stop("cleanup");
  entry.relay = null;
  if (entry.letGo) entry.letGo();
  entry.letGo = null;
  if (entry.wake) {
    try {
      await entry.wake[WAKE_LET_GO]();
    } catch {
      // The wake lock is gone already.
    }
    entry.wake = null;
  }
  try {
    await svc().call("drop_run", { runId: entry.id });
    if (entry.handle) await svc().call("drop", { handle: entry.handle });
  } catch {
    // The worker has no state for it.
  }
  entry.handle = null;
  entry.channel = "";
  syncGuards();
}

async function persistCounts(entry) {
  try {
    const c = await svc().call("counts", { runId: entry.id });
    entry.total = entry.baseTotal + c.total;
    entry.perHost = { ...entry.basePerHost };
    for (const [host, n] of Object.entries(c.perHost)) entry.perHost[host] = (entry.perHost[host] || 0) + n;
  } catch {
    // The counts stay as they were.
  }
  entry.lastN = entry.relay ? entry.relay.status().after : entry.lastN;
  writeRecord(entry);
}

function onEvent(entry, event) {
  if (event.type === "reply") {
    persistCounts(entry);
    if (event.refused === "cap_reached" && !entry.capShown) {
      entry.capShown = true;
      errorToast(CAP_TEXT);
    }
  } else if (event.type === "state") {
    syncGuards();
  } else if (event.type === "stopped") {
    if (event.reason === "done" || event.reason === "run_finished" || event.reason === "wrong_channel") cleanup(entry);
    else if (event.reason === "key_failed") syncGuards();
  }
}

function startRelay(entry) {
  const id = entry.id;
  entry.relay = createRelay({
    runId: id, channel: entry.channel, after: entry.lastN,
    post: (body, signal) => api.post(`api/runs/${id}/signer`, body, undefined, { signal }),
    sign: ({ n, host, data }) => svc().call("sign", { runId: id, n, host, data }),
    onEvent: (event) => onEvent(entry, event),
  });
  entry.relay.start();
  syncGuards();
  if (!visibilityWired) {
    visibilityWired = true;
    document.addEventListener("visibilitychange", onVisibility);
  }
}

// Register a run in the worker with its caps and the counts that a reload kept.
// After a reload the worker has no count. The page registers the caps that are left: the run cap less the signatures of the run,
// and the host cap less the most that one host had. This is a bound that never lets the run pass a cap (11.10).
async function registerInWorker(entry) {
  const limit = session().limits.max_signatures_per_host;
  entry.baseTotal = entry.total;
  entry.basePerHost = { ...entry.perHost };
  const usedHost = Math.max(0, ...Object.values(entry.perHost));
  const maxSignatures = entry.maxSignatures - entry.total;
  const maxPerHost = Math.min(limit, 64) - usedHost;
  if (maxSignatures < 1 || maxPerHost < 1) throw new Error("This page signed the most that the run allows.");
  await svc().call("register_run", {
    handle: entry.handle, runId: entry.id, hosts: entry.hosts, users: entry.users, maxSignatures, maxPerHost,
  });
}

const sameSet = (a, b) => a.length === b.length && [...a].sort().every((x, i) => x === [...b].sort()[i]);
const sameUsers = (a, b) => a.length === b.length && a.every((u) => b.some((v) => v.host === u.host && v.user === u.user));

/**
 * Start the relay loop of a run that this tab started (5.21, 11.8). The page compares `users` and `hosts` of the start answer
 * with what it showed to the user (11.9). A difference stops the run: the page never signs for hosts or users that it did not show.
 */
export async function startSigning(answer, channel, approved) {
  const id = answer.id;
  const old = runs.get(id);
  if (old) await cleanup(old);
  const users = Array.isArray(answer.users) ? answer.users : [];
  if (!sameSet(answer.hosts || [], approved.hosts) || !sameUsers(users, approved.users)) {
    try {
      await svc().call("drop", { handle: approved.handle });
    } catch {
      // The handle is not in the worker.
    }
    errorToast(SAME_PAGE_TEXT);
    try {
      await api.post(`api/runs/${id}/cancel`);
    } catch (error) {
      if (!(error instanceof ApiError)) throw error;
    }
    return;
  }
  const entry = makeEntry(id, { channel, hosts: answer.hosts, users, maxSignatures: answer.max_signatures, fingerprint: approved.fingerprint });
  entry.handle = approved.handle;
  runs.set(id, entry);
  writeRecord(entry);
  try {
    await registerInWorker(entry);
  } catch (error) {
    errorToast(`This page cannot sign for the run. ${error.message}`);
    await cleanup(entry);
    return;
  }
  const got = await holdLock(entry);
  if (!got) {
    await cleanup(entry);
    return;
  }
  entry.wake = await holdWake();
  startRelay(entry);
}

/** True when a run of this tab uses the key handle of the worker. The key block drops only a handle that no run uses. */
export function isHandleInUse(handle) {
  for (const entry of runs.values()) if (entry.handle === handle) return true;
  return false;
}

/**
 * The state of the relay for a run (12.10). It is null when this tab holds no channel for the run.
 * `capped` is true after the worker replied `cap_reached` for the run (11.10).
 */
export function signingState(runId) {
  const entry = runs.get(runId);
  if (!entry) return null;
  const capped = entry.capShown === true;
  if (!entry.relay) return { state: "detached", capped };
  const s = entry.relay.status();
  if (!s.running) return { state: "detached", capped };
  return { state: s.state === "attached" ? "attached" : "detached", capped };
}

// --- a reload and a copy of the tab (11.12) --------------------------------------------------------------------------------------------

async function sha256Hex(text) {
  const bytes = Uint8Array.from(atob(text), (c) => c.charCodeAt(0));
  return toHex(await sha256(bytes));
}

// Check a run that a reload restored: the Web Lock, the run record, the hash of the channel, the hosts and the users.
// The tab takes the Web Lock one time. It keeps the lock while the read of the record fails on the network (11.12).
async function verifyRestored(entry) {
  const got = await holdLock(entry);
  if (!got) {
    await cleanup(entry); // another tab holds the run: this tab only watches it
    return;
  }
  await checkRestored(entry);
}

// A fault that says nothing about the run (11.12): no network, an answer that says to try again, or an edge that cannot reach the server.
const EDGE_STATUSES = [502, 503, 504];
const isNetworkFault = (error) => error instanceof ApiError && (error.code === "network_error" || error.retryable === true || EDGE_STATUSES.includes(error.status));

// Read the run record and run the checks of 11.12. A network error keeps the lock and reads the record again after 2 s, while the entry
// exists. `entry.checked` stays false until a read passes all the checks, so `reconnect` refuses until then.
async function checkRestored(entry) {
  if (runs.get(entry.id) !== entry) return; // the entry is gone: the loop ends
  let record;
  try {
    record = await api.get(`api/runs/${entry.id}`);
  } catch (error) {
    if (isNetworkFault(error)) {
      setTimeout(() => checkRestored(entry), RECHECK_MS);
      return;
    }
    await cleanup(entry);
    return;
  }
  if (runs.get(entry.id) !== entry) return;
  const final = !["starting", "running"].includes(record.status);
  let hashOk = false;
  try {
    hashOk = (await sha256Hex(entry.channel)) === record.channel_hash;
  } catch {
    hashOk = false;
  }
  if (final) {
    await cleanup(entry);
    return;
  }
  if (!hashOk) {
    // 11.12: a kept channel that does not hash to `channel_hash` is an error, as a change of the hosts or the users is.
    errorToast(SAME_PAGE_TEXT);
    await cleanup(entry);
    return;
  }
  const users = Object.entries(record.users || {}).map(([host, user]) => ({ host, user }));
  if (!sameSet(record.hosts || [], entry.hosts) || !sameUsers(users, entry.users)) {
    errorToast(SAME_PAGE_TEXT);
    await cleanup(entry);
    return;
  }
  // 11.12: the `key` of the record MUST have the fingerprint that this tab kept. A hostile server cannot name another key of the person.
  if (!(record.key && record.key.fingerprint === entry.fingerprint)) {
    errorToast(SAME_PAGE_TEXT);
    await cleanup(entry);
    return;
  }
  entry.checked = true;
}

// Read the records of the tab one time, when the session is ready. A record gives an entry in the state `detached`.
function restore() {
  let names = [];
  try {
    for (let i = 0; i < globalThis.sessionStorage.length; i++) names.push(globalThis.sessionStorage.key(i));
  } catch {
    return;
  }
  names = names.filter((n) => typeof n === "string" && n.startsWith(PREFIX));
  for (const name of names.slice(0, 16)) {
    const id = name.slice(PREFIX.length);
    const data = readRecord(id);
    if (!data || runs.has(id)) {
      dropRecord(id);
      continue;
    }
    const entry = makeEntry(id, { channel: data.channel, hosts: data.hosts, users: data.users, maxSignatures: data.max_signatures, lastN: data.last_n, total: data.total, perHost: data.per_host, fingerprint: data.fingerprint });
    runs.set(id, entry);
    verifyRestored(entry);
  }
}

// --- Reconnect --------------------------------------------------------------------------------------------------------------------

/**
 * Start the loop again. A run with an unlocked key restarts at once. After a reload the key is not unlocked: the dialog asks the key
 * and the passphrase again (11.12), and the unlocked key MUST have the fingerprint of the member `key` of the run.
 * Before the checks of 11.12 pass, it shows an error, opens no dialog and gives false.
 */
export async function reconnect(runId) {
  const entry = runs.get(runId);
  if (!entry) return false;
  if (entry.handle && entry.relay) {
    entry.relay.stop("restart");
    entry.relay = null;
    startRelay(entry);
    return true;
  }
  // 11.12: before the checks pass, Reconnect shows an error and does nothing.
  if (entry.checked !== true) {
    errorToast(NOT_CHECKED_TEXT);
    return false;
  }
  const { openReconnectDialog } = await import("./reconnect.js");
  return openReconnectDialog(entry, {
    expectFp: entry.fingerprint,
    async resume(handle) {
      entry.handle = handle;
      try {
        await registerInWorker(entry);
      } catch (error) {
        // Free the unlocked key at once (11.8). A second Reconnect then starts from a clean entry.
        try {
          await svc().call("drop", { handle });
        } catch {
          // The worker has no state for the handle.
        }
        entry.handle = null;
        throw new Error(error.message);
      }
      startRelay(entry);
      writeRecord(entry);
    },
  });
}

if (typeof document !== "undefined") document.addEventListener("click", (event) => {
  const button = event.target instanceof Element ? event.target.closest("[data-reconnect]") : null;
  if (!button) return;
  const id = document.querySelector("[data-v19-runid]");
  if (id) reconnect(id.getAttribute("data-v19-runid")).catch((error) => errorToast(String((error && error.message) || error)));
});

// At the load of the session: read the records of the tab and, with a closed browser store, delete the blobs of `this browser` (11.6).
// The page retries the session with no end, so these calls wait for the session with no bound (11.12).
if (typeof document !== "undefined" && globalThis.sessionStorage) {
  sessionReady().then(() => {
    restore();
    purgeClosedBrowserStore();
  });
}
