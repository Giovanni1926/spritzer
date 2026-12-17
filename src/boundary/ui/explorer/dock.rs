//! Documenti staccati in finestre a sé («Stacca in una finestra» / «Riattacca»): ogni finestra
//! secondaria ha un gruppo di documenti ([`Group`]) con il suo stato di vista. Per agire su di
//! essa l'[`Explorer`] scambia il gruppo e lo stato con i propri campi
//! ([`Explorer::with_floating`]), come fa con l'altro gruppo del pannello diviso: in quel modo
//! tutto il codice dell'editor (tasti, mouse, disegno, dialoghi) vale anche lì. In modalità
//! finestra il pannello occupa tutta l'area client: niente albero, git, sessioni, grip né
//! explorer del database.
//!
//! L'`App` crea e distrugge le finestre: chiede il documento con [`Explorer::detach_active`]
//! (dopo [`Explorer::take_detach_request`]) e legge con [`Explorer::take_float_ops`] le
//! finestre da chiudere, portare davanti o rinominare.

use super::sql_complete;
use super::sql_table_popup;
use super::{Columns, Doc, Drag, Explorer, Group, editor_info, file_name};
use crate::boundary::platform::window::Window;
use crate::boundary::ui::menu::Menu;
use crate::entity::doc_tabs::TabKey;
use crate::entity::layout::Rect;

/// Larghezza del pulsante «Riattacca» a destra della barra delle tab di una finestra staccata
/// e di quello «Stacca» (solo il segno) nella finestra principale.
pub(super) const REATTACH_W: f32 = 104.0;
pub(super) const DETACH_W: f32 = 26.0;

/// Documento tolto dal pannello principale, da mettere in una finestra nuova
/// ([`Explorer::add_floating`]) o da rimettere a posto ([`Explorer::attach`]).
pub struct Detached {
    group: Group,
    /// Dimensione del pannello da cui viene (DIP): quella proposta per la finestra.
    pub size: (f32, f32),
}

impl Detached {
    /// Titolo della finestra: nome del documento e dell'app.
    pub fn title(&self) -> String {
        group_title(&self.group)
    }
}

/// Cosa l'`App` deve fare sulle finestre secondarie dopo un evento.
#[derive(Clone, Debug, PartialEq)]
pub enum FloatOp {
    /// Il documento è tornato nella finestra principale (o è stato chiuso): la finestra va
    /// distrutta (e il suo render target liberato).
    Destroy(Window),
    /// Il documento chiesto è già aperto lì: portarla davanti.
    Raise(Window),
    /// Titolo cambiato (tab a vista diversa, modificato sì/no).
    Title(Window, String),
}

/// Finestra con un documento staccato: il gruppo e lo stato che l'explorer scambia con i propri
/// campi entrando in modalità finestra (vedi `swap_floating`).
pub(super) struct Floating {
    win: Option<Window>,
    pub(super) group: Group,
    title: String,
    other: Option<Box<Group>>,
    cols: Columns,
    client_w: f32,
    visible: bool,
    focus: bool,
    drag: Drag,
    hover: Option<(f32, f32)>,
    hover_key: u32,
    caret: bool,
    complete: Option<sql_complete::Popup>,
    complete_wait: Option<(crate::entity::text::buffer::Pos, std::sync::Arc<crate::entity::sql_catalog::Catalog>)>,
    table_popup: Option<sql_table_popup::TablePopup>,
    ctrl_link: Option<sql_table_popup::CtrlLink>,
    menu: Option<(Menu, f32, f32)>,
    creating: Option<super::Create>,
    renaming: Option<super::Renaming>,
    tree_focus: bool,
    active_right: bool,
    in_float: bool,
}

impl Floating {
    fn new(win: Option<Window>, group: Group) -> Self {
        let title = group_title(&group);
        Self {
            win,
            group,
            title,
            other: None,
            // Senza finestra (test) un'area fissa; con la finestra si rilegge a ogni ingresso.
            cols: Columns { bottom: 600.0, free_w: Some(800.0), ..Columns::default() },
            client_w: 800.0,
            visible: true,
            focus: true,
            drag: Drag::None,
            hover: None,
            hover_key: 0,
            caret: false,
            complete: None,
            complete_wait: None,
            table_popup: None,
            ctrl_link: None,
            menu: None,
            creating: None,
            renaming: None,
            tree_focus: false,
            active_right: false,
            in_float: true,
        }
    }
}

