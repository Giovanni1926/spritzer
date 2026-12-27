//! Icone dei programmi avviabili (menu `+`/`▾`, scelta del programma, launcher) e del pulsante
//! esplora file nella barra delle tab ([`file_explorer`]).
//!
//! Scelta: glifi vettoriali disegnati con Direct2D invece di immagini o icone estratte dagli
//! eseguibili: nitidi a ogni DPI, nessun file da distribuire, disponibili anche per i programmi
//! non installati (voce disattivata) e per le distribuzioni WSL, che non hanno un eseguibile
//! proprio. Gli agenti hanno la forma del loro marchio ([`agent_logos`]); gli altri sono richiami
//! stilizzati, non i loghi ufficiali.

use crate::boundary::platform::gfx::{Draw, hex};
use crate::entity::theme::Theme;
use crate::entity::geom::Color;
use crate::entity::sql::Engine;
use crate::boundary::system::usage::Agent;
use crate::boundary::ui::{agent_logos, es};
use crate::entity::sql_catalog::ObjKind;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Icon {
    /// `>_` bianco su blu.
    PowerShell,
    /// Rombo arancione stile logo Git (rami e nodi bianchi).
    GitBash,
    /// Raggiera di Claude, bianca su terracotta.
    Claude,
    /// Fiore di OpenAI, nero su bianco.
    Codex,
    /// Cornice a pixel di opencode, chiara su nero.
    OpenCode,
    /// Visore di GitHub Copilot, bianco su viola.
    Copilot,
    /// Antigravity: freccia che si stacca da terra con un punto sopra, bianco su blu (disegno
    /// proprio, non il marchio).
    Antigravity,
    /// Distribuzione WSL: cerchio col colore della distribuzione e l'iniziale; nome vuoto =
    /// pinguino stilizzato (voce generica «WSL»).
    Distro(String),
    /// Sandbox Linux (unkernel): cubo bianco su blu Alpine.
    Sandbox,
    /// Template dell'utente: iniziale su colore d'accento del tema.
    Template(String),
    /// Connessione SSH: globo bianco (macchina remota) su ardesia.
    Ssh,
    /// Motore di database (connessioni SQL): forma e colore propri di ogni motore.
    Sql(Engine),
    /// Conversazione con un agente: fumetto bianco su accento.
    Chat,
    /// Munaciello: Prompt Cleaner ([`munaciello`]).
    Munaciello,
}

/// Colore di fondo dell'icona di un motore SQL (richiami ai colori di marca, tutti diversi).
pub fn engine_color(e: Engine) -> u32 {
    match e {
        Engine::SqlServer => 0x6D1F3A,
        Engine::Postgres => 0x336791,
        Engine::MySql => 0x00758F,
        Engine::Oracle => 0xC74634,
        Engine::Snowflake => 0x1FC0D8,
        Engine::Databricks => 0xF2711C,
        Engine::Sqlite => 0x5B9BE0,
        Engine::Generic => 0x4A5568,
    }
}

/// Punti di un arco di ellisse (centro e raggi in frazioni di `s`, angoli in gradi).
fn arc(cx: f32, cy: f32, rx: f32, ry: f32, a0: f32, a1: f32) -> Vec<(f32, f32)> {
    (0..=12)
        .map(|k| {
            let a = (a0 + (a1 - a0) * k as f32 / 12.0).to_radians();
            (cx + rx * a.cos(), cy + ry * a.sin())
        })
        .collect()
}

/// Colore di una distribuzione WSL (colori di marca approssimati; le altre da una tavolozza
/// fissa scelta in base al nome, così restano stabili tra un avvio e l'altro).
pub fn distro_color(name: &str) -> u32 {
    let n = name.to_ascii_lowercase();
    const KNOWN: [(&str, u32); 15] = [
        ("ubuntu", 0xE95420),
        ("debian", 0xA81D33),
        ("kali", 0x367BF0),
        ("suse", 0x73BA25),
        ("fedora", 0x51A2DA),
        ("arch", 0x1793D1),
        ("alpine", 0x0D597F),
        ("oracle", 0xC74634),
        ("alma", 0x3B82C4),
        ("rocky", 0x10B981),
        ("centos", 0x932279),
        ("nixos", 0x7EBAE4),
        ("mint", 0x87CF3E),
        ("gentoo", 0x54487A),
        ("void", 0x478061),
    ];
    if let Some((_, c)) = KNOWN.iter().find(|(k, _)| n.contains(k)) {
        return *c;
    }
    const PALETTE: [u32; 6] = [0x6C8EBF, 0xB85450, 0x82B366, 0x9673A6, 0xD79B00, 0x4F9DA6];
    let h = n.bytes().fold(0u32, |h, b| h.wrapping_mul(31).wrapping_add(b as u32));
    PALETTE[h as usize % PALETTE.len()]
}

