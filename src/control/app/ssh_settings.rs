//! Scheda «SSH» del pannello impostazioni: a sinistra le connessioni salvate per gruppo (più le
//! impostazioni generali di `ssh` e gli host di `~/.ssh/config`), a destra il modulo della voce
//! scelta (src/control/app/conn_editor.rs). Le connessioni sono in `config.toml`
//! (src/entity/ssh.rs). Password e passphrase non passano mai di qui: le chiede ssh nel terminale.

use super::App;
use super::conn_editor::{self, ConnUi, Page, Sel};
use crate::boundary::platform::secrets;
use crate::boundary::platform::window::PromptColors;
use crate::boundary::system::programs::Launchable;
use crate::boundary::system::ssh;
use crate::boundary::ui::conn_list::{self, Row};
use crate::boundary::ui::form::{BROWSE, Button, Field, Id, Item, Kind, Style, Tone, check_number, check_port, check_required};
use crate::control::workspace::Program;
use crate::entity::i18n::{fill, tr};
use crate::entity::ssh::{IMPORTED_GROUP, ImportedHost, KEEPALIVE_STEPS, SshConnection, join_options, split_options};
use crate::entity::theme::Theme;

/// Stato della scheda.
#[derive(Default)]
pub(super) struct SshUi {
    pub(super) ui: ConnUi,
    /// Host di `~/.ssh/config`, riletti quando si apre la scheda.
    imported: Vec<ImportedHost>,
    /// La connessione selezionata ha una password salvata nella Gestione credenziali.
    has_password: bool,
}

// Campi del modulo di una connessione.
const F_NAME: Id = 1;
const F_GROUP: Id = 2;
const F_HOST: Id = 3;
const F_PORT: Id = 4;
const F_USER: Id = 5;
const F_IDENTITY: Id = 6;
const F_PROXY: Id = 7;
const F_COMMAND: Id = 8;
const F_DIR: Id = 9;
const F_OPTIONS: Id = 10;
// Pulsanti.
const B_OPEN: Id = 100;
const B_DUP: Id = 101;
const B_DELETE: Id = 102;
const B_SAVE_IMPORTED: Id = 103;
const B_ADD: Id = 105;
const B_SAVE_PWD: Id = 106;
const B_FORGET_PWD: Id = 107;
const C_LINE: Id = 110;
// Impostazioni generali.
const G_EXE: Id = 200;
const G_IMPORT: Id = 201;
const G_KEEPALIVE: Id = 202;

/// Colori del tema per i dialoghi modali.
pub(super) fn colors(t: &Theme) -> PromptColors {
    PromptColors { bg: t.mantle, fg: t.fg, muted: t.muted, field: t.surface, accent: t.accent, warn: t.warn, err: t.err }
}

/// Nome delle connessioni nuove (finché non lo si cambia, segue l'host).
const NEW_NAME: &str = "Nuova connessione";

impl App {
    /// Connessioni avviabili per menu e launcher: SSH, salvate e di `~/.ssh/config`. Le
    /// connessioni SQL non ci sono: si usano dai fogli `.sql`.
    pub(super) fn remote_launchables(&self) -> Vec<Launchable> {
        ssh::launchables(&self.config.ssh, &ssh::imported_hosts(&self.config.ssh))
    }

    /// La scheda «SSH» diventa visibile: rilegge `~/.ssh/config`.
    pub(super) fn ssh_page_opened(&mut self) {
        self.ssh_ui.imported = ssh::imported_hosts(&self.config.ssh);
        let n = self.config.ssh.connections.len();
        let keep = match self.ssh_ui.ui.sel() {
            Sel::Conn(i) => i < n,
            Sel::Other(j) => j < self.ssh_ui.imported.len(),
            Sel::General => self.ssh_ui.ui.opened || n == 0,
        };
        self.ssh_ui.ui.opened = true;
        if !keep {
            self.conn_select(Page::Ssh, if n > 0 { Sel::Conn(0) } else { Sel::General });
        } else {
            self.ssh_selected();
        }
        self.ssh_ui.ui.in_form = false;
    }

    /// Selezione cambiata: aggiorna lo stato della password salvata nella Gestione credenziali.
    pub(super) fn ssh_selected(&mut self) {
        self.ssh_ui.has_password = match self.ssh_conn() {
            Some((_, c)) => secrets::get(&ssh::secret_key(&c.name)).is_some(),
            None => false,
        };
    }