/// Documento a vista del gruppo (o la sua tab attiva) per il titolo della finestra.
fn group_title(g: &Group) -> String {
    let (name, modified) = if let Some(e) = &g.editor {
        let i = editor_info(e);
        (i.title, i.modified)
    } else if let Some(v) = &g.image {
        (file_name(&v.path), false)
    } else if let Some(v) = &g.diff {
        (file_name(&v.path), false)
    } else {
        (g.tabs.active_key().map(|k| file_name(&k.path)).unwrap_or_default(), false)
    };
    format!("{}{name} — Spritzer", if modified { "● " } else { "" })
}

impl Explorer {
    /// Scambia gruppo e stato della finestra `f` con quelli dell'explorer (due volte = com'era).
    fn swap_floating(&mut self, f: &mut Floating) {
        use std::mem::swap;
        swap(&mut self.editor, &mut f.group.editor);
        swap(&mut self.image, &mut f.group.image);
        swap(&mut self.diff, &mut f.group.diff);
        swap(&mut self.tabs, &mut f.group.tabs);
        swap(&mut self.parked, &mut f.group.parked);
        swap(&mut self.other, &mut f.other);
        swap(&mut self.win, &mut f.win);
        swap(&mut self.cols, &mut f.cols);
        swap(&mut self.client_w, &mut f.client_w);
        swap(&mut self.visible, &mut f.visible);
        swap(&mut self.focus, &mut f.focus);
        swap(&mut self.drag, &mut f.drag);
        swap(&mut self.hover, &mut f.hover);
        swap(&mut self.hover_key, &mut f.hover_key);
        swap(&mut self.caret, &mut f.caret);
        swap(&mut self.complete, &mut f.complete);
        swap(&mut self.complete_wait, &mut f.complete_wait);
        swap(&mut self.table_popup, &mut f.table_popup);
        swap(&mut self.ctrl_link, &mut f.ctrl_link);
        swap(&mut self.menu, &mut f.menu);
        swap(&mut self.creating, &mut f.creating);
        swap(&mut self.renaming, &mut f.renaming);
        swap(&mut self.tree_focus, &mut f.tree_focus);
        swap(&mut self.active_right, &mut f.active_right);
        swap(&mut self.in_float, &mut f.in_float);
    }

    /// Esegue `f` con la finestra staccata `i` al posto del pannello principale, poi rimette
    /// tutto com'era. Senza controlli dopo (vedi [`Explorer::with_floating`]).
    pub(super) fn in_floating<R>(&mut self, i: usize, f: impl FnOnce(&mut Self) -> R) -> Option<R> {
        if i >= self.floats.len() {
            return None;
        }
        let mut fl = self.floats.remove(i);
        if let Some(w) = fl.win {
            let (cw, ch) = w.client_size();
            let k = 96.0 / self.dpi;
            let (cw, ch) = (cw as f32 * k, ch as f32 * k);
            fl.client_w = cw;
            fl.cols = Columns { bottom: ch, free_w: Some(cw), ..Columns::default() };
        }
        self.swap_floating(&mut fl);
        let r = f(self);
        // Il menu chiesto da un documento staccato si aprirebbe nella finestra principale: no.
        self.menu = None;
        self.swap_floating(&mut fl);
        self.floats.insert(i, fl);
        Some(r)
    }

    /// Esegue `f` nella finestra staccata `i` (eventi di quella finestra: tasti, mouse, disegno).
    /// Dopo: «Riattacca» premuto, gruppo rimasto vuoto (finestra da chiudere) e titolo, che
    /// l'`App` legge con [`Explorer::take_float_ops`].
    pub fn with_floating<R>(&mut self, i: usize, f: impl FnOnce(&mut Self) -> R) -> Option<R> {
        let r = self.in_floating(i, |s| {
            let r = f(s);
            s.rekey();
            r
        })?;
        if std::mem::take(&mut self.reattach_req) {
            self.reattach_floating(i);
        }
        self.prune_floating();
        Some(r)
    }

