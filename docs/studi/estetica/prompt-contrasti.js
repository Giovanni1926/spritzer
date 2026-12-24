'use strict';
// Alternative per mostrare due richieste in contrasto: lo stato è uno solo, così un click si confronta su tutte.
const q = new URLSearchParams(location.search);
const S = { variant: q.get('variant') || 'tutte', caso: q.get('caso') || 'tre', aperta: q.get('aperta') || '1', tema: q.get('tema') || 'mocha', att: '', esito: {} };
const E = (s) => s.replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' }[c]));
// k: le parole che si scontrano dentro la frase
const F = {
  dip: { t: 'Non aggiungere dipendenze al progetto.', k: 'Non aggiungere dipendenze' },
  zod: { t: 'Per gli schemi installa zod.', k: 'installa zod' },
  data: { t: 'Per le date va bene date-fns.', k: 'date-fns' },
  tre: { t: 'Il riepilogo finale sta in massimo 3 righe.', k: 'massimo 3 righe' },
  npm: { t: 'Usa solo npm.', k: 'solo npm' },
  pnpm: { t: 'Installa i pacchetti con pnpm.', k: 'pnpm' },
  nocommit: { t: 'Non fare commit.', k: 'Non fare commit' },
  commit: { t: 'Alla fine fai il commit.', k: 'fai il commit' },
  venti: { t: 'Chiudi con un riepilogo di almeno 20 righe.', k: 'almeno 20 righe' },
};
const COPPIE = [
  { id: 'p1', n: 1, a: 'dip', b: 'zod', ms: 'Installare zod aggiunge una dipendenza.', tranne: ', tranne zod' },
  { id: 'p2', n: 2, a: 'tre', b: 'venti', ms: 'Prima «massimo 3 righe», qui «almeno 20 righe»: non possono valere insieme.' },
  { id: 'p3', n: 3, a: 'dip', b: 'data', adv: 1, ms: 'date-fns potrebbe essere una dipendenza nuova.', tranne: ', tranne date-fns' },
  { id: 'p4', n: 4, a: 'npm', b: 'pnpm', ms: 'Prima chiedi solo npm, qui pnpm: quale vale?' },
  { id: 'p5', n: 5, a: 'nocommit', b: 'commit', ms: '«Non fare commit.» lo vieta, qui invece lo chiedi.' },
];
const LOG = Array.from({ length: 26 }, (_, i) => `test orders.validate caso ${String(i + 1).padStart(2, '0')} ... ok`);
const RIGHE = {
  tre: [['Valida gli ingressi dell’API degli ordini. ', { f: 'dip' }], [{ f: 'tre' }], [''], ['I campi sono in src/api/orders.ts: id, data, importo e stato.'], [{ f: 'zod' }, ' I messaggi di errore restano in italiano.'], [{ f: 'data' }], [{ f: 'venti' }]],
  uno: [['Valida gli ingressi dell’API degli ordini. ', { f: 'dip' }], [''], ['I campi sono in src/api/orders.ts: id, data, importo e stato.'], [{ f: 'zod' }, ' I messaggi di errore restano in italiano.']],
};
RIGHE.molti = [RIGHE.tre[0], [{ f: 'tre' }, ' ', { f: 'npm' }], [{ f: 'nocommit' }], ...RIGHE.tre.slice(2, 6), [{ f: 'pnpm' }], [{ f: 'venti' }], [{ f: 'commit' }]];
RIGHE.lontane = [RIGHE.uno[0], [''], ...LOG.map((l) => [{ log: l }]), [''], ...RIGHE.uno.slice(2)];
// segno: come si vede nel testo; filo: 1 sempre, 2 solo su quella aperta o sotto il mouse; dove si risolve: lato, riga
const V = {
  oggi: { nome: 'Oggi', per: 'Le due frasi intere, stesso segno. Nella nota si leggono, ma non si sceglie.', segno: 'pieno' },
  A: { nome: 'A · Solo le parole', per: 'Il segno sta sulle parole che si scontrano; la frase si colora appena quando è aperta.', segno: 'parole' },
  B: { nome: 'B · Filo a margine', per: 'Una linea unisce le righe, accanto ai simboli; al massimo due, le altre col mouse o aprendo la nota.', segno: 'filo', filo: 1 },
  C: { nome: 'C · Numeri', per: 'Ogni coppia ha un numero, uguale sulle due frasi e nella nota.', segno: 'pieno', num: 1 },
  D: { nome: 'D · Nella riga', per: 'Sotto la seconda frase c’è la prima; il click apre lì la scelta.', segno: 'parole', solo2: 1, riga: 1 },
  E: { nome: 'E · Quale vale?', per: 'Nel testo come oggi; la nota diventa una domanda e la risposta corregge il testo.', segno: 'pieno', scelta: 1 },
  F: { nome: 'F · A + B + E', per: 'Parole nel testo, filo solo sulla coppia aperta o sotto il mouse, scelta nella nota.', segno: 'parole', filo: 2, scelta: 1 },
};
const ico = (p) => `<i class="gr ${p.adv ? 'con' : 'dec'}">${p.adv ? '\uE82F' : '\uE7BA'}</i>`;
const act = (a, id = '', x = '') => `data-a="${a}" data-id="${id}" data-x="${x}"`;
const cl = (p) => `p ${p.adv ? 'adv' : ''} ${S.att === p.id ? 'su' : ''}`;
const presenti = () => COPPIE.filter((p) => S.caso === 'molti' || p.n <= (S.caso === 'tre' ? 3 : 1));
const tolta = (f) => presenti().some((p) => (S.esito[p.id] === 'a' && p.b === f) || (S.esito[p.id] === 'b' && p.a === f));
const vive = () => presenti().filter((p) => !S.esito[p.id] && !tolta(p.a) && !tolta(p.b));
const riga = (f) => RIGHE[S.caso].findIndex((r) => r.some((s) => s.f === f)) + 1;
const testoDi = (f) => {
  const agg = presenti().filter((p) => p.a === f && S.esito[p.id] === 'tranne').map((p, i) => (i ? p.tranne.replace(', tranne', ' e') : p.tranne)).join('');
  return F[f].t.replace(/\.$/, agg + '.');
};