    /// Host importati senza una connessione salvata con lo stesso nome.
    fn ssh_imported_left(&self) -> Vec<usize> {
        let saved = &self.config.ssh.connections;
        (0..self.ssh_ui.imported.len()).filter(|&j| !saved.iter().any(|c| c.name.trim() == self.ssh_ui.imported[j].alias)).collect()
    }

    fn ssh_conn(&self) -> Option<(usize, &SshConnection)> {
        match self.ssh_ui.ui.sel() {
            Sel::Conn(i) => self.config.ssh.connections.get(i).map(|c| (i, c)),
            _ => None,
        }
    }

    /// Righe dell'elenco, filtrate dalla ricerca.
    pub(super) fn ssh_rows(&self) -> Vec<Row> {
        let s = &self.config.ssh;
        let q = self.ssh_ui.ui.list.search.text.clone();
        let mut v = Vec::new();
        if conn_list::matches(&q, &[tr("Impostazioni generali"), "ssh keep-alive"]) {
            v.push(conn_editor::general_row(tr("eseguibile, keep-alive, ~/.ssh/config")));
        }
        for (g, idx) in s.groups() {
            let items: Vec<Row> = idx
                .into_iter()
                .map(|i| (i, &s.connections[i]))
                .filter(|(_, c)| conn_list::matches(&q, &[&c.name, &c.summary(), &c.group, &c.host]))
                .map(|(i, c)| Row::Item { key: Sel::Conn(i).key(), label: c.name.clone(), sub: c.summary(), swatch: None, icon: "", badge: None })
                .collect();
            if !items.is_empty() {
                v.push(conn_editor::group_header(&g));
                v.extend(items);
            }
        }
        let imported: Vec<Row> = self
            .ssh_imported_left()
            .into_iter()
            .map(|j| (j, &self.ssh_ui.imported[j]))
            .filter(|(_, h)| conn_list::matches(&q, &[&h.alias, &h.summary()]))
            .map(|(j, h)| Row::Item { key: Sel::Other(j).key(), label: h.alias.clone(), sub: h.summary(), swatch: None, icon: "", badge: None })
            .collect();
        if !imported.is_empty() {
            v.push(Row::Header(IMPORTED_GROUP.to_string()));
            v.extend(imported);
        }
        v
    }

