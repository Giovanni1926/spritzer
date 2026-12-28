//! Agganci fra `App` e le funzioni di ricerca nel workspace (docs/studi/PIANO-RICERCA-E-INDICE.md):
//! Cerca file (`file_finder_glue.rs`), Cerca nei file (`text_finder_glue.rs`), `Ctrl+Click` sui
//! simboli (`symbol_glue.rs`), indice dei workspace (`index_glue.rs`) e la coda delle
//! indicizzazioni (`index_queue_glue.rs`, pannello sopra la barra di stato). `app.rs` chiama solo
//! queste funzioni; ognuna smista ai moduli glue, così il lavoro sui singoli moduli non tocca
//! `app.rs`. Ordine: prima il popup aperto (che cattura input), poi le scorciatoie, poi il resto.

use super::App;
use crate::boundary::platform::gfx::Draw;
use crate::control::input::{CursorKind, MouseButton, Wake};
use crate::entity::keymap::{Action, Chord};
use crate::entity::layout::Rect;
use crate::entity::theme::Theme;

use super::file_finder_glue::FileFinderUi;
use super::symbol_glue::SymbolUi;
use super::text_finder_glue::TextFinderUi;

impl App {
    /// Un popup di ricerca è aperto (copre il resto: niente hover né click sotto).
    pub(super) fn finders_open(&self) -> bool {
        self.ff.popup.is_some() || self.tf.popup.is_some() || self.sym.popup.is_some()
    }

    /// Tasto premuto: popup aperti, poi `find-file`/`find-in-files` (valgono anche con l'editor
    /// attivo, che altrimenti prenderebbe il tasto). `true` = gestito.
    pub(super) fn finders_key_down(&mut self, vk: u16) -> bool {
        if self.ff_key_down(vk) || self.tf_key_down(vk) || self.sym_key_down(vk) || self.iq_key_down(vk) {
            return true;
        }
        if self.prefix {
            return false;
        }
        let m = self.mods;
        let chord = Chord { ctrl: m.ctrl, alt: m.alt, shift: m.shift, win: m.meta, vk };
        match self.keymap.direct(chord) {
            Some(a @ (Action::FindFile | Action::FindInFiles)) => {
                self.run_action(a);
                self.eat_char();
                true
            }
            _ => false,
        }
    }

    /// Tasto rilasciato (doppio `Shift`, `Ctrl` per la sottolineatura dei simboli). `true` = da
    /// ridisegnare.
    pub(super) fn finders_key_up(&mut self, vk: u16) -> bool {
        let opened = self.ff_key_up(vk);
        let ctrl = vk == crate::entity::keys::VK_CONTROL && self.sym_ctrl_changed();
        opened || ctrl
    }

    /// `Ctrl` premuto: sottolineatura dei simboli. `true` = da ridisegnare.
    pub(super) fn finders_ctrl_down(&mut self) -> bool {
        self.sym_ctrl_changed()
    }

    /// Carattere digitato: al popup aperto. `true` = gestito.
    pub(super) fn finders_char(&mut self, c: char) -> bool {
        self.ff_char(c) || self.tf_char(c)
    }

    /// Click: popup aperti, poi `Ctrl+Click` nell'editor. `true` = gestito.
    pub(super) fn finders_mouse_down(&mut self, button: MouseButton, x: f32, y: f32, double: bool) -> bool {
        self.ff_mouse_down(button, x, y, double)
            || self.tf_mouse_down(button, x, y, double)
            || self.sym_mouse_down(button, x, y, double)
            || (button == MouseButton::Left && self.iq_mouse_down(x, y))
    }

    /// Rilascio del tasto sinistro (fine della selezione col mouse nel campo di Cerca).
    /// `true` = gestito (non passa sotto).
    pub(super) fn finders_mouse_up(&mut self) -> bool {
        self.ff_mouse_up()
    }

    /// Movimento del mouse. `true` = gestito (non passa sotto).
    pub(super) fn finders_mouse_move(&mut self, x: f32, y: f32) -> bool {
        self.ff_mouse_move(x, y) || self.tf_mouse_move(x, y) || self.sym_mouse_move(x, y) || self.iq_mouse_move(x, y)
    }

    /// Rotella. `true` = gestita.
    pub(super) fn finders_wheel(&mut self, delta: i32) -> bool {
        self.ff_wheel(delta) || self.tf_wheel(delta) || self.sym_wheel(delta)
    }

    pub(super) fn finders_cursor(&self, x: f32, y: f32) -> Option<CursorKind> {
        self.ff_cursor(x, y).or_else(|| self.tf_cursor(x, y)).or_else(|| self.sym_cursor(x, y)).or_else(|| self.iq_cursor(x, y))
    }

    /// Aree dei popup da scoprire sopra il browser, con il raggio dei loro angoli.
    pub(super) fn finders_cutouts(&self, cuts: &mut Vec<(Rect, f32)>) {
        use crate::entity::style::Surface;
        let (b, modal) = (self.client_dip(), Surface::Modal.radius());
        if let Some(p) = &self.ff.popup {
            cuts.push((p.rect(b), modal));
        }
        if let Some(p) = &self.tf.popup {
            cuts.push((p.rect(b), modal));
        }
        if let Some(p) = &self.sym.popup {
            cuts.push((p.rect(b), Surface::Popup.radius()));
        }
        if let Some(r) = self.iq_rect() {
            cuts.push((r, modal));
        }
    }

    /// Finestra senza fuoco: i popup si chiudono (come il launcher) e le ricerche si fermano.
    pub(super) fn finders_close_all(&mut self) {
        self.ff_close();
        self.tf.popup = None;
        self.tf.handle = None;
        self.sym.popup = None;
        self.sym.handle = None;
    }

    /// Risvegli dei thread dell'indice.
    pub(super) fn finders_wake(&mut self, w: Wake) {
        match w {
            Wake::Index => {
                let badge = self.index_wake();
                let list = self.ff_index_changed();
                let claims = self.prompt_claims_index_news();
                if !badge && !list && !claims {
                    return;
                }
                if claims {
                    self.prompt_analyze_data();
                }
            }
            Wake::Search => {
                self.ff_list_wake();
                self.chat_menu_wake();
                self.chat_clean_wake();
                self.ff_search_wake();
                self.tf_search_wake();
                self.sym_search_wake();
                let refs = self.prompt_refs_arrived();
                let claims = self.prompt_claims_arrived();
                let impact = self.prompt_impact_poll();
                if refs || claims || impact {
                    self.prompt_analyze_data();
                }
            }
            _ => return,
        }
        self.invalidate();
    }
}

/// Disegna i popup aperti (sopra il resto, sotto menu e tooltip).
pub(super) fn draw(d: &mut Draw, t: &Theme, bounds: (f32, f32), ff: &FileFinderUi, tf: &TextFinderUi, sym: &SymbolUi) {
    if let Some(p) = &sym.popup {
        p.draw(d, t, bounds);
    }
    if let Some(p) = &tf.popup {
        p.draw(d, t, bounds);
    }
    if let Some(p) = &ff.popup {
        p.draw(d, t, bounds);
    }
}
