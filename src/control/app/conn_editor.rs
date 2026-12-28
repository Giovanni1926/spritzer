//! Impianto comune a tutte le schede del pannello impostazioni: a sinistra un elenco con
//! ricerca (src/boundary/ui/conn_list.rs; nelle schede «SSH» e «SQL» le connessioni per gruppo,
//! con «Nuova», «Duplica», «Elimina»; in «Generali» e «Linux sandbox» le categorie), a destra il
//! modulo della voce scelta (src/boundary/ui/form.rs). Qui sta la parte comune (geometria,
//! tasti, mouse, menu delle scelte, disegno); i contenuti sono nelle schede
//! (src/control/app/general_settings.rs, src/control/app/ssh_settings.rs,
//! src/control/app/sql_settings.rs).
//!
//! ```text
//! ┌ Impostazioni  Generali │ Linux sandbox │ SSH │ SQL ───────────────────────────────┐
//! │ [⌕ Cerca connessioni…  ] │  produzione                                           │
//! │ ⚙ Impostazioni generali  │  utente@db.example.com:22                             │
//! │ CLIENTI                  │  [Apri nel terminale] [Duplica] [Elimina]             │
//! │ ▌produzione              │  GENERALE ───────────────────────────────             │
//! │  utente@db…              │  Nome      [ produzione                  ]            │
//! │ SENZA GRUPPO             │  Gruppo    [ Clienti                   ▾ ]            │
//! │  …                       │  …                                                    │
//! │ [+ Nuova][Duplica][Elim.]│  RIGA DI COMANDO                          [Copia]     │
//! ├──────────────────────────┴───────────────────────────────────────────────────────┤
//! │ suggerimenti dei tasti · nota                                                     │
//! └───────────────────────────────────────────────────────────────────────────────────┘
//! ```
//!
//! Le modifiche passano in due tempi: il modulo chiama `apply`, che qui controlla soltanto
//! (`conn_validate`, es. nome già usato) e mette da parte il valore; finito l'evento lo si
//! applica davvero (`conn_apply`), così il modulo e l'`App` non si prestano a vicenda.

use super::{App, MenuCtx, SETTINGS_PAGE_GENERAL, SETTINGS_PAGE_SANDBOX, SETTINGS_PAGE_SQL, SETTINGS_PAGE_SSH, SETTINGS_PAGE_WORKSPACE};
use crate::boundary::platform::clipboard;
use crate::boundary::platform::gfx::{Draw, hex};
use crate::boundary::ui::conn_list::{self, ListAct, ListLayout, ListState, Row};
use crate::boundary::ui::form::{self, Act, FormState, Id, Item, Kind, Layout, Part};
use crate::boundary::ui::header::CursorKind;
use crate::boundary::ui::menu::{Menu, MenuItem};
use crate::boundary::ui::widgets;
use crate::entity::chrome;
use crate::entity::style;
use crate::entity::guide::{self, HELP_BUTTON_ID, Topic};
use crate::entity::i18n::{self, fill, tr};
use crate::entity::layout::Rect;
use crate::entity::theme::Theme;

/// Scheda del pannello impostazioni.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Page {
    General,
    Sandbox,
    Ssh,
    Sql,
    /// Impostazioni del workspace (src/control/app/ws_settings.rs), aperte dall'ingranaggio.
    Workspace,
}

impl Page {
    /// Schede «Generali» e «Linux sandbox» (src/control/app/general_settings.rs).
    pub(super) fn general(self) -> bool {
        matches!(self, Page::General | Page::Sandbox)
    }

    /// Scheda di connessioni (elenco con «Nuova», «Duplica», «Elimina»).
    pub(super) fn conns(self) -> bool {
        matches!(self, Page::Ssh | Page::Sql)
    }
}

/// Voce dell'elenco: le impostazioni generali, una connessione salvata, un'altra voce della
/// scheda (host di `~/.ssh/config`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Sel {
    General,
    Conn(usize),
    Other(usize),
}

const OTHER: usize = 1_000_000;

impl Sel {
    pub(super) fn key(self) -> usize {
        match self {
            Sel::General => 0,
            Sel::Conn(i) => 1 + i,
            Sel::Other(j) => OTHER + j,
        }
    }

    pub(super) fn of(key: usize) -> Sel {
        match key {
            0 => Sel::General,
            k if k >= OTHER => Sel::Other(k - OTHER),
            k => Sel::Conn(k - 1),
        }
    }
}

/// Valore della voce di menu «Nuovo gruppo…»: il campo passa in modifica, vuoto.
pub(super) const NEW_VALUE: &str = "\u{1}nuovo";

// Pulsanti del pannello di selezione multipla.
const B_MULTI_DUP: Id = 950;
const B_MULTI_DEL: Id = 951;
const B_MULTI_CLEAR: Id = 952;

/// Stato comune delle schede.
pub(super) struct ConnUi {
    pub(super) list: ListState,
    pub(super) form: FormState,
    /// La tastiera è nel modulo (altrimenti nell'elenco).
    pub(super) in_form: bool,
    /// Menu delle scelte aperto: campo e voci (etichetta, valore).
    menu: Option<(Id, Vec<(String, String)>)>,
    /// La scheda è già stata aperta (la prima volta si seleziona la prima connessione).
    pub(super) opened: bool,
}