    /// Modulo della voce selezionata.
    pub(super) fn ssh_items(&self) -> Vec<Item> {
        let s = &self.config.ssh;
        match self.ssh_ui.ui.sel() {
            Sel::General => {
                let keep = if s.keepalive == 0 { String::new() } else { s.keepalive.to_string() };
                let mut v = vec![Item::Title { text: tr("Impostazioni SSH").to_string(), sub: tr("Valgono per tutte le connessioni SSH").to_string(), swatch: None }];
                if s.connections.is_empty() {
                    v.push(Item::Note { text: tr("Le macchine di ~/.ssh/config compaiono qui da sole.").to_string(), tone: Tone::Muted, copy: None });
                    v.push(Item::Note { text: imported_list(&self.ssh_ui.imported), tone: Tone::Muted, copy: None });
                    v.push(Item::Buttons(vec![Button::new(B_ADD, "Aggiungi connessione", Style::Primary)]));
                }
                v.extend([
                    Item::Section("Generale".into()),
                    Item::Field(
                        Field::new(G_EXE, "Eseguibile ssh", Kind::Path { drop: false }, s.executable.trim())
                            .placeholder(tr("ssh.exe (OpenSSH di Windows)"))
                            .help(tr("vuoto = ssh.exe di Windows; es. C:\\Program Files\\Git\\usr\\bin\\ssh.exe")),
                    ),
                    Item::Field(
                        Field::toggle(G_IMPORT, "Host da ~/.ssh/config", s.import_ssh_config)
                            .help(if s.import_ssh_config { fill("{} host trovati, mostrati in fondo all'elenco", &[&self.ssh_ui.imported.len().to_string()]) } else { tr("gli host di ~/.ssh/config non compaiono nei menu").to_string() }),
                    ),
                    Item::Field(
                        Field::new(G_KEEPALIVE, "Keep-alive (secondi)", Kind::Combo, &keep)
                            .placeholder(tr("spento (vale ~/.ssh/config)"))
                            .help(tr("ServerAliveInterval: secondi fra due keep-alive, 0 o vuoto = spento"))
                            .check(check_keepalive),
                    ),
                    Item::Note { text: tr("Password e passphrase non vengono salvate: le chiede ssh nel terminale (o usa ssh-agent)").to_string(), tone: Tone::Muted, copy: None },
                ]);
                v.extend(self.transfer_items(Page::Ssh));
                v
            }
            Sel::Other(j) => {
                let Some(h) = self.ssh_ui.imported.get(j) else { return Vec::new() };
                vec![
                    Item::Title { text: h.alias.clone(), sub: h.summary(), swatch: None },
                    Item::Buttons(vec![Button::new(B_SAVE_IMPORTED, "Salva tra le connessioni", Style::Primary), Button::new(B_OPEN, "Apri nel terminale", Style::Normal)]),
                    Item::Note {
                        text: tr("Host letto da ~/.ssh/config: si modifica in quel file. Salvalo tra le connessioni per metterlo in un gruppo e cambiarne i campi qui.").to_string(),
                        tone: Tone::Muted,
                        copy: None,
                    },
                    Item::Preview { label: tr("Riga di comando").to_string(), text: ssh::command_line(s, &h.alias), copy: C_LINE },
                ]
            }
            Sel::Conn(_) => {
                let Some((_, c)) = self.ssh_conn() else { return Vec::new() };
                let name = c.name.trim();
                let host_ph = if name.is_empty() { tr("nome o indirizzo del server").to_string() } else { fill("vuoto = «{}»", &[name]) };
                vec![
                    Item::Title { text: c.name.clone(), sub: c.summary(), swatch: None },
                    Item::Buttons(vec![
                        Button::new(B_OPEN, "Apri nel terminale", Style::Primary).enabled(!name.is_empty()),
                        Button::new(B_DUP, "Duplica", Style::Normal),
                        Button::new(super::conn_transfer::B_EXPORT_ONE, "Esporta…", Style::Normal),
                        Button::new(B_DELETE, "Elimina", Style::Danger),
                    ]),
                    Item::Section("Generale".into()),
                    Item::Field(Field::text(F_NAME, "Nome", &c.name).placeholder(tr("es. server-produzione")).help(tr("nome nei menu e nell'intestazione del terminale")).check(check_required)),
                    Item::Field(conn_editor::group_field(F_GROUP, &c.group)),
                    Item::Section("Server".into()),
                    Item::Field(
                        Field::text(F_HOST, "Host", c.host.trim())
                            .placeholder(host_ph)
                            .help(tr("nome, IP o alias di ~/.ssh/config; incolla utente@host:porta per compilare anche utente e porta")),
                    ),
                    Item::Field(Field::text(F_PORT, "Porta", &if c.port == 0 { String::new() } else { c.port.to_string() }).placeholder(tr("22 (o quella di ~/.ssh/config)")).check(check_port)),
                    Item::Field(Field::text(F_USER, "Utente", c.user.trim()).placeholder(tr("da ~/.ssh/config o l'utente locale"))),
                    Item::Section("Autenticazione".into()),
                    Item::Field(
                        Field::new(F_IDENTITY, "File chiave", Kind::Path { drop: true }, c.identity_file.trim())
                            .placeholder(tr("agente o chiavi predefinite"))
                            .help(tr("IdentityFile, es. ~/.ssh/id_ed25519")),
                    ),
                    Item::Note {
                        text: if self.ssh_ui.has_password {
                            tr("Password salvata nella Gestione credenziali di Windows (passata a ssh tramite SSH_ASKPASS).").to_string()
                        } else {
                            tr("Password non salvata: la chiede ssh nel terminale (oppure usa una chiave o ssh-agent).").to_string()
                        },
                        tone: if self.ssh_ui.has_password { Tone::Ok } else { Tone::Muted },
                        copy: None,
                    },
                    Item::Buttons(vec![
                        Button::new(B_SAVE_PWD, if self.ssh_ui.has_password { "Cambia password…" } else { "Salva password…" }, Style::Normal).enabled(!name.is_empty()),
                        Button::new(B_FORGET_PWD, "Dimentica password", Style::Normal).enabled(self.ssh_ui.has_password),
                    ]),
                    Item::Section("Avanzate".into()),
                    Item::Field(Field::text(F_PROXY, "ProxyJump (-J)", c.proxy_jump.trim()).placeholder(tr("nessuno")).help(tr("es. utente@bastione:22"))),
                    Item::Field(Field::text(F_COMMAND, "Comando remoto", c.command.trim()).placeholder(tr("shell di login")).help(tr("es. tmux new -A -s main"))),
                    Item::Field(Field::text(F_DIR, "Cartella remota iniziale", c.remote_dir.trim()).placeholder(tr("home")).help(tr("es. ~/progetti"))),
                    Item::Field(
                        Field::text(F_OPTIONS, "Opzioni -o", &join_options(&c.options))
                            .placeholder(tr("nessuna"))
                            .help(tr("separate da ; es. StrictHostKeyChecking=accept-new; ServerAliveCountMax=3")),
                    ),
                    Item::Preview { label: tr("Riga di comando").to_string(), text: ssh::connection_line(s, c), copy: C_LINE },
                ]
            }
        }
    }

