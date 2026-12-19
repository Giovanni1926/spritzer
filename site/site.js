// Script condiviso del sito: selettore tema, cassetto di navigazione su mobile,
// screenshot ingrandibili. Nessuna dipendenza, nessuna rete. Tutto è miglioramento
// progressivo: senza JS le pagine restano leggibili e la navigazione va a capo.
(function () {
  'use strict';

  var doc = document;
  var lang = (doc.documentElement.lang || 'it').slice(0, 2) === 'en' ? 'en' : 'it';
  var TEXT = {
    it: { close: 'Chiudi' },
    en: { close: 'Close' }
  }[lang];

  // ---------- Tema chiaro/scuro ----------
  // Stati: nessun valore salvato (segue il sistema, meta "light dark"), "light" o "dark".
  // Il pulsante sceglie l'opposto di ciò che si vede; se coincide col sistema toglie il
  // valore salvato invece di fissarlo. Il valore iniziale lo applica lo script in <head>.
  (function initTheme() {
    var meta = doc.querySelector('meta[name="color-scheme"]');
    var buttons = doc.querySelectorAll('[data-theme-toggle]');
    if (!meta || !buttons.length) return;
    var KEY = 'color-scheme';
    var systemDark = window.matchMedia('(prefers-color-scheme: dark)');

    function stored() {
      try {
        var v = localStorage.getItem(KEY);
        return v === 'light' || v === 'dark' ? v : null;
      } catch (e) {
        return null;
      }
    }

    function rendered() {
      return stored() || (systemDark.matches ? 'dark' : 'light');
    }

    function toggle() {
      var target = rendered() === 'dark' ? 'light' : 'dark';
      var system = systemDark.matches ? 'dark' : 'light';
      var pin = target !== system;
      try {
        if (pin) localStorage.setItem(KEY, target);
        else localStorage.removeItem(KEY);
      } catch (e) { /* il tema si applica comunque, solo non si ricorda */ }
      meta.content = pin ? target : 'light dark';
    }

    buttons.forEach(function (b) { b.addEventListener('click', toggle); });

    // Un'altra scheda ha cambiato la scelta.
    window.addEventListener('storage', function (e) {
      if (e.key === KEY || e.key === null) meta.content = stored() || 'light dark';
    });
  })();

  // ---------- Cassetto di navigazione ----------
  (function initDrawer() {
    var drawer = doc.getElementById('site-drawer');
    var openBtn = doc.querySelector('.menu-button');
    if (!drawer || !openBtn || typeof drawer.showModal !== 'function') return;
    var scroller = drawer.querySelector('.drawer-scroller');
    var sheet = drawer.querySelector('.drawer-sheet');
    var closeBtn = drawer.querySelector('.drawer-close');
    var wide = window.matchMedia('(min-width: 42em)');
    var hasInitialTarget = window.CSS && CSS.supports('scroll-initial-target', 'nearest');

    function afterFrames(fn) {
      requestAnimationFrame(function () { requestAnimationFrame(fn); });
    }

    function openDrawer() {
      drawer.showModal();
      if (hasInitialTarget) {
        scroller.scrollTo({ left: 0, behavior: 'auto' });
      } else {
        // Salta alla posizione «chiuso» e poi fa scorrere dentro il pannello.
        scroller.scrollTo({ left: scroller.offsetWidth, behavior: 'instant' });
        afterFrames(function () { scroller.scrollTo({ left: 0, behavior: 'auto' }); });
      }
    }

    function closeDrawer() {
      scroller.scrollTo({ left: scroller.offsetWidth, behavior: 'auto' });
    }

    function onClosed() {
      if (!drawer.open) return;
      drawer.close();
    }

    // Lo stato lo decide la visibilità del pannello, qualunque sia il modo di chiuderlo
    // (swipe, pulsante, tap fuori, Esc).
    var threshold = 1 / window.innerWidth;
    new IntersectionObserver(function (entries) {
      var entry = entries[entries.length - 1];
      if (entry.intersectionRatio < threshold) onClosed();
      if (entry.intersectionRatio === 1) openBtn.setAttribute('aria-expanded', 'true');
    }, { root: drawer, threshold: [threshold, 1] }).observe(sheet);

    drawer.addEventListener('close', function () {
      openBtn.setAttribute('aria-expanded', 'false');
      if (!wide.matches) openBtn.focus();
    });

    // Senza scroll-timeline lo scuro dello sfondo lo scrive lo script.
    if (!(window.CSS && CSS.supports('animation-timeline: scroll()'))) {
      scroller.addEventListener('scroll', function () {
        drawer.style.setProperty('--drawer-backdrop', String(1 - scroller.scrollLeft / sheet.offsetWidth));
      });
    }

    openBtn.addEventListener('click', openDrawer);
    closeBtn.addEventListener('click', closeDrawer);

    // Tap sulla zona scura (dentro il dialog ma fuori dal pannello).
    drawer.addEventListener('click', function (e) {
      if (!sheet.contains(e.target)) closeDrawer();
    });

    // Esc: scivola fuori invece di chiudere di colpo.
    drawer.addEventListener('cancel', function (e) {
      if (e.cancelable) {
        e.preventDefault();
        closeDrawer();
      }
    });

    // Un link a un'ancora della stessa pagina chiude il cassetto.
    drawer.addEventListener('click', function (e) {
      var a = e.target.closest && e.target.closest('a[href^="#"]');
      if (a) closeDrawer();
    });

    // Se la finestra si allarga la navigazione torna in testata.
    wide.addEventListener('change', function () {
      if (wide.matches && drawer.open) drawer.close();
    });

    window.addEventListener('pageshow', function (e) {
      if (e.persisted && drawer.open) drawer.close();
    });
  })();

  // ---------- Screenshot ingrandibili ----------
  (function initShots() {
    var imgs = doc.querySelectorAll('figure.shot img');
    if (!imgs.length || typeof HTMLDialogElement === 'undefined') return;

    var dialog = doc.createElement('dialog');
    dialog.className = 'lightbox';
    dialog.setAttribute('closedby', 'any');
    dialog.setAttribute('aria-labelledby', 'lightbox-caption');
    dialog.innerHTML =
      '<figure><img alt=""><figcaption id="lightbox-caption"></figcaption></figure>' +
      '<button type="button" class="lightbox-close" autofocus aria-label="' + TEXT.close + '">' +
      '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true"><path d="M6 6l12 12M18 6L6 18"/></svg>' +
      '</button>';
    doc.body.appendChild(dialog);
    var full = dialog.querySelector('img');
    var caption = dialog.querySelector('figcaption');
    var opener = null;

    dialog.querySelector('.lightbox-close').addEventListener('click', function () { dialog.close(); });

    // Safari non ha closedby: il click fuori lo gestiamo noi.
    if (!('closedBy' in HTMLDialogElement.prototype)) {
      dialog.addEventListener('click', function (e) {
        if (e.target !== dialog) return;
        var r = dialog.getBoundingClientRect();
        var inside = r.top <= e.clientY && e.clientY <= r.bottom && r.left <= e.clientX && e.clientX <= r.right;
        if (!inside) dialog.close();
      });
    }

    dialog.addEventListener('close', function () {
      full.removeAttribute('src');
      if (opener) opener.focus();
    });

    imgs.forEach(function (img) {
      // Il pulsante avvolge l'immagine: click, Invio e Spazio funzionano di serie.
      var button = doc.createElement('button');
      button.type = 'button';
      button.className = 'shot-zoom';
      button.setAttribute('aria-haspopup', 'dialog');
      img.replaceWith(button);
      button.appendChild(img);
      button.addEventListener('click', function () {
        var fig = button.closest('figure');
        var cap = fig && fig.querySelector('figcaption');
        var text = (cap && cap.textContent.trim()) || img.alt;
        opener = button;
        full.src = img.dataset.full || img.currentSrc || img.src;
        full.width = img.naturalWidth || img.width;
        full.height = img.naturalHeight || img.height;
        caption.textContent = text;
        dialog.showModal();
      });
    });
  })();

  // ---------- Indice delle guide (scrollspy) ----------
  // Evidenzia nella .toc il link della sezione visibile (aria-current="true") con un
  // IntersectionObserver: una fascia in alto nella finestra, e vince la prima sezione in
  // fascia; se nessuna c'è resta l'ultima superata. Su schermi stretti la .toc è un
  // <details> chiuso; da 64em in su resta sempre aperta.
  (function initToc() {
    var toc = doc.querySelector('.toc');
    if (!toc) return;
    var links = Array.prototype.slice.call(toc.querySelectorAll('a[href^="#"]'));
    var details = toc.querySelector('details');
    var wide = window.matchMedia('(min-width: 64em)');

    if (details) {
      var syncOpen = function () { details.open = wide.matches; };
      syncOpen();
      wide.addEventListener('change', syncOpen);
      // Largo: l'indice non si chiude (il titolo non è un pulsante).
      details.addEventListener('toggle', function () { if (wide.matches && !details.open) details.open = true; });
      // Stretto: scelta una voce, l'indice si richiude.
      toc.addEventListener('click', function (e) {
        if (!wide.matches && e.target.closest && e.target.closest('a')) details.open = false;
      });
    }

    var items = [];
    links.forEach(function (a) {
      var target = doc.getElementById(decodeURIComponent(a.getAttribute('href').slice(1)));
      if (target) items.push({ link: a, target: target });
    });
    if (!items.length || typeof IntersectionObserver === 'undefined') return;

    var visible = new Set();
    var current = null;

    function setCurrent(item) {
      if (item === current) return;
      current = item;
      items.forEach(function (it) {
        if (it === item) it.link.setAttribute('aria-current', 'true');
        else it.link.removeAttribute('aria-current');
      });
    }

    function update() {
      var first = items.filter(function (it) { return visible.has(it.target); })[0];
      if (first) return setCurrent(first);
      // In fondo alla pagina l'ultima sezione può non arrivare mai in fascia: vince se nessun'altra è in fascia.
      if (window.innerHeight + window.scrollY >= doc.documentElement.scrollHeight - 2 && window.scrollY > 0) return setCurrent(items[items.length - 1]);
      // Nessuna sezione in fascia: l'ultima che sta sopra la fascia.
      var band = window.innerHeight * 0.25;
      var above = null;
      items.forEach(function (it) { if (it.target.getBoundingClientRect().top < band) above = it; });
      setCurrent(above);
    }

    // Si osservano le intestazioni: la sezione corrente è la prima intestazione nella fascia,
    // altrimenti l'ultima già superata.
    var io = new IntersectionObserver(function (entries) {
      entries.forEach(function (e) {
        if (e.isIntersecting) visible.add(e.target); else visible.delete(e.target);
      });
      update();
    }, { rootMargin: '-72px 0px -70% 0px', threshold: 0 });
    items.forEach(function (it) { io.observe(it.target); });
    window.addEventListener('scroll', function () { if (window.innerHeight + window.scrollY >= doc.documentElement.scrollHeight - 2) update(); }, { passive: true });
    update();
  })();
})();