function frase(f, v) {
  if (tolta(f)) return '';
  const mie = vive().filter((p) => p.a === f || p.b === f), t = testoDi(f);
  // Con più contrasti sulla stessa frase comanda quello aperto, poi il più grave
  const p = mie.find((x) => x.id === S.att) || mie[0];
  if (!p) return E(t);
  if (v.solo2 && p.b !== f && S.att !== p.id) return E(t);
  const [prima, dopo] = t.split(F[f].k);
  const dentro = v.segno === 'parole' ? `${E(prima)}<span class="chiave">${E(F[f].k)}</span>${E(dopo)}` : E(t);
  const num = v.num ? mie.map((x) => `<span class="num p ${x.adv ? 'adv' : ''}">${x.n}</span>`).join('') : '';
  return `<span class="fr2 ${v.segno} ${cl(p)}" role="button" tabindex="0" data-f="${f}" data-p="${mie.map((x) => x.id).join(' ')}" ${act('frase', f)}>${dentro}${num}</span>`;
}
const scelte = (p) => `<p>${E(p.ms)}</p>${[['a', p.a], ['b', p.b]].map(([x, f]) => `<button class="opz" ${act('esito', p.id, x)}><span>${E(testoDi(f))}<small>riga ${riga(f)} · l’altra frase si toglie</small></span><span class="u">Tieni</span></button>`).join('')}${p.tranne ? `<button class="opz" ${act('esito', p.id, 'tranne')}><span>Valgono tutte e due<small>aggiunge «${E(p.tranne.slice(2))}» alla riga ${riga(p.a)}</small></span><span class="u">Aggiungi</span></button>` : ''}<div class="muovi"><button class="btn pia" ${act('esito', p.id, 'ignora')}>Non è un contrasto</button></div>`;
const lette = (p) => `<p>${E(p.ms)}</p>${[p.a, p.b].map((f) => `<button class="frase" ${act('vai', f)}>${E(testoDi(f))}</button>`).join('')}<div class="muovi">${p.tranne ? `<button class="btn pri" ${act('esito', p.id, 'tranne')}>Aggiungi «${E(p.tranne.slice(2))}»</button>` : ''}<button class="btn" ${act('esito', p.id, 'ignora')}>Ignora</button></div>`;