impl Default for ConnUi {
    /// Elenco di connessioni: si aggiungono, duplicano, eliminano.
    fn default() -> Self {
        ConnUi { list: ListState::editable(), form: FormState::default(), in_form: false, menu: None, opened: false }
    }
}

impl ConnUi {
    /// Elenco fisso (le categorie delle impostazioni generali).
    pub(super) fn fixed() -> Self {
        ConnUi { list: ListState::default(), ..Self::default() }
    }

    /// Campo del menu delle scelte aperto.
    pub(super) fn menu_field(&self) -> Option<Id> {
        self.menu.as_ref().map(|(id, _)| *id)
    }

    pub(super) fn sel(&self) -> Sel {
        Sel::of(self.list.sel)
    }
}

/// Tutto quello che serve per disegnare la scheda (calcolato prima del frame).
pub(super) struct ConnView {
    rows: Vec<Row>,
    list_lay: ListLayout,
    list: ListState,
    items: Vec<Item>,
    form_lay: Layout,
    form: FormState,
    in_form: bool,
    can_edit: bool,
    sep: Rect,
    footer: Rect,
    hint: &'static str,
    note: &'static str,
    /// Segnaposto della ricerca e scritta dell'elenco vuoto.
    texts: (&'static str, &'static str),
    /// Schermata vuota dell'elenco (SQL senza connessioni).
    empty: Option<conn_list::Empty>,
}

/// Aree della scheda nel pannello `r`: elenco, modulo, piè di pagina.
/// Sotto il titolo da 48 e sopra il piede da 48 (src/entity/style.rs): elenco dal bordo sinistro
/// (rientra di 12 da sé), filo `border` verticale, modulo fino al bordo destro; il piede ha il
/// testo a 20 DIP dai bordi.
fn areas(r: Rect) -> (Rect, Rect, Rect) {
    let top = r.y + style::PANEL_TITLE_H;
    let bottom = r.y + r.h - style::PANEL_FOOTER_H;
    let lw = (r.w * 0.3).clamp(200.0, 290.0) + 2.0 * style::PANEL_PAD_COLUMN;
    let list = Rect::new(r.x, top, lw, bottom - top);
    let form = Rect::new(r.x + lw + 1.0, top, (r.w - lw - 2.0).max(0.0), bottom - top);
    let pad = style::PANEL_PAD_TITLE;
    (list, form, Rect::new(r.x + pad, bottom + 6.0, (r.w - 2.0 * pad).max(0.0), 36.0))
}

impl App {
    /// Scheda aperta, se è una delle due con l'editor delle connessioni.
    pub(super) fn conn_page(&self) -> Option<Page> {
        match self.settings_page {
            _ if self.settings.is_none() => None,
            SETTINGS_PAGE_GENERAL => Some(Page::General),
            SETTINGS_PAGE_SANDBOX => Some(Page::Sandbox),
            SETTINGS_PAGE_SSH => Some(Page::Ssh),
            SETTINGS_PAGE_SQL => Some(Page::Sql),
            SETTINGS_PAGE_WORKSPACE => Some(Page::Workspace),
            _ => None,
        }
    }

    pub(super) fn conn_in_form(&self, p: Page) -> bool {
        self.cui(p).in_form
    }

    pub(super) fn cui(&self, p: Page) -> &ConnUi {
        match p {
            Page::General => &self.general_ui.general,
            Page::Sandbox => &self.general_ui.sandbox,
            Page::Ssh => &self.ssh_ui.ui,
            Page::Sql => &self.sql_ui.ui,
            Page::Workspace => &self.ws_ui.ui,
        }
    }

    pub(super) fn cui_mut(&mut self, p: Page) -> &mut ConnUi {
        match p {
            Page::General => &mut self.general_ui.general,
            Page::Sandbox => &mut self.general_ui.sandbox,
            Page::Ssh => &mut self.ssh_ui.ui,
            Page::Sql => &mut self.sql_ui.ui,
            Page::Workspace => &mut self.ws_ui.ui,
        }
    }

    // ---------- contenuti delle schede ----------

    fn conn_rows(&self, p: Page) -> Vec<Row> {
        match p {
            Page::General | Page::Sandbox => self.general_rows(p),
            Page::Ssh => self.ssh_rows(),
            Page::Sql => self.sql_rows(),
            Page::Workspace => self.ws_settings_rows(),
        }
    }

    fn conn_items(&self, p: Page) -> Vec<Item> {
        if p.conns() && self.cui(p).list.selected.len() > 1 {
            return self.conn_multi_items(p);
        }
        let mut items = match p {
            Page::General | Page::Sandbox => self.general_items(p),
            Page::Ssh => self.ssh_items(),
            Page::Sql => self.sql_items(),
            Page::Workspace => self.ws_settings_items(),
        };
        // Icona «?» nel titolo se la scheda o la categoria ha una guida sul sito.
        if self.conn_topic(p).is_some() && matches!(items.first(), Some(Item::Title { .. })) {
            items.insert(1, Item::Help { id: HELP_BUTTON_ID });
        }
        items
    }