    /// Siamo dentro [`Explorer::with_floating`] (un evento di una finestra staccata è in corso,
    /// per esempio con un dialogo modale aperto).
    pub fn in_floating_mode(&self) -> bool {
        self.in_float
    }

    /// Indice della finestra staccata `win`.
    pub fn floating_index(&self, win: Window) -> Option<usize> {
        self.floats.iter().position(|f| f.win == Some(win))
    }

    /// Finestre staccate aperte.
    pub fn floating_windows(&self) -> Vec<Window> {
        self.floats.iter().filter_map(|f| f.win).collect()
    }

    /// Operazioni sulle finestre staccate chieste dagli ultimi eventi.
    pub fn take_float_ops(&mut self) -> Vec<FloatOp> {
        std::mem::take(&mut self.float_ops)
    }

    /// «Stacca in una finestra» chiesto dal menu o dal pulsante della barra delle tab.
    pub fn take_detach_request(&mut self) -> bool {
        std::mem::take(&mut self.detach_req)
    }

    /// La finestra (principale o staccata in gestione) ha preso il focus: il caret di sistema è
    /// unico per thread, quello creato da un'altra finestra non c'è più.
    pub fn caret_lost(&mut self) {
        self.caret = false;
    }

    /// Focus della tastiera della finestra staccata in gestione (con `with_floating`).
    pub fn set_floating_focus(&mut self, on: bool) {
        if self.in_float {
            self.focus = on;
            if !on {
                self.close_completion();
            }
        }
    }

    /// Il documento a vista può stare in una finestra staccata. No per i fogli `.sql` (barra
    /// SQL, connessione e risultati usano menu) e per i `.http` (il Modulo apre menu): la
    /// finestra staccata non ne ha.
    pub(super) fn can_detach(&self) -> bool {
        self.editor.as_ref().is_none_or(|e| e.sql.is_none() && !e.is_http())
    }

    /// Come [`Explorer::can_detach`] per la tab `i` (anche non a vista).
    pub(super) fn tab_detachable(&self, i: usize) -> bool {
        if self.tabs.active() == Some(i) {
            return self.can_detach();
        }
        let ok = |e: &super::editor::Editor| e.sql.is_none() && !e.is_http();
        let Some(k) = self.tabs.items().get(i) else { return false };
        match self.parked.iter().find(|p| &p.key == k).map(|p| &p.doc) {
            Some(Doc::Editor(e)) => ok(e),
            _ => true,
        }
    }

    /// Toglie dal pannello principale il documento a vista (non si chiude né si salva) e lo
    /// restituisce come gruppo di una tab, per una finestra nuova. Il pannello mostra la tab
    /// vicina; un gruppo del pannello diviso rimasto vuoto si toglie.
    pub fn detach_active(&mut self) -> Option<Detached> {
        if self.in_float || !self.can_detach() {
            return None;
        }
        self.rekey();
        let size = self.panel_rect().map_or((800.0, 600.0), |r| (r.w, r.h));
        let mut d = self.take_active()?;
        if let Doc::Editor(e) = &mut d {
            e.commit_form();
        }
        self.close_completion();
        self.table_popup = None;
        self.ctrl_link = None;
        self.creating = None;
        self.renaming = None;
        self.drag = Drag::None;
        let key = d.key();
        if let Some(i) = self.tabs.active() {
            self.tabs.close(i);
        }
        self.show_tab_active();
        self.normalize_split();
        if !self.editor_open() {
            self.blur();
        }
        let mut group = Group::default();
        group.tabs.open(key);
        match d {
            Doc::Editor(e) => group.editor = Some(*e),
            Doc::Image(v) => group.image = Some(v),
            Doc::Diff(v) => group.diff = Some(v),
        }
        Some(Detached { group, size })
    }

    /// Nuova finestra staccata `win` con il documento `d`.
    pub fn add_floating(&mut self, win: Window, d: Detached) {
        self.floats.push(Floating::new(Some(win), d.group));
    }

    /// Rimette nel pannello principale un documento tolto con [`Explorer::detach_active`] (la
    /// finestra non si è potuta creare).
    pub fn attach(&mut self, d: Detached) {
        self.attach_group(d.group);
    }

