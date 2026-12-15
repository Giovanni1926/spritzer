//! Scheda «SSH» del pannello impostazioni: impostazioni globali di `ssh` e connessioni salvate
//! per gruppo (aggiungi, modifica i campi, sposta in un gruppo, elimina, apri). Le connessioni
//! sono in `config.toml` (src/entity/ssh.rs); i campi si modificano con il campo di testo
//! modale nei colori del tema. Password e passphrase non passano mai di qui.
//!
//! Due viste: l'elenco (impostazioni globali, «Nuova connessione», gruppi con le connessioni,
//! host di `~/.ssh/config`) e il dettaglio di una connessione (un campo per riga).

use super::App;
use crate::boundary::platform::gfx::{Draw, hex};
use crate::boundary::platform::window::PromptColors;
use crate::boundary::system::programs::Launchable;
use crate::boundary::system::ssh;
use crate::control::workspace::Program;
use crate::entity::i18n::{fill, tr};
use crate::entity::layout::Rect;
use crate::entity::ssh::{IMPORTED_GROUP, ImportedHost, SshConnection, join_options, split_options};
use crate::entity::theme::Theme;

/// Altezza di una riga (come le righe della scheda «Generali»).
pub(super) const ROW_H: f32 = 44.0;
/// Cima della prima riga e spazio del piè di pagina, rispetto al pannello.
pub(super) const TOP: f32 = 60.0;
const FOOTER: f32 = 54.0;

/// Stato della scheda.
#[derive(Default)]
pub(super) struct SshUi {
    /// Riga selezionata e prima riga visibile (scorrimento).
    sel: usize,
    top: usize,
    /// Connessione aperta nel dettaglio (indice in `config.ssh.connections`).
    editing: Option<usize>,
    /// Host di `~/.ssh/config`, riletti quando si apre la scheda.
    imported: Vec<ImportedHost>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Field {
    Name,
    Host,
    User,
    Port,
    Identity,
    Group,
    Command,
    RemoteDir,
    ProxyJump,
    Options,
}

const FIELDS: [Field; 10] = [
    Field::Name,
    Field::Host,
    Field::User,
    Field::Port,
    Field::Identity,
    Field::Group,
    Field::Command,
    Field::RemoteDir,
    Field::ProxyJump,
    Field::Options,
];

#[derive(Clone, Debug, PartialEq)]
enum Row {
    Executable,
    Import,
    KeepAlive,
    Add,
    /// Titolo di un gruppo (non selezionabile).
    Header(String),
    Conn(usize),
    /// Host di `~/.ssh/config` (indice in `SshUi::imported`).
    Imported(usize),
    Back,
    Field(Field),
    /// Riga di comando risultante (solo da leggere).
    Line,
    Open,
    Delete,
}

/// Come si comporta una riga: ◀ ▶ (cicla), ✎ (campo di testo), › (azione), titolo, informazione.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Cycle,
    Edit,
    Action,
    Header,
    Info,
}

impl Row {
    fn kind(&self) -> Kind {
        match self {
            Row::Import | Row::KeepAlive | Row::Field(Field::Group) => Kind::Cycle,
            Row::Executable | Row::Field(_) => Kind::Edit,
            Row::Header(_) => Kind::Header,
            Row::Line => Kind::Info,
            _ => Kind::Action,
        }
    }

    fn selectable(&self) -> bool {
        !matches!(self.kind(), Kind::Header | Kind::Info)
    }
}

/// Riga pronta da disegnare.
pub(super) struct RowView {
    pub(super) label: String,
    pub(super) value: String,
    pub(super) kind: Kind,
    /// Valore segnaposto (campo vuoto): disegnato attenuato.
    pub(super) placeholder: bool,
}

/// Contenuto della scheda per il disegno.
/// Disegnata anche dalla scheda «SQL» (src/control/app/sql_settings.rs).
pub(super) struct View {
    pub(super) rows: Vec<RowView>,
    pub(super) sel: usize,
    pub(super) top: usize,
    pub(super) hint: &'static str,
    /// Seconda riga del piè di pagina.
    pub(super) note: &'static str,
}

