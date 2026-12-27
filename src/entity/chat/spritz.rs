//! «Il logo diventa spritz»: l'animazione e i verbi napoletani di quando l'agente ragiona (#245).
//!
//! È la traduzione di `docs/studi/estetica/spritz.js`, il disegno approvato: pixel art su una
//! griglia 24x24, dove il primo fotogramma è la fetta del logo (stessa griglia 16x16 e stessi
//! colori di `tools/make-icon.ps1`) con il «_» che lampeggia; la fetta sale, si spreme nel calice,
//! diventa spritz e torna logo. Ogni fotogramma è una funzione pura del suo numero ([`frame`]).

/// Lato della griglia, in celle.
pub const SIZE: usize = 24;
/// Fotogrammi di un giro.
pub const FRAMES: u32 = 52;
/// Durata di un fotogramma in millisecondi.
pub const FRAME_MS: u32 = 80;
/// Fotogramma fermo con le animazioni spente: lo spritz pronto.
pub const STILL: u32 = 39;

/// Contenuto di una cella.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Cell {
    #[default]
    Empty,
    /// Buccia.
    Rind,
    /// Anello chiaro (e bolle).
    Ring,
    /// Polpa (e spritz).
    Pulp,
    /// Vetro del calice: colore del testo.
    Glass,
    /// Riflesso sul vetro: colore del testo, tenue.
    Shine,
    Ice,
    /// Spigolo del ghiaccio in luce.
    IceLight,
}

impl Cell {
    /// Colore `0xRRGGBB` (`None` = colore del testo del tema) e opacità; `None` per la cella vuota.
    pub fn paint(self) -> Option<(Option<u32>, f32)> {
        Some(match self {
            Cell::Empty => return None,
            Cell::Rind => (Some(0xF0560F), 1.0),
            Cell::Ring => (Some(0xFFC247), 1.0),
            Cell::Pulp => (Some(0xFF8A1F), 1.0),
            Cell::Glass => (None, 0.75),
            Cell::Shine => (None, 0.35),
            Cell::Ice => (Some(0xFFD9A0), 1.0),
            Cell::IceLight => (Some(0xFFF3DF), 1.0),
        })
    }
}

/// Un fotogramma: righe dall'alto, celle da sinistra.
pub type Grid = [[Cell; SIZE]; SIZE];

/// Fotogramma da mostrare `ms` millisecondi dopo l'inizio del ragionamento.
pub fn frame_at(ms: u64) -> u32 {
    (ms / u64::from(FRAME_MS) % u64::from(FRAMES)) as u32
}

/// d buccia, y anello, o polpa; `>` e `_` sono il prompt ritagliato.
const LOGO: [&str; 16] = [
    ".....dddddd.....",
    "...ddyyyyyydd...",
    "..dyyooooooyyd..",
    ".dyooooooooooyd.",
    ".dyooooooooooyd.",
    "dyoo>>ooooooooyd",
    "dyooo>>oooooooyd",
    "dyoooo>>ooooooyd",
    "dyoooo>>ooooooyd",
    "dyooo>>oooooooyd",
    "dyoo>>ooo___ooyd",
    ".dyooooooooooyd.",
    ".dyooooooooooyd.",
    "..dyyooooooyyd..",
    "...ddyyyyyydd...",
    ".....dddddd.....",
];

// Interno del calice, riga per riga: (prima, ultima) cella; il vetro è la cella accanto.
const BOWL: [(i32, i32); 10] = [(8, 15), (7, 16), (7, 16), (6, 17), (6, 17), (6, 17), (6, 17), (7, 16), (8, 15), (9, 14)];
const RIM: i32 = 7;
const BOTTOM: i32 = RIM + BOWL.len() as i32 - 1;
/// Righe di spritz a calice pieno.
const FULL: i32 = 8;
const FOOT: i32 = BOTTOM + 5;

/// `Math.round` di JavaScript (le metà salgono).
fn round(x: f64) -> i32 {
    (x + 0.5).floor() as i32
}

fn bowl(y: i32) -> (i32, i32) {
    BOWL[(y - RIM) as usize]
}

