// The run panel of the Run tab (12.8, 12.10). Idle, it shows the command preview. With a run, it shows the run header and the terminal.
//
//   const panel = createPanel(node)
//   panel.idle({text, pairKey})    the command of the next press
//   panel.run(live, model)         the run that the page shows (a LiveRun of run/live.js)
//   panel.destroy()

import { el } from "../kit.js";
import { toast } from "../toast.js";
import { getState, setState, stateHref } from "../state.js";
import { serverNow, session } from "../session.js";
import { createPreview } from "../command/preview.js";
import { createTerminal } from "../terminal/view.js";
import { signingState } from "../keys/signing.js";
import { isLive } from "./live.js";

const WORD = { starting: "Starting", running: "Running", passed: "Passed", canceled: "Stopped", lost: "Lost" };
const TONE = { starting: "run", running: "run", passed: "ok", failed: "bad", canceled: "warn", lost: "bad" };

const BAD = new Set(["failed", "unreachable"]);

// The word of the status (12.10). `record` is the run record (5.19).
export function statusWord(record) {
  if (record.status === "failed") {
    const hosts = (record.counts || []).filter((c) => BAD.has(c.state)).map((c) => c.host);
    return hosts.length ? `Failed on ${hosts.join(", ")}` : "Failed";
  }
  if (record.status === "canceled" && record.reason === "signer_lost") return "Stopped: page lost";
  return WORD[record.status] || record.status;
}

const pad = (n) => String(n).padStart(2, "0");
export function utcText(iso) {
  const t = new Date(iso);
  return `${t.getUTCFullYear()}-${pad(t.getUTCMonth() + 1)}-${pad(t.getUTCDate())} ${pad(t.getUTCHours())}:${pad(t.getUTCMinutes())} UTC`;
}

// A duration in seconds as `3m 04s` (12.12).
export function durationText(seconds) {
  const s = Math.max(0, Math.floor(seconds));
  return `${Math.floor(s / 60)}m ${pad(s % 60)}s`;
}

const elapsed = (record) => {
  const from = Date.parse(record.started_at || record.created_at);
  const to = record.finished_at ? Date.parse(record.finished_at) : serverNow();
  return (to - from) / 1000;
};

function copyText(text, message) {
  try {
    if (navigator.clipboard) navigator.clipboard.writeText(text).catch(() => {});
  } catch (error) {
    // A browser without a clipboard shows the toast and copies nothing.
  }
  toast(message);
}

// The state of the relay of a run for this page (F5 gives it). A page that does not hold the channel has no state.
function relayOf(id) {
  try {
    return signingState(id) || null;
  } catch (error) {
    return null;
  }
}

// True when the page that holds the channel must show the red band (12.10): this page does not poll (for example after a reload,
// before the key is given again), or the run answer has the relay state `detached`.
export function signerLost(relay, record) {
  if (!relay) return false;
  return relay.state === "detached" || (!!record.relay && record.relay.state === "detached");
}

