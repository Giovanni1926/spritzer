'use strict';
// Mockup del pane «conversazione». I messaggi sono dati (tu / lui / passo / file) come li darebbe il modello comune degli
// agenti: Claude Code e Copilot usano lo stesso disegno, cambia solo chi li produce.
const q = new URLSearchParams(location.search);
const S = { stato: q.get('stato') || 'permesso', tema: q.get('tema') || 'mocha', agente: 'Claude Code', modello: 'Opus 5.6', progetto: [
  { nome: 'documentatore', motore: 'GitHub Copilot', modello: 'Automatico', ob: 'Scrive e aggiorna commenti e documentazione, senza toccare il codice.', on: true },
  { nome: 'revisore', motore: 'Codex', modello: 'GPT-6.3-Astra', ob: 'Rilegge un diff e segnala errori, casi mancanti e test da aggiungere.', on: true }], aperti: { cart: true, del: true }, extra: [], giro: 0 };
if (S.stato === 'delega') Object.assign(S, { stato: 'lavoro', scena: 'delega', del: 'lavoro' });
if (S.stato === 'ragiona') Object.assign(S, { stato: 'lavoro', ragiona: 'Geoliering' });
const E = (s) => s.replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' }[c]));
const ico = (c, k = '') => `<i class="ico ${k}" aria-hidden="true">${c}</i>`;
const $ = (s) => document.querySelector(s);

// ---------- dati ----------
const INIZIO = [
  { tu: 'Collega i codici sconto al carrello: il totale deve usarli.\nPoi aggiungi i test e lanciali.' },
  { lui: '<p>Parto da come il carrello calcola il totale e da cosa c’è già in <code>discounts.ts</code>.</p>' },
  { passi: [
    { id: 'letti', i: '\uE8A5', v: 'Letti', o: 'cart.ts, discounts.ts', e: '90 righe', u: 'src/cart.ts       <span class="d">righe 1-52</span>\nsrc/discounts.ts  <span class="d">righe 1-38</span>' },
    { id: 'cerca', i: '\uE721', v: 'Cercato', o: 'applyDiscount', e: '1 risultato', u: 'src/discounts.ts:21: export function applyDiscount(d: Discount, gross: number): number {' },
  ] },
  { lui: '<p><code>applyDiscount</code> esiste ma nessuno la chiama. La uso in <code>total</code>, che non deve mai scendere sotto zero.</p>' },
];
const FILE = [
  { file: 'cart', nome: 'src/cart.ts', piu: 4, meno: 1, righe: [
    [' ', 1, 'import type { Discount } from "./discounts.js";'], ['+', 2, 'import { applyDiscount } from "./discounts.js";'], ['~'],
    [' ', 42, 'export function total(cart: Cart): number {'], ['-', 42, '  return subtotal(cart);'],
    ['+', 43, '  const gross = subtotal(cart);'], ['+', 44, '  if (!cart.discount) return gross;'],
    ['+', 45, '  return Math.max(0, gross - applyDiscount(cart.discount, gross));'], [' ', 46, '}'],
  ] },
  { file: 'test', nome: 'tests/cart.test.ts', piu: 6, meno: 0, righe: [
    ['+', 31, 'test.each(['], ['+', 32, '  ["WELCOME10", 4800, 4320],'], ['+', 33, '  ["BEANS5", 1800, 1300],'], ['+', 34, '  ["GIFT50", 3000, 0],'],
    ['+', 35, '])("%s su %i centesimi", (code, gross, expected) => {'], ['+', 36, '  expect(total(cartWith(code, gross))).toBe(expected); });'],
  ] },
];
const PROVA = { passi: [{ id: 'npm', i: '\uE756', v: 'Eseguito', o: 'npm test -- --reporter=dot', e: '27 test passati · 3,1 s', ok: 1, u: '<span class="g">···························</span>\n\nTest Files  <span class="g">4 passed</span> (4)\n     Tests  <span class="g">27 passed</span> (27)\n  Duration  3.1s' }] };
const FINE = '<p>Fatto: il totale del carrello ora usa i codici sconto e tutti i test passano. I tre casi nuovi:</p>'
  + '<table><tr><th>Codice</th><th class="num">Carrello</th><th class="num">Sconto</th><th class="num">Totale</th></tr>'
  + [['WELCOME10', '48,00 €', '4,80 €', '43,20 €'], ['BEANS5', '18,00 €', '5,00 €', '13,00 €'], ['GIFT50', '30,00 €', '30,00 €', '0,00 €']].map((r) => `<tr><td><code>${r[0]}</code></td><td class="num">${r[1]}</td><td class="num">${r[2]}</td><td class="num">${r[3]}</td></tr>`).join('')
  + '</table><p><code>GIFT50</code> vale 50 € ma il carrello ne costa 30: i 20 € che avanzano si perdono. Se devono restare come credito serve un’altra modifica.</p>';
