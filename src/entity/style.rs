//! Stile condiviso dell'interfaccia: misure in DIP, durate, ombre e toni di superficie ricavati
//! dal tema.
//!
//! È la traduzione di `docs/studi/estetica/stile.js` (studio in `docs/studi/STUDIO-ESTETICA.md`):
//! ogni disegno legge da qui raggi, spaziature, altezze e colori intermedi, così non ci sono
//! valori magici sparsi. I 53 temi di `theme.rs` non cambiano: i livelli intermedi (`raised`,
//! `hover_*`, `border`, …) si calcolano con [`mix`] a partire da `bg`, `fg`, `base`, `mantle`,
//! `surface`, `muted` e `accent`, quindi anche un tema aggiunto domani li ha già tutti.
//!
//! Le costanti delle issue figlie del restyle (#98-#104) sono già qui anche se non ancora usate:
//! sono i valori fissati dallo studio.
#![allow(dead_code)]

use crate::entity::geom::Rect;
use crate::entity::theme::{Theme, contrast, mix};

// ---------------------------------------------------------------------------------------------
// Raggi degli angoli
// ---------------------------------------------------------------------------------------------

/// Pulsanti, campi, righe selezionate, tab del riquadro, voci dei menu, tooltip.
pub const RADIUS_CONTROL: f32 = 4.0;
/// Menu a comparsa, popover, tab della barra del titolo, selettore del workspace.
pub const RADIUS_POPUP: f32 = 6.0;
/// Modali: impostazioni, launcher, Cerca file, scorciatoie, consumo, coda delle indicizzazioni.
pub const RADIUS_MODAL: f32 = 8.0;
/// Angoli dei pane.
pub const RADIUS_PANE: f32 = 4.0;

// ---------------------------------------------------------------------------------------------
// Griglia delle spaziature (multipli di 4)
// ---------------------------------------------------------------------------------------------

pub const SP_2: f32 = 2.0;
pub const SP_4: f32 = 4.0;
pub const SP_8: f32 = 8.0;
pub const SP_12: f32 = 12.0;
pub const SP_16: f32 = 16.0;
pub const SP_20: f32 = 20.0;
pub const SP_24: f32 = 24.0;

/// Margine orizzontale del testo nelle colonne.
pub const COLUMN_PAD_X: f32 = 12.0;
/// Rientro delle righe selezionate (arrotondate) nelle colonne.
pub const ROW_INSET: f32 = 4.0;
/// Larghezza delle colonne sinistra e destra.
pub const COLUMN_W: f32 = 230.0;
/// Griglia delle colonne: la freccia (o il pallino) sta in una fascia da [`COLUMN_ARROW_W`] che
/// comincia al margine del testo, e nomi e titoli con la freccia cominciano tutti a
/// [`COLUMN_TEXT_X`], in ogni sezione.
pub const COLUMN_ARROW_W: f32 = 12.0;
pub const COLUMN_TEXT_X: f32 = 28.0;
/// Altezza con cui si centra il testo degli explorer (Segoe UI 12) nelle righe: 18 come in tutta
/// l'interfaccia, 2 più della riga del font, così maiuscole e minuscole stanno al centro ottico.
pub const ROW_LINE_H: f32 = 18.0;
/// Rientro di ogni livello dell'albero.
pub const TREE_INDENT: f32 = 16.0;

// ---------------------------------------------------------------------------------------------
// Barra del titolo e tab dei terminali (#103)
// ---------------------------------------------------------------------------------------------

/// Altezza della barra del titolo unica (didascalia di Windows + tab).
pub const TITLE_H: f32 = 36.0;
/// Tab nella barra del titolo: altezza, larghezza minima e massima, distanza fra le tab.
pub const TITLE_TAB_H: f32 = 28.0;
pub const TITLE_TAB_MIN_W: f32 = 96.0;
pub const TITLE_TAB_MAX_W: f32 = 200.0;
pub const TITLE_TAB_GAP: f32 = 2.0;
/// «×» della tab (visibile sull'attiva e su quella sotto il mouse).
pub const TITLE_TAB_CLOSE: f32 = 18.0;
/// Pulsanti «+» e menu dei terminali.
pub const TITLE_TAB_BTN: f32 = 24.0;
/// Pulsanti dell'app ($env, consumo, esplora file, strumenti, impostazioni).
pub const APP_BTN_W: f32 = 32.0;
pub const APP_BTN_H: f32 = 28.0;
/// Controlli della finestra (riduci, ingrandisci, chiudi).
pub const CAPTION_W: f32 = 46.0;
pub const CAPTION_H: f32 = TITLE_H;
/// Fascia in alto che ridimensiona la finestra (solo se non è ingrandita).
pub const RESIZE_TOP: f32 = 4.0;
/// «Chiudi la finestra» sotto il mouse, come in Windows 11, con glifo bianco.
pub const CLOSE_HOVER: u32 = 0xc42b1c;
pub const CLOSE_HOVER_GLYPH: u32 = 0xffffff;

// ---------------------------------------------------------------------------------------------
// Pane (#98)
// ---------------------------------------------------------------------------------------------

/// Spazio fra i pane e margine dell'area dei pane (colore `canvas`).
pub const PANE_GAP: f32 = 4.0;
pub const PANE_MARGIN: f32 = 4.0;
/// Rientro minimo del contenuto dentro il pane, su ogni lato (più del raggio a 45°).
pub const PANE_INSET: f32 = 2.0;
/// Respiro del testo del terminale dentro il pane: ai lati è lo stesso rientro del nome
/// nell'intestazione, così nome e testo cominciano sulla stessa verticale.
pub const TERM_PAD_X: f32 = HEADER_PAD_L;
pub const TERM_PAD_Y: f32 = 4.0;
/// Intestazione del pane, alta come le tab della barra del titolo.
pub const HEADER_H: f32 = 28.0;
/// Pulsanti dell'intestazione («–», «×», «⟳»).
pub const HEADER_BTN_W: f32 = 24.0;
pub const HEADER_BTN_H: f32 = 20.0;
/// Pillole del riquadro dei terminali in background.
pub const DECK_TAB_H: f32 = 20.0;
/// Barretta dello stato dell'agente in cima al pane.
pub const STATE_BAR_H: f32 = 2.0;
/// Pallino di stato nell'intestazione e nelle colonne; quello delle tab è più piccolo.
pub const DOT: f32 = 8.0;
pub const TAB_DOT: f32 = 6.0;
/// Bordo neutro dei pane e bordo d'accento del pane attivo.
pub const BORDER_W: f32 = 1.0;
/// Contorno del pane che riceverebbe un trascinamento.
pub const DROP_OUTLINE_W: f32 = 3.0;
/// Rientro del contenuto dell'intestazione a sinistra e a destra (oltre al bordo).
pub const HEADER_PAD_L: f32 = 8.0;
pub const HEADER_PAD_R: f32 = 3.0;
/// Spazio fra gli elementi dell'intestazione: pallino, nome, stato.
pub const HEADER_GAP: f32 = 8.0;
/// Spazio fra i pulsanti dell'intestazione: hanno già il loro margine attorno al glifo.
pub const HEADER_BTN_GAP: f32 = 2.0;
/// Rientro delle pillole del riquadro in background e spazio fra l'una e l'altra.
pub const DECK_TAB_PAD: f32 = 8.0;
pub const DECK_TAB_GAP: f32 = 2.0;

/// Etichetta dello stato dell'agente a destra del nome nell'intestazione del pane (in italiano,
/// tradotta al disegno): `None` se il pane non ha uno stato noto, come per `state_color`.
pub fn state_label(state: Option<&str>) -> Option<&'static str> {
    match state? {
        "working" => Some("al lavoro"),
        "blocked" => Some("in attesa"),
        "done" => Some("finito"),
        "error" => Some("errore"),
        _ => None,
    }
}

/// Bordo d'accento del pane: solo su quello col focus e solo se nella pagina se ne vede più
/// d'uno; gli altri hanno il bordo neutro `border`.
pub fn pane_accent(focused: bool, multi: bool) -> bool {
    focused && multi
}

// ---------------------------------------------------------------------------------------------
// Struttura: colonne e barra di stato (#99)
// ---------------------------------------------------------------------------------------------

/// Barra di stato.
pub const STATUS_H: f32 = 24.0;
/// Riga di sezione (WORKSPACE, FILE, AGENTI, …).
pub const SECTION_H: f32 = 32.0;
/// Riga dell'albero, delle modifiche, delle sessioni e sottoriga.
pub const ROW_H: f32 = 24.0;
/// Riga di un agente.
pub const AGENT_ROW_H: f32 = 44.0;
/// Selettore del workspace: altezza e rientro del riquadro arrotondato.
pub const WS_SEL_H: f32 = 36.0;
pub const WS_SEL_INSET: f32 = ROW_INSET;
/// Rientro verticale del riquadro del selettore dentro la sua fascia.
pub const WS_SEL_INSET_Y: f32 = 2.0;
/// Margine orizzontale del testo nella barra di stato.
pub const STATUS_PAD_X: f32 = 12.0;
/// Altezza della riga di testo del corpo (Segoe UI 12): serve a centrarla nelle fasce.
pub const UI_LINE_H: f32 = 16.0;
/// Indicatore d'accento della tab attiva (terminali e documenti): spessore e rientro dai lati.
pub const TAB_INDICATOR_H: f32 = 2.0;
pub const TAB_INDICATOR_INSET: f32 = 8.0;
/// Quota di `fg` nelle etichette di sezione: fra `muted` e `fg`, più contrasto di `muted`.
pub const SECTION_FG_K: f32 = 0.5;

