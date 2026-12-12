//! Pannello laterale destro: explorer (albero della cartella del pane attivo) e, alla sua
//! sinistra, l'editor di file o l'anteprima Markdown; i terminali restano visibili a sinistra.
//!
//! ```text
//! | sidebar | pane… | editor / anteprima (trascinabile) | explorer (TREE_W) |
//! |         |       |                                   | albero            |
//! |         |       |                                   | sezione git       |
//! ```
//! Senza file aperto il pannello è solo l'explorer. Con il browser di debug aperto l'albero resta
//! sul bordo destro, a destra del browser, e l'editor si apre a comparsa sopra il browser (che
//! viene ritagliato, vedi `browser::set_cover`) invece di stringere i terminali:
//!
//! ```text
//! | sidebar | pane | browser … [editor a comparsa] | explorer |
//! ```
//! L'editor è disegnato da spritzer
//! (`editor.rs`, nessun controllo figlio): quando ha il "focus" i tasti arrivano qui da `app.rs`.
//! La sezione git (`git_section.rs`, agente G) si aggancia in fondo alla colonna explorer:
//! rettangolo in [`Explorer::git_rect`], dati con [`Explorer::set_git`].

mod editor;
pub mod git_section;
mod preview;

use crate::entity::file_tree as tree;

use crate::entity::layout::Rect;
use crate::boundary::platform::gfx::{Draw, hex};
use crate::entity::theme::Theme;
use crate::boundary::ui::header::CursorKind;
use editor::{Btn, Editor, KeyOut};
use git_section::GitView;
use std::path::Path;
use crate::boundary::platform::window::{Answer, MessageKind, Window, mods};

/// Larghezza della colonna explorer (DIP).
pub const TREE_W: f32 = 240.0;
use crate::entity::config::DEFAULT_EDITOR_FRAC;
const PANEL_HEADER_H: f32 = 30.0;
const ROW_H: f32 = 22.0;
const MIN_EDITOR_W: f32 = 320.0;
/// Spazio minimo lasciato ai terminali quando l'editor è aperto.
const MIN_PANES_W: f32 = 240.0;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Drag {
    None,
    /// Selezione col mouse nell'editor.
    Select,
    /// Bordo sinistro del pannello: x del click e larghezza dell'editor in quel momento.
    Resize { x0: f32, w0: f32 },
    /// Pollice di una scrollbar dell'editor: verticale?, scarto dal bordo del pollice.
    Thumb { v: bool, off: f32 },
}

pub struct Explorer {
    pub visible: bool,
    tree: tree::Tree,
    editor: Option<Editor>,
    /// Frazione dello spazio orizzontale (pane + pannello) occupata dall'editor; in config.
    pub editor_frac: f32,
    /// Area dei pane all'ultimo layout (il pannello è alla sua destra fino al bordo finestra).
    area: Rect,
    client_w: f32,
    /// Finestra principale (cattura del mouse, dialoghi, caret), nota dal primo layout.
    win: Option<Window>,
    dpi: f32,
    /// La tastiera va all'editor.
    focus: bool,
    drag: Drag,
    /// Elemento sotto il mouse (per ridisegnare solo quando cambia).
    hover: Option<(f32, f32)>,
    hover_key: u32,
    git: Option<GitView>,
    /// Caret di sistema creato (posiziona la finestra dell'IME e segue gli strumenti di accessibilità).
    caret: bool,
    /// Pannello del browser di debug (DIP) all'ultimo layout, se aperto: l'editor gli si
    /// sovrappone a comparsa.
    browser: Option<Rect>,
}

/// Messaggio modale sulla finestra principale (`Cancel` se non c'è ancora una finestra).
fn message(win: Option<Window>, text: &str, kind: MessageKind) -> Answer {
    win.map_or(Answer::Cancel, |w| w.message(text, kind))
}