/// Colori del tema per i dialoghi modali.
pub(super) fn colors(t: &Theme) -> PromptColors {
    PromptColors { bg: t.mantle, fg: t.fg, muted: t.muted, field: t.surface, accent: t.accent, warn: t.warn, err: t.err }
}

/// Righe visibili nel pannello alto `h`.
pub(super) fn visible_rows(h: f32) -> usize {
    (((h - TOP - FOOTER) / ROW_H).floor() as usize).max(1)
}

impl App {
    /// Connessioni avviabili per menu e launcher: SSH (salvate e di `~/.ssh/config`), poi le
    /// connessioni SQL con una CLI («Apri nel terminale», src/boundary/system/sql.rs).
    pub(super) fn remote_launchables(&self) -> Vec<Launchable> {
        let mut v = ssh::launchables(&self.config.ssh, &ssh::imported_hosts(&self.config.ssh));
        v.extend(crate::boundary::system::sql::launchables(&self.config.sql));
        v
    }

    /// La scheda «SSH» diventa visibile: rilegge `~/.ssh/config`.
    pub(super) fn ssh_page_opened(&mut self) {
        self.ssh_ui.imported = ssh::imported_hosts(&self.config.ssh);
        self.ssh_ui.editing = self.ssh_ui.editing.filter(|&i| i < self.config.ssh.connections.len());
        self.ssh_fix_sel(1);
    }

    /// Host importati senza una connessione salvata con lo stesso nome.
    fn ssh_imported_left(&self) -> Vec<usize> {
        let saved = &self.config.ssh.connections;
        (0..self.ssh_ui.imported.len()).filter(|&j| !saved.iter().any(|c| c.name.trim() == self.ssh_ui.imported[j].alias)).collect()
    }

    fn ssh_rows(&self) -> Vec<Row> {
        if self.ssh_ui.editing.is_some() {
            let mut v = vec![Row::Back];
            v.extend(FIELDS.iter().map(|&f| Row::Field(f)));
            v.extend([Row::Line, Row::Open, Row::Delete]);
            return v;
        }
        let mut v = vec![Row::Executable, Row::Import, Row::KeepAlive, Row::Add];
        let groups = self.config.ssh.groups();
        if groups.is_empty() {
            v.push(Row::Header(tr("Nessuna connessione salvata").to_string()));
        }
        for (g, idx) in groups {
            v.push(Row::Header(if g.is_empty() { tr("Senza gruppo").to_string() } else { g }));
            v.extend(idx.into_iter().map(Row::Conn));
        }
        let imported = self.ssh_imported_left();
        if !imported.is_empty() {
            v.push(Row::Header(IMPORTED_GROUP.to_string()));
            v.extend(imported.into_iter().map(Row::Imported));
        }
        v
    }

    fn ssh_conn(&self) -> Option<&SshConnection> {
        self.ssh_ui.editing.and_then(|i| self.config.ssh.connections.get(i))
    }