/// Riga di una colonna larga `col_w` a partire da `col_x`, rientrata di [`ROW_INSET`] per lato:
/// è il riquadro arrotondato (raggio [`RADIUS_CONTROL`]) della riga selezionata o sotto il mouse.
pub fn row_rect(col_x: f32, col_w: f32, y: f32, h: f32) -> Rect {
    Rect::new(col_x + ROW_INSET, y, (col_w - 2.0 * ROW_INSET).max(0.0), h)
}

/// Riquadro arrotondato (raggio [`RADIUS_POPUP`], fondo `hover_chrome`) del selettore del
/// workspace nella sua fascia `sel`: rientrato di [`WS_SEL_INSET`] ai lati e di
/// [`WS_SEL_INSET_Y`] sopra e sotto.
pub fn ws_box(sel: Rect) -> Rect {
    Rect::new(sel.x + WS_SEL_INSET, sel.y + WS_SEL_INSET_Y, (sel.w - 2.0 * WS_SEL_INSET).max(0.0), (sel.h - 2.0 * WS_SEL_INSET_Y).max(0.0))
}

/// Indicatore d'accento in fondo alla tab `r`, rientrato di [`TAB_INDICATOR_INSET`] (più del
/// raggio, così sta sul tratto dritto del bordo); mai più largo della tab.
pub fn tab_indicator(r: Rect) -> Rect {
    let inset = TAB_INDICATOR_INSET.min(r.w / 4.0);
    Rect::new(r.x + inset, r.y + r.h - TAB_INDICATOR_H, (r.w - 2.0 * inset).max(0.0), TAB_INDICATOR_H)
}

/// Ordinata del testo del corpo centrato nella fascia (`top`, `h`): barra di stato e indicatori.
pub fn text_top(top: f32, h: f32) -> f32 {
    center_y(top, h, UI_LINE_H)
}

/// Aspetto di una tab (terminali in alto e documenti del pannello dell'editor): stesso disegno
/// per entrambe le barre.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabLook {
    /// Selezionata: fondo `selected` e indicatore d'accento in basso.
    Active,
    /// Sotto il mouse: fondo `hover_chrome`.
    Hover,
    /// A vista ma non selezionata: niente fondo, testo `muted`.
    Shown,
    /// Terminale in background: niente fondo, testo `disabled`.
    Background,
}

impl TabLook {
    /// Aspetto di una tab: la selezione vince sul mouse, il mouse sul background.
    pub fn of(active: bool, hover: bool, background: bool) -> Self {
        match (active, hover, background) {
            (true, _, _) => Self::Active,
            (false, true, _) => Self::Hover,
            (false, false, true) => Self::Background,
            _ => Self::Shown,
        }
    }

    /// Fondo della tab (`None`: trasparente sulla barra).
    pub fn fill(self, o: &Tones) -> Option<u32> {
        match self {
            Self::Active => Some(o.selected),
            Self::Hover => Some(o.hover_chrome),
            Self::Shown | Self::Background => None,
        }
    }

