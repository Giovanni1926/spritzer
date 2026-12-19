// Stile condiviso dei mockup del restyle (studio: docs/studi/STUDIO-ESTETICA.md).
//
// Le formule dei toni sono quelle proposte per `src/entity/style.rs` (#97): ogni livello si
// ricava dai campi di `Theme` con `mix` (stessa funzione di `src/entity/theme.rs`), cosi' i 43
// temi non cambiano e nessun colore e' scritto a mano. I temi arrivano da `temi.js`, generato da
// `genera-mockup.ps1` leggendo `src/entity/theme.rs`.
//
// Una pagina sceglie il tema con `?tema=mocha|latte|darcula` (o il nome intero del tema).
(function (root) {
  'use strict';

  // ---- misure in DIP (1 DIP = 1 px CSS a 100%) ----
  const MISURE = {
    raggioControllo: 4, // pulsanti, campi, righe selezionate, tab del riquadro
    raggioPopup: 6, // menu, tooltip, popover, tab nella barra del titolo, selettore workspace
    raggioModale: 8, // impostazioni, launcher, Cerca file, scorciatoie, consumo
    raggioPane: 4, // angoli dei pane
    titoloH: 36, // barra del titolo con le tab
    tabH: 28, // tab nella barra del titolo
    tabMinW: 96,
    tabMaxW: 200,
    didascaliaW: 46, // controlli della finestra (riduci, ingrandisci, chiudi)
    pulsanteAppW: 32, // pulsanti dell'app nella barra del titolo
    intestazioneH: 22, // intestazione dei pane (oggi 20)
    statoH: 24, // barra di stato (oggi 22)
    sezioneH: 30,
    rigaH: 22,
    agenteH: 40,
    workspaceH: 36,
    vocemenuH: 24,
    campoH: 28,
    pulsanteH: 28,
    paneGap: 4, // spazio fra i pane (oggi 1)
    paneMargine: 4, // margine dell'area dei pane
    barraStato: 2, // barretta dello stato dell'agente in cima al pane
    pallino: 8,
    pallinoTab: 6,
    animMs: 120,
  };

  // ---- colori ----
  function mix(a, b, t) {
    const ch = (v, s) => (v >> s) & 0xff;
    const one = (s) => Math.min(255, Math.max(0, Math.round(ch(a, s) + (ch(b, s) - ch(a, s)) * t))) << s;
    return (one(16) | one(8) | one(0)) >>> 0;
  }

  function isDark(bg) {
    const r = (bg >> 16) & 0xff, g = (bg >> 8) & 0xff, b = bg & 0xff;
    return r * 299 + g * 587 + b * 114 < 128000;
  }

  function hex(v) {
    return '#' + v.toString(16).padStart(6, '0');
  }

  function rgba(v, a) {
    return `rgba(${(v >> 16) & 0xff}, ${(v >> 8) & 0xff}, ${v & 0xff}, ${a.toFixed(3)})`;
  }

  // Rapporto di contrasto WCAG (stessa formula del test `readable_contrast` di theme.rs).
  function contrasto(a, b) {
    const lin = (c) => {
      c /= 255;
      return c <= 0.03928 ? c / 12.92 : Math.pow((c + 0.055) / 1.055, 2.4);
    };
    const l = (v) => 0.2126 * lin((v >> 16) & 0xff) + 0.7152 * lin((v >> 8) & 0xff) + 0.0722 * lin(v & 0xff);
    const la = l(a), lb = l(b);
    return (Math.max(la, lb) + 0.05) / (Math.min(la, lb) + 0.05);
  }

  // Selezione del terminale: come `Theme::selection`.
  function selezione(t) {
    return mix(t.bg, t.ansi[4], isDark(t.bg) ? 0.4 : 0.25);
  }

  // Livelli di superficie e toni ricavati (proposta per `entity::style::Tones::of(&Theme)`).
  function toni(t) {
    const d = isDark(t.bg);
    // Scuri: un po' piu' chiaro dello sfondo (6% verso il testo, meno se il testo scenderebbe
    // sotto il contrasto 4.5, come in Solarized Dark); chiari: verso il bianco.
    let k = 0.06;
    while (d && k > 0 && contrasto(t.fg, mix(t.bg, t.fg, k)) < 4.5) k = Math.round((k - 0.01) * 100) / 100;
    const raised = d ? mix(t.bg, t.fg, k) : mix(t.bg, 0xffffff, 0.7);
    const hover = (sotto) => mix(sotto, t.fg, d ? 0.08 : 0.07);
    return {
      scuro: d,
      canvas: t.base, // fondo della finestra fra pane e colonne
      chrome: t.mantle, // barra del titolo, colonne, barra di stato
      pane: t.bg, // terminale e intestazione dei pane
      raised, // menu, popup, modali, tooltip
      selected: t.surface, // riga o tab selezionata (come oggi)
      hoverChrome: hover(t.mantle),
      hoverPane: hover(t.bg),
      hoverRaised: hover(raised),
      border: mix(t.bg, t.fg, d ? 0.12 : 0.16), // bordo neutro dei pane e separatori
      borderStrong: mix(t.bg, t.fg, d ? 0.22 : 0.26), // bordo di popup, campi e pulsanti
      accentSoft: mix(t.bg, t.accent, d ? 0.22 : 0.16), // interruttori accesi, match evidenziati
      disabled: mix(t.muted, t.bg, 0.4),
      onAccent: contrasto(t.base, t.accent) >= contrasto(0xffffff, t.accent) ? t.base : 0xffffff,
      ombra: d ? 1.0 : 0.6, // moltiplicatore delle alfa dell'ombra
      velo: d ? 0.55 : 0.4, // alfa del velo dietro le modali (colore `base`)
    };
  }

  // Ombra finta: rettangoli arrotondati semitrasparenti impilati (niente sfocatura, come si fa
  // con `fill_round` in Direct2D senza `ID2D1DeviceContext`). [scostamento y, allargamento, alfa]
  const OMBRA_POPUP = [[1, 0, 0.2], [3, 2, 0.1], [8, 6, 0.05]];
  const OMBRA_MODALE = [[2, 0, 0.24], [6, 3, 0.12], [16, 10, 0.06]];

  function ombraCss(strati, k) {
    return strati.map(([dy, s, a]) => `0 ${dy}px 0 ${s}px rgba(0,0,0,${(a * k).toFixed(3)})`).join(', ');
  }

  const ALIAS = { mocha: 'Catppuccin Mocha', latte: 'Catppuccin Latte', darcula: 'Darcula' };

  function tema(nome) {
    const n = (ALIAS[nome] || nome || 'Catppuccin Mocha').toLowerCase();
    return root.TEMI.find((t) => t.name.toLowerCase() === n) || root.TEMI[0];
  }

  function applica(t) {
    const s = document.documentElement.style;
    const o = toni(t);
    const set = (k, v) => s.setProperty('--' + k, typeof v === 'number' ? hex(v) : v);
    ['bg', 'fg', 'cursor', 'base', 'mantle', 'surface', 'muted', 'accent', 'ok', 'warn', 'err'].forEach((k) => set(k, t[k]));
    t.ansi.forEach((v, i) => set('ansi' + i, v));
    ['canvas', 'chrome', 'pane', 'raised', 'selected', 'hoverChrome', 'hoverPane', 'hoverRaised', 'border', 'borderStrong', 'accentSoft', 'disabled', 'onAccent'].forEach((k) =>
      set(k.replace(/[A-Z]/g, (c) => '-' + c.toLowerCase()), o[k]),
    );
    set('selezione', selezione(t));
    set('ombra-popup', ombraCss(OMBRA_POPUP, o.ombra));
    set('ombra-modale', ombraCss(OMBRA_MODALE, o.ombra));
    set('velo', rgba(t.base, o.velo));
    Object.entries(MISURE).forEach(([k, v]) => set(k.replace(/[A-Z]/g, (c) => '-' + c.toLowerCase()), v + 'px'));
    document.documentElement.dataset.tema = t.name;
    document.documentElement.classList.toggle('chiaro', !o.scuro);
  }

  function parametro(nome) {
    return new URLSearchParams(root.location ? root.location.search : '').get(nome);
  }

  root.Stile = { MISURE, mix, isDark, hex, rgba, contrasto, selezione, toni, tema, applica, parametro, OMBRA_POPUP, OMBRA_MODALE };

  if (root.document && root.TEMI) {
    applica(tema(parametro('tema')));
  }
})(typeof window !== 'undefined' ? window : globalThis);