    /// Pannello di riepilogo a destra quando sono selezionate più connessioni contemporaneamente.
    fn conn_multi_items(&self, p: Page) -> Vec<Item> {
        let mut indices: Vec<usize> = self.cui(p).list.selected.iter().filter_map(|&k| match Sel::of(k) {
            Sel::Conn(i) => Some(i),
            _ => None,
        }).collect();
        indices.sort_unstable();
        indices.dedup();
        let names: Vec<String> = indices
            .iter()
            .filter_map(|&i| match p {
                Page::Ssh => self.config.ssh.connections.get(i).map(|c| c.name.clone()),
                Page::Sql => self.config.sql.connections.get(i).map(|c| c.name.clone()),
                _ => None,
            })
            .collect();
        let n = names.len();
        vec![
            Item::Title {
                text: fill("{} connessioni selezionate", &[&n.to_string()]),
                sub: tr("Duplica o elimina tutte le connessioni selezionate in un colpo solo").to_string(),
                swatch: None,
            },
            Item::Buttons(vec![
                form::Button::new(B_MULTI_DUP, "Duplica selezionate", form::Style::Primary),
                form::Button::new(B_MULTI_DEL, "Elimina selezionate", form::Style::Danger),
                form::Button::new(B_MULTI_CLEAR, "Deseleziona tutte", form::Style::Normal),
            ]),
            Item::Section("Connessioni incluse".into()),
            Item::Note { text: names.join("\n"), tone: form::Tone::Muted, copy: None },
        ]
    }

    /// Indici delle connessioni su cui operare (selezione multipla o singola).
    fn conn_target_indices(&self, p: Page) -> Vec<usize> {
        let mut indices: Vec<usize> = self
            .cui(p)
            .list
            .multi_keys()
            .into_iter()
            .filter_map(|k| match Sel::of(k) {
                Sel::Conn(i) => Some(i),
                _ => None,
            })
            .collect();
        indices.sort_unstable();
        indices.dedup();
        indices
    }

    /// Guida del sito della scheda (o della categoria scelta), se c'è.
    pub(super) fn conn_topic(&self, p: Page) -> Option<Topic> {
        match p {
            Page::General => self.general_topic(p),
            Page::Sandbox => Some(Topic::Sandbox),
            Page::Ssh => Some(Topic::Ssh),
            Page::Sql => Some(Topic::Sql),
            Page::Workspace => None,
        }
    }

    /// Rettangolo dell'icona «?» del modulo (DIP) se la scheda aperta la mostra.
    pub(super) fn conn_help_rect(&self, p: Page) -> Option<Rect> {
        self.conn_layouts(p).3.rect(Part::Button(HELP_BUTTON_ID))
    }

    /// Controllo prima di accettare un valore (nome già usato e simili).
    fn conn_validate(&self, p: Page, id: Id, v: &str) -> Result<(), String> {
        match p {
            Page::General | Page::Sandbox | Page::Workspace => Ok(()),
            Page::Ssh => self.ssh_validate(id, v),
            Page::Sql => self.sql_validate(id, v),
        }
    }

    fn conn_apply(&mut self, p: Page, id: Id, v: &str) {
        match p {
            Page::General | Page::Sandbox => self.general_apply(id, v),
            Page::Ssh => self.ssh_apply(id, v),
            Page::Sql => self.sql_apply(id, v),
            Page::Workspace => self.ws_settings_apply(id, v),
        }
    }

    /// Voci (etichetta, valore) del menu di un campo con ▾.
    fn conn_choices(&self, p: Page, id: Id) -> Vec<(String, String)> {
        match p {
            Page::General | Page::Sandbox => self.general_choices(id),
            Page::Ssh => self.ssh_choices(id),
            Page::Sql => self.sql_choices(id),
            Page::Workspace => self.ws_settings_choices(id),
        }
    }

    fn conn_button(&mut self, p: Page, id: Id) {
        if id == HELP_BUTTON_ID {
            if let Some(t) = self.conn_topic(p) {
                crate::boundary::platform::browser::open_external(&guide::topic_url(i18n::lang(), t));
            }
            return;
        }
        if id == B_MULTI_DUP {
            self.conn_list_cmd(p, ListAct::Duplicate);
            return;
        }
        if id == B_MULTI_DEL {
            let sel = self.cui(p).list.sel;
            self.conn_list_cmd(p, ListAct::Delete(sel));
            return;
        }
        if id == B_MULTI_CLEAR {
            self.cui_mut(p).list.clear_multi();
            self.invalidate();
            return;
        }
        if self.transfer_button(p, id) {
            return;
        }
        match p {
            Page::General => self.general_button(id),
            Page::Sandbox | Page::Workspace => {}
            Page::Ssh => self.ssh_button(id),
            Page::Sql => self.sql_button(id),
        }
    }