    pub(super) fn ssh_validate(&self, id: Id, v: &str) -> Result<(), String> {
        if id == F_NAME
            && let Some((i, _)) = self.ssh_conn()
            && self.config.ssh.unique_name(v.trim(), Some(i)) != v.trim()
        {
            return Err(conn_editor::name_taken(v));
        }
        Ok(())
    }

    /// Valore confermato nel modulo.
    pub(super) fn ssh_apply(&mut self, id: Id, v: &str) {
        let v = v.trim().to_string();
        match id {
            G_EXE => self.config.ssh.executable = v,
            G_IMPORT => {
                self.config.ssh.import_ssh_config = v == "1";
                self.ssh_ui.imported = ssh::imported_hosts(&self.config.ssh);
            }
            G_KEEPALIVE => self.config.ssh.keepalive = v.parse().unwrap_or(0),
            _ => {
                let Some((i, _)) = self.ssh_conn() else { return };
                match id {
                    F_NAME => {
                        if v.is_empty() || self.config.ssh.unique_name(&v, Some(i)) != v {
                            return;
                        }
                        let old = std::mem::replace(&mut self.config.ssh.connections[i].name, v.clone());
                        self.ssh_renamed(&old, &v);
                    }
                    F_HOST => self.ssh_set_host(i, &v),
                    _ => {
                        let c = &mut self.config.ssh.connections[i];
                        match id {
                            F_GROUP => c.group = v,
                            F_PORT => c.port = v.parse().unwrap_or(0),
                            F_USER => c.user = v,
                            F_IDENTITY => c.identity_file = v,
                            F_PROXY => c.proxy_jump = v,
                            F_COMMAND => c.command = v,
                            F_DIR => c.remote_dir = v,
                            F_OPTIONS => c.options = split_options(&v),
                            _ => return,
                        }
                    }
                }
            }
        }
        self.ssh_save();
    }

    /// Host scritto o incollato: `utente@host:porta` compila anche utente e porta; una
    /// connessione nuova ancora col nome predefinito prende il nome dell'host.
    fn ssh_set_host(&mut self, i: usize, v: &str) {
        let parsed = (v.contains('@') || v.matches(':').count() == 1 || v.starts_with('[')).then(|| SshConnection::from_target(v)).flatten();
        let c = &mut self.config.ssh.connections[i];
        match parsed {
            Some(t) => {
                c.host = t.host;
                if !t.user.is_empty() {
                    c.user = t.user;
                }
                if t.port != 0 {
                    c.port = t.port;
                }
            }
            None => c.host = v.to_string(),
        }
        let (name, host) = (c.name.clone(), c.host.clone());
        if !host.is_empty() && name.starts_with(tr(NEW_NAME)) {
            let new = self.config.ssh.unique_name(&host, Some(i));
            self.config.ssh.connections[i].name = new.clone();
            self.ssh_renamed(&name, &new);
        }
    }

    /// Voci dei campi con ▾.
    pub(super) fn ssh_choices(&self, id: Id) -> Vec<(String, String)> {
        match id {
            F_GROUP => conn_editor::group_choices(self.config.ssh.group_names()),
            F_IDENTITY => {
                let mut v = vec![(tr("Agente o chiavi predefinite").to_string(), String::new())];
                v.extend(ssh::key_files().into_iter().map(|f| (f.clone(), f)));
                v
            }
            G_KEEPALIVE => KEEPALIVE_STEPS
                .iter()
                .map(|&s| (if s == 0 { tr("Spento").to_string() } else { fill("ogni {} s", &[&s.to_string()]) }, if s == 0 { String::new() } else { s.to_string() }))
                .collect(),
            _ => Vec::new(),
        }
    }