    /// Colore del testo della tab.
    pub fn text(self, t: &Theme) -> u32 {
        match self {
            Self::Active | Self::Hover => t.ui.fg,
            Self::Shown => mix(secondary(t), t.ui.fg, SECTION_FG_K),
            Self::Background => secondary(t),
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Tipografia (#99): Segoe UI per l'interfaccia, in DIP
// ---------------------------------------------------------------------------------------------

/// Corpo del testo (9 pt).
pub const FONT_BODY: f32 = 12.0;
/// Etichette di sezione (Semibold, senza maiuscolo forzato: #99) e testo secondario.
pub const FONT_SMALL: f32 = 11.0;
/// Titoli delle modali (Semibold).
pub const FONT_TITLE: f32 = 14.0;

// ---------------------------------------------------------------------------------------------
// Pannelli interni (#100)
// ---------------------------------------------------------------------------------------------

/// Campo di testo ed elenco a discesa.
pub const INPUT_H: f32 = 28.0;
/// Pulsante dei moduli.
pub const BUTTON_H: f32 = 28.0;
/// Anello del focus attorno al campo.
pub const FOCUS_RING_W: f32 = 1.0;
/// Interruttore e suo pomello.
pub const SWITCH_W: f32 = 36.0;
pub const SWITCH_H: f32 = 18.0;
pub const SWITCH_KNOB: f32 = 12.0;
/// Titolo e piede dei pannelli.
pub const PANEL_TITLE_H: f32 = 48.0;
pub const PANEL_FOOTER_H: f32 = 48.0;
/// Schede delle impostazioni (pillole).
pub const SETTINGS_TAB_H: f32 = 28.0;
/// Barretta d'accento della categoria selezionata e suo rientro sopra e sotto.
pub const LIST_ACCENT_W: f32 = 2.0;
pub const LIST_ACCENT_INSET: f32 = 5.0;
/// Rientri: colonne del pannello, contenuto, titolo e piede. Titolo, testo degli elenchi (colonna
/// più rientro della riga), contenuto e piede cominciano sulla stessa verticale.
pub const PANEL_PAD_COLUMN: f32 = 12.0;
pub const PANEL_PAD_CONTENT: f32 = 24.0;
pub const PANEL_PAD_TITLE: f32 = PANEL_PAD_CONTENT;
/// Distanza fra le pillole delle schede.
pub const SETTINGS_TAB_GAP: f32 = 4.0;
/// Spazio orizzontale attorno all'etichetta di una pillola (metà per lato).
pub const SETTINGS_TAB_PAD: f32 = 24.0;
/// Margine del pomello dentro l'interruttore.
pub const SWITCH_KNOB_INSET: f32 = 3.0;
/// Spazio fra l'interruttore e la scritta «Sì»/«No».
pub const SWITCH_LABEL_GAP: f32 = 10.0;
/// Riga d'elenco a due righe (titolo e descrizione) nelle colonne dei pannelli.
pub const LIST_ITEM_H: f32 = 44.0;
/// Rientro del testo dentro una riga d'elenco dei pannelli.
pub const LIST_TEXT_X: f32 = PANEL_PAD_CONTENT - PANEL_PAD_COLUMN;
/// Pulsanti compatti, dentro barre, card e righe.
pub const BUTTON_COMPACT_H: f32 = 24.0;
/// Riga dei titoli di gruppo negli elenchi dei pannelli.
pub const LIST_HEADER_H: f32 = 28.0;
/// Dimensione del `ChevronDown` ([`glyph::CHEVRON_DOWN`]) negli elenchi a discesa.
pub const CHEVRON_SIZE: f32 = ICON_S;
/// Larghezza della zona della freccia a destra di un campo.
pub const DROP_W: f32 = 26.0;
/// Rientro sopra e sotto della pillola di una scheda nella sua fascia (viste SQL: sessioni).
pub const TAB_PILL_INSET: f32 = 2.0;
/// Rientro del testo dentro le celle delle griglie e delle intestazioni di colonna.
pub const GRID_CELL_PAD: f32 = 6.0;
/// Rientro della barretta d'accento sotto la scheda attiva delle sottoschede in fondo.
pub const SUB_TAB_BAR_INSET: f32 = 8.0;

/// Pillola di una scheda nella fascia `r` alta quanto la barra: stessa x e larghezza, rientrata
/// di [`TAB_PILL_INSET`] sopra e sotto.
pub fn tab_pill(r: Rect) -> Rect {
    Rect::new(r.x, r.y + TAB_PILL_INSET, r.w, (r.h - 2.0 * TAB_PILL_INSET).max(0.0))
}

/// Barretta d'accento da [`LIST_ACCENT_W`] in fondo alla pillola `p` della sottoscheda attiva,
/// rientrata di [`SUB_TAB_BAR_INSET`] ai lati.
pub fn sub_tab_bar(p: Rect) -> Rect {
    Rect::new(p.x + SUB_TAB_BAR_INSET, p.y + p.h - LIST_ACCENT_W, (p.w - 2.0 * SUB_TAB_BAR_INSET).max(0.0), LIST_ACCENT_W)
}

/// Separatore verticale `border` alla fine di una colonna d'intestazione alta `h` che comincia in
/// `top` e finisce in `right`: rientrato di 4 sopra e sotto come nella griglia dei risultati.
pub fn head_separator(right: f32, top: f32, h: f32) -> Rect {
    Rect::new(right - 1.0, top + SP_4, 1.0, (h - 2.0 * SP_4).max(0.0))
}

/// Ordinata che centra in verticale un elemento alto `item_h` in una fascia alta `box_h` che
/// comincia in `top`.
pub fn center_y(top: f32, box_h: f32, item_h: f32) -> f32 {
    top + (box_h - item_h) / 2.0
}

/// Pomello dell'interruttore con la pista in (`x`, `y`): a sinistra spento, a destra acceso.
pub fn switch_knob(x: f32, y: f32, on: bool) -> Rect {
    let kx = if on { x + SWITCH_W - SWITCH_KNOB_INSET - SWITCH_KNOB } else { x + SWITCH_KNOB_INSET };
    Rect::new(kx, y + (SWITCH_H - SWITCH_KNOB) / 2.0, SWITCH_KNOB, SWITCH_KNOB)
}

/// Barretta d'accento di una riga d'elenco selezionata: 2 DIP a sinistra, rientrata di 5 sopra e
/// sotto.
pub fn list_accent(row: Rect) -> Rect {
    Rect::new(row.x, row.y + LIST_ACCENT_INSET, LIST_ACCENT_W, (row.h - 2.0 * LIST_ACCENT_INSET).max(0.0))
}

/// Anello del focus attorno al riquadro `r`: lo stesso riquadro allargato di [`FOCUS_RING_W`].
pub fn focus_ring(r: Rect) -> Rect {
    Rect::new(r.x - FOCUS_RING_W, r.y - FOCUS_RING_W, r.w + 2.0 * FOCUS_RING_W, r.h + 2.0 * FOCUS_RING_W)
}

/// Pillole delle schede nel titolo di un pannello che comincia in `title_y`, a partire da `x`:
/// alte [`SETTINGS_TAB_H`], centrate nella fascia del titolo, larghe l'etichetta più
/// [`SETTINGS_TAB_PAD`], distanti [`SETTINGS_TAB_GAP`].
pub fn pill_tabs(x: f32, title_y: f32, label_widths: &[f32]) -> Vec<Rect> {
    pill_row(x, center_y(title_y, PANEL_TITLE_H, SETTINGS_TAB_H), SETTINGS_TAB_H, label_widths)
}

/// Pillole in fila a partire da (`x`, `y`), alte `h`: larghe l'etichetta più
/// [`SETTINGS_TAB_PAD`], distanti [`SETTINGS_TAB_GAP`].
pub fn pill_row(x: f32, y: f32, h: f32, label_widths: &[f32]) -> Vec<Rect> {
    let mut x = x;
    label_widths
        .iter()
        .map(|lw| {
            let r = Rect::new(x, y, lw + SETTINGS_TAB_PAD, h);
            x += r.w + SETTINGS_TAB_GAP;
            r
        })
        .collect()
}

/// Larghezza di una fila di pillole (da [`pill_row`]) con queste etichette.
pub fn pill_row_w(label_widths: &[f32]) -> f32 {
    let n = label_widths.len() as f32;
    label_widths.iter().sum::<f32>() + n * SETTINGS_TAB_PAD + (n - 1.0).max(0.0) * SETTINGS_TAB_GAP
}

// ---------------------------------------------------------------------------------------------
// REST/SOAP: modulo della richiesta e pannello della risposta (#110)
// ---------------------------------------------------------------------------------------------

/// Pillola delle schede del Modulo, centrata nella fascia delle schede (30 DIP).
pub const FORM_PILL_H: f32 = 24.0;
/// Filo del divisore trascinabile sotto il mouse o mentre lo si trascina (`accent`); fermo è
/// 1 DIP `border`.
pub const DIVIDER_HOT_W: f32 = 2.0;

/// Filo del divisore al centro della fascia `band`: 1 DIP, [`DIVIDER_HOT_W`] se `hot`.
pub fn divider_line(band: Rect, hot: bool) -> Rect {
    let h = if hot { DIVIDER_HOT_W } else { BORDER_W };
    Rect::new(band.x, (band.y + (band.h - h) / 2.0).floor(), band.w, h)
}

/// Zona del `ChevronDown` a destra dell'elenco a discesa `r`, larga [`DROP_W`].
pub fn drop_zone(r: Rect) -> Rect {
    let w = DROP_W.min(r.w);
    Rect::new(r.x + r.w - w, r.y, w, r.h)
}

// ---------------------------------------------------------------------------------------------
// Popup, menu e modali (#101)
// ---------------------------------------------------------------------------------------------

/// Voce di menu, padding del menu, separatore e suo rientro.
pub const MENU_ITEM_H: f32 = 28.0;
pub const MENU_PAD: f32 = 4.0;
pub const MENU_SEP_H: f32 = 9.0;
pub const MENU_SEP_INSET: f32 = 8.0;
/// Distacco minimo fra il testo della voce e la scorciatoia allineata a destra.
pub const MENU_SHORTCUT_GAP: f32 = 28.0;

/// Strato dell'ombra finta: rettangolo arrotondato semitrasparente nero sotto il popup.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShadowLayer {
    /// Scostamento verticale.
    pub dy: f32,
    /// Allargamento su ogni lato (il raggio dello strato è quello del popup + `spread`).
    pub spread: f32,
    /// Opacità nei temi scuri (× [`SHADOW_LIGHT_K`] nei chiari).
    pub alpha: f32,
}

const fn layer(dy: f32, spread: f32, alpha: f32) -> ShadowLayer {
    ShadowLayer { dy, spread, alpha }
}

/// Ombra di menu, tooltip e popover.
pub const SHADOW_POPUP: [ShadowLayer; 3] = [layer(1.0, 0.0, 0.20), layer(3.0, 2.0, 0.10), layer(8.0, 6.0, 0.05)];
/// Ombra delle modali.
pub const SHADOW_MODAL: [ShadowLayer; 3] = [layer(2.0, 0.0, 0.24), layer(6.0, 3.0, 0.12), layer(16.0, 10.0, 0.06)];
/// Moltiplicatore delle alfa dell'ombra nei temi chiari.
pub const SHADOW_LIGHT_K: f32 = 0.6;
/// Alfa del velo (`base`) dietro le modali.
pub const VEIL_DARK: f32 = 0.55;
pub const VEIL_LIGHT: f32 = 0.40;

/// Tipo di superficie sopraelevata (sezione 5 dello studio): decide raggio, ombra e velo. Fondo
/// `raised` e bordo `borderStrong` per tutte.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Surface {
    /// Menu e sottomenu, popover `$env`, scelta del workspace, popup dei simboli e del SQL.
    Popup,
    /// Tooltip e suggerimento con freccia.
    Tooltip,
    /// Launcher, Cerca file, Cerca nei file, impostazioni, scorciatoie, consumo, coda delle
    /// indicizzazioni, conferme e prompt: sopra il velo.
    Modal,
}

impl Surface {
    /// Raggio degli angoli: 6 i popup, 4 i tooltip, 8 le modali.
    pub fn radius(self) -> f32 {
        match self {
            Self::Popup => RADIUS_POPUP,
            Self::Tooltip => RADIUS_CONTROL,
            Self::Modal => RADIUS_MODAL,
        }
    }

    /// Strati dell'ombra: le modali hanno l'ombra più profonda.
    pub fn shadow(self) -> &'static [ShadowLayer; 3] {
        match self {
            Self::Popup | Self::Tooltip => &SHADOW_POPUP,
            Self::Modal => &SHADOW_MODAL,
        }
    }

    /// Le modali stanno sopra il velo che attenua il resto della finestra.
    pub fn veiled(self) -> bool {
        self == Self::Modal
    }
}

/// Strato d'ombra pronto da disegnare: riquadro, raggio e opacità del nero.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShadowRect {
    pub rect: Rect,
    pub radius: f32,
    pub alpha: f32,
}

/// Strati dell'ombra finta sotto il riquadro `r` con angoli da `radius`: ognuno allargato di
/// `spread` per lato, scostato in basso di `dy`, con raggio `radius + spread` e alfa moltiplicata
/// per `k` (1 nei temi scuri, [`SHADOW_LIGHT_K`] nei chiari). Dal più largo al più stretto, così
/// si disegnano nell'ordine.
pub fn shadow_rects(r: Rect, radius: f32, layers: &[ShadowLayer], k: f32) -> Vec<ShadowRect> {
    layers
        .iter()
        .rev()
        .map(|l| ShadowRect {
            rect: Rect::new(r.x - l.spread, r.y - l.spread + l.dy, r.w + 2.0 * l.spread, r.h + 2.0 * l.spread),
            radius: radius + l.spread,
            alpha: l.alpha * k,
        })
        .collect()
}

/// Riquadro che contiene il popup `r` e tutta la sua ombra (per ridisegnare o ritagliare).
pub fn shadow_bounds(r: Rect, s: Surface) -> Rect {
    shadow_rects(r, s.radius(), s.shadow(), 1.0).iter().fold(r, |a, l| {
        let (x0, y0) = (a.x.min(l.rect.x), a.y.min(l.rect.y));
        let (x1, y1) = ((a.x + a.w).max(l.rect.x + l.rect.w), (a.y + a.h).max(l.rect.y + l.rect.h));
        Rect::new(x0, y0, x1 - x0, y1 - y0)
    })
}

/// Riquadro arrotondato della voce di menu nella fascia `item` del menu: rientrato di
/// [`MENU_PAD`] ai lati (raggio [`RADIUS_CONTROL`], fondo `hoverRaised` sotto il mouse).
pub fn menu_item_box(item: Rect) -> Rect {
    Rect::new(item.x + MENU_PAD, item.y, (item.w - 2.0 * MENU_PAD).max(0.0), item.h)
}

