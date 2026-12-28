// Boots the GossipGirl Elm application and bridges its ports.
//
// Kept in an external file so the Worker can enforce a strict
// `script-src 'self'` Content-Security-Policy with zero inline scripts.
(function () {
  "use strict";

  if (!window.Elm || !window.Elm.Main) return;

  if (document.body) {
    document.body.replaceChildren();
  }

  var app = window.Elm.Main.init({
    flags: { origin: window.location.origin || "" },
  });

  window.__gossipgirlBooted = true;

  if (!app.ports) return;

  if (app.ports.copyText) {
    app.ports.copyText.subscribe(function (text) {
      if (typeof text !== "string") return;
      if (navigator.clipboard && navigator.clipboard.writeText) {
        navigator.clipboard.writeText(text).catch(function () {});
      }
    });
  }
})();
