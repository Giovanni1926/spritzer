'use strict';
// Animazione «il logo diventa spritz» e verbi napoletani dell'attesa (chat-agenti.html). Pixel art su una griglia 24x24:
// il primo fotogramma è la fetta del logo (stessa griglia 16x16 e stessi colori di tools/make-icon.ps1) con il «_» che
// lampeggia; la fetta sale, si spreme nel calice, diventa spritz e torna logo. Ogni fotogramma è una funzione pura del suo
// numero: in Rust diventa la stessa funzione, disegnata a rettangoli con celle di pixel interi.
(function (root) {
  const FOTOGRAMMI = 52, PASSO = 80, GIRO = FOTOGRAMMI * PASSO; // ms: 12,5 fotogrammi al secondo
  const VERBI = [
    "Gigid'alessing", "Ninod'angeling", 'Geoliering', 'Tozzabanconing', 'Sparatrapping', 'Forzanapoling',
    'Pinodanieling', 'Mariomeroling', 'Liberating', 'Massimoranieling', 'Saldavincing', 'Renatocarosoning', 'Tarantelling', 'Osolemioing',
    'Sfogliatelling', 'Babàing', 'Cuoppoing', 'Friarielling', 'Pizzafritting', 'Ragùpippianding', 'Caffèsospending',
    'Vesuviating', 'Spaccanapoling', 'Posilliping', 'Mergellining', 'Maradoning', 'Sangennaring', 'Quartierispagnoling',
    'Cazzimming', 'Scugnizzing', 'Pulcinelling', 'Totòing', 'Jammejaing', 'Cornicielling', 'Uagliuning',
  ];
  // d buccia, y anello, o polpa (logo); v vetro, r riflesso, g ghiaccio e G il suo spigolo in luce.
  const COLORI = { d: '#F0560F', y: '#FFC247', o: '#FF8A1F', v: 'var(--fg)', r: 'var(--fg)', g: '#FFD9A0', G: '#FFF3DF' };
  const ALFA = { v: 0.75, r: 0.35 };
  const LOGO = [
    '.....dddddd.....', '...ddyyyyyydd...', '..dyyooooooyyd..', '.dyooooooooooyd.', '.dyooooooooooyd.', 'dyoo>>ooooooooyd', 'dyooo>>oooooooyd', 'dyoooo>>ooooooyd',
    'dyoooo>>ooooooyd', 'dyooo>>oooooooyd', 'dyoo>>ooo___ooyd', '.dyooooooooooyd.', '.dyooooooooooyd.', '..dyyooooooyyd..', '...ddyyyyyydd...', '.....dddddd.....',
  ];
  // Interno del calice, riga per riga: [prima, ultima] cella; il vetro è la cella accanto.
  const BORDO = 7, CONCA = [[8, 15], [7, 16], [7, 16], [6, 17], [6, 17], [6, 17], [6, 17], [7, 16], [8, 15], [9, 14]], FONDO = BORDO + CONCA.length - 1, PIENO = 8, PIEDE = FONDO + 5;
  const lim = (x) => Math.min(1, Math.max(0, x));
  const fase = (f, a, b) => lim((f - a) / (b - a));

  function fotogramma(f) {
    const G = Array.from({ length: 24 }, () => Array(24).fill('.'));
    const metti = (x, y, c) => { if (x >= 0 && x < 24 && y >= 0 && y < 24) G[y][x] = c; };
    // Fetta tonda di raggio r (celle), centro fra due celle; a raggio 8 è il logo.
    const fetta = (cx, cy, r, prompt) => {
      if (r === 8) {
        LOGO.forEach((riga, j) => [...riga].forEach((c, i) => {
          if (c === '.') return;
          const taglio = (c === '>' && prompt > 0) || (c === '_' && prompt > 1);
          metti(cx - 8 + i, cy - 8 + j, taglio ? '.' : c === '>' || c === '_' ? 'o' : c);
        }));
        return;
      }
      for (let j = -r; j < r; j++) for (let i = -r; i < r; i++) {
        const d = Math.hypot(i + 0.5, j + 0.5);
        if (d <= r) metti(cx + i, cy + j, d > r - 1 ? 'd' : r > 2 && d > r - 2 ? 'y' : 'o');
      }
    };
    // Il calice cresce dal piede in su e si ritira allo stesso modo: si disegnano solo le righe da `da` in giù.
    const calice = (da) => {
      const v = (x, y) => { if (y >= da) metti(x, y, 'v'); };
      CONCA.forEach(([a, b], i) => { v(a - 1, BORDO + i); v(b + 1, BORDO + i); });
      for (let x = 10; x < 14; x++) v(x, FONDO + 1);
      for (let y = FONDO + 2; y < PIEDE; y++) { v(11, y); v(12, y); }
      for (let x = 8; x < 16; x++) v(x, PIEDE);
    };
    const bevanda = (righe) => {
      for (let n = 0; n < righe; n++) {
        const y = FONDO - n, [a, b] = CONCA[y - BORDO];
        for (let x = a; x <= b; x++) metti(x, y, n < 2 ? 'd' : 'o');
      }
    };
    const bolle = (righe) => [[9, 0], [14, 4], [12, 7], [16, 2]].forEach(([x, q]) => {
      const n = (Math.floor(f / 2) + q) % 9, y = FONDO - n;
      if (n < righe && x >= CONCA[y - BORDO][0] && x <= CONCA[y - BORDO][1]) metti(x, y, 'y');
    });

    if (f < 10) fetta(12, 12, 8, f < 2 || f === 6 || f === 7 ? 1 : 2); // logo, «_» che lampeggia
    else if (f < 16) { // sale e si stringe, il calice cresce sotto
      const k = (f - 9) / 6;
      calice(Math.round(PIEDE + 1 - (PIEDE + 1 - BORDO) * k));
      fetta(12, Math.round(12 - 8 * k), Math.round(8 - 4 * k), 0);
    } else if (f < 32) { // si spreme nel calice
      const k = (f - 16) / 16, righe = Math.min(PIENO, Math.floor(k * 10)), r = Math.max(1, Math.ceil(4 * (1 - k))), cima = FONDO - righe;
      calice(0);
      bevanda(righe);
      if (righe > 0 && righe < PIENO) { const [a, b] = CONCA[cima - BORDO]; for (let x = a; x <= b; x++) if ((x + f) % 5 < 2) metti(x, cima, 'o'); }
      bolle(righe);
      const giu = Math.min(cima, 4 + r + (f - 16) * 4);
      if (f < 31) {
        for (let y = 4 + r; y <= giu; y++) for (const x of [11, 12]) metti(x, y, (y - f * 2 + x + 96) % 6 === 0 ? 'y' : 'o');
        if (giu === cima) { metti(f % 2 ? 9 : 10, cima - 1, 'y'); metti(f % 2 ? 14 : 13, cima - 1, 'o'); }
        fetta(12, 4, r, 0);
      }
    } else if (f < 43) { // spritz pronto: ghiaccio che galleggia, fettina che cade sul bordo
      calice(0);
      bevanda(PIENO);
      bolle(PIENO);
      const cubo = (x, y) => { metti(x, y, 'G'); metti(x + 1, y, 'G'); metti(x + 2, y, 'g'); metti(x, y + 1, 'G'); metti(x + 1, y + 1, 'g'); metti(x + 2, y + 1, 'g'); };
      const su = f % 8 < 4 ? 1 : 0, cima = FONDO - PIENO + 1;
      cubo(8, cima + su);
      cubo(12, cima + 2 - su);
      for (let y = BORDO + 4; y < BORDO + 7; y++) metti(17, y, 'r');
      fetta(17, Math.min(7, 1 + (f - 32) * 3), 3, 0);
    } else { // la fettina torna al centro e cresce fino al logo, il calice si svuota e si ritira
      const k = fase(f, 42, 48), da = Math.round(BORDO + (PIEDE + 1 - BORDO) * k);
      bevanda(Math.max(0, Math.min(PIENO, FONDO - da)));
      calice(da);
      fetta(Math.round(17 - 5 * k), Math.round(7 + 5 * k), Math.round(3 + 5 * k), f > 49 ? 1 : 0);
    }
    return G;
  }

  function disegna(t) {
    const G = fotogramma(Math.min(FOTOGRAMMI - 1, Math.floor(t * FOTOGRAMMI)));
    let h = '';
    G.forEach((riga, y) => {
      for (let x = 0; x < 24;) {
        const c = riga[x];
        let n = 1;
        while (x + n < 24 && riga[x + n] === c) n++;
        if (c !== '.') h += `<rect x="${x}" y="${y}" width="${n}" height="1" fill="${COLORI[c]}"${ALFA[c] ? ` fill-opacity="${ALFA[c]}"` : ''}/>`;
        x += n;
      }
    });
    return h;
  }

  const fermo = root.matchMedia && root.matchMedia('(prefers-reduced-motion: reduce)');
  // <svg class="spritz">; con `fisso` (0-1) resta su quel fotogramma, e con «Mostra animazioni» spento resta lo spritz pronto.
  function elemento(fisso) {
    return `<svg class="spritz" viewBox="0 0 24 24" width="48" height="48" shape-rendering="crispEdges" aria-hidden="true"${fisso == null ? '' : ` data-t="${fisso}"`}></svg>`;
  }
  function giro(ora) {
    for (const s of document.querySelectorAll('.spritz')) {
      s.t0 ??= ora;
      const t = s.dataset.t != null ? +s.dataset.t : fermo && fermo.matches ? 0.75 : Math.floor(((ora - s.t0) % GIRO) / PASSO) / FOTOGRAMMI + 0.001;
      if (s.ultimo !== t) { s.innerHTML = disegna(t); s.ultimo = t; }
    }
    requestAnimationFrame(giro);
  }
  let ultimi = [];
  function verbo() {
    const liberi = VERBI.filter((v) => !ultimi.includes(v)), v = liberi[Math.floor(Math.random() * liberi.length)];
    ultimi = [...ultimi, v].slice(-8);
    return v;
  }
  root.Spritz = { GIRO, FOTOGRAMMI, VERBI, disegna, elemento, verbo };
  requestAnimationFrame(giro);
})(window);