    /// Una voce diversa diventa quella selezionata.
    pub(super) fn conn_select(&mut self, p: Page, sel: Sel) {
        let ui = self.cui_mut(p);
        ui.list.sel = sel.key();
        ui.form.reset();
        if p == Page::Sql {
            self.sql_selected();
        } else if p == Page::Ssh {
            self.ssh_selected();
        }
        if p.general() {
            self.general_open_for_search(p);
            self.integrations_refresh(p);
        }
    }

    /// «Nuova», «Duplica», «Elimina» dell'elenco (anche su selezione multipla).
    fn conn_list_cmd(&mut self, p: Page, act: ListAct) {
        match (p, act) {
            (Page::Ssh, ListAct::Add) => self.ssh_add(),
            (Page::Sql, ListAct::Add) => self.sql_add(None),
            (Page::Sql, ListAct::OpenSqlite) => self.sql_open_sqlite_file(),
            (Page::Ssh, ListAct::Duplicate) => {
                let idxs = self.conn_target_indices(p);
                if idxs.len() > 1 {
                    self.ssh_duplicate_many(&idxs);
                } else {
                    self.ssh_duplicate();
                }
            }
            (Page::Sql, ListAct::Duplicate) => {
                let idxs = self.conn_target_indices(p);
                if idxs.len() > 1 {
                    self.sql_duplicate_many(&idxs);
                } else {
                    self.sql_duplicate();
                }
            }
            (Page::Ssh | Page::Sql, ListAct::Delete(k)) => {
                let idxs = self.conn_target_indices(p);
                if idxs.len() > 1 {
                    if p == Page::Ssh { self.ssh_delete_many(&idxs) } else { self.sql_delete_many(&idxs) }
                } else if let Some(&i) = idxs.first() {
                    if p == Page::Ssh { self.ssh_delete(i) } else { self.sql_delete(i) }
                } else if let Sel::Conn(i) = Sel::of(k) {
                    if p == Page::Ssh { self.ssh_delete(i) } else { self.sql_delete(i) }
                }
            }
            _ => {}
        }
    }

    /// Dopo «Nuova» o «Duplica»: il fuoco va al nome della connessione, tutto selezionato.
    pub(super) fn conn_edit_new(&mut self, p: Page, i: usize) {
        self.conn_select(p, Sel::Conn(i));
        let items = self.conn_items(p);
        let ui = self.cui_mut(p);
        ui.in_form = true;
        ui.list.search = Default::default();
        ui.form.focus_first(&items);
        self.conn_reveal(p);
    }

    // ---------- geometria ----------

    /// Schermata vuota della scheda «SQL» quando non c'è ancora nessuna connessione.
    fn conn_empty(&self, p: Page) -> Option<conn_list::Empty> {
        if p != Page::Sql || !self.config.sql.connections.is_empty() || !self.cui(p).list.search.text.trim().is_empty() {
            return None;
        }
        Some(conn_list::Empty {
            text: tr("Interroga i tuoi database dall'editor: Oracle, SQL Server, SQLite, ODBC.").to_string(),
            actions: vec![
                (tr("Aggiungi connessione").to_string(), conn_list::Part::Add),
                (tr("Apri un file SQLite").to_string(), conn_list::Part::OpenSqlite),
            ],
        })
    }

    fn conn_layouts(&self, p: Page) -> (Vec<Row>, ListLayout, Vec<Item>, Layout) {
        let (lr, fr, _) = areas(self.settings_rect());
        let r = &self.renderer;
        let measure = |s: &str| r.ui_text_width(s);
        let rows = self.conn_rows(p);
        let ui = self.cui(p);
        let empty = self.conn_empty(p);
        let list_lay = conn_list::layout(&rows, lr, ui.list.scroll, p.conns(), empty.as_ref(), &measure);
        let items = self.conn_items(p);
        let form_lay = form::layout(&items, fr, ui.form.scroll, &measure);
        (rows, list_lay, items, form_lay)
    }

    /// Scorre elenco e modulo fino alla voce selezionata e al campo col fuoco.
    fn conn_reveal(&mut self, p: Page) {
        let (rows, list_lay, _, form_lay) = self.conn_layouts(p);
        let ui = self.cui_mut(p);
        ui.list.reveal(&rows, &list_lay);
        ui.form.reveal(&form_lay);
    }

    /// Se la ricerca nasconde la voce selezionata, si seleziona la prima trovata.
    fn conn_follow_filter(&mut self, p: Page) {
        let rows = self.conn_rows(p);
        let sel = self.cui(p).list.sel;
        let keys: Vec<usize> = rows
            .iter()
            .filter_map(|r| match r {
                Row::Item { key, .. } => Some(*key),
                Row::Header(_) => None,
            })
            .collect();
        if !keys.contains(&sel)
            && let Some(&k) = keys.first()
        {
            self.conn_select(p, Sel::of(k));
        }
        self.cui_mut(p).list.scroll = 0.0;
        if p.general() {
            self.general_open_for_search(p);
        }
        self.conn_reveal(p);
    }

    // ---------- eventi ----------