/// Iniziale maiuscola (prima lettera o cifra) di un nome.
pub fn initial(name: &str) -> String {
    name.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().collect()).unwrap_or_else(|| "?".into())
}

/// Disegna un logo di [`agent_logos`] centrato nel quadrato (x, y, s); `k` è la parte del lato
/// che occupa.
fn logo(d: &mut Draw, shape: agent_logos::Logo, x: f32, y: f32, s: f32, k: f32, c: Color) {
    let (side, pad) = (s * k / 1000.0, s * (1.0 - k) / 2.0);
    let contours: Vec<Vec<(f32, f32)>> = shape
        .iter()
        .map(|pts| pts.iter().map(|&(px, py)| (x + pad + px as f32 * side, y + pad + py as f32 * side)).collect())
        .collect();
    d.fill_contours(&contours, c);
}

impl Icon {
    /// Logo di un agente.
    pub fn agent(a: Agent) -> Self {
        match a {
            Agent::Claude => Icon::Claude,
            Agent::Codex => Icon::Codex,
            Agent::OpenCode => Icon::OpenCode,
            Agent::Copilot => Icon::Copilot,
            Agent::Antigravity => Icon::Antigravity,
        }
    }

    /// Disegna l'icona nel quadrato (x, y, s); `alpha` < 1 per le voci disattivate.
    pub fn draw(&self, d: &mut Draw, t: &Theme, x: f32, y: f32, s: f32, alpha: f32) {
        let c = |v: u32| hex(v).with_alpha(alpha);
        let white = c(0xFFFFFF);
        let (cx, cy) = (x + s / 2.0, y + s / 2.0);
        let r = s * 0.22;
        match self {
            Icon::PowerShell => {
                d.fill_round(x, y, s, s, r, c(0x2C6CB4));
                let p = |fx: f32, fy: f32| (x + fx * s, y + fy * s);
                d.polyline(&[p(0.24, 0.28), p(0.48, 0.5), p(0.24, 0.72)], white, Some(s * 0.1));
                d.polyline(&[p(0.54, 0.72), p(0.78, 0.72)], white, Some(s * 0.1));
            }
            Icon::GitBash => {
                // Rombo arancione (logo Git) con un ramo che si dirama e tre nodi.
                let p = |fx: f32, fy: f32| (x + fx * s, y + fy * s);
                d.polyline(&[p(0.5, 0.04), p(0.96, 0.5), p(0.5, 0.96), p(0.04, 0.5)], c(0xF05033), None);
                let (a, b, e) = (p(0.4, 0.34), p(0.4, 0.7), p(0.64, 0.5));
                d.polyline(&[a, b], white, Some(s * 0.07));
                d.polyline(&[(a.0, a.1 + s * 0.08), e], white, Some(s * 0.07));
                for (px, py) in [a, b, e] {
                    d.ellipse(px, py, s * 0.07, s * 0.07, white, None);
                }
            }
            Icon::Claude => {
                d.fill_round(x, y, s, s, r, c(0xD97757));
                logo(d, agent_logos::CLAUDE, x, y, s, 0.74, white);
            }
            Icon::Codex => {
                // Fondo chiaro con un filo neutro, che lo stacca anche dai temi chiari.
                d.fill_round(x, y, s, s, r, white);
                d.outline_round(x, y, s, s, r, c(0x808080).with_alpha(0.35 * alpha), 1.0);
                logo(d, agent_logos::OPENAI, x, y, s, 0.88, c(0x0D0D0D));
            }
            Icon::OpenCode => {
                // Cornice quadrata a pixel del marchio, con la metà bassa del vuoto in grigio.
                d.fill_round(x, y, s, s, r, c(0x131010));
                d.outline_round(x, y, s, s, r, c(0x808080).with_alpha(0.35 * alpha), 1.0);
                let k = d.r.dpi / 96.0;
                let snap = |v: f32| (v * k).round() / k;
                // Il segno è 4×5 moduli: bordi sui pixel fisici, così resta netto.
                let m = snap((s * 0.14).max(1.0 / k));
                let (ox, oy) = (snap(cx - 2.0 * m), snap(cy - 2.5 * m));
                let light = c(0xF1ECEC);
                d.fill(ox, oy, 4.0 * m, m, light);
                d.fill(ox, oy + 4.0 * m, 4.0 * m, m, light);
                d.fill(ox, oy + m, m, 3.0 * m, light);
                d.fill(ox + 3.0 * m, oy + m, m, 3.0 * m, light);
                d.fill(ox + m, oy + 2.0 * m, 2.0 * m, 2.0 * m, c(0x5A5454));
            }
            Icon::Copilot => {
                d.fill_round(x, y, s, s, r, c(0x8534F3));
                logo(d, agent_logos::COPILOT, x, y, s, 0.8, white);
            }
            Icon::Antigravity => {
                d.fill_round(x, y, s, s, r, c(0x3367D6));
                let p = |fx: f32, fy: f32| (x + fx * s, y + fy * s);
                // Arco a punta sollevato, punto che vi galleggia sopra e linea di terra staccata.
                d.polyline(&[p(0.22, 0.68), p(0.5, 0.38), p(0.78, 0.68)], white, Some(s * 0.11));
                d.ellipse(cx, y + s * 0.2, s * 0.08, s * 0.08, white, None);
                d.polyline(&[p(0.32, 0.83), p(0.68, 0.83)], c(0xA8C4FF), Some(s * 0.07));
            }
            Icon::Distro(name) if name.is_empty() => {
                // Pinguino: corpo scuro, pancia chiara, becco arancione.
                d.ellipse(cx, cy + s * 0.04, s * 0.32, s * 0.44, c(0x2B2B2B), None);
                d.ellipse(cx, cy + s * 0.14, s * 0.21, s * 0.3, c(0xF2F2F2), None);
                d.ellipse(cx - s * 0.1, cy - s * 0.2, s * 0.05, s * 0.05, white, None);
                d.ellipse(cx + s * 0.1, cy - s * 0.2, s * 0.05, s * 0.05, white, None);
                let beak = [(cx - s * 0.09, cy - s * 0.1), (cx + s * 0.09, cy - s * 0.1), (cx, cy + s * 0.01)];
                d.polyline(&beak, c(0xF0A30A), None);
            }
            Icon::Distro(name) => {
                d.ellipse(cx, cy, s / 2.0, s / 2.0, c(distro_color(name)), None);
                letter(d, &initial(name), cx, cy, white);
            }
            Icon::Sandbox => {
                d.fill_round(x, y, s, s, r, c(0x0D597F));
                // Cubo in assonometria: esagono esterno e tre spigoli verso il centro.
                let k = s * 0.3;
                let pt = |a: f32| {
                    let a = a.to_radians();
                    (cx + a.cos() * k, cy + a.sin() * k)
                };
                let hexagon: Vec<(f32, f32)> = (0..=6).map(|i| pt(30.0 + 60.0 * i as f32)).collect();
                d.polyline(&hexagon, white, Some(s * 0.08));
                for a in [90.0, 210.0, 330.0] {
                    d.polyline(&[(cx, cy), pt(a)], white, Some(s * 0.08));
                }
            }
            Icon::Template(name) => {
                d.fill_round(x, y, s, s, r, hex(t.accent).with_alpha(alpha));
                letter(d, &initial(name), cx, cy, hex(t.mantle).with_alpha(alpha));
            }
            Icon::Ssh => {
                d.fill_round(x, y, s, s, r, c(0x3E5C76));
                let w = Some(s * 0.07);
                d.ellipse(cx, cy, s * 0.32, s * 0.32, white, w);
                d.ellipse(cx, cy, s * 0.14, s * 0.32, white, w);
                d.polyline(&[(cx - s * 0.32, cy), (cx + s * 0.32, cy)], white, w);
            }
            Icon::Chat => {
                d.fill_round(x, y, s, s, r, hex(t.accent).with_alpha(alpha));
                let ink = hex(crate::entity::style::tones(t).on_accent).with_alpha(alpha);
                d.fill_round(x + s * 0.2, y + s * 0.24, s * 0.6, s * 0.4, s * 0.1, ink);
                d.polyline(&[(x + s * 0.32, y + s * 0.6), (x + s * 0.32, y + s * 0.8), (x + s * 0.54, y + s * 0.6)], ink, None);
            }
            Icon::Munaciello => munaciello(d, x, y, s, alpha),
            Icon::Sql(e) => {
                let bg = c(engine_color(*e));
                d.fill_round(x, y, s, s, r, bg);
                // Punto in frazioni di `s` e liste di punti già scalate.
                let p = |fx: f32, fy: f32| (x + fx * s, y + fy * s);
                let pts = |v: Vec<(f32, f32)>| -> Vec<(f32, f32)> { v.into_iter().map(|(fx, fy)| p(fx, fy)).collect() };
                match e {
                    Engine::Oracle => {
                        // Anello ovale orizzontale.
                        d.ellipse(cx, cy, s * 0.35, s * 0.2, white, Some(s * 0.12));
                    }
                    Engine::SqlServer => {
                        // Tabella: contorno, riga d'intestazione piena e una croce di divisori.
                        let w = (s * 0.07).max(1.0);
                        d.outline(x + s * 0.2, y + s * 0.22, s * 0.6, s * 0.56, white, w);
                        d.fill(x + s * 0.2, y + s * 0.22, s * 0.6, s * 0.15, white);
                        d.polyline(&[p(0.25, 0.58), p(0.75, 0.58)], white, Some(w));
                        d.polyline(&[p(0.5, 0.37), p(0.5, 0.74)], white, Some(w));
                    }
                    Engine::Postgres => {
                        // Elefante di fronte: due orecchie, testa staccata da un bordo di fondo, occhi e
                        // proboscide con la punta piegata.
                        for side in [-1.0, 1.0] {
                            d.ellipse(cx + side * s * 0.23, cy - s * 0.1, s * 0.17, s * 0.22, white, None);
                        }
                        d.ellipse(cx, cy - s * 0.06, s * 0.22, s * 0.28, bg, None);
                        d.ellipse(cx, cy - s * 0.08, s * 0.16, s * 0.22, white, None);
                        d.polyline(&[p(0.5, 0.55), p(0.5, 0.78), p(0.63, 0.82)], white, Some(s * 0.13));
                        for side in [-1.0, 1.0] {
                            d.ellipse(cx + side * s * 0.075, cy - s * 0.1, s * 0.035, s * 0.035, bg, None);
                        }
                    }
                    Engine::MySql => {
                        // Delfino: dorso arcuato, pinna, coda e un'onda sotto.
                        d.polyline(&[p(0.14, 0.62), p(0.28, 0.4), p(0.5, 0.3), p(0.72, 0.34), p(0.86, 0.46)], white, Some(s * 0.11));
                        d.polyline(&[p(0.4, 0.34), p(0.36, 0.14), p(0.58, 0.31)], white, None);
                        d.polyline(&[p(0.14, 0.62), p(0.1, 0.5)], white, Some(s * 0.08));
                        d.polyline(&[p(0.2, 0.82), p(0.35, 0.72), p(0.5, 0.82), p(0.65, 0.72), p(0.8, 0.82)], white, Some(s * 0.07));
                    }
                    Engine::Snowflake => {
                        // Fiocco a sei raggi, con un punto al centro.
                        for k in 0..3 {
                            let a = (k as f32 * 60.0 + 90.0).to_radians();
                            let (dx, dy) = (a.cos() * s * 0.34, a.sin() * s * 0.34);
                            d.polyline(&[(cx - dx, cy - dy), (cx + dx, cy + dy)], white, Some(s * 0.085));
                        }
                        d.ellipse(cx, cy, s * 0.09, s * 0.09, white, None);
                    }
                    Engine::Databricks => {
                        // Strati sovrapposti: rombo in cima e due chevron sotto.
                        d.polyline(&[p(0.5, 0.16), p(0.82, 0.34), p(0.5, 0.52), p(0.18, 0.34), p(0.5, 0.16)], white, None);
                        d.polyline(&[p(0.18, 0.52), p(0.5, 0.7), p(0.82, 0.52)], white, Some(s * 0.085));
                        d.polyline(&[p(0.18, 0.7), p(0.5, 0.88), p(0.82, 0.7)], white, Some(s * 0.085));
                    }
                    Engine::Sqlite => {
                        // Piuma: foglia diagonale piena con la nervatura in colore di fondo.
                        let n = 16;
                        let (a, b) = ((0.2, 0.8), (0.8, 0.2));
                        let side = |sign: f32| (0..=n).map(move |k| {
                            let t = k as f32 / n as f32;
                            let off = sign * 0.2 * (std::f32::consts::PI * t).sin();
                            (a.0 + (b.0 - a.0) * t + off * 0.707, a.1 + (b.1 - a.1) * t + off * 0.707)
                        });
                        let mut leaf: Vec<(f32, f32)> = side(1.0).collect();
                        leaf.extend(side(-1.0).collect::<Vec<_>>().into_iter().rev());
                        d.polyline(&pts(leaf), white, None);
                        d.polyline(&[p(0.14, 0.86), p(0.62, 0.38)], bg, Some(s * 0.05));
                    }
                    Engine::Generic => {
                        // Cilindro del database: cappello ovale, fianchi e due archi.
                        let w = Some((s * 0.07).max(1.0));
                        d.ellipse(cx, y + s * 0.28, s * 0.27, s * 0.09, white, w);
                        d.polyline(&[p(0.23, 0.28), p(0.23, 0.72)], white, w);
                        d.polyline(&[p(0.77, 0.28), p(0.77, 0.72)], white, w);
                        d.polyline(&pts(arc(0.5, 0.72, 0.27, 0.09, 0.0, 180.0)), white, w);
                        d.polyline(&pts(arc(0.5, 0.5, 0.27, 0.09, 0.0, 180.0)), white, w);
                    }
                }
            }
        }
    }
}

