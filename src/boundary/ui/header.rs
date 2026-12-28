//! Intestazione dei pane (striscia in cima a ogni pane), rinomina in linea, voci del menu contestuale e scelta del cursore del mouse.

use crate::entity::layout::{PaneId, Rect};
use crate::boundary::platform::gfx::{Color, Draw, hex};
use crate::entity::style::{self, tones};
use crate::entity::theme::Theme;
use crate::boundary::ui::menu::{Menu, MenuItem};

/// Altezza dell'intestazione in DIP (src/entity/style.rs).
pub const HEADER_H: f32 = style::HEADER_H;

/// Quanto del pane non va alla griglia del terminale (vedi `term_rect`): i rientri ai lati, e
/// intestazione e rientri sopra e sotto.
pub const FRAME_W: f32 = 2.0 * style::TERM_PAD_X;
pub const FRAME_H: f32 = HEADER_H + 2.0 * style::TERM_PAD_Y;

/// Rettangolo dell'intestazione dentro il rettangolo del pane.
pub fn header_rect(pane: Rect) -> Rect {
    Rect::new(pane.x, pane.y, pane.w, HEADER_H.min(pane.h))
}

/// Rettangolo del contenuto (sotto l'intestazione). Le conversazioni ci si disegnano rientrate di
/// 2 DIP ai lati e di 1 sopra e sotto, il testo dei terminali in [`term_rect`]: il rettangolo
/// lascia 1 DIP in fondo, così il contenuto resta a `PANE_INSET` dal bordo basso e non copre gli
/// angoli arrotondati.
pub fn body_rect(pane: Rect) -> Rect {
    let h = HEADER_H.min(pane.h);
    let bottom = style::PANE_INSET - 1.0;
    Rect::new(pane.x, pane.y + h, pane.w, (pane.h - h - bottom).max(0.0))
}

/// Rettangolo della griglia del terminale: unica fonte per disegno, misura della griglia, mouse,
/// selezione, link e IME.
pub fn term_rect(pane: Rect) -> Rect {
    let top = HEADER_H.min(pane.h) + style::TERM_PAD_Y;
    Rect::new(pane.x + style::TERM_PAD_X, pane.y + top, (pane.w - FRAME_W).max(0.0), (pane.h - top - style::TERM_PAD_Y).max(0.0))
}

/// Nome mostrato: nome personalizzato, poi app dell'agente, poi titolo VT, poi cartella, poi "shell".
pub fn display_name(custom: Option<&str>, app: Option<&str>, vt_title: &str, cwd: &str) -> String {
    let folder = cwd.trim_end_matches(['\\', '/']).rsplit(['\\', '/']).next().unwrap_or("");
    [custom.unwrap_or(""), app.unwrap_or(""), vt_title, folder]
        .into_iter()
        .map(str::trim)
        .find(|s| !s.is_empty())
        .unwrap_or("shell")
        .to_string()
}

/// Rinomina in corso.
pub struct Rename {
    pub id: PaneId,
    pub text: String,
    /// Tutto il nome selezionato (all'inizio della modifica): il primo carattere lo sostituisce.
    pub selected: bool,
}

pub enum RenameKey {
    Commit,
    Cancel,
    None,
}

impl Rename {
    pub fn new(id: PaneId, current: &str) -> Self {
        Self { id, text: current.to_string(), selected: !current.is_empty() }
    }

    /// Tasti di spostamento (frecce, Home, Fine): tolgono la selezione, il cursore resta in fondo.
    pub fn deselect(&mut self) {
        self.selected = false;
    }

    /// Carattere digitato (WM_CHAR). Restituisce Commit/Cancel per Invio/Esc.
    pub fn on_char(&mut self, c: char) -> RenameKey {
        match c {
            '\r' | '\n' => return RenameKey::Commit,
            '\u{1b}' => return RenameKey::Cancel,
            // Ctrl+A: seleziona tutto.
            '\u{1}' => self.selected = !self.text.is_empty(),
            '\u{8}' => {
                if std::mem::take(&mut self.selected) {
                    self.text.clear();
                } else {
                    self.text.pop();
                }
            }
            c if c.is_control() => {}
            c => {
                if std::mem::take(&mut self.selected) {
                    self.text.clear();
                }
                if self.text.chars().count() < 60 {
                    self.text.push(c);
                }
            }
        }
        RenameKey::None
    }

    /// Nome finale: `None` se vuoto (torna automatico).
    pub fn result(&self) -> Option<String> {
        let t = self.text.trim();
        (!t.is_empty()).then(|| t.to_string())
    }
}

// ---------- pulsanti «–» (in background) e «×» (chiudi) ----------

/// Zona di ciascun pulsante a destra nell'intestazione (24×20, raggio 4).
pub const BTN_W: f32 = style::HEADER_BTN_W;
const BTN_H: f32 = style::HEADER_BTN_H;
/// Sotto questa larghezza l'intestazione non ha pulsanti (solo il nome).
const BTN_MIN_HEADER_W: f32 = 90.0;

/// Pulsante dell'intestazione.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeaderBtn {
    /// «–»: invia il terminale in background (resta come tab nella barra in alto).
    Background,
    /// «×»: chiude il terminale.
    Close,
    /// «⟳» arancione: le variabili degli agenti sono cambiate, riavvia con resume (src/control/app/env_glue.rs).
    Restart,
    /// Passa fra conversazione e terminale ([`Switch`], src/control/app/chat_terminal_glue.rs).
    Switch,
}