function testo(v) {
  const l = vive();
  const h = RIGHE[S.caso].map((r) => {
    if (r[0].log) return `<div class="ln inc"><span class="gt"></span><span class="tx">${r[0].log}</span></div>`;
    const ids = r.filter((s) => s.f).map((s) => s.f);
    const corpo = r.map((s) => (s.f ? frase(s.f, v) : E(s))).join('');
    if (ids.length && !corpo.trim()) return '';
    const qui = l.filter((p) => ids.includes(p.b)), tocca = v.solo2 ? qui : l.filter((p) => ids.includes(p.a) || ids.includes(p.b));
    const forte = tocca.find((p) => !p.adv) || tocca[0];
    const sotto = v.riga ? qui.map((p) => (S.att === p.id
      ? `<div class="peek p ${p.adv ? 'adv' : ''}"><div class="dentro">${scelte(p)}</div></div>`
      : `<button class="cita p ${p.adv ? 'adv' : ''}" ${act('nota', p.id)}><i>In contrasto</i> con la riga ${riga(p.a)}: «${E(testoDi(p.a))}»</button>`)).join('') : '';
    return `<div class="ln"><span class="gt">${forte ? ico(forte) : ''}</span><span class="tx">${corpo || ' '}</span></div>${sotto}`;
  }).join('');
  const lontana = v.filo ? '<div class="lontana"></div>' : '';
  return `<div class="testo ${v.segno} ${v.filo === 1 && l.length ? 'largo' : ''}">${lontana}<div class="foglio2">${h}${v.filo ? `<svg class="fili ${v.filo === 2 ? 'solo' : ''}" aria-hidden="true"></svg>` : ''}</div></div>`;
}
function lato(v) {
  const l = vive(), fatti = presenti().length - l.length, d = l.filter((p) => !p.adv).length;
  const card = (p) => {
    const on = S.att === p.id && !v.riga;
    const ti = v.scelta ? 'Quale vale?' : 'Richieste in contrasto';
    return `<div class="card ${on ? 'on' : ''}" data-p="${p.id}"><button class="testa" ${act('nota', S.att === p.id ? '' : p.id)}>${ico(p)}${v.num ? `<span class="num p ${p.adv ? 'adv' : ''}" style="margin:0">${p.n}</span>` : ''}<span class="ti">${ti}</span><span class="es">${on ? '' : E(F[p.b].k)}</span></button>${on ? `<div class="dentro p ${p.adv ? 'adv' : ''}">${(v.scelta ? scelte : lette)(p)}</div>` : ''}</div>`;
  };
  const gr = (nome, x) => (x.length ? `<div class="gruppo"><span class="etichetta">${nome}</span><span>${x.length}</span></div>${x.map(card).join('')}` : '');
  return `<div class="lato"><div class="corpo"><b>${d ? `${d} da decidere` : 'Pronto da inviare'}</b>${gr('Da decidere', l.filter((p) => !p.adv))}${gr('Consigli', l.filter((p) => p.adv))}${fatti ? `<div class="nota3">Risolti: ${fatti} <button class="btn pia" ${act('annulla')}>Annulla tutto</button></div>` : ''}</div></div>`;
}
// Contrasti con una frase in comune stanno sullo stesso filo
function gruppi() {
  const g = [];
  for (const p of vive()) {
    const mio = g.find((x) => x.some((c) => [c.a, c.b].some((f) => f === p.a || f === p.b)));
    if (mio) mio.push(p); else g.push([p]);
  }
  return g.sort((a, b) => a.every((p) => p.adv) - b.every((p) => p.adv));
}
// Le corsie sono due: prima i contrasti da decidere. Quello aperto, se non c'è, prende la seconda
function corsie() {
  const g = gruppi(), viste = g.slice(0, 2), aperto = g.find((x) => x.some((p) => p.id === S.att));
  if (aperto && !viste.includes(aperto)) viste[1] = aperto;
  return g.map((gr) => ({ gr, corsia: viste.indexOf(gr) }));
}
// Tronco e agganci del gruppo: ogni tratto ha il colore del contrasto più grave che ci passa
function tronco(gr, x, y) {
  const nodi = [...new Set(gr.flatMap((p) => [p.a, p.b]))].sort((a, b) => y(a) - y(b));
  const grave = (l) => l.find((p) => !p.adv) || l[0];
  const tratto = (p, d) => `<path class="base p ${p.adv ? 'adv' : ''}" d="${d}"/>`;
  return nodi.map((f, i) => {
    const giu = nodi[i + 1], sopra = giu && gr.filter((p) => y(p.a) <= y(f) && y(p.b) >= y(giu));
    return tratto(grave(gr.filter((p) => p.a === f || p.b === f)), `M${x} ${y(f)}H20`) + (sopra?.length ? tratto(grave(sopra), `M${x} ${y(f)}V${y(giu)}`) : '');
  }).join('');
}
// Il filo si misura sul testo già disegnato
function fili(cella, v) {
  const svg = cella.querySelector('svg.fili'), foglio = cella.querySelector('.foglio2'), t = cella.querySelector('.testo');
  if (!svg) return;
  const y0 = foglio.getBoundingClientRect().top;
  const y = (f) => cella.querySelector(`[data-f="${f}"]`).getClientRects()[0].top - y0 + 9;
  const coppia = (p, x, fine) => { const d = `M${fine} ${y(p.a)}H${x}V${y(p.b)}H${fine}`; return `<path class="alone" data-p="${p.id}" d="${d}"/><path class="${cl(p)}" data-p="${p.id}" d="${d}"/>`; };
  if (v.filo === 2) svg.innerHTML = vive().map((p) => coppia(p, 4, 9)).join('');
  else {
    const c = corsie(), x = (n) => (n === 1 ? 13 : 6);
    svg.innerHTML = c.filter((k) => k.corsia >= 0).map((k) => tronco(k.gr, x(k.corsia), y)).join('') + c.flatMap((k) => k.gr.map((p) => coppia(p, x(k.corsia < 0 ? 1 : k.corsia), 20))).join('');
  }
  const p = vive().find((x) => x.id === S.att), el = cella.querySelector('.lontana');
  const ya = p ? y(p.a) : 0;
  const mostra = () => { el.innerHTML = p && ya < t.scrollTop - 6 ? `<button class="p ${p.adv ? 'adv' : ''}" ${act('vai', p.a)}><i class="gr">\uE70E</i>riga ${riga(p.a)} · ${E(testoDi(p.a))}</button>` : ''; };
  t.addEventListener('scroll', mostra);
  mostra();
}
function disegna(inizio) {
  Stile.applica(Stile.tema(S.tema));
  const app = document.getElementById('app'), sc = app.scrollTop;
  const dentro = [...app.querySelectorAll('.testo')].map((t) => t.scrollTop);
  const chi = S.variant === 'tutte' ? Object.keys(V) : [S.variant];
  app.innerHTML = `<div class="griglia ${chi.length === 1 ? 'sola' : ''}">${chi.map((k) => `<section class="cella" data-v="${k}"><div class="capo"><b>${V[k].nome}</b><span>${V[k].per}</span></div><div class="due">${testo(V[k])}${lato(V[k])}</div></section>`).join('')}</div>`;
  app.scrollTop = sc;
  app.querySelectorAll('.cella').forEach((c, i) => {
    const t = c.querySelector('.testo');
    t.scrollTop = inizio ? (S.caso === 'lontane' ? t.scrollHeight : 0) : dentro[i] || 0;
    fili(c, V[c.dataset.v]);
  });
  const g = (nome, k, vs) => `<div class="g"><span>${nome}</span>${vs.map(([x, l]) => `<button class="${S[k] === x ? 'on' : ''}" aria-pressed="${S[k] === x}" data-k="${k}" data-v="${x}">${l}</button>`).join('')}</div>`;
  const nav = document.getElementById('scelta');
  nav.hidden = q.get('foto') === '1';
  nav.innerHTML = g('Vista', 'variant', [['tutte', 'Tutte'], ...Object.entries(V).map(([k, v]) => [k, k === 'oggi' ? 'Oggi' : k])]) + g('Caso', 'caso', [['uno', 'Uno'], ['tre', 'Tre, frase in comune'], ['molti', 'Cinque'], ['lontane', 'Frasi lontane']]) + g('Nota', 'aperta', [['0', 'Chiusa'], ['1', 'Aperta']]) + g('Tema', 'tema', [['mocha', 'Mocha'], ['latte', 'Latte'], ['darcula', 'Darcula']]);
}
const riparti = () => { S.esito = {}; S.att = S.aperta === '1' ? 'p1' : ''; };
document.addEventListener('click', (e) => {
  const k = e.target.closest('[data-k]');
  if (k) { S[k.dataset.k] = k.dataset.v; if (k.dataset.k !== 'tema') riparti(); return disegna(true); }
  const el = e.target.closest('[data-a]');
  if (!el) return;
  const { a, id, x } = el.dataset;
  if (a === 'vai') return el.closest('.cella').querySelector(`[data-f="${id}"]`)?.scrollIntoView({ block: 'center' });
  if (a === 'nota') S.att = id;
  // Più contrasti sulla stessa frase: i click passano dall'uno all'altro, come nell'app
  if (a === 'frase') { const m = vive().filter((p) => p.a === id || p.b === id); S.att = m[(m.findIndex((p) => p.id === S.att) + 1) % m.length].id; }
  if (a === 'esito') { S.esito[id] = x; S.att = vive()[0]?.id || ''; }
  if (a === 'annulla') riparti();
  disegna();
});
document.addEventListener('keydown', (e) => {
  if ((e.key === 'Enter' || e.key === ' ') && e.target.matches('span[data-a]')) { e.preventDefault(); e.target.click(); }
});
document.addEventListener('mouseover', (e) => {
  document.querySelectorAll('.hov').forEach((x) => x.classList.remove('hov'));
  const p = e.target.closest('[data-p]');
  if (!p) return;
  const id = p.dataset.p.split(' ').find((x) => x === S.att) || p.dataset.p.split(' ')[0];
  p.closest('.cella').querySelectorAll('.fr2, .fili path[data-p]').forEach((x) => { if (x.dataset.p.split(' ').includes(id)) x.classList.add('hov'); });
});
window.addEventListener('resize', () => disegna());
riparti();
disegna(true);