/// Filo del separatore nella fascia `sep` (alta [`MENU_SEP_H`]): 1 DIP al centro, rientrato di
/// [`MENU_SEP_INSET`] per lato.
pub fn menu_separator(sep: Rect) -> Rect {
    Rect::new(sep.x + MENU_SEP_INSET, (sep.y + sep.h / 2.0).floor(), (sep.w - 2.0 * MENU_SEP_INSET).max(0.0), BORDER_W)
}

// ---------------------------------------------------------------------------------------------
// Icone (#102): Segoe Fluent Icons
// ---------------------------------------------------------------------------------------------

/// Pulsanti della barra del titolo e voci dei menu.
pub const ICON_L: f32 = 14.0;
/// Colonne.
pub const ICON_M: f32 = 12.0;
/// Intestazioni dei pane e controlli della finestra.
pub const ICON_S: f32 = 10.0;
/// Frecce dell'albero e delle sezioni.
pub const ICON_XS: f32 = 8.0;
/// Riquadro dell'icona nelle voci dei menu.
pub const ICON_MENU_BOX: f32 = 16.0;

/// Codici dei glifi, riquadro del glifo e fondo dei pulsanti d'icona.
pub mod glyph;

// ---------------------------------------------------------------------------------------------
// Micro-animazioni (#104)
// ---------------------------------------------------------------------------------------------

/// Durata di ogni animazione.
pub const ANIM_MS: u32 = 120;
/// Periodo del timer dei fotogrammi, attivo solo durante un'animazione.
pub const FRAME_MS: u32 = 16;
/// Scostamento verticale dei popup e delle modali che si aprono.
pub const ANIM_OFFSET: f32 = 4.0;

/// Curva delle animazioni: ease-out cubica, `p = 1 − (1 − t)³` con `t` in 0..=1.
pub fn ease_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

// ---------------------------------------------------------------------------------------------
// Soglie di contrasto (verificate dai test su tutti i temi)
// ---------------------------------------------------------------------------------------------

/// `fg` su `raised`.
pub const MIN_FG_RAISED: f64 = 4.5;
/// `muted` su `raised`.
pub const MIN_MUTED_RAISED: f64 = 2.0;
/// `border` su `bg`.
pub const MIN_BORDER_BG: f64 = 1.15;
/// `border_strong` su `raised`.
pub const MIN_BORDER_STRONG_RAISED: f64 = 1.25;
/// `hover_chrome` su `chrome`.
pub const MIN_HOVER_CHROME: f64 = 1.08;
/// `hover_raised` su `raised`.
pub const MIN_HOVER_RAISED: f64 = 1.06;
/// `selected` contro `chrome` e contro `pane`: minimo GitHub Light 1,069.
pub const MIN_SELECTED: f64 = 1.05;
/// Bordo `border` dei pane contro il fondo `chrome`.
pub const MIN_BORDER_CHROME: f64 = 1.04;
/// `hover_pane` su `pane`: minimo Tokyo Night Day 1,091.
pub const MIN_HOVER_PANE: f64 = 1.06;

// ---------------------------------------------------------------------------------------------
// Toni ricavati dal tema
// ---------------------------------------------------------------------------------------------

/// Quota di `fg` in `raised` nei temi scuri, prima della riduzione per il contrasto.
const RAISED_K_DARK: f32 = 0.06;
/// Quota di bianco in `raised` nei temi chiari.
const RAISED_K_LIGHT: f32 = 0.7;

/// Livelli di superficie e toni intermedi di un tema, tutti 0xRRGGBB.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tones {
    pub dark: bool,
    /// Fondo della finestra fra pane e colonne: lo stesso `bg` di tutto il resto, così
    /// l'interfaccia è una superficie sola (niente fasce più scure).
    pub canvas: u32,
    /// Barra del titolo, colonne, barra di stato: `bg`, come i pane.
    pub chrome: u32,
    /// Terminale, editor e intestazione dei pane (`bg`).
    pub pane: u32,
    /// Menu, popup, modali, tooltip.
    pub raised: u32,
    /// Riga o tab selezionata (`surface`).
    pub selected: u32,
    /// Sfondo sotto il mouse sulle barre e colonne, sui pane e sui popup.
    pub hover_chrome: u32,
    pub hover_pane: u32,
    pub hover_raised: u32,
    /// Bordo neutro dei pane, separatori fra le zone.
    pub border: u32,
    /// Bordo di popup, modali, campi e pulsanti.
    pub border_strong: u32,
    /// Interruttori accesi, testo trovato.
    pub accent_soft: u32,
    /// Voci spente, tab in background.
    pub disabled: u32,
    /// Etichette di sezione delle colonne (Workspace, File, Agenti, …): `muted` verso `fg`.
    pub section: u32,
    /// Testo su `accent`: `base` o bianco, quello col contrasto maggiore.
    pub on_accent: u32,
    /// Velo dietro le modali: colore e alfa.
    pub veil: u32,
    pub veil_alpha: f32,
    /// Moltiplicatore delle alfa dell'ombra ([`SHADOW_POPUP`], [`SHADOW_MODAL`]).
    pub shadow_k: f32,
    /// Colore dell'ombra (nero).
    pub shadow: u32,
    /// «Chiudi la finestra» sotto il mouse e suo glifo.
    pub close_hover: u32,
    pub close_hover_glyph: u32,
}

impl Tones {
    /// Toni del tema `t` (formule della sezione 1 dello studio), letti dalla sola parte UI.
    pub fn of(t: &Theme) -> Self {
        let ui = &t.ui;
        let d = ui.is_dark();
        let raised = if d { mix(ui.bg, ui.fg, raised_k(t)) } else { mix(ui.bg, 0xffffff, RAISED_K_LIGHT) };
        let hover = |under: u32| mix(under, ui.fg, if d { 0.08 } else { 0.07 });
        Self {
            dark: d,
            canvas: ui.bg,
            chrome: ui.bg,
            pane: ui.bg,
            raised,
            selected: ui.surface,
            hover_chrome: hover(ui.bg),
            hover_pane: hover(ui.bg),
            hover_raised: hover(raised),
            border: mix(ui.bg, ui.fg, if d { 0.12 } else { 0.16 }),
            border_strong: mix(ui.bg, ui.fg, if d { 0.22 } else { 0.26 }),
            accent_soft: mix(ui.bg, ui.accent, if d { 0.22 } else { 0.16 }),
            disabled: mix(ui.muted, ui.bg, 0.4),
            section: mix(ui.muted, ui.fg, SECTION_FG_K),
            on_accent: if contrast(ui.base, ui.accent) >= contrast(0xffffff, ui.accent) { ui.base } else { 0xffffff },
            veil: ui.base,
            veil_alpha: if d { VEIL_DARK } else { VEIL_LIGHT },
            shadow_k: if d { 1.0 } else { SHADOW_LIGHT_K },
            shadow: 0x000000,
            close_hover: CLOSE_HOVER,
            close_hover_glyph: CLOSE_HOVER_GLYPH,
        }
    }

    /// Alfa effettiva di uno strato d'ombra per questo tema.
    pub fn shadow_alpha(&self, l: &ShadowLayer) -> f32 {
        l.alpha * self.shadow_k
    }
}

/// Quota di `fg` in `raised` per un tema scuro: 0,06, ridotta a passi di 0,01 finché `fg` su
/// `raised` non ha contrasto ≥ [`MIN_FG_RAISED`] (Solarized Dark scende a 0,04).
fn raised_k(t: &Theme) -> f32 {
    let ui = &t.ui;
    let top = (RAISED_K_DARK * 100.0).round() as u32;
    (1..=top)
        .rev()
        .map(|k| k as f32 / 100.0)
        .find(|&k| contrast(ui.fg, mix(ui.bg, ui.fg, k)) >= MIN_FG_RAISED)
        .unwrap_or(0.0)
}

/// Contrasto minimo del testo secondario.
pub const MIN_SECONDARY: f64 = 4.5;

/// Testo secondario (descrizioni, etichette dei campi, suggerimenti, sottorighe, tab non attive):
/// `muted` avvicinato a `fg` quanto basta per un contrasto di 4,5 sul fondo dell'app, su quello
/// di popup e modali e sulle righe selezionate. `muted` resta per icone e segni.
pub fn secondary(t: &Theme) -> u32 {
    use std::cell::Cell;
    type Key = (u32, u32, u32, u32);
    thread_local! {
        // Si chiede per ogni scritta a ogni frame: si ricorda l'ultimo tema.
        static LAST: Cell<Option<(Key, u32)>> = const { Cell::new(None) };
    }
    let ui = &t.ui;
    let key = (ui.fg, ui.muted, ui.bg, ui.surface);
    if let Some((k, c)) = LAST.get()
        && k == key
    {
        return c;
    }
    let c = [ui.bg, Tones::of(t).raised, ui.surface].into_iter().fold(ui.muted, |c, under| ensure_contrast(c, ui.fg, under, MIN_SECONDARY));
    LAST.set(Some((key, c)));
    c
}