impl Explorer {
    pub fn new(visible: bool, editor_frac: f32) -> Self {
        Self {
            visible,
            tree: tree::Tree::default(),
            editor: None,
            editor_frac: if editor_frac > 0.05 && editor_frac < 0.95 { editor_frac } else { DEFAULT_EDITOR_FRAC },
            area: Rect::new(0.0, 0.0, 0.0, 0.0),
            client_w: 0.0,
            win: None,
            dpi: 96.0,
            focus: false,
            drag: Drag::None,
            hover: None,
            hover_key: 0,
            git: None,
            caret: false,
            browser: None,
        }
    }

    /// Larghezza del pannello dato lo spazio orizzontale `avail` per pane + pannello (senza browser:
    /// con il browser aperto conta solo [`Explorer::column_w`], l'editor va a comparsa).
    pub fn width(&self, avail: f32) -> f32 {
        if !self.visible {
            return 0.0;
        }
        TREE_W + self.editor_w(avail)
    }

    /// Larghezza della sola colonna dell'albero (0 se nascosto): con il browser aperto è lo spazio
    /// che l'explorer prende sul bordo destro.
    pub fn column_w(&self) -> f32 {
        if self.visible { TREE_W } else { 0.0 }
    }

    /// Larghezza (DIP) dell'editor a comparsa sopra il browser; 0 se non c'è.
    pub fn cover_w(&self) -> f32 {
        if self.browser.is_none() {
            return 0.0;
        }
        self.editor_rect().map_or(0.0, |r| r.w)
    }

    fn editor_w(&self, avail: f32) -> f32 {
        if self.editor.is_none() {
            return 0.0;
        }
        let max = (avail - TREE_W - MIN_PANES_W).max(MIN_EDITOR_W);
        (avail * self.editor_frac).clamp(MIN_EDITOR_W, max)
    }

    pub fn toggle(&mut self) {
        self.visible = !self.visible;
        if self.visible {
            self.tree.refresh();
        } else {
            self.blur();
        }
    }

    pub fn editor_open(&self) -> bool {
        self.visible && self.editor.is_some()
    }

    /// L'editor ha la tastiera?
    pub fn focus_editor(&self) -> bool {
        self.focus && self.editor_open()
    }

    fn blur(&mut self) {
        self.focus = false;
        if let Some(f) = self.editor.as_mut().and_then(|e| e.find.as_mut()) {
            f.active = false;
        }
    }

    // ---------- geometria ----------

    fn panel(&self) -> Rect {
        if let Some(b) = self.browser {
            // Albero sul bordo destro; l'editor, se aperto, a comparsa sopra il browser.
            let ed = if self.editor.is_some() {
                self.editor_w((self.client_w - self.area.x).max(0.0)).min(b.w).max(0.0)
            } else {
                0.0
            };
            let x = (self.client_w - TREE_W - ed).max(0.0);
            return Rect::new(x, b.y, (self.client_w - x).max(0.0), b.h);
        }
        let x = self.area.x + self.area.w;
        Rect::new(x, self.area.y, (self.client_w - x).max(0.0), self.area.h)
    }

    fn editor_rect(&self) -> Option<Rect> {
        self.editor.as_ref()?;
        let p = self.panel();
        let w = p.w - TREE_W;
        (self.visible && w > 0.0).then(|| Rect::new(p.x, p.y, w, p.h))
    }

    fn tree_col(&self) -> Rect {
        let p = self.panel();
        let w = TREE_W.min(p.w);
        Rect::new(p.x + p.w - w, p.y, w, p.h)
    }

    /// Rettangolo della sezione git in fondo alla colonna explorer (altezza 0 senza repository).
    pub fn git_rect(&self) -> Rect {
        let c = self.tree_col();
        let h = self.git.as_ref().map_or(0.0, |g| g.height(c.h - PANEL_HEADER_H));
        Rect::new(c.x, c.y + c.h - h, c.w, h)
    }