/// Munaciello in pixel art 16×16: cappuccio a punta calato sugli occhi e cornicello rosso.
/// `.` trasparente, `h` orlo, `b` saio, `k` ombra, `s` viso, `a` oro, `r` cornicello.
const MUNACIELLO: [&str; 16] = [
    ".......hh.......",
    "......hbbh......",
    ".....hbbbbh.....",
    "....hbbbbbbh....",
    "...hbbbbbbbbh...",
    "..hbbbbbbbbbbh..",
    "..hbkkkkkkkkbh..",
    "..hkkkkkkkkkkh..",
    "..hbksssssskbh..",
    "...hbksssskbh...",
    "....hbbkkbbh....",
    "..hbbbbaabbbbh..",
    ".hbbbbbrrbbbbbh.",
    ".hbbbbbbrrbbbbh.",
    ".hbbbbbbbrbbbbh.",
    ".hbbbbbbrbbbbbh.",
];

/// Munaciello, il monachello dispettoso delle case di Napoli, segno di Prompt Cleaner
/// ([`MUNACIELLO`]). Colori propri, nel quadrato (x, y, s): i bordi di ogni cella cadono sui
/// pixel fisici, così i pixel restano netti e senza fessure.
pub fn munaciello(d: &mut Draw, x: f32, y: f32, s: f32, alpha: f32) {
    let k = d.r.dpi / 96.0;
    let edge = |o: f32, i: usize| ((o + s * i as f32 / 16.0) * k).round() / k;
    for (row, line) in MUNACIELLO.iter().enumerate() {
        let (y0, y1) = (edge(y, row), edge(y, row + 1));
        for (col, cell) in line.chars().enumerate() {
            let c = match cell {
                'h' => 0x9A765A,
                'b' => 0x56392A,
                'k' => 0x24170F,
                's' => 0xF2C4A0,
                'a' => 0xF0B429,
                'r' => 0xE0261C,
                _ => continue,
            };
            let (x0, x1) = (edge(x, col), edge(x, col + 1));
            if x1 > x0 && y1 > y0 {
                d.fill(x0, y0, x1 - x0, y1 - y0, hex(c).with_alpha(alpha));
            }
        }
    }
}

