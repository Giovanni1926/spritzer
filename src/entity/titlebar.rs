//! Barra del titolo unica (#103, docs/studi/STUDIO-ESTETICA.md sezione 7): geometria pura e
//! zone del titolo.
//!
//! Da sinistra a destra: icona e titolo della finestra (larghi quanto la colonna di sinistra),
//! tab dei terminali con «+» e menu, spazio vuoto, pulsanti dell'app (`$env`, consumo, esplora
//! file, strumenti, impostazioni), separatore e i tre controlli della finestra. Le misure sono in
//! `style.rs`; qui si calcolano i riquadri e le [`TitleZones`] che l'app pubblica alla finestra
//! (`boundary::platform::window`), che con quelle risponde al sistema su cosa c'è sotto il mouse
//! (trascinamento, menu di sistema, controlli, ridimensionamento in alto).

use crate::entity::geom::Rect;
use crate::entity::style::{
    APP_BTN_H, APP_BTN_W, CAPTION_H, CAPTION_W, PANE_MARGIN, RESIZE_TOP, TITLE_H, TITLE_ICON, TITLE_ICON_X, TITLE_SEP_H, TITLE_TAB_BTN, TITLE_TAB_CLOSE,
    TITLE_TAB_H, TITLE_TAB_MAX_W, TITLE_TAB_MIN_W,
};

/// Glifi di Segoe Fluent Icons (stessi codici in Segoe MDL2 Assets) della barra del titolo: i
/// codici stanno in `entity::style::glyph` (unica tavola per tutta l'app).
pub const GLYPH_MINIMIZE: char = crate::entity::style::glyph::CHROME_MINIMIZE;
pub const GLYPH_MAXIMIZE: char = crate::entity::style::glyph::CHROME_MAXIMIZE;
pub const GLYPH_RESTORE: char = crate::entity::style::glyph::CHROME_RESTORE;
pub const GLYPH_CLOSE: char = crate::entity::style::glyph::CHROME_CLOSE;
/// Glifo del terminale nelle tab (`CommandPrompt`) e sua dimensione.
pub const GLYPH_TERMINAL: char = crate::entity::style::glyph::COMMAND_PROMPT;
pub const TERMINAL_GLYPH_SIZE: f32 = crate::entity::style::ICON_M;
/// Glifi dei controlli della finestra: 10 DIP.
pub const CAPTION_GLYPH_SIZE: f32 = crate::entity::style::ICON_S;
/// «+» (`Add`) dopo le tab.
pub const GLYPH_ADD: char = crate::entity::style::glyph::ADD;

/// Rientro sinistro del contenuto della tab, spazio fra gli elementi e rientro destro.
const TAB_PAD_L: f32 = 10.0;
const TAB_ITEM_GAP: f32 = 6.0;
const TAB_PAD_R: f32 = 6.0;
/// Spazio fra l'icona dell'app e il titolo della finestra.
const ICON_GAP: f32 = 8.0;
/// Margine attorno al separatore fra pulsanti dell'app e controlli della finestra.
const SEP_MARGIN: f32 = 6.0;
/// Rientro del testo nel pulsante «$env» (sinistra, destra).
const ENV_PAD: (f32, f32) = (8.0, 12.0);
/// Spazio fra l'ultima tab (o «» N») e il «+».
pub const PLUS_GAP: f32 = 4.0;

/// Uno dei tre controlli della finestra.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptionBtn {
    Minimize,
    /// Ingrandisci o, da ingrandita, ripristina. Windows 11 ci apre i layout di Snap.
    Maximize,
    Close,
}

/// Cosa c'è sotto il mouse nella barra del titolo, per il sistema.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TitleHit {
    /// Contenuto dell'app (tab, pulsanti, o fuori dalla barra): i click arrivano all'app.
    Client,
    /// Spazio vuoto: trascina la finestra, doppio click la ingrandisce, tasto destro apre il
    /// menu di sistema.
    Caption,
    /// Icona dell'app: menu di sistema.
    SysMenu,
    /// Bordo in alto: ridimensiona (solo con la finestra non ingrandita).
    Top,
    Button(CaptionBtn),
}