const COPILOT = [
  { tu: 'Perché il test degli ordini a volte fallisce?' },
  { passi: [
    { id: 'c1', i: '\uE8A5', v: 'Letti', o: 'orders.ts, orders.test.ts', e: '118 righe', u: 'src/orders.ts\ntests/orders.test.ts' },
    { id: 'c2', i: '\uE756', v: 'Eseguito', o: 'npx vitest run orders', e: '1 fallito', ko: 1, u: 'expected \'2026-12-28\' to be \'2026-12-27\'' },
  ] },
  { lui: '<p>Il test usa l’ora vera: a cavallo della mezzanotte l’ordine e il confronto cadono in due giorni diversi. Basta un orologio finto:</p>'
    + '<pre><code>vi.<span class="f">useFakeTimers</span>();\nvi.<span class="f">setSystemTime</span>(<span class="s">"2026-12-27T10:00"</span>);</code></pre><p>Lo aggiungo al test?</p>' },
];
const FINTA = '<p>Questo è un mockup: qui comparirebbe la risposta vera, un pezzo alla volta, mentre l’agente lavora senza terminale.</p>';
// Delega: Claude chiama lo strumento MCP di Spritzer, che avvia Copilot; i suoi passi arrivano nella scheda e nel suo pane.
const DELEGA = [
  { tu: 'Quando lo sconto supera il totale, tieni il resto come credito.\nAggiungi anche i commenti JSDoc a orders.ts.' },
  { lui: '<p>I commenti toccano solo <code>orders.ts</code>, quindi li passo al <b>documentatore</b>. Io intanto aggiungo il credito.</p>' },
  { delega: 1 },
  { passi: [{ id: 'd1', i: '\uE8A5', v: 'Letti', o: 'cart.ts, discounts.ts', e: '93 righe', u: 'src/cart.ts       <span class="d">righe 1-55</span>\nsrc/discounts.ts  <span class="d">righe 1-38</span>' }] },
  { file: 'disc', nome: 'src/discounts.ts', piu: 5, meno: 0, righe: [
    [' ', 38, '}'], ['+', 39, ''], ['+', 40, 'export function leftover(d: Discount, gross: number): number {'], ['+', 41, '  if (d.kind !== "fixed") return 0;'], ['+', 42, '  return Math.max(0, d.amount - gross);'], ['+', 43, '}'],
  ] },
];
const COMPITO = 'In src/orders.ts aggiungi un commento JSDoc a ogni funzione esportata: che cosa fa, parametri, valore restituito.\nNon cambiare il codice e non toccare altri file. Alla fine dimmi quali funzioni hai commentato.';
const passiCopilot = () => [
  { id: 's1', i: '\uE8A5', v: 'Letto', o: 'orders.ts', e: '64 righe', u: 'src/orders.ts  <span class="d">righe 1-64</span>' },
  { id: 's2', i: '\uE70F', v: 'Modificato', o: 'orders.ts', e: '<span class="piu">+18</span>', u: '<span class="g">+/** Crea un ordine dal carrello e ne fissa il totale. */</span>' },
];
const ESITO = '<p>Ho commentato <code>createOrder</code>, <code>orderTotal</code> e <code>listOrders</code>. Il codice non è cambiato.</p>';
const FINE_DELEGA = '<p>Il credito residuo c’è: <code>leftover</code> restituisce quanto avanza da uno sconto fisso, quindi con <code>GIFT50</code> su 30 € restano 20 €.</p><p>Il documentatore ha commentato le tre funzioni di <code>orders.ts</code>. Ho riletto il suo diff: solo commenti.</p>';
// Modelli come li dichiara ogni agente (letti il 27/12/2026; Copilot non è installato qui: voci d'esempio).
const MODELLI = {
  'Claude Code': ['Opus 5.6', 'Sonnet 5.6', 'Fable 5.2', 'Haiku 5.5', 'Opus 5.5', 'Sonnet 5.5', 'Fable 5.1', 'Haiku 4.5'],
  Codex: ['GPT-6.3-Astra', 'GPT-6.2-Sol', 'GPT-6.2-Astra', 'GPT-6.1 Terra', 'GPT-6.1-Sol', 'GPT-6-Astra', 'GPT-6-Sol', 'GPT-6-Luna', 'GPT-5.6-Sol', 'GPT-5.6-Terra', 'GPT-5.6-Luna', 'GPT-5.5'],
  'GitHub Copilot': ['Automatico'],
  opencode: ['DeepSeek / DeepSeek V4.1 Flash 1214', 'DeepSeek / DeepSeek V4 Pro', 'Claude Agent / Claude Opus 5.6', 'Claude Agent / Claude Sonnet 5.6', 'Claude Agent / Claude Haiku 5.5', 'Ollama Local / Llama 3.1 8B', 'Ollama Local / Qwen 3 Coder 30B', 'OpenCode Go / GLM-5.4', 'OpenCode Go / GPT-6 Luna', 'OpenCode Go / Grok 4.7', 'OpenCode Go / Kimi K3.1 Pro', 'OpenCode Go / MiniMax M4', 'OpenCode Go / Qwen4 Max', 'OpenCode Go / Step 5'],
  Antigravity: ['Gemini Neon', 'Gemini Carbon', 'Gemini Helium', 'Gemini Hydrogen', 'Orchestrator (Neon)', 'Orchestrator (Carbon)', 'Claude Opus 5.5', 'Claude Sonnet 5.5'],
};
const modello = () => (MODELLI[S.agente].includes(S.modello) ? S.modello : MODELLI[S.agente][0]);
const corto = (m) => m.split(' / ').pop();
const AGENTI = [['Claude Code', 'installato, usa il tuo accesso'], ['Codex', 'installato, usa il tuo accesso'], ['GitHub Copilot', 'installato, usa il tuo accesso'], ['opencode', 'installato, usa il tuo accesso'], ['Antigravity', 'installato, usa il tuo accesso']];
const SESSIONI = [['Rivedi le query degli ordini', 'Claude Code', '2 ore fa'], ['Riassumi i TODO aperti nel README', 'Claude Code', 'ieri'], ['Aggiorna le dipendenze di sviluppo', 'GitHub Copilot', '3 giorni fa']];