    /// Area delle righe dell'albero.
    fn list_rect(&self) -> Rect {
        let c = self.tree_col();
        let top = c.y + PANEL_HEADER_H;
        Rect::new(c.x, top, c.w, (self.git_rect().y - top).max(0.0))
    }

    /// Bordo trascinabile a sinistra del pannello (solo con l'editor aperto).
    fn grip(&self) -> Option<Rect> {
        let e = self.editor_rect()?;
        Some(Rect::new(e.x - 3.0, e.y, 7.0, e.h))
    }

    fn visible_rows(&self) -> usize {
        (self.list_rect().h / ROW_H).floor().max(1.0) as usize
    }

    /// Da chiamare a ogni relayout: `area` è l'area dei pane già ridotta della larghezza del pannello,
    /// `browser` il pannello del browser di debug se è aperto.
    pub fn layout(&mut self, win: Window, dpi: f32, area: Rect, browser: Option<Rect>) {
        self.browser = browser;
        self.win = Some(win);
        self.dpi = dpi;
        self.area = area;
        self.client_w = win.client_size().0 as f32 * 96.0 / dpi;
    }

    /// Allinea l'albero alla cartella del pane attivo (non rilegge se non è cambiata).
    pub fn sync(&mut self, cwd: &str) {
        if self.visible && !cwd.is_empty() {
            self.tree.set_root(Path::new(cwd));
        }
    }

    /// Stato git della cartella mostrata (dal monitor di `crate::boundary::system::git`); `None` = nessuna sezione.
    pub fn set_git(&mut self, repo: Option<std::sync::Arc<crate::boundary::system::git::RepoStatus>>) {
        // Solo se riguarda la cartella dell'albero; se i file toccati cambiano si rilegge l'albero
        // (i file nuovi compaiono senza premere ⟳).
        if git_section::update(&mut self.git, repo, &self.tree.root) && self.visible {
            self.tree.refresh();
        }
    }

    /// Riga dell'albero sotto il punto.
    fn row_at(&self, x: f32, y: f32) -> Option<usize> {
        let l = self.list_rect();
        if !self.visible || !l.contains(x, y) {
            return None;
        }
        let i = self.tree.scroll + ((y - l.y) / ROW_H).floor() as usize;
        (i < self.tree.entries.len()).then_some(i)
    }

    fn refresh_button(&self) -> Rect {
        let c = self.tree_col();
        Rect::new(c.x + c.w - 30.0, c.y + 4.0, 24.0, 22.0)
    }

    /// Identificativo dell'elemento sotto il punto (cambia → ridisegno per l'effetto hover).
    fn hover_key_at(&self, x: f32, y: f32) -> u32 {
        if !self.visible || !self.panel().contains(x, y) {
            return 0;
        }
        if let Some(i) = self.row_at(x, y) {
            return 10_000 + i as u32;
        }
        if self.refresh_button().contains(x, y) {
            return 2;
        }
        if let (Some(e), Some(r)) = (&self.editor, self.editor_rect()) {
            if let Some(b) = e.button_at(r, x, y) {
                return 100
                    + match b {
                        Btn::Mode(m) => m as u32,
                        Btn::Save => 10,
                        Btn::Close => 11,
                        Btn::FindPrev => 12,
                        Btn::FindNext => 13,
                        Btn::FindClose => 14,
                    };
            }
            let near = |t: Option<Rect>| t.is_some_and(|t| Rect::new(t.x - 4.0, t.y - 4.0, t.w + 8.0, t.h + 8.0).contains(x, y));
            if near(e.geo.vthumb) {
                return 3;
            }
            if near(e.geo.hthumb) {
                return 4;
            }
        }
        1
    }