/// Icona dell'esplora file (pulsante nella barra delle tab): due documenti con l'angolo piegato,
/// uno davanti all'altro, come l'Explorer di VS Code. Disegnata a tratto nel quadrato (x, y, s)
/// con il colore `c`; `bg` è lo sfondo sotto l'icona, che stacca il documento davanti da quello
/// dietro.
pub fn file_explorer(d: &mut Draw, x: f32, y: f32, s: f32, c: Color, bg: Color) {
    let w = (s * 0.1).max(1.2);
    let p = |fx: f32, fy: f32| (x + fx * s, y + fy * s);
    // Contorno di un documento con l'angolo in alto a destra piegato (`f` = lato della piega).
    let page = |x0: f32, y0: f32, x1: f32, y1: f32, f: f32| [p(x0, y0), p(x1 - f, y0), p(x1, y0 + f), p(x1, y1), p(x0, y1), p(x0, y0)];
    let fold = |y0: f32, x1: f32, f: f32| [p(x1 - f, y0), p(x1 - f, y0 + f), p(x1, y0 + f)];
    // Documento dietro, in alto a destra.
    d.polyline(&page(0.36, 0.02, 0.96, 0.7, 0.22), c, Some(w));
    d.polyline(&fold(0.02, 0.96, 0.22), c, Some(w));
    // Documento davanti, in basso a sinistra: un alone nel colore dello sfondo copre il tratto
    // di quello dietro, poi il contorno.
    let front = page(0.04, 0.3, 0.64, 0.98, 0.22);
    d.polyline(&front, bg, Some(w * 3.0));
    d.polyline(&front, bg, None);
    d.polyline(&front, c, Some(w));
    d.polyline(&fold(0.3, 0.64, 0.22), c, Some(w));
}