    /// Esegue un'operazione del modulo con `apply` in due tempi (vedi il commento del modulo).
    fn conn_form_op(&mut self, p: Page, op: impl FnOnce(&mut FormState, &[Item], &Layout, &mut form::Apply, &dyn Fn(&str) -> f32) -> Act) -> Act {
        // Impaginazione prima di prendere lo stato: usa lo scorrimento del modulo (preso, sarebbe 0
        // e il click cadrebbe su un altro campo).
        let (_, _, items, lay) = self.conn_layouts(p);
        let mut st = std::mem::take(&mut self.cui_mut(p).form);
        let mut pending: Vec<(Id, String)> = Vec::new();
        let act = {
            let me = &*self;
            let measure = |s: &str| me.renderer.ui_text_width(s);
            let mut apply = |id: Id, v: &str| -> Result<(), String> {
                me.conn_validate(p, id, v)?;
                pending.push((id, v.to_string()));
                Ok(())
            };
            op(&mut st, &items, &lay, &mut apply, &measure)
        };
        self.cui_mut(p).form = st;
        for (id, v) in pending {
            self.conn_apply(p, id, &v);
        }
        act
    }

    /// Esito di un evento del modulo.
    fn conn_act(&mut self, p: Page, act: Act) {
        match act {
            Act::None | Act::Char => {}
            Act::Leave => {
                self.conn_blur(p);
            }
            Act::Cycle(id, delta) if p.general() => self.general_cycle(id, delta),
            Act::Drop(id) if p.general() && self.general_choices(id).is_empty() => self.general_cycle(id, 1),
            Act::Cycle(id, delta) => {
                let items = self.conn_items(p);
                let cur = form::field(&items, id).map(|f| f.value.clone()).unwrap_or_default();
                let values: Vec<String> = self.conn_choices(p, id).into_iter().map(|(_, v)| v).filter(|v| v != NEW_VALUE).collect();
                if let Some(v) = form::cycle_value(&values, &cur, delta).cloned() {
                    self.conn_apply(p, id, &v);
                }
            }
            Act::Drop(id) => self.conn_open_menu(p, id),
            Act::Button(id) => {
                // «Copia» di note e anteprime: il testo è già nel modulo.
                let items = self.conn_items(p);
                let copy = items.iter().find_map(|it| match it {
                    Item::Preview { text, copy, .. } if *copy == id => Some(text.clone()),
                    Item::Note { text, copy: Some(c), .. } if *c == id => Some(text.clone()),
                    _ => None,
                });
                match copy {
                    Some(text) => {
                        clipboard::set_text(&text);
                        self.status_msg = tr("Copiato negli appunti.").to_string();
                    }
                    None => self.conn_button(p, id),
                }
            }
        }
        self.conn_reveal(p);
        self.invalidate();
    }

    /// Il fuoco lascia il modulo (torna all'elenco): conferma il campo valido, scarta l'altro.
    pub(super) fn conn_blur(&mut self, p: Page) {
        if self.cui(p).form.editing() {
            self.conn_form_op(p, |st, items, _, apply, _| {
                st.blur(items, apply);
                Act::None
            });
        }
        self.cui_mut(p).in_form = false;
    }

    /// Prima di cambiare scheda o chiudere il pannello.
    pub(super) fn conn_leave(&mut self) {
        if let Some(p) = self.conn_page() {
            self.conn_blur(p);
        }
        self.settings_hover_reset();
    }

    /// Tasto con la scheda aperta. `true` se il tasto scriverà un carattere (non va scartato).
    pub(super) fn conn_key(&mut self, p: Page, vk: u16) -> bool {
        let m = self.mods;
        if self.cui(p).in_form {
            let act = self.conn_form_op(p, |st, items, _, apply, _| st.key(items, vk, m.ctrl, m.shift, m.alt, apply));
            self.conn_act(p, act);
            return act == Act::Char;
        }
        let rows = self.conn_rows(p);
        let before = self.cui(p).list.search.text.clone();
        let act = self.cui_mut(p).list.key(&rows, vk, m.ctrl, m.shift, m.alt);
        let wants_char = act == ListAct::Char;
        self.conn_list_act(p, act);
        if self.cui(p).list.search.text != before {
            self.conn_follow_filter(p);
        }
        self.invalidate();
        wants_char
    }

    fn conn_list_act(&mut self, p: Page, act: ListAct) {
        match act {
            ListAct::None | ListAct::Char => {}
            ListAct::Select(k) => {
                self.conn_select(p, Sel::of(k));
                self.conn_reveal(p);
            }
            ListAct::Open(k) => {
                if self.cui(p).form.focus.is_none() || Sel::of(k) != self.cui(p).sel() {
                    self.conn_select(p, Sel::of(k));
                }
                let items = self.conn_items(p);
                let ui = self.cui_mut(p);
                ui.in_form = true;
                ui.form.focus_first(&items);
                self.conn_reveal(p);
            }
            ListAct::Close => {
                self.settings_hover_reset();
                self.settings = None;
            }
            a => self.conn_list_cmd(p, a),
        }
    }

