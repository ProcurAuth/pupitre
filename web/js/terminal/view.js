// The terminal (12.11). It shows the command and the output of ansible-playbook. The Run tab uses it for the live run and for the run that
// ended in this page. The History row uses it for a past run (mode "recorded": no toolbar, two icons in the frame).
//
//   const term = createTerminal(parent, { mode, runId, hosts, thost, onThost })
//   term.setCommand(text)                    the command block (12.8)
//   term.setOutput(text)                     the whole output text so far (12.11)
//   term.setHostStates({host: state})        the state dots of the host chips
//   term.setLive(boolean)                    the cursor of a live run
//   term.setNotice(text)                     one line at the end (output_truncated, events_truncated), or ""
//   term.jumpToFatal()                       centre the first fatal line and turn Follow off
//   term.destroy()
//
// The preferences Follow, Pause, Wrap and Find stay for the life of the page, like the toolbar of a terminal.

import { el, ic, ico } from "../kit.js";
import { toast } from "../toast.js";
import { tip } from "../ui.js";
import { commandParts } from "../command/parts.js";
import { highlighted, partSpan } from "./dom.js";
import { HOST_WORD, outputLines, plainText, resultParts } from "./lines.js";

const FALLBACK_COLS = 79;
const DOT = { failed: "dot--bad", unreachable: "dot--bad", running: "dot--run dot--pulse", changed: "dot--warn", ok: "dot--ok", pending: "dot--idle pk-dim", skipped: "dot--idle" };

export const prefs = { follow: true, paused: false, wrap: true, q: "" };

function button(cls, text, onClick) {
  const b = el("button", cls, { type: "button" }, text);
  if (onClick) b.addEventListener("click", onClick);
  return b;
}

// A toggle button of the toolbar: aria-pressed and the class is-on.
function toggle(label, on, onChange) {
  const b = button(`btn btn--sm tm19__t${on ? " is-on" : ""}`, label);
  b.setAttribute("aria-pressed", on ? "true" : "false");
  b.addEventListener("click", () => {
    const value = b.getAttribute("aria-pressed") !== "true";
    b.setAttribute("aria-pressed", value ? "true" : "false");
    b.classList.toggle("is-on", value);
    onChange(value, b);
  });
  return b;
}

function copyText(text, message) {
  try {
    if (navigator.clipboard) navigator.clipboard.writeText(text).catch(() => {});
  } catch (error) {
    // A browser without a clipboard shows the toast and copies nothing.
  }
  toast(message);
}

