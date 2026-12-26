// GossipGirl drop-in Turnstile newsletter signup script.
//
// Compatible with Listmonk-style static HTML forms:
//   <form data-site-signup>
//     <input type="email" name="email" required placeholder="you@example.com" />
//     <input type="hidden" name="l" value="<output-uuid>" />
//     <div data-signup-challenge></div>
//     <button type="submit">Subscribe</button>
//     <p data-signup-status aria-live="polite"></p>
//   </form>
//
// Uses a MutationObserver so Elm and other SPA frameworks can mount
// signup forms dynamically without any extra JavaScript glue.
(function () {
  "use strict";

  var TURNSTILE_SRC = "https://challenges.cloudflare.com/turnstile/v0/api.js?render=explicit";
  var boundForms = typeof WeakSet !== "undefined" ? new WeakSet() : null;
  var scriptEl = document.currentScript;
  var defaultOrigin = "";

  try {
    if (scriptEl && scriptEl.src) {
      defaultOrigin = new URL(scriptEl.src, window.location.href).origin;
    } else {
      defaultOrigin = window.location.origin;
    }
  } catch (_) {
    defaultOrigin = window.location.origin;
  }

  var turnstilePromise = null;
  var configCache = {};

  function resolveEndpoint(form) {
    var explicit = form.getAttribute("data-signup-endpoint") || form.getAttribute("action");
    if (explicit && explicit.indexOf("/api/site-subscription") !== -1) {
      return explicit;
    }
    var base = form.getAttribute("data-signup-base") || defaultOrigin;
    return base.replace(/\/+$/, "") + "/api/site-subscription";
  }

  function loadTurnstile() {
    if (window.turnstile) {
      return Promise.resolve(window.turnstile);
    }
    if (turnstilePromise) {
      return turnstilePromise;
    }
    turnstilePromise = new Promise(function (resolve, reject) {
      var existing = document.querySelector('script[src^="https://challenges.cloudflare.com/turnstile/v0/api.js"]');
      if (existing) {
        existing.addEventListener("load", function () {
          resolve(window.turnstile);
        });
        existing.addEventListener("error", reject);
        return;
      }
      var s = document.createElement("script");
      s.src = TURNSTILE_SRC;
      s.async = true;
      s.defer = true;
      s.onload = function () {
        resolve(window.turnstile);
      };
      s.onerror = function () {
        reject(new Error("Failed to load verification widget."));
      };
      document.head.appendChild(s);
    });
    return turnstilePromise;
  }

  function fetchConfig(endpoint) {
    if (configCache[endpoint]) {
      return configCache[endpoint];
    }
    configCache[endpoint] = fetch(endpoint, {
      method: "GET",
      headers: { Accept: "application/json" }
    })
      .then(function (res) {
        if (!res.ok) throw new Error("Signup service unavailable.");
        return res.json();
      })
      .catch(function () {
        return { enabled: true, siteKey: null };
      });
    return configCache[endpoint];
  }

  function collectLists(form) {
    var inputs = form.querySelectorAll('input[name="l"]');
    var out = [];
    for (var i = 0; i < inputs.length; i++) {
      var el = inputs[i];
      var type = (el.type || "").toLowerCase();
      if ((type === "checkbox" || type === "radio") && !el.checked) {
        continue;
      }
      var raw = (el.value || "").trim();
      if (!raw) continue;
      var parts = raw.split(",");
      for (var j = 0; j < parts.length; j++) {
        var v = parts[j].trim();
        if (v && out.indexOf(v) === -1) {
          out.push(v);
        }
      }
    }
    return out;
  }

  function setStatus(form, text, state) {
    var statusEl = form.querySelector("[data-signup-status]");
    if (!statusEl) return;
    statusEl.textContent = text || "";
    if (state) {
      statusEl.setAttribute("data-state", state);
    } else {
      statusEl.removeAttribute("data-state");
    }
  }

  function bindForm(form) {
    if (!form || form.tagName !== "FORM") return;
    if (boundForms) {
      if (boundForms.has(form)) return;
      boundForms.add(form);
    } else if (form.getAttribute("data-signup-bound") === "1") {
      return;
    } else {
      form.setAttribute("data-signup-bound", "1");
    }

    var endpoint = resolveEndpoint(form);
    var challengeEl = form.querySelector("[data-signup-challenge]");
    var widgetId = null;
    var challengeToken = "";
    var siteKey = null;

    fetchConfig(endpoint).then(function (cfg) {
      siteKey = (cfg && (cfg.siteKey || cfg.site_key || cfg.turnstileSiteKey)) || null;
      if (!siteKey || !challengeEl) return;
      loadTurnstile()
        .then(function (ts) {
          if (!ts || !challengeEl.isConnected) return;
          var theme = document.documentElement.dataset.theme;
          var widgetTheme = theme === "light" || theme === "dark" ? theme : "auto";
          widgetId = ts.render(challengeEl, {
            sitekey: siteKey,
            theme: widgetTheme,
            callback: function (tok) {
              challengeToken = tok || "";
            },
            "expired-callback": function () {
              challengeToken = "";
            },
            "error-callback": function () {
              challengeToken = "";
            }
          });
        })
        .catch(function () {});
    });

    form.addEventListener("submit", function (event) {
      event.preventDefault();

      var emailInput = form.querySelector('input[name="email"]');
      var nameInput = form.querySelector('input[name="name"]');
      var submitBtn = form.querySelector('button[type="submit"], input[type="submit"]');

      var email = emailInput ? emailInput.value.trim() : "";
      var name = nameInput ? nameInput.value.trim() : "";
      var lists = collectLists(form);

      if (!email) {
        setStatus(form, "Please enter a valid email address.", "error");
        if (emailInput) emailInput.focus();
        return;
      }

      var tokenInput = form.querySelector('input[name="cf-turnstile-response"]');
      var token = challengeToken || (tokenInput ? tokenInput.value.trim() : "");
      if (!token && widgetId !== null && window.turnstile) {
        try {
          token = window.turnstile.getResponse(widgetId) || "";
        } catch (_) {}
      }

      if (siteKey && !token) {
        setStatus(form, "Please complete the verification check first.", "error");
        return;
      }

      if (submitBtn) submitBtn.disabled = true;
      setStatus(form, "Subscribing…", "loading");

      fetch(endpoint, {
        method: "POST",
        headers: {
          "Content-Type": "application/json",
          Accept: "application/json"
        },
        body: JSON.stringify({
          email: email,
          name: name || undefined,
          l: lists,
          lists: lists,
          "cf-turnstile-response": token || undefined,
          turnstileToken: token || undefined
        })
      })
        .then(function (res) {
          return res
            .json()
            .catch(function () {
              return {};
            })
            .then(function (data) {
              return { ok: res.ok, status: res.status, data: data };
            });
        })
        .then(function (result) {
          if (result.ok) {
            var msg =
              (result.data && result.data.message) ||
              "Thanks for subscribing! Please check your inbox to confirm.";
            setStatus(form, msg, "ok");
            if (emailInput) emailInput.value = "";
            if (nameInput) nameInput.value = "";
            challengeToken = "";
            if (widgetId !== null && window.turnstile) {
              try {
                window.turnstile.reset(widgetId);
              } catch (_) {}
            }
          } else {
            var errMsg =
              (result.data && (result.data.error || result.data.message)) ||
              "Could not complete subscription. Please try again.";
            setStatus(form, errMsg, "error");
          }
        })
        .catch(function () {
          setStatus(form, "Network error while subscribing. Please try again.", "error");
        })
        .finally(function () {
          if (submitBtn) submitBtn.disabled = false;
        });
    });
  }

  function scan(root) {
    if (!root || !root.querySelectorAll) return;
    if (root.matches && root.matches("form[data-site-signup]")) {
      bindForm(root);
    }
    var forms = root.querySelectorAll("form[data-site-signup]");
    for (var i = 0; i < forms.length; i++) {
      bindForm(forms[i]);
    }
  }

  function start() {
    scan(document);
    if (typeof MutationObserver === "undefined") return;
    var observer = new MutationObserver(function (mutations) {
      for (var i = 0; i < mutations.length; i++) {
        var added = mutations[i].addedNodes;
        for (var j = 0; j < added.length; j++) {
          var node = added[j];
          if (node && node.nodeType === 1) {
            scan(node);
          }
        }
      }
    });
    observer.observe(document.documentElement, {
      childList: true,
      subtree: true
    });
  }

  if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", start);
  } else {
    start();
  }
})();