// ---------- disegno dei messaggi ----------
function passo(p) {
  const on = S.aperti[p.id];
  return `<button class="passo" data-apri="${p.id}" aria-expanded="${!!on}">${ico(p.i)}<span>${p.v}</span><span class="ogg">${E(p.o)}</span><span class="es ${p.ok ? 'si' : p.ko ? 'no' : ''}">${p.e}</span><span class="chev">${on ? '\uE96E' : '\uE970'}</span></button>${on ? `<div class="uscita">${p.u}</div>` : ''}`;
}
function file(f) {
  const on = S.aperti[f.file];
  const riga = ([s, n, t]) => (s === '~' ? '<div class="salto">⋯</div>' : `<div class="${s === '+' ? 'add' : s === '-' ? 'del' : ''}"><span class="nr">${n}</span><span class="sg">${s}</span><span>${E(t)}</span></div>`);
  return `<div class="file"><button data-apri="${f.file}" aria-expanded="${!!on}"><span class="chev">${on ? '\uE96E' : '\uE970'}</span><span class="nome">${f.nome}</span><span class="conta"><span class="piu">+${f.piu}</span>${f.meno ? `<span class="meno">−${f.meno}</span>` : ''}</span></button>${on ? `<div class="diff">${f.righe.map(riga).join('')}</div>` : ''}</div>`;
}
function delega() {
  const on = S.aperti.del, [dot, t] = { lavoro: ['working', 'al lavoro · 42 s'], finito: ['done', 'finito · 58 s'], fermo: ['idle', 'interrotto'] }[S.del];
  return `<div class="file delega"><button data-apri="del" aria-expanded="${!!on}"><span class="chev">${on ? '\uE96E' : '\uE970'}</span><span class="dot ${dot}"></span><b>documentatore</b><span class="cosa">GitHub Copilot · Commenti JSDoc in orders.ts</span><span class="conta muted">${t}</span></button>${on ? `<div class="dentro">${passiCopilot().map(passo).join('')}${S.del === 'finito' ? `<div class="lui">${ESITO}</div>` : ''}</div>` : ''}</div>`;
}
// Mentre ragiona: arancia che diventa spritz e un verbo a caso; dopo, una riga richiusa come quelle degli strumenti.
const ragiona = (verbo, s) => `<div class="ragiona" role="status" aria-label="L'agente sta ragionando">${Spritz.elemento(q.get('foto') === '1' ? q.get('t') || 0.5 : null)}<span class="verbo">${E(verbo)}…</span><span class="muted">${s} s</span></div>`;
const ragionato = (m) => passo({ id: m.rid, i: '\uEA80', v: 'Ragionamento', o: '', e: `${m.s} s`, u: 'Il testo del ragionamento, se l’agente lo manda.' });
const messaggio = (m) => (m.pensa ? ragiona(m.pensa, m.s) : m.rid ? `<div>${ragionato(m)}</div><div class="lui">${m.lui}${m.vivo ? '<span class="cursore"></span>' : ''}</div>` : m.delega ? delega() : m.da ? `<div class="tu"><small>Compito da Claude</small>${E(m.da)}</div>` : m.tu ? `<div class="tu">${E(m.tu)}</div>` : m.passi ? `<div>${m.passi.map(passo).join('')}</div>` : m.file ? file(m) : `<div class="lui">${m.lui}${m.vivo ? '<span class="cursore"></span>' : ''}</div>`);
function messaggi() {
  if (S.stato === 'nuova') return [];
  if (S.solo) return S.extra;
  if (S.scena) return [...DELEGA, ...S.extra];
  const base = [...INIZIO];
  if (S.ragiona) return [...base.slice(0, 3), { pensa: S.ragiona, s: 7 }, ...S.extra];
  if ((S.stato === 'lavoro' && !S.dopo) || S.dopo === 'stop') return [...base.slice(0, 3), { lui: `<p><code>applyDiscount</code> esiste ma nessuno la chiama. La uso in <code>total</code>, che non deve${S.dopo ? '' : '<span class="cursore"></span>'}</p>` }, ...S.extra];
  base.push(...FILE);
  if (S.dopo === 'no') return [...base, ...S.extra];
  if (S.stato === 'finito' || S.dopo === 'si') base.push(PROVA);
  if (S.stato === 'finito' && !S.dopo) base.push({ lui: FINE });
  return [...base, ...S.extra];
}
function nuova() {
  return `<div class="col nuova"><h1>Con chi vuoi parlare in acme-shop?</h1>
  <div class="scelte" role="group" aria-label="Agente">${AGENTI.map(([n, d]) => `<button aria-pressed="${S.agente === n}" data-agente="${n}"><span class="rb"></span><b style="font-weight:600">${n}</b><span class="d">${d}</span></button>`).join('')}</div>
  <div class="opzioni"><span>Modello iniziale</span><button class="tendina scelta-m" data-lista="nuova" aria-haspopup="listbox">${E(modello())}${ico('\uE70D')}</button></div>
  <h2>Può delegare agli agenti del progetto <span class="file-agenti">.spritzer/agents.json</span></h2>
  <div class="deleghe">${S.progetto.map((a, i) => `<button role="switch" aria-checked="${a.on}" data-delega="${i}"><span class="interruttore ${a.on ? 'on' : ''}"></span><span class="chi"><b>${E(a.nome)}</b><small>${E(a.motore)}${a.modello ? ' · ' + E(corto(a.modello)) : ''}</small></span><span class="ob">${E(a.ob)}</span></button>`).join('')}
  ${S.modulo ? `<form class="modulo" id="modulo"><label>Nome<input name="nome" required placeholder="revisore" autocomplete="off"></label><label>Motore<select name="motore">${AGENTI.map(([n]) => `<option>${n}</option>`).join('')}</select></label><label>Modello<input type="hidden" name="modello" value="${E(MODELLI[AGENTI[0][0]][0])}"><button type="button" class="tendina scelta-m" data-lista="modulo" aria-haspopup="listbox"><span>${E(MODELLI[AGENTI[0][0]][0])}</span>${ico('\uE70D')}</button></label><label class="largo">Obiettivo<textarea name="ob" rows="2" required placeholder="Che cosa fa e quando passargli il lavoro"></textarea></label><div class="az largo"><button class="pulsante primario">Aggiungi</button><button type="button" class="pulsante" data-modulo="no">Annulla</button></div></form>` : `<button class="aggiungi" data-modulo="si">${ico('\uE710', 'm')}Aggiungi agente</button>`}</div>
  <h2>Riprendi una conversazione</h2>
  ${SESSIONI.map(([t, a, k]) => `<button class="riprendi" data-riprendi><span class="t">${t}</span><span class="muted">${a}</span><span class="q">${k}</span></button>`).join('')}</div>`;
}