/// Dove porta [`HeaderBtn::Switch`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Switch {
    /// In una conversazione: «Apri nel terminale», solo l'icona.
    ToTerminal,
    /// In un terminale aperto da una conversazione: «Torna alla conversazione», con l'etichetta
    /// se c'è posto.
    ToChat,
}

/// Sotto questa larghezza il ritorno alla conversazione è la sola icona.
const LABEL_MIN_HEADER_W: f32 = 320.0;
/// Larghezza stimata di un carattere dell'etichetta (come le tab del riquadro, senza misurare).
const LABEL_CHAR_W: f32 = 6.5;

fn switch_label(pane: Rect, to: Switch) -> Option<&'static str> {
    (to == Switch::ToChat && header_rect(pane).w >= LABEL_MIN_HEADER_W).then(|| crate::entity::i18n::tr("Torna alla conversazione"))
}

/// Zona del pulsante: a sinistra del «–», o del «⟳» se c'è (`restart`).
pub fn switch_rect(pane: Rect, restart: bool, to: Switch) -> Rect {
    let next = if restart { restart_rect(pane) } else { bg_rect(pane) };
    let w = switch_label(pane, to).map_or(BTN_W, |l| BTN_W + 8.0 + l.chars().count() as f32 * LABEL_CHAR_W);
    Rect::new(next.x - style::HEADER_BTN_GAP - w, next.y, w, next.h)
}

/// Sopra il pulsante di un'intestazione che lo mostra.
pub fn switch_at(pane: Rect, restart: bool, to: Switch, x: f32, y: f32) -> bool {
    has_buttons(pane) && on_button(pane, switch_rect(pane, restart, to), x, y)
}

fn has_buttons(pane: Rect) -> bool {
    header_rect(pane).w >= BTN_MIN_HEADER_W
}

/// Zona della «×» (all'estremità destra dell'intestazione, dentro il bordo), centrata in
/// verticale.
pub fn close_rect(pane: Rect) -> Rect {
    let h = header_rect(pane);
    Rect::new(h.x + h.w - style::BORDER_W - style::HEADER_PAD_R - BTN_W, h.y + (h.h - BTN_H) / 2.0, BTN_W, BTN_H)
}

/// Zona del «–» (a sinistra della «×»).
pub fn bg_rect(pane: Rect) -> Rect {
    let c = close_rect(pane);
    Rect::new(c.x - style::HEADER_BTN_GAP - BTN_W, c.y, BTN_W, c.h)
}

/// Zona del «⟳» (a sinistra del «–»), solo nei terminali con le variabili cambiate.
pub fn restart_rect(pane: Rect) -> Rect {
    let b = bg_rect(pane);
    Rect::new(b.x - style::HEADER_BTN_GAP - BTN_W, b.y, BTN_W, b.h)
}

/// Il punto è sul pulsante `r`: la zona cliccabile prende tutta l'altezza dell'intestazione.
fn on_button(pane: Rect, r: Rect, x: f32, y: f32) -> bool {
    header_rect(pane).contains(x, y) && x >= r.x && x < r.x + r.w
}

/// Sopra il «⟳» di un'intestazione che lo mostra.
pub fn restart_at(pane: Rect, x: f32, y: f32) -> bool {
    has_buttons(pane) && on_button(pane, restart_rect(pane), x, y)
}

/// Pulsante dell'intestazione sotto il punto.
pub fn button_at(pane: Rect, x: f32, y: f32) -> Option<HeaderBtn> {
    if !has_buttons(pane) {
        None
    } else if on_button(pane, close_rect(pane), x, y) {
        Some(HeaderBtn::Close)
    } else if on_button(pane, bg_rect(pane), x, y) {
        Some(HeaderBtn::Background)
    } else {
        None
    }
}

/// Bordo destro dello spazio per nome (o tab del riquadro) prima dei pulsanti.
pub fn text_end(pane: Rect) -> f32 {
    let h = header_rect(pane);
    if has_buttons(pane) { bg_rect(pane).x - style::HEADER_GAP } else { h.x + h.w - style::BORDER_W - style::HEADER_PAD_R - 2.0 }
}

// ---------- riquadro dei terminali in background ----------

/// Larghezza minima di una piccola tab del riquadro.
const DECK_TAB_MIN_W: f32 = 28.0;

/// Piccole tab del riquadro dei terminali in background, nell'intestazione: pillole alte 18 e
/// centrate in verticale, una per etichetta (larghezza stimata a 7 DIP per carattere), ristrette
/// in parti uguali se non ci stanno.
pub fn deck_tab_rects(pane: Rect, labels: &[String]) -> Vec<Rect> {
    let h = header_rect(pane);
    let x0 = h.x + style::BORDER_W + 3.0;
    let avail = (text_end(pane) - x0).max(0.0);
    let n = labels.len().max(1) as f32;
    let gap = style::DECK_TAB_GAP;
    let share = ((avail - gap * (n - 1.0)) / n).max(DECK_TAB_MIN_W);
    let th = style::DECK_TAB_H.min(h.h);
    let mut x = x0;
    labels
        .iter()
        .map(|l| {
            let w = (2.0 * style::DECK_TAB_PAD + l.chars().count() as f32 * 7.0).min(share);
            let r = Rect::new(x, h.y + (h.h - th) / 2.0, w, th);
            x += w + gap;
            r
        })
        .collect()
}

