// Overlay di annotazione iniettato da spritzer (modello agentation.com). Funziona su qualsiasi
// pagina senza installare nulla nel progetto: si aggancia a document, disegna un'evidenziazione
// sull'elemento sotto il puntatore e raccoglie, al click, i dati dell'elemento più la nota.
//
// Supporta: modalità di selezione (elemento singolo, testo, più elementi, area trascinata),
// pausa di animazioni/video, note con segnaposto numerati sulla pagina (colore diverso per area
// e selezioni multiple), tipo e gravità della nota, componenti React (gerarchia + sorgente),
// pannello note, iframe same-origin e shadow DOM aperti. Il processo Rust è la fonte di verità:
// qui teniamo solo uno specchio e le note vengono lette via loadNotes / onScreenshot.
(function () {
  if (window.__spritzerLoaded) return;
  window.__spritzerLoaded = true;

  var host = window.chrome && window.chrome.webview;
  function post(obj) {
    try { host.postMessage(JSON.stringify(obj)); } catch (e) {}
  }

  // ---- stato ----
  var active = false;
  var mode = 'single';          // single | text | multi | area
  var paused = false;
  var detail = 1;               // 0 compatto, 1 standard, 2 dettagliato, 3 completo
  var notes = [];               // specchio delle note della pagina
  var seq = 0;
  function nextId() { return 'n' + Date.now().toString(36) + '_' + (++seq); }

  // ---- tema (colori dell'app, inviati da spritzer con setTheme / loadNotes) ----
  var T = {
    bg: '#1e1e2e', fg: '#cdd6f4', base: '#11111b', mantle: '#181825', surface: '#313244',
    muted: '#7f849c', accent: '#fab387', ok: '#a6e3a1', warn: '#f9e2af', err: '#f38ba8',
    info: '#89b4fa', magenta: '#f5c2e7', dark: true
  };
  var FONT = "13px/1.45 'Segoe UI',system-ui,sans-serif";

  // ---- lingua dell'interfaccia (arriva con setTheme, campo `lang`) ----
  var LANG = 'it';
  var TR = {
    'Compatto': 'Compact', 'Standard': 'Standard', 'Dettagliato': 'Detailed', 'Completo': 'Full',
    'Elemento': 'Element', 'Testo': 'Text', 'Più elementi': 'Multiple elements', 'Area': 'Area',
    'Annotazioni': 'Annotations', 'Fine selezione': 'Finish selection',
    'Riprendi animazioni': 'Resume animations', 'Ferma animazioni': 'Pause animations',
    'Note': 'Notes', 'Invia all\'agente ➜': 'Send to agent ➜', 'Copia negli appunti': 'Copy to clipboard',
    'Cosa va cambiato?': 'What should change?', 'Nuova nota': 'New note', 'Modifica nota': 'Edit note',
    'Salva': 'Save', 'Annulla': 'Cancel', 'Elimina': 'Delete',
    'Modifica': 'Edit',
    'Modifica il testo, il tipo o la gravità della nota': 'Edit the note text, type or severity',
    'Elimina la nota': 'Delete the note', '(nota vuota)': '(empty note)', 'con screenshot': 'with screenshot',
    'Risolte': 'Resolved', 'Rimuovi': 'Remove', 'Togli le note risolte da questo elenco': 'Remove resolved notes from this list',
    'Soluzione:': 'Solution:', '(nessuna spiegazione)': '(no explanation)',
    'Nessuna nota aperta: sono tutte risolte.': 'No open notes: they are all resolved.',
    'Nessuna nota su questa pagina.<br>Attiva «Annota» (matita nella barra del browser), scegli cosa selezionare e clicca sulla pagina.': 'No notes on this page.<br>Turn on «Annotate» (pencil in the browser bar), choose what to select and click on the page.',
    'Il testo comparirà qui appena aggiungi una nota.': 'The text will appear here as soon as you add a note.',
    'Destinazione:': 'Destination:', 'pane attivo': 'active pane',
    '(il terminale selezionato in spritzer)': '(the terminal selected in spritzer)',
    'Trascina per spostare': 'Drag to move', 'Note su questa pagina': 'Notes on this page',
    'Chiudi il pannello (le note restano)': 'Close the panel (the notes are kept)',
    'Testo per l\'agente': 'Text for the agent', 'Dettaglio': 'Detail',
    '«Invia» incolla il testo in quel terminale': '«Send» pastes the text into that terminal',
    'senza premere Invio': 'without pressing Enter',
    'lo rivedi e lo mandi tu. «Copia» lo mette negli appunti per incollarlo dove vuoi.': 'you review it and send it yourself. «Copy» puts it on the clipboard so you can paste it anywhere.',
    'Copia il testo qui sopra negli appunti di Windows': 'Copy the text above to the Windows clipboard',
    'Incolla il testo qui sopra nel pane attivo di spritzer': 'Paste the text above into the active spritzer pane',
    'Trascina per spostare la barra': 'Drag to move the bar',
    'Chiudi la selezione multipla e scrivi la nota': 'Finish the multiple selection and write the note',
    'Ferma animazioni e video per annotare un fotogramma preciso': 'Pause animations and videos to annotate an exact frame',
    'Mostra le note e il testo che verrà inviato all\'agente': 'Show the notes and the text that will be sent to the agent',
    'Incolla le note nel pane attivo di spritzer (senza premere Invio)': 'Paste the notes into the active spritzer pane (without pressing Enter)',
    'Esci dalla modalità annotazione (Esc)': 'Exit annotation mode (Esc)',
    'Clicca un elemento della pagina (pulsante, testo, immagine…) per scrivere una nota su di lui.': 'Click an element on the page (button, text, image…) to write a note about it.',
    'Seleziona col mouse una frase: finisce nella nota insieme all\'elemento che la contiene.': 'Select a sentence with the mouse: it goes into the note together with the element that contains it.',
    'Clicca più elementi uno dopo l\'altro, poi «Fine selezione» (o Invio) per una nota unica.': 'Click several elements one after another, then «Finish selection» (or Enter) for a single note.',
    'Trascina per disegnare un rettangolo sulla zona da commentare.': 'Drag to draw a rectangle on the area to comment.',
    'Nota, URL e selettore CSS dell\'elemento.': 'Note, URL and CSS selector of the element.',
    'In più: tag, classi, testo vicino, posizione e stili calcolati.': 'Plus: tag, classes, nearby text, position and computed styles.',
    'In più: tipo e gravità, componente React e file sorgente.': 'Plus: type and severity, React component and source file.',
    'In più: percorso dello screenshot di ogni nota.': 'Plus: screenshot path for each note.',
    'Esc per uscire': 'Esc to exit', 'il testo va': 'the text goes',
    'al pane attivo di spritzer': 'to the active spritzer pane',
    'al pane «{}» di spritzer': 'to the «{}» pane of spritzer',
    'Nessuna nota aperta da inviare: annota prima qualcosa sulla pagina.': 'No open notes to send: annotate something on the page first.',
    'Nessuna nota aperta da copiare.': 'No open notes to copy.',
    'Testo copiato negli appunti.': 'Text copied to the clipboard.',
    'Testo incollato nel pane attivo di spritzer: controlla e premi Invio là.': 'Text pasted into the active spritzer pane: check it and press Enter there.',
    'Testo incollato nel pane «{}» di spritzer: controlla e premi Invio là.': 'Text pasted into the «{}» pane of spritzer: check it and press Enter there.',
    'elemento selezionato': 'element selected', 'elementi selezionati': 'elements selected',
    'continua a cliccare, poi «Fine selezione» o Invio.': 'keep clicking, then «Finish selection» or Enter.',
    '✓ Nota risolta: ': '✓ Note resolved: ', '✓ Nota {} risolta': '✓ Note {} resolved',
    'Pagina: ': 'Page: ', '(senza titolo)': '(untitled)', '(fuori vista)': '(out of view)',
    'Note aperte su questa pagina: {}': 'Open notes on this page: {}', '(strumento browser_notes)': '(browser_notes tool)',
    '--- testo visibile ---': '--- visible text ---',
    'titolo': 'heading', 'pulsante': 'button', 'link': 'link', 'casella di controllo': 'checkbox',
    'pulsante di opzione': 'radio button', 'scheda': 'tab', 'voce di menu': 'menu item', 'opzione': 'option',
    'campo di testo': 'text field', 'campo di ricerca': 'search field', 'menu a tendina': 'dropdown',
    'elenco di scelta': 'listbox', 'interruttore': 'switch', 'cursore': 'slider', 'campo numerico': 'number field',
    'finestra di dialogo': 'dialog', 'finestra di avviso': 'alert dialog', 'avviso': 'alert', 'immagine': 'image',
    'elemento di elenco': 'list item', 'elenco': 'list', 'navigazione': 'navigation',
    'intestazione della pagina': 'page header', 'piè di pagina': 'page footer', 'contenuto principale': 'main content',
    'barra laterale': 'sidebar', 'modulo': 'form', 'sezione': 'section', 'articolo': 'article', 'tabella': 'table',
    'riga': 'row', 'cella': 'cell', 'intestazione di colonna': 'column header', 'menu': 'menu',
    'barra dei menu': 'menu bar', 'gruppo di schede': 'tab list', 'pannello': 'panel',
    'barra di avanzamento': 'progress bar', 'suggerimento': 'tooltip', 'stato': 'status',
    'campo email': 'email field', 'campo password': 'password field', 'campo telefono': 'phone field',
    'campo URL': 'URL field', 'campo data': 'date field', 'campo ora': 'time field', 'scelta file': 'file picker',
    'selettore colore': 'color picker', 'paragrafo': 'paragraph', 'testo': 'text', 'contenitore': 'container',
    'intestazione': 'header', 'etichetta': 'label', 'icona': 'icon', 'riquadro incorporato': 'embedded frame',
    'area di disegno': 'canvas', 'blocco di codice': 'code block', 'codice': 'code', 'citazione': 'quote',
    'testo in grassetto': 'bold text', 'testo in corsivo': 'italic text', 'riepilogo espandibile': 'expandable summary',
    'sezione espandibile': 'expandable section', 'gruppo di campi': 'field group', 'titolo del gruppo': 'group title',
    'figura': 'figure', 'didascalia': 'caption', 'linea di separazione': 'separator', 'pagina': 'page',
    'corpo della pagina': 'page body', 'video': 'video', 'audio': 'audio',
    '(selezionato)': '(selected)', '(non selezionato)': '(not selected)', '(compilato)': '(filled)',
    '(vuoto)': '(empty)', '(aperto)': '(open)', '(chiuso)': '(closed)', '(disattivato)': '(disabled)',
    'sotto il titolo «': 'under the heading «', 'dentro un iframe': 'inside an iframe',
    'nel componente <': 'in component <', 'testo «{}» in {}': 'text «{}» in {}',
    '{} elementi: {}': '{} elements: {}', 'area di {}×{} px': 'area of {}×{} px', ' che contiene: ': ' containing: ',
    '(valore «': '(value «', '(scelto «': '(selected «'
  };
  function _(s) { return (LANG === 'en' && TR[s]) || s; }
  // Tipo e gravità delle note: salvati in italiano (così li legge anche l'agente), mostrati nella lingua
  // dell'interfaccia. Tabella a parte perché «suggerimento» come gravità non è «tooltip» come ruolo.
  var KIND_EN = {
    fix: 'fix', modifica: 'change', domanda: 'question',
    bloccante: 'blocking', importante: 'important', suggerimento: 'suggestion'
  };
  function kindLabel(s) { return (LANG === 'en' && KIND_EN[s]) || s; }
  function _f(s, vals) {
    var out = _(s);
    for (var i = 0; i < vals.length; i++) out = out.replace('{}', vals[i]);
    return out;
  }
  function alpha(hex, a) {
    var n = parseInt(String(hex).slice(1), 16);
    return 'rgba(' + ((n >> 16) & 255) + ',' + ((n >> 8) & 255) + ',' + (n & 255) + ',' + a + ')';
  }
  // Testo leggibile sopra un colore pieno (accento, errore...).
  function onColor() { return T.dark ? T.base : '#ffffff'; }
  // Pulsante: 'normal' | 'primary' | 'danger' | 'on' (attivo) | 'ok'.
  function btnCss(kind) {
    var bg = T.mantle, fg = T.fg, bd = T.surface;
    if (kind === 'primary') { bg = T.accent; fg = onColor(); bd = T.accent; }
    else if (kind === 'danger') { bg = T.err; fg = onColor(); bd = T.err; }
    else if (kind === 'on') { bg = T.surface; fg = T.accent; bd = T.accent; }
    else if (kind === 'ok') { bg = T.ok; fg = onColor(); bd = T.ok; }
    return 'padding:3px 10px;margin:0;border:1px solid ' + bd + ';background:' + bg + ';color:' + fg +
      ';border-radius:3px;cursor:pointer;font:' + FONT + ';white-space:nowrap;';
  }
  function inputCss() {
    return 'background:' + T.bg + ';color:' + T.fg + ';border:1px solid ' + T.surface +
      ';border-radius:3px;font:' + FONT + ';padding:4px 6px;outline:none;color-scheme:' + (T.dark ? 'dark' : 'light') + ';';
  }
  function cardCss() {
    return 'background:' + T.mantle + ';color:' + T.fg + ';border:1px solid ' + T.surface +
      ';border-radius:4px;font:' + FONT + ';box-shadow:0 6px 24px rgba(0,0,0,' + (T.dark ? 0.45 : 0.18) + ');';
  }
  function markerColor(n) { return n.mode === 'area' ? T.ok : (n.mode === 'multi' ? T.magenta : T.accent); }

  var DETAIL_LABELS = ['Compatto', 'Standard', 'Dettagliato', 'Completo'];
  var MODE_LABELS = { single: 'Elemento', text: 'Testo', multi: 'Più elementi', area: 'Area' };

  // ---- elementi UI ----
  var hoverBox = null, hoverLabel = null;
  var selectedBox = null;
  var multiBoxes = [];
  var multiEls = [];
  var areaBox = null;
  var dragStart = null;
  var editor = null;
  var editingId = null;
  var panel = null;
  var bar = null;
  var markerLayer = null;

  // ---- pausa animazioni/video ----
  var savedAnimations = null;
  var pausedMedia = [];

  function ui(html, cssText) {
    var d = document.createElement('div');
    d.setAttribute('data-spritzer-ui', '1');
    // Sopra i livelli di evidenziazione (2147483646), che altrimenti coprirebbero barra e pannelli.
    d.style.cssText = 'position:fixed;z-index:2147483647;box-sizing:border-box;pointer-events:auto;' + (cssText || '');
    d.innerHTML = html;
    (document.body || document.documentElement).appendChild(d);
    return d;
  }

  function ensureLayer(kind) {
    var d = document.createElement('div');
    d.setAttribute('data-spritzer-ui', '1');
    if (kind === 'absolute') {
      d.style.cssText = 'position:absolute;z-index:2147483646;pointer-events:none;box-sizing:border-box;left:0;top:0;';
    } else {
      d.style.cssText = 'position:fixed;z-index:2147483646;pointer-events:none;box-sizing:border-box;';
    }
    (document.body || document.documentElement).appendChild(d);
    return d;
  }

  function isOurUI(el) {
    return !!(el && el.closest && el.closest('[data-spritzer-ui]'));
  }

  // ---- descrizione / selettore / stili ----
  function describe(el) {
    var tag = el && el.tagName ? el.tagName.toLowerCase() : '';
    var cls = el && typeof el.className === 'string' ? el.className : '';
    var text = '';
    if (el && el.textContent) text = el.textContent.trim().replace(/\s+/g, ' ').slice(0, 120);
    return { tag: tag, cls: cls, text: text };
  }

  // ---- descrizione leggibile (ruolo, nome, stato, posizione) ----
  // Usata nelle note, nell'evidenziazione al passaggio e nell'istantanea MCP: deve dire a una
  // persona e a un agente *quale* elemento è, senza dover leggere il selettore.
  var ROLE_NAMES = {
    button: 'pulsante', link: 'link', checkbox: 'casella di controllo', radio: 'pulsante di opzione',
    tab: 'scheda', menuitem: 'voce di menu', menuitemcheckbox: 'voce di menu', option: 'opzione',
    textbox: 'campo di testo', searchbox: 'campo di ricerca', combobox: 'menu a tendina', listbox: 'elenco di scelta',
    switch: 'interruttore', slider: 'cursore', spinbutton: 'campo numerico', dialog: 'finestra di dialogo',
    alertdialog: 'finestra di avviso', alert: 'avviso', img: 'immagine', heading: 'titolo', listitem: 'elemento di elenco',
    list: 'elenco', navigation: 'navigazione', banner: 'intestazione della pagina', contentinfo: 'piè di pagina',
    main: 'contenuto principale', complementary: 'barra laterale', form: 'modulo', region: 'sezione', article: 'articolo',
    table: 'tabella', row: 'riga', cell: 'cella', columnheader: 'intestazione di colonna', menu: 'menu', menubar: 'barra dei menu',
    tablist: 'gruppo di schede', tabpanel: 'pannello', progressbar: 'barra di avanzamento', tooltip: 'suggerimento', status: 'stato'
  };
  var INPUT_NAMES = {
    email: 'campo email', password: 'campo password', search: 'campo di ricerca', number: 'campo numerico',
    tel: 'campo telefono', url: 'campo URL', date: 'campo data', time: 'campo ora', file: 'scelta file',
    range: 'cursore', color: 'selettore colore'
  };
  var TAG_ROLES = {
    button: 'button', select: 'combobox', textarea: 'textbox', img: 'img', nav: 'navigation', main: 'main',
    aside: 'complementary', form: 'form', article: 'article', table: 'table', tr: 'row', td: 'cell', th: 'columnheader',
    ul: 'list', ol: 'list', li: 'listitem', dialog: 'dialog', progress: 'progressbar', h1: 'heading', h2: 'heading',
    h3: 'heading', h4: 'heading', h5: 'heading', h6: 'heading'
  };
  var TAG_NAMES = {
    p: 'paragrafo', span: 'testo', div: 'contenitore', section: 'sezione', header: 'intestazione', footer: 'piè di pagina',
    label: 'etichetta', svg: 'icona', video: 'video', audio: 'audio', iframe: 'riquadro incorporato', canvas: 'area di disegno',
    pre: 'blocco di codice', code: 'codice', blockquote: 'citazione', strong: 'testo in grassetto', em: 'testo in corsivo',
    summary: 'riepilogo espandibile', details: 'sezione espandibile', fieldset: 'gruppo di campi', legend: 'titolo del gruppo',
    figure: 'figura', figcaption: 'didascalia', hr: 'linea di separazione', html: 'pagina', body: 'corpo della pagina'
  };

  function clip(t, n) {
    t = String(t || '').replace(/\s+/g, ' ').trim();
    n = n || 60;
    return t.length > n ? t.slice(0, n - 1) + '…' : t;
  }

  function roleOf(el) {
    var r = el.getAttribute && el.getAttribute('role');
    if (r) return r.split(' ')[0];
    var tag = el.tagName.toLowerCase();
    if (tag === 'a' && el.hasAttribute('href')) return 'link';
    if (tag === 'input') {
      var t = (el.getAttribute('type') || 'text').toLowerCase();
      if (t === 'button' || t === 'submit' || t === 'reset' || t === 'image') return 'button';
      if (t === 'checkbox') return 'checkbox';
      if (t === 'radio') return 'radio';
      if (t === 'range') return 'slider';
      if (t === 'search') return 'searchbox';
      if (t === 'hidden') return '';
      return 'textbox';
    }
    if (tag === 'header' && !el.closest('article,section,main,aside,nav')) return 'banner';
    if (tag === 'footer' && !el.closest('article,section,main,aside,nav')) return 'contentinfo';
    if (tag === 'section' && (el.getAttribute('aria-label') || el.getAttribute('aria-labelledby'))) return 'region';
    return TAG_ROLES[tag] || '';
  }

  function textOfIds(ids, doc) {
    return ids.split(/\s+/).map(function (id) { var e = doc.getElementById(id); return e ? e.textContent : ''; }).join(' ');
  }

  // Nome accessibile (semplificato): aria-label, aria-labelledby, <label>, alt, title, placeholder, testo.
  function nameOf(el) {
    var doc = el.ownerDocument || document;
    var v = el.getAttribute('aria-label');
    if (v) return clip(v);
    v = el.getAttribute('aria-labelledby');
    if (v) { v = textOfIds(v, doc); if (v.trim()) return clip(v); }
    var tag = el.tagName.toLowerCase();
    if (tag === 'input' || tag === 'select' || tag === 'textarea') {
      if (el.id) {
        try { var l = doc.querySelector('label[for="' + CSS.escape(el.id) + '"]'); if (l && l.textContent.trim()) return clip(l.textContent); } catch (e) {}
      }
      var wrap = el.closest('label');
      if (wrap && wrap.textContent.trim()) return clip(wrap.textContent);
      var t = (el.getAttribute('type') || '').toLowerCase();
      if ((t === 'submit' || t === 'button' || t === 'reset') && el.value) return clip(el.value);
      if (el.placeholder) return clip(el.placeholder);
      if (el.getAttribute('title')) return clip(el.getAttribute('title'));
      if (el.name) return clip(el.name);
      return '';
    }
    if (tag === 'img') return clip(el.getAttribute('alt') || el.getAttribute('title') || '');
    if (tag === 'svg') {
      var tt = el.querySelector('title');
      return clip(tt ? tt.textContent : '');
    }
    var text = el.innerText !== undefined ? el.innerText : el.textContent;
    if (text && text.trim()) return clip(text);
    var img = el.querySelector && el.querySelector('img[alt]');
    if (img && img.getAttribute('alt')) return clip(img.getAttribute('alt'));
    return clip(el.getAttribute('title') || '');
  }

  function shortHref(el) {
    try {
      var u = new URL(el.getAttribute('href'), location.href);
      if (u.origin === location.origin) return u.pathname + u.search + u.hash;
      return u.host + u.pathname;
    } catch (e) { return el.getAttribute('href') || ''; }
  }

  // «pulsante «Salva» (disattivato)», «campo email «Email» (vuoto)», «link «Home» → /home».
  function labelOf(el) {
    if (!el || el.nodeType !== 1) return '';
    var tag = el.tagName.toLowerCase();
    var role = roleOf(el);
    var kind = _(ROLE_NAMES[role] || TAG_NAMES[tag] || ('<' + tag + '>'));
    if (role === 'heading') {
      var lvl = /^h[1-6]$/.test(tag) ? tag : ('h' + (el.getAttribute('aria-level') || '?'));
      kind = _('titolo') + ' ' + lvl;
    }
    if (tag === 'input') {
      var it = (el.getAttribute('type') || 'text').toLowerCase();
      if (INPUT_NAMES[it]) kind = _(INPUT_NAMES[it]);
    }
    var name = nameOf(el);
    var out = kind + (name ? ' «' + name + '»' : '');
    if (!name && (kind === _('contenitore') || kind === _('testo') || kind.charAt(0) === '<')) {
      var cls = typeof el.className === 'string' ? el.className.trim().split(/\s+/).slice(0, 2).join('.') : '';
      if (el.id) out += ' #' + el.id; else if (cls) out += ' .' + cls;
    }
    if (role === 'link') out += ' → ' + shortHref(el);
    if (tag === 'input' || tag === 'textarea') {
      var t2 = (el.getAttribute('type') || '').toLowerCase();
      if (t2 === 'checkbox' || t2 === 'radio') out += el.checked ? ' ' + _('(selezionato)') : ' ' + _('(non selezionato)');
      else if (t2 === 'password') out += el.value ? ' ' + _('(compilato)') : ' ' + _('(vuoto)');
      else if (t2 !== 'submit' && t2 !== 'button' && t2 !== 'reset') out += el.value ? ' ' + _('(valore «') + clip(el.value, 40) + '»)' : ' ' + _('(vuoto)');
    }
    if (tag === 'select' && el.selectedOptions && el.selectedOptions[0]) out += ' ' + _('(scelto «') + clip(el.selectedOptions[0].textContent, 40) + '»)';
    if (el.getAttribute('aria-checked') === 'true' || el.getAttribute('aria-selected') === 'true') out += ' ' + _('(selezionato)');
    if (el.getAttribute('aria-expanded') === 'true') out += ' ' + _('(aperto)');
    if (el.getAttribute('aria-expanded') === 'false') out += ' ' + _('(chiuso)');
    if (el.disabled || el.getAttribute('aria-disabled') === 'true') out += ' ' + _('(disattivato)');
    return out;
  }

  // Titolo più vicino che precede l'elemento nel documento (entro un limite di passi).
  function headingBefore(el) {
    var cur = el, steps = 0;
    while (cur && cur.nodeType === 1 && steps < 400) {
      var sib = cur.previousElementSibling;
      while (sib && steps < 400) {
        steps++;
        if (/^H[1-6]$/.test(sib.tagName)) return sib;
        var inner = sib.querySelectorAll ? sib.querySelectorAll('h1,h2,h3,h4,h5,h6') : [];
        if (inner.length) return inner[inner.length - 1];
        sib = sib.previousElementSibling;
      }
      cur = cur.parentElement;
    }
    return null;
  }

  // «modulo «Login» › sezione «Impostazioni» › sotto il titolo «Account»».
  function contextOf(el) {
    var parts = [];
    var cur = el.parentElement;
    while (cur && cur.tagName !== 'BODY' && parts.length < 3) {
      var role = roleOf(cur);
      var tag = cur.tagName.toLowerCase();
      var land = ['banner', 'navigation', 'main', 'complementary', 'contentinfo', 'form', 'dialog', 'alertdialog', 'region', 'article', 'table', 'menu', 'tabpanel'].indexOf(role) >= 0 || tag === 'section' || tag === 'header' || tag === 'footer';
      if (land) {
        var n = cur.getAttribute('aria-label') || (cur.getAttribute('aria-labelledby') ? textOfIds(cur.getAttribute('aria-labelledby'), cur.ownerDocument) : '');
        if (!n && role !== 'main') { var h = cur.querySelector('h1,h2,h3,h4,h5,h6,legend,caption'); if (h) n = h.textContent; }
        var kind = _(ROLE_NAMES[role] || TAG_NAMES[tag] || tag);
        parts.unshift(kind + (n && n.trim() ? ' «' + clip(n, 40) + '»' : ''));
      }
      cur = cur.parentElement;
    }
    var hb = headingBefore(el);
    if (hb && hb !== el && !el.contains(hb)) {
      var ht = clip(hb.textContent, 50);
      if (ht && parts.join(' ').indexOf('«' + ht + '»') < 0) parts.push(_('sotto il titolo «') + ht + '»');
    }
    if (el.ownerDocument && el.ownerDocument !== document) parts.unshift(_('dentro un iframe'));
    var root = el.getRootNode && el.getRootNode();
    if (root && root !== document && root.host) parts.unshift(_('nel componente <') + root.host.tagName.toLowerCase() + '>');
    return parts.join(' › ');
  }

  function isVisible(el) {
    var r = el.getBoundingClientRect();
    if (r.width < 1 || r.height < 1) return false;
    var cs = getComputedStyle(el);
    return cs.visibility !== 'hidden' && cs.display !== 'none' && Number(cs.opacity) > 0.05;
  }

  var INTERESTING = 'a[href],button,input:not([type=hidden]),select,textarea,summary,[role=button],[role=link],[role=checkbox],[role=radio],[role=tab],[role=menuitem],[role=switch],[role=option],[role=combobox],[role=textbox],[role=slider],[contenteditable=""],[contenteditable=true],img[alt],h1,h2,h3,h4,h5,h6';

  // Elementi significativi dentro un rettangolo (coordinate del documento).
  function elementsInRect(r) {
    var out = [];
    var all = document.querySelectorAll(INTERESTING);
    for (var i = 0; i < all.length && out.length < 8; i++) {
      var el = all[i];
      if (isOurUI(el) || !isVisible(el)) continue;
      var d = docRect(el);
      if (d.x < r.x + r.w && d.x + d.w > r.x && d.y < r.y + r.h && d.y + d.h > r.y) out.push(labelOf(el));
    }
    return out;
  }

  function buildSelector(el) {
    if (!el || el.nodeType !== 1) return '';
    var attrs = ['data-testid', 'data-test', 'data-test-id', 'data-cy', 'data-qa', 'data-component', 'data-component-name', 'aria-label', 'data-id'];
    for (var i = 0; i < attrs.length; i++) {
      var v = el.getAttribute && el.getAttribute(attrs[i]);
      if (v) return '[' + attrs[i] + '="' + v.replace(/"/g, '\\"') + '"]';
    }
    if (el.id) return '#' + el.id;
    if (el.name) return el.tagName.toLowerCase() + '[name="' + el.name.replace(/"/g, '\\"') + '"]';
    var parts = [];
    var cur = el;
    while (cur && cur.nodeType === 1 && cur !== document.body) {
      var sel = cur.tagName.toLowerCase();
      if (cur.id) { parts.unshift('#' + cur.id); break; }
      if (cur.parentElement) {
        var siblings = Array.prototype.filter.call(cur.parentElement.children, function (c) { return c.tagName === cur.tagName; });
        if (siblings.length > 1) sel += ':nth-of-type(' + (Array.prototype.indexOf.call(cur.parentElement.children, cur) + 1) + ')';
      }
      parts.unshift(sel);
      cur = cur.parentElement;
    }
    return parts.join(' > ');
  }

  // Selettore che attraversa anche gli shadow root aperti (leggibile, non per forza CSS valido).
  function elSelector(el) {
    var base = buildSelector(el);
    var host = el.getRootNode && el.getRootNode();
    if (!host || host === document) return base;
    var prefix = '';
    var h = host.host;
    var chain = [];
    while (h) {
      chain.unshift(buildSelector(h));
      var root = h.getRootNode && h.getRootNode();
      if (!root || root === document) break;
      h = root.host;
    }
    if (chain.length) prefix = chain.join(' > ') + ' > (shadow) > ';
    return prefix + base;
  }

  function computedStyles(el) {
    var s = getComputedStyle(el);
    var keys = ['display', 'position', 'color', 'background-color', 'font-size', 'font-weight', 'padding', 'margin', 'border', 'cursor', 'overflow', 'visibility'];
    var out = {};
    for (var i = 0; i < keys.length; i++) {
      try { out[keys[i]] = s.getPropertyValue(keys[i]); } catch (e) {}
    }
    return out;
  }

  // ---- componenti React (gerarchia + sorgente) ----
  function reactInfo(el) {
    if (!el) return { react: '', source: '' };
    var fiber = null;
    var keys = Object.keys(el);
    for (var i = 0; i < keys.length; i++) {
      var k = keys[i];
      if (k.indexOf('__reactFiber$') === 0 || k.indexOf('__reactInternalInstance$') === 0) {
        fiber = el[k];
        break;
      }
    }
    if (!fiber) return { react: '', source: '' };
    var chain = [];
    var source = '';
    var cur = fiber;
    var guard = 0;
    while (cur && guard++ < 100) {
      var t = cur.type;
      var name = '';
      if (typeof t === 'function') name = t.displayName || t.name || '';
      else if (typeof t === 'string') name = t;
      else if (t && typeof t === 'object') name = t.displayName || t.name || '';
      if (name && chain.indexOf(name) === -1) chain.push(name);
      if (!source && cur._debugSource && cur._debugSource.fileName) {
        source = cur._debugSource.fileName + ':' + (cur._debugSource.lineNumber || 0);
      }
      if (!source && t && t._debugSource && t._debugSource.fileName) {
        source = t._debugSource.fileName + ':' + (t._debugSource.lineNumber || 0);
      }
      cur = cur.return;
    }
    return { react: chain.join(' > '), source: source };
  }

  // ---- coordinate e iframe/shadow DOM ----
  function frameOffset(el) {
    var x = 0, y = 0;
    var win = el.ownerDocument && el.ownerDocument.defaultView;
    while (win && win !== window) {
      var fe = win.frameElement;
      if (!fe) break;
      var r = fe.getBoundingClientRect();
      x += r.left;
      y += r.top;
      win = fe.ownerDocument ? fe.ownerDocument.defaultView : null;
    }
    return { x: x, y: y };
  }

  // Rettangolo dell'elemento in coordinate del documento top (per i segnaposto e lo screenshot).
  function docRect(el) {
    var r = el.getBoundingClientRect();
    var off = frameOffset(el);
    return {
      x: r.left + off.x + window.scrollX,
      y: r.top + off.y + window.scrollY,
      w: r.width,
      h: r.height
    };
  }

  // Elemento più profondo sotto (x,y) relativi a `doc`, attraversando shadow root aperti e
  // iframe same-origin. Gli iframe cross-origin non sono attraversabili: restituisce l'iframe.
  function elementAtPoint(x, y, doc) {
    doc = doc || document;
    var el = doc.elementFromPoint(x, y);
    if (!el) return null;
    while (el && el.shadowRoot) {
      var inner = el.shadowRoot.elementFromPoint(x, y);
      if (!inner || inner === el) break;
      el = inner;
    }
    if (el && el.tagName === 'IFRAME') {
      try {
        var idoc = el.contentDocument;
        if (idoc) {
          var r = el.getBoundingClientRect();
          var deep = elementAtPoint(x - r.left, y - r.top, idoc);
          if (deep) return deep;
        }
      } catch (e) {}
    }
    return el;
  }

  // ---- raccolta dati nota ----
  function dataFromEl(el, mode, textOverride) {
    var d = describe(el);
    var r = docRect(el);
    var ri = reactInfo(el);
    return {
      selector: elSelector(el),
      tag: d.tag,
      classes: d.cls,
      text: textOverride !== undefined ? textOverride : d.text,
      label: textOverride !== undefined ? _f('testo «{}» in {}', [clip(textOverride, 80), labelOf(el)]) : labelOf(el),
      context: contextOf(el),
      pos: { x: Math.round(r.x), y: Math.round(r.y), w: Math.round(r.w), h: Math.round(r.h) },
      styles: computedStyles(el),
      mode: mode,
      react: ri.react,
      source: ri.source,
      clip: { x: Math.round(r.x), y: Math.round(r.y), w: Math.round(r.w), h: Math.round(r.h) }
    };
  }

  function dataFromMulti(els) {
    var rects = els.map(docRect);
    var x0 = Infinity, y0 = Infinity, x1 = -Infinity, y1 = -Infinity;
    for (var i = 0; i < rects.length; i++) {
      x0 = Math.min(x0, rects[i].x); y0 = Math.min(y0, rects[i].y);
      x1 = Math.max(x1, rects[i].x + rects[i].w); y1 = Math.max(y1, rects[i].y + rects[i].h);
    }
    var sels = [], texts = [], reacts = [], srcs = [];
    for (var j = 0; j < els.length; j++) {
      sels.push(elSelector(els[j]));
      var dd = describe(els[j]);
      if (dd.text) texts.push(dd.text);
      var ri = reactInfo(els[j]);
      if (ri.react) reacts.push(ri.react);
      if (ri.source) srcs.push(ri.source);
    }
    var lbls = els.map(labelOf);
    var ctx0 = contextOf(els[0]);
    return {
      selector: sels.join(' | '),
      tag: 'multi',
      classes: '',
      text: texts.join(' · '),
      label: _f('{} elementi: {}', [els.length, lbls.join('; ')]),
      context: ctx0,
      pos: { x: Math.round(x0), y: Math.round(y0), w: Math.round(x1 - x0), h: Math.round(y1 - y0) },
      styles: '',
      mode: 'multi',
      react: reacts.join(' | '),
      source: srcs.join(' | '),
      clip: { x: Math.round(x0), y: Math.round(y0), w: Math.round(x1 - x0), h: Math.round(y1 - y0) }
    };
  }

  function dataFromArea(r) {
    return {
      selector: '',
      tag: 'area',
      classes: '',
      text: '',
      label: _f('area di {}×{} px', [Math.round(r.w), Math.round(r.h)]) + (function () { var e = elementsInRect(r); return e.length ? _(' che contiene: ') + e.join('; ') : ''; })(),
      context: '',
      pos: { x: Math.round(r.x), y: Math.round(r.y), w: Math.round(r.w), h: Math.round(r.h) },
      styles: '',
      mode: 'area',
      react: '',
      source: '',
      clip: { x: Math.round(r.x), y: Math.round(r.y), w: Math.round(r.w), h: Math.round(r.h) }
    };
  }

  // ---- evidenziazione ----
  function showHover(el) {
    if (!hoverBox) {
      hoverBox = ensureLayer('absolute');
      hoverLabel = ensureLayer('absolute');
      hoverLabel.style.cssText += 'padding:2px 7px;border-radius:3px;white-space:nowrap;';
    }
    hoverLabel.style.color = T.fg;
    hoverLabel.style.background = T.base;
    hoverLabel.style.border = '1px solid ' + T.accent;
    hoverLabel.style.font = FONT;
    var r = docRect(el);
    hoverBox.style.left = r.x + 'px';
    hoverBox.style.top = r.y + 'px';
    hoverBox.style.width = r.w + 'px';
    hoverBox.style.height = r.h + 'px';
    hoverBox.style.outline = '2px solid ' + T.accent;
    hoverBox.style.background = alpha(T.accent, 0.14);
    var ctx = contextOf(el);
    hoverLabel.textContent = labelOf(el) + (ctx ? '   ·   ' + ctx : '');
    hoverLabel.style.left = r.x + 'px';
    hoverLabel.style.top = Math.max(0, r.y - 24) + 'px';
  }

  function hideHover() {
    if (hoverBox) { hoverBox.style.outline = 'none'; hoverBox.style.background = 'transparent'; }
    if (hoverLabel) hoverLabel.textContent = '';
  }

  function showSelectedRect(r) {
    if (!selectedBox) selectedBox = ensureLayer('absolute');
    selectedBox.style.outline = '2px solid ' + T.info;
    selectedBox.style.background = alpha(T.info, 0.15);
    selectedBox.style.left = r.x + 'px';
    selectedBox.style.top = r.y + 'px';
    selectedBox.style.width = r.w + 'px';
    selectedBox.style.height = r.h + 'px';
  }

  function clearSelectedRect() {
    if (selectedBox) selectedBox.style.outline = 'none';
  }

  function showMultiBox(el) {
    var b = ensureLayer('absolute');
    b.style.outline = '2px solid ' + T.magenta;
    b.style.background = alpha(T.magenta, 0.18);
    var r = docRect(el);
    b.style.left = r.x + 'px'; b.style.top = r.y + 'px';
    b.style.width = r.w + 'px'; b.style.height = r.h + 'px';
    multiBoxes.push(b);
  }

  function clearMultiBoxes() {
    for (var i = 0; i < multiBoxes.length; i++) multiBoxes[i].parentNode.removeChild(multiBoxes[i]);
    multiBoxes = [];
    multiEls = [];
  }

  // ---- pausa/ripresa ----
  function pauseAnimations() {
    if (paused) return;
    paused = true;
    try {
      savedAnimations = document.getAnimations();
      for (var i = 0; i < savedAnimations.length; i++) { try { savedAnimations[i].pause(); } catch (e) {} }
    } catch (e) { savedAnimations = []; }
    var style = document.createElement('style');
    style.id = '__spritzerPause';
    style.textContent = '*{animation-play-state:paused !important;}';
    (document.head || document.documentElement).appendChild(style);
    pausedMedia = [];
    var media = document.querySelectorAll('video,audio');
    for (var j = 0; j < media.length; j++) {
      var m = media[j];
      if (!m.paused) { m.pause(); pausedMedia.push(m); }
    }
  }

  function resumeAnimations() {
    if (!paused) return;
    paused = false;
    if (savedAnimations) {
      for (var i = 0; i < savedAnimations.length; i++) { try { savedAnimations[i].play(); } catch (e) {} }
      savedAnimations = null;
    }
    var style = document.getElementById('__spritzerPause');
    if (style) style.parentNode.removeChild(style);
    for (var j = 0; j < pausedMedia.length; j++) { try { pausedMedia[j].play(); } catch (e) {} }
    pausedMedia = [];
  }

  // ---- editor nota ----
  function openEditor(target, editingNote) {
    var note = editingNote ? editingNote.note : '';
    var noteType = editingNote ? editingNote.note_type : 'fix';
    var severity = editingNote ? editingNote.severity : 'importante';
    editingId = editingNote ? editingNote.id : null;

    if (editor) editor.parentNode.removeChild(editor);
    var html = '' +
      '<div style="margin-bottom:2px;color:' + T.fg + ';font-weight:600">' + _(editingId ? 'Modifica nota' : 'Nuova nota') + '</div>' +
      (function () {
        var d = target && target.collect ? target.collect() : null;
        if (!d || !d.label) return '<div style="margin-bottom:8px"></div>';
        return '<div style="color:' + T.accent + ';margin-bottom:1px;word-break:break-word">' + esc(d.label) + '</div>' +
          (d.context ? '<div style="color:' + T.muted + ';margin-bottom:8px;word-break:break-word">' + esc(d.context) + '</div>' : '<div style="margin-bottom:8px"></div>');
      })() +
      '<textarea id="spr-note" placeholder="' + _('Cosa va cambiato?') + '" style="width:100%;height:64px;box-sizing:border-box;resize:vertical;' + inputCss() + '">' + esc(note) + '</textarea>' +
      '<div style="margin-top:6px;display:flex;gap:6px;">' +
        '<select id="spr-type" style="flex:1;' + inputCss() + '">' +
          '<option value="fix"' + (noteType === 'fix' ? ' selected' : '') + '>' + kindLabel('fix') + '</option>' +
          '<option value="modifica"' + (noteType === 'modifica' ? ' selected' : '') + '>' + kindLabel('modifica') + '</option>' +
          '<option value="domanda"' + (noteType === 'domanda' ? ' selected' : '') + '>' + kindLabel('domanda') + '</option>' +
        '</select>' +
        '<select id="spr-severity" style="flex:1;' + inputCss() + '">' +
          '<option value="bloccante"' + (severity === 'bloccante' ? ' selected' : '') + '>' + kindLabel('bloccante') + '</option>' +
          '<option value="importante"' + (severity === 'importante' ? ' selected' : '') + '>' + kindLabel('importante') + '</option>' +
          '<option value="suggerimento"' + (severity === 'suggerimento' ? ' selected' : '') + '>' + kindLabel('suggerimento') + '</option>' +
        '</select>' +
      '</div>' +
      '<div style="margin-top:8px;display:flex;gap:6px;">' +
        '<button id="spr-save" style="' + btnCss('primary') + '">' + _('Salva') + '</button>' +
        '<button id="spr-cancel" style="' + btnCss('normal') + '">' + _('Annulla') + '</button>' +
        (editingId ? '<button id="spr-del" style="margin-left:auto;' + btnCss('danger') + '">' + _('Elimina') + '</button>' : '') +
      '</div>';
    editor = ui(html, 'position:fixed;padding:10px;width:300px;' + cardCss());

    var left = 12, top = 60;
    if (target && target.r) { left = Math.min(target.r.x, window.innerWidth - 320); top = Math.min(target.r.y + target.r.h + 8, window.innerHeight - 220); }
    editor.style.left = Math.max(0, left) + 'px';
    editor.style.top = Math.max(0, top) + 'px';

    document.getElementById('spr-save').onclick = function () { saveEditor(target); };
    document.getElementById('spr-cancel').onclick = function () { closeEditor(); };
    if (editingId) document.getElementById('spr-del').onclick = function () { deleteNote(editingId); closeEditor(); };
    var ta = document.getElementById('spr-note');
    setTimeout(function () { ta.focus(); }, 0);
  }

  function esc(s) { return String(s).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;'); }

  function closeEditor() {
    if (editor) editor.parentNode.removeChild(editor);
    editor = null;
    editingId = null;
    clearSelectedRect();
    clearMultiBoxes();
  }

  function saveEditor(target) {
    var note = document.getElementById('spr-note').value;
    var noteType = document.getElementById('spr-type').value;
    var severity = document.getElementById('spr-severity').value;
    if (editingId) {
      var found = null;
      for (var i = 0; i < notes.length; i++) if (notes[i].id === editingId) found = notes[i];
      if (found) {
        found.note = note; found.note_type = noteType; found.severity = severity;
        post({ kind: 'note', action: 'edit', url: found.url, id: editingId, note: note, note_type: noteType, severity: severity });
      }
    } else {
      var data = target.collect();
      var id = nextId();
      var obj = {
        id: id, url: location.href,
        selector: data.selector, tag: data.tag, classes: data.classes, text: data.text,
        label: data.label, context: data.context,
        pos: data.pos, styles: data.styles,
        note: note, note_type: noteType, severity: severity,
        mode: data.mode, react: data.react, source: data.source,
        shot: '', resolved: false, solution: ''
      };
      notes.push(obj);
      post({
        kind: 'note', action: 'add',
        id: id, url: location.href,
        selector: data.selector, tag: data.tag, classes: data.classes, text: data.text,
        label: data.label, context: data.context,
        pos: data.pos, styles: data.styles,
        note: note, note_type: noteType, severity: severity,
        mode: data.mode, react: data.react, source: data.source,
        wantScreenshot: true, clip: data.clip
      });
    }
    closeEditor();
    renderMarkers();
    renderPanel();
  }

  function deleteNote(id) {
    var url = location.href;
    for (var i = 0; i < notes.length; i++) {
      if (notes[i].id === id) { url = notes[i].url; notes.splice(i, 1); break; }
    }
    post({ kind: 'delete', url: url, id: id });
    renderMarkers();
    renderPanel();
  }

  // ---- segnaposti numerati ----
  function renderMarkers() {
    if (markerLayer) markerLayer.parentNode.removeChild(markerLayer);
    markerLayer = ensureLayer('absolute');
    markerLayer.style.pointerEvents = 'none';
    var open = openNotes();
    for (var i = 0; i < open.length; i++) {
      (function (n, idx) {
        var color = markerColor(n);
        var m = document.createElement('div');
        m.setAttribute('data-spritzer-ui', '1');
        m.style.cssText = 'position:absolute;z-index:2147483646;pointer-events:auto;cursor:pointer;width:20px;height:20px;border-radius:50%;background:' + color + ';color:' + onColor() + ";font:600 11px/20px 'Segoe UI',system-ui,sans-serif;text-align:center;border:1px solid " + T.base + ';box-shadow:0 1px 4px rgba(0,0,0,0.4);';
        m.textContent = String(idx + 1);
        m.style.left = n.pos.x + 'px';
        m.style.top = (n.pos.y - 22) + 'px';
        m.title = preview(n);
        m.onclick = function (e) { e.preventDefault(); e.stopPropagation(); openEditorForNote(n); };
        markerLayer.appendChild(m);
      })(open[i], i);
    }
  }

  function openNotes() { return notes.filter(function (n) { return !n.resolved; }); }
  function resolvedNotes() { return notes.filter(function (n) { return n.resolved; }); }

  function preview(n) {
    var p = (n.label ? n.label + '\n' : '') + (n.note_type ? '[' + n.note_type + '] ' : '') + (n.severity ? '(' + n.severity + ') ' : '') + (n.note || '');
    if (n.shot) p += '\n📷 ' + n.shot;
    return p;
  }

  function openEditorForNote(n) {
    var target = { collect: function () { return noteLike(n); }, r: n.pos };
    openEditor(target, n);
  }

  function noteLike(n) {
    return {
      selector: n.selector, tag: n.tag, classes: n.classes, text: n.text,
      label: n.label, context: n.context,
      pos: n.pos, styles: n.styles, mode: n.mode, react: n.react, source: n.source,
      clip: { x: n.pos.x, y: n.pos.y, w: n.pos.w, h: n.pos.h }
    };
  }

  // ---- trascinamento (barra e pannello, come l'overlay di Teams) ----
  // `handle` avvia il trascinamento di `el`; la posizione resta in localStorage sotto `key`.
  var dragging = null;
  function clampInto(el) {
    var r = el.getBoundingClientRect();
    var x = Math.min(Math.max(4, r.left), Math.max(4, window.innerWidth - r.width - 4));
    var y = Math.min(Math.max(4, r.top), Math.max(4, window.innerHeight - r.height - 4));
    el.style.transform = 'none';
    el.style.right = 'auto';
    el.style.left = x + 'px';
    el.style.top = y + 'px';
  }
  function restorePos(el, key) {
    try {
      var p = JSON.parse(localStorage.getItem(key) || 'null');
      if (p && typeof p.x === 'number') {
        el.style.transform = 'none'; el.style.right = 'auto';
        el.style.left = p.x + 'px'; el.style.top = p.y + 'px';
        clampInto(el);
      }
    } catch (e) {}
  }
  function makeDraggable(el, handle, key) {
    handle.style.cursor = 'grab';
    handle.addEventListener('mousedown', function (e) {
      if (e.button !== 0 || (e.target.closest && e.target.closest('button,select,textarea,input'))) return;
      e.preventDefault(); e.stopPropagation();
      var r = el.getBoundingClientRect();
      dragging = { el: el, key: key, dx: e.clientX - r.left, dy: e.clientY - r.top };
      handle.style.cursor = 'grabbing';
      document.documentElement.style.userSelect = 'none';
    });
    var stop = function () {
      if (!dragging || dragging.el !== el) return;
      try { localStorage.setItem(key, JSON.stringify({ x: parseFloat(el.style.left), y: parseFloat(el.style.top) })); } catch (e) {}
      dragging = null;
      handle.style.cursor = 'grab';
      document.documentElement.style.userSelect = '';
    };
    window.addEventListener('mouseup', stop, true);
    restorePos(el, key);
  }
  window.addEventListener('mousemove', function (e) {
    if (!dragging) return;
    e.preventDefault(); e.stopPropagation();
    var el = dragging.el;
    el.style.transform = 'none'; el.style.right = 'auto';
    el.style.left = (e.clientX - dragging.dx) + 'px';
    el.style.top = (e.clientY - dragging.dy) + 'px';
    clampInto(el);
  }, true);
  window.addEventListener('resize', function () { if (bar) clampInto(bar); if (panel && panel.style.display !== 'none') clampInto(panel); });

  // ---- testo per l'agente (preparato da spritzer, vedi browser::notes_markdown) ----
  var exportMd = '';
  var exportTarget = '';
  var toastTimer = null;
  var DETAIL_HELP = [
    'Nota, URL e selettore CSS dell\'elemento.',
    'In più: tag, classi, testo vicino, posizione e stili calcolati.',
    'In più: tipo e gravità, componente React e file sorgente.',
    'In più: percorso dello screenshot di ogni nota.'
  ];
  function targetLabel() {
    return exportTarget ? _f('al pane «{}» di spritzer', [exportTarget]) : _('al pane attivo di spritzer');
  }
  function toast(msg, ms, color) {
    var t = document.getElementById('spr-toast');
    if (!t) {
      t = ui('', 'left:50%;bottom:20px;transform:translateX(-50%);padding:8px 14px;pointer-events:none;' + cardCss());
      t.id = 'spr-toast';
    }
    t.style.borderColor = color || T.accent;
    t.style.maxWidth = '560px';
    t.textContent = msg;
    t.style.display = 'block';
    clearTimeout(toastTimer);
    toastTimer = setTimeout(function () { t.style.display = 'none'; }, ms || 2600);
  }
  function sendToAgent() {
    if (!openNotes().length) { toast(_('Nessuna nota aperta da inviare: annota prima qualcosa sulla pagina.')); return; }
    post({ kind: 'forward' });
    toast(exportTarget ? _f('Testo incollato nel pane «{}» di spritzer: controlla e premi Invio là.', [exportTarget]) : _('Testo incollato nel pane attivo di spritzer: controlla e premi Invio là.'));
  }
  function copyText() {
    if (!openNotes().length) { toast(_('Nessuna nota aperta da copiare.')); return; }
    post({ kind: 'copy' });
    toast(_('Testo copiato negli appunti.'));
  }

  // ---- pannello note ----
  function renderPanel() {
    if (!panel || panel.style.display === 'none') return;
    var open = openNotes(), done = resolvedNotes();
    var count = panel.querySelector('#spr-count');
    if (count) count.textContent = String(open.length);
    var body = panel.querySelector('#spr-panel-body');
    body.innerHTML = '';
    if (!open.length) {
      body.innerHTML = '<div style="color:' + T.muted + ';padding:12px;">' + (done.length ? _('Nessuna nota aperta: sono tutte risolte.') : _('Nessuna nota su questa pagina.<br>Attiva «Annota» (matita nella barra del browser), scegli cosa selezionare e clicca sulla pagina.')) + '</div>';
    }
    for (var i = 0; i < open.length; i++) {
      (function (n, idx) {
        var row = document.createElement('div');
        row.style.cssText = 'padding:9px 12px;border-bottom:1px solid ' + T.surface + ';';
        row.innerHTML = '<div style="display:flex;justify-content:space-between;align-items:flex-start;gap:8px;">' +
          '<span style="display:flex;align-items:flex-start;gap:8px;min-width:0;"><span style="flex:none;display:inline-block;width:18px;height:18px;border-radius:50%;background:' + markerColor(n) + ';color:' + onColor() + ';font-size:11px;line-height:18px;text-align:center;font-weight:600">' + (idx + 1) + '</span>' +
          '<span style="min-width:0;word-break:break-word"><span style="color:' + T.fg + '">' + esc(n.label || _(MODE_LABELS[n.mode]) || '') + '</span>' +
          (n.context ? '<br><span style="color:' + T.muted + '">' + esc(n.context) + '</span>' : '') + '</span></span>' +
          '<span style="flex:none;display:flex;gap:4px;">' +
            '<button data-a="edit" title="' + _('Modifica il testo, il tipo o la gravità della nota') + '" style="' + btnCss('normal') + 'padding:1px 8px;">' + _('Modifica') + '</button>' +
            '<button data-a="del" title="' + _('Elimina la nota') + '" style="' + btnCss('normal') + 'padding:1px 8px;color:' + T.err + ';">✕</button>' +
          '</span></div>' +
          '<div style="color:' + T.fg + ';margin:6px 0 0 26px;padding-left:8px;border-left:2px solid ' + markerColor(n) + '">' + esc(n.note || _('(nota vuota)')) + '</div>' +
          '<div style="color:' + T.muted + ';margin:3px 0 0 26px;">' + esc(kindLabel(n.note_type || '')) + (n.severity ? ' · ' + esc(kindLabel(n.severity)) : '') + (n.shot ? ' · ' + _('con screenshot') : '') + '</div>';
        row.querySelector('[data-a="edit"]').onclick = function () { openEditorForNote(n); };
        row.querySelector('[data-a="del"]').onclick = function () { deleteNote(n.id); };
        body.appendChild(row);
      })(open[i], i);
    }
    if (done.length) {
      var head = document.createElement('div');
      head.style.cssText = 'display:flex;justify-content:space-between;align-items:center;padding:8px 12px 4px;color:' + T.ok + ';font-weight:600;';
      head.innerHTML = '<span>✓ ' + _('Risolte') + ' (' + done.length + ')</span><button data-a="clear" title="' + _('Togli le note risolte da questo elenco') + '" style="' + btnCss('normal') + 'padding:0 8px;font-size:12px;">' + _('Rimuovi') + '</button>';
      head.querySelector('[data-a="clear"]').onclick = function () { done.forEach(function (n) { deleteNote(n.id); }); };
      body.appendChild(head);
      for (var k = 0; k < done.length; k++) {
        var n = done[k];
        var rr = document.createElement('div');
        rr.style.cssText = 'padding:4px 12px 9px;border-bottom:1px solid ' + T.surface + ';';
        rr.innerHTML = '<div style="color:' + T.muted + ';text-decoration:line-through;word-break:break-word">' + esc(n.note || n.label || '') + '</div>' +
          '<div style="color:' + T.fg + ';margin-top:2px;word-break:break-word"><span style="color:' + T.ok + '">' + _('Soluzione:') + '</span> ' + esc(n.solution || _('(nessuna spiegazione)')) + '</div>';
        body.appendChild(rr);
      }
    }
    renderExport();
  }

  function renderExport() {
    if (!panel) return;
    var pre = panel.querySelector('#spr-md');
    if (pre) pre.textContent = exportMd || _('Il testo comparirà qui appena aggiungi una nota.');
    var dest = panel.querySelector('#spr-dest');
    if (dest) dest.innerHTML = _('Destinazione:') + ' <b style="word-break:break-word;color:' + T.fg + '">' + esc(exportTarget || _('pane attivo')) + '</b> <span style="color:' + T.muted + '">' + _('(il terminale selezionato in spritzer)') + '</span>';
    var help = panel.querySelector('#spr-detail-help');
    if (help) help.textContent = _(DETAIL_HELP[detail]);
    var btns = panel.querySelectorAll('[data-detail]');
    for (var i = 0; i < btns.length; i++) {
      var on = Number(btns[i].getAttribute('data-detail')) === detail;
      btns[i].style.cssText = btnCss(on ? 'on' : 'normal') + 'padding:1px 7px;font-size:12px;';
    }
  }

  function togglePanel(forceOpen) {
    if (panel) {
      var show = forceOpen === true ? true : panel.style.display === 'none';
      panel.style.display = show ? 'block' : 'none';
      if (show) clampInto(panel);
      renderPanel();
      refreshBar();
      return;
    }
    var det = '';
    for (var d = 0; d < DETAIL_LABELS.length; d++) {
      det += '<button data-detail="' + d + '" title="' + esc(_(DETAIL_HELP[d])) + '">' + _(DETAIL_LABELS[d]) + '</button>';
    }
    panel = ui('' +
      '<div id="spr-panel-head" title="' + _('Trascina per spostare') + '" style="display:flex;justify-content:space-between;align-items:center;padding:8px 12px;border-bottom:1px solid ' + T.surface + ';background:' + T.base + ';">' +
        '<span style="color:' + T.fg + ';font-weight:600">⋮⋮&nbsp; ' + _('Note su questa pagina') + ' <span id="spr-count" style="display:inline-block;min-width:18px;padding:0 5px;margin-left:4px;border-radius:9px;background:' + T.surface + ';color:' + T.fg + ';text-align:center;font-weight:600"></span></span>' +
        '<button id="spr-panel-close" title="' + _('Chiudi il pannello (le note restano)') + '" style="' + btnCss('normal') + 'padding:0 8px;border-color:transparent;background:transparent;color:' + T.muted + ';">✕</button>' +
      '</div>' +
      '<div id="spr-panel-body" style="max-height:30vh;overflow:auto;color-scheme:' + (T.dark ? 'dark' : 'light') + ';"></div>' +
      '<div style="padding:10px 12px;border-top:1px solid ' + T.surface + ';background:' + T.base + ';">' +
        '<div style="color:' + T.fg + ';font-weight:600;margin-bottom:6px;">' + _('Testo per l\'agente') + '</div>' +
        '<div style="display:flex;align-items:center;gap:4px;flex-wrap:wrap;"><span style="color:' + T.muted + ';margin-right:4px;">' + _('Dettaglio') + '</span>' + det + '</div>' +
        '<div id="spr-detail-help" style="color:' + T.muted + ';margin:4px 0 8px;"></div>' +
        '<pre id="spr-md" style="margin:0;max-height:24vh;overflow:auto;white-space:pre-wrap;word-break:break-word;background:' + T.bg + ';color:' + T.fg + ';border:1px solid ' + T.surface + ";border-radius:3px;padding:8px;font:11.5px/1.45 'Cascadia Mono',Consolas,monospace;color-scheme:" + (T.dark ? 'dark' : 'light') + ';"></pre>' +
        '<div id="spr-dest" style="margin-top:8px;color:' + T.muted + ';"></div>' +
        '<div style="color:' + T.muted + ';margin-top:2px;">' + _('«Invia» incolla il testo in quel terminale') + ' <b>' + _('senza premere Invio') + '</b>: ' + _('lo rivedi e lo mandi tu. «Copia» lo mette negli appunti per incollarlo dove vuoi.') + '</div>' +
        '<div style="display:flex;gap:6px;margin-top:10px;">' +
          '<button id="spr-copy" title="' + _('Copia il testo qui sopra negli appunti di Windows') + '" style="' + btnCss('normal') + '">' + _('Copia negli appunti') + '</button>' +
          '<button id="spr-send" title="' + _('Incolla il testo qui sopra nel pane attivo di spritzer') + '" style="margin-left:auto;' + btnCss('primary') + '">' + _('Invia all\'agente ➜') + '</button>' +
        '</div>' +
      '</div>',
      'top:64px;right:12px;width:380px;overflow:hidden;' + cardCss());
    panel.querySelector('#spr-panel-close').onclick = function () { panel.style.display = 'none'; refreshBar(); };
    panel.querySelector('#spr-copy').onclick = copyText;
    panel.querySelector('#spr-send').onclick = sendToAgent;
    var dbtns = panel.querySelectorAll('[data-detail]');
    for (var j = 0; j < dbtns.length; j++) {
      dbtns[j].onclick = function () { setDetail(Number(this.getAttribute('data-detail'))); };
    }
    makeDraggable(panel, panel.querySelector('#spr-panel-head'), 'spritzer.notesPanel.pos');
    renderPanel();
    refreshBar();
  }

  // ---- barra di controllo (flottante, trascinabile) ----
  var MODE_HELP = {
    single: 'Clicca un elemento della pagina (pulsante, testo, immagine…) per scrivere una nota su di lui.',
    text: 'Seleziona col mouse una frase: finisce nella nota insieme all\'elemento che la contiene.',
    multi: 'Clicca più elementi uno dopo l\'altro, poi «Fine selezione» (o Invio) per una nota unica.',
    area: 'Trascina per disegnare un rettangolo sulla zona da commentare.'
  };

  function buildBar() {
    if (bar) return;
    var sep = '<span style="width:1px;align-self:stretch;background:' + T.surface + ';margin:0 4px;"></span>';
    var html = '<div id="spr-bar-row" style="display:flex;align-items:center;gap:4px;">' +
      '<span id="spr-grip" title="' + _('Trascina per spostare la barra') + '" style="color:' + T.muted + ';font-size:15px;line-height:1;padding:2px 6px 2px 2px;letter-spacing:-2px;">⋮⋮</span>' +
      '<span style="color:' + T.accent + ';font-weight:600;margin-right:6px;">' + _('Annotazioni') + '</span>';
    for (var m in MODE_LABELS) {
      html += '<button data-mode="' + m + '" title="' + esc(_(MODE_HELP[m])) + '">' + _(MODE_LABELS[m]) + '</button>';
    }
    html += '<button id="spr-fine" title="' + _('Chiudi la selezione multipla e scrivi la nota') + '" style="display:none">' + _('Fine selezione') + '</button>';
    html += sep;
    html += '<button id="spr-pause" title="' + _('Ferma animazioni e video per annotare un fotogramma preciso') + '"></button>';
    html += '<button id="spr-panel" title="' + _('Mostra le note e il testo che verrà inviato all\'agente') + '"></button>';
    html += '<button id="spr-send-bar" title="' + _('Incolla le note nel pane attivo di spritzer (senza premere Invio)') + '">' + _('Invia all\'agente ➜') + '</button>';
    html += sep;
    html += '<button id="spr-exit" title="' + _('Esci dalla modalità annotazione (Esc)') + '">✕</button>';
    html += '</div>' +
      '<div id="spr-hint" style="color:' + T.muted + ';margin:6px 2px 1px 22px;max-width:640px;"></div>';
    bar = ui(html, 'top:10px;left:50%;transform:translateX(-50%);padding:7px 8px;' + cardCss());
    bar.addEventListener('click', function (e) {
      var b = e.target && e.target.closest ? e.target.closest('button') : null;
      if (!b) return;
      if (b.getAttribute('data-mode')) { setMode(b.getAttribute('data-mode')); }
      else if (b.id === 'spr-pause') { togglePause(); }
      else if (b.id === 'spr-panel') { togglePanel(); }
      else if (b.id === 'spr-fine') { finalizeMulti(); }
      else if (b.id === 'spr-send-bar') { sendToAgent(); }
      else if (b.id === 'spr-exit') { exitAnnotation(); }
    });
    makeDraggable(bar, bar, 'spritzer.annotationBar.pos');
    refreshBar();
  }

  function refreshBar() {
    if (!bar) return;
    var buttons = bar.querySelectorAll('[data-mode]');
    for (var i = 0; i < buttons.length; i++) {
      var on = buttons[i].getAttribute('data-mode') === mode;
      buttons[i].style.cssText = btnCss(on ? 'on' : 'normal');
    }
    var pause = bar.querySelector('#spr-pause');
    pause.style.cssText = btnCss(paused ? 'on' : 'normal');
    pause.textContent = paused ? '▶ ' + _('Riprendi animazioni') : '⏸ ' + _('Ferma animazioni');
    var np = bar.querySelector('#spr-panel');
    var panelOpen = panel && panel.style.display !== 'none';
    np.style.cssText = btnCss(panelOpen ? 'on' : 'normal');
    var nOpen = openNotes().length;
    np.textContent = _('Note') + ' (' + nOpen + ')';
    var send = bar.querySelector('#spr-send-bar');
    send.style.cssText = btnCss(nOpen ? 'primary' : 'normal') + (nOpen ? '' : 'opacity:.55;');
    bar.querySelector('#spr-exit').style.cssText = btnCss('normal') + 'padding:3px 9px;';
    var fine = bar.querySelector('#spr-fine');
    var multiOn = mode === 'multi' && multiEls.length;
    fine.style.cssText = btnCss('ok') + (multiOn ? '' : 'display:none;');
    var hint = bar.querySelector('#spr-hint');
    var h = _(MODE_HELP[mode]);
    if (multiOn) h = multiEls.length + ' ' + (multiEls.length === 1 ? _('elemento selezionato') : _('elementi selezionati')) + ': ' + _('continua a cliccare, poi «Fine selezione» o Invio.');
    hint.textContent = h + '  ·  ' + _('Esc per uscire') + '  ·  ' + _('il testo va') + ' ' + targetLabel() + '.';
  }

  function setMode(m) {
    mode = m;
    clearMultiBoxes();
    if (areaBox) { areaBox.parentNode.removeChild(areaBox); areaBox = null; }
    dragStart = null;
    refreshBar();
  }

  function togglePause() {
    if (paused) resumeAnimations(); else pauseAnimations();
    refreshBar();
  }

  function setDetail(d) {
    detail = d;
    post({ kind: 'detail', level: detail });
    renderExport();
  }

  function finalizeMulti() {
    if (!multiEls.length) return;
    var els = multiEls.slice();
    var data = dataFromMulti(els);
    var r = data.pos;
    clearMultiBoxes();
    openEditor({ collect: function () { return data; }, r: r });
    refreshBar();
  }

  // ---- interazioni ----
  function onMove(e, doc) {
    if (!active || dragging) return;
    if (mode === 'area' && dragStart) {
      var r = normRect(dragStart, e, doc);
      drawArea(r);
      return;
    }
    var el = elementAtPoint(e.clientX, e.clientY, doc);
    if (el && !isOurUI(el)) showHover(el);
  }

  function onDown(e, doc) {
    if (!active || isOurUI(e.target)) return;
    if (mode === 'area') {
      e.preventDefault();
      dragStart = { x: e.clientX, y: e.clientY, doc: doc };
    } else if (mode === 'single' || mode === 'multi') {
      e.preventDefault();
    }
  }

  function onUp(e, doc) {
    if (!active || (isOurUI(e.target) && !dragStart)) return;
    if (mode === 'area' && dragStart) {
      var r = normRect(dragStart, e, doc);
      dragStart = null;
      if (areaBox) areaBox.parentNode.removeChild(areaBox);
      areaBox = null;
      if (r.w > 4 && r.h > 4) {
        var data = dataFromArea(r);
        openEditor({ collect: function () { return data; }, r: r });
      }
      return;
    }
    if (mode === 'text') {
      setTimeout(function () { readSelection(doc); }, 0);
    }
  }

  function onClick(e, doc) {
    if (!active) return;
    var el = elementAtPoint(e.clientX, e.clientY, doc);
    if (el && isOurUI(el)) return;
    e.preventDefault();
    e.stopPropagation();
    if (mode === 'single') {
      if (el) {
        var data = dataFromEl(el, 'single');
        var r = data.pos;
        showSelectedRect(r);
        openEditor({ collect: function () { return data; }, r: r });
      }
    } else if (mode === 'multi') {
      if (el && multiEls.indexOf(el) === -1) {
        multiEls.push(el);
        showMultiBox(el);
        refreshBar();
      }
    }
  }

  function onKey(e, doc) {
    if (!active) return;
    if (e.key === 'Escape') { exitAnnotation(); }
    else if (e.key === 'Enter' && mode === 'multi' && multiEls.length) { finalizeMulti(); }
  }

  function normRect(start, e, doc) {
    var sx = start.x;
    var x0 = Math.min(sx, e.clientX), x1 = Math.max(sx, e.clientX);
    var y0 = Math.min(start.y, e.clientY), y1 = Math.max(start.y, e.clientY);
    var off = frameOffset(doc.documentElement);
    return {
      x: x0 + off.x + window.scrollX,
      y: y0 + off.y + window.scrollY,
      w: x1 - x0,
      h: y1 - y0
    };
  }

  function drawArea(r) {
    if (!areaBox) { areaBox = ensureLayer('absolute'); areaBox.style.outline = '2px solid ' + T.ok; areaBox.style.background = alpha(T.ok, 0.18); }
    areaBox.style.left = r.x + 'px';
    areaBox.style.top = r.y + 'px';
    areaBox.style.width = r.w + 'px';
    areaBox.style.height = r.h + 'px';
  }

  function readSelection(doc) {
    doc = doc || document;
    var win = doc.defaultView || window;
    var sel = win.getSelection();
    var text = sel ? sel.toString().trim().replace(/\s+/g, ' ') : '';
    if (!text) return;
    var el = null;
    if (sel && sel.anchorNode) {
      el = sel.anchorNode.nodeType === 1 ? sel.anchorNode : sel.anchorNode.parentElement;
    }
    if (!el) return;
    var data = dataFromEl(el, 'text', text);
    var r = data.pos;
    if (sel) sel.removeAllRanges();
    showSelectedRect(r);
    openEditor({ collect: function () { return data; }, r: r });
  }

  // ---- binding documenti (top + iframe same-origin) ----
  function bindDoc(doc) {
    if (doc.__spritzerBound) return;
    doc.__spritzerBound = true;
    doc.addEventListener('mousemove', function (e) { onMove(e, doc); }, true);
    doc.addEventListener('mousedown', function (e) { onDown(e, doc); }, true);
    doc.addEventListener('mouseup', function (e) { onUp(e, doc); }, true);
    doc.addEventListener('click', function (e) { onClick(e, doc); }, true);
    doc.addEventListener('keydown', function (e) { onKey(e, doc); }, true);
    bindFrames(doc);
  }

  function bindFrames(doc) {
    var frames = doc.querySelectorAll('iframe');
    for (var i = 0; i < frames.length; i++) {
      (function (f) {
        try { var d = f.contentDocument; if (d) bindDoc(d); } catch (e) {}
        f.addEventListener('load', function () {
          try { var d = f.contentDocument; if (d) bindDoc(d); } catch (e) {}
        });
      })(frames[i]);
    }
  }

  function exitAnnotation() {
    active = false;
    hideHover();
    closeEditor();
    clearMultiBoxes();
    if (areaBox) { areaBox.parentNode.removeChild(areaBox); areaBox = null; }
    dragStart = null;
    resumeAnimations();
    if (bar) bar.style.display = 'none';
    document.body.style.cursor = '';
    post({ kind: 'annotation', active: false });
  }

  function enterAnnotation() {
    active = true;
    buildBar();
    bar.style.display = 'block';
    document.body.style.cursor = 'crosshair';
    post({ kind: 'annotation', active: true });
  }

  var lastLocated = null;

  // ---- API esposta al processo Rust ----
  window.__spritzer = {
    toggleAnnotation: function () {
      if (active) exitAnnotation(); else enterAnnotation();
    },
    isAnnotation: function () { return active; },
    // Nota risolta dall'agente (MCP browser_resolve_note): sparisce dalla pagina, resta la spiegazione.
    onResolved: function (id, solution) {
      var idx = -1, n = null, open = openNotes();
      for (var i = 0; i < notes.length; i++) if (notes[i].id === id) n = notes[i];
      for (var j = 0; j < open.length; j++) if (open[j].id === id) idx = j;
      if (!n) { toast(_('✓ Nota risolta: ') + (solution || ''), 9000, T.ok); return; }
      n.resolved = true; n.solution = solution || '';
      renderMarkers(); renderPanel(); refreshBar();
      toast(_f('✓ Nota {} risolta', [idx + 1]) + (n.label ? ' (' + n.label + ')' : '') + ': ' + (solution || ''), 9000, T.ok);
    },
    // ---- automazione (server MCP di spritzer) ----
    // Istantanea leggibile: titoli ed elementi interattivi visibili, con riferimenti [eN] da usare
    // con click/type. I riferimenti valgono fino all'istantanea successiva.
    snapshot: function (withText) {
      var old = document.querySelectorAll('[data-spritzer-ref]');
      for (var o = 0; o < old.length; o++) old[o].removeAttribute('data-spritzer-ref');
      var lines = [_('Pagina: ') + (document.title || _('(senza titolo)')) + ' — ' + location.href, ''];
      var all = document.querySelectorAll(INTERESTING);
      var n = 0;
      for (var i = 0; i < all.length && n < 400; i++) {
        var el = all[i];
        if (isOurUI(el) || !isVisible(el)) continue;
        var isHeading = /^H[1-6]$/.test(el.tagName);
        if (isHeading) { lines.push('## ' + labelOf(el)); continue; }
        n++;
        var ref = 'e' + n;
        el.setAttribute('data-spritzer-ref', ref);
        var r = el.getBoundingClientRect();
        var off = r.bottom < 0 || r.top > window.innerHeight ? ' ' + _('(fuori vista)') : '';
        lines.push('[' + ref + '] ' + labelOf(el) + off);
      }
      var open = openNotes();
      if (open.length) {
        lines.push('', _f('Note aperte su questa pagina: {}', [open.length]) + ' ' + _('(strumento browser_notes)'));
      }
      if (withText) {
        lines.push('', _('--- testo visibile ---'), clip(document.body ? document.body.innerText : '', 6000));
      }
      return lines.join('\n');
    },
    // Trova un elemento per riferimento ([eN]), selettore CSS o testo visibile; lo porta in vista
    // e restituisce il centro in coordinate della finestra (per il click via DevTools Protocol).
    locate: function (target) {
      var el = null;
      target = String(target || '').trim();
      var m = /^\[?(e\d+)\]?$/.exec(target);
      if (m) el = document.querySelector('[data-spritzer-ref="' + m[1] + '"]');
      if (!el) { try { el = document.querySelector(target); } catch (e) {} }
      if (!el) {
        var want = target.toLowerCase(), best = null;
        var all = document.querySelectorAll(INTERESTING + ',label,p,span,div,li,td');
        for (var i = 0; i < all.length; i++) {
          var c = all[i];
          if (isOurUI(c) || !isVisible(c)) continue;
          var nm = nameOf(c).toLowerCase();
          if (nm === want) { best = c; if (c.matches(INTERESTING)) break; }
          else if (!best && nm.indexOf(want) >= 0 && c.matches(INTERESTING)) best = c;
        }
        el = best;
      }
      if (!el) return { found: false };
      lastLocated = el;
      el.scrollIntoView({ block: 'center', inline: 'center' });
      var r = el.getBoundingClientRect();
      var off = frameOffset(el);
      return { found: true, x: r.left + off.x + r.width / 2, y: r.top + off.y + r.height / 2, label: labelOf(el), context: contextOf(el) };
    },
    focusFor: function (target, clear) {
      var info = window.__spritzer.locate(target);
      if (!info.found) return info;
      // Lo stesso elemento trovato da locate (riferimento, selettore o testo), non un figlio.
      var el = lastLocated;
      if (el) {
        el.focus();
        if (clear && 'value' in el) { el.value = ''; el.dispatchEvent(new Event('input', { bubbles: true })); }
        else if (clear && el.isContentEditable) { el.textContent = ''; }
      }
      return info;
    },
    waitFor: function (text, selector, timeoutMs) {
      var end = Date.now() + (timeoutMs || 10000);
      return new Promise(function (resolve) {
        (function check() {
          var ok = true;
          if (selector) { try { var e = document.querySelector(selector); ok = !!(e && isVisible(e)); } catch (x) { ok = false; } }
          if (ok && text) ok = (document.body ? document.body.innerText : '').indexOf(text) >= 0;
          if (ok) return resolve({ ok: true });
          if (Date.now() > end) return resolve({ ok: false });
          setTimeout(check, 150);
        })();
      });
    },
    // Apre il pannello note (con l'anteprima del testo per l'agente).
    showNotes: function () { togglePanel(true); },
    // Colori del tema dell'app: ricostruisce barra e pannello se già creati.
    setTheme: function (t) {
      if (!t) return;
      if (t.lang) LANG = t.lang;
      for (var k in t) if (Object.prototype.hasOwnProperty.call(t, k)) T[k] = t[k];
      if (bar) {
        var barShown = bar.style.display !== 'none';
        bar.parentNode.removeChild(bar); bar = null;
        if (barShown) { buildBar(); bar.style.display = 'block'; }
      }
      if (panel) {
        var panelShown = panel.style.display !== 'none';
        panel.parentNode.removeChild(panel); panel = null;
        if (panelShown) togglePanel();
      }
      if (selectedBox && selectedBox.style.outline !== 'none') {
        selectedBox.style.outline = '2px solid ' + T.info;
        selectedBox.style.background = alpha(T.info, 0.15);
      }
      renderMarkers();
    },
    // Testo Markdown per l'agente e nome del pane di destinazione (da spritzer).
    setExport: function (p) {
      if (!p) return;
      exportMd = p.markdown || '';
      exportTarget = p.target || '';
      renderExport();
      refreshBar();
    },
    loadNotes: function (payload) {
      try {
        var p = typeof payload === 'string' ? JSON.parse(payload) : payload;
        if (p.theme) window.__spritzer.setTheme(p.theme);
        notes = (p.notes || []).map(function (n) {
          n.pos = n.pos || { x: 0, y: 0, w: 0, h: 0 };
          return n;
        });
        if (typeof p.detail === 'number') detail = p.detail;
        if (p.exportInfo) { exportMd = p.exportInfo.markdown || ''; exportTarget = p.exportInfo.target || ''; }
      } catch (e) { notes = []; }
      renderMarkers();
      renderPanel();
      if (bar) refreshBar();
    },
    onScreenshot: function (id, path) {
      for (var i = 0; i < notes.length; i++) {
        if (notes[i].id === id) { notes[i].shot = path; break; }
      }
      renderMarkers();
      renderPanel();
    }
  };

  function boot() {
    bindDoc(document);
    if (document.body) {
      post({ kind: 'notesRequest', url: location.href });
    } else {
      document.addEventListener('DOMContentLoaded', function () {
        post({ kind: 'notesRequest', url: location.href });
      });
    }
  }

  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', boot);
  } else {
    boot();
  }
})();