// ---------- in fondo ----------
function dock() {
  if (S.stato === 'permesso') return `<div class="permesso" role="group" aria-labelledby="pt"><h2 id="pt">Claude vuole eseguire un comando</h2><pre>npm test -- --reporter=dot</pre><p>Esegue la suite dei test unitari in W:\\acme-shop</p>
  <div class="az"><button class="pulsante primario" data-permesso="si">Consenti <kbd>1</kbd></button><button class="pulsante" data-permesso="si">Consenti sempre «npm test» <kbd>2</kbd></button><button class="pulsante" data-permesso="no">Rifiuta <kbd>Esc</kbd></button></div></div>`;
  if (S.stato === 'lavoro') return `<div class="attesa"><span class="dot working"></span><b>Al lavoro${S.scena && S.del === 'lavoro' ? ' con documentatore' : ''}</b><span>${S.scena ? '51 s · 2,1k token' : S.dopo ? '1 min 24 s · 3,4k token' : '18 s · 1,2k token'}</span><span style="margin-left:auto">Esc interrompe</span></div>`;
  return '';
}
const segna = () => ({ nuova: `Scrivi a ${S.agente}: / per i comandi, @ per i file`, lavoro: 'Scrivi ancora: parte quando ha finito', permesso: 'Oppure scrivi che cosa fare invece', finito: `Scrivi a ${S.agente}` }[S.stato]);
const campo = (id, ph, modo, modello) => `<form class="campo-chat" id="${id}"><textarea rows="1" aria-label="Messaggio" placeholder="${ph}"></textarea><div class="strumenti">
  <button type="button" class="btn-ico" title="Allega un file" aria-label="Allega un file">${ico('\uE723')}</button><button type="button" class="btn-ico" title="Apri in Prompt Cleaner" aria-label="Apri in Prompt Cleaner">${ico('\uE70F')}</button>
  <button type="button" class="tendina lungo" title="Permessi">${modo}${ico('\uE70D')}</button><button type="button" class="tendina" title="Modello"${id === 'c1' ? ' data-lista="campo" aria-haspopup="listbox"' : ''}>${modello}${ico('\uE70D')}</button><span class="sp"></span>
  <button type="submit" class="manda" aria-label="Invia">${ico('\uE74A')}</button></div></form>`;