/// Indice della piccola tab del riquadro sotto il punto (solo quelle che stanno nell'intestazione).
pub fn deck_tab_at(pane: Rect, labels: &[String], x: f32, y: f32) -> Option<usize> {
    let end = text_end(pane);
    if !header_rect(pane).contains(x, y) {
        return None;
    }
    deck_tab_rects(pane, labels).iter().position(|r| x >= r.x && x < r.x + r.w && x < end)
}

/// Cosa mostra l'intestazione oltre al fondo.
pub struct HeaderView<'a> {
    pub name: &'a str,
    /// Titolo della conversazione, dopo il nome dell'agente e più tenue.
    pub title: Option<&'a str>,
    pub focused: bool,
    /// Stato dell'agente: colore del pallino (`state_color`) ed etichetta a destra del nome.
    pub state: Option<(Color, &'a str)>,
    /// Testo in modifica e se è tutto selezionato.
    pub editing: Option<(&'a str, bool)>,
    /// Pulsante sotto il puntatore (evidenziato).
    pub hover: Option<HeaderBtn>,
    /// Riquadro dei terminali in background: (etichette delle piccole tab, indice dell'attiva).
    pub deck: Option<(&'a [String], usize)>,
    /// Variabili degli agenti cambiate dall'avvio: «⟳» arancione prima del «–».
    pub restart: bool,
    /// Pulsante per passare fra conversazione e terminale.
    pub switch: Option<Switch>,
}

/// Cornice del pane, sotto intestazione e terminale: fondo `pane` con angoli arrotondati,
/// bordo da 1 DIP (`accent` se `accent`, altrimenti `border`) e, se l'agente ha uno stato,
/// barretta da 2 DIP in cima col suo colore (prende il posto del bordo superiore e segue il
/// raggio: clip sulla fascia alta e `fill_round` dell'intero pane).
pub fn draw_frame(d: &mut Draw, t: &Theme, pane: Rect, accent: bool, state: Option<Color>) {
    let o = tones(t);
    let (rad, bw) = (style::RADIUS_PANE, style::BORDER_W);
    let edge = hex(if accent { t.accent } else { o.border });
    d.fill_round(pane.x, pane.y, pane.w, pane.h, rad, edge);
    d.fill_round(pane.x + bw, pane.y + bw, (pane.w - 2.0 * bw).max(0.0), (pane.h - 2.0 * bw).max(0.0), (rad - bw).max(0.0), hex(o.pane));
    if let Some(c) = state {
        d.push_clip(pane.x, pane.y, pane.w, style::STATE_BAR_H.min(pane.h));
        d.fill_round(pane.x, pane.y, pane.w, pane.h, rad, c);
        d.pop_clip();
    }
}

/// Inizio del nome nell'intestazione: dopo il pallino di stato, se c'è.
pub fn name_x(pane: Rect, dot: bool) -> f32 {
    let x = pane.x + style::HEADER_PAD_L;
    if dot { x + style::DOT + style::HEADER_GAP } else { x }
}

/// Disegna l'intestazione (il fondo è della cornice, `draw_frame`): pallino di stato, nome
/// (Semibold sul pane attivo), etichetta dello stato, o le pillole del riquadro; poi «⟳», «–»
/// e «×».
pub fn draw(d: &mut Draw, t: &Theme, pane: Rect, v: &HeaderView) {
    let h = header_rect(pane);
    let focused = v.focused;
    let o = tones(t);
    // Testo centrato fra il bordo superiore e il filo sotto l'intestazione.
    let (ty, th) = (h.y + style::BORDER_W, (h.h - style::BORDER_W - 1.0).max(0.0));
    let cy = ty + th / 2.0;
    let size = style::FONT_BODY;
    if has_buttons(pane) {
        use crate::entity::style::glyph::{self as g, Size, Zone};
        let restart = v.restart.then(|| (HeaderBtn::Restart, restart_rect(pane), g::REFRESH));
        let btns = [Some((HeaderBtn::Background, bg_rect(pane), g::REMOVE)), Some((HeaderBtn::Close, close_rect(pane), g::CANCEL)), restart];
        for (btn, r, code) in btns.into_iter().flatten() {
            let over = v.hover == Some(btn);
            let fg = match (over, btn) {
                (_, HeaderBtn::Restart) => t.warn,
                (true, HeaderBtn::Close) => t.err,
                (true, _) => t.fg,
                _ => t.muted,
            };
            super::widgets::icon_button(d, t, r, code, Size::Header, Zone::Pane, over, hex(fg));
        }
    }
    let mut end = if v.restart && has_buttons(pane) { restart_rect(pane).x - style::HEADER_GAP } else { text_end(pane) };
    if let Some(to) = v.switch.filter(|_| has_buttons(pane)) {
        use crate::entity::style::glyph::{self as g, Size, Zone};
        let r = switch_rect(pane, v.restart, to);
        let over = v.hover == Some(HeaderBtn::Switch);
        let fg = hex(if over { t.fg } else { t.muted });
        let code = match to {
            Switch::ToTerminal => g::COMMAND_PROMPT,
            Switch::ToChat => g::CHAT,
        };
        // Fondo del passaggio del mouse su tutta la zona, etichetta compresa.
        super::widgets::icon_button(d, t, r, ' ', Size::Header, Zone::Pane, over, fg);
        super::widgets::icon(d, code, Rect::new(r.x, r.y, BTN_W, r.h), Size::Header, fg);
        if let Some(label) = switch_label(pane, to) {
            d.push_clip(r.x, r.y, r.w, r.h);
            d.ui_text_sized(label, r.x + BTN_W, r.y, r.w - BTN_W + 8.0, r.h, fg, style::FONT_SMALL, false);
            d.pop_clip();
        }
        end = r.x - style::HEADER_GAP;
    }
    if let (None, Some((labels, active))) = (v.editing, v.deck) {
        d.push_clip(h.x, h.y, (end - h.x).max(0.0), h.h);
        for (i, (r, l)) in deck_tab_rects(pane, labels).iter().zip(labels.iter()).enumerate() {
            let sel = i == active;
            if sel {
                d.fill_round(r.x, r.y, r.w, r.h, style::RADIUS_CONTROL, hex(o.selected));
            }
            d.push_clip(r.x, r.y, r.w, r.h);
            let pad = style::DECK_TAB_PAD;
            d.ui_text_sized(l, r.x + pad, r.y, r.w - pad, r.h, hex(if sel { t.fg } else { crate::entity::style::secondary(t) }), size, false);
            d.pop_clip();
        }
        d.pop_clip();
        return;
    }
    let dot = v.state.filter(|_| v.editing.is_none());
    if let Some((c, _)) = dot {
        let r = style::DOT / 2.0;
        d.ellipse(pane.x + style::HEADER_PAD_L + r, cy, r, r, c, None);
    }
    let x = name_x(pane, dot.is_some());
    let tw = (end - x).max(0.0);
    match v.editing {
        Some((text, selected)) => {
            // Campo come nello studio: alto 18, raggio 4, fondo `canvas`, bordo d'accento.
            let (fx, fy, fw, fh) = (h.x + 4.0, cy - style::HEADER_BTN_H / 2.0, (end - h.x - 4.0).max(0.0), style::HEADER_BTN_H);
            d.fill_round(fx, fy, fw, fh, style::RADIUS_CONTROL, hex(o.canvas));
            d.outline_round(fx, fy, fw, fh, style::RADIUS_CONTROL, hex(t.accent), 1.0);
            d.push_clip(fx, fy, fw, fh);
            if selected {
                // Selezione come in un campo di testo: sfondo accento, testo in contrasto.
                let w = d.r.ui_text_width_sized(text, size, false).min(fw - 8.0);
                d.fill(fx + 4.0, fy + 2.0, w + 2.0, fh - 4.0, hex(t.accent));
                d.ui_text_sized(text, fx + 5.0, fy, fw - 8.0, fh, hex(o.on_accent), size, false);
            } else {
                d.ui_text_sized(&format!("{text}|"), fx + 5.0, fy, fw - 8.0, fh, hex(t.fg), size, false);
            }
            d.pop_clip();
        }
        None => {
            // Etichetta dello stato a destra, accanto ai pulsanti; il nome si ferma prima.
            let mut name_end = end;
            if let Some((_, label)) = v.state {
                let lw = d.r.ui_text_width_sized(label, style::FONT_SMALL, false);
                if lw + 40.0 < tw {
                    name_end = end - lw - style::HEADER_GAP;
                    d.ui_text_sized(label, end - lw, ty - 1.0, lw + 2.0, th, hex(crate::entity::style::secondary(t)), style::FONT_SMALL, false);
                }
            }
            let fg = hex(if focused { t.fg } else { crate::entity::style::secondary(t) });
            d.push_clip(x, h.y, (name_end - x).max(0.0), h.h);
            d.ui_text_sized(v.name, x, ty - 1.0, (name_end - x).max(0.0) + 8.0, th, fg, size, focused);
            if let Some(title) = v.title {
                let tx = x + d.r.ui_text_width_sized(v.name, size, focused);
                let room = (name_end - tx).max(0.0);
                let text = crate::control::workspace::fit_text(&format!(" · {title}"), room, |s: &str| d.r.ui_text_width_sized(s, size, false));
                d.ui_text_sized(&text, tx, ty - 1.0, room + 8.0, th, hex(crate::entity::style::secondary(t)), size, false);
            }
            d.pop_clip();
        }
    }
}

/// Terminale trascinato per l'intestazione: velo e bordo col colore d'accento (3 DIP, con il
/// raggio `radius`) sulla destinazione `target` (il terminale con cui si scambierebbe).
pub fn draw_drop_target(d: &mut Draw, t: &Theme, target: Rect, radius: f32) {
    d.fill_round(target.x, target.y, target.w, target.h, radius, hex(t.accent).with_alpha(0.15));
    d.outline_round(target.x, target.y, target.w, target.h, radius, hex(t.accent), style::DROP_OUTLINE_W);
}

/// Etichetta col nome del terminale trascinato, accanto al mouse (x, y).
pub fn draw_drag_label(d: &mut Draw, t: &Theme, name: &str, x: f32, y: f32) {
    crate::boundary::ui::widgets::drag_label(d, t, name, x, y);
}

// ---------- menu contestuale ----------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuCmd {
    SplitVertical,
    SplitHorizontal,
    Zoom,
    Swap,
    /// «Scambia con…»: scambia il terminale del menu con quello indicato.
    SwapWith(PaneId),
    Rename,
    ForwardNotes,
    BrowserErrors,
    /// Il terminale lascia la pagina e resta come tab nella barra in alto.
    Background,
    /// Porta nella pagina il riquadro dei terminali in background.
    ShowDeck,
    Close,
    /// Finestra del prompt (#137) con questo pane agente come destinazione.
    PromptWindow,
}

const MENU: [(MenuCmd, &str, &str); 11] = [
    (MenuCmd::SplitVertical, "Split verticale", "Ctrl+B %"),
    (MenuCmd::SplitHorizontal, "Split orizzontale", "Ctrl+B \""),
    (MenuCmd::Zoom, "Zoom", "Ctrl+B z"),
    (MenuCmd::Swap, "Scambia", "Ctrl+B o"),
    (MenuCmd::Rename, "Rinomina", "Doppio click"),
    (MenuCmd::ForwardNotes, "Inoltra note all'agente", "Ctrl+B N"),
    (MenuCmd::BrowserErrors, "Errori browser", "Ctrl+B E"),
    (MenuCmd::Background, "Invia in background", ""),
    (MenuCmd::ShowDeck, "Mostra i terminali in background", ""),
    (MenuCmd::Close, "Chiudi", "Ctrl+B x"),
    (MenuCmd::PromptWindow, crate::entity::console::PROMPT_CLEANER, ""),
];

/// Glifo di Segoe Fluent Icons della voce `cmd` del menu contestuale (studio, sezione 6).
pub fn cmd_glyph(cmd: MenuCmd) -> char {
    use crate::entity::style::glyph as g;
    match cmd {
        MenuCmd::SplitVertical => g::DOCK_LEFT,
        MenuCmd::SplitHorizontal => g::DOCK_BOTTOM,
        MenuCmd::Zoom => g::FULL_SCREEN,
        MenuCmd::Swap | MenuCmd::SwapWith(_) => g::SWITCH,
        MenuCmd::Rename => g::RENAME,
        MenuCmd::ForwardNotes => g::SEND,
        MenuCmd::BrowserErrors => g::ERROR,
        MenuCmd::Background => g::REMOVE,
        MenuCmd::ShowDeck => g::VIEW_ALL,
        MenuCmd::Close => g::CANCEL,
        MenuCmd::PromptWindow => g::EDIT,
    }
}

/// Primo id delle voci di «Scambia con…» (gli id delle voci radice sono 1..=10).
const SWAP_ID_BASE: u32 = 1000;

/// Id della voce di «Scambia con…» per il terminale `pane`.
fn swap_id(pane: PaneId) -> u32 {
    SWAP_ID_BASE + pane.0
}

/// Menu contestuale dell'intestazione (disegnato da `ui::menu`); l'id di ogni voce è l'indice + 1.
/// `deck_ok` = ci sono terminali in background e il loro riquadro non è già nella pagina.
/// `pane` = terminale dell'intestazione su cui si apre il menu; `page` = terminali della pagina in
/// ordine di lettura con il nome dell'intestazione (i terminali in background non compaiono);
/// `zoomed` = un pane è in zoom. Con un solo pane in pagina o con lo zoom, «Scambia con…» è
/// disattivata.
pub fn menu(deck_ok: bool, pane: PaneId, page: &[(PaneId, String)], zoomed: bool, prompt_ok: bool) -> Menu {
    let mut swap_items: Vec<MenuItem> = page
        .iter()
        .enumerate()
        .filter(|(_, (id, _))| *id != pane)
        .map(|(i, (id, name))| MenuItem::new(swap_id(*id), &format!("{}. {}", i + 1, name)))
        .collect();
    let swap_ok = !zoomed && page.len() > 1 && !swap_items.is_empty();
    let mut items = Vec::new();
    for (i, (cmd, label, shortcut)) in MENU.iter().enumerate() {
        if *cmd == MenuCmd::PromptWindow && !prompt_ok {
            continue;
        }
        if matches!(cmd, MenuCmd::Background | MenuCmd::Close) || (*cmd == MenuCmd::PromptWindow && prompt_ok) {
            items.push(MenuItem::separator());
        }
        let it = MenuItem::new(i as u32 + 1, label).shortcut(shortcut);
        let it = if *cmd == MenuCmd::PromptWindow { it.icon(super::icons::Icon::Munaciello) } else { it.glyph(cmd_glyph(*cmd)) };
        items.push(if *cmd == MenuCmd::ShowDeck && !deck_ok { it.disabled() } else { it });
        if *cmd == MenuCmd::Swap {
            let sub = MenuItem::sub("Scambia con…", std::mem::take(&mut swap_items)).glyph(cmd_glyph(*cmd));
            items.push(if swap_ok { sub } else { sub.disabled() });
        }
    }
    Menu { items }
}

/// Comando corrispondente all'id di una voce di `menu()`.
pub fn cmd_from_id(id: u32) -> Option<MenuCmd> {
    if (1..=MENU.len() as u32).contains(&id) {
        return Some(MENU[id as usize - 1].0);
    }
    id.checked_sub(SWAP_ID_BASE).map(|p| MenuCmd::SwapWith(PaneId(p)))
}

/// Voce del menu di una tab della barra in alto (tasto destro).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabCmd {
    Replace,
    Show,
    Background,
    Close,
}

