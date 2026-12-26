// Boots the GossipGirl Elm application and bridges its ports.
//
// Kept in an external file so the Worker can enforce a strict
// `script-src 'self'` Content-Security-Policy with zero inline scripts.
(function () {
  "use strict";

  var root = document.documentElement;
  var THEME_KEY = "gossipgirl.theme";
  var theme = "system";

  try {
    var saved = window.localStorage.getItem(THEME_KEY);
    if (saved === "light" || saved === "dark" || saved === "system") {
      theme = saved;
    }
  } catch (_) {}

  root.dataset.theme = theme;

  if (!window.Elm || !window.Elm.Main) return;

  if (document.body) {
    document.body.replaceChildren();
  }

  var app = window.Elm.Main.init({
    flags: {
      theme: theme
    }
  });

  window.__gossipgirlBooted = true;

  if (!app.ports) return;

  if (app.ports.applyTheme) {
    app.ports.applyTheme.subscribe(function (value) {
      var next = value === "light" || value === "dark" ? value : "system";
      root.dataset.theme = next;
      try {
        window.localStorage.setItem(THEME_KEY, next);
      } catch (_) {}
    });
  }

  if (app.ports.copyText) {
    app.ports.copyText.subscribe(function (text) {
      if (typeof text !== "string") return;
      if (navigator.clipboard && navigator.clipboard.writeText) {
        navigator.clipboard.writeText(text).catch(function () {});
      }
    });
  }
})();
