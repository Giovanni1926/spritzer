//! Menu a comparsa disegnato dall'app con Direct2D e i colori del tema.
//!
//! Scelta: overlay disegnato dentro la finestra principale (non una finestra popup).
//! Motivi: un solo render target e un solo ciclo di eventi (nessun focus/capture/attivazione da
//! gestire), DPI e tema identici al resto dell'interfaccia, risultato asincrono semplice
//! (`MenuEvent::Chosen(id)` gestito da `App`). Il menu viene riposizionato per restare nell'area
//! client (si ribalta sopra il punto di apertura o a sinistra del genitore se non ci sta).
//! Il menu non può uscire dalla finestra: accettato in cambio della semplicità. Una lista più
//! alta della finestra scorre (rotella, frecce), con la barra di scorrimento a destra.

use crate::entity::layout::Rect;
use crate::boundary::platform::gfx::{Draw, hex};
use crate::entity::style;
use crate::entity::theme::Theme;
use crate::boundary::ui::icons::Icon;

pub const ITEM_H: f32 = style::MENU_ITEM_H;
pub const SEP_H: f32 = style::MENU_SEP_H;
const PAD_Y: f32 = style::MENU_PAD;
const PAD_X: f32 = 12.0;
const MIN_W: f32 = 150.0;
const SHORTCUT_GAP: f32 = style::MENU_SHORTCUT_GAP;
const ARROW_W: f32 = 16.0;
/// Spazio dell'icona a sinistra dell'etichetta (solo nelle liste che hanno almeno un'icona).
const ICON_W: f32 = 22.0;
const ICON_SIZE: f32 = 16.0;

pub use crate::entity::keys::{VK_DOWN, VK_END, VK_ESCAPE, VK_HOME, VK_LEFT, VK_RETURN, VK_RIGHT, VK_SPACE, VK_UP};

#[derive(Clone, Debug, Default)]
pub struct MenuItem {
    pub label: String,
    /// Scorciatoia mostrata a destra (solo testo).
    pub shortcut: String,
    /// Id restituito quando la voce viene scelta (ignorato per sottomenu e separatori).
    pub id: u32,
    pub enabled: bool,
    pub submenu: Vec<MenuItem>,
    pub separator: bool,
    /// Icona a sinistra dell'etichetta (src/boundary/ui/icons.rs).
    pub icon: Option<Icon>,
    /// Glifo di Segoe Fluent Icons a sinistra dell'etichetta (comandi: `entity::style::glyph`),
    /// 14 DIP nel posto dell'icona.
    pub glyph: Option<char>,
    /// Quadratino a due colori (`0xrrggbb`: sfondo, accento) al posto dell'icona (es. i temi).
    pub swatch: Option<(u32, u32)>,
    /// Titolo di un gruppo di voci: non si sceglie, scritto col colore d'accento.
    pub header: bool,
    /// Larghezze misurate di etichetta e scorciatoia (riempite da `OpenMenu::open`).
    tw: (f32, f32),
}

impl MenuItem {
    pub fn new(id: u32, label: &str) -> Self {
        Self { label: crate::entity::i18n::tr_str(label).to_string(), id, enabled: true, ..Default::default() }
    }
    pub fn shortcut(mut self, s: &str) -> Self {
        self.shortcut = s.into();
        self
    }
    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }
    /// Glifo del comando ([`MenuItem::glyph`]).
    pub fn glyph(mut self, code: char) -> Self {
        self.glyph = Some(code);
        self
    }
    pub fn disabled(mut self) -> Self {
        self.enabled = false;
        self
    }
    pub fn swatch(mut self, bg: u32, accent: u32) -> Self {
        self.swatch = Some((bg, accent));
        self
    }
    /// Titolo di un gruppo (es. «Scuri» / «Chiari»).
    pub fn header(label: &str) -> Self {
        Self { label: crate::entity::i18n::tr_str(label).to_string(), header: true, ..Default::default() }
    }
    pub fn sub(label: &str, items: Vec<MenuItem>) -> Self {
        Self { label: crate::entity::i18n::tr_str(label).to_string(), enabled: true, submenu: items, ..Default::default() }
    }
    pub fn separator() -> Self {
        Self { separator: true, ..Default::default() }
    }
    fn selectable(&self) -> bool {
        !self.separator && !self.header && self.enabled
    }
    fn height(&self) -> f32 {
        if self.separator { SEP_H } else { ITEM_H }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Menu {
    pub items: Vec<MenuItem>,
}

/// Esito di un evento di input sul menu aperto.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuEvent {
    /// Nessun effetto da gestire (eventualmente ridisegnare: vedi `OpenMenu` metodi).
    None,
    /// Chiudere il menu senza scelta.
    Close,
    /// Voce scelta: chiudere il menu ed eseguire il comando.
    Chosen(u32),
}