    /// Cursore del mouse sul punto; `None` fuori dal pannello.
    pub fn cursor_at(&self, x: f32, y: f32) -> Option<CursorKind> {
        if !self.visible {
            return None;
        }
        if matches!(self.drag, Drag::Resize { .. }) || self.grip().is_some_and(|g| g.contains(x, y)) {
            return Some(CursorKind::SizeWE);
        }
        if !self.panel().contains(x, y) {
            return None;
        }
        if let (Some(e), Some(r)) = (&self.editor, self.editor_rect()) && r.contains(x, y) {
            if e.button_at(r, x, y).is_some() {
                return Some(CursorKind::Hand);
            }
            if e.over_text(x, y) || e.over_find_field(x, y) {
                return Some(CursorKind::IBeam);
            }
            return Some(CursorKind::Arrow);
        }
        let git_hit = self.git.as_ref().is_some_and(|g| g.hit(self.git_rect(), x, y).is_some());
        if self.row_at(x, y).is_some() || self.refresh_button().contains(x, y) || git_hit {
            return Some(CursorKind::Hand);
        }
        Some(CursorKind::Arrow)
    }

    // ---------- mouse ----------

    fn capture(&self) {
        if let Some(w) = self.win {
            w.capture_mouse();
        }
    }


    /// Click sinistro. Restituisce true se il punto è del pannello (va poi fatto un relayout).
    pub fn click(&mut self, x: f32, y: f32) -> bool {
        if !self.visible {
            return false;
        }
        if let (Some(g), Some(er)) = (self.grip(), self.editor_rect()) && g.contains(x, y) {
            self.drag = Drag::Resize { x0: x, w0: er.w };
            self.capture();
            return true;
        }
        if !self.panel().contains(x, y) {
            // Click sui terminali: la tastiera torna a loro.
            self.blur();
            return false;
        }
        if let Some(er) = self.editor_rect().filter(|r| r.contains(x, y)) {
            return self.click_editor(er, x, y);
        }
        if self.refresh_button().contains(x, y) {
            self.tree.refresh();
            return true;
        }
        if let Some(i) = self.row_at(x, y) {
            if let Some(path) = self.tree.activate(i) {
                self.open(&path);
            }
            let rows = self.visible_rows();
            self.tree.scroll_by(0, rows);
            return true;
        }
        let gr = self.git_rect();
        if let Some(path) = self.git.as_ref().and_then(|g| g.hit(gr, x, y)) {
            self.open(&path);
        }
        true
    }

    fn click_editor(&mut self, er: Rect, x: f32, y: f32) -> bool {
        let Some(e) = self.editor.as_mut() else { return true };
        if let Some(b) = e.button_at(er, x, y) {
            match b {
                Btn::Save => self.save(),
                Btn::Close => self.close(),
                b => {
                    e.button(b);
                    self.focus = true;
                }
            }
            return true;
        }
        self.focus = true;
        if e.over_find_field(x, y) {
            if let Some(f) = &mut e.find {
                f.active = true;
            }
            return true;
        }
        if let Some(f) = &mut e.find {
            f.active = false;
        }
        if !e.editing() || !e.geo.text.contains(x, y) {
            return true;
        }
        let g = e.geo;
        let right = g.text.x + g.text.w;
        let bottom = g.text.y + g.text.h;
        if x >= right - 12.0 && g.max_y > 0.0 {
            // Scrollbar verticale: sul pollice si trascina, sulla guida salta lì.
            let t = g.vthumb.unwrap_or(editor::zero());
            let off = if y >= t.y && y <= t.y + t.h { y - t.y } else { t.h / 2.0 };
            e.drag_thumb(true, y - off);
            self.drag = Drag::Thumb { v: true, off };
            self.capture();
            return true;
        }
        if y >= bottom - 12.0 && g.max_x > 0.0 && x > g.text.x + g.gutter {
            let t = g.hthumb.unwrap_or(editor::zero());
            let off = if x >= t.x && x <= t.x + t.w { x - t.x } else { t.w / 2.0 };
            e.drag_thumb(false, x - off);
            self.drag = Drag::Thumb { v: false, off };
            self.capture();
            return true;
        }
        let p = e.pos_at(x, y);
        e.buf.goal = None;
        e.buf.move_to(p, mods().shift);
        self.drag = Drag::Select;
        self.capture();
        true
    }