/// Icona degli strumenti (pulsante nella barra delle tab): una chiave inglese in diagonale, con
/// il manico in basso a sinistra e la bocca aperta in alto a destra. Disegnata a tratto nel
/// quadrato (x, y, s) con il colore `c`.
pub fn wrench(d: &mut Draw, x: f32, y: f32, s: f32, c: Color) {
    let w = (s * 0.12).max(1.3);
    let p = |fx: f32, fy: f32| (x + fx * s, y + fy * s);
    // Manico.
    d.polyline(&[p(0.14, 0.86), p(0.56, 0.44)], c, Some(w * 1.7));
    // Testa: anello aperto verso l'angolo in alto a destra (bocca della chiave).
    let (cx, cy, r) = (0.68, 0.32, 0.26);
    let open = -std::f32::consts::FRAC_PI_4;
    let half = 0.55;
    let arc: Vec<(f32, f32)> = (0..=16)
        .map(|k| {
            let a = open + half + (std::f32::consts::TAU - 2.0 * half) * k as f32 / 16.0;
            p(cx + r * a.cos(), cy + r * a.sin())
        })
        .collect();
    d.polyline(&arc, c, Some(w));
}

/// Tipo di documento di una tab del pannello dell'editor, per il suo segno ([`doc_glyph`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DocGlyph {
    Text,
    Markdown,
    Http,
    Sql,
    Image,
    /// Documento PDF (visualizzatore a pagine).
    Pdf,
    Diff,
    /// Console momentanea (REST, SOAP o SQL): nessun file.
    Console,
    /// Prompt `.prompt.md` del workspace.
    Prompt,
    /// Prompt Cleaner: il munaciello, con i suoi colori.
    Cleaner,
}