struct Canvas {
    cells: Grid,
    f: i32,
}

impl Canvas {
    fn put(&mut self, x: i32, y: i32, c: Cell) {
        if (0..SIZE as i32).contains(&x) && (0..SIZE as i32).contains(&y) {
            self.cells[y as usize][x as usize] = c;
        }
    }

    /// Fetta tonda di raggio `r`, centro fra due celle; a raggio 8 è il logo, con `prompt` 1 il
    /// «>» ritagliato e con 2 anche il «_».
    fn slice(&mut self, cx: i32, cy: i32, r: i32, prompt: u8) {
        if r == 8 {
            for (j, row) in LOGO.iter().enumerate() {
                for (i, c) in row.bytes().enumerate() {
                    let cell = match c {
                        b'.' => continue,
                        b'>' if prompt > 0 => Cell::Empty,
                        b'_' if prompt > 1 => Cell::Empty,
                        b'd' => Cell::Rind,
                        b'y' => Cell::Ring,
                        _ => Cell::Pulp,
                    };
                    self.put(cx - 8 + i as i32, cy - 8 + j as i32, cell);
                }
            }
            return;
        }
        for j in -r..r {
            for i in -r..r {
                let d = f64::hypot(f64::from(i) + 0.5, f64::from(j) + 0.5);
                let r = f64::from(r);
                if d <= r {
                    let c = if d > r - 1.0 {
                        Cell::Rind
                    } else if r > 2.0 && d > r - 2.0 {
                        Cell::Ring
                    } else {
                        Cell::Pulp
                    };
                    self.put(cx + i, cy + j, c);
                }
            }
        }
    }

    /// Il calice cresce dal piede in su e si ritira allo stesso modo: si disegnano solo le righe
    /// da `from` in giù.
    fn glass(&mut self, from: i32) {
        let mut v = |x, y| {
            if y >= from {
                self.put(x, y, Cell::Glass);
            }
        };
        for (i, (a, b)) in BOWL.into_iter().enumerate() {
            v(a - 1, RIM + i as i32);
            v(b + 1, RIM + i as i32);
        }
        for x in 10..14 {
            v(x, BOTTOM + 1);
        }
        for y in BOTTOM + 2..FOOT {
            v(11, y);
            v(12, y);
        }
        for x in 8..16 {
            v(x, FOOT);
        }
    }

    fn drink(&mut self, rows: i32) {
        for n in 0..rows {
            let y = BOTTOM - n;
            let (a, b) = bowl(y);
            for x in a..=b {
                self.put(x, y, if n < 2 { Cell::Rind } else { Cell::Pulp });
            }
        }
    }

    fn bubbles(&mut self, rows: i32) {
        for (x, q) in [(9, 0), (14, 4), (12, 7), (16, 2)] {
            let n = (self.f / 2 + q) % 9;
            let y = BOTTOM - n;
            if n < rows && x >= bowl(y).0 && x <= bowl(y).1 {
                self.put(x, y, Cell::Ring);
            }
        }
    }

    fn ice(&mut self, x: i32, y: i32) {
        use Cell::{Ice, IceLight};
        for (dx, dy, c) in [(0, 0, IceLight), (1, 0, IceLight), (2, 0, Ice), (0, 1, IceLight), (1, 1, Ice), (2, 1, Ice)] {
            self.put(x + dx, y + dy, c);
        }
    }
}