    /// Doppio click: seleziona la parola nell'editor. Restituisce true se il punto è del pannello.
    pub fn double_click(&mut self, x: f32, y: f32) -> bool {
        if !self.visible || !self.panel().contains(x, y) {
            return false;
        }
        if let Some(e) = self.editor.as_mut().filter(|e| e.over_text(x, y)) {
            let p = e.pos_at(x, y);
            e.buf.select_word(p);
            self.focus = true;
        }
        // Il primo click ha già agito (cartella espansa, file aperto).
        true
    }

    /// Movimento del mouse. `Some(true)` = serve un relayout (larghezza cambiata),
    /// `Some(false)` = basta ridisegnare, `None` = niente da fare.
    pub fn mouse_move(&mut self, x: f32, y: f32) -> Option<bool> {
        self.hover = Some((x, y));
        match self.drag {
            Drag::Select => {
                let e = self.editor.as_mut()?;
                let p = e.pos_at(x, y);
                e.buf.move_to(p, true);
                e.ensure_visible();
                Some(false)
            }
            Drag::Thumb { v, off } => {
                let e = self.editor.as_mut()?;
                e.drag_thumb(v, if v { y - off } else { x - off });
                Some(false)
            }
            Drag::Resize { x0, w0 } => {
                let avail = self.client_w - self.area.x;
                if avail <= 0.0 {
                    return None;
                }
                let w = (w0 + x0 - x).max(MIN_EDITOR_W);
                let frac = (w / avail).clamp(0.15, 0.85);
                if (frac - self.editor_frac).abs() < 0.0005 {
                    return None;
                }
                self.editor_frac = frac;
                Some(true)
            }
            Drag::None => {
                let k = self.hover_key_at(x, y);
                if k == self.hover_key {
                    return None;
                }
                self.hover_key = k;
                Some(false)
            }
        }
    }

    /// Il mouse è uscito dalla finestra: toglie gli effetti hover. true = ridisegnare.
    pub fn mouse_leave(&mut self) -> bool {
        self.hover = None;
        std::mem::replace(&mut self.hover_key, 0) != 0
    }

    /// Fine trascinamento. `Some(true)` = larghezza cambiata (salvare la config e relayout).
    pub fn mouse_up(&mut self) -> Option<bool> {
        let d = std::mem::replace(&mut self.drag, Drag::None);
        if d == Drag::None {
            return None;
        }
        if let Some(w) = self.win {
            w.release_mouse();
        }
        Some(matches!(d, Drag::Resize { .. }))
    }

    /// Rotella (coordinate client in DIP). Restituisce true se l'ha gestita.
    pub fn wheel(&mut self, x: f32, y: f32, delta: i32) -> bool {
        if !self.visible || !self.panel().contains(x, y) {
            return false;
        }
        if self.editor_rect().is_some_and(|r| r.contains(x, y)) {
            if let Some(e) = &mut self.editor {
                e.wheel(x, y, delta, mods().shift);
            }
            return true;
        }
        let gr = self.git_rect();
        if gr.contains(x, y) {
            if let Some(g) = &mut self.git {
                g.wheel(gr, delta);
            }
            return true;
        }
        let rows = self.visible_rows();
        self.tree.scroll_by(-(delta as isize) / 40, rows);
        true
    }

    // ---------- tastiera ----------