const TAB_MENU: [(TabCmd, &str); 4] = [
    (TabCmd::Replace, "Sostituisci al terminale attivo"),
    (TabCmd::Show, "Mostra affiancato"),
    (TabCmd::Background, "Invia in background"),
    (TabCmd::Close, "Chiudi"),
];

/// Menu di una tab: `in_background` = il terminale è in background (solo tab). «Sostituisci al
/// terminale attivo» vale solo per quelli in background; «Mostra affiancato» per quelli in
/// background e per quello nel riquadro; «Invia in background» per quelli nella pagina.
pub fn tab_menu(in_background: bool, in_deck: bool) -> Menu {
    let items = TAB_MENU
        .iter()
        .enumerate()
        .map(|(i, (cmd, label))| {
            use crate::entity::style::glyph as g;
            let code = match cmd {
                TabCmd::Replace => g::SWITCH,
                TabCmd::Show => g::DOCK_LEFT,
                TabCmd::Background => g::REMOVE,
                TabCmd::Close => g::CANCEL,
            };
            let it = MenuItem::new(i as u32 + 1, label).glyph(code);
            let off = match cmd {
                TabCmd::Replace => !in_background,
                TabCmd::Show => !in_background && !in_deck,
                TabCmd::Background => in_background,
                TabCmd::Close => false,
            };
            if off { it.disabled() } else { it }
        })
        .collect();
    Menu { items }
}