/// Zone della barra del titolo che l'app pubblica alla finestra dopo ogni disegno (DIP
/// dell'area client). Le zone non elencate dentro la barra sono contenuto dell'app.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TitleZones {
    /// Altezza della barra (0: nessuna barra personalizzata, tutto è contenuto).
    pub height: f32,
    /// Icona dell'app (menu di sistema).
    pub icon: Rect,
    pub minimize: Rect,
    pub maximize: Rect,
    pub close: Rect,
    /// Spazi vuoti che trascinano la finestra.
    pub drag: Vec<Rect>,
}

impl TitleZones {
    /// Cosa c'è nel punto (`x`, `y`) in DIP dell'area client: nei primi [`RESIZE_TOP`] DIP il
    /// bordo di ridimensionamento (se la finestra non è ingrandita), poi i controlli, l'icona,
    /// gli spazi vuoti; il resto è contenuto dell'app.
    pub fn hit(&self, x: f32, y: f32, maximized: bool) -> TitleHit {
        if y < 0.0 || y >= self.height {
            return TitleHit::Client;
        }
        if !maximized && y < RESIZE_TOP {
            return TitleHit::Top;
        }
        for (r, b) in [(self.minimize, CaptionBtn::Minimize), (self.maximize, CaptionBtn::Maximize), (self.close, CaptionBtn::Close)] {
            if r.contains(x, y) {
                return TitleHit::Button(b);
            }
        }
        if self.icon.contains(x, y) {
            return TitleHit::SysMenu;
        }
        if self.drag.iter().any(|r| r.contains(x, y)) {
            return TitleHit::Caption;
        }
        TitleHit::Client
    }

    /// Riquadro di un controllo della finestra.
    pub fn button(&self, b: CaptionBtn) -> Rect {
        match b {
            CaptionBtn::Minimize => self.minimize,
            CaptionBtn::Maximize => self.maximize,
            CaptionBtn::Close => self.close,
        }
    }
}

/// Stato dei controlli della finestra disegnati dall'app: lo tiene la finestra (mouse sopra,
/// tasto premuto, ingrandita, attiva).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CaptionState {
    pub hover: Option<CaptionBtn>,
    pub pressed: Option<CaptionBtn>,
    pub maximized: bool,
    pub active: bool,
}

/// Parti fisse della barra: dipendono solo dalla larghezza della finestra, da quella della
/// colonna di sinistra e dal testo del pulsante «$env».
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fixed {
    /// Icona dell'app (16×16) e zona del menu di sistema attorno.
    pub icon: Rect,
    pub icon_zone: Rect,
    /// Spazio del titolo della finestra (larghezza 0 se la colonna è stretta).
    pub title: Rect,
    /// Inizio delle tab: l'inizio dell'area dei pane.
    pub tabs_x: f32,
    pub env: Rect,
    pub usage: Rect,
    pub explorer: Rect,
    pub tools: Rect,
    pub settings: Rect,
    /// Separatore `border` da 1×16 fra pulsanti dell'app e controlli.
    pub sep: Rect,
    pub minimize: Rect,
    pub maximize: Rect,
    pub close: Rect,
}