    /// Etichetta, valore e se il valore è un segnaposto.
    fn ssh_row_text(&self, row: &Row) -> (String, String, bool) {
        let s = &self.config.ssh;
        let v = |x: &str, empty: &'static str| if x.trim().is_empty() { (tr(empty).to_string(), true) } else { (x.trim().to_string(), false) };
        let (label, (value, ph)) = match row {
            Row::Executable => ("Eseguibile ssh".to_string(), v(&s.executable, "ssh.exe (OpenSSH di Windows)")),
            Row::Import => (
                "Host da ~/.ssh/config".to_string(),
                if s.import_ssh_config { (fill("Sì ({} host)", &[&self.ssh_ui.imported.len().to_string()]), false) } else { ("No".to_string(), false) },
            ),
            Row::KeepAlive => (
                "Keep-alive (ServerAliveInterval)".to_string(),
                if s.keepalive == 0 { (tr("spento (vale ~/.ssh/config)").to_string(), true) } else { (fill("ogni {} s", &[&s.keepalive.to_string()]), false) },
            ),
            Row::Add => ("+ Nuova connessione".to_string(), (tr("utente@host:porta").to_string(), true)),
            Row::Header(g) => (g.clone(), (String::new(), false)),
            Row::Conn(i) => {
                let c = &s.connections[*i];
                (c.name.clone(), (c.summary(), false))
            }
            Row::Imported(j) => {
                let h = &self.ssh_ui.imported[*j];
                (h.alias.clone(), (fill("{} · Invio la salva", &[&h.summary()]), true))
            }
            Row::Back => ("← Connessioni".to_string(), (String::new(), false)),
            Row::Field(f) => {
                let Some(c) = self.ssh_conn() else { return (String::new(), String::new(), false) };
                match f {
                    Field::Name => ("Nome".into(), v(&c.name, "(senza nome)")),
                    Field::Host => ("Host".into(), v(&c.host, "(= nome, anche alias di ~/.ssh/config)")),
                    Field::User => ("Utente".into(), v(&c.user, "(da ~/.ssh/config o locale)")),
                    Field::Port => ("Porta".into(), if c.port == 0 { (tr("22 (predefinita)").to_string(), true) } else { (c.port.to_string(), false) }),
                    Field::Identity => ("File chiave (IdentityFile)".into(), v(&c.identity_file, "(agente o chiavi predefinite)")),
                    Field::Group => ("Gruppo".into(), v(&c.group, "Senza gruppo")),
                    Field::Command => ("Comando remoto".into(), v(&c.command, "(shell di login)")),
                    Field::RemoteDir => ("Cartella remota iniziale".into(), v(&c.remote_dir, "(home)")),
                    Field::ProxyJump => ("ProxyJump (-J)".into(), v(&c.proxy_jump, "(nessuno)")),
                    Field::Options => ("Opzioni -o (separate da ;)".into(), v(&join_options(&c.options), "(nessuna)")),
                }
            }
            Row::Line => {
                let line = self.ssh_conn().map(|c| ssh::connection_line(s, c)).unwrap_or_default();
                ("Riga di comando".into(), (line, true))
            }
            Row::Open => ("▶ Apri connessione".into(), (String::new(), false)),
            Row::Delete => ("Elimina connessione".into(), (String::new(), false)),
        };
        (label, value, ph)
    }

    /// Dati per il disegno (calcolati prima del frame).
    pub(super) fn ssh_view(&self) -> View {
        let rows: Vec<Row> = self.ssh_rows();
        let hint = match rows.get(self.ssh_ui.sel) {
            Some(Row::Conn(_)) => "Invio modifica · Canc elimina · Esc chiude",
            Some(Row::Imported(_)) => "Invio copia l'host tra le connessioni salvate, per raggrupparlo",
            Some(Row::Field(Field::Group)) => "←→ sposta in un gruppo esistente · Invio scrivi un gruppo nuovo",
            _ if self.ssh_ui.editing.is_some() => "Invio modifica · Canc elimina · Esc torna all'elenco",
            _ => "↑↓ scegli · Invio modifica/apri · ←→ cambia · PgSu/PgGiù scheda · Esc chiudi",
        };
        View {
            rows: rows
                .iter()
                .map(|r| {
                    let (label, value, placeholder) = self.ssh_row_text(r);
                    RowView { label, value, kind: r.kind(), placeholder }
                })
                .collect(),
            sel: self.ssh_ui.sel,
            top: self.ssh_ui.top,
            hint,
            note: "Password e passphrase non vengono salvate: le chiede ssh nel terminale (o usa ssh-agent)",
        }
    }

    /// Riporta la selezione su una riga selezionabile (cercando nel verso `dir`) e la rende visibile.
    fn ssh_fix_sel(&mut self, dir: i32) {
        let rows = self.ssh_rows();
        let n = rows.len();
        let mut i = self.ssh_ui.sel.min(n - 1);
        for _ in 0..n {
            if rows[i].selectable() {
                break;
            }
            i = (i as i32 + dir).rem_euclid(n as i32) as usize;
        }
        self.ssh_ui.sel = i;
        self.ssh_scroll_to_sel();
    }

