// The theme button (12.26). boot_theme.js keeps the choice and sets the theme. This module cycles the choice and builds the button.

import { el, ico } from "./kit.js";
import { getState, setState } from "./state.js";
import { showTip, tip } from "./ui.js";

export const THEME_CHOICES = Object.freeze(["system", "dark", "light"]);
const NAMES = { system: "System", dark: "Dark", light: "Light" };
const ICONS = { system: "h-monitor", dark: "h-moon", light: "h-sun" };

// The choice after a press: System, Dark, Light, then System.
export function nextChoice(choice) {
  const at = THEME_CHOICES.indexOf(choice);
  return THEME_CHOICES[(at + 1) % THEME_CHOICES.length];
}

// The tooltip and the aria-label of the button.
export function themeLabel(choice) {
  if (!NAMES[choice]) throw new Error(`theme: ${choice} is not a choice.`);
  return `Theme: ${NAMES[choice]}`;
}

function bridge() {
  const bridgeObject = globalThis.__theme;
  if (!bridgeObject) throw new Error("theme: boot_theme.js did not run.");
  return bridgeObject;
}

// The choice that applies now: the address parameter for this load, else the stored choice.
export function themeChoice() {
  return bridge().get();
}

// A press: go to the next choice. The choice goes in localStorage. A choice of the address stops to win, so the address drops it.
export function cycleTheme() {
  const next = nextChoice(themeChoice());
  bridge().set(next);
  try {
    if (getState().theme) setState({ theme: null });
  } catch (error) {
    // The state is not ready: nothing to drop.
  }
  return next;
}

// The icon button of the header. The CSS shows the icon of data-theme-choice. The tooltip and the label follow the choice, also when another tab changes it.
export function themeButton() {
  const current = el("span", "theme-select__current", { "aria-hidden": "true" });
  for (const choice of THEME_CHOICES) {
    const icon = ico(ICONS[choice]);
    icon.classList.add("theme-icon", `theme-icon--${choice}`);
    current.appendChild(icon);
  }
  const button = el("button", "btn btn--tb btn--icon theme-select__button", { type: "button", id: "theme-btn" }, current);
  tip(button, () => themeLabel(themeChoice()));
  const paint = () => button.setAttribute("aria-label", themeLabel(themeChoice()));
  button.addEventListener("click", () => {
    cycleTheme();
    paint();
    // The pointer or the focus is on the button: the tooltip shows the new choice.
    showTip(button, themeLabel(themeChoice()));
  });
  document.addEventListener("pupitre-theme", paint);
  paint();
  return button;
}