struct Level {
    /// Indici delle voci-sottomenu da attraversare dalla radice per arrivare a questa lista.
    path: Vec<usize>,
    /// Riquadro visibile (alto al più quanto la finestra).
    rect: Rect,
    sel: Option<usize>,
    /// Scorrimento della lista più alta della finestra (0 = in cima).
    scroll: f32,
    /// Altezza di tutte le voci.
    content_h: f32,
}

impl Level {
    fn new(path: Vec<usize>, rect: Rect, content_h: f32, sel: Option<usize>) -> Self {
        Level { path, rect, sel, scroll: 0.0, content_h }
    }

    fn max_scroll(&self) -> f32 {
        (self.content_h - self.rect.h).max(0.0)
    }
}

/// Menu aperto: stato di navigazione e geometria (coordinate DIP della finestra).
pub struct OpenMenu {
    root: Vec<MenuItem>,
    levels: Vec<Level>,
    bounds: (f32, f32),
    /// Il menu si è aperto in su (ribaltato sopra il punto): lo scostamento di comparsa va
    /// verso il basso (#104).
    opens_up: bool,
}

// ---------- geometria (pura) ----------

/// Dimensione (w, h) di una lista di voci con le larghezze già misurate.
fn list_size(items: &[MenuItem]) -> (f32, f32) {
    let label = items.iter().map(|i| i.tw.0).fold(0.0, f32::max);
    let short = items.iter().map(|i| i.tw.1).fold(0.0, f32::max);
    let has_sub = items.iter().any(|i| !i.submenu.is_empty());
    let mut w = PAD_X * 2.0 + label + icon_w(items);
    if short > 0.0 {
        w += SHORTCUT_GAP + short;
    }
    if has_sub {
        w += ARROW_W;
    }
    (w.max(MIN_W), items.iter().map(MenuItem::height).sum::<f32>() + PAD_Y * 2.0)
}

/// Spazio riservato alle icone nella lista (0 se nessuna voce ne ha).
fn icon_w(items: &[MenuItem]) -> f32 {
    if items.iter().any(|i| i.icon.is_some() || i.glyph.is_some() || i.swatch.is_some()) { ICON_W } else { 0.0 }
}

/// Altezza visibile di una lista alta `h` nella finestra `bounds` (scorre se non ci sta).
fn fit_h(h: f32, bounds: (f32, f32)) -> f32 {
    h.min((bounds.1 - 8.0).max(ITEM_H * 3.0))
}

/// Ordinata (relativa alla cima della lista) della voce `i`.
fn item_top(items: &[MenuItem], i: usize) -> f32 {
    PAD_Y + items[..i].iter().map(MenuItem::height).sum::<f32>()
}

/// Indice della voce alla quota `y` relativa alla cima della lista (separatori e margini: None).
fn item_at(items: &[MenuItem], y: f32) -> Option<usize> {
    let mut top = PAD_Y;
    for (i, it) in items.iter().enumerate() {
        if y >= top && y < top + it.height() {
            return (!it.separator).then_some(i);
        }
        top += it.height();
    }
    None
}

/// Posizione del menu radice di dimensione (w, h) aperto in (ax, ay) dentro `bounds`: sposta a
/// sinistra se sborda a destra, si ribalta sopra il punto se sborda in basso, poi clamp.
pub fn place_root(ax: f32, ay: f32, w: f32, h: f32, bounds: (f32, f32)) -> (f32, f32) {
    let mut x = ax;
    if x + w > bounds.0 {
        x = bounds.0 - w;
    }
    let mut y = ay;
    if y + h > bounds.1 {
        y = ay - h;
    }
    (x.clamp(0.0, (bounds.0 - w).max(0.0)), y.clamp(0.0, (bounds.1 - h).max(0.0)))
}

