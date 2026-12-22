'use strict';
// Template del Prompt Cleaner: il nome (o «template» per la lista) da solo sull'ultima riga, poi Tab.
// Domande e sezioni non compilate non stanno mai nel testo: ci entra solo il titolo di quella scelta.
const q = new URLSearchParams(location.search);
const $ = (s) => document.querySelector(s);
const E = (s) => s.replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' }[c]));
const norma = (s) => s.trim().toLowerCase().normalize('NFD').replace(/\p{M}/gu, '');

// nomi: il primo è quello mostrato; gli altri (sinonimi e inglese) aprono lo stesso template. riga: testo aggiunto all'apertura
const TEMPLATE = [
  { nomi: ['bug', 'errore'], per: 'qualcosa non funziona', chiedi: 'cosa non funziona? es. si perde il nome del workspace', sez: [
    ['Cosa succede', 'cosa vedi, e cosa ti aspettavi di vedere?'], ['Come riprodurlo', 'cosa stavi facendo quando è successo?'], ['Verifica', 'come ti accorgi che è a posto?']] },
  { nomi: ['indagine', 'causa', 'investigation'], per: 'capire perché, senza modificare', chiedi: 'cosa vuoi capire? es. perché il consumo si aggiorna in ritardo', sez: [
    ['Da quando', 'quando è cominciato, e cosa è cambiato?'], ['Già escluso', 'cosa hai già controllato?'], ['Cosa voglio indietro', 'solo la causa, o anche una proposta?']] },
  { nomi: ['feature', 'nuovo'], per: 'aggiungere qualcosa', chiedi: 'cosa vuoi aggiungere? es. l’esportazione in CSV', sez: [
    ['Da imitare', 'c’è già una parte simile da seguire?'], ['Accettazione', 'cosa deve saper fare per dirla finita?'], ['Verifica', 'come ti accorgi che funziona?']] },
  { nomi: ['refactor', 'migrazione', 'migration'], per: 'riorganizzare o migrare', chiedi: 'cosa vuoi riorganizzare? es. passare al nuovo logger', sez: [
    ['Perimetro', 'quali parti toccare e quali no?'], ['Resta invariato', 'cosa non deve cambiare per chi lo usa?'], ['Verifica', 'quale prova dice che non si è rotto niente?']] },
  { nomi: ['piano', 'confronto', 'plan'], per: 'decidere prima di fare', chiedi: 'cosa vuoi decidere? es. come supportare più finestre', sez: [
    ['Vincoli', 'cosa non si può cambiare o superare?'], ['Alternative', 'quali strade hai già in mente?'], ['Cosa voglio indietro', 'un piano, un confronto, una raccomandazione?']] },
  { nomi: ['revisione', 'review'], per: 'far controllare un lavoro', chiedi: 'perché vuoi farlo rivedere? es. prima di pubblicarlo', sez: [
    ['Cosa rivedere', 'quali file, commit o branch?'], ['Su cosa concentrarsi', 'errori, sicurezza, chiarezza…?'], ['Cosa ignorare', 'cosa sai già o non ti interessa?']] },
  { nomi: ['operazione', 'deploy', 'operation'], per: 'merge, deploy, configurazione', chiedi: 'cosa va eseguito? es. pubblicare la versione 0.9', sez: [
    ['Dove', 'su quale branch, ambiente o macchina?'], ['Quando fermarsi', 'prima di cosa deve chiederti conferma?'], ['Verifica', 'come si vede che è riuscita?']] },
  { nomi: ['dati', 'sql', 'data'], per: 'interrogare o analizzare dati', chiedi: 'cosa vuoi sapere? es. i clienti fermi da 90 giorni', sez: [
    ['Fonte', 'quali tabelle o file, e quale periodo?'], ['Forma del risultato', 'una tabella, un numero, un file?'], ['Permessi', 'sola lettura, o può modificare?']] },
  { nomi: ['documento', 'guida', 'document'], per: 'scrivere un testo', chiedi: 'cosa deve scrivere Claude? es. le note di rilascio', sez: [
    ['Per chi', 'chi lo leggerà, e cosa sa già?'], ['Da cosa partire', 'quali file o appunti usare?'], ['Forma', 'quanto lungo, e c’è un esempio da seguire?']] },
  { nomi: ['studio', 'imparare', 'study'], per: 'imparare un argomento, fuori dal progetto', chiedi: 'cosa vuoi studiare? es. gli indici full-text',
    riga: 'È uno studio: non modificare i file del progetto.', sez: [
    ['Fonti', 'da dove partire: siti, libri, documentazione?'], ['Domande', 'a cosa vuoi saper rispondere alla fine?'], ['Per il progetto', 'vuoi ricavarne idee di feature? per quale parte?']] },
];
const LISTA = { nomi: ['template'], per: 'mostra la lista' };
const TITOLI = new Set(TEMPLATE.flatMap((t) => t.sez.map((s) => s[0])));
const RIGHE = new Set(TEMPLATE.map((t) => t.riga).filter(Boolean));
const ESEMPI = {
  vuoto: ['Foglio vuoto', ''],
  lista: ['Lista', 'template'],
  nome: ['Nome scritto', 'bug'],
  studio: ['Studio', 'studio'],
  due: ['Due template', 'Chiudendo l’ultima tab si perde il nome del workspace.\n\nVerifica: cargo test\nfeature', 'bug'],
  dopo: ['Nome sotto una richiesta', 'Chiudendo l’ultima tab si perde il nome del workspace.\nbug'],
  frase: ['Parola dentro una frase', 'Nel login c’è un bug'],
};
const S = { tema: q.get('tema') || 'mocha', esempio: q.get('esempio') || 'vuoto', aperti: [], qui: 0, zitto: false };
const ta = $('#prima');

