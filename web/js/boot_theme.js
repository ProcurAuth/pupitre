// The theme before the first paint (12.26). This is a classic script, not a module. It runs in the head of the shell.
// The choice is in localStorage under the key pupitre.theme: "system" (default), "dark" or "light".
// It sets data-theme-choice (the choice) and data-theme (the theme that applies; "system" follows prefers-color-scheme) on <html>.
// The address parameter theme=light|dark|system wins for this load only. It stores nothing.
// window.__theme.get() gives the choice. window.__theme.set(value) stores a choice, applies it, and sends the event "pupitre-theme".
// A press after the load starts from the choice of the address and then the address parameter stops to win.
// A storage event from another tab updates the theme and sends the event "pupitre-theme".
(function () {
  "use strict";
  var KEY = "pupitre.theme";
  var root = document.documentElement;
  var memory = null;
  var fromAddress = /[?&]theme=(dark|light|system)(?:&|$)/.exec(window.location.search);

  function stored() {
    if (memory) return memory;
    try {
      var value = window.localStorage.getItem(KEY);
      if (value === "light" || value === "dark" || value === "system") return value;
    } catch (error) {
      // The storage can be blocked. The default applies.
    }
    return "system";
  }

  function choice() {
    return fromAddress ? fromAddress[1] : stored();
  }

  function systemTheme() {
    try {
      return window.matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light";
    } catch (error) {
      return "light";
    }
  }

  function apply() {
    var c = choice();
    root.setAttribute("data-theme-choice", c);
    root.setAttribute("data-theme", c === "system" ? systemTheme() : c);
  }

  window.__theme = {
    get: choice,
    set: function (value) {
      if (value !== "light" && value !== "dark" && value !== "system") return;
      memory = value;
      fromAddress = null;
      try {
        window.localStorage.setItem(KEY, value);
      } catch (error) {
        // The choice then lasts for this page only.
      }
      apply();
      document.dispatchEvent(new Event("pupitre-theme"));
    },
  };

  apply();
  try {
    window.matchMedia("(prefers-color-scheme: dark)").addEventListener("change", apply);
  } catch (error) {
    // No media query support: the theme stays as it is.
  }
  window.addEventListener("storage", function (event) {
    if (event.key !== KEY) return;
    memory = null;
    fromAddress = null;
    apply();
    document.dispatchEvent(new Event("pupitre-theme"));
  });
})();