/// Celle del fotogramma `n` (oltre [`FRAMES`] si ricomincia).
pub fn frame(n: u32) -> Grid {
    let f = (n % FRAMES) as i32;
    let mut g = Canvas { cells: Grid::default(), f };
    if f < 10 {
        // Logo, «_» che lampeggia.
        g.slice(12, 12, 8, if f < 2 || f == 6 || f == 7 { 1 } else { 2 });
    } else if f < 16 {
        // Sale e si stringe, il calice cresce sotto.
        let k = f64::from(f - 9) / 6.0;
        g.glass(round(f64::from(FOOT + 1) - f64::from(FOOT + 1 - RIM) * k));
        g.slice(12, round(12.0 - 8.0 * k), round(8.0 - 4.0 * k), 0);
    } else if f < 32 {
        // Si spreme nel calice.
        let k = f64::from(f - 16) / 16.0;
        let rows = FULL.min((k * 10.0).floor() as i32);
        let r = 1.max((4.0 * (1.0 - k)).ceil() as i32);
        let top = BOTTOM - rows;
        g.glass(0);
        g.drink(rows);
        if rows > 0 && rows < FULL {
            let (a, b) = bowl(top);
            for x in a..=b {
                if (x + f) % 5 < 2 {
                    g.put(x, top, Cell::Pulp);
                }
            }
        }
        g.bubbles(rows);
        let down = top.min(4 + r + (f - 16) * 4);
        if f < 31 {
            for y in 4 + r..=down {
                for x in [11, 12] {
                    g.put(x, y, if (y - f * 2 + x + 96) % 6 == 0 { Cell::Ring } else { Cell::Pulp });
                }
            }
            if down == top {
                g.put(if f % 2 == 1 { 9 } else { 10 }, top - 1, Cell::Ring);
                g.put(if f % 2 == 1 { 14 } else { 13 }, top - 1, Cell::Pulp);
            }
            g.slice(12, 4, r, 0);
        }
    } else if f < 43 {
        // Spritz pronto: ghiaccio che galleggia, fettina che cade sul bordo.
        g.glass(0);
        g.drink(FULL);
        g.bubbles(FULL);
        let up = i32::from(f % 8 < 4);
        let top = BOTTOM - FULL + 1;
        g.ice(8, top + up);
        g.ice(12, top + 2 - up);
        for y in RIM + 4..RIM + 7 {
            g.put(17, y, Cell::Shine);
        }
        g.slice(17, 7.min(1 + (f - 32) * 3), 3, 0);
    } else {
        // La fettina torna al centro e cresce fino al logo, il calice si svuota e si ritira.
        let k = (f64::from(f - 42) / 6.0).clamp(0.0, 1.0);
        let from = round(f64::from(RIM) + f64::from(FOOT + 1 - RIM) * k);
        g.drink((BOTTOM - from).clamp(0, FULL));
        g.glass(from);
        g.slice(round(17.0 - 5.0 * k), round(7.0 + 5.0 * k), round(3.0 + 5.0 * k), u8::from(f > 49));
    }
    g.cells
}

/// Tratti orizzontali di celle uguali e non vuote: (colonna, riga, lunghezza, cella).
pub fn runs(g: &Grid) -> impl Iterator<Item = (usize, usize, usize, Cell)> + '_ {
    g.iter().enumerate().flat_map(|(y, row)| {
        row.chunk_by(|a, b| a == b)
            .scan(0, |x, run| {
                let at = *x;
                *x += run.len();
                Some((at, run.len(), run[0]))
            })
            .filter(|(_, _, c)| *c != Cell::Empty)
            .map(move |(x, n, c)| (x, y, n, c))
    })
}

/// I verbi dell'attesa, uguali in ogni lingua.
pub const VERBS: [&str; 35] = [
    "Gigid'alessing",
    "Ninod'angeling",
    "Geoliering",
    "Tozzabanconing",
    "Sparatrapping",
    "Forzanapoling",
    "Pinodanieling",
    "Mariomeroling",
    "Liberating",
    "Massimoranieling",
    "Saldavincing",
    "Renatocarosoning",
    "Tarantelling",
    "Osolemioing",
    "Sfogliatelling",
    "Babàing",
    "Cuoppoing",
    "Friarielling",
    "Pizzafritting",
    "Ragùpippianding",
    "Caffèsospending",
    "Vesuviating",
    "Spaccanapoling",
    "Posilliping",
    "Mergellining",
    "Maradoning",
    "Sangennaring",
    "Quartierispagnoling",
    "Cazzimming",
    "Scugnizzing",
    "Pulcinelling",
    "Totòing",
    "Jammejaing",
    "Cornicielling",
    "Uagliuning",
];

/// Quanti degli ultimi verbi non si ripetono.
const RECENT: usize = 8;