/// Colore del segno di un tipo di documento, dal tema.
pub fn doc_glyph_color(g: DocGlyph, t: &Theme) -> u32 {
    match g {
        DocGlyph::Text => t.muted,
        DocGlyph::Markdown | DocGlyph::Http => t.accent,
        DocGlyph::Sql => t.warn,
        DocGlyph::Image => t.ok,
        DocGlyph::Pdf => t.err,
        DocGlyph::Diff => t.err,
        DocGlyph::Console => t.accent,
        DocGlyph::Prompt | DocGlyph::Cleaner => t.accent,
    }
}

/// Segno delle tab dei documenti nel quadrato (x, y, s): un foglio con l'angolo piegato (righe di
/// testo, «#» del Markdown, graffe delle richieste, cilindro dell'SQL, «±» del diff), una cornice
/// con un monte per le immagini, una finestra con la barra piena per le console. Le tab dei
/// terminali hanno invece [`terminal_glyph`].
pub fn doc_glyph(d: &mut Draw, g: DocGlyph, x: f32, y: f32, s: f32, c: Color) {
    let w = (s * 0.09).max(1.1);
    let p = |fx: f32, fy: f32| (x + fx * s, y + fy * s);
    match g {
        DocGlyph::Cleaner => munaciello(d, x, y, s, 1.0),
        DocGlyph::Image => {
            d.outline(x + s * 0.06, y + s * 0.14, s * 0.88, s * 0.72, c, w);
            d.polyline(&[p(0.14, 0.78), p(0.4, 0.46), p(0.58, 0.64), p(0.7, 0.52), p(0.86, 0.78)], c, Some(w));
            d.ellipse(x + s * 0.7, y + s * 0.32, s * 0.07, s * 0.07, c, None);
        }
        DocGlyph::Console => {
            d.outline(x + s * 0.06, y + s * 0.12, s * 0.88, s * 0.76, c, w);
            d.fill(x + s * 0.06, y + s * 0.12, s * 0.88, s * 0.2, c);
            d.polyline(&[p(0.22, 0.5), p(0.36, 0.62), p(0.22, 0.74)], c, Some(w));
        }
        _ => {
            let f = 0.26;
            d.polyline(&[p(0.16, 0.04), p(0.84 - f, 0.04), p(0.84, 0.04 + f), p(0.84, 0.96), p(0.16, 0.96), p(0.16, 0.04)], c, Some(w));
            d.polyline(&[p(0.84 - f, 0.04), p(0.84 - f, 0.04 + f), p(0.84, 0.04 + f)], c, Some(w));
            match g {
                DocGlyph::Markdown => {
                    d.polyline(&[p(0.4, 0.42), p(0.34, 0.84)], c, Some(w));
                    d.polyline(&[p(0.6, 0.42), p(0.54, 0.84)], c, Some(w));
                    d.polyline(&[p(0.28, 0.54), p(0.7, 0.54)], c, Some(w));
                    d.polyline(&[p(0.26, 0.72), p(0.68, 0.72)], c, Some(w));
                }
                DocGlyph::Http => {
                    d.polyline(&[p(0.42, 0.42), p(0.32, 0.46), p(0.34, 0.62), p(0.26, 0.66), p(0.34, 0.7), p(0.32, 0.86), p(0.42, 0.9)], c, Some(w));
                    d.polyline(&[p(0.58, 0.42), p(0.68, 0.46), p(0.66, 0.62), p(0.74, 0.66), p(0.66, 0.7), p(0.68, 0.86), p(0.58, 0.9)], c, Some(w));
                }
                DocGlyph::Sql => {
                    d.ellipse(x + s * 0.5, y + s * 0.5, s * 0.2, s * 0.07, c, Some(w));
                    d.polyline(&[p(0.3, 0.5), p(0.3, 0.8)], c, Some(w));
                    d.polyline(&[p(0.7, 0.5), p(0.7, 0.8)], c, Some(w));
                    d.polyline(&pts_arc(x, y, s, 0.5, 0.8, 0.2, 0.07), c, Some(w));
                }
                DocGlyph::Diff => {
                    d.polyline(&[p(0.3, 0.5), p(0.7, 0.5)], c, Some(w));
                    d.polyline(&[p(0.5, 0.32), p(0.5, 0.68)], c, Some(w));
                    d.polyline(&[p(0.3, 0.82), p(0.7, 0.82)], c, Some(w));
                }
                DocGlyph::Prompt => {
                    // Prompt del terminale: `>_` dentro il foglio.
                    d.polyline(&[p(0.3, 0.46), p(0.44, 0.6), p(0.3, 0.74)], c, Some(w));
                    d.polyline(&[p(0.5, 0.74), p(0.72, 0.74)], c, Some(w));
                }
                DocGlyph::Pdf => {
                    // Foglio PDF: righe di testo più corte e una piega in basso a destra.
                    for fy in [0.42, 0.56, 0.7] {
                        d.polyline(&[p(0.28, fy), p(0.72 - if fy == 0.7 { 0.16 } else { 0.0 }, fy)], c, Some(w));
                    }
                    d.polyline(&[p(0.56, 0.84), p(0.72, 0.7)], c, Some(w));
                }
                _ => {
                    for fy in [0.44, 0.6, 0.76] {
                        d.polyline(&[p(0.3, fy), p(0.7, fy)], c, Some(w));
                    }
                }
            }
        }
    }
}