/// Parti fisse della barra in una finestra larga `client_w` con la colonna di sinistra larga
/// `left_w` (0 se nascosta) e il testo di «$env» largo `env_text_w`.
pub fn fixed(client_w: f32, left_w: f32, env_text_w: f32) -> Fixed {
    let icon_y = (TITLE_H - TITLE_ICON) / 2.0;
    let icon = Rect::new(TITLE_ICON_X, icon_y, TITLE_ICON, TITLE_ICON);
    let icon_zone = Rect::new(TITLE_ICON_X - 4.0, icon_y - 4.0, TITLE_ICON + 8.0, TITLE_ICON + 8.0);
    let title_x = TITLE_ICON_X + TITLE_ICON + ICON_GAP;
    let left = left_w.max(title_x);
    let title = Rect::new(title_x, 0.0, (left - ICON_GAP - title_x).max(0.0), TITLE_H);
    let close = Rect::new(client_w - CAPTION_W, 0.0, CAPTION_W, CAPTION_H);
    let maximize = Rect::new(close.x - CAPTION_W, 0.0, CAPTION_W, CAPTION_H);
    let minimize = Rect::new(maximize.x - CAPTION_W, 0.0, CAPTION_W, CAPTION_H);
    let sep = Rect::new(minimize.x - SEP_MARGIN - 1.0, (TITLE_H - TITLE_SEP_H) / 2.0, 1.0, TITLE_SEP_H);
    let by = (TITLE_H - APP_BTN_H) / 2.0;
    let btn = |right: f32| Rect::new(right - APP_BTN_W, by, APP_BTN_W, APP_BTN_H);
    let settings = btn(sep.x - SEP_MARGIN);
    let tools = btn(settings.x);
    let explorer = btn(tools.x);
    let usage = btn(explorer.x);
    let env_w = (env_text_w + ENV_PAD.0 + ENV_PAD.1).max(APP_BTN_W);
    let env = Rect::new(usage.x - env_w, by, env_w, APP_BTN_H);
    Fixed { icon, icon_zone, title, tabs_x: left + PANE_MARGIN, env, usage, explorer, tools, settings, sep, minimize, maximize, close }
}

/// Ascissa del testo di «$env» nel suo pulsante.
pub fn env_text_x(env: Rect) -> f32 {
    env.x + ENV_PAD.0
}

/// Larghezza di una tab con l'etichetta larga `label_w`: pallino, glifo, nome e «×», fra 96 e
/// 200 DIP.
pub fn tab_width(label_w: f32) -> f32 {
    (TAB_PAD_L + crate::entity::style::TAB_DOT + TAB_ITEM_GAP + TERMINAL_GLYPH_SIZE + TAB_ITEM_GAP + label_w + TAB_ITEM_GAP + TITLE_TAB_CLOSE + TAB_PAD_R).clamp(TITLE_TAB_MIN_W, TITLE_TAB_MAX_W)
}

/// Ordinata delle tab, centrate in verticale nella barra (4 sopra e sotto).
pub fn tab_y() -> f32 {
    (TITLE_H - TITLE_TAB_H) / 2.0
}

/// Riquadro di una tab larga `w` a partire da `x`.
pub fn tab_rect(x: f32, w: f32) -> Rect {
    Rect::new(x, tab_y(), w, TITLE_TAB_H)
}

/// Parti di una tab: centro del pallino di stato, riquadro del glifo, spazio del nome e «×».
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TabParts {
    pub dot: (f32, f32),
    pub glyph: Rect,
    pub label: Rect,
    pub close: Rect,
}

/// Parti della tab `r`. La «×» ha sempre il suo posto, anche quando non si vede, così il nome
/// non si sposta passando col mouse.
pub fn tab_parts(r: Rect) -> TabParts {
    let dot_r = crate::entity::style::TAB_DOT / 2.0;
    let dot = (r.x + TAB_PAD_L + dot_r, r.cy());
    let gx = r.x + TAB_PAD_L + crate::entity::style::TAB_DOT + TAB_ITEM_GAP;
    let glyph = Rect::new(gx, r.y, TERMINAL_GLYPH_SIZE, r.h);
    let close = tab_close(r);
    let lx = gx + TERMINAL_GLYPH_SIZE + TAB_ITEM_GAP;
    let label = Rect::new(lx, r.y, (close.x - TAB_ITEM_GAP - lx).max(0.0), r.h);
    TabParts { dot, glyph, label, close }
}