    fn ssh_scroll_to_sel(&mut self) {
        let vis = visible_rows(self.settings_rect().h);
        let sel = self.ssh_ui.sel;
        // Con il titolo del gruppo sopra la prima connessione, quando c'è spazio.
        let want_top = sel.saturating_sub(1);
        if want_top < self.ssh_ui.top {
            self.ssh_ui.top = want_top;
        } else if sel >= self.ssh_ui.top + vis {
            self.ssh_ui.top = sel + 1 - vis;
        }
        let max_top = self.ssh_rows().len().saturating_sub(vis);
        self.ssh_ui.top = self.ssh_ui.top.min(max_top);
    }

    fn ssh_move(&mut self, delta: i32) {
        let n = self.ssh_rows().len() as i32;
        self.ssh_ui.sel = (self.ssh_ui.sel as i32 + delta).rem_euclid(n) as usize;
        self.ssh_fix_sel(delta.signum());
    }

    /// Tasti con la scheda «SSH» aperta (il pannello cattura la tastiera).
    pub(super) fn ssh_key(&mut self, vk: u16) {
        let rows = self.ssh_rows();
        let row = rows.get(self.ssh_ui.sel).cloned();
        match vk {
            0x1B if self.ssh_ui.editing.is_some() => self.ssh_back(),
            0x1B => self.settings = None,
            0x26 => self.ssh_move(-1),
            0x28 | 0x09 => self.ssh_move(1),
            0x24 => {
                self.ssh_ui.sel = 0;
                self.ssh_fix_sel(1);
            }
            0x23 => {
                self.ssh_ui.sel = rows.len() - 1;
                self.ssh_fix_sel(-1);
            }
            0x25 => self.ssh_cycle(row, -1),
            0x27 | 0x20 => self.ssh_cycle(row, 1),
            0x0D => self.ssh_activate(row),
            0x2E => match row {
                Some(Row::Conn(i)) => self.ssh_delete(i),
                _ => {
                    if let Some(i) = self.ssh_ui.editing {
                        self.ssh_delete(i);
                    }
                }
            },
            _ => {}
        }
    }

    /// Click nel pannello `r` (già dentro il pannello, sotto le schede).
    pub(super) fn ssh_click(&mut self, x: f32, y: f32, r: Rect) {
        let k = ((y - r.y - TOP) / ROW_H).floor();
        if k < 0.0 || k as usize >= visible_rows(r.h) {
            return;
        }
        let idx = self.ssh_ui.top + k as usize;
        let rows = self.ssh_rows();
        let Some(row) = rows.get(idx).cloned() else { return };
        if !row.selectable() {
            return;
        }
        self.ssh_ui.sel = idx;
        let value_x = r.x + r.w * 0.52;
        match row.kind() {
            Kind::Action => self.ssh_activate(Some(row)),
            Kind::Edit if x >= value_x => self.ssh_activate(Some(row)),
            Kind::Cycle if x >= value_x => self.ssh_cycle(Some(row), if x < value_x + 24.0 { -1 } else { 1 }),
            _ => {}
        }
    }

    /// Rotella sulla scheda: scorre le righe.
    pub(super) fn ssh_wheel(&mut self, delta: i32) {
        let vis = visible_rows(self.settings_rect().h);
        let max_top = self.ssh_rows().len().saturating_sub(vis);
        let step = if delta > 0 { -3 } else { 3 };
        self.ssh_ui.top = (self.ssh_ui.top as i32 + step).clamp(0, max_top as i32) as usize;
    }

    fn ssh_back(&mut self) {
        let Some(i) = self.ssh_ui.editing.take() else { return };
        self.ssh_ui.top = 0;
        self.ssh_ui.sel = self.ssh_rows().iter().position(|r| *r == Row::Conn(i)).unwrap_or(0);
        self.ssh_fix_sel(1);
    }