const righeTesto = () => ta.value.split('\n');
const ultima = () => righeTesto().at(-1);
const titolo = (r) => { const t = r.split(':')[0]; return r.includes(':') && TITOLI.has(t) ? t : null; };
const vuota = (r) => titolo(r) && !r.slice(titolo(r).length + 1).trim();
const fermo = () => ta.selectionStart === ta.selectionEnd;
const inFondo = () => fermo() && ta.selectionStart === ta.value.length;
const fineRiga = () => fermo() && (inFondo() || ta.value[ta.selectionStart] === '\n');
const suUltima = () => fermo() && !ta.value.slice(ta.selectionStart).includes('\n');
const richiesta = () => righeTesto().filter((r) => !titolo(r) && !RIGHE.has(r)).join('\n').trim();
const pulito = (l) => l.join('\n').replace(/\n{3,}/g, '\n\n').trim();
const dopo = () => pulito(righeTesto().filter((r) => !vuota(r)));

function candidati() {
  const p = norma(ultima());
  if (S.zitto || p.length < 2 || !inFondo()) return [];
  if (p === 'template') return TEMPLATE;
  if ('template'.startsWith(p)) return [LISTA];
  const esatto = TEMPLATE.filter((t) => t.nomi.includes(p));
  return esatto.length ? esatto : TEMPLATE.filter((t) => t.nomi.some((n) => n.startsWith(p)));
}
// I template aperti si sommano, nell'ordine di apertura; una sezione in comune compare una volta sola
const sezioni = () => S.aperti.flatMap((t) => t.sez).filter((s, i, l) => l.findIndex((x) => x[0] === s[0]) === i);
const mancanti = () => sezioni().filter(([t]) => !righeTesto().some((r) => titolo(r) === t));
const domanda = (t) => [...sezioni(), ...TEMPLATE.flatMap((x) => x.sez)].find((s) => s[0] === t)[1];