    /// Tasto (`WM_KEYDOWN`) con l'editor attivo. `None` = non è dell'editor;
    /// `Some(true)` = gestito (scartare il `WM_CHAR`); `Some(false)` = il carattere arriverà
    /// con `WM_CHAR` e va passato a [`Explorer::char_unit`].
    pub fn key(&mut self, vk: u16) -> Option<bool> {
        if !self.focus_editor() {
            return None;
        }
        let e = self.editor.as_mut()?;
        match e.key(vk, mods().ctrl, mods().shift, mods().alt) {
            KeyOut::Pass => None,
            KeyOut::Done => Some(true),
            KeyOut::Char => Some(false),
            KeyOut::Save => {
                self.save();
                Some(true)
            }
            KeyOut::Close => {
                self.close();
                Some(true)
            }
            KeyOut::Blur => {
                self.blur();
                Some(true)
            }
        }
    }

    /// Unità UTF-16 di `WM_CHAR`. Restituisce true se l'ha presa l'editor.
    pub fn char_unit(&mut self, unit: u16) -> bool {
        if !self.focus_editor() {
            return false;
        }
        if let Some(e) = &mut self.editor {
            e.char_unit(unit);
        }
        true
    }

    // ---------- file ----------

    /// Chiede se salvare le modifiche. false = l'utente ha annullato.
    pub fn confirm_discard(&mut self) -> bool {
        let Some(e) = &mut self.editor else { return true };
        if !e.modified() {
            return true;
        }
        let name = e.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let r = message(self.win, &format!("«{name}» è stato modificato.\n\nSalvare le modifiche?"), MessageKind::YesNoCancel);
        if r == Answer::Cancel {
            return false;
        }
        if r == Answer::Yes && let Err(err) = e.save() {
            message(self.win, &err, MessageKind::Error);
            return false;
        }
        true
    }

    fn open(&mut self, path: &Path) {
        if self.editor.as_ref().is_some_and(|e| e.path == path) {
            self.focus = true;
            return;
        }
        if !self.confirm_discard() {
            return;
        }
        match Editor::open(path) {
            Ok(e) => {
                self.editor = Some(e);
                self.focus = true;
            }
            Err(err) => {
                message(self.win, &err, MessageKind::Warning);
            }
        }
    }

    fn close(&mut self) {
        if !self.confirm_discard() {
            return;
        }
        self.editor = None;
        self.blur();
        self.drag = Drag::None;
    }

    fn save(&mut self) {
        let Some(e) = &mut self.editor else { return };
        if let Err(err) = e.save() {
            message(self.win, &err, MessageKind::Error);
        }
    }

    // ---------- disegno ----------

    /// Disegna il pannello: editor/anteprima e colonna explorer con la sezione git.
    pub fn draw(&mut self, d: &mut Draw, t: &'static Theme) {
        if !self.visible {
            self.update_caret();
            return;
        }
        let hover = self.hover;
        let focused = self.focus;
        if let Some(er) = self.editor_rect() {
            if let Some(e) = &mut self.editor {
                e.draw(d, er, t, focused, hover);
            }
            // Bordo sinistro (si evidenzia durante il trascinamento).
            let resizing = matches!(self.drag, Drag::Resize { .. }) || self.grip().is_some_and(|g| hover.is_some_and(|(x, y)| g.contains(x, y)));
            d.fill(er.x, er.y, 1.0, er.h, hex(t.surface));
            if resizing {
                d.fill(er.x - 1.0, er.y, 3.0, er.h, hex(t.accent));
            }
        }
        self.draw_tree(d, t);
        if let Some(g) = &self.git {
            git_section::draw_git_section(d, t, self.git_rect(), g);
        }
        self.update_caret();
    }