/// Arco inferiore di un'ellisse (centro e raggi in frazioni di `s`) in coordinate assolute.
fn pts_arc(x: f32, y: f32, s: f32, cx: f32, cy: f32, rx: f32, ry: f32) -> Vec<(f32, f32)> {
    arc(cx, cy, rx, ry, 0.0, 180.0).into_iter().map(|(fx, fy)| (x + fx * s, y + fy * s)).collect()
}

/// Segno delle tab dei terminali nella barra in alto: una piccola finestra di console con il
/// prompt `>_`, nel quadrato (x, y, s). Distingue le tab dei terminali da quelle dei documenti
/// ([`doc_glyph`]).
pub fn terminal_glyph(d: &mut Draw, x: f32, y: f32, s: f32, c: Color) {
    let w = (s * 0.09).max(1.1);
    let p = |fx: f32, fy: f32| (x + fx * s, y + fy * s);
    d.outline(x + s * 0.04, y + s * 0.14, s * 0.92, s * 0.72, c, w);
    d.polyline(&[p(0.22, 0.34), p(0.42, 0.5), p(0.22, 0.66)], c, Some(w));
    d.polyline(&[p(0.5, 0.68), p(0.76, 0.68)], c, Some(w));
}

/// Segno del pulsante «Risorse del database» nella barra SQL: cilindro a più dischi nel quadrato
/// `(x, y, s)`.
pub fn database_resources(d: &mut Draw, x: f32, y: f32, s: f32, c: Color) {
    let w = (s * 0.095).max(1.15);
    let p = |fx: f32, fy: f32| (x + fx * s, y + fy * s);
    d.ellipse(x + s * 0.5, y + s * 0.22, s * 0.36, s * 0.13, c, Some(w));
    d.polyline(&[p(0.14, 0.22), p(0.14, 0.78)], c, Some(w));
    d.polyline(&[p(0.86, 0.22), p(0.86, 0.78)], c, Some(w));
    d.polyline(&pts_arc(x, y, s, 0.5, 0.50, 0.36, 0.13), c, Some(w));
    d.polyline(&pts_arc(x, y, s, 0.5, 0.78, 0.36, 0.13), c, Some(w));
}

/// Segno del pulsante «Analisi delle sessioni» nella barra SQL: quadro di monitoraggio con
/// tracciato d'impulso dell'attività delle sessioni nel quadrato `(x, y, s)`.
pub fn database_sessions(d: &mut Draw, x: f32, y: f32, s: f32, c: Color) {
    let w = (s * 0.095).max(1.15);
    let p = |fx: f32, fy: f32| (x + fx * s, y + fy * s);
    d.outline(x + s * 0.06, y + s * 0.13, s * 0.88, s * 0.74, c, w);
    d.polyline(
        &[p(0.15, 0.54), p(0.30, 0.54), p(0.41, 0.27), p(0.53, 0.74), p(0.64, 0.41), p(0.72, 0.54), p(0.85, 0.54)],
        c,
        Some(w),
    );
}