function aggiorna() {
  const c = candidati(), sez = c.length ? [] : mancanti(), pronta = !!richiesta(), n = c.length || sez.length;
  S.qui = Math.min(S.qui, Math.max(0, n - 1));
  const L = righeTesto(), p = ultima().toLowerCase(), chiedi = S.aperti.at(-1)?.chiedi;
  $('.specchio').innerHTML = L.map((r, i) => {
    let g = '';
    if (vuota(r)) g = (r.endsWith(' ') ? '' : ' ') + domanda(titolo(r));
    else if (i === 0 && !ta.value) g = chiedi ? `Richiesta · ${chiedi}` : 'Scrivi la richiesta, oppure «template» per la lista';
    else if (i === 0 && !r && chiedi && !pronta) g = `Richiesta · ${chiedi}`;
    else if (i === L.length - 1 && c.length && c[S.qui].nomi[0].startsWith(p)) g = c[S.qui].nomi[0].slice(p.length);
    return E(r) + (g ? `<i class="${L.length > 1 ? 'taglia' : ''}">${E(g)}</i>` : '') + '\u200b';
  }).join('\n');
  const riga = (t, s, i, qui) => `<button class="tip ${qui ? 'qui' : ''}" tabindex="-1" data-riga="${i}"><span class="seg2"></span><span class="nome2">${t}</span><span>${s}</span></button>`;
  $('#tips').className = c.length ? 'popup elenco' : '';
  $('#tips').innerHTML = c.length ? c.map((t, i) => riga(t.nomi[0], t.per, i, i === S.qui)).join('') : sez.map(([t, s], i) => riga(t, s, i, pronta && i === S.qui)).join('');
  const k = (t, s) => `<span><kbd>${t}</kbd>${s}</span>`;
  $('#aiuto').innerHTML = c.length
    ? k('Tab', c[0] === LISTA ? 'completa' : 'apre il template') + (n > 1 ? k('↓', 'cambia') : '') + '<button data-a="chiudi"><kbd>Esc</kbd>è solo testo</button>'
    : n ? (pronta ? k('Tab', 'compila') + (n > 1 ? k('↓', 'salta') : '') : '<span>Prima scrivi la richiesta</span>') + '<button data-a="chiudi"><kbd>Esc</kbd>' + (S.aperti.length > 1 ? 'chiudi i template' : 'chiudi il template') + '</button>' : '';
  const d = dopo();
  $('#pannello').innerHTML = `<div class="sint"><b>Quello che riceve l’agente</b><span>Le domande grigie e le sezioni vuote non partono.</span></div><div class="dopo">${E(d)}</div>`;
  $('#peso').textContent = `circa ${Math.ceil(d.length / 4)} token`;
}

// Cambia solo il tratto diverso, con un'azione sola: execCommand conserva Ctrl+Z nella textarea
function sostituisci(nuovo, cursore) {
  const v = ta.value;
  let a = 0, b = 0;
  while (a < v.length && a < nuovo.length && v[a] === nuovo[a]) a++;
  while (b < v.length - a && b < nuovo.length - a && v.at(-1 - b) === nuovo.at(-1 - b)) b++;
  ta.focus();
  if (v !== nuovo) {
    ta.setSelectionRange(a, v.length - b);
    const t = nuovo.slice(a, nuovo.length - b);
    if (t) document.execCommand('insertText', false, t); else document.execCommand('delete');
  }
  ta.setSelectionRange(cursore, cursore);
}
// Il nome sparisce: era un comando, non testo del prompt. Testo e domande dei template già aperti restano
function apri(t) {
  const L = righeTesto();
  if (t === LISTA) { const v = [...L.slice(0, -1), 'template'].join('\n'); sostituisci(v, v.length); return aggiorna(); }
  const base = L.slice(0, -1).filter((r) => !vuota(r)).join('\n').trimEnd();
  const v = t.riga && !base.includes(t.riga) ? `${base}\n\n${t.riga}` : base;
  if (!S.aperti.includes(t)) S.aperti.push(t);
  S.qui = 0;
  sostituisci(v, base.length);
  aggiorna();
}
// La sezione va al suo posto nell'ordine dei template aperti
function compila(t) {
  if (!richiesta()) return ta.focus();
  const ordine = sezioni().map((s) => s[0]);
  const L = righeTesto().filter((r) => !vuota(r)).join('\n').trimEnd().split('\n');
  let a = L.findIndex((r) => ordine.indexOf(titolo(r)) > ordine.indexOf(t));
  if (a < 0) { if (!L.some(titolo)) L.push(''); a = L.length; }
  L.splice(a, 0, t + ': ');
  S.qui = 0;
  sostituisci(L.join('\n'), L.slice(0, a + 1).join('\n').length);
  aggiorna();
}
function togliTitolo() {
  const i = ta.value.slice(0, ta.selectionStart).split('\n').length - 1, L = righeTesto();
  if (!fineRiga() || !vuota(L[i])) return false;
  L.splice(i, 1);
  const prima = L.slice(0, i).join('\n').trimEnd();
  const v = i === L.length ? prima : L.join('\n');
  sostituisci(v, prima.length);
  return true;
}
function chiudi() { if (candidati().length) S.zitto = true; else S.aperti = []; }
function scegli(i) { const c = candidati(); if (c.length) apri(c[i]); else if (mancanti()[i]) compila(mancanti()[i][0]); }
function esempio(k) {
  Object.assign(S, { esempio: k, aperti: [], qui: 0, zitto: false });
  if (ESEMPI[k][2]) S.aperti = TEMPLATE.filter((t) => t.nomi[0] === ESEMPI[k][2]);
  ta.value = ESEMPI[k][1];
  ta.focus();
  ta.setSelectionRange(ta.value.length, ta.value.length);
}
function barra() {
  Stile.applica(Stile.tema(S.tema));
  const g = (nome, k, vs) => `<div class="g"><span>${nome}</span>${vs.map(([v, n]) => `<button class="${S[k] === v ? 'on' : ''}" aria-pressed="${S[k] === v}" data-k="${k}" data-v="${v}">${n}</button>`).join('')}</div>`;
  $('#scelta').hidden = q.get('foto') === '1';
  $('#scelta').innerHTML = g('Esempio', 'esempio', Object.entries(ESEMPI).map(([k, v]) => [k, v[0]])) + g('Tema', 'tema', [['mocha', 'Mocha'], ['latte', 'Latte'], ['darcula', 'Darcula']]);
}