    /// Pulsanti del modulo (anche «Sfoglia…»).
    pub(super) fn ssh_button(&mut self, id: Id) {
        match id {
            B_ADD => self.ssh_add(),
            B_OPEN => {
                let name = match self.ssh_ui.ui.sel() {
                    Sel::Other(j) => self.ssh_ui.imported.get(j).map(|h| h.alias.clone()),
                    _ => self.ssh_conn().map(|(_, c)| c.name.trim().to_string()),
                };
                let Some(name) = name.filter(|n| !n.is_empty()) else { return };
                self.conn_leave();
                self.settings = None;
                self.new_shell(Program::Ssh(name));
            }
            B_DUP => self.ssh_duplicate(),
            B_DELETE => {
                if let Some((i, _)) = self.ssh_conn() {
                    self.ssh_delete(i);
                }
            }
            B_SAVE_PWD => self.ssh_save_password(),
            B_FORGET_PWD => {
                let Some(name) = self.ssh_conn().map(|(_, c)| c.name.clone()) else { return };
                secrets::delete(&ssh::secret_key(&name));
                self.ssh_ui.has_password = false;
                self.status_msg = fill("Password di «{}» dimenticata.", &[&name]);
                self.invalidate();
            }
            B_SAVE_IMPORTED => {
                let Sel::Other(j) = self.ssh_ui.ui.sel() else { return };
                let Some(h) = self.ssh_ui.imported.get(j) else { return };
                let mut c = h.to_connection();
                c.name = self.config.ssh.unique_name(&c.name, None);
                self.config.ssh.connections.push(c);
                self.ssh_save();
                self.conn_edit_new(Page::Ssh, self.config.ssh.connections.len() - 1);
            }
            _ if id == G_EXE + BROWSE => {
                let start = self.config.ssh.executable.clone();
                if let Some(p) = self.win.pick_file("Eseguibile ssh", &start) {
                    self.ssh_apply(G_EXE, &p);
                }
            }
            _ if id == F_IDENTITY + BROWSE => {
                let start = ssh::config_path().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
                if let Some(p) = self.win.pick_file("File della chiave privata", &start) {
                    self.ssh_apply(F_IDENTITY, &p);
                }
            }
            _ => {}
        }
    }

    /// «Nuova»: una connessione vuota nel gruppo della voce selezionata, col nome in modifica.
    pub(super) fn ssh_add(&mut self) {
        let group = self.ssh_conn().map(|(_, c)| c.group.clone()).unwrap_or_default();
        let c = SshConnection { name: self.config.ssh.unique_name(tr(NEW_NAME), None), group, ..Default::default() };
        self.config.ssh.connections.push(c);
        self.ssh_save();
        self.conn_edit_new(Page::Ssh, self.config.ssh.connections.len() - 1);
    }

    pub(super) fn ssh_duplicate(&mut self) {
        let Some((_, c)) = self.ssh_conn() else { return };
        let mut c = c.clone();
        c.name = self.config.ssh.unique_name(&fill("{} (copia)", &[c.name.trim()]), None);
        self.config.ssh.connections.push(c);
        self.ssh_save();
        self.conn_edit_new(Page::Ssh, self.config.ssh.connections.len() - 1);
    }

    pub(super) fn ssh_duplicate_many(&mut self, indices: &[usize]) {
        let sources: Vec<SshConnection> = indices.iter().filter_map(|&i| self.config.ssh.connections.get(i).cloned()).collect();
        if sources.is_empty() {
            return;
        }
        let mut new_keys = Vec::with_capacity(sources.len());
        for mut c in sources {
            c.name = self.config.ssh.unique_name(&fill("{} (copia)", &[c.name.trim()]), None);
            let idx = self.config.ssh.connections.len();
            self.config.ssh.connections.push(c);
            new_keys.push(Sel::Conn(idx).key());
        }
        let n = new_keys.len();
        self.ssh_ui.ui.list.selected = new_keys.clone();
        if let Some(&first) = new_keys.first() {
            self.conn_select(Page::Ssh, Sel::of(first));
        }
        self.ssh_ui.ui.in_form = false;
        self.status_msg = fill("Duplicate {} connessioni SSH.", &[&n.to_string()]);
        self.ssh_save();
    }

    fn ssh_save_password(&mut self) {
        let Some(c) = self.ssh_conn().map(|(_, c)| c.clone()) else { return };
        let label = fill("Password SSH per la connessione «{}» (salvata nella Gestione credenziali)", &[c.name.trim()]);
        let pwd = self.win.prompt_secret("SSH", &label, colors(self.theme));
        self.eat_char();
        let Some(pwd) = pwd else { return };
        match secrets::set(&ssh::secret_key(&c.name), c.user.trim(), &pwd) {
            Ok(()) => {
                self.ssh_ui.has_password = true;
                self.status_msg = fill("Password di «{}» salvata.", &[c.name.trim()]);
            }
            Err(e) => self.status_msg = fill("salvataggio della password: {}", &[&e]),
        }
        self.invalidate();
    }