/// Posizione di un sottomenu: a destra del genitore (leggermente sovrapposto), altrimenti a
/// sinistra; verticalmente allineato alla voce `item_y` (assoluta) e tenuto dentro `bounds`.
pub fn place_sub(parent: Rect, item_y: f32, w: f32, h: f32, bounds: (f32, f32)) -> (f32, f32) {
    let mut x = parent.x + parent.w - 2.0;
    if x + w > bounds.0 {
        x = parent.x - w + 2.0;
    }
    let y = (item_y - PAD_Y).clamp(0.0, (bounds.1 - h).max(0.0));
    (x.clamp(0.0, (bounds.0 - w).max(0.0)), y)
}

fn measure_tree(items: &mut [MenuItem], measure: &dyn Fn(&str) -> f32) {
    for it in items {
        it.tw = (measure(&it.label), if it.shortcut.is_empty() { 0.0 } else { measure(&it.shortcut) });
        measure_tree(&mut it.submenu, measure);
    }
}

fn list_at<'a>(root: &'a [MenuItem], path: &[usize]) -> &'a [MenuItem] {
    let mut cur = root;
    for &i in path {
        cur = &cur[i].submenu;
    }
    cur
}

impl OpenMenu {
    /// Apre `menu` con l'angolo in (ax, ay); `bounds` è l'area client in DIP; `measure` misura
    /// la larghezza di un testo nel font dell'interfaccia.
    pub fn open(menu: Menu, ax: f32, ay: f32, bounds: (f32, f32), measure: &dyn Fn(&str) -> f32) -> Self {
        let mut root = menu.items;
        measure_tree(&mut root, measure);
        let (w, full) = list_size(&root);
        let h = fit_h(full, bounds);
        let (x, y) = place_root(ax, ay, w, h, bounds);
        Self { root, levels: vec![Level::new(vec![], Rect::new(x, y, w, h), full, None)], bounds, opens_up: ay + h > bounds.1 }
    }

    /// Vero se il menu si è aperto in su (ribaltato sopra il punto di apertura).
    pub fn opens_up(&self) -> bool {
        self.opens_up
    }

    /// Evidenzia la voce con id `id` della radice e la porta in vista (es. il valore attuale).
    pub fn highlight(&mut self, id: u32) {
        if let Some(i) = self.root.iter().position(|it| it.selectable() && it.submenu.is_empty() && it.id == id) {
            self.levels.truncate(1);
            self.levels[0].sel = Some(i);
            self.reveal(0);
            // In vista anche qualche voce sopra (il titolo del gruppo).
            let lvl = &mut self.levels[0];
            if lvl.scroll > 0.0 {
                lvl.scroll = (lvl.scroll + lvl.rect.h / 2.0 - ITEM_H).clamp(0.0, lvl.max_scroll());
            }
        }
    }

    /// Id della voce evidenziata nella lista più interna (anteprima mentre ci si sposta).
    pub fn highlighted(&self) -> Option<u32> {
        let k = self.levels.len() - 1;
        let i = self.levels[k].sel?;
        let it = &self.items(k)[i];
        (it.selectable() && it.submenu.is_empty()).then_some(it.id)
    }

    /// Rotella sopra una lista che scorre. `true` se è cambiato qualcosa.
    pub fn wheel(&mut self, x: f32, y: f32, delta: i32) -> bool {
        let Some(k) = self.level_at(x, y) else { return false };
        let lvl = &mut self.levels[k];
        let before = lvl.scroll;
        let step = ITEM_H * 3.0;
        lvl.scroll = (lvl.scroll + if delta > 0 { -step } else { step }).clamp(0.0, lvl.max_scroll());
        if lvl.scroll != before {
            // I sottomenu restano agganciati alla voce di prima: si chiudono.
            self.levels.truncate(k + 1);
            true
        } else {
            false
        }
    }

    /// Scorre la lista `k` fino a mostrare la voce selezionata.
    fn reveal(&mut self, k: usize) {
        let Some(i) = self.levels[k].sel else { return };
        let items = self.items(k);
        // Con la voce anche il titolo del suo gruppo, se sta subito sopra.
        let first = if i > 0 && items[i - 1].header { i - 1 } else { i };
        let top = item_top(items, first);
        let h = item_top(items, i) - top + items[i].height();
        let lvl = &mut self.levels[k];
        if top - PAD_Y < lvl.scroll {
            lvl.scroll = top - PAD_Y;
        } else if top + h + PAD_Y > lvl.scroll + lvl.rect.h {
            lvl.scroll = top + h + PAD_Y - lvl.rect.h;
        }
        lvl.scroll = lvl.scroll.clamp(0.0, lvl.max_scroll());
    }