    /// Carattere scritto con la scheda aperta.
    pub(super) fn conn_char(&mut self, p: Page, c: char) {
        if self.cui(p).in_form {
            if self.cui_mut(p).form.char(c) {
                self.conn_reveal(p);
                self.invalidate();
            }
            return;
        }
        if self.cui_mut(p).list.char(c) {
            self.conn_follow_filter(p);
            self.invalidate();
        }
    }

    /// Click (anche doppio) dentro il pannello, sotto le schede.
    pub(super) fn conn_click(&mut self, p: Page, x: f32, y: f32, double: bool) {
        let (lr, fr, _) = areas(self.settings_rect());
        let shift = self.mods.shift;
        if fr.contains(x, y) {
            self.cui_mut(p).in_form = true;
            let act = self.conn_form_op(p, |st, items, lay, apply, measure| st.click(items, lay, x, y, shift, double, apply, measure));
            self.conn_act(p, act);
        } else if lr.contains(x, y) {
            self.conn_blur(p);
            let (rows, lay, _, _) = self.conn_layouts(p);
            let before = self.cui(p).list.search.text.clone();
            let ctrl = self.mods.ctrl;
            let mut list = std::mem::take(&mut self.cui_mut(p).list);
            let act = {
                let r = &self.renderer;
                list.click(&rows, &lay, x, y, ctrl, shift, double, &|s: &str| r.ui_text_width(s))
            };
            self.cui_mut(p).list = list;
            self.conn_list_act(p, act);
            if self.cui(p).list.search.text != before {
                self.conn_follow_filter(p);
            }
        }
        self.invalidate();
    }

    /// Movimento del mouse con il pannello aperto: hover e trascinamento in elenco e modulo
    /// (selezione dei campi e pollici delle scrollbar).
    pub(super) fn conn_mouse_move(&mut self, p: Page, x: f32, y: f32) {
        let (rows, list_lay, items, form_lay) = self.conn_layouts(p);
        let mut form = std::mem::take(&mut self.cui_mut(p).form);
        let mut list = std::mem::take(&mut self.cui_mut(p).list);
        let mut redraw = {
            let r = &self.renderer;
            form.drag_to(&form_lay, x, &|s: &str| r.ui_text_width(s))
        };
        redraw |= form.hover(&form_lay, x, y);
        // Pulsanti spenti: niente hover.
        if let Some(Part::Button(id)) = form.hover
            && !form::button_enabled(&items, id)
        {
            form.hover = None;
        }
        redraw |= list.drag_to(&list_lay, y);
        if !list.dragging() {
            redraw |= list.hover(&rows, &list_lay, x, y);
            let can_edit = p.conns() && (matches!(Sel::of(list.sel), Sel::Conn(_)) || !list.selected.is_empty());
            if !can_edit && matches!(list.hover, Some(conn_list::Part::Duplicate | conn_list::Part::Delete)) {
                list.hover = None;
            }
        }
        let ui = self.cui_mut(p);
        ui.form = form;
        ui.list = list;
        if redraw {
            self.invalidate();
        }
    }

    pub(super) fn conn_mouse_up(&mut self, p: Page) -> bool {
        let ui = self.cui_mut(p);
        let was = ui.form.dragging() || ui.list.dragging();
        ui.form.mouse_up();
        ui.list.mouse_up();
        was
    }

    pub(super) fn conn_wheel(&mut self, p: Page, x: f32, y: f32, delta: i32) {
        let (lr, _, _) = areas(self.settings_rect());
        let (_, list_lay, _, form_lay) = self.conn_layouts(p);
        let ui = self.cui_mut(p);
        if lr.contains(x, y) {
            ui.list.wheel(&list_lay, delta);
        } else {
            ui.form.wheel(&form_lay, delta);
        }
        self.invalidate();
    }

    /// Cursore sopra la scheda: I sopra i testi da scrivere, manina sopra pulsanti e scelte.
    pub(super) fn conn_cursor(&self, p: Page, x: f32, y: f32) -> CursorKind {
        let r = self.settings_rect();
        if chrome::settings_close_rect(r).contains(x, y) || self.settings_tab_rects(r).iter().any(|t| t.contains(x, y)) {
            return CursorKind::Hand;
        }
        let (rows, list_lay, items, form_lay) = self.conn_layouts(p);
        match form_lay.hit(x, y) {
            Some(Part::Input(id)) => {
                return if form::field(&items, id).is_some_and(|f| f.kind.editable()) { CursorKind::IBeam } else { CursorKind::Hand };
            }
            Some(Part::Button(id)) => return if form::button_enabled(&items, id) { CursorKind::Hand } else { CursorKind::Arrow },
            Some(_) => return CursorKind::Hand,
            None => {}
        }
        let can_edit = p.conns() && (matches!(Sel::of(self.cui(p).list.sel), Sel::Conn(_)) || !self.cui(p).list.selected.is_empty());
        match list_lay.hit(&rows, x, y) {
            Some(conn_list::Part::Search) => CursorKind::IBeam,
            Some(conn_list::Part::Clear) if self.cui(p).list.search.text.is_empty() => CursorKind::IBeam,
            Some(conn_list::Part::Duplicate | conn_list::Part::Delete) if !can_edit => CursorKind::Arrow,
            Some(_) => CursorKind::Hand,
            None => CursorKind::Arrow,
        }
    }