/// Scorciatoia: toni del tema.
pub fn tones(t: &Theme) -> Tones {
    Tones::of(t)
}

// ---------------------------------------------------------------------------------------------
// Segni delle note del Prompt Cleaner (#205)
// ---------------------------------------------------------------------------------------------

/// Contrasto minimo del segno (riga, puntini, onda, contorno) contro lo sfondo.
pub const MIN_MARK_CONTRAST: f64 = 3.0;
/// Contrasto minimo del testo sopra il fondo del segno «Da decidere».
pub const MIN_DECIDE_TEXT_CONTRAST: f64 = 4.5;
/// Percentuale massima del colore del segno nel fondo di «Da decidere».
pub const DECIDE_FILL_PCT: u32 = 17;

/// Segno sul testo di una nota, scelto dal gruppo della famiglia.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarkKind {
    /// «Da decidere»: fondo e riga piena `warn` (o `err` per il rischio).
    Decide { risk: bool },
    /// «Consigli»: riga a puntini blu.
    Advice,
    /// Frasi in contrasto, segnate tutte e due: fondo e riga, piena `warn` se è da decidere, a
    /// puntini blu se è un consiglio.
    Contrast { decide: bool },
    /// «Ortografia»: onda `err`.
    Spelling,
    /// Riferimento già risolto: puntini tenui.
    Mention,
    /// Variabile o segnaposto: pillola `accentSoft`.
    Variable,
    /// Nota aperta: contorno `accent`.
    Outline,
    /// Ignorata o informazione: nessun segno.
    None,
}

impl MarkKind {
    /// Segno di una nota dalla famiglia, gravità e stato di ignorata.
    pub fn for_note(family: crate::entity::prompt::review::Family, severity: crate::entity::prompt::review::Severity, ignored: bool) -> Self {
        use crate::entity::prompt::review::{Family, Group};
        if ignored {
            return MarkKind::None;
        }
        if matches!(family, Family::Menzione) {
            return MarkKind::Mention;
        }
        let group = family.group(severity);
        match group {
            Group::Info => MarkKind::None,
            _ if matches!(family, Family::ContrastoRichieste) => MarkKind::Contrast { decide: group == Group::Decide },
            Group::Decide if matches!(family, Family::OperazioneRischiosa) => MarkKind::Decide { risk: true },
            Group::Decide if matches!(family, Family::Variabile) => MarkKind::Variable,
            Group::Decide => MarkKind::Decide { risk: false },
            Group::Advice if family.is_style() => MarkKind::None,
            Group::Advice => MarkKind::Advice,
            Group::Spelling => MarkKind::Spelling,
        }
    }
}

/// Corregge `color` verso `fg` a passi di 0,05 finché il contrasto con `bg` arriva a `min`.
pub fn ensure_contrast(color: u32, fg: u32, bg: u32, min: f64) -> u32 {
    if contrast(color, bg) >= min {
        return color;
    }
    for step in 1..=20 {
        let c = mix(color, fg, step as f32 * 0.05);
        if contrast(c, bg) >= min {
            return c;
        }
    }
    fg
}

/// Contrasto minimo del testo grigio dei suggerimenti (domande, sezioni, tasti).
pub const MIN_HINT_CONTRAST: f64 = 4.5;

/// Colore leggibile del testo grigio dei suggerimenti su `bg`: parte da `muted` e, se serve,
/// si avvicina a `fg` fino a contrasto 4,5.
pub fn hint_color(fg: u32, muted: u32, bg: u32) -> u32 {
    ensure_contrast(muted, fg, bg, MIN_HINT_CONTRAST)
}

/// Fondo del segno «Da decidere»: `mark` al massimo al 17% su `bg`, ridotto a passi di 0,01
/// finché il testo `fg` resta almeno a 4,5:1; se non basta il fondo sparisce.
pub fn decide_fill(bg: u32, mark: u32, fg: u32) -> u32 {
    for pct in (0..=DECIDE_FILL_PCT).rev() {
        let fill = mix(bg, mark, pct as f32 / 100.0);
        if contrast(fg, fill) >= MIN_DECIDE_TEXT_CONTRAST {
            return fill;
        }
    }
    bg
}

/// Colori dei segni delle note per un tema, già corretti per il contrasto.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MarkTone {
    /// Fondo e riga di «Da decidere».
    pub decide: u32,
    pub decide_fill: u32,
    /// Fondo e riga del rischio.
    pub risk: u32,
    pub risk_fill: u32,
    /// Puntini di «Consigli» (blu ANSI del tema).
    pub advice: u32,
    /// Onda di «Ortografia».
    pub spelling: u32,
    /// Puntini dei riferimenti risolti.
    pub mention: u32,
    /// Contorno della nota aperta.
    pub outline: u32,
    /// Pillola delle variabili.
    pub variable_fill: u32,
}

impl MarkTone {
    /// Toni dei segni del tema `t`.
    pub fn of(t: &Theme) -> Self {
        let bg = t.ui.bg;
        let fg = t.ui.fg;
        let decide = ensure_contrast(t.ui.warn, fg, bg, MIN_MARK_CONTRAST);
        let risk = ensure_contrast(t.ui.err, fg, bg, MIN_MARK_CONTRAST);
        let advice = ensure_contrast(t.terminal.ansi[4], fg, bg, MIN_MARK_CONTRAST);
        let spelling = ensure_contrast(t.ui.err, fg, bg, MIN_MARK_CONTRAST);
        let mention = ensure_contrast(t.ui.muted, fg, bg, MIN_MARK_CONTRAST);
        let outline = ensure_contrast(t.ui.accent, fg, bg, MIN_MARK_CONTRAST);
        let variable_fill = tones(t).accent_soft;
        Self {
            decide,
            decide_fill: decide_fill(bg, decide, fg),
            risk,
            risk_fill: decide_fill(bg, risk, fg),
            advice,
            spelling,
            mention,
            outline,
            variable_fill,
        }
    }

    /// Colore del segno `kind` (riga, puntini, onda o contorno); `None` se non ha segno.
    pub fn color(self, kind: MarkKind) -> Option<u32> {
        match kind {
            MarkKind::Decide { risk: false } => Some(self.decide),
            MarkKind::Decide { risk: true } => Some(self.risk),
            MarkKind::Contrast { decide: true } => Some(self.decide),
            MarkKind::Advice | MarkKind::Contrast { decide: false } => Some(self.advice),
            MarkKind::Spelling => Some(self.spelling),
            MarkKind::Mention => Some(self.mention),
            MarkKind::Outline => Some(self.outline),
            MarkKind::Variable | MarkKind::None => None,
        }
    }