const STATI = { nuova: ['idle', ''], lavoro: ['working', 'al lavoro'], permesso: ['blocked', 'in attesa'], finito: ['done', 'finito'] };
function finestra() {
  const tab = (t, dot, cls, gl) => `<div class="tab ${cls}">${dot ? `<span class="dot ${dot}"></span>` : ''}<span class="term">${gl}</span><span class="lbl">${t}</span><span class="x">${ico('\uE711', 's')}</span></div>`;
  const riga = (t, k = '', l = 24) => `<div class="riga ${k}" style="padding-left:${l}px">${t}</div>`;
  const cart = (t, a) => `<div class="riga"><span class="chev">${a ? '\uE96E' : '\uE970'}</span>${t}</div>`;
  return `<div class="titolo"><div class="app"><img src="../../../assets/spritzer-256.png" alt=""><span class="nome">acme-shop</span></div>
  <div class="tabs"><span id="tab"></span>${tab('codex', 'done', '', '\uE756')}${tab('PowerShell', '', 'fondo', '\uE756')}<span class="btn-ico">${ico('\uE710')}</span><span class="btn-ico">${ico('\uE70D', 's')}</span></div><div class="spazio"></div>
  <span class="app-btn">${ico('\uE9D9')}</span><span class="app-btn on">${ico('\uE8B7')}</span><span class="app-btn">${ico('\uE90F')}</span><span class="app-btn">${ico('\uE713')}</span><span class="sep"></span>
  <span class="didascalia">${ico('\uE921')}</span><span class="didascalia">${ico('\uE922')}</span><span class="didascalia chiudi">${ico('\uE8BB')}</span></div>
  <div class="colonna sx" style="left:0;top:36px;width:230px;bottom:24px"><div class="sezione"><span class="etichetta">Workspace</span><span class="btn-ico">${ico('\uE710', 'm')}</span></div>
  <div class="ws">${ico('\uE70D', 's muted')}<span class="nome">acme-shop</span><span class="path">W:\\acme-shop</span><span class="btn-ico">${ico('\uE713', 'm')}</span></div>
  <div class="sezione" style="margin-top:6px"><span class="etichetta">File · acme-shop</span><span class="btn-ico">${ico('\uE895', 'm')}</span></div>
  ${cart('api')}${cart('db')}${cart('public')}${cart('src', 1)}${riga('cart.ts', 'sel', 26)}${riga('discounts.ts', '', 26)}${riga('orders.ts', '', 26)}${cart('tests')}${riga('package.json')}${riga('README.md')}</div>
  <div class="colonna dx" style="right:0;top:36px;width:230px;bottom:24px"><div class="sezione"><span class="freccia">\uE96E</span><span class="etichetta">Agenti</span></div><div id="agenti"></div>
  <div style="position:absolute;left:0;right:0;bottom:0;border-top:1px solid var(--border);padding-bottom:4px"><div class="sezione"><span class="freccia">\uE96E</span><span class="etichetta">Modifiche · feature/discount</span></div>
  <div id="modifiche"></div></div></div>
  <div class="area"><section class="pane attivo grande" id="p1" aria-label="Conversazione con l'agente"><div class="intest"></div><div class="conv"><div class="log" role="log"></div><div class="piede"><div class="col"><div id="dock"></div>${campo('c1', '', 'Accetta le modifiche', 'Opus 5.6')}</div></div></div></section>
  <section class="pane" id="p2" data-stato="done" aria-label="Conversazione con GitHub Copilot"><div class="intest"><span class="dot done"></span><span class="nome">GitHub Copilot <span class="titolo-conv">· Test degli ordini</span></span><span class="stato">finito</span><span class="b" title="Apri nel terminale">\uE756</span><span class="b">\uE738</span><span class="b">\uE711</span></div>
  <div class="conv"><div class="log" role="log"></div><div class="piede"><div class="col">${campo('c2', 'Scrivi a GitHub Copilot', 'Chiede sempre', 'automatico')}</div></div></div></section>
  <section class="pane" aria-label="Terminale"><div class="intest"><span class="nome">PowerShell</span><span class="b">\uE738</span><span class="b">\uE711</span></div><div class="term">PS W:\\acme-shop&gt; <span class="y">git</span> status -s
<span id="gs"></span>
PS W:\\acme-shop&gt; <span class="cur"> </span></div></section></div>
  <div class="consumo"><span id="cons"></span><span style="margin-left:auto">contesto</span><span class="bar"><i style="width:7%"></i></span><span>67k/1,00M</span><span>5h</span><span class="bar"><i style="width:42%;background:var(--warn)"></i></span><span>42%</span><span>sett.</span><span class="bar"><i style="width:63%;background:var(--warn)"></i></span><span>63%</span></div>
  <div class="stato-barra"><span class="fg" id="sb"></span><span>W:\\acme-shop</span><span style="margin-left:auto">Ctrl+B per i comandi</span></div>`;
}