    // ---------- menu delle scelte ----------

    fn conn_open_menu(&mut self, p: Page, id: Id) {
        let choices = self.conn_choices(p, id);
        if choices.is_empty() {
            self.status_msg = tr("Nessuna scelta disponibile.").to_string();
            return;
        }
        let (_, _, items, lay) = self.conn_layouts(p);
        let cur = form::field(&items, id).map(|f| f.value.clone()).unwrap_or_default();
        let Some(r) = lay.rect(Part::Input(id)) else { return };
        let items: Vec<MenuItem> = choices
            .iter()
            .enumerate()
            .map(|(i, (label, value))| {
                let it = if p.general() { self.general_menu_item(id, i as u32 + 1, label, value) } else { MenuItem::new(i as u32 + 1, label) };
                if *value != NEW_VALUE && value.eq_ignore_ascii_case(cur.trim()) { it.shortcut("✓") } else { it }
            })
            .collect();
        let current = choices.iter().position(|(_, v)| *v != NEW_VALUE && v.eq_ignore_ascii_case(cur.trim()));
        self.cui_mut(p).menu = Some((id, choices));
        self.open_menu(Menu { items }, MenuCtx::ConnForm, r.x, r.y + r.h + 2.0);
        // Il valore attuale evidenziato e in vista (liste lunghe come i temi).
        if let (Some(i), Some((m, _))) = (current, self.menu.as_mut()) {
            m.highlight(i as u32 + 1);
        }
        if p.general() {
            self.general_menu_opened(id);
        }
    }

    /// Il menu delle scelte si è chiuso senza scelta.
    pub(super) fn conn_menu_closed(&mut self) {
        for p in [Page::General, Page::Sandbox, Page::Ssh, Page::Sql, Page::Workspace] {
            self.cui_mut(p).menu = None;
        }
    }

    /// Voce scelta nel menu di un campo.
    pub(super) fn conn_menu_chosen(&mut self, n: u32) {
        let Some(p) = self.conn_page() else { return };
        let Some((id, choices)) = self.cui_mut(p).menu.take() else { return };
        if p.general() {
            self.general_menu_done();
        }
        let Some((_, value)) = (n as usize).checked_sub(1).and_then(|i| choices.get(i)).cloned() else { return };
        self.cui_mut(p).in_form = true;
        if value == NEW_VALUE {
            // «Nuovo gruppo…»: il campo passa in modifica, vuoto.
            let items = self.conn_items(p);
            if let Some(f) = form::field(&items, id) {
                let mut empty = f.clone();
                empty.value.clear();
                self.cui_mut(p).form.begin_edit(&empty, false);
            }
        } else {
            self.cui_mut(p).form.focus = Some(id);
            self.conn_apply(p, id, &value);
        }
        self.conn_reveal(p);
        self.invalidate();
    }

    // ---------- disegno ----------

    /// Dati per il disegno della scheda (prima del frame).
    pub(super) fn conn_view(&mut self, p: Page) -> ConnView {
        let rect = self.settings_rect();
        let (lr, _, footer) = areas(rect);
        let (rows, list_lay, items, form_lay) = self.conn_layouts(p);
        let query = if p.general() { self.cui(p).list.search.text.clone() } else { String::new() };
        let mut form = std::mem::take(&mut self.cui_mut(p).form);
        form.highlight = query;
        {
            let r = &self.renderer;
            form.prepare(&form_lay, &|s: &str| r.ui_text_width(s));
        }
        self.cui_mut(p).form = form;
        let empty = self.conn_empty(p);
        let ui = self.cui(p);
        const CONN_LIST: &str = "↑↓ scegli · Invio modifica · scrivi per cercare · Ctrl+N nuova · Ctrl+D duplica · Canc elimina · PgSu/PgGiù scheda · Esc chiude";
        let (hint_list, note, texts) = match p {
            Page::General => (
                "↑↓ categoria · Invio va alle impostazioni · scrivi per cercare · PgSu/PgGiù scheda · Esc chiude",
                "Suono da file .wav: imposta il percorso in %APPDATA%\\spritzer\\config.toml",
                ("Cerca impostazioni…", "Nessuna impostazione trovata"),
            ),
            Page::Sandbox => (
                "Invio va alle impostazioni · PgSu/PgGiù scheda · Esc chiude",
                "Valgono per le nuove sandbox · cartella fissa: mount_dir in [sandbox] di config.toml",
                ("Cerca impostazioni…", "Nessuna impostazione trovata"),
            ),
            Page::Ssh => (CONN_LIST, "Password e passphrase non vengono salvate: le chiede ssh nel terminale (o usa ssh-agent)", ("Cerca connessioni…", "Nessuna connessione trovata")),
            Page::Sql => (CONN_LIST, "Le password non vanno in config.toml: stanno nella Gestione credenziali di Windows", ("Cerca connessioni…", "Nessuna connessione trovata")),
            Page::Workspace => (
                "↑↓ tab · Invio va alle impostazioni · scrivi per cercare · Esc chiude",
                "Valgono solo per questo workspace: si salvano nel layout di Spritzer",
                ("Cerca impostazioni…", "Nessuna impostazione trovata"),
            ),
        };
        let hint = match (ui.in_form, ui.form.editing()) {
            (true, true) => "Invio conferma · Esc annulla · Tab campo successivo · Maiusc+Tab precedente · Alt+↓ scelte",
            (true, false) if !p.conns() => "Tab o ↑↓ impostazione · Invio sceglie · ←→ cambia valore · Esc torna alle categorie",
            (true, false) => "Tab o ↑↓ campo · Invio modifica o sceglie · ←→ cambia valore · Esc torna all'elenco",
            _ => hint_list,
        };
        ConnView {
            texts,
            empty,
            can_edit: p.conns() && matches!(ui.sel(), Sel::Conn(_)),
            rows,
            list_lay,
            list: ui.list.clone(),
            items,
            form_lay,
            form: ui.form.clone(),
            in_form: ui.in_form,
            sep: Rect::new(lr.x + lr.w, lr.y, 1.0, lr.h),
            footer,
            hint,
            note,
        }
    }
}