export function createPanel(node) {
  const root = el("div", "rp19 is-idle");
  node.appendChild(root);
  let preview = null;
  let shown = null; // { live, off, term, head, body }

  function dropRun() {
    if (!shown) return;
    shown.off();
    shown.term.destroy();
    shown = null;
  }

  function header(live) {
    const r = live.record;
    const box = el("div", "rp19__h");
    if (!r) return box;
    const head = el("div", "v18-rh");
    const tone = TONE[r.status] || "neutral";
    head.appendChild(el("span", `badge pk-pastille badge--${tone}`, r.mode === "apply" ? "Apply" : "Check"));
    if (r.status === "failed") {
      const link = el("button", `v19-rh__s is-${tone} v19-rs-link`, { type: "button", title: "Go to the failure in the terminal", "data-v19-faillink": "" }, statusWord(r));
      link.addEventListener("click", () => {
        setState({ thost: null });
        if (shown) shown.term.jumpToFatal();
      });
      head.appendChild(link);
    } else head.appendChild(el("span", `v19-rh__s is-${tone}`, statusWord(r)));
    const relay = relayOf(r.id);
    const lost = isLive(r.status) && signerLost(relay, r);
    if (isLive(r.status) && relay && !lost) {
      // One fixed text (12.10). After a cap of 11.10 the dot is red and the text names the cap.
      const capped = relay.capped === true;
      const sg = el("span", "sg", { "data-signer": capped ? "cap" : "ok" });
      sg.append(el("span", capped ? "dot dot--bad" : "dot dot--ok"), el("span", null, capped ? "Signing stopped: a cap is reached" : "Signing from this page"));
      head.appendChild(sg);
    }
    head.appendChild(el("span", "spacer"));
    head.appendChild(el("span", "v18-rh__t num", { "data-clock": r.id }, durationText(elapsed(r))));
    box.appendChild(head);
    const rid = el("div", "v19-rid", { "data-v19-runid": r.id });
    rid.append(el("span", "mono v19-rid__id", `Run ${r.id}`), el("span", "muted", utcText(r.created_at)));
    const link = el("button", "btn btn--sm", { type: "button" }, "Copy link");
    link.addEventListener("click", () => copyText(`${globalThis.location.origin}${stateHref({ run: r.id })}`, "link copied"));
    const copyId = el("button", "btn btn--sm", { type: "button" }, "Copy run id");
    copyId.addEventListener("click", () => copyText(r.id, "run id copied"));
    rid.append(link, copyId);
    box.appendChild(rid);
    if (isLive(r.status)) {
      const limit = session().runner.run_timeout_s;
      const lim = el("div", "v19-tlim", { "data-v19-limit-time": "" });
      lim.appendChild(document.createTextNode(`Time limit ${durationText(limit).replace(/^0m /, "")} \u00b7 `));
      lim.appendChild(el("span", "num", { "data-clock": r.id }, durationText(elapsed(r))));
      lim.appendChild(document.createTextNode(" used"));
      box.appendChild(lim);
      if (lost) {
        const band = el("div", "sgband", { role: "status", "data-signer": "lost" });
        band.append(el("span", "dot dot--bad"), el("span", "sgband__t", "This page stopped signing."));
        if (r.relay && r.relay.stop_at) band.appendChild(el("span", "sgband__h num", `${Math.max(0, Math.round((Date.parse(r.relay.stop_at) - serverNow()) / 1000))} s left`));
        band.appendChild(el("button", "btn btn--sm", { type: "button", "data-reconnect": "" }, "Reconnect"));
        box.appendChild(band);
      } else if (!relay && r.relay !== undefined) {
        box.appendChild(el("div", "rp19__o muted", { "data-signer": "other" }, "Signing is done by the page that started the run."));
      }
    }
    return box;
  }

  return {
    root,
    idle(input) {
      dropRun();
      root.classList.add("is-idle");
      if (!preview) {
        while (root.firstChild) root.removeChild(root.firstChild);
        preview = createPreview(root);
      }
      preview.update(input.text, input.pairKey);
    },
    run(live) {
      if (shown && shown.live === live) return;
      dropRun();
      if (preview) {
        preview.destroy();
        preview = null;
      }
      while (root.firstChild) root.removeChild(root.firstChild);
      root.classList.remove("is-idle");
      const head = el("div", "rp19__hd");
      const body = el("div", "rp19__v");
      root.append(head, body);
      const rec = live.record;
      const hosts = rec ? (rec.counts || []).map((c) => c.host) : [];
      const term = createTerminal(body, {
        mode: "live",
        runId: live.id,
        hosts,
        thost: getState().thost || "",
        onThost: (h) => setState({ thost: h || null }),
      });
      const paint = () => {
        const r = live.record;
        if (!r) return;
        head.replaceChildren(header(live));
        term.setCommand(r.command || "");
        term.setOutput(live.text);
        term.setHostStates(live.hostStates());
        const rl = relayOf(r.id);
        term.setLive(live.live, live.live && signerLost(rl, r));
        term.setNotice(live.outputTruncated ? "The output reached its limit. The rest is cut." : "");
      };
      const off = live.on(paint);
      shown = { live, off, term };
      paint();
    },
    destroy() {
      dropRun();
      if (preview) preview.destroy();
      root.remove();
    },
  };
}