    /// Rettangoli delle liste aperte (radice e sottomenu), in DIP.
    pub fn rects(&self) -> Vec<Rect> {
        self.levels.iter().map(|l| l.rect).collect()
    }

    fn items(&self, level: usize) -> &[MenuItem] {
        list_at(&self.root, &self.levels[level].path)
    }

    /// Rettangolo della voce `i` del livello `level` (assoluto).
    fn item_rect(&self, level: usize, i: usize) -> Rect {
        let r = self.levels[level].rect;
        let items = self.items(level);
        Rect::new(r.x, r.y + item_top(items, i) - self.levels[level].scroll, r.w, items[i].height())
    }

    /// Livello più profondo che contiene il punto.
    fn level_at(&self, x: f32, y: f32) -> Option<usize> {
        (0..self.levels.len()).rev().find(|&k| self.levels[k].rect.contains(x, y))
    }

    /// Seleziona la voce `i` del livello `k` (chiude i livelli più profondi) e, se è un
    /// sottomenu abilitato, lo apre. `first` seleziona anche la sua prima voce (tastiera).
    fn select(&mut self, k: usize, i: Option<usize>, first: bool) {
        self.levels.truncate(k + 1);
        self.levels[k].sel = i;
        let Some(i) = i else { return };
        let (enabled, has_sub) = {
            let it = &self.items(k)[i];
            (it.enabled, !it.submenu.is_empty())
        };
        if !(enabled && has_sub) {
            return;
        }
        let mut path = self.levels[k].path.clone();
        path.push(i);
        let sub = list_at(&self.root, &path);
        let (w, full) = list_size(sub);
        let h = fit_h(full, self.bounds);
        let item_y = self.item_rect(k, i).y;
        let (x, y) = place_sub(self.levels[k].rect, item_y, w, h, self.bounds);
        let sel = if first { sub.iter().position(MenuItem::selectable) } else { None };
        self.levels.push(Level::new(path, Rect::new(x, y, w, h), full, sel));
    }

    /// Movimento del mouse: evidenzia/apre. Restituisce true se serve ridisegnare.
    pub fn mouse_move(&mut self, x: f32, y: f32) -> bool {
        let Some(k) = self.level_at(x, y) else { return false };
        let i = item_at(self.items(k), y - self.levels[k].rect.y + self.levels[k].scroll);
        let i = i.filter(|&i| self.items(k)[i].enabled);
        let want_sub = i.is_some_and(|i| !self.items(k)[i].submenu.is_empty());
        if self.levels[k].sel == i && want_sub == (self.levels.len() > k + 1) {
            return false;
        }
        // Spostarsi su una voce di un livello più alto chiude i sottomenu.
        self.select(k, i, false);
        true
    }

    /// Click sinistro. Fuori dal menu = chiusura.
    pub fn click(&mut self, x: f32, y: f32) -> MenuEvent {
        let Some(k) = self.level_at(x, y) else { return MenuEvent::Close };
        let Some(i) = item_at(self.items(k), y - self.levels[k].rect.y + self.levels[k].scroll) else { return MenuEvent::None };
        let it = &self.items(k)[i];
        if !it.enabled {
            return MenuEvent::None;
        }
        if !it.submenu.is_empty() {
            self.select(k, Some(i), false);
            return MenuEvent::None;
        }
        MenuEvent::Chosen(it.id)
    }

