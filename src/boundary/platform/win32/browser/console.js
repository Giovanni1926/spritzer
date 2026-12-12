// Bridge console iniettato da spritzer: intercetta console.error/console.warn, errori globali
// e promise rifiutate non gestite, e li inoltra al processo via postMessage.
(function () {
  if (window.__spritzerConsole) return;
  window.__spritzerConsole = true;

  function post(level, message) {
    try {
      window.chrome.webview.postMessage(JSON.stringify({ kind: 'console', level: level, message: message }));
    } catch (e) {}
  }

  ['error', 'warn'].forEach(function (l) {
    var orig = console[l];
    console[l] = function () {
      try { orig.apply(console, arguments); } catch (e) {}
      try {
        post(l, Array.prototype.map.call(arguments, function (a) {
          if (typeof a === 'string') return a;
          try { return JSON.stringify(a); } catch (e) { return String(a); }
        }).join(' '));
      } catch (e) {}
    };
  });

  window.addEventListener('error', function (e) {
    post('error', (e.message || '') + ' @ ' + (e.filename || '') + ':' + (e.lineno || 0));
  });

  window.addEventListener('unhandledrejection', function (e) {
    var r = e.reason;
    post('error', 'unhandledrejection: ' + (r && r.stack ? r.stack : String(r)));
  });
})();