pub fn tab_cmd_from_id(id: u32) -> Option<TabCmd> {
    (1..=TAB_MENU.len() as u32).contains(&id).then(|| TAB_MENU[id as usize - 1].0)
}

// ---------- cursore ----------

pub use crate::control::input::CursorKind;

/// Zone note per il hit-test del cursore (coordinate DIP). Il pannello impostazioni, se aperto,
/// ha sempre la freccia.
pub struct HitCtx<'a> {
    pub settings_open: bool,
    pub tab_h: f32,
    pub status_top: f32,
    pub tab_rects: &'a [Rect],
    pub plus: Option<Rect>,
    pub gear: Rect,
    pub panes: &'a [(PaneId, Rect)],
}

pub fn cursor_kind(c: &HitCtx, x: f32, y: f32) -> CursorKind {
    if c.settings_open || y >= c.status_top {
        return CursorKind::Arrow;
    }
    if y < c.tab_h {
        let hand = c.gear.contains(x, y) || c.plus.is_some_and(|r| r.contains(x, y)) || c.tab_rects.iter().any(|r| r.contains(x, y));
        return if hand { CursorKind::Hand } else { CursorKind::Arrow };
    }
    for (_, r) in c.panes {
        if body_rect(*r).contains(x, y) {
            return CursorKind::IBeam;
        }
    }
    CursorKind::Arrow
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn name_priority() {
        assert_eq!(display_name(Some("mio"), Some("claude"), "t", "C:\\a\\b"), "mio");
        assert_eq!(display_name(Some("  "), Some("claude"), "t", "C:\\a\\b"), "claude");
        assert_eq!(display_name(None, None, "titolo", "C:\\a\\b"), "titolo");
        assert_eq!(display_name(None, None, "", "C:\\a\\b\\"), "b");
        assert_eq!(display_name(None, None, "", ""), "shell");
    }

    fn page(panes: &[(u32, &str)]) -> Vec<(PaneId, String)> {
        panes.iter().map(|(id, name)| (PaneId(*id), name.to_string())).collect()
    }

    #[test]
    fn pulsante_di_passaggio_accanto_agli_altri() {
        let pane = Rect::new(0.0, 0.0, 500.0, 200.0);
        for restart in [false, true] {
            for to in [Switch::ToTerminal, Switch::ToChat] {
                let r = switch_rect(pane, restart, to);
                let next = if restart { restart_rect(pane) } else { bg_rect(pane) };
                assert!(r.x + r.w < next.x, "{restart} {to:?}");
                assert!(switch_at(pane, restart, to, r.x + 1.0, r.y + 1.0));
                assert_eq!(button_at(pane, r.x + 1.0, r.y + 1.0), None);
            }
        }
        assert!(switch_rect(pane, false, Switch::ToChat).w > BTN_W, "etichetta");
        assert_eq!(switch_rect(Rect::new(0.0, 0.0, 200.0, 200.0), false, Switch::ToChat).w, BTN_W, "pane stretto: solo l'icona");
        let tiny = Rect::new(0.0, 0.0, 60.0, 200.0);
        assert!(!switch_at(tiny, false, Switch::ToTerminal, 1.0, 1.0));
    }

    #[test]
    fn menu_ids_map_to_commands() {
        let page = page(&[(1, "claude"), (2, "shell")]);
        let m = menu(true, PaneId(1), &page, false, false);
        assert_eq!(m.items.len(), 13); // 10 voci + sottomenu + 2 separatori
        assert_eq!(cmd_from_id(1), Some(MenuCmd::SplitVertical));
        assert_eq!(cmd_from_id(6), Some(MenuCmd::ForwardNotes));
        assert_eq!(cmd_from_id(8), Some(MenuCmd::Background));
        assert_eq!(cmd_from_id(9), Some(MenuCmd::ShowDeck));
        assert_eq!(cmd_from_id(10), Some(MenuCmd::Close));
        assert_eq!(cmd_from_id(0), None);
        assert_eq!(cmd_from_id(11), Some(MenuCmd::PromptWindow));
        assert_eq!(cmd_from_id(12), None);
        // La finestra del prompt compare solo per un pane agente.
        let with_prompt = menu(true, PaneId(1), &page, false, true);
        assert_eq!(with_prompt.items.len(), m.items.len() + 2, "voce piu separatore");
        assert!(with_prompt.items.iter().any(|i| cmd_from_id(i.id) == Some(MenuCmd::PromptWindow) && !i.separator && i.enabled));
        // Ogni voce radice rimanda al suo comando; «Mostra i terminali in background» spenta se non serve.
        for it in m.items.iter().filter(|i| !i.separator && i.submenu.is_empty()) {
            assert!(cmd_from_id(it.id).is_some() && it.enabled);
        }
        let off = menu(false, PaneId(1), &page, false, false);
        let deck = off.items.iter().find(|i| cmd_from_id(i.id) == Some(MenuCmd::ShowDeck) && !i.separator).unwrap();
        assert!(!deck.enabled);
    }

    #[test]
    fn swap_with_submenu_lists_other_page_panes_with_position() {
        // Nomi uguali («claude»): il numero di posizione in ordine di lettura li distingue.
        let page = page(&[(1, "claude"), (2, "claude"), (3, "shell")]);
        let m = menu(true, PaneId(2), &page, false, false);
        let swap = m.items.iter().position(|i| cmd_from_id(i.id) == Some(MenuCmd::Swap)).unwrap();
        let sub = &m.items[swap + 1];
        assert_eq!(sub.label, "Scambia con…");
        assert!(sub.enabled);
        // Il terminale del menu non compare; restano le posizioni della pagina (1 e 3).
        let labels: Vec<&str> = sub.submenu.iter().map(|i| i.label.as_str()).collect();
        assert_eq!(labels, ["1. claude", "3. shell"]);
        assert!(sub.submenu.iter().all(|i| i.enabled));
        // Scelto uno, l'id torna al terminale giusto.
        assert_eq!(cmd_from_id(sub.submenu[0].id), Some(MenuCmd::SwapWith(PaneId(1))));
        assert_eq!(cmd_from_id(sub.submenu[1].id), Some(MenuCmd::SwapWith(PaneId(3))));
    }

    #[test]
    fn swap_with_disabled_with_single_pane_or_zoom() {
        let swap_entry = |m: &Menu| m.items.iter().find(|i| i.label == "Scambia con…").unwrap().clone();
        // Un solo pane in pagina: voce disattivata e nessun destino.
        let single = menu(true, PaneId(1), &page(&[(1, "shell")]), false, false);
        let sub = swap_entry(&single);
        assert!(!sub.enabled);
        assert!(sub.submenu.is_empty());
        // Pane in zoom: voce disattivata anche con più pane in pagina.
        let two = page(&[(1, "claude"), (2, "shell")]);
        let sub = swap_entry(&menu(true, PaneId(1), &two, true, false));
        assert!(!sub.enabled);
        // Senza zoom e con più pane: attiva.
        let sub = swap_entry(&menu(true, PaneId(1), &two, false, false));
        assert!(sub.enabled);
        assert_eq!(sub.submenu.len(), 1);
    }

    #[test]
    fn tab_menu_entries() {
        let ids = |m: &Menu| m.items.iter().filter(|i| i.enabled).map(|i| tab_cmd_from_id(i.id).unwrap()).collect::<Vec<_>>();
        assert_eq!(ids(&tab_menu(true, false)), [TabCmd::Replace, TabCmd::Show, TabCmd::Close]);
        assert_eq!(ids(&tab_menu(false, false)), [TabCmd::Background, TabCmd::Close]);
        assert_eq!(ids(&tab_menu(false, true)), [TabCmd::Show, TabCmd::Background, TabCmd::Close]);
        assert_eq!(tab_cmd_from_id(0), None);
        assert_eq!(tab_cmd_from_id(5), None);
    }

    #[test]
    fn header_buttons_at_right_end() {
        let pane = Rect::new(100.0, 50.0, 400.0, 300.0);
        let c = close_rect(pane);
        let b = bg_rect(pane);
        assert!(c.x + c.w <= 500.0 && c.x > b.x && (c.x - (b.x + b.w) - style::HEADER_BTN_GAP).abs() < 0.01);
        assert_eq!(button_at(pane, c.x + 2.0, 55.0), Some(HeaderBtn::Close));
        assert_eq!(button_at(pane, b.x + 2.0, 55.0), Some(HeaderBtn::Background));
        assert_eq!(button_at(pane, 150.0, 55.0), None, "sul nome");
        let rr = restart_rect(pane);
        assert!(rr.x + rr.w <= b.x && restart_at(pane, rr.x + 2.0, 55.0) && !restart_at(pane, b.x + 2.0, 55.0));
        assert_eq!(button_at(pane, c.x + 2.0, 80.0), None, "sotto l'intestazione");
        assert!(text_end(pane) < b.x);
        // Pane strettissimo: niente pulsanti.
        let narrow = Rect::new(0.0, 0.0, 60.0, 100.0);
        assert_eq!(button_at(narrow, close_rect(narrow).x + 2.0, 5.0), None);
    }

    /// Pulsanti 24×20 centrati nell'intestazione da 28, distanti `HEADER_BTN_GAP`, dentro il bordo;
    /// la zona cliccabile prende tutta l'altezza dell'intestazione.
    #[test]
    fn header_buttons_uniform_and_centered() {
        let pane = Rect::new(10.0, 20.0, 400.0, 300.0);
        let (c, b, rr) = (close_rect(pane), bg_rect(pane), restart_rect(pane));
        for r in [c, b, rr] {
            assert_eq!((r.w, r.h), (24.0, 20.0));
            assert_eq!(r.y - pane.y, (HEADER_H - r.h) / 2.0);
        }
        assert_eq!(pane.x + pane.w - (c.x + c.w), style::BORDER_W + style::HEADER_PAD_R);
        assert_eq!(c.x - (b.x + b.w), style::HEADER_BTN_GAP);
        assert_eq!(b.x - (rr.x + rr.w), style::HEADER_BTN_GAP);
        assert_eq!(button_at(pane, c.x + 1.0, pane.y + 0.5), Some(HeaderBtn::Close), "sopra la zona disegnata");
        assert_eq!(button_at(pane, c.x + 1.0, pane.y + HEADER_H - 0.5), Some(HeaderBtn::Close));
        assert_eq!(button_at(pane, c.x - 1.0, pane.y + 10.0), None, "fra due pulsanti");
        assert_eq!(text_end(pane), b.x - style::HEADER_GAP);
    }

    /// Intestazione da 28; il contenuto (`body_rect` + 2 ai lati e + 1 sopra e sotto) resta a
    /// `PANE_INSET` dai bordi. Il testo del terminale comincia sotto il nome, respira allo stesso
    /// modo su ogni lato e la sua area è quella del pane meno `FRAME_W` e `FRAME_H`.
    #[test]
    fn body_leaves_inset_for_rounded_corners() {
        let pane = Rect::new(0.0, 0.0, 300.0, 200.0);
        assert_eq!(header_rect(pane).h, 28.0);
        let b = body_rect(pane);
        assert_eq!(b.y, 28.0);
        let (term_x, term_bottom) = (b.x + 2.0, b.y + 1.0 + (b.h - 2.0));
        assert_eq!(term_x - pane.x, style::PANE_INSET);
        assert_eq!(pane.y + pane.h - term_bottom, style::PANE_INSET);
        let g = term_rect(pane);
        assert_eq!(g, Rect::new(8.0, 32.0, 284.0, 164.0));
        assert_eq!((g.w, g.h), (pane.w - FRAME_W, pane.h - FRAME_H));
        assert_eq!(g.x, name_x(pane, false));
        assert_eq!(term_rect(Rect::new(0.0, 0.0, 10.0, 10.0)).h, 0.0);
        // Pane più basso dell'intestazione: niente altezze negative.
        assert_eq!(body_rect(Rect::new(0.0, 0.0, 100.0, 10.0)).h, 0.0);
    }

    #[test]
    fn name_after_state_dot() {
        let pane = Rect::new(100.0, 0.0, 300.0, 200.0);
        assert_eq!(name_x(pane, false), 108.0);
        assert_eq!(name_x(pane, true), 108.0 + style::DOT + style::HEADER_GAP);
    }

    #[test]
    fn deck_tabs_fit_in_header() {
        let pane = Rect::new(0.0, 0.0, 300.0, 200.0);
        let labels: Vec<String> = ["claude", "shell", "codex"].iter().map(|s| s.to_string()).collect();
        let rs = deck_tab_rects(pane, &labels);
        assert_eq!(rs.len(), 3);
        assert!(rs.windows(2).all(|w| w[0].x + w[0].w < w[1].x));
        assert!(rs[2].x + rs[2].w <= text_end(pane));
        assert_eq!(deck_tab_at(pane, &labels, rs[1].x + 3.0, 8.0), Some(1));
        assert_eq!(deck_tab_at(pane, &labels, rs[1].x + 3.0, 40.0), None);
        // Molte etichette lunghe: ristrette, mai oltre i pulsanti nel hit-test.
        let many: Vec<String> = (0..10).map(|i| format!("terminale numero {i}")).collect();
        let rs = deck_tab_rects(pane, &many);
        assert!(rs[0].w < 16.0 + 18.0 * 7.0);
        assert_eq!(deck_tab_at(pane, &many, close_rect(pane).x + 2.0, 8.0), None);
    }

    #[test]
    fn rename_editing() {
        let mut r = Rename::new(PaneId(1), "ab");
        r.deselect();
        r.on_char('c');
        r.on_char('\u{8}');
        r.on_char('\u{8}');
        assert_eq!(r.text, "a");
        assert!(matches!(r.on_char('\r'), RenameKey::Commit));
        assert!(matches!(r.on_char('\u{1b}'), RenameKey::Cancel));
        r.on_char('\u{8}');
        assert_eq!(r.result(), None);
    }

    #[test]
    fn rename_starts_with_everything_selected() {
        // Il primo carattere sostituisce tutto il nome.
        let mut r = Rename::new(PaneId(1), "claude-code");
        assert!(r.selected);
        r.on_char('a');
        r.on_char('p');
        r.on_char('i');
        assert_eq!(r.text, "api");
        assert!(!r.selected);
        // Ctrl+A e Backspace: svuota.
        r.on_char('\u{1}');
        r.on_char('\u{8}');
        assert_eq!(r.text, "");
        // Dopo uno spostamento si aggiunge in fondo.
        let mut r = Rename::new(PaneId(1), "shell");
        r.deselect();
        r.on_char('2');
        assert_eq!(r.text, "shell2");
    }

    #[test]
    fn cursor_zones() {
        let tabs = [Rect::new(236.0, 4.0, 50.0, 24.0)];
        let panes = [(PaneId(0), Rect::new(230.0, 28.0, 400.0, 300.0))];
        let c = HitCtx {
            settings_open: false, tab_h: 28.0, status_top: 400.0,
            tab_rects: &tabs, plus: Some(Rect::new(290.0, 0.0, 28.0, 28.0)),
            gear: Rect::new(900.0, 0.0, 34.0, 28.0), panes: &panes,
        };
        assert_eq!(cursor_kind(&c, 240.0, 10.0), CursorKind::Hand);
        assert_eq!(cursor_kind(&c, 300.0, 10.0), CursorKind::Hand);
        assert_eq!(cursor_kind(&c, 500.0, 10.0), CursorKind::Arrow);
        assert_eq!(cursor_kind(&c, 400.0, 35.0), CursorKind::Arrow); // intestazione
        assert_eq!(cursor_kind(&c, 400.0, 100.0), CursorKind::IBeam);
        assert_eq!(cursor_kind(&c, 400.0, 405.0), CursorKind::Arrow);
    }
}