    /// Fondo del segno `kind` («Da decidere» e variabile); `None` per gli altri: i contrasti hanno
    /// solo la riga sotto le frasi e il filo nel margine (#240).
    pub fn fill(self, kind: MarkKind) -> Option<u32> {
        match kind {
            MarkKind::Decide { risk: false } => Some(self.decide_fill),
            MarkKind::Decide { risk: true } => Some(self.risk_fill),
            MarkKind::Variable => Some(self.variable_fill),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::theme::{THEMES, by_name, luminance};

    #[test]
    fn session_view_geometry() {
        // Pillola nella fascia da 24 delle schede: 2 sopra e sotto.
        assert_eq!(tab_pill(Rect::new(10.0, 100.0, 80.0, 24.0)), Rect::new(10.0, 102.0, 80.0, 20.0));
        assert_eq!(tab_pill(Rect::new(0.0, 0.0, 10.0, 3.0)).h, 0.0);
        // Barretta della sottoscheda attiva in fondo alla pillola, rientrata di 8.
        assert_eq!(sub_tab_bar(Rect::new(10.0, 102.0, 80.0, 20.0)), Rect::new(18.0, 120.0, 64.0, 2.0));
        assert_eq!(sub_tab_bar(Rect::new(0.0, 0.0, 10.0, 20.0)).w, 0.0);
        // Separatore d'intestazione: 1 DIP prima del bordo destro, rientrato di 4.
        assert_eq!(head_separator(100.0, 50.0, 22.0), Rect::new(99.0, 54.0, 1.0, 14.0));
        assert_eq!(head_separator(100.0, 50.0, 6.0).h, 0.0);
    }

    fn check(name: &str, what: &str, v: f64, min: f64) {
        assert!(v >= min, "{name}: {what} {v:.3} < {min}");
    }

    /// Soglie della sezione 1 dello studio, su tutti i 53 temi.
    #[test]
    fn contrast_thresholds_on_all_themes() {
        assert_eq!(THEMES.len(), 53);
        for t in THEMES {
            let ui = &t.ui;
            let o = Tones::of(t);
            check(t.name, "fg/raised", contrast(ui.fg, o.raised), MIN_FG_RAISED);
            check(t.name, "muted/raised", contrast(ui.muted, o.raised), MIN_MUTED_RAISED);
            check(t.name, "border/bg", contrast(o.border, ui.bg), MIN_BORDER_BG);
            check(t.name, "borderStrong/raised", contrast(o.border_strong, o.raised), MIN_BORDER_STRONG_RAISED);
            check(t.name, "hoverChrome/chrome", contrast(o.hover_chrome, o.chrome), MIN_HOVER_CHROME);
            check(t.name, "hoverRaised/raised", contrast(o.hover_raised, o.raised), MIN_HOVER_RAISED);
        }
    }

    /// Colonne, barre, fondo e pane sono una superficie sola; bordo dei pane, selezione e hover
    /// si staccano almeno delle soglie `MIN_*`; il bordo forte è più marcato
    /// di quello neutro; nei temi scuri i popup sono più chiari dei pane.
    #[test]
    fn levels_are_distinguishable() {
        for t in THEMES {
            let ui = &t.ui;
            let o = Tones::of(t);
            assert_eq!((o.chrome, o.canvas), (o.pane, o.pane), "{}: fondo non omogeneo", t.name);
            check(t.name, "selected/chrome", contrast(o.selected, o.chrome), MIN_SELECTED);
            check(t.name, "selected/pane", contrast(o.selected, o.pane), MIN_SELECTED);
            check(t.name, "border/chrome", contrast(o.border, o.chrome), MIN_BORDER_CHROME);
            check(t.name, "hoverPane/pane", contrast(o.hover_pane, o.pane), MIN_HOVER_PANE);
            assert!(contrast(o.border_strong, ui.bg) > contrast(o.border, ui.bg), "{}: borderStrong non più marcato di border", t.name);
            if o.dark {
                assert!(luminance(o.raised) > luminance(o.pane), "{}: raised non più chiaro di pane", t.name);
                assert!(luminance(o.hover_chrome) > luminance(o.chrome), "{}", t.name);
            } else {
                assert!(luminance(o.raised) >= luminance(o.pane), "{}: raised più scuro di pane", t.name);
                assert!(luminance(o.hover_chrome) < luminance(o.chrome), "{}", t.name);
            }
        }
    }

    /// Solarized Dark: con k = 0,06 e 0,05 `fg` su `raised` scende sotto 4,5, quindi k si
    /// riduce a passi di 0,01 fino a 0,04 (4,51 nello studio).
    #[test]
    fn raised_k_reduced_for_solarized_dark() {
        let t = by_name("Solarized Dark");
        let ui = &t.ui;
        assert!(contrast(ui.fg, mix(ui.bg, ui.fg, 0.06)) < MIN_FG_RAISED);
        assert!(contrast(ui.fg, mix(ui.bg, ui.fg, 0.05)) < MIN_FG_RAISED);
        assert_eq!(raised_k(t), 0.04);
        let o = Tones::of(t);
        assert_eq!(o.raised, mix(ui.bg, ui.fg, 0.04));
        let c = contrast(ui.fg, o.raised);
        assert!((4.5..4.6).contains(&c), "{c}");
        // Un tema con molto contrasto tiene k pieno.
        assert_eq!(raised_k(by_name("Catppuccin Mocha")), 0.06);
    }

    /// Valori calcolati a mano per Catppuccin Mocha (scuro) e Latte (chiaro), come in `stile.js`.
    #[test]
    fn formulas_match_study() {
        let m = by_name("Catppuccin Mocha");
        let ui = &m.ui;
        let o = Tones::of(m);
        assert!(o.dark);
        assert_eq!((o.canvas, o.chrome, o.pane, o.selected), (ui.bg, ui.bg, ui.bg, ui.surface));
        assert_eq!(o.raised, mix(ui.bg, ui.fg, 0.06));
        assert_eq!(o.hover_chrome, mix(ui.bg, ui.fg, 0.08));
        assert_eq!(o.border, mix(ui.bg, ui.fg, 0.12));
        assert_eq!(o.border_strong, mix(ui.bg, ui.fg, 0.22));
        assert_eq!(o.accent_soft, mix(ui.bg, ui.accent, 0.22));
        assert_eq!(o.disabled, mix(ui.muted, ui.bg, 0.4));
        assert_eq!((o.veil, o.veil_alpha, o.shadow_k), (ui.base, VEIL_DARK, 1.0));
        let l = by_name("Catppuccin Latte");
        let ui = &l.ui;
        let o = Tones::of(l);
        assert!(!o.dark);
        assert_eq!(o.raised, mix(ui.bg, 0xffffff, 0.7));
        assert_eq!(o.hover_pane, mix(ui.bg, ui.fg, 0.07));
        assert_eq!(o.border, mix(ui.bg, ui.fg, 0.16));
        assert_eq!(o.border_strong, mix(ui.bg, ui.fg, 0.26));
        assert_eq!((o.veil_alpha, o.shadow_k), (VEIL_LIGHT, SHADOW_LIGHT_K));
        assert!((o.shadow_alpha(&SHADOW_POPUP[0]) - 0.12).abs() < 1e-6);
    }

    /// Il testo su `accent` è quello fra `base` e bianco con più contrasto.
    #[test]
    fn on_accent_picks_best_contrast() {
        for t in THEMES {
            let ui = &t.ui;
            let o = Tones::of(t);
            assert!(o.on_accent == ui.base || o.on_accent == 0xffffff, "{}", t.name);
            let other = if o.on_accent == ui.base { 0xffffff } else { ui.base };
            assert!(contrast(o.on_accent, ui.accent) >= contrast(other, ui.accent), "{}", t.name);
        }
    }

    #[test]
    fn ease_out_curve() {
        assert_eq!(ease_out(0.0), 0.0);
        assert_eq!(ease_out(1.0), 1.0);
        assert_eq!(ease_out(2.0), 1.0);
        assert!((ease_out(0.5) - 0.875).abs() < 1e-6);
    }

    /// Ogni stato con un colore (`state_color`) ha la sua etichetta, e viceversa.
    #[test]
    fn state_labels_follow_state_colors() {
        let t = by_name("Catppuccin Mocha");
        for s in [None, Some("working"), Some("blocked"), Some("done"), Some("error"), Some("idle"), Some("")] {
            assert_eq!(state_label(s).is_some(), crate::entity::theme::state_color(t, s).is_some(), "{s:?}");
        }
        assert_eq!(state_label(Some("blocked")), Some("in attesa"));
        assert_eq!(state_label(Some("working")), Some("al lavoro"));
    }

    /// I colori dei segni arrivano a 3:1 su tutti i temi e il fondo di «Da decidere» lascia il
    /// testo a 4,5:1. Senza correzione fallirebbero Ayu Light, Darcula, Cobalt2 e altri.
    #[test]
    fn hint_color_is_readable_on_all_themes() {
        for t in crate::entity::theme::THEMES {
            let ui = &t.ui;
            let c = hint_color(ui.fg, ui.muted, ui.bg);
            assert!(
                crate::entity::theme::contrast(c, ui.bg) >= MIN_HINT_CONTRAST,
                "{}: {:.2}",
                t.name,
                crate::entity::theme::contrast(c, ui.bg)
            );
        }
    }

    #[test]
    fn note_mark_contrast_on_all_themes() {
        for t in THEMES {
            let ui = &t.ui;
            let m = MarkTone::of(t);
            for (what, c) in [
                ("decide", m.decide),
                ("risk", m.risk),
                ("advice", m.advice),
                ("spelling", m.spelling),
                ("mention", m.mention),
                ("outline", m.outline),
            ] {
                check(t.name, what, contrast(c, ui.bg), MIN_MARK_CONTRAST);
            }
            check(t.name, "decide fill/fg", contrast(ui.fg, m.decide_fill), MIN_DECIDE_TEXT_CONTRAST);
            check(t.name, "risk fill/fg", contrast(ui.fg, m.risk_fill), MIN_DECIDE_TEXT_CONTRAST);
            for decide in [true, false] {
                let kind = MarkKind::Contrast { decide };
                let line = m.color(kind).expect("riga");
                check(t.name, "contrast line", contrast(line, ui.bg), MIN_MARK_CONTRAST);
                assert_eq!(m.fill(kind), None);
            }
            assert_eq!(MarkTone::of(t), m);
        }
        // I colori grezzi non bastavano in più temi: Ayu Light per warn/err, Darcula e Cobalt2.
        let ayu = by_name("Ayu Light");
        assert!(contrast(ayu.ui.warn, ayu.ui.bg) < MIN_MARK_CONTRAST);
        assert!(contrast(MarkTone::of(ayu).decide, ayu.ui.bg) >= MIN_MARK_CONTRAST);
        let darcula = by_name("Darcula");
        assert!(contrast(darcula.ui.err, darcula.ui.bg) < MIN_MARK_CONTRAST);
        let cobalt = by_name("Cobalt2");
        assert!(contrast(cobalt.terminal.ansi[4], cobalt.ui.bg) < MIN_MARK_CONTRAST);
        // Tokyo Night Day: il fondo al 17% porterebbe il testo sotto 4,5, quindi si attenua.
        let day = by_name("Tokyo Night Day");
        assert!(contrast(day.ui.fg, mix(day.ui.bg, day.ui.warn, DECIDE_FILL_PCT as f32 / 100.0)) < MIN_DECIDE_TEXT_CONTRAST);
        assert!(contrast(day.ui.fg, MarkTone::of(day).decide_fill) >= MIN_DECIDE_TEXT_CONTRAST);
    }

    #[test]
    fn mark_kind_follows_group_and_ignores_info_and_ignored() {
        use crate::entity::prompt::review::{Family, Severity};
        use MarkKind::*;
        assert_eq!(MarkKind::for_note(Family::FileRiferimento, Severity::Warning, false), Decide { risk: false });
        assert_eq!(MarkKind::for_note(Family::OperazioneRischiosa, Severity::Warning, false), Decide { risk: true });
        assert_eq!(MarkKind::for_note(Family::Variabile, Severity::Suggestion, false), Variable);
        // I consigli di stile non hanno segno nel testo né nel margine.
        for family in [
            Family::VerbiVaghi,
            Family::RequisitiAttenuati,
            Family::Enfasi,
            Family::Negazioni,
            Family::FormuleAVuoto,
            Family::RichiesteSparse,
        ] {
            assert_eq!(MarkKind::for_note(family, Severity::Suggestion, false), None, "{family:?}");
        }
        // Gli altri consigli tengono i puntini e la lampadina nel margine.
        assert_eq!(MarkKind::for_note(Family::Contraddizioni, Severity::Suggestion, false), Advice);
        assert_eq!(MarkKind::for_note(Family::Link, Severity::Warning, false), Advice);
        assert_eq!(MarkKind::for_note(Family::ContrastoRichieste, Severity::Warning, false), Contrast { decide: true });
        assert_eq!(MarkKind::for_note(Family::ContrastoRichieste, Severity::Suggestion, false), Contrast { decide: false });
        assert_eq!(MarkKind::for_note(Family::ContrastoRichieste, Severity::Info, false), None);
        assert_eq!(MarkKind::for_note(Family::ContrastoRichieste, Severity::Warning, true), None);
        assert_eq!(MarkKind::for_note(Family::RipetizioneRichieste, Severity::Suggestion, false), Advice);
        assert_eq!(MarkKind::for_note(Family::OperazioneRischiosa, Severity::Suggestion, false), Advice);
        assert_eq!(MarkKind::for_note(Family::ParolaSconosciuta, Severity::Suggestion, false), Spelling);
        assert_eq!(MarkKind::for_note(Family::Menzione, Severity::Info, false), Mention);
        assert_eq!(MarkKind::for_note(Family::VerbiVaghi, Severity::Suggestion, true), None);
        assert_eq!(MarkKind::for_note(Family::Variabile, Severity::Info, false), None);
        assert_eq!(MarkKind::for_note(Family::ConnessioneUsata, Severity::Info, false), None);
    }

    #[test]
    fn accent_only_on_focused_pane_with_others_visible() {
        assert!(pane_accent(true, true));
        assert!(!pane_accent(true, false));
        assert!(!pane_accent(false, true));
    }

    /// Il terminale rientrato di `PANE_INSET` resta dentro l'arco dell'angolo del pane: lo
    /// scarto del raggio a 45° è r·(1 − 1/√2).
    #[test]
    fn pane_inset_clears_rounded_corner() {
        let cut = RADIUS_PANE * (1.0 - std::f32::consts::FRAC_1_SQRT_2);
        assert!(PANE_INSET > cut, "{PANE_INSET} <= {cut}");
        // Il bordo e la barretta di stato stanno nel rientro e nell'intestazione; i pulsanti
        // stanno nell'intestazione, sotto la barretta.
        const { assert!(BORDER_W < PANE_INSET && STATE_BAR_H < HEADER_H && STATE_BAR_H + HEADER_BTN_H <= HEADER_H) };
    }

    /// Interruttore 36×18 con pomello da 12 a 3 DIP dai bordi, a sinistra spento e a destra
    /// acceso (come `.interruttore` di mockup.css: left 3 → 21).
    #[test]
    fn switch_knob_positions() {
        let off = switch_knob(100.0, 50.0, false);
        let on = switch_knob(100.0, 50.0, true);
        assert_eq!(off, Rect::new(103.0, 53.0, 12.0, 12.0));
        assert_eq!(on, Rect::new(121.0, 53.0, 12.0, 12.0));
        assert_eq!(on.x + on.w + SWITCH_KNOB_INSET, 100.0 + SWITCH_W);
    }

    /// Barretta della riga selezionata: 2 DIP, rientrata di 5 sopra e sotto; mai negativa.
    #[test]
    fn list_accent_inset() {
        assert_eq!(list_accent(Rect::new(10.0, 20.0, 200.0, 42.0)), Rect::new(10.0, 25.0, 2.0, 32.0));
        assert_eq!(list_accent(Rect::new(0.0, 0.0, 10.0, 6.0)).h, 0.0);
    }

    #[test]
    fn focus_ring_wraps_the_box() {
        let r = focus_ring(Rect::new(10.0, 10.0, 100.0, INPUT_H));
        assert_eq!(r, Rect::new(9.0, 9.0, 102.0, INPUT_H + 2.0));
    }

    /// Pillole alte 28, centrate nel titolo da 48 (10 sopra e sotto), una dopo l'altra a 4 DIP.
    #[test]
    fn pill_tabs_layout() {
        let tabs = pill_tabs(150.0, 100.0, &[50.0, 80.0]);
        assert_eq!(tabs, vec![Rect::new(150.0, 110.0, 74.0, 28.0), Rect::new(228.0, 110.0, 104.0, 28.0)]);
        assert_eq!(center_y(0.0, PANEL_TITLE_H, SETTINGS_TAB_H) * 2.0 + SETTINGS_TAB_H, PANEL_TITLE_H);
        assert!(pill_tabs(0.0, 0.0, &[]).is_empty());
    }

    /// Campi e pulsanti dei pannelli hanno la stessa altezza, che resta quella dei campi di oggi.
    #[test]
    fn panel_controls_share_height() {
        assert_eq!(INPUT_H, BUTTON_H);
        assert_eq!(INPUT_H, 28.0);
        const { assert!(SWITCH_KNOB + 2.0 * SWITCH_KNOB_INSET == SWITCH_H) };
    }

    /// Le etichette di sezione hanno più contrasto di `muted` sulle colonne (`chrome`), in tutti
    /// i temi, e restano distinte dal testo delle righe (`fg`).
    #[test]
    fn section_labels_have_more_contrast() {
        for t in THEMES {
            let ui = &t.ui;
            let o = Tones::of(t);
            assert!(contrast(o.section, o.chrome) > contrast(ui.muted, o.chrome), "{}", t.name);
            assert_ne!(o.section, ui.fg, "{}", t.name);
        }
    }

    /// Altezze della struttura sulla griglia di 4 (righe da 24, sezioni da 32).
    #[test]
    fn structure_heights_follow_study() {
        assert_eq!((STATUS_H, SECTION_H, ROW_H, AGENT_ROW_H, WS_SEL_H, COLUMN_W), (24.0, 32.0, 24.0, 44.0, 36.0, 230.0));
        for h in [STATUS_H, SECTION_H, ROW_H, AGENT_ROW_H, WS_SEL_H, HEADER_H] {
            assert_eq!(h % 4.0, 0.0, "{h}");
        }
        for s in [ROW_INSET, COLUMN_PAD_X, STATUS_PAD_X, WS_SEL_INSET_Y, TAB_INDICATOR_INSET] {
            assert_eq!(s % 2.0, 0.0, "{s}");
        }
    }

    #[test]
    fn rows_are_inset_on_both_sides() {
        assert_eq!(row_rect(0.0, 230.0, 50.0, ROW_H), Rect::new(4.0, 50.0, 222.0, ROW_H));
        assert_eq!(row_rect(10.0, 6.0, 0.0, 22.0).w, 0.0);
        // Il riquadro arrotondato copre il filo `border` (1 DIP) sul lato della colonna.
        const { assert!(ROW_INSET > BORDER_W && ROW_INSET >= RADIUS_CONTROL) };
    }

    /// Selettore del workspace: riquadro rientrato di 6 ai lati e 2 sopra e sotto (36 → 32).
    #[test]
    fn ws_box_inset() {
        assert_eq!(ws_box(Rect::new(0.0, 58.0, 230.0, WS_SEL_H)), Rect::new(4.0, 60.0, 222.0, 32.0));
        assert_eq!(ws_box(Rect::new(0.0, 0.0, 4.0, 2.0)), Rect::new(4.0, 2.0, 0.0, 0.0));
    }

    /// Indicatore in fondo alla tab, sul tratto dritto (rientro ≥ raggio), mai più largo.
    #[test]
    fn tab_indicator_sits_at_bottom() {
        let r = Rect::new(100.0, 4.0, 120.0, 24.0);
        assert_eq!(tab_indicator(r), Rect::new(108.0, 26.0, 104.0, 2.0));
        let narrow = tab_indicator(Rect::new(0.0, 0.0, 16.0, 24.0));
        assert_eq!((narrow.x, narrow.w), (4.0, 8.0));
        const { assert!(TAB_INDICATOR_INSET >= RADIUS_POPUP) };
    }

    #[test]
    fn text_is_centered_in_bars() {
        assert_eq!(text_top(976.0, STATUS_H), 980.0);
        assert_eq!(text_top(0.0, 22.0), 3.0);
    }

    /// Aspetto delle tab: selezione > mouse > background; fondo e testo per ciascuno.
    #[test]
    fn tab_look_states() {
        use TabLook::*;
        assert_eq!(TabLook::of(true, true, true), Active);
        assert_eq!(TabLook::of(false, true, true), Hover);
        assert_eq!(TabLook::of(false, false, true), Background);
        assert_eq!(TabLook::of(false, false, false), Shown);
        let t = by_name("Catppuccin Mocha");
        let o = Tones::of(t);
        assert_eq!((Active.fill(&o), Hover.fill(&o), Shown.fill(&o), Background.fill(&o)), (Some(o.selected), Some(o.hover_chrome), None, None));
        assert_eq!(
            (Active.text(t), Hover.text(t), Shown.text(t), Background.text(t)),
            (t.ui.fg, t.ui.fg, mix(secondary(t), t.ui.fg, SECTION_FG_K), secondary(t))
        );
    }

    /// Il testo secondario si legge su ogni fondo in cui compare, in tutti i temi, e resta
    /// distinto da `fg` (che lo sostituisce solo dove nemmeno lui arriva alla soglia).
    #[test]
    fn secondary_text_is_readable_on_all_themes() {
        for t in THEMES {
            let ui = &t.ui;
            let c = secondary(t);
            for (what, under) in [("bg", ui.bg), ("raised", Tones::of(t).raised), ("surface", ui.surface)] {
                let v = contrast(c, under);
                assert!(v >= MIN_SECONDARY || c == ui.fg, "{}: secondary/{what} {v:.2}", t.name);
            }
            assert!(c != ui.fg || contrast(ui.fg, ui.surface) < MIN_SECONDARY * 1.1, "{}: secondary = fg", t.name);
            assert!(contrast(c, ui.bg) >= contrast(ui.muted, ui.bg) - 1e-9, "{}", t.name);
        }
        // Il valore ricordato è quello del tema chiesto, non dell'ultimo.
        let (a, b) = (by_name("Catppuccin Mocha"), by_name("Catppuccin Latte"));
        assert_eq!((secondary(a), secondary(b), secondary(a)), (secondary(a), secondary(b), secondary(a)));
        assert_ne!(secondary(a), secondary(b));
    }

    /// Colonne e pannelli hanno una sola verticale per titoli, testi e piede.
    #[test]
    fn text_edges_line_up() {
        assert_eq!(PANEL_PAD_COLUMN + LIST_TEXT_X, PANEL_PAD_TITLE);
        assert_eq!(PANEL_PAD_TITLE, PANEL_PAD_CONTENT);
        assert_eq!(TERM_PAD_X, HEADER_PAD_L);
        assert_eq!(COLUMN_TEXT_X - COLUMN_PAD_X - COLUMN_ARROW_W, SP_4);
        assert_eq!(TREE_INDENT % 4.0, 0.0);
    }

    /// Raggi, ombre e velo per tipo di superficie (sezione 5 dello studio).
    #[test]
    fn surfaces_follow_study() {
        assert_eq!((Surface::Popup.radius(), Surface::Tooltip.radius(), Surface::Modal.radius()), (6.0, 4.0, 8.0));
        assert_eq!(Surface::Popup.shadow(), &SHADOW_POPUP);
        assert_eq!(Surface::Tooltip.shadow(), &SHADOW_POPUP);
        assert_eq!(Surface::Modal.shadow(), &SHADOW_MODAL);
        assert!(Surface::Modal.veiled() && !Surface::Popup.veiled() && !Surface::Tooltip.veiled());
    }

    /// Strati del popup sotto (100, 50, 200×80) con raggio 6: dal più largo al più stretto,
    /// allargati e scostati come nella tabella, raggio = raggio + allargamento.
    #[test]
    fn shadow_rects_geometry() {
        let r = Rect::new(100.0, 50.0, 200.0, 80.0);
        let s = shadow_rects(r, 6.0, &SHADOW_POPUP, 1.0);
        assert_eq!(s.len(), 3);
        assert_eq!(s[0], ShadowRect { rect: Rect::new(94.0, 52.0, 212.0, 92.0), radius: 12.0, alpha: 0.05 });
        assert_eq!(s[1], ShadowRect { rect: Rect::new(98.0, 51.0, 204.0, 84.0), radius: 8.0, alpha: 0.10 });
        assert_eq!(s[2], ShadowRect { rect: Rect::new(100.0, 51.0, 200.0, 80.0), radius: 6.0, alpha: 0.20 });
        // Temi chiari: alfa × 0,6.
        let light = shadow_rects(r, 6.0, &SHADOW_POPUP, SHADOW_LIGHT_K);
        assert!((light[2].alpha - 0.12).abs() < 1e-6);
        // Modale: lo strato più largo scende di 16 e si allarga di 10.
        let m = shadow_rects(r, 8.0, &SHADOW_MODAL, 1.0);
        assert_eq!(m[0], ShadowRect { rect: Rect::new(90.0, 56.0, 220.0, 100.0), radius: 18.0, alpha: 0.06 });
    }

    /// Il riquadro dell'ombra contiene il popup e tutti gli strati; sotto si allunga più che sopra.
    #[test]
    fn shadow_bounds_cover_all_layers() {
        let r = Rect::new(100.0, 50.0, 200.0, 80.0);
        assert_eq!(shadow_bounds(r, Surface::Popup), Rect::new(94.0, 50.0, 212.0, 94.0));
        assert_eq!(shadow_bounds(r, Surface::Modal), Rect::new(90.0, 50.0, 220.0, 106.0));
        for s in [Surface::Popup, Surface::Tooltip, Surface::Modal] {
            let b = shadow_bounds(r, s);
            for l in shadow_rects(r, s.radius(), s.shadow(), 1.0) {
                assert!(l.rect.x >= b.x && l.rect.y >= b.y && l.rect.x + l.rect.w <= b.x + b.w && l.rect.y + l.rect.h <= b.y + b.h);
            }
        }
    }

    /// Voce di menu rientrata di 4 per lato; separatore di 1 DIP al centro dei 9, rientrato di 8.
    #[test]
    fn menu_item_and_separator_geometry() {
        assert_eq!(menu_item_box(Rect::new(10.0, 20.0, 160.0, MENU_ITEM_H)), Rect::new(14.0, 20.0, 152.0, 28.0));
        assert_eq!(menu_separator(Rect::new(10.0, 20.0, 160.0, MENU_SEP_H)), Rect::new(18.0, 24.0, 144.0, 1.0));
        assert_eq!(menu_item_box(Rect::new(0.0, 0.0, 4.0, 24.0)).w, 0.0);
        // La voce arrotondata sta dentro gli angoli del menu (raggio 6 ≤ rientro 4 + raggio 4).
        const { assert!(MENU_PAD + RADIUS_CONTROL >= RADIUS_POPUP) };
    }

    /// Pillole in fila: larghe etichetta + 24, distanti 4; la larghezza totale torna con l'ultima.
    #[test]
    fn pill_row_geometry() {
        let rs = pill_row(10.0, 3.0, FORM_PILL_H, &[40.0, 20.0, 30.0]);
        assert_eq!(rs, vec![Rect::new(10.0, 3.0, 64.0, 24.0), Rect::new(78.0, 3.0, 44.0, 24.0), Rect::new(126.0, 3.0, 54.0, 24.0)]);
        let last = rs.last().unwrap();
        assert_eq!(pill_row_w(&[40.0, 20.0, 30.0]), last.x + last.w - 10.0);
        assert_eq!(pill_row_w(&[]), 0.0);
        assert_eq!(pill_tabs(0.0, 100.0, &[10.0])[0], Rect::new(0.0, 110.0, 34.0, SETTINGS_TAB_H));
        // Le pillole del Modulo stanno nella fascia delle schede da 30.
        assert_eq!(center_y(0.0, 30.0, FORM_PILL_H), 3.0);
    }

    /// Filo del divisore centrato nella fascia da 7: 1 DIP fermo, 2 sotto il mouse.
    #[test]
    fn divider_line_is_centered() {
        let band = Rect::new(0.0, 100.0, 300.0, 7.0);
        assert_eq!(divider_line(band, false), Rect::new(0.0, 103.0, 300.0, 1.0));
        assert_eq!(divider_line(band, true), Rect::new(0.0, 102.0, 300.0, 2.0));
    }

    /// Zona del ChevronDown: 26 DIP a destra, mai più larga del campo.
    #[test]
    fn drop_zone_on_the_right() {
        assert_eq!(drop_zone(Rect::new(10.0, 4.0, 100.0, 24.0)), Rect::new(84.0, 4.0, 26.0, 24.0));
        assert_eq!(drop_zone(Rect::new(10.0, 4.0, 20.0, 24.0)), Rect::new(10.0, 4.0, 20.0, 24.0));
    }

    #[test]
    fn shadow_layers_grow() {
        for s in [SHADOW_POPUP, SHADOW_MODAL] {
            assert!(s.windows(2).all(|w| w[1].dy > w[0].dy && w[1].spread > w[0].spread && w[1].alpha < w[0].alpha));
        }
    }
}
