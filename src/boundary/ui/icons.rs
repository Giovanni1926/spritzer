//! Icone dei programmi avviabili (menu `+`/`▾`, scelta del programma, launcher) e del pulsante
//! esplora file nella barra delle tab ([`file_explorer`]).
//!
//! Scelta: glifi vettoriali disegnati con Direct2D invece di immagini o icone estratte dagli
//! eseguibili: nitidi a ogni DPI, nessun file da distribuire, disponibili anche per i programmi
//! non installati (voce disattivata) e per le distribuzioni WSL, che non hanno un eseguibile
//! proprio. Sono richiami stilizzati, non i loghi ufficiali.

use crate::boundary::platform::gfx::{Draw, hex};
use crate::entity::theme::Theme;
use crate::entity::geom::Color;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Icon {
    /// `>_` bianco su blu.
    PowerShell,
    /// Raggiera bianca su terracotta.
    Claude,
    /// Esagono bianco su verde.
    Codex,
    /// Distribuzione WSL: cerchio col colore della distribuzione e l'iniziale; nome vuoto =
    /// pinguino stilizzato (voce generica «WSL»).
    Distro(String),
    /// Sandbox Linux (unkernel): cubo bianco su blu Alpine.
    Sandbox,
    /// Template dell'utente: iniziale su colore d'accento del tema.
    Template(String),
    /// Connessione SSH: globo bianco (macchina remota) su ardesia.
    Ssh,
    /// Connessione SQL: cilindro bianco (database) su ambra scura.
    Database,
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

impl Icon {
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
            Icon::Claude => {
                d.fill_round(x, y, s, s, r, c(0xD97757));
                for k in 0..8 {
                    let a = k as f32 * std::f32::consts::FRAC_PI_4 + 0.2;
                    let outer = if k % 2 == 0 { 0.36 } else { 0.27 } * s;
                    let inner = 0.07 * s;
                    let (dx, dy) = (a.cos(), a.sin());
                    d.polyline(&[(cx + dx * inner, cy + dy * inner), (cx + dx * outer, cy + dy * outer)], white, Some(s * 0.09));
                }
            }
            Icon::Codex => {
                d.fill_round(x, y, s, s, r, c(0x10A37F));
                let hexagon: Vec<(f32, f32)> = (0..=6)
                    .map(|k| {
                        let a = k as f32 * std::f32::consts::PI / 3.0 + std::f32::consts::FRAC_PI_6;
                        (cx + a.cos() * s * 0.3, cy + a.sin() * s * 0.3)
                    })
                    .collect();
                d.polyline(&hexagon, white, Some(s * 0.09));
                d.ellipse(cx, cy, s * 0.08, s * 0.08, white, None);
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
            Icon::Database => {
                d.fill_round(x, y, s, s, r, c(0x8A5A12));
                let w = Some(s * 0.07);
                let (rx, ry) = (s * 0.27, s * 0.09);
                let (top, bottom) = (y + s * 0.27, y + s * 0.73);
                d.ellipse(cx, top, rx, ry, white, w);
                d.polyline(&[(cx - rx, top), (cx - rx, bottom)], white, w);
                d.polyline(&[(cx + rx, top), (cx + rx, bottom)], white, w);
                // Metà inferiore dei due anelli: archi approssimati con spezzate.
                for yy in [y + s * 0.5, bottom] {
                    let arc: Vec<(f32, f32)> = (0..=12)
                        .map(|k| {
                            let a = std::f32::consts::PI * k as f32 / 12.0;
                            (cx - rx * a.cos(), yy + ry * a.sin())
                        })
                        .collect();
                    d.polyline(&arc, white, w);
                }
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
}