    fn ssh_edit(&mut self, i: usize, field: Option<Field>) {
        self.ssh_ui.editing = Some(i);
        self.ssh_ui.top = 0;
        self.ssh_ui.sel = field.and_then(|f| FIELDS.iter().position(|&g| g == f)).map_or(1, |k| k + 1);
        self.ssh_fix_sel(1);
    }

    /// ◀ ▶ / ←→ / Spazio sulle righe che cambiano un valore.
    fn ssh_cycle(&mut self, row: Option<Row>, delta: i32) {
        match row {
            Some(Row::Import) => {
                self.config.ssh.import_ssh_config = !self.config.ssh.import_ssh_config;
                self.ssh_ui.imported = ssh::imported_hosts(&self.config.ssh);
            }
            Some(Row::KeepAlive) => self.config.ssh.keepalive = self.config.ssh.next_keepalive(delta),
            Some(Row::Field(Field::Group)) => {
                let Some(i) = self.ssh_ui.editing else { return };
                let next = self.config.ssh.next_group(&self.config.ssh.connections[i].group, delta);
                self.config.ssh.connections[i].group = next;
            }
            _ => return,
        }
        self.ssh_save();
    }

    /// Invio o click su una riga.
    fn ssh_activate(&mut self, row: Option<Row>) {
        let Some(row) = row else { return };
        match row {
            Row::Executable => {
                let cur = self.config.ssh.executable.clone();
                if let Some(v) = self.ssh_prompt("Eseguibile ssh (vuoto = ssh.exe di Windows OpenSSH)", &cur) {
                    self.config.ssh.executable = v.trim().to_string();
                    self.ssh_save();
                }
            }
            Row::Import => self.ssh_cycle(Some(row), 1),
            Row::KeepAlive => {
                let cur = self.config.ssh.keepalive.to_string();
                if let Some(v) = self.ssh_prompt("Secondi fra due keep-alive (0 = spento)", &cur) {
                    match v.trim().parse::<u32>() {
                        Ok(n) => {
                            self.config.ssh.keepalive = n;
                            self.ssh_save();
                        }
                        Err(_) => self.status_msg = fill("keep-alive non valido: {}", &[v.trim()]),
                    }
                }
            }
            Row::Add => self.ssh_add(),
            Row::Conn(i) => self.ssh_edit(i, None),
            Row::Imported(j) => {
                let Some(h) = self.ssh_ui.imported.get(j) else { return };
                let mut c = h.to_connection();
                c.name = self.config.ssh.unique_name(&c.name, None);
                self.config.ssh.connections.push(c);
                self.ssh_save();
                self.ssh_edit(self.config.ssh.connections.len() - 1, Some(Field::Group));
            }
            Row::Back => self.ssh_back(),
            Row::Field(f) => self.ssh_edit_field(f),
            Row::Open => {
                let Some(name) = self.ssh_conn().map(|c| c.name.trim().to_string()).filter(|n| !n.is_empty()) else { return };
                self.settings = None;
                self.new_shell(Program::Ssh(name));
            }
            Row::Delete => {
                if let Some(i) = self.ssh_ui.editing {
                    self.ssh_delete(i);
                }
            }
            Row::Header(_) | Row::Line => {}
        }
    }

    /// «Nuova connessione»: si scrive la destinazione (`utente@host:porta`), poi si apre il
    /// dettaglio. Il gruppo è quello della riga selezionata, se era in un gruppo.
    fn ssh_add(&mut self) {
        let Some(target) = self.ssh_prompt("Nuova connessione: host, utente@host o utente@host:porta", "") else { return };
        let Some(mut c) = SshConnection::from_target(&target) else {
            self.status_msg = fill("destinazione non valida: {}", &[target.trim()]);
            return;
        };
        c.name = self.config.ssh.unique_name(&c.name, None);
        self.config.ssh.connections.push(c);
        self.ssh_save();
        self.ssh_edit(self.config.ssh.connections.len() - 1, Some(Field::Name));
    }