export function createTerminal(parent, options) {
  const o = { mode: "live", runId: "", hosts: [], thost: "", onThost: () => {}, ...options };
  const recorded = o.mode === "recorded";
  const root = el("div", `tm19${recorded ? " tm19--fr" : ""}`, { "data-tm": o.runId || "none" });
  const box = el("div", "tm19__box");
  const scr = el("div", "tm19__scr", { role: "log", "aria-label": "Output of ansible-playbook", tabindex: "0", id: "tm-scr" });
  const inner = el("div", "tm19__in");
  const cursor = el("span", "tm19__cur", { "aria-hidden": "true" });
  cursor.hidden = true;
  inner.appendChild(cursor);
  scr.appendChild(inner);
  box.appendChild(scr);
  scr.classList.toggle("is-wrap", prefs.wrap);

  const V = { cmd: "", text: "", lines: [], shown: 0, hostFilter: o.thost, q: prefs.q.toLowerCase(), marks: [], cur: 0, cols: FALLBACK_COLS, prog: 0, live: false, lost: false, notice: "", painted: [] };
  let destroyed = false;
  let observer = null;

  // --- the lines ---------------------------------------------------------------------------------------------------------------------

  const visibleLine = (l) => !V.hostFilter || !l.h || l.h === V.hostFilter;

  function lineElement(l) {
    const node = el("div", `tml tml--${l.k}${l.k === "cmd" ? " tml--p1" : ""}`);
    if (l.k === "blank") {
      node.appendChild(document.createTextNode(" "));
      return node;
    }
    if (l.k === "cmd") {
      for (const [text, cls, , , path] of commandParts(l.t)) highlighted(node, text, V, cls, path);
      return node;
    }
    if (l.b) {
      if (l.k === "task") {
        highlighted(node, "TASK [", V, "tml__b t-white t-b");
        highlighted(node, l.n, V, "tml__b t-cw t-b");
        highlighted(node, "] ", V, "tml__b t-white t-b");
      } else highlighted(node, l.b, V, l.k === "play" ? "tml__b t-blue t-b" : "tml__b t-mag t-b");
      const fill = el("span", "tml__f t-dim", "*".repeat(Math.max(3, V.cols - l.b.length)));
      fill.setAttribute("aria-hidden", "true");
      node.appendChild(fill);
      return node;
    }
    if (l.p) {
      for (const [text, cls] of l.p) highlighted(node, text, V, cls ? `tml__p ${cls}` : "tml__p");
      return node;
    }
    if (l.k === "err") {
      highlighted(node, l.t, V, "t-bad t-b");
      return node;
    }
    if (l.k === "ok" || l.k === "changed" || l.k === "skip" || l.k === "fatal") {
      for (const [text, cls] of resultParts(l.t)) highlighted(node, text, V, cls);
      return node;
    }
    highlighted(node, l.t, V, "");
    return node;
  }

  function measure() {
    let m = V.meas;
    if (!m) {
      m = V.meas = el("span", "tm19__m", "0".repeat(50));
      m.setAttribute("aria-hidden", "true");
      box.appendChild(m);
    }
    const width = m.getBoundingClientRect().width / 50;
    const room = scr.clientWidth - 24;
    if (!width || room <= 0) return V.cols || FALLBACK_COLS;
    return Math.max(24, Math.floor(room / width));
  }

  // Draw all the lines again: after a filter, a find, a wrap, a resize or an output that changed more than its end.
  function paintAll() {
    const top = scr.scrollTop;
    V.cols = measure();
    while (inner.firstChild !== cursor) inner.removeChild(inner.firstChild);
    V.marks = [];
    V.painted = [];
    let lastBlank = false;
    let vis = 0;
    const all = [commandLine(), ...V.lines].slice(0, V.shown + 1);
    for (const l of all) {
      if (!visibleLine(l)) continue;
      if (l.k === "blank") {
        if (lastBlank || !vis) continue;
        lastBlank = true;
      } else lastBlank = false;
      inner.insertBefore(lineElement(l), cursor);
      vis++;
    }
    if (V.notice) inner.insertBefore(el("div", "tml tml--plain t-dim", V.notice), cursor);
    afterPaint();
    if (!prefs.follow || recorded) scr.scrollTop = top;
  }

  // The command is one block: one `cmd` line with the whole text. Its parts need the whole text to know the colour of each one.
  function commandLine() {
    return { k: "cmd", t: V.cmd, h: null, b: null, n: "", p: null, first: true };
  }

  function afterPaint() {
    const live = V.live;
    cursor.hidden = !(live || V.shown < V.lines.length);
    cursor.classList.toggle("is-stop", prefs.paused || V.lost);
    countFind();
    // A past run (mode "recorded") starts at its first line. It has no Follow: it never moves to the end.
    if (prefs.follow && !recorded) toEnd();
    jumpState();
  }

  function countFind() {
    const n = V.marks.length;
    if (V.cur >= n) V.cur = n ? n - 1 : 0;
    V.marks.forEach((m, i) => m.classList.toggle("is-cur", i === V.cur));
    if (!bar) return;
    V.count.textContent = V.q ? (n ? `${V.cur + 1} / ${n}` : "No match") : "";
    V.prev.disabled = V.next.disabled = !n;
  }

  // --- the scroll --------------------------------------------------------------------------------------------------------------------

  function toEnd() {
    V.prog = Date.now();
    scr.scrollTop = scr.scrollHeight;
  }
  const atEnd = () => scr.scrollHeight - scr.scrollTop - scr.clientHeight < 6;
  function centre(node) {
    const delta = node.getBoundingClientRect().top - scr.getBoundingClientRect().top;
    V.prog = Date.now();
    scr.scrollTop += delta - scr.clientHeight / 2 + node.offsetHeight / 2;
  }
  function jumpState() {
    if (V.jump) V.jump.hidden = prefs.follow || atEnd();
  }
  function setFollow(on) {
    prefs.follow = on;
    if (V.follow) {
      V.follow.setAttribute("aria-pressed", on ? "true" : "false");
      V.follow.classList.toggle("is-on", on);
    }
  }

  function findGo(dir) {
    const n = V.marks.length;
    if (!n) return;
    V.cur = (V.cur + dir + n) % n;
    countFind();
    setFollow(false);
    centre(V.marks[V.cur]);
    jumpState();
  }

  // --- the text of a copy and of a download ------------------------------------------------------------------------------------------

  function shownText() {
    return plainText([commandLine(), ...V.lines.slice(0, V.shown)], V.hostFilter);
  }
  function allText() {
    return plainText([commandLine(), ...V.lines], "");
  }

  // Copy: a selection in the terminal is copied as it is. With no selection, the text that the terminal shows is copied (12.8).
  function copyOutput() {
    const sel = globalThis.getSelection && globalThis.getSelection();
    const picked = sel && !sel.isCollapsed && sel.anchorNode && scr.contains(sel.anchorNode) ? sel.toString() : "";
    copyText(picked || shownText(), "output copied");
  }
  function downloadLog() {
    const a = el("a", null, { href: `data:text/plain;charset=utf-8,${encodeURIComponent(allText())}`, download: `run-${(o.runId || "output").slice(0, 8)}.log` });
    document.body.appendChild(a);
    a.click();
    a.remove();
    toast("log downloaded");
  }

  // --- the toolbar -------------------------------------------------------------------------------------------------------------------

  let bar = null;
  if (!recorded) {
    bar = el("div", "tm19__bar", { role: "toolbar", "aria-label": "Terminal" });
    V.follow = toggle("Follow", prefs.follow, (on) => {
      prefs.follow = on;
      if (on) toEnd();
      jumpState();
    });
    V.follow.setAttribute("data-tm-follow", "");
    const pause = button(`btn btn--sm tm19__t${prefs.paused ? " is-on" : ""}`, prefs.paused ? "Resume" : "Pause", () => {
      prefs.paused = !prefs.paused;
      pause.textContent = prefs.paused ? "Resume" : "Pause";
      pause.classList.toggle("is-on", prefs.paused);
      pause.setAttribute("aria-pressed", prefs.paused ? "true" : "false");
      if (!prefs.paused) V.shown = V.lines.length;
      paintAll();
    });
    pause.setAttribute("aria-pressed", prefs.paused ? "true" : "false");
    pause.setAttribute("data-tm-pause", "");
    bar.append(V.follow, pause);

    const chips = el("div", "tm19__chips tm19__chips--row", { role: "group", "aria-label": "Host" });
    const addChip = (label, value) => {
      const chip = button(`chip tm19__chip${V.hostFilter === value ? " is-on" : ""}`, label, () => {
        V.hostFilter = value;
        o.onThost(value);
        for (const c of chips.children) {
          const on = c.getAttribute("data-thost") === value;
          c.classList.toggle("is-on", on);
          c.setAttribute("aria-pressed", on ? "true" : "false");
        }
        paintAll();
      });
      chip.setAttribute("data-thost", value);
      chip.setAttribute("aria-pressed", V.hostFilter === value ? "true" : "false");
      if (value) {
        chip.classList.add("mono");
        chip.insertBefore(el("span", "dot"), chip.firstChild);
      }
      chips.appendChild(chip);
    };
    addChip("All", "");
    for (const h of o.hosts) addChip(h, h);
    if (V.hostFilter && !o.hosts.includes(V.hostFilter)) V.hostFilter = "";
    bar.appendChild(chips);
    V.chips = chips;

    const find = el("label", "search tm19__find");
    find.appendChild(ic("i-search"));
    const input = el("input", null, { type: "search", placeholder: "Find", "aria-label": "Find in the output", spellcheck: "false", "data-tm-find": "" });
    input.value = prefs.q;
    find.appendChild(input);
    V.count = el("span", "muted tm19__cnt", { "data-tm-count": "" });
    V.prev = button("btn btn--sm tm19__nav is-up", null, () => findGo(-1));
    V.prev.setAttribute("aria-label", "Previous match");
    V.prev.appendChild(ico("h-chevron-down"));
    V.next = button("btn btn--sm tm19__nav", null, () => findGo(1));
    V.next.setAttribute("aria-label", "Next match");
    V.next.appendChild(ico("h-chevron-down"));
    input.addEventListener("input", () => {
      prefs.q = input.value;
      V.q = input.value.toLowerCase();
      V.cur = 0;
      paintAll();
      if (V.q && V.marks.length) findGo(0);
    });
    input.addEventListener("keydown", (event) => {
      if (event.key === "Enter") {
        event.preventDefault();
        findGo(event.shiftKey ? -1 : 1);
      }
    });
    const group = el("div", "tm19__fg");
    group.append(find, V.count, V.prev, V.next);
    bar.appendChild(group);

    const wrap = toggle("Wrap", prefs.wrap, (on) => {
      prefs.wrap = on;
      scr.classList.toggle("is-wrap", on);
      paintAll();
    });
    wrap.setAttribute("data-tm-wrap", "");
    const copy = button("btn btn--sm", "Copy", copyOutput);
    copy.setAttribute("data-tm-copy", "");
    const download = button("btn btn--sm", "Download .log", downloadLog);
    download.setAttribute("data-tm-download", "");
    bar.append(wrap, copy, download);
    root.appendChild(bar);

    V.jump = button("btn btn--sm tm19__jump", "Jump to end", () => {
      setFollow(true);
      toEnd();
      jumpState();
    });
    V.jump.hidden = true;
    V.jump.setAttribute("data-tm-jump", "");
    box.appendChild(V.jump);
  } else {
    // A past run: two icon buttons inside the frame, at the top right (12.12).
    const icon = (label, id, attr, fn) => {
      const b = button("tm19__ib", null, fn);
      b.appendChild(ico(id));
      b.setAttribute("aria-label", label);
      tip(b, label);
      b.setAttribute(attr, "");
      return b;
    };
    const overlay = el("div", "tm19__ov", { role: "group", "aria-label": "Output actions" });
    overlay.append(icon("Copy output", "i-copy", "data-tm-copy", () => copyText(allText(), "output copied")), icon("Download output", "i-download", "data-tm-download", downloadLog));
    box.appendChild(overlay);
  }

  scr.addEventListener("scroll", () => {
    if (recorded || Date.now() - V.prog < 80) return;
    const at = atEnd();
    if (at !== prefs.follow) setFollow(at);
    jumpState();
  });

  root.appendChild(box);
  parent.appendChild(root);

  if (typeof ResizeObserver === "function") {
    let width = scr.clientWidth;
    observer = new ResizeObserver(() => {
      if (destroyed || scr.clientWidth === width) return;
      width = scr.clientWidth;
      if (measure() !== V.cols) {
        const top = scr.scrollTop;
        paintAll();
        if (!prefs.follow) scr.scrollTop = top;
      }
    });
    observer.observe(scr);
  }

  // --- the interface -------------------------------------------------------------------------------------------------------------

  const api = {
    root,
    scr,
    setCommand(text) {
      if (text === V.cmd) return;
      V.cmd = text;
      paintAll();
    },
    // `text` is the whole output so far. While Pause is on, the model grows and the screen keeps its lines (12.11).
    setOutput(text) {
      if (text === V.text) return;
      V.text = text;
      V.lines = outputLines(text);
      if (recorded || !prefs.paused) V.shown = V.lines.length;
      paintAll();
    },
    setHostStates(states) {
      if (!V.chips) return;
      for (const chip of V.chips.querySelectorAll(".tm19__chip[data-thost]")) {
        const host = chip.getAttribute("data-thost");
        if (!host) continue;
        const state = states[host] || "pending";
        chip.querySelector(".dot").className = `dot ${DOT[state] || "dot--idle"}`;
        chip.title = `${host} \u00b7 ${HOST_WORD[state] || state}`;
        chip.setAttribute("data-hstate", state);
      }
    },
    setLive(on, lost = false) {
      V.live = on;
      V.lost = lost;
      afterPaint();
    },
    setNotice(text) {
      if (V.notice === text) return;
      V.notice = text;
      paintAll();
    },
    jumpToFatal() {
      V.hostFilter = "";
      o.onThost("");
      if (V.chips) {
        for (const c of V.chips.children) {
          const on = c.getAttribute("data-thost") === "";
          c.classList.toggle("is-on", on);
          c.setAttribute("aria-pressed", on ? "true" : "false");
        }
      }
      prefs.q = "";
      V.q = "";
      paintAll();
      const fatal = inner.querySelector(".tml--fatal");
      if (!fatal) return;
      setFollow(false);
      centre(fatal);
      jumpState();
    },
    destroy() {
      destroyed = true;
      if (observer) observer.disconnect();
      root.remove();
    },
  };
  api.setCommand("");
  return api;
}

export { partSpan };