    /// Riporta i documenti della finestra staccata `i` nel pannello principale (in fondo alle
    /// tab, a vista quello che lo era, modifiche comprese) e chiede di chiuderla.
    pub fn reattach_floating(&mut self, i: usize) {
        let Some(win) = self.in_floating(i, |s| {
            if let Some(e) = s.editor.as_mut() {
                e.commit_form();
            }
            s.close_completion();
            s.rekey();
            if s.drag != Drag::None {
                s.drag = Drag::None;
                if let Some(w) = s.win {
                    w.release_mouse();
                }
            }
            s.win
        }) else {
            return;
        };
        let f = self.floats.remove(i);
        self.attach_group(f.group);
        if let Some(w) = win {
            self.float_ops.push(FloatOp::Destroy(w));
        }
    }

    /// Riporta tutte le finestre staccate nel pannello principale (prima di salvare le tab del
    /// workspace, cambiarlo o chiudere l'app).
    pub fn reattach_all(&mut self) {
        if self.in_float {
            return;
        }
        while !self.floats.is_empty() {
            self.reattach_floating(0);
        }
    }

    /// Mette le tab del gruppo `g` in fondo a quelle del gruppo attivo del pannello principale e
    /// mostra il suo documento a vista, con la tastiera.
    fn attach_group(&mut self, g: Group) {
        let Group { editor, image, diff, tabs, parked } = g;
        let shown = editor.map(|e| Doc::Editor(Box::new(e))).or(image.map(Doc::Image)).or(diff.map(Doc::Diff));
        self.rekey();
        self.close_completion();
        self.creating = None;
        self.renaming = None;
        self.park_active();
        for k in tabs.items() {
            self.tabs.append(k.clone());
        }
        // Un documento con la stessa tab già aperta qui (non dovrebbe capitare) resta parcheggiato
        // una volta sola: vince quello che torna.
        let keys: Vec<TabKey> = parked.iter().map(|p| p.key.clone()).chain(shown.as_ref().map(Doc::key)).collect();
        self.parked.retain(|p| !keys.contains(&p.key));
        self.parked.extend(parked);
        match shown {
            Some(d) => {
                let k = d.key();
                match self.tabs.position(&k) {
                    Some(j) => {
                        self.tabs.activate(j);
                    }
                    None => {
                        self.tabs.open(k);
                    }
                }
                self.show_doc(d);
            }
            None => self.show_tab_active(),
        }
        self.rekey();
        if !self.visible {
            self.visible = true;
            self.tree.refresh();
        }
        self.focus = true;
        self.drag = Drag::None;
    }

    /// Finestre staccate rimaste senza documenti (chiusi lì o da fuori) da chiudere; titoli da
    /// aggiornare.
    pub(super) fn prune_floating(&mut self) {
        let mut i = 0;
        while i < self.floats.len() {
            if self.floats[i].group.is_empty() {
                let f = self.floats.remove(i);
                if let Some(w) = f.win {
                    self.float_ops.push(FloatOp::Destroy(w));
                }
                continue;
            }
            let f = &mut self.floats[i];
            let title = group_title(&f.group);
            if title != f.title {
                f.title = title.clone();
                if let Some(w) = f.win {
                    self.float_ops.push(FloatOp::Title(w, title));
                }
            }
            i += 1;
        }
    }

    /// Esegue `f` in ogni finestra staccata (operazioni su tutte le tab: rinomina, eliminazione,
    /// conferme), poi toglie quelle rimaste vuote.
    pub(super) fn each_floating(&mut self, mut f: impl FnMut(&mut Self)) {
        if self.in_float {
            return;
        }
        for i in 0..self.floats.len() {
            self.in_floating(i, &mut f);
        }
        self.prune_floating();
    }

    /// Come [`Explorer::each_floating`] per una conferma: si ferma al primo `false`.
    pub(super) fn all_floating(&mut self, mut f: impl FnMut(&mut Self) -> bool) -> bool {
        if self.in_float {
            return true;
        }
        for i in 0..self.floats.len() {
            if self.in_floating(i, &mut f) == Some(false) {
                return false;
            }
        }
        true
    }