    fn ssh_edit_field(&mut self, f: Field) {
        let Some(i) = self.ssh_ui.editing else { return };
        let c = &self.config.ssh.connections[i];
        let (label, cur) = match f {
            Field::Name => ("Nome della connessione", c.name.clone()),
            Field::Host => ("Host o indirizzo IP (anche un alias di ~/.ssh/config)", c.host.clone()),
            Field::User => ("Utente remoto (vuoto = da ~/.ssh/config o locale)", c.user.clone()),
            Field::Port => ("Porta (vuoto = 22 o quella di ~/.ssh/config)", if c.port == 0 { String::new() } else { c.port.to_string() }),
            Field::Identity => ("File della chiave privata (IdentityFile)", c.identity_file.clone()),
            Field::Group => ("Gruppo (vuoto = senza gruppo)", c.group.clone()),
            Field::Command => ("Comando remoto (vuoto = shell di login)", c.command.clone()),
            Field::RemoteDir => ("Cartella remota iniziale (es. ~/progetti)", c.remote_dir.clone()),
            Field::ProxyJump => ("ProxyJump (es. utente@bastione:22)", c.proxy_jump.clone()),
            Field::Options => ("Opzioni -o separate da ; (es. StrictHostKeyChecking=accept-new)", join_options(&c.options)),
        };
        let Some(v) = self.ssh_prompt(label, &cur) else { return };
        let v = v.trim().to_string();
        let c = &mut self.config.ssh.connections[i];
        match f {
            Field::Name => {
                if v.is_empty() {
                    self.status_msg = tr("il nome della connessione non può essere vuoto").into();
                    return;
                }
                if self.config.ssh.unique_name(&v, Some(i)) != v {
                    self.status_msg = fill("esiste già una connessione «{}»", &[&v]);
                    return;
                }
                let old = std::mem::replace(&mut self.config.ssh.connections[i].name, v.clone());
                self.ssh_renamed(&old, &v);
            }
            Field::Host => c.host = v,
            Field::User => c.user = v,
            Field::Port => match v.parse::<u16>() {
                _ if v.is_empty() => c.port = 0,
                Ok(p) if p > 0 => c.port = p,
                _ => {
                    self.status_msg = fill("porta non valida: {}", &[&v]);
                    return;
                }
            },
            Field::Identity => c.identity_file = v,
            Field::Group => c.group = v,
            Field::Command => c.command = v,
            Field::RemoteDir => c.remote_dir = v,
            Field::ProxyJump => c.proxy_jump = v,
            Field::Options => c.options = split_options(&v),
        }
        self.ssh_save();
    }

    /// Una connessione rinominata: i pane aperti con quel nome seguono il nome nuovo (intestazione,
    /// riapertura).
    fn ssh_renamed(&mut self, old: &str, new: &str) {
        let mut any = false;
        for p in self.panes.values_mut() {
            if p.program == Program::Ssh(old.to_string()) {
                p.program = Program::Ssh(new.to_string());
                any = true;
            }
        }
        if any {
            self.save();
        }
    }

    fn ssh_delete(&mut self, i: usize) {
        let Some(name) = self.config.ssh.connections.get(i).map(|c| c.name.clone()) else { return };
        let text = fill("Eliminare la connessione «{}»? Le shell già aperte restano aperte.", &[&name]);
        if !self.win.confirm("Elimina connessione SSH", &text, "Elimina", colors(self.theme)) {
            return;
        }
        self.config.ssh.connections.remove(i);
        self.ssh_ui.editing = None;
        self.ssh_ui.sel = self.ssh_ui.sel.min(self.ssh_rows().len() - 1);
        self.ssh_fix_sel(-1);
        self.ssh_save();
    }

    fn ssh_prompt(&mut self, label: &str, initial: &str) -> Option<String> {
        let v = self.win.prompt("SSH", label, initial, colors(self.theme));
        // Il campo modale può lasciare caratteri in coda (Invio): non devono arrivare al pannello.
        self.eat_char();
        v
    }