function disegna(giu = true) {
  const [dot, testo] = STATI[S.stato];
  const titolo = S.stato === 'nuova' ? 'Nuova conversazione' : S.solo ? S.extra[0].tu.slice(0, 40) : S.scena ? 'Credito residuo' : 'Codici sconto nel carrello';
  const p = $('#p1');
  if (S.stato === 'nuova') p.removeAttribute('data-stato'); else p.dataset.stato = dot;
  p.querySelector('.intest').innerHTML = `${S.stato === 'nuova' ? '' : `<span class="dot ${dot}"></span>`}<span class="nome">${S.agente} <span class="titolo-conv">· ${E(titolo)}</span></span><span class="stato">${testo}</span><span class="b" title="Apri nel terminale">\uE756</span><span class="b">\uE738</span><span class="b">\uE711</span>`;
  const log = p.querySelector('.log'), y = log.scrollTop;
  log.innerHTML = S.stato === 'nuova' ? nuova() : `<div class="col">${messaggi().map(messaggio).join('')}</div>`;
  const [d2, t2, n2] = !S.scena ? ['done', 'finito', 'Test degli ordini'] : S.del === 'lavoro' ? ['working', 'al lavoro', 'Commenti JSDoc, per Claude'] : [S.del === 'finito' ? 'done' : 'idle', S.del === 'finito' ? 'finito' : 'interrotto', 'Commenti JSDoc, per Claude'];
  const lista = S.scena ? [{ da: COMPITO }, { passi: passiCopilot().map((x) => ({ ...x, id: 'p' + x.id })) }, ...(S.del === 'finito' ? [{ lui: ESITO }] : [])] : COPILOT;
  $('#p2').dataset.stato = d2;
  $('#p2 .intest .dot').className = `dot ${d2}`;
  $('#p2 .titolo-conv').textContent = `· ${n2}`;
  $('#p2 .stato').textContent = t2;
  $('#p2 .log').innerHTML = `<div class="col">${lista.map(messaggio).join('')}</div>`;
  const toccati = S.scena ? [['discounts.ts', 'src'], ['orders.ts', 'src']] : [['cart.ts', 'src'], ['cart.test.ts', 'tests']];
  $('#modifiche').innerHTML = toccati.map(([n, c]) => `<div class="riga"><span style="color:var(--warn);width:10px">M</span>${n}<span class="muted">${c}</span></div>`).join('');
  $('#gs').innerHTML = toccati.map(([n, c]) => ` <span class="r">M</span> ${c}/${n}`).join('\n');
  $('#dock').innerHTML = dock();
  $('#c1 textarea').placeholder = segna();
  bottone();
  $('#tab').innerHTML = `<div class="tab attiva"><span class="dot ${dot}"></span><span class="term">\uE8BD</span><span class="lbl">${E(titolo)}</span><span class="x">${ico('\uE711', 's')}</span></div>`;
  $('#agenti').innerHTML = `<div class="agente sel"><span class="dot ${dot}"></span><span class="t">${S.agente}${testo ? ' · ' + testo : ''}</span><span class="s">conversazione · acme-shop</span></div>${S.scena ? `<div class="sub">${S.del === 'finito' ? '<span class="ok">\uE73E</span>' : `<span class="dot ${d2}"></span>`}<span>documentatore</span><span class="s">GitHub Copilot</span></div>` : '<div class="agente"><span class="dot done"></span><span class="t">GitHub Copilot · finito</span><span class="s">conversazione · acme-shop</span></div>'}<div class="agente"><span class="dot done"></span><span class="t">codex · finito</span><span class="s">terminale · acme-shop</span></div>`;
  $('#cons').textContent = S.agente;
  $('#c1 [title=Modello]').firstChild.data = corto(modello());
  $('#sb').textContent = `${S.agente}${testo ? ' [' + testo + ']' : ''}`;
  log.scrollTop = S.stato === 'nuova' ? 0 : giu ? log.scrollHeight : y;
  nav();
}
function bottone() {
  for (const id of ['c1', 'c2']) {
    const f = document.getElementById(id), t = f.querySelector('textarea'), b = f.querySelector('.manda');
    const ferma = id === 'c1' && S.stato === 'lavoro' && !t.value.trim();
    b.classList.toggle('ferma', ferma);
    b.disabled = !ferma && !t.value.trim();
    b.innerHTML = ico(ferma ? '\uE71A' : '\uE74A');
    b.setAttribute('aria-label', ferma ? 'Interrompi' : 'Invia');
  }
}
function nav() {
  const g = (nome, k, voci) => `<div class="g"><span>${nome}</span>${voci.map(([v, t]) => `<button class="${(k === 'stato' && (S.scena || (S.ragiona && 'ragiona')) || S[k]) === v ? 'on' : ''}" data-k="${k}" data-v="${v}">${t}</button>`).join('')}</div>`;
  $('#scelta').hidden = q.get('foto') === '1';
  $('#scelta').innerHTML = g('Stato', 'stato', [['nuova', 'Nuova'], ['ragiona', 'Ragiona'], ['lavoro', 'Risponde'], ['permesso', 'Chiede il permesso'], ['finito', 'Finito'], ['delega', 'Delega']]) + g('Tema', 'tema', [['mocha', 'Mocha'], ['latte', 'Latte'], ['darcula', 'Darcula']]);
}