/// Scelta dei verbi: ricorda gli ultimi usciti.
#[derive(Debug, Default)]
pub struct Verbs {
    recent: Vec<&'static str>,
}

impl Verbs {
    /// Un verbo fra quelli non usciti di recente; `random` è un numero a caso.
    pub fn pick(&mut self, random: u64) -> &'static str {
        let free = || VERBS.iter().copied().filter(|v| !self.recent.contains(v));
        let at = (random % free().count() as u64) as usize;
        let verb = free().nth(at).unwrap_or(VERBS[0]);
        self.recent.push(verb);
        if self.recent.len() > RECENT {
            self.recent.remove(0);
        }
        verb
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lettera della cella, come nella griglia di spritz.js.
    fn letter(c: Cell) -> char {
        match c {
            Cell::Empty => '.',
            Cell::Rind => 'd',
            Cell::Ring => 'y',
            Cell::Pulp => 'o',
            Cell::Glass => 'v',
            Cell::Shine => 'r',
            Cell::Ice => 'g',
            Cell::IceLight => 'G',
        }
    }

    /// I 52 fotogrammi prodotti da `docs/studi/estetica/spritz.js`: `#n` e poi le 24 righe.
    #[test]
    fn frames_match_the_approved_drawing() {
        let expected: Vec<&str> = include_str!("../../../tests/fixtures/spritz-frames.txt").lines().collect();
        assert_eq!(expected.len(), FRAMES as usize * (SIZE + 1));
        for (n, block) in expected.chunks(SIZE + 1).enumerate() {
            assert_eq!(block[0], format!("#{n}"));
            let got: Vec<String> = frame(n as u32).iter().map(|r| r.iter().map(|c| letter(*c)).collect()).collect();
            assert_eq!(got, block[1..], "fotogramma {n}");
        }
    }

    #[test]
    fn the_loop_goes_back_to_the_logo() {
        assert_eq!(frame(FRAMES), frame(0));
        assert_eq!(frame_at(0), 0);
        assert_eq!(frame_at(79), 0);
        assert_eq!(frame_at(80), 1);
        assert_eq!(frame_at(u64::from(FRAMES * FRAME_MS) + 160), 2);
        assert!(frame(STILL).iter().flatten().any(|c| *c == Cell::Glass));
    }

    #[test]
    fn runs_cover_exactly_the_filled_cells() {
        for n in 0..FRAMES {
            let g = frame(n);
            let mut again = Grid::default();
            for (x, y, len, c) in runs(&g) {
                assert!(c != Cell::Empty && c.paint().is_some());
                again[y][x..x + len].fill(c);
            }
            assert_eq!(again, g, "fotogramma {n}");
        }
        assert!(Cell::Empty.paint().is_none());
    }

    /// SplitMix64: numeri sparsi come quelli del sistema, ma sempre gli stessi. Una successione
    /// regolare (i multipli di una costante) va a tempo con gli ultimi usciti e salta dei verbi.
    fn scattered(seed: u64) -> u64 {
        let mut z = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    #[test]
    fn a_verb_does_not_come_back_among_the_next_eight() {
        let mut verbs = Verbs::default();
        let out: Vec<_> = (1..=500).map(|i| verbs.pick(scattered(i))).collect();
        for w in out.windows(RECENT + 1) {
            assert!(!w[..RECENT].contains(&w[RECENT]), "{w:?}");
        }
        assert!(VERBS.iter().all(|v| out.contains(v)), "prima o poi escono tutti");
        // Dopo otto uscite ognuno degli altri 27 ha il suo numero, nessuno escluso.
        let free: std::collections::HashSet<_> = (0..(VERBS.len() - RECENT) as u64)
            .map(|n| Verbs { recent: out[..RECENT].to_vec() }.pick(n))
            .collect();
        assert_eq!(free.len(), VERBS.len() - RECENT);
        assert!(out[..RECENT].iter().all(|v| !free.contains(v)));
        assert_eq!(Verbs::default().pick(0), VERBS[0]);
        assert_eq!(Verbs::default().pick(34), VERBS[34]);
    }
}