    /// Una connessione rinominata: i pane aperti con quel nome seguono il nome nuovo (intestazione,
    /// riapertura) e l'eventuale password salvata si sposta sotto il nuovo nome.
    fn ssh_renamed(&mut self, old: &str, new: &str) {
        if let Some(pwd) = secrets::get(&ssh::secret_key(old)) {
            let user = self.ssh_conn().map(|(_, c)| c.user.trim().to_string()).unwrap_or_default();
            if secrets::set(&ssh::secret_key(new), &user, &pwd).is_ok() {
                secrets::delete(&ssh::secret_key(old));
            }
        }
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

    pub(super) fn ssh_delete(&mut self, i: usize) {
        let Some(name) = self.config.ssh.connections.get(i).map(|c| c.name.clone()) else { return };
        let text = fill("Eliminare la connessione «{}»? Le shell già aperte restano aperte.", &[&name]);
        if !self.win.confirm("Elimina connessione SSH", &text, "Elimina", colors(self.theme)) {
            return;
        }
        secrets::delete(&ssh::secret_key(&name));
        self.config.ssh.connections.remove(i);
        self.ssh_ui.ui.list.clear_multi();
        let n = self.config.ssh.connections.len();
        self.conn_select(Page::Ssh, if n == 0 { Sel::General } else { Sel::Conn(i.min(n - 1)) });
        self.ssh_ui.ui.in_form = false;
        self.ssh_save();
    }

    pub(super) fn ssh_delete_many(&mut self, indices: &[usize]) {
        let mut valid: Vec<usize> = indices.iter().copied().filter(|&i| i < self.config.ssh.connections.len()).collect();
        valid.sort_unstable();
        valid.dedup();
        if valid.is_empty() {
            return;
        }
        let text = fill("Eliminare {} connessioni SSH selezionate? Anche le password salvate verranno eliminate.", &[&valid.len().to_string()]);
        if !self.win.confirm("Elimina connessioni SSH", &text, "Elimina", colors(self.theme)) {
            return;
        }
        let first = valid[0];
        for &i in valid.iter().rev() {
            let name = self.config.ssh.connections[i].name.clone();
            secrets::delete(&ssh::secret_key(&name));
            self.config.ssh.connections.remove(i);
        }
        self.ssh_ui.ui.list.clear_multi();
        let n = self.config.ssh.connections.len();
        self.conn_select(Page::Ssh, if n == 0 { Sel::General } else { Sel::Conn(first.min(n - 1)) });
        self.ssh_ui.ui.in_form = false;
        self.status_msg = fill("Eliminate {} connessioni SSH.", &[&valid.len().to_string()]);
        self.ssh_save();
    }

    fn ssh_save(&mut self) {
        if let Err(e) = self.config.save() {
            self.status_msg = fill("salvataggio impostazioni: {}", &[&e.to_string()]);
        }
        self.invalidate();
    }
}

/// Keep-alive: vuoto o un numero di secondi.
fn check_keepalive(v: &str) -> Option<&'static str> {
    if v.trim().is_empty() { None } else { check_number(v) }
}

/// Elenco dei host trovati in `~/.ssh/config` per lo stato vuoto della scheda SSH.
fn imported_list(hosts: &[ImportedHost]) -> String {
    if hosts.is_empty() {
        return tr("nessuna in ~/.ssh/config").to_string();
    }
    hosts
        .iter()
        .map(|h| {
            let sum = h.summary();
            if sum == h.alias { h.alias.clone() } else { format!("{} — {sum}", h.alias) }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keepalive_check() {
        assert!(check_keepalive("").is_none());
        assert!(check_keepalive("30").is_none());
        assert!(check_keepalive("x").is_some());
    }

    #[test]
    fn imported_list_lists_hosts_or_none() {
        assert_eq!(imported_list(&[]), "nessuna in ~/.ssh/config");
        let hosts = [
            ImportedHost { alias: "web".into(), host_name: "web.example.com".into(), user: "deploy".into(), port: 2200 },
            ImportedHost { alias: "pi".into(), ..Default::default() },
        ];
        let text = imported_list(&hosts);
        assert_eq!(text, "web — deploy@web.example.com:2200\npi");
    }
}