// ---------- risposta finta, un pezzo alla volta ----------
function rispondi(html) {
  const giro = ++S.giro, m = { lui: '', vivo: true, pensa: Spritz.verbo(), s: 0, rid: 'r' + S.giro };
  S.extra.push(m);
  S.stato = 'lavoro';
  disegna();
  const pezzi = html.match(/<table>.*?<\/table>|<[^>]+>|[^<\s]+\s*|\s+/g);
  let i = 0;
  const secondi = setInterval(() => {
    if (giro !== S.giro || !m.pensa) return clearInterval(secondi);
    m.s++;
    const e = $('#p1 .ragiona .muted');
    if (e) e.textContent = `${m.s} s`;
  }, 1000);
  setTimeout(function avanti() {
    if (giro !== S.giro) return;
    if (m.pensa) { m.pensa = ''; m.s = Math.round(Spritz.GIRO / 1000); disegna(); }
    m.lui = pezzi.slice(0, (i += 2)).join('');
    if (i >= pezzi.length) { m.vivo = false; S.stato = 'finito'; disegna(); return; }
    const log = $('#p1 .log'), ultimo = log.querySelector('.col').lastElementChild, giu = log.scrollHeight - log.scrollTop - log.clientHeight < 40;
    ultimo.innerHTML = m.lui + '<span class="cursore"></span>';
    if (giu) log.scrollTop = log.scrollHeight;
    setTimeout(avanti, 45);
  }, Spritz.GIRO);
}
function permesso(ok) {
  S.dopo = ok ? 'si' : 'no'; S.extra = [];
  if (ok) S.aperti.npm = true;
  rispondi(ok ? FINE : '<p>Va bene, non lancio i test. Le modifiche a <code>cart.ts</code> e <code>cart.test.ts</code> restano: quando vuoi provarle, il comando è <code>npm test</code>.</p>');
}
// Dopo qualche secondo Copilot riferisce a Claude, che controlla e risponde.
function conclude() {
  const giro = S.giro;
  S.del = 'lavoro';
  setTimeout(() => { if (giro === S.giro) { S.del = 'finito'; rispondi(FINE_DELEGA); } }, 6000);
}
function ferma() { S.giro++; S.extra = S.extra.filter((m) => !m.pensa); if (S.ragiona) { S.ragiona = undefined; S.dopo = 'stop'; } if (S.del === 'lavoro') S.del = 'fermo'; S.extra.forEach((m) => { m.vivo = false; }); S.extra.push({ lui: '<p class="muted">Interrotto.</p>' }); S.dopo ??= 'stop'; S.stato = 'finito'; disegna(); }
function invia(testo) {
  if (S.stato === 'nuova') S.solo = true;
  S.ragiona = undefined;
  S.extra = S.extra.filter((m) => !m.pensa);
  if (S.scena) S.del = 'finito';
  if (!S.solo && !S.scena && !S.dopo) { S.dopo = S.stato === 'permesso' ? 'no' : 'si'; S.extra = S.stato === 'permesso' ? [] : [{ lui: FINE }]; }
  S.extra.forEach((m) => { m.vivo = false; });
  S.extra.push({ tu: testo });
  rispondi(FINTA);
}

// Elenco dei modelli: un solo popup per i tre punti; la ricerca c'è se le voci sono più di 10.
let lista;
function chiudiLista() { if (!lista) return; const b = lista.b; lista.el.remove(); lista = undefined; if (b.isConnected) b.focus(); }
function apriLista(b) {
  const era = lista && lista.b === b;
  chiudiLista();
  if (era) return;
  const modulo = b.dataset.lista === 'modulo', voci = MODELLI[modulo ? $('#modulo [name=motore]').value : S.agente], ora = modulo ? $('#modulo [name=modello]').value : modello();
  const el = document.createElement('div');
  el.className = 'lista-m';
  el.innerHTML = `${voci.length > 10 ? '<input type="text" placeholder="Cerca un modello" aria-label="Cerca un modello">' : ''}<div role="listbox" aria-label="Modelli">${voci.map((v) => `<button role="option" tabindex="-1" aria-selected="${v === ora}" data-voce="${E(v)}"><span class="ck">${v === ora ? '\uE73E' : ''}</span>${v.includes(' / ') ? `<span>${E(corto(v))}</span><small>${E(v.split(' / ')[0])}</small>` : `<span>${E(v)}</span>`}</button>`).join('')}</div>`;
  $('#app').append(el);
  const r = b.getBoundingClientRect(), su = r.bottom + el.offsetHeight + 8 > innerHeight;
  el.style.left = `${Math.min(r.left, innerWidth - el.offsetWidth - 8)}px`;
  el.style.top = `${su ? r.top - el.offsetHeight - 4 : r.bottom + 4}px`;
  lista = { el, b };
  (el.querySelector('input') || el.querySelector('[aria-selected=true]') || el.querySelector('[role=option]')).focus();
}
function scegli(v) {
  if (lista.b.dataset.lista === 'modulo') { $('#modulo [name=modello]').value = v; lista.b.firstElementChild.textContent = v; chiudiLista(); return; }
  const k = lista.b.dataset.lista;
  S.modello = v; chiudiLista(); disegna(false); $(`[data-lista=${k}]`)?.focus();
}
function tastoLista(e) {
  const voci = [...lista.el.querySelectorAll('[role=option]:not([hidden])')], i = voci.indexOf(document.activeElement);
  if (e.key === 'Escape') chiudiLista();
  else if (e.key === 'ArrowDown') voci[Math.min(voci.length - 1, i + 1)]?.focus();
  else if (e.key === 'ArrowUp') (i > 0 ? voci[i - 1] : lista.el.querySelector('input') || voci[0])?.focus();
  else if (e.key === 'Enter') { const v = voci[Math.max(0, i)]; if (v) scegli(v.dataset.voce); }
  else return;
  e.preventDefault();
}