    /// Se la tab `k` è in una finestra staccata la porta davanti. true se c'era.
    pub(super) fn raise_floating_with(&mut self, k: &TabKey) -> bool {
        let Some(f) = self.floats.iter().find(|f| f.group.tabs.position(k).is_some()) else { return false };
        if let Some(w) = f.win {
            self.float_ops.push(FloatOp::Raise(w));
        }
        true
    }

    /// Console nelle finestre staccate (titolo, modificata, a vista).
    pub(super) fn floating_consoles(&self) -> Vec<(crate::entity::console::Console, bool, bool)> {
        let mut out = Vec::new();
        for f in &self.floats {
            let shown = f.group.editor.iter().map(|e| (e, true));
            let parked = f.group.parked.iter().filter_map(|p| match &p.doc {
                Doc::Editor(e) => Some((&**e, false)),
                _ => None,
            });
            for (e, vis) in shown.chain(parked) {
                if let Some(c) = e.console {
                    out.push((c, e.modified(), vis));
                }
            }
        }
        out
    }

    /// Porta davanti la finestra staccata che ha la console `c`. true se c'era.
    pub(super) fn raise_floating_console(&mut self, c: crate::entity::console::Console) -> bool {
        let is_c = |e: &super::editor::Editor| e.console == Some(c);
        let Some(f) = self
            .floats
            .iter()
            .find(|f| f.group.editor.as_ref().is_some_and(is_c) || f.group.parked.iter().any(|p| matches!(&p.doc, Doc::Editor(e) if is_c(e))))
        else {
            return false;
        };
        if let Some(w) = f.win {
            self.float_ops.push(FloatOp::Raise(w));
        }
        true
    }

    /// Pulsante della barra delle tab: «Riattacca» nella finestra staccata, «Stacca in una
    /// finestra» (solo il segno) nel pannello principale. `None` senza barra o senza documento.
    pub(super) fn dock_button(&self) -> Option<Rect> {
        let s = self.strip_rect()?;
        self.active_slot_key()?;
        if !self.in_float && !self.can_detach() {
            return None;
        }
        let w = if self.in_float { REATTACH_W } else { DETACH_W };
        // Nel pannello principale il bordo destro ha il grip del ridimensionamento.
        let right = if self.in_float { s.x + s.w - 4.0 } else { s.x + s.w - 10.0 };
        (s.w > w + 120.0).then(|| Rect::new(right - w, s.y + 4.0, w, s.h - 8.0))
    }

    /// Click sul pulsante di [`Explorer::dock_button`].
    pub(super) fn dock_click(&mut self) {
        if self.in_float {
            self.reattach_req = true;
        } else {
            self.detach_req = true;
        }
    }