    /// Tastiera (codici VK). L'evento restituito dice se chiudere o eseguire; il ridisegno è
    /// sempre necessario dopo una chiamata.
    pub fn key(&mut self, vk: u16) -> MenuEvent {
        let k = self.levels.len() - 1;
        match vk {
            VK_ESCAPE => return MenuEvent::Close,
            VK_UP | VK_DOWN | VK_HOME | VK_END => {
                let items = self.items(k);
                let n = items.len();
                if n == 0 {
                    return MenuEvent::None;
                }
                let cur = self.levels[k].sel;
                let next = match vk {
                    VK_HOME => (0..n).find(|&i| items[i].selectable()),
                    VK_END => (0..n).rev().find(|&i| items[i].selectable()),
                    VK_DOWN => {
                        let start = cur.map_or(0, |c| c + 1);
                        (0..n).map(|o| (start + o) % n).find(|&i| items[i].selectable())
                    }
                    _ => {
                        let start = cur.map_or(n - 1, |c| (c + n - 1) % n);
                        (0..n).map(|o| (start + n - o) % n).find(|&i| items[i].selectable())
                    }
                };
                if next.is_some() {
                    // Con la tastiera il sottomenu si apre solo con → o Invio.
                    self.levels[k].sel = next;
                    self.reveal(k);
                }
            }
            VK_RIGHT => {
                if let Some(i) = self.levels[k].sel && self.items(k)[i].enabled && !self.items(k)[i].submenu.is_empty() {
                    self.select(k, Some(i), true);
                }
            }
            VK_LEFT => {
                if k > 0 {
                    self.levels.pop();
                }
            }
            VK_RETURN | VK_SPACE => {
                if let Some(i) = self.levels[k].sel {
                    let it = &self.items(k)[i];
                    if !it.enabled {
                        return MenuEvent::None;
                    }
                    if !it.submenu.is_empty() {
                        self.select(k, Some(i), true);
                    } else {
                        return MenuEvent::Chosen(it.id);
                    }
                }
            }
            _ => {}
        }
        MenuEvent::None
    }