    fn ssh_save(&mut self) {
        if let Err(e) = self.config.save() {
            self.status_msg = fill("salvataggio impostazioni: {}", &[&e.to_string()]);
        }
        self.ssh_fix_sel(1);
        self.invalidate();
    }
}

/// Disegna le righe della scheda nel pannello `r` (sotto le schede, sopra il piè di pagina).
pub(super) fn draw(d: &mut Draw, t: &Theme, r: Rect, v: &View) {
    let vis = visible_rows(r.h);
    let vx = r.x + r.w * 0.52;
    for (k, row) in v.rows.iter().enumerate().skip(v.top).take(vis) {
        let ry = r.y + TOP + (k - v.top) as f32 * ROW_H;
        let selected = k == v.sel;
        if row.kind == Kind::Header {
            d.ui_text(&row.label, r.x + 22.0, ry + 18.0, r.w - 44.0, 20.0, hex(t.accent));
            d.fill(r.x + 22.0, ry + 40.0, r.w - 44.0, 1.0, hex(t.surface));
            continue;
        }
        if selected {
            d.fill(r.x + 8.0, ry, r.w - 16.0, 40.0, hex(t.surface));
            d.fill(r.x + 8.0, ry, 3.0, 40.0, hex(t.accent));
        }
        let value_color = hex(if row.placeholder { t.muted } else { t.fg });
        let arrows = hex(if selected { t.accent } else { t.muted });
        match row.kind {
            Kind::Info => {
                // Riga di comando: su tutta la larghezza, sotto l'etichetta.
                d.ui_text(&row.label, r.x + 22.0, ry + 2.0, r.w - 44.0, 18.0, hex(t.muted));
                d.ui_text(&row.value, r.x + 22.0, ry + 21.0, r.w - 44.0, 18.0, hex(t.fg));
                continue;
            }
            Kind::Action if row.value.is_empty() => {
                d.ui_text(&row.label, r.x + 22.0, ry + 11.0, r.w - 70.0, 20.0, hex(t.fg));
            }
            _ => d.ui_text(&row.label, r.x + 22.0, ry + 11.0, r.w * 0.5 - 22.0, 20.0, hex(t.fg)),
        }
        match row.kind {
            Kind::Cycle => {
                d.ui_text("◀", vx, ry + 11.0, 20.0, 20.0, arrows);
                d.ui_text(&row.value, vx + 26.0, ry + 11.0, r.w * 0.48 - 70.0, 20.0, value_color);
                d.ui_text("▶", r.x + r.w - 34.0, ry + 11.0, 20.0, 20.0, arrows);
            }
            Kind::Edit => {
                d.ui_text(&row.value, vx + 26.0, ry + 11.0, r.w * 0.48 - 70.0, 20.0, value_color);
                d.ui_text("✎", r.x + r.w - 34.0, ry + 11.0, 20.0, 20.0, arrows);
            }
            Kind::Action => {
                if !row.value.is_empty() {
                    d.ui_text(&row.value, vx + 26.0, ry + 11.0, r.w * 0.48 - 70.0, 20.0, value_color);
                }
                d.ui_text("›", r.x + r.w - 34.0, ry + 11.0, 20.0, 20.0, arrows);
            }
            Kind::Header | Kind::Info => {}
        }
    }
    // Indicatori di scorrimento.
    if v.top > 0 {
        d.ui_text("▲", r.x + r.w - 22.0, r.y + TOP - 14.0, 14.0, 14.0, hex(t.muted));
    }
    if v.top + vis < v.rows.len() {
        d.ui_text("▼", r.x + r.w - 22.0, r.y + TOP + vis as f32 * ROW_H - 4.0, 14.0, 14.0, hex(t.muted));
    }
    let fy = r.y + r.h - 40.0;
    d.ui_text(v.hint, r.x + 20.0, fy, r.w - 40.0, 18.0, hex(t.muted));
    d.ui_text(v.note, r.x + 20.0, fy + 18.0, r.w - 40.0, 18.0, hex(t.muted));
}