    /// Disegna il pulsante di [`Explorer::dock_button`]: riquadro con la freccia che esce (↗,
    /// «pop out»; ↙ in finestra staccata) e, nella finestra staccata, la scritta «Riattacca».
    pub(super) fn draw_dock_button(&self, d: &mut crate::boundary::platform::gfx::Draw, t: &crate::entity::theme::Theme) {
        use crate::boundary::platform::gfx::hex;
        let Some(r) = self.dock_button() else { return };
        let hov = self.drag == Drag::None && self.hover.is_some_and(|(x, y)| r.contains(x, y));
        if hov {
            d.fill(r.x, r.y, r.w, r.h, hex(t.surface));
        }
        let col = hex(if hov { t.fg } else { t.muted });
        let (gx, gy) = (r.x + 7.0, r.y + (r.h - 12.0) / 2.0);
        if self.in_float {
            crate::boundary::ui::icons::pop_in(d, gx, gy, 12.0, col);
        } else {
            crate::boundary::ui::icons::pop_out(d, gx, gy, 12.0, col);
        }
        if self.in_float {
            let label = crate::entity::i18n::tr("Riattacca");
            d.ui_text(label, gx + 18.0, r.y + (r.h - 18.0) / 2.0, r.w - 26.0, r.h, col);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::text::buffer::Kind;

    #[test]
    fn i_fogli_sql_non_si_staccano() {
        let dir = std::env::temp_dir().join(format!("spritzer-expl-dock-sql-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let q = dir.join("q.sql");
        std::fs::write(&q, "select 1;\n").unwrap();
        let mut ex = Explorer::new(true, 0.45, crate::entity::theme::by_name("Dracula"));
        ex.tree.set_root(&dir);
        ex.client_w = 1600.0;
        ex.cols = Columns { left: 200.0, tree_w: 200.0, right: 0.0, top: 28.0, bottom: 700.0, tree_top: 100.0, free_w: None };
        ex.open(&q);
        assert!(ex.editor.as_ref().is_some_and(|e| e.sql.is_some()));
        assert!(!ex.can_detach());
        assert!(ex.dock_button().is_none());
        assert!(ex.detach_active().is_none());
        assert_eq!(ex.tabs.len(), 1);
        assert_eq!(ex.document_path(), Some(q));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn stacca_e_riattacca_tiene_le_modifiche() {
        let dir = std::env::temp_dir().join(format!("spritzer-expl-dock-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for f in ["a.txt", "b.txt"] {
            std::fs::write(dir.join(f), "riga 1\nriga 2\n").unwrap();
        }
        let (a, b) = (dir.join("a.txt"), dir.join("b.txt"));
        let mut ex = Explorer::new(true, 0.45, crate::entity::theme::by_name("Dracula"));
        ex.tree.set_root(&dir);
        ex.client_w = 1600.0;
        ex.cols = Columns { left: 200.0, tree_w: 200.0, right: 0.0, top: 28.0, bottom: 700.0, tree_top: 100.0, free_w: None };
        ex.open(&a);
        ex.open(&b);
        ex.editor.as_mut().unwrap().buf.insert("x", Kind::Other);
        // «Stacca in una finestra» dal menu della tab: lo esegue l'App.
        ex.form_menu(super::super::TAB_DETACH_ID + 1);
        assert!(ex.take_detach_request());
        let d = ex.detach_active().unwrap();
        assert_eq!(d.title(), "● b.txt — Spritzer");
        assert_eq!(ex.tabs.len(), 1);
        assert_eq!(ex.document_path(), Some(a.clone()));
        ex.floats.push(Floating::new(None, d.group));
        // Nella finestra il pannello è tutta l'area client; i caratteri vanno all'editor staccato.
        let (panel, path, text) = ex
            .with_floating(0, |s| {
                assert!(s.char_unit('y' as u16));
                (s.full_panel_rect(), s.document_path(), s.editor.as_ref().unwrap().buf.text())
            })
            .unwrap();
        assert_eq!(panel, Some(Rect::new(0.0, 0.0, 800.0, 600.0)));
        assert_eq!(path, Some(b.clone()));
        assert!(text.contains('x') && text.contains('y'));
        // Il pannello principale è rimasto com'era.
        assert_eq!(ex.document_path(), Some(a.clone()));
        assert!(!ex.in_floating_mode());
        // Riaprire dall'albero il file staccato non ne fa un doppione.
        ex.open(&b);
        assert_eq!(ex.tabs.len(), 1);
        assert_eq!(ex.floats.len(), 1);
        // «Riattacca»: torna come tab a vista, con le modifiche.
        ex.with_floating(0, |s| {
            let r = s.dock_button().unwrap();
            s.click(r.x + 4.0, r.y + 4.0);
        });
        assert!(ex.floats.is_empty());
        assert_eq!(ex.tabs.len(), 2);
        assert_eq!(ex.document_path(), Some(b.clone()));
        let e = ex.editor.as_ref().unwrap();
        assert!(e.modified() && e.buf.text().contains('y'));
        // Le tab del workspace comprendono i documenti staccati (tornano nel pannello).
        let d = ex.detach_active().unwrap();
        ex.floats.push(Floating::new(None, d.group));
        assert_eq!(ex.doc_set().docs.len(), 2);
        assert!(ex.floats.is_empty());
        // Chiuso nella finestra l'ultimo documento, la finestra sparisce.
        ex.editor.as_mut().unwrap().save().unwrap();
        let d = ex.detach_active().unwrap();
        ex.floats.push(Floating::new(None, d.group));
        ex.with_floating(0, |s| s.close_active_tab());
        assert!(ex.floats.is_empty());
        assert_eq!(ex.tabs.len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