ta.addEventListener('input', (e) => {
  S.zitto = false;
  // Annullando l'apertura torna il nome scritto, e con lui la scelta (l'annullamento lo lascia selezionato)
  const nome = norma(ultima());
  if (e.inputType === 'historyUndo' && S.aperti.length && nome.length > 1 && ['template', ...S.aperti.at(-1).nomi].some((n) => n.startsWith(nome))) {
    S.aperti.pop();
    ta.setSelectionRange(ta.value.length, ta.value.length);
  }
  if (candidati().length) S.qui = 0;
  aggiorna();
});
document.addEventListener('selectionchange', () => { if (document.activeElement === ta) aggiorna(); });
ta.addEventListener('keydown', (e) => {
  if (e.isComposing || e.ctrlKey || e.altKey || e.metaKey || e.shiftKey) return;
  const c = candidati().length, m = c ? 0 : mancanti().length, n = c || (richiesta() ? m : 0);
  if (e.key === 'Tab') { e.preventDefault(); if (c || (n && fineRiga())) scegli(S.qui); else if (!m) document.execCommand('insertText', false, '  '); }
  else if (e.key === 'ArrowDown' && n > 1 && suUltima()) { e.preventDefault(); S.qui = (S.qui + 1) % n; aggiorna(); }
  else if (e.key === 'ArrowUp' && n && suUltima() && S.qui > 0) { e.preventDefault(); S.qui--; aggiorna(); }
  else if (e.key === 'Escape' && (c || m)) { e.preventDefault(); chiudi(); aggiorna(); }
  // Backspace su un titolo ancora vuoto lo toglie intero e la sezione ritorna fra le proposte
  else if (e.key === 'Backspace' && togliTitolo()) { e.preventDefault(); aggiorna(); }
});
document.addEventListener('click', (e) => {
  const el = e.target.closest('[data-riga],[data-a],[data-k]');
  if (!el) { if (e.target.closest('.testo') && e.target !== ta) ta.focus(); return; }
  const d = el.dataset;
  if (d.riga) return scegli(Number(d.riga));
  if (d.a) { chiudi(); ta.focus(); }
  if (d.k === 'esempio') esempio(d.v); else if (d.k) { S[d.k] = d.v; ta.focus(); }
  if (d.k) barra();
  aggiorna();
});
barra();
esempio(ESEMPI[S.esempio] ? S.esempio : 'vuoto');
aggiorna();
