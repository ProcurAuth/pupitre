// The header (12.2): the brand with the version, the selector with the state dot, the New menu, the theme button and the kebab menu.
// The header has no user chip. On the Rules page and on the Volume view, the selector shows the page name and is disabled.

import { el, ico } from "../kit.js";
import { openKebab } from "../kebab.js";
import { onPair, getPair, startPairWatch } from "../hostmenu/pair.js";
import { openNewMenu } from "../newmenu/menu.js";
import { openSelector } from "../selector/menu.js";
import { baseName } from "../selector/model.js";
import { refreshTree } from "../selector/tree.js";
import { readOnly, session } from "../session.js";
import { getState, onState } from "../state.js";
import { themeButton } from "../theme.js";
import { tip } from "../ui.js";
import { brandText, dotOf } from "./model.js";

const SVG_NS = "http://www.w3.org/2000/svg";

// The logo of the brand: a drawn mark in the colour of the accent. It is built with createElementNS (12.24).
function logo() {
  const svg = document.createElementNS(SVG_NS, "svg");
  svg.setAttribute("class", "logo");
  svg.setAttribute("viewBox", "0 0 24 24");
  svg.setAttribute("aria-hidden", "true");
  const rect = document.createElementNS(SVG_NS, "rect");
  rect.setAttribute("width", "24");
  rect.setAttribute("height", "24");
  rect.setAttribute("rx", "6");
  rect.setAttribute("class", "logo__bg");
  const path = document.createElementNS(SVG_NS, "path");
  path.setAttribute("d", "M6 7h12M8.5 7v5h7V7M12 12v6M8.5 18h7");
  path.setAttribute("class", "logo__mark");
  svg.append(rect, path);
  return svg;
}

function brand() {
  const text = brandText(session());
  const link = el("a", "brand", { href: "./", title: `Pupitre ${text}`, "aria-label": "Pupitre" });
  link.append(logo(), el("span", "brand__text", el("span", "brand__name", "Pupitre"), el("span", "brand__version", text)));
  return link;
}

// The selector button. It shows `<inventory> / <playbook file>` and the dot of the state of the pair.
function selector() {
  const button = el("button", "selector switcher v18-sel", { type: "button", id: "v18-sel", "aria-haspopup": "menu", "aria-expanded": "false" });
  const lead = el("span", "sw-lead");
  const text = el("span", "selector__text v18-selname");
  button.append(lead, text, ico("h-chevron-down"));
  button.addEventListener("click", () => openSelector(button));
  return { button, lead, text };
}

function paintSelector(parts) {
  const state = getState();
  const { button, lead, text } = parts;
  lead.textContent = "";
  text.textContent = "";
  if (state.page) {
    text.textContent = state.page === "rules" ? "Rules" : "Volume";
    text.classList.add("is-muted");
    button.disabled = true;
    button.removeAttribute("title");
    button.setAttribute("aria-label", text.textContent);
    return;
  }
  text.classList.remove("is-muted");
  button.disabled = false;
  if (!state.inv || !state.pb) {
    button.removeAttribute("title");
    button.setAttribute("aria-label", "Choose a playbook");
    return;
  }
  const pair = getPair();
  const dot = dotOf(pair ? pair.data.state : "idle");
  lead.appendChild(el("span", dot.cls, { title: dot.word, role: "img", "aria-label": dot.word }));
  text.append(el("span", "v19-inv", `${state.inv} / `), el("span", "v19-pbn", baseName(state.pb)));
  const label = `${state.inv} / ${baseName(state.pb)}`;
  button.title = label;
  button.setAttribute("aria-label", pair ? `${label}, ${dot.word}` : label);
}

function newButton() {
  const button = el("button", "btn btn--tb btn--primary", { type: "button", id: "new-btn", "aria-haspopup": "menu", "aria-expanded": "false" });
  button.append(ico("h-plus"), el("span", "btn__label", "New"));
  button.addEventListener("click", () => openNewMenu(button));
  return button;
}

function kebabButton() {
  const button = el("button", "btn btn--tb btn--icon", { type: "button", id: "more-btn", "aria-haspopup": "menu", "aria-expanded": "false", "aria-label": "More actions" }, ico("h-more"));
  tip(button, "More actions");
  button.addEventListener("click", () => openKebab(button));
  return button;
}

// Build the header in `node`. The header stays for each view. It follows the address and the pair view.
export function buildHeader(node) {
  const parts = selector();
  const location = el("nav", "location", { "aria-label": "Location" }, parts.button);
  node.append(
    brand(),
    location,
    el("div", "header-actions", el("div", "header-actions__row", ...(readOnly() ? [] : [newButton()]))),
    el("div", "header-theme", themeButton()),
    el("div", "header-more", kebabButton()),
  );
  startPairWatch();
  refreshTree().catch(() => {});
  const paint = () => paintSelector(parts);
  onState(paint);
  onPair(paint);
  paint();
}
