// The session of the page (5.8): the facts that GET /api/session gives. The page reads them one time, at load.
// Until the answer comes, the page shows nothing and sends no write (12.1).

import { api, setSessionLoaded } from "./api.js";

let loaded = null;
let offset = 0;
let waiters = [];

const isObject = (v) => typeof v === "object" && v !== null && !Array.isArray(v);

// Check the members that the page uses. The server (5.8) gives each of them. A wrong member makes the page stop at load.
function validate(s) {
  if (!isObject(s)) throw new Error("session: the answer is not an object.");
  for (const key of ["version", "build", "profile", "mode", "now"]) {
    if (typeof s[key] !== "string") throw new Error(`session: the member ${key} is not a text.`);
  }
  if (!["volume", "postgres"].includes(s.profile)) throw new Error("session: the member profile is not volume or postgres.");
  if (!["open", "authzen"].includes(s.mode)) throw new Error("session: the member mode is not open or authzen.");
  if (typeof s.read_only !== "boolean") throw new Error("session: the member read_only is not a boolean.");
  if (Number.isNaN(Date.parse(s.now))) throw new Error("session: the member now is not a time.");
  if (!isObject(s.runner) || typeof s.runner.enabled !== "boolean") throw new Error("session: the member runner.enabled is not a boolean.");
  if (s.runner.enabled) {
    if (typeof s.runner.allow_apply !== "boolean") throw new Error("session: the member runner.allow_apply is not a boolean.");
    for (const key of ["max_hosts", "forks", "run_timeout_s", "ssh_sign_timeout_s", "signer_lost_grace_s"]) {
      if (!Number.isInteger(s.runner[key])) throw new Error(`session: the member runner.${key} is not an integer.`);
    }
    if (!isObject(s.keys)) throw new Error("session: the member keys is missing.");
  }
  if (!isObject(s.limits)) throw new Error("session: the member limits is missing.");
  return s;
}

function deepFreeze(value) {
  if (isObject(value) || Array.isArray(value)) {
    for (const child of Object.values(value)) deepFreeze(child);
    Object.freeze(value);
  }
  return value;
}

// Fetch the session. It runs one time: a second call gives the same object.
export async function loadSession(options) {
  if (loaded) return loaded;
  const answer = await api.get("api/session", undefined, undefined, options);
  loaded = deepFreeze(validate(answer));
  offset = Date.parse(loaded.now) - Date.now();
  setSessionLoaded(true);
  for (const wake of waiters.splice(0)) wake(loaded);
  return loaded;
}

// A promise of the loaded session. It waits with no bound: the page retries the load of the session until it works (12.1).
export function sessionReady() {
  return loaded ? Promise.resolve(loaded) : new Promise((resolve) => waiters.push(resolve));
}

// The session. It throws before loadSession has finished.
export function session() {
  if (!loaded) throw new Error("session: the session is not loaded.");
  return loaded;
}

// True when the store is read-only (5.8, 12.3): the page shows no control that writes a file. It throws before loadSession has finished.
export function readOnly() {
  return session().read_only === true;
}

// The time of the server, in ms since the epoch. The page computes the age of a run from it (12.12).
export function serverNow() {
  return Date.now() + offset;
}

// For the tests: forget the session.
export function resetSession() {
  loaded = null;
  offset = 0;
  waiters = [];
  setSessionLoaded(false);
}

// The id of the build of the static files, from the shell (5.28). It works before the session answers.
export function buildId() {
  const meta = document.querySelector('meta[name="pupitre-build"]');
  return meta ? meta.getAttribute("content") : "";
}

// The relative URL of a static file, for example assetUrl("icons.svg"). The <base> of the shell resolves it.
export function assetUrl(path) {
  return `static/${buildId()}/${path}`;
}
