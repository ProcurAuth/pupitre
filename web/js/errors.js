// Errors in the page (12.20). `planFor` turns an error of the API into the action of the table of 12.20. `reportError` does the action.
// The page shows the message of the error and its code. It never shows a detail of the PDP (3.21).

import { LOCAL_CODES, isAbort, onNetwork } from "./api.js";
import { el } from "./kit.js";
import { errorToast } from "./toast.js";

export const OFFLINE_TEXT = "The server is not reachable.";

// The codes that show a toast and nothing else.
const TOAST_ONLY = new Set([
  "bad_request", "invalid_options_request", "uri_too_long", "headers_too_large", "unsupported_media_type", "method_not_allowed",
  "request_timeout", "payload_too_large", "precondition_required", "internal_error", "misdirected_request", "cross_site_request",
  "approval_cannot_wait", "apply_disabled", "unauthenticated", "read_only_store",
]);
// The codes that the owner of the screen shows in its own place (the lines of 12.9, the error under a field, the list under an editor).
const INLINE = new Set(["conflict", "already_exists", "host_busy", "runner_busy", "file_refused", "invalid_run_request", "invalid_key", "invalid_file"]);
const TRY_AGAIN = new Set(["server_busy", "pdp_unavailable", "store_unavailable", "runner_unavailable"]);

// A fixed text for a code whose body has no message (approval_cannot_wait has none, 5.4).
const FALLBACK = { approval_cannot_wait: "The action needs an approval, and Pupitre cannot wait for it." };

const withCode = (message, code) => `${message} (${code})`;

const messageOf = (error) => error.message || FALLBACK[error.code] || `The request failed with the status ${error.status}.`;

// The plan for an error:
//   toast      the text of the toast, or null
//   notFound   true: show the Not found view
//   inline     true: the owner of the screen shows the error in its place (no toast)
//   reload     true: read the run again (run_finished)
//   stopRelay  true: stop the relay loop and show the text of another page (wrong_channel)
//   sealAgain  true: seal again one time (seal_key_changed, first refusal)
//   readOnly   true: the field is read-only (edit_unsupported)
//   keepOpen   true: the popup stays open (ceiling_exceeded)
// `context.load` is true for a load. `context.secondRefusal` is true for the second seal_key_changed.
export function planFor(error, context = {}) {
  const plan = { code: error.code, toast: null, notFound: false, inline: false, reload: false, stopRelay: false, sealAgain: false, readOnly: false, keepOpen: false, toastLink: null };
  const code = error.code;
  const extra = error.extra || {};
  const message = messageOf(error);
  if (isAbort(error) || code === LOCAL_CODES.network) return plan; // the offline line shows the lost network
  if (TOAST_ONLY.has(code)) {
    plan.toast = withCode(message, code);
  } else if (code === "forbidden") {
    plan.toast = withCode(extra.action ? `${message} Action: ${extra.action}.` : message, code);
  } else if (code === "ceiling_exceeded") {
    plan.toast = withCode(`${message} Ceiling: ${extra.ceiling}. Limit: ${extra.limit}.`, code);
    plan.keepOpen = true;
  } else if (code === "wrong_channel") {
    plan.stopRelay = true;
  } else if (code === "not_found") {
    if (context.load) plan.notFound = true;
    else plan.toast = withCode(message, code);
  } else if (INLINE.has(code)) {
    plan.inline = true;
  } else if (code === "seal_key_changed") {
    if (context.secondRefusal) plan.toast = withCode(message, code);
    else plan.sealAgain = true;
  } else if (code === "run_finished") {
    plan.reload = true;
  } else if (code === "edit_unsupported") {
    plan.readOnly = true;
    plan.toast = withCode(`${message} Reason: ${extra.reason}.`, code);
    plan.toastLink = { text: "Open the file in Details" };
  } else if (code === "limit_exceeded" || code === "store_over_limit") {
    plan.toast = withCode(`${message} Limit: ${extra.limit}.`, code);
  } else if (code === "plan_failed") {
    plan.toast = withCode(`${message} Reason: ${extra.reason}.`, code);
  } else if (TRY_AGAIN.has(code)) {
    plan.toast = withCode(`${message} Try again.`, code);
  } else {
    plan.toast = withCode(message, code);
  }
  return plan;
}

// Do the plan: show the toast. The caller does the other parts (the Not found view, the field, the line of 12.9) from the plan.
// `options.link.onClick` gives the action of the toast link of edit_unsupported.
export function reportError(error, context = {}, options = {}) {
  const plan = planFor(error, context);
  if (plan.toast) {
    const link = plan.toastLink && options.link ? { ...plan.toastLink, ...options.link } : null;
    errorToast(plan.toast, link ? { link } : undefined);
  }
  return plan;
}

// --- the line at the top of the page ----------------------------------------------------------------------------------------------

let line = null;

// Show one line at the top of the page, or remove it with null. `role` is "alert" for an error, else "status".
export function setTopLine(text, role = "status") {
  if (text === null) {
    if (line) {
      line.remove();
      line = null;
    }
    return null;
  }
  if (!line) {
    line = el("div", "topline", { role });
    document.body.insertBefore(line, document.body.firstChild);
  }
  line.setAttribute("role", role);
  line.textContent = text;
  return line;
}

// The line `The server is not reachable.` shows while the network is lost and goes when an answer comes (12.20).
export function installOfflineLine() {
  return onNetwork((online) => {
    if (online) {
      if (line && line.textContent === OFFLINE_TEXT) setTopLine(null);
    } else {
      setTopLine(OFFLINE_TEXT);
    }
  });
}

// The Not found view (12.19): the line `Not found.` and a link to the root of the page. The header stays; the caller mounts it.
export function notFoundView() {
  return el("div", "nf", { "data-view": "not-found" }, el("div", "nf__text", "Not found."), el("a", "nf__link", { href: "./" }, "Back to the start"));
}