/// Segno «Stacca in una finestra» (pop out): riquadro aperto in alto a destra con la freccia che
/// ne esce (↗), nel quadrato `(x, y, s)`.
pub fn pop_out(d: &mut Draw, x: f32, y: f32, s: f32, c: Color) {
    pop_glyph(d, x, y, s, c, true);
}

/// Segno «Riattacca» (pop in): come [`pop_out`] ma la freccia entra nel riquadro (↙).
pub fn pop_in(d: &mut Draw, x: f32, y: f32, s: f32, c: Color) {
    pop_glyph(d, x, y, s, c, false);
}

fn pop_glyph(d: &mut Draw, x: f32, y: f32, s: f32, c: Color, out: bool) {
    let w = (s * 0.09).max(1.1);
    let p = |fx: f32, fy: f32| (x + fx * s, y + fy * s);
    d.polyline(&[p(0.52, 0.14), p(0.14, 0.14), p(0.14, 0.86), p(0.86, 0.86), p(0.86, 0.48)], c, Some(w));
    if out {
        d.polyline(&[p(0.44, 0.56), p(0.90, 0.10)], c, Some(w));
        d.polyline(&[p(0.64, 0.10), p(0.90, 0.10), p(0.90, 0.36)], c, Some(w));
    } else {
        d.polyline(&[p(0.90, 0.10), p(0.44, 0.56)], c, Some(w));
        d.polyline(&[p(0.44, 0.30), p(0.44, 0.56), p(0.70, 0.56)], c, Some(w));
    }
}

/// Colore del tipo di risorsa dell'explorer del database (badge e completamento): tabelle e viste
/// come prima delle cartelle, il codice (procedure, funzioni, package, trigger) caldo, il resto
/// tenue.
pub fn object_color(kind: ObjKind, t: &Theme) -> u32 {
    match kind {
        ObjKind::Table => t.accent,
        ObjKind::View | ObjKind::MatView => t.ok,
        ObjKind::Procedure | ObjKind::Function | ObjKind::Package => t.warn,
        ObjKind::Trigger => t.err,
        ObjKind::Sequence | ObjKind::Index | ObjKind::Synonym | ObjKind::Type => t.muted,
    }
}

/// Badge del tipo di risorsa: sigla ([`ObjKind::badge`]) su un riquadro arrotondato tenue del suo
/// colore, centrato in verticale nella riga (`row_y`, alta `row_h`) a partire da `x`; largo quanto
/// serve alla sigla. Restituisce la larghezza.
pub fn object_badge(d: &mut Draw, t: &Theme, kind: ObjKind, x: f32, row_y: f32, row_h: f32, alpha: f32) -> f32 {
    let s = kind.badge();
    let c = hex(object_color(kind, t));
    let side = es(14.0);
    let tw = d.r.etext_width(s);
    let w = side.max(tw + 4.0);
    d.fill_round(x, row_y + (row_h - side) / 2.0, w, side, 3.0, c.with_alpha(0.25 * alpha));
    d.etext(s, x + (w - tw) / 2.0, row_y + (row_h - es(16.0)) / 2.0, w, row_h, c.with_alpha(alpha));
    w
}

/// Lettera centrata in (cx, cy) nel font dell'interfaccia.
fn letter(d: &mut Draw, s: &str, cx: f32, cy: f32, c: Color) {
    let w = d.r.ui_text_width(s);
    d.ui_text(s, cx - w / 2.0, cy - 8.5, w + 2.0, 18.0, c);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distro_colors_and_initials() {
        assert_eq!(distro_color("Ubuntu-22.04"), 0xE95420);
        assert_eq!(distro_color("Debian"), 0xA81D33);
        assert_eq!(distro_color("openSUSE-Tumbleweed"), 0x73BA25);
        // Sconosciute: colore stabile dalla tavolozza.
        assert_eq!(distro_color("MiaDistro"), distro_color("miadistro"));
        assert_eq!(initial("ubuntu"), "U");
        assert_eq!(initial("  -dev"), "D");
        assert_eq!(initial(""), "?");
    }

    #[test]
    fn engine_colors_are_all_different() {
        use Engine::*;
        let all = [SqlServer, Postgres, MySql, Oracle, Snowflake, Databricks, Sqlite, Generic];
        let set: std::collections::HashSet<u32> = all.iter().map(|e| engine_color(*e)).collect();
        assert_eq!(set.len(), all.len());
    }
}