    pub fn draw(&self, d: &mut Draw, t: &Theme) {
        let o = style::tones(t);
        for (k, lvl) in self.levels.iter().enumerate() {
            let r = lvl.rect;
            // Raggio 6, fondo `raised`, bordo `borderStrong`, ombra dei popup (#101).
            super::widgets::surface(d, t, r, style::Surface::Popup);
            let iw = icon_w(self.items(k));
            let scrolls = lvl.content_h > r.h + 0.5;
            if scrolls {
                d.push_clip(r.x, r.y + 1.0, r.w, r.h - 2.0);
            }
            for (i, it) in self.items(k).iter().enumerate() {
                let ir = self.item_rect(k, i);
                if ir.y + ir.h < r.y || ir.y > r.y + r.h {
                    continue;
                }
                if it.header {
                    d.ui_text(&it.label, ir.x + PAD_X, ir.y + 4.0, ir.w - PAD_X * 2.0, ir.h, hex(t.accent));
                    continue;
                }
                if it.separator {
                    let s = style::menu_separator(ir);
                    d.fill(s.x, s.y, s.w, s.h, hex(o.border));
                    continue;
                }
                // Voce sotto il mouse o scelta con le frecce: sfondo in dissolvenza (#104);
                // le voci spente non hanno hover.
                if it.enabled {
                    let b = style::menu_item_box(ir);
                    d.fill_hover(lvl.sel == Some(i), b.x, b.y, b.w, b.h, style::RADIUS_CONTROL, hex(o.hover_raised));
                }
                // Voci spente in `disabled`, scorciatoie e frecce in `muted`.
                let (fg, muted) = if it.enabled { (hex(t.fg), hex(t.muted)) } else { (hex(o.disabled), hex(o.disabled)) };
                if let Some(icon) = &it.icon {
                    let alpha = if it.enabled { 1.0 } else { 0.45 };
                    // Grandezza delle icone delle impostazioni, attorno al centro del posto riservato.
                    let s = ICON_SIZE * d.r.icon_scale();
                    icon.draw(d, t, ir.x + PAD_X - 2.0 + (ICON_SIZE - s) / 2.0, ir.y + (ir.h - s) / 2.0, s, alpha);
                } else if let Some(code) = it.glyph {
                    // Glifo da 14 nel riquadro da 16 dell'icona, con la scala delle icone.
                    let slot = Rect::new(ir.x + PAD_X - 2.0, ir.y, ICON_SIZE, ir.h);
                    super::widgets::icon(d, code, slot, style::glyph::Size::Title, muted);
                } else if let Some((bg, accent)) = it.swatch {
                    // Sfondo del tema con una striscia del suo accento.
                    let (sx, sy, s) = (ir.x + PAD_X - 2.0, ir.y + (ir.h - 14.0) / 2.0, 14.0);
                    d.fill_round(sx, sy, s, s, 3.0, hex(bg));
                    d.fill_round(sx + s * 0.55, sy + 3.0, s * 0.3, s - 6.0, 1.5, hex(accent));
                    d.outline_round(sx, sy, s, s, 3.0, hex(o.border_strong), 1.0);
                }
                d.ui_text(&it.label, ir.x + PAD_X + iw, ir.y + 4.0, ir.w - PAD_X * 2.0 - iw, ir.h, fg);
                if !it.submenu.is_empty() {
                    let slot = Rect::new(ir.x + ir.w - PAD_X - ARROW_W + 4.0, ir.y, ARROW_W - 4.0, ir.h);
                    super::widgets::icon(d, style::glyph::CHEVRON_RIGHT, slot, style::glyph::Size::Header, muted);
                } else if !it.shortcut.is_empty() {
                    let sx = ir.x + ir.w - PAD_X - it.tw.1;
                    d.ui_text(&it.shortcut, sx, ir.y + 4.0, it.tw.1 + 4.0, ir.h, muted);
                }
            }
            if scrolls {
                d.pop_clip();
                let th = (r.h * r.h / lvl.content_h).max(20.0);
                let ty = r.y + (r.h - th) * (lvl.scroll / lvl.max_scroll()).clamp(0.0, 1.0);
                d.fill_round(r.x + r.w - 5.0, ty, 3.0, th, 1.5, hex(o.border_strong));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 7 DIP per carattere.
    fn m(s: &str) -> f32 {
        s.chars().count() as f32 * 7.0
    }

    fn sample() -> Menu {
        Menu {
            items: vec![
                MenuItem::sub("Nuova shell qui", vec![MenuItem::new(10, "PowerShell"), MenuItem::new(11, "Claude Code").disabled(), MenuItem::new(12, "Codex")]),
                MenuItem::new(1, "Nuovo workspace").shortcut("Ctrl+N"),
                MenuItem::separator(),
                MenuItem::new(2, "Chiudi"),
            ],
        }
    }

    #[test]
    fn placement_stays_inside_bounds() {
        let b = (800.0, 600.0);
        assert_eq!(place_root(10.0, 20.0, 150.0, 100.0, b), (10.0, 20.0));
        // Sborda a destra: si sposta a sinistra.
        assert_eq!(place_root(790.0, 20.0, 150.0, 100.0, b), (650.0, 20.0));
        // Sborda in basso: si ribalta sopra il punto.
        assert_eq!(place_root(10.0, 580.0, 150.0, 100.0, b), (10.0, 480.0));
        // Troppo grande per ribaltare: clamp a 0.
        assert_eq!(place_root(10.0, 50.0, 150.0, 700.0, b), (10.0, 0.0));
        // Sottomenu: a destra, poi a sinistra se non ci sta, y dentro i bordi.
        let p = Rect::new(100.0, 100.0, 150.0, 100.0);
        assert_eq!(place_sub(p, 120.0, 150.0, 80.0, b), (248.0, 116.0));
        let p = Rect::new(650.0, 100.0, 150.0, 100.0);
        assert_eq!(place_sub(p, 120.0, 150.0, 80.0, b).0, 502.0);
        assert_eq!(place_sub(p, 590.0, 150.0, 80.0, b).1, 520.0);
    }

    #[test]
    fn hit_test_skips_separators_and_padding() {
        let mut items = sample().items;
        measure_tree(&mut items, &m);
        assert_eq!(item_at(&items, 1.0), None); // margine
        assert_eq!(item_at(&items, PAD_Y + 1.0), Some(0));
        assert_eq!(item_at(&items, PAD_Y + ITEM_H + 1.0), Some(1));
        assert_eq!(item_at(&items, PAD_Y + 2.0 * ITEM_H + 2.0), None); // separatore
        assert_eq!(item_at(&items, PAD_Y + 2.0 * ITEM_H + SEP_H + 1.0), Some(3));
        let (w, h) = list_size(&items);
        assert!(w >= MIN_W);
        assert_eq!(h, PAD_Y * 2.0 + 3.0 * ITEM_H + SEP_H);
        assert_eq!(item_at(&items, h), None);
        // Con un'icona la lista riserva lo spazio dell'icona.
        let mut with_icon = items.clone();
        with_icon[1].icon = Some(Icon::PowerShell);
        assert_eq!((icon_w(&with_icon), icon_w(&items)), (ICON_W, 0.0));
        assert!(list_size(&with_icon).0 >= w);
    }

    #[test]
    fn click_outside_closes_and_item_chooses() {
        let mut o = OpenMenu::open(sample(), 100.0, 100.0, (800.0, 600.0), &m);
        assert_eq!(o.click(5.0, 5.0), MenuEvent::Close);
        let y = 100.0 + PAD_Y + ITEM_H + 5.0;
        assert_eq!(o.click(110.0, y), MenuEvent::Chosen(1));
        // Sul separatore non succede nulla.
        assert_eq!(o.click(110.0, 100.0 + PAD_Y + 2.0 * ITEM_H + 3.0), MenuEvent::None);
    }

    #[test]
    fn hover_opens_submenu_and_disabled_is_not_chosen() {
        let mut o = OpenMenu::open(sample(), 100.0, 100.0, (800.0, 600.0), &m);
        assert!(o.mouse_move(110.0, 100.0 + PAD_Y + 5.0));
        assert_eq!(o.levels.len(), 2);
        assert!(!o.mouse_move(110.0, 100.0 + PAD_Y + 6.0)); // stessa voce: niente da fare
        let sub = o.levels[1].rect;
        // Voce disabilitata del sottomenu (indice 1).
        assert_eq!(o.click(sub.x + 5.0, sub.y + PAD_Y + ITEM_H + 5.0), MenuEvent::None);
        assert_eq!(o.click(sub.x + 5.0, sub.y + PAD_Y + 2.0 * ITEM_H + 5.0), MenuEvent::Chosen(12));
        // Spostarsi su un'altra voce del livello 0 chiude il sottomenu.
        assert!(o.mouse_move(110.0, 100.0 + PAD_Y + ITEM_H + 5.0));
        assert_eq!(o.levels.len(), 1);
    }

    #[test]
    fn long_lists_scroll() {
        let mut items = vec![MenuItem::header("Scuri")];
        items.extend((1..=60).map(|i| MenuItem::new(i, &format!("Tema {i}")).swatch(0x101010, 0xff0000)));
        let mut o = OpenMenu::open(Menu { items }, 10.0, 10.0, (800.0, 400.0), &m);
        let r = o.rects()[0];
        assert!(r.h <= 400.0 && o.levels[0].content_h > r.h);
        // Il titolo non si sceglie; giù parte dalla prima voce.
        assert_eq!(o.click(r.x + 5.0, r.y + PAD_Y + 2.0), MenuEvent::None);
        o.key(VK_END);
        assert_eq!(o.highlighted(), Some(60));
        assert!(o.levels[0].scroll > 0.0, "l'ultima voce è in vista");
        o.key(VK_HOME);
        assert_eq!((o.highlighted(), o.levels[0].scroll), (Some(1), 0.0));
        assert!(o.wheel(r.x + 5.0, r.y + 5.0, -1));
        let s = o.levels[0].scroll;
        // Il click tiene conto dello scorrimento.
        let y = r.y + PAD_Y + ITEM_H * 5.0 + 3.0;
        let expect = ((y - r.y + s - PAD_Y) / ITEM_H).floor() as u32; // voce 0 = titolo
        assert_eq!(o.click(r.x + 5.0, y), MenuEvent::Chosen(expect));
        o.highlight(40);
        assert_eq!(o.highlighted(), Some(40));
    }

    #[test]
    fn keyboard_navigation() {
        let mut o = OpenMenu::open(sample(), 100.0, 100.0, (800.0, 600.0), &m);
        assert_eq!(o.key(VK_DOWN), MenuEvent::None);
        assert_eq!(o.levels[0].sel, Some(0));
        assert_eq!(o.key(VK_RIGHT), MenuEvent::None);
        assert_eq!(o.levels.len(), 2);
        assert_eq!(o.levels[1].sel, Some(0));
        // Salta la voce disabilitata.
        o.key(VK_DOWN);
        assert_eq!(o.levels[1].sel, Some(2));
        assert_eq!(o.key(VK_RETURN), MenuEvent::Chosen(12));
        o.key(VK_LEFT);
        assert_eq!(o.levels.len(), 1);
        // Giù: salta il separatore; ancora giù: riparte dall'alto.
        o.key(VK_DOWN);
        assert_eq!(o.levels[0].sel, Some(1));
        o.key(VK_DOWN);
        assert_eq!(o.levels[0].sel, Some(3));
        o.key(VK_DOWN);
        assert_eq!(o.levels[0].sel, Some(0));
        o.key(VK_UP);
        assert_eq!(o.levels[0].sel, Some(3));
        assert_eq!(o.key(VK_RETURN), MenuEvent::Chosen(2));
        assert_eq!(o.key(VK_ESCAPE), MenuEvent::Close);
    }
}