/// Disegna la scheda nel pannello.
pub(super) fn draw(d: &mut Draw, t: &Theme, v: &ConnView) {
    conn_list::draw(d, t, &v.rows, &v.list, &v.list_lay, !v.in_form, v.can_edit, v.texts, v.empty.as_ref());
    widgets::rule(d, t, v.sep.x, v.sep.y, v.sep.w, v.sep.h);
    form::draw(d, t, &v.items, &v.form, &v.form_lay, v.in_form);
    // Piede: filo `border` sopra, lungo tutto il pannello, e due righe di suggerimenti.
    let f = v.footer;
    let pad = style::PANEL_PAD_TITLE;
    widgets::rule(d, t, f.x - pad + 1.0, f.y - 6.0, f.w + 2.0 * pad - 2.0, 1.0);
    d.ui_text(v.hint, f.x, f.y, f.w, 18.0, hex(crate::entity::style::secondary(t)));
    d.ui_text(v.note, f.x, f.y + 18.0, f.w, 18.0, hex(crate::entity::style::secondary(t)));
}

/// Titolo del modulo delle impostazioni generali.
pub(super) fn general_row(sub: &str) -> Row {
    Row::Item { key: Sel::General.key(), label: tr("Impostazioni generali").to_string(), sub: sub.to_string(), swatch: None, icon: "\u{E713}", badge: None }
}

/// Titolo di gruppo dell'elenco (vuoto = senza gruppo).
pub(super) fn group_header(g: &str) -> Row {
    Row::Header(if g.is_empty() { tr("Senza gruppo").to_string() } else { g.to_string() })
}

/// Scelte del campo «Gruppo»: senza gruppo, i gruppi esistenti, «Nuovo gruppo…».
pub(super) fn group_choices(names: Vec<String>) -> Vec<(String, String)> {
    let mut v = vec![(tr("Senza gruppo").to_string(), String::new())];
    v.extend(names.into_iter().map(|g| (g.clone(), g)));
    v.push((tr("Nuovo gruppo…").to_string(), NEW_VALUE.to_string()));
    v
}

/// Campo «Gruppo» (testo libero con i gruppi esistenti nel ▾).
pub(super) fn group_field(id: Id, group: &str) -> form::Field {
    form::Field::new(id, "Gruppo", Kind::Combo, group.trim())
        .placeholder(tr("Senza gruppo"))
        .help(tr("scegli con ▾ o scrivi il nome di un gruppo nuovo"))
}

/// Messaggio per un nome già usato.
pub(super) fn name_taken(v: &str) -> String {
    fill("esiste già una connessione «{}»", &[v.trim()])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_round_trip() {
        for s in [Sel::General, Sel::Conn(0), Sel::Conn(41), Sel::Other(3)] {
            assert_eq!(Sel::of(s.key()), s);
        }
        let g = group_choices(vec!["A".into()]);
        assert_eq!(g.first().map(|(_, v)| v.as_str()), Some(""));
        assert_eq!(g.last().map(|(_, v)| v.as_str()), Some(NEW_VALUE));
    }

    #[test]
    fn areas_split_the_panel() {
        let (l, f, foot) = areas(Rect::new(0.0, 0.0, 1000.0, 700.0));
        assert!(l.x + l.w < f.x);
        assert!(f.x + f.w <= 1000.0);
        assert!(foot.y >= l.y + l.h);
        // Titolo e piede da 48; testo del piede a 20 DIP dai bordi.
        assert_eq!(l.y, style::PANEL_TITLE_H);
        assert_eq!(l.y + l.h, 700.0 - style::PANEL_FOOTER_H);
        assert_eq!((foot.x, foot.x + foot.w), (style::PANEL_PAD_TITLE, 1000.0 - style::PANEL_PAD_TITLE));
        assert!(foot.y + foot.h <= 700.0);
    }
}