/// «×» da 18×18 in fondo alla tab `r`, centrata in verticale.
pub fn tab_close(r: Rect) -> Rect {
    Rect::new(r.x + r.w - TAB_PAD_R - TITLE_TAB_CLOSE, r.y + (r.h - TITLE_TAB_CLOSE) / 2.0, TITLE_TAB_CLOSE, TITLE_TAB_CLOSE)
}

/// «+» e menu dei terminali (24×24, centrati in verticale) dopo l'ultima tab, che finisce in
/// `end`.
pub fn plus_menu(end: f32) -> (Rect, Rect) {
    let y = (TITLE_H - TITLE_TAB_BTN) / 2.0;
    let plus = Rect::new(end + PLUS_GAP, y, TITLE_TAB_BTN, TITLE_TAB_BTN);
    (plus, Rect::new(plus.x + TITLE_TAB_BTN, y, TITLE_TAB_BTN, TITLE_TAB_BTN))
}

/// Zone della barra per la finestra. `content_end` è dove finisce il menu dei terminali;
/// `drag` falso (un menu o un popup aperto) non pubblica spazi di trascinamento, così un
/// click sulla barra arriva all'app e chiude il popup.
pub fn zones(f: &Fixed, content_end: f32, drag: bool) -> TitleZones {
    let mut out = TitleZones { height: TITLE_H, icon: f.icon_zone, minimize: f.minimize, maximize: f.maximize, close: f.close, drag: Vec::new() };
    if !drag {
        return out;
    }
    let edge = TITLE_H - tab_y();
    let tab_top = tab_y();
    // A sinistra: icona e titolo fino all'inizio delle tab.
    out.drag.push(Rect::new(0.0, 0.0, f.tabs_x.max(0.0), TITLE_H));
    // Fasce sopra e sotto le tab e i pulsanti, fino ai controlli.
    out.drag.push(Rect::new(0.0, 0.0, f.minimize.x.max(0.0), tab_top));
    out.drag.push(Rect::new(0.0, edge, f.minimize.x.max(0.0), TITLE_H - edge));
    // Fra il menu dei terminali e «$env».
    if f.env.x > content_end {
        out.drag.push(Rect::new(content_end, 0.0, f.env.x - content_end, TITLE_H));
    }
    // Fra impostazioni e controlli (separatore compreso).
    let right = f.settings.x + f.settings.w;
    if f.minimize.x > right {
        out.drag.push(Rect::new(right, 0.0, f.minimize.x - right, TITLE_H));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f() -> Fixed {
        fixed(1600.0, 230.0, 40.0)
    }

    /// Controlli da 46×36 a filo del bordo destro, separatore 1×16 centrato, pulsanti dell'app
    /// da 32×28 centrati in verticale e «$env» largo il testo più 20.
    #[test]
    fn fixed_parts_right_to_left() {
        let f = f();
        assert_eq!(f.close, Rect::new(1554.0, 0.0, 46.0, 36.0));
        assert_eq!(f.maximize.x, 1508.0);
        assert_eq!(f.minimize.x, 1462.0);
        assert_eq!(f.sep, Rect::new(1455.0, 10.0, 1.0, 16.0));
        assert_eq!(f.settings, Rect::new(1417.0, 4.0, 32.0, 28.0));
        assert_eq!((f.tools.x, f.explorer.x, f.usage.x), (1385.0, 1353.0, 1321.0));
        assert_eq!(f.env, Rect::new(1261.0, 4.0, 60.0, 28.0));
        assert_eq!(env_text_x(f.env), 1269.0);
    }

    /// Icona 16 a x = 12 centrata, titolo fino alla colonna di sinistra, tab all'inizio
    /// dell'area dei pane (colonna più il margine di 4).
    #[test]
    fn icon_title_and_tabs_start() {
        let f = f();
        assert_eq!(f.icon, Rect::new(12.0, 10.0, 16.0, 16.0));
        assert_eq!((f.title.x, f.title.x + f.title.w), (36.0, 222.0));
        assert_eq!(f.tabs_x, 234.0);
        // Colonna nascosta: niente titolo, tab subito dopo l'icona.
        let n = fixed(1600.0, 0.0, 40.0);
        assert_eq!(n.title.w, 0.0);
        assert_eq!(n.tabs_x, 40.0);
    }

    /// Tab da 96 a 200, alte 28 con 4 sopra e sotto; «×» 18×18 in fondo, nome fra glifo e «×».
    #[test]
    fn tab_geometry() {
        assert_eq!(tab_width(0.0), 96.0);
        assert_eq!(tab_width(60.0), 130.0);
        assert_eq!(tab_width(500.0), 200.0);
        let r = tab_rect(234.0, 130.0);
        assert_eq!((r.y, r.h), (4.0, 28.0));
        let p = tab_parts(r);
        assert_eq!(p.close, Rect::new(340.0, 9.0, 18.0, 18.0));
        assert_eq!(p.dot, (247.0, 18.0));
        assert_eq!(p.glyph.x, 256.0);
        assert_eq!((p.label.x, p.label.x + p.label.w), (274.0, 334.0));
        let (plus, menu) = plus_menu(400.0);
        assert_eq!(plus, Rect::new(404.0, 6.0, 24.0, 24.0));
        assert_eq!(menu, Rect::new(428.0, 6.0, 24.0, 24.0));
    }

    /// Hit-test: bordo in alto solo da non ingrandita, controlli, icona, spazio vuoto e tab.
    #[test]
    fn hit_zones() {
        let f = f();
        let z = zones(&f, 500.0, true);
        // Bordo in alto (anche sopra i controlli), ma non da ingrandita.
        assert_eq!(z.hit(800.0, 2.0, false), TitleHit::Top);
        assert_eq!(z.hit(1580.0, 2.0, false), TitleHit::Top);
        assert_eq!(z.hit(800.0, 2.0, true), TitleHit::Caption);
        assert_eq!(z.hit(1580.0, 2.0, true), TitleHit::Button(CaptionBtn::Close));
        assert_eq!(z.hit(1520.0, 20.0, false), TitleHit::Button(CaptionBtn::Maximize));
        assert_eq!(z.hit(1470.0, 20.0, false), TitleHit::Button(CaptionBtn::Minimize));
        assert_eq!(z.hit(18.0, 18.0, false), TitleHit::SysMenu);
        // Titolo, spazio fra le tab e «$env», separatore: trascinano.
        assert_eq!(z.hit(120.0, 18.0, false), TitleHit::Caption);
        assert_eq!(z.hit(900.0, 18.0, false), TitleHit::Caption);
        assert_eq!(z.hit(1455.0, 18.0, false), TitleHit::Caption);
        // Sopra e sotto una tab: trascina; sulla tab: contenuto.
        assert_eq!(z.hit(300.0, 33.0, false), TitleHit::Caption);
        assert_eq!(z.hit(300.0, 18.0, false), TitleHit::Client);
        // Pulsanti dell'app e sotto la barra: contenuto.
        assert_eq!(z.hit(1430.0, 18.0, false), TitleHit::Client);
        assert_eq!(z.hit(800.0, 36.0, false), TitleHit::Client);
        // Con un popup aperto niente trascinamento, i controlli restano.
        let z = zones(&f, 500.0, false);
        assert_eq!(z.hit(900.0, 18.0, false), TitleHit::Client);
        assert_eq!(z.hit(1580.0, 18.0, false), TitleHit::Button(CaptionBtn::Close));
        // Nessuna barra: tutto contenuto.
        assert_eq!(TitleZones::default().hit(10.0, 10.0, false), TitleHit::Client);
    }
}