document.addEventListener('change', (e) => {
  if (e.target.name !== 'motore') return;
  const m = MODELLI[e.target.value][0];
  $('#modulo [name=modello]').value = m; $('#modulo [data-lista] span').textContent = m;
});
document.addEventListener('click', (e) => {
  if (lista && !e.target.closest('.lista-m, [data-lista]')) chiudiLista();
  const b = e.target.closest('button');
  if (!b) return;
  const d = b.dataset;
  if (d.k === 'tema') { S.tema = d.v; Stile.applica(Stile.tema(d.v)); nav(); }
  else if (d.k) {
    S.giro++;
    Object.assign(S, { stato: d.v, scena: undefined, ragiona: undefined, dopo: undefined, solo: false, extra: [], agente: 'Claude Code' });
    if (d.v === 'ragiona') Object.assign(S, { stato: 'lavoro', ragiona: Spritz.verbo() });
    if (d.v === 'delega') { Object.assign(S, { stato: 'lavoro', scena: 'delega' }); conclude(); }
    disegna();
  }
  else if (d.lista) apriLista(b);
  else if (d.voce) scegli(d.voce);
  else if (d.delega) { const a = S.progetto[d.delega]; a.on = !a.on; disegna(); }
  else if (d.modulo) { S.modulo = d.modulo === 'si'; disegna(); $('#modulo input')?.focus(); }
  else if (d.apri) { S.aperti[d.apri] = !S.aperti[d.apri]; disegna(false); }
  else if (d.agente) { S.agente = d.agente; disegna(); $('#c1 textarea').focus(); }
  else if ('riprendi' in d) { S.stato = 'finito'; S.agente = 'Claude Code'; disegna(); }
  else if (d.permesso) permesso(d.permesso === 'si');
});
document.addEventListener('submit', (e) => {
  e.preventDefault();
  if (e.target.id === 'modulo') { S.progetto.push({ ...Object.fromEntries(new FormData(e.target)), on: true }); S.modulo = false; disegna(); return; }
  const t = e.target.querySelector('textarea'), v = t.value.trim();
  if (e.target.id === 'c2') { if (v) { t.value = ''; COPILOT.push({ tu: v }, { lui: FINTA }); disegna(false); $('#p2 .log').scrollTop = 1e6; } return; }
  if (!v) { if (S.stato === 'lavoro') ferma(); return; }
  t.value = ''; invia(v);
});
document.addEventListener('input', (e) => {
  if (e.target.closest('.lista-m')) { const q = e.target.value.toLowerCase(); lista.el.querySelectorAll('[role=option]').forEach((o) => { o.hidden = !o.dataset.voce.toLowerCase().includes(q); }); return; }
  bottone();
});
document.addEventListener('keydown', (e) => {
  if (lista) { tastoLista(e); return; }
  if (e.target.closest?.('#modulo')) { if (e.key === 'Escape') { S.modulo = false; disegna(); } return; }
  const campo = e.target.closest?.('textarea');
  if (campo && e.key === 'Enter' && !e.shiftKey) {
    if (e.isComposing || e.keyCode === 229) return;
    e.preventDefault();
    if (campo.value.trim()) campo.form.requestSubmit();
  } else if (e.key === 'Escape') { if (S.stato === 'permesso') permesso(false); else if (S.stato === 'lavoro') ferma(); }
  else if (S.stato === 'permesso' && !(campo && campo.value) && (e.key === '1' || e.key === '2')) { e.preventDefault(); permesso(true); }
});

$('#app').innerHTML = finestra();
disegna();
if (q.get('foto') !== '1') { if (S.scena) conclude(); $('#c1 textarea').focus(); }