    fn draw_tree(&mut self, d: &mut Draw, t: &Theme) {
        let c = self.tree_col();
        let rows = self.visible_rows();
        self.tree.scroll_by(0, rows);
        let hover = self.hover.filter(|&(x, y)| c.contains(x, y) && self.drag == Drag::None);
        d.push_clip(c.x, c.y, c.w, c.h);
        d.fill(c.x, c.y, c.w, c.h, hex(t.mantle));
        d.fill(c.x, c.y, 1.0, c.h, hex(t.surface));
        let root = self.tree.root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| self.tree.root.display().to_string());
        d.ui_text(&format!("FILE · {}", root.to_uppercase()), c.x + 12.0, c.y + 8.0, c.w - 46.0, 20.0, hex(t.muted));
        let rb = self.refresh_button();
        if hover.is_some_and(|(x, y)| rb.contains(x, y)) {
            d.fill(rb.x, rb.y, rb.w, rb.h, hex(t.surface));
        }
        d.ui_text("⟳", rb.x + 6.0, rb.y + 2.0, rb.w, rb.h, hex(t.muted));
        let l = self.list_rect();
        d.push_clip(l.x, l.y, l.w, l.h);
        if let Some(err) = &self.tree.error {
            d.ui_text(err, c.x + 12.0, l.y + 4.0, c.w - 24.0, 20.0, hex(t.muted));
        } else if self.tree.entries.is_empty() {
            d.ui_text("(cartella vuota)", c.x + 12.0, l.y + 4.0, c.w - 24.0, 20.0, hex(t.muted));
        }
        let open = self.editor.as_ref().map(|e| e.path.clone());
        let hovered_row = hover.and_then(|(x, y)| self.row_at(x, y));
        for (row, e) in self.tree.entries.iter().enumerate().skip(self.tree.scroll).take(rows + 1) {
            let y = l.y + (row - self.tree.scroll) as f32 * ROW_H;
            if open.as_ref() == Some(&e.path) {
                d.fill(c.x + 1.0, y, c.w - 1.0, ROW_H, hex(t.surface));
                d.fill(c.x + 1.0, y, 3.0, ROW_H, hex(t.accent));
            } else if hovered_row == Some(row) {
                d.fill(c.x + 1.0, y, c.w - 1.0, ROW_H, hex(t.surface).with_alpha(0.5));
            }
            let x = c.x + 10.0 + e.depth as f32 * 14.0;
            if e.dir {
                d.ui_text(if e.expanded { "▾" } else { "▸" }, x, y + 3.0, 14.0, ROW_H, hex(t.muted));
            }
            let mut name_color = if e.dir { hex(t.fg) } else { hex(t.fg).with_alpha(0.85) };
            // Marcatori git (lettera o pallino a destra) e colore del nome.
            let mut right = c.x + c.w - 8.0;
            if let Some(m) = self.git.as_ref().and_then(|g| g.mark(&e.path, e.dir)) {
                if let Some(col) = git_section::draw_mark(d, t, m, c.x + c.w - 4.0, y, ROW_H) {
                    name_color = col;
                }
                right -= 16.0;
            }
            d.ui_text(&e.name, x + 14.0, y + 3.0, (right - x - 14.0).max(0.0), ROW_H, name_color);
        }
        // Barra di scorrimento sottile.
        let n = self.tree.entries.len();
        if n > rows {
            let track = l.h;
            let h = (track * rows as f32 / n as f32).max(16.0);
            let y = l.y + (track - h) * self.tree.scroll as f32 / (n - rows) as f32;
            d.fill(c.x + c.w - 5.0, y, 3.0, h, hex(t.muted).with_alpha(0.35));
        }
        d.pop_clip();
        d.pop_clip();
    }

    /// Caret di sistema invisibile alla posizione del cursore dell'editor: l'IME apre lì la
    /// finestra di composizione.
    fn update_caret(&mut self) {
        let want = if self.focus_editor() { self.editor.as_ref().and_then(|e| e.caret_point()) } else { None };
        let s = self.dpi / 96.0;
        let Some(win) = self.win else { return };
        if want.is_none() && !self.caret {
            return;
        }
        self.caret = win.set_caret(want.map(|(x, y, h)| ((x * s) as i32, (y * s) as i32, (h * s) as i32)), self.caret);
    }
}
