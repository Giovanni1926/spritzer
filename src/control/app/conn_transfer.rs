//! «Importa…» ed «Esporta…» delle connessioni nelle schede «SQL» e «SSH» delle impostazioni: file
//! `.spritzer-connections` (formato e cifratura in src/entity/conn_transfer.rs) e importazione
//! diretta da strumenti esterni (SQL Developer, DBeaver, WinSCP, MobaXterm) tramite la modale
//! `ImportPicker` (src/boundary/ui/import_picker.rs).
//!
//! Esportazione: tutte le connessioni della scheda (dalle impostazioni generali) o quella
//! selezionata. Le password SQL e SSH salvate nella Gestione credenziali si esportano solo se
//! l'utente lo sceglie, cifrate con una password chiesta due volte.
//!
//! Importazione: qualsiasi file di connessioni, da entrambe le schede (SQL e SSH insieme), oppure
//! direttamente da un'applicazione installata. Le password decifrate vanno nella Gestione
//! credenziali di Windows.

use super::App;
use super::conn_editor::{Page, Sel};
use super::ssh_settings::colors;
use crate::boundary::platform::secrets;
use crate::boundary::platform::window::MessageKind;
use crate::boundary::system::conn_import as importer;
use crate::boundary::system::sql as runner;
use crate::boundary::system::ssh;
use crate::boundary::ui::form::{Button, Id, Item, Style, Tone};
use crate::boundary::ui::import_picker::{CandidateKind, ImportCandidate, ImportEvent, ImportPicker};
use crate::entity::conn_import::{self, Secrets, Source};
use crate::entity::conn_transfer::{self as ct, Bundle, OnConflict, SqlExport, SshExport};
use crate::entity::i18n::{fill, tr};

/// Connessioni già lette e decifrate, in attesa che l'utente scelga quali importare nella modale.
pub(super) struct PendingImport {
    sql_page: bool,
    sql: Vec<SqlExport>,
    ssh: Vec<SshExport>,
    undecrypted: usize,
}

/// Pulsanti (comuni alle due schede, fuori dagli id delle schede).
pub(super) const B_IMPORT: Id = 900;
pub(super) const B_EXPORT_ALL: Id = 901;
pub(super) const B_EXPORT_ONE: Id = 902;
pub(super) const B_IMPORT_APP: Id = 903;

/// File più grande che si accetta in importazione.
const MAX_FILE: u64 = 16 * 1024 * 1024;

/// Byte casuali del sistema.
fn random(buf: &mut [u8]) {
    getrandom::fill(buf).expect("generatore casuale del sistema non disponibile");
}

/// Nome di file proposto: `nome` senza i caratteri che Windows non accetta.
fn file_name(base: &str) -> String {
    let clean: String = base.trim().chars().map(|c| if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || c.is_control() { '_' } else { c }).collect();
    let clean = if clean.trim().is_empty() { "connessioni".to_string() } else { clean };
    format!("{clean}.{}", ct::EXTENSION)
}

/// Cartella di partenza delle finestre dei file: i Documenti dell'utente.
fn start_dir() -> String {
    let home = std::env::var("USERPROFILE").unwrap_or_default();
    let docs = std::path::Path::new(&home).join("Documents");
    if docs.is_dir() { docs.to_string_lossy().into_owned() } else { home }
}

impl App {
    /// Voci «Importa ed esporta» per le impostazioni generali della scheda.
    pub(super) fn transfer_items(&self, p: Page) -> Vec<Item> {
        let n = match p {
            Page::Sql => self.config.sql.connections.len(),
            Page::Ssh => self.config.ssh.connections.len(),
            Page::General | Page::Sandbox | Page::Workspace => return Vec::new(),
        };
        let note = match p {
            Page::General | Page::Sandbox | Page::Workspace => "",
            Page::Sql => tr("File .spritzer-connections: le password salvate si possono includere, cifrate con una password scelta all'esportazione"),
            Page::Ssh => tr("File .spritzer-connections: le password salvate si possono includere cifrate; i file delle chiavi private non vengono mai esportati"),
        };
        let buttons = vec![
            Button::new(B_IMPORT_APP, "Importa da un'app…", Style::Primary),
            Button::new(B_IMPORT, "Importa da file…", Style::Normal),
            Button::new(B_EXPORT_ALL, "Esporta tutte…", Style::Normal).enabled(n > 0),
        ];
        let apps = importer::available(matches!(p, Page::Sql));
        let app_note = if !apps.is_empty() {
            let names: Vec<&str> = apps.iter().map(|s| s.label()).collect();
            fill("Rilevate su questo PC: {} (con importazione delle password salvate).", &[&names.join(", ")])
        } else {
            let all: Vec<&str> = Source::all_for(matches!(p, Page::Sql)).iter().map(|s| s.label()).collect();
            fill("Supporta l'importazione diretta (con password) da {} oppure da file esportati.", &[&all.join(", ")])
        };
        vec![
            Item::Section("Importa ed esporta".into()),
            Item::Buttons(buttons),
            Item::Note { text: app_note, tone: Tone::Muted, copy: None },
            Item::Note { text: note.to_string(), tone: Tone::Muted, copy: None },
        ]
    }

    /// Pulsanti di importazione ed esportazione; `false` se `id` non è uno di questi.
    pub(super) fn transfer_button(&mut self, p: Page, id: Id) -> bool {
        match id {
            B_IMPORT => self.transfer_import(),
            B_IMPORT_APP => self.transfer_import_app(p),
            B_EXPORT_ALL => self.transfer_export(p, None),
            B_EXPORT_ONE => {
                let sel = self.cui(p).sel();
                let Sel::Conn(i) = sel else { return true };
                self.transfer_export(p, Some(i));
            }
            _ => return false,
        }
        self.invalidate();
        true
    }

    /// Chiede una password mascherata; `None` se annullata.
    fn transfer_secret(&mut self, label: &str) -> Option<String> {
        let v = self.win.prompt_secret("Connessioni", label, colors(self.theme));
        self.eat_char();
        v.filter(|s| !s.is_empty())
    }

    fn transfer_export(&mut self, p: Page, one: Option<usize>) {
        let pick = |n: usize| (0..n).filter(move |i| one.is_none_or(|o| o == *i));
        let (sql, ssh, base) = match p {
            Page::General | Page::Sandbox | Page::Workspace => return,
            Page::Sql => {
                let v: Vec<SqlExport> = pick(self.config.sql.connections.len())
                    .map(|i| {
                        let conn = self.config.sql.connections[i].clone();
                        let password = secrets::get(&runner::secret_key(&conn.name));
                        SqlExport { conn, password }
                    })
                    .collect();
                let base = match (one, v.first()) {
                    (Some(_), Some(e)) => e.conn.name.clone(),
                    _ => tr("connessioni-sql").to_string(),
                };
                (v, Vec::new(), base)
            }
            Page::Ssh => {
                let v: Vec<SshExport> = pick(self.config.ssh.connections.len())
                    .map(|i| {
                        let conn = self.config.ssh.connections[i].clone();
                        let password = secrets::get(&ssh::secret_key(&conn.name));
                        SshExport { conn, password }
                    })
                    .collect();
                let base = match (one, v.first()) {
                    (Some(_), Some(e)) => e.conn.name.clone(),
                    _ => tr("connessioni-ssh").to_string(),
                };
                (Vec::new(), v, base)
            }
        };
        if sql.is_empty() && ssh.is_empty() {
            return;
        }
        let saved = sql.iter().filter(|e| e.password.is_some()).count() + ssh.iter().filter(|e| e.password.is_some()).count();
        let mut password = None;
        if saved > 0 {
            let text = fill("{} connessioni hanno una password salvata. Esportarle? Saranno cifrate con una password che scegli ora e che servirà per importarle.", &[&saved.to_string()]);
            match self.win.choose(&text, &["Con le password", "Senza password"], colors(self.theme)) {
                Some(0) => {
                    let Some(a) = self.transfer_secret(tr("Password per cifrare le password esportate")) else { return };
                    let Some(b) = self.transfer_secret(tr("Ripeti la password")) else { return };
                    if a != b {
                        let _ = self.win.message(tr("Le due password non coincidono: esportazione annullata."), MessageKind::Warning, colors(self.theme));
                        return;
                    }
                    password = Some(a);
                }
                Some(_) => {}
                None => return,
            }
        }
        let Some(path) = self.win.save_file("Esporta connessioni", &start_dir(), &file_name(&base)) else { return };
        let (n_sql, n_ssh) = (sql.len(), ssh.len());
        let with_pwd = password.is_some();
        let bundle = ct::build(sql, ssh, password.as_deref(), ct::KDF_ROUNDS, &mut random);
        match std::fs::write(&path, bundle.to_json()) {
            Ok(()) => {
                let what = if n_sql > 0 { fill("{} connessioni SQL", &[&n_sql.to_string()]) } else { fill("{} connessioni SSH", &[&n_ssh.to_string()]) };
                let pwd = if with_pwd { tr(" (password cifrate)") } else { "" };
                self.status_msg = fill("Esportate {}{} in {}", &[&what, pwd, &path]);
            }
            Err(e) => self.status_msg = fill("esportazione delle connessioni: {}", &[&e.to_string()]),
        }
    }

    /// «Importa connessioni…»: un file del formato nativo o di un altro strumento (riconosciuto dal
    /// contenuto).
    fn transfer_import(&mut self) {
        let Some(path) = self.win.pick_file("Importa connessioni", &start_dir()) else { return };
        let text = match std::fs::metadata(&path) {
            Ok(m) if m.len() > MAX_FILE => Err(tr("file troppo grande").to_string()),
            Ok(_) => std::fs::read_to_string(&path).map_err(|e| e.to_string()),
            Err(e) => Err(e.to_string()),
        };
        let text = match text {
            Ok(t) => t,
            Err(e) => {
                let _ = self.win.message(&fill("Importazione non riuscita: {}", &[&e]), MessageKind::Error, colors(self.theme));
                return;
            }
        };
        match conn_import::detect(&text) {
            None => self.import_native(&text),
            Some(source) => self.import_from(source, &text),
        }
    }

    /// «Importa da un'app…»: apre la modale con le applicazioni supportate e le relative anteprime.
    fn transfer_import_app(&mut self, p: Page) {
        let sql = matches!(p, Page::Sql);
        let probes = importer::probe(sql);
        self.import_picker = Some(ImportPicker::new(sql, probes));
        self.invalidate();
    }

    pub(super) fn import_picker_key(&mut self, vk: u16) {
        let Some(p) = self.import_picker.as_mut() else { return };
        let ev = p.key(vk);
        if ev == ImportEvent::None {
            self.invalidate();
        } else {
            self.import_picker_event(ev);
        }
    }

    pub(super) fn import_picker_click(&mut self, x: f32, y: f32) -> bool {
        let bounds = self.client_dip();
        let Some(p) = self.import_picker.as_mut() else { return false };
        let ev = p.click(x, y, bounds);
        if ev == ImportEvent::None {
            self.invalidate();
        } else {
            self.import_picker_event(ev);
        }
        true
    }

    pub(super) fn import_picker_move(&mut self, x: f32, y: f32) {
        let bounds = self.client_dip();
        if let Some(p) = self.import_picker.as_mut()
            && p.mouse_move(x, y, bounds)
        {
            self.invalidate();
        }
    }

    pub(super) fn import_picker_wheel(&mut self, delta: i32) {
        let bounds = self.client_dip();
        if let Some(p) = self.import_picker.as_mut()
            && p.wheel(delta, bounds)
        {
            self.invalidate();
        }
    }

    fn import_picker_event(&mut self, ev: ImportEvent) {
        match ev {
            ImportEvent::None => {}
            ImportEvent::Close => {
                self.import_picker = None;
                self.pending_import = None;
                self.invalidate();
            }
            ImportEvent::FromFile => {
                self.import_picker = None;
                self.pending_import = None;
                self.invalidate();
                self.transfer_import();
            }
            ImportEvent::Back => {
                let sql_page = self.pending_import.as_ref().map(|p| p.sql_page).or_else(|| self.import_picker.as_ref().map(|p| p.sql)).unwrap_or(true);
                self.pending_import = None;
                self.import_picker = Some(ImportPicker::new(sql_page, importer::probe(sql_page)));
                self.invalidate();
            }
            ImportEvent::PickApp(source) => {
                let sql_page = self.import_picker.as_ref().map(|p| p.sql).unwrap_or(true);
                self.import_from_app(source, sql_page);
            }
            ImportEvent::Confirm(chosen) => {
                self.import_picker = None;
                self.invalidate();
                if let Some(pending) = self.pending_import.take() {
                    let sql_len = pending.sql.len();
                    let mut sql_pick = Vec::new();
                    let mut ssh_pick = Vec::new();
                    let mut sql_all: Vec<Option<SqlExport>> = pending.sql.into_iter().map(Some).collect();
                    let mut ssh_all: Vec<Option<SshExport>> = pending.ssh.into_iter().map(Some).collect();
                    for idx in chosen {
                        if idx < sql_len {
                            if let Some(e) = sql_all[idx].take() {
                                sql_pick.push(e);
                            }
                        } else if let Some(e) = ssh_all.get_mut(idx - sql_len).and_then(Option::take) {
                            ssh_pick.push(e);
                        }
                    }
                    if !sql_pick.is_empty() || !ssh_pick.is_empty() {
                        self.apply_import(sql_pick, ssh_pick, pending.undecrypted);
                    }
                }
            }
        }
    }

    /// Apre lo step 2 della modale per scegliere quali connessioni importare.
    fn open_import_selection(&mut self, source_label: &str, sql_page: bool, can_back: bool, sql: Vec<SqlExport>, ssh: Vec<SshExport>, undecrypted: usize) {
        let mut candidates = Vec::with_capacity(sql.len() + ssh.len());
        for e in &sql {
            candidates.push(ImportCandidate {
                name: e.conn.name.trim().to_string(),
                sub: e.conn.summary(),
                group: e.conn.group.trim().to_string(),
                kind: CandidateKind::Sql,
                has_password: e.password.is_some(),
                checked: true,
            });
        }
        for e in &ssh {
            candidates.push(ImportCandidate {
                name: e.conn.name.trim().to_string(),
                sub: e.conn.summary(),
                group: e.conn.group.trim().to_string(),
                kind: CandidateKind::Ssh,
                has_password: e.password.is_some(),
                checked: true,
            });
        }
        self.pending_import = Some(PendingImport { sql_page, sql, ssh, undecrypted });
        self.import_picker = Some(ImportPicker::for_selection(sql_page, source_label.to_string(), candidates, can_back));
        self.invalidate();
    }

    fn import_from_app(&mut self, source: Source, sql_page: bool) {
        let readout = match importer::read(source) {
            Ok(r) => r,
            Err(e) => {
                self.import_picker = None;
                let _ = self.win.message(&fill("Importazione non riuscita: {}", &[&e]), MessageKind::Error, colors(self.theme));
                return;
            }
        };
        match conn_import::parse(source, &readout.text, readout.secrets()) {
            Ok(imported) if imported.sql.is_empty() && imported.ssh.is_empty() => {
                self.import_picker = None;
                self.status_msg = fill("Nessuna connessione trovata in {}.", &[source.label()]);
                self.invalidate();
            }
            Ok(imported) => self.open_import_selection(source.label(), sql_page, true, imported.sql, imported.ssh, imported.undecrypted),
            Err(e) => {
                self.import_picker = None;
                let _ = self.win.message(&fill("Importazione non riuscita: {}", &[&e]), MessageKind::Error, colors(self.theme));
            }
        }
    }

    /// File di un altro strumento già letto. Se è di SQL Developer con password cifrate con una
    /// password dell'utente (file esportato), la chiede per decifrarle.
    fn import_from(&mut self, source: Source, text: &str) {
        let mut imported = match conn_import::parse(source, text, Secrets::default()) {
            Ok(i) => i,
            Err(e) => {
                let _ = self.win.message(&fill("Importazione non riuscita: {}", &[&e]), MessageKind::Error, colors(self.theme));
                return;
            }
        };
        if imported.sql.is_empty() && imported.ssh.is_empty() {
            self.status_msg = tr("Il file non contiene connessioni.").into();
            return;
        }
        if source == Source::SqlDeveloper && imported.undecrypted > 0 {
            let q = fill("Il file ha {} password cifrate. Inserisco la password scelta all'esportazione per decifrarle?", &[&imported.undecrypted.to_string()]);
            if self.win.choose(&q, &["Inserisci la password", "Importa senza password"], colors(self.theme)) == Some(0) {
                let mut label = tr("Password scelta all'esportazione in SQL Developer").to_string();
                while let Some(pwd) = self.transfer_secret(&label) {
                    let re = conn_import::parse(source, text, Secrets { user_password: Some(&pwd), ..Default::default() }).unwrap_or_default();
                    if re.undecrypted < imported.undecrypted {
                        imported = re;
                        break;
                    }
                    label = fill("{}: riprova", &[tr("password errata")]);
                }
            }
        }
        let sql_page = !imported.sql.is_empty();
        self.open_import_selection(source.label(), sql_page, false, imported.sql, imported.ssh, imported.undecrypted);
    }

    /// File del formato nativo `.spritzer-connections`.
    fn import_native(&mut self, text: &str) {
        let bundle = match Bundle::parse(text) {
            Ok(b) => b,
            Err(e) => {
                let _ = self.win.message(&fill("Importazione non riuscita: {}", &[&e]), MessageKind::Error, colors(self.theme));
                return;
            }
        };
        if bundle.sql.is_empty() && bundle.ssh.is_empty() {
            self.status_msg = tr("Il file non contiene connessioni.").into();
            return;
        }
        // Password: chiesta finché non è giusta (o si annulla); decifrate tutte prima di toccare
        // le impostazioni, così un errore non lascia un'importazione a metà.
        let mut sql_pwds: Vec<Option<String>> = vec![None; bundle.sql.len()];
        let mut ssh_pwds: Vec<Option<String>> = vec![None; bundle.ssh.len()];
        if bundle.has_passwords() {
            let mut label = tr("Password scelta all'esportazione (per decifrare le password del file)").to_string();
            let key = loop {
                let Some(pwd) = self.transfer_secret(&label) else { return };
                match bundle.unlock(&pwd) {
                    Ok(k) => break k,
                    Err(e) => label = fill("{}: riprova", &[&e]),
                }
            };
            for (i, e) in bundle.sql.iter().enumerate() {
                match e.password(&key) {
                    Some(Ok(p)) => sql_pwds[i] = Some(p),
                    Some(Err(err)) => {
                        let _ = self.win.message(&fill("Password di «{}»: {}", &[e.conn.name.trim(), &err]), MessageKind::Error, colors(self.theme));
                        return;
                    }
                    None => {}
                }
            }
            for (i, e) in bundle.ssh.iter().enumerate() {
                match e.password(&key) {
                    Some(Ok(p)) => ssh_pwds[i] = Some(p),
                    Some(Err(err)) => {
                        let _ = self.win.message(&fill("Password di «{}»: {}", &[e.conn.name.trim(), &err]), MessageKind::Error, colors(self.theme));
                        return;
                    }
                    None => {}
                }
            }
        }
        let sql: Vec<SqlExport> = bundle.sql.into_iter().zip(sql_pwds).map(|(e, password)| SqlExport { conn: e.conn, password }).collect();
        let ssh: Vec<SshExport> = bundle.ssh.into_iter().zip(ssh_pwds).map(|(e, password)| SshExport { conn: e.conn, password }).collect();
        let sql_page = !sql.is_empty();
        self.open_import_selection(tr("File .spritzer-connections"), sql_page, false, sql, ssh, 0);
    }

    /// Fonde nelle impostazioni le connessioni importate (SQL e SSH, con password in chiaro già
    /// pronte), gestendo i nomi già usati con una scelta per tutte, poi salva e aggiorna le schede.
    /// `undecrypted` = password del file che non si sono potute decifrare (solo per il messaggio).
    fn apply_import(&mut self, sql: Vec<SqlExport>, ssh: Vec<SshExport>, undecrypted: usize) {
        // Nomi già usati: una scelta per tutti.
        let taken_sql = sql.iter().filter(|e| self.config.sql.find(e.conn.name.trim()).is_some()).count();
        let taken_ssh = ssh.iter().filter(|e| self.config.ssh.connections.iter().any(|o| o.name.trim().eq_ignore_ascii_case(e.conn.name.trim()))).count();
        let mut on_conflict = OnConflict::Rename;
        if taken_sql + taken_ssh > 0 {
            let text = fill("{} connessioni hanno lo stesso nome di una già salvata. Cosa faccio con quelle?", &[&(taken_sql + taken_ssh).to_string()]);
            on_conflict = match self.win.choose(&text, &["Rinomina", "Sostituisci", "Salta"], colors(self.theme)) {
                Some(0) => OnConflict::Rename,
                Some(1) => OnConflict::Replace,
                Some(_) => OnConflict::Skip,
                None => return,
            };
        }
        let (mut added, mut skipped, mut pwd_saved, mut pwd_errors) = (0usize, 0usize, 0usize, 0usize);
        for e in sql {
            let pwd = e.password;
            let mut c = e.conn;
            c.name = c.name.trim().to_string();
            if c.name.is_empty() {
                skipped += 1;
                continue;
            }
            let existing = self.config.sql.connections.iter().position(|o| o.name.trim().eq_ignore_ascii_case(&c.name));
            match (existing, on_conflict) {
                (Some(_), OnConflict::Skip) => {
                    skipped += 1;
                    continue;
                }
                (Some(i), OnConflict::Replace) => {
                    let old = self.config.sql.connections[i].name.clone();
                    runner::close(&old);
                    if old != c.name {
                        secrets::delete(&runner::secret_key(&old));
                    }
                    self.config.sql.connections[i] = c.clone();
                }
                (Some(_), OnConflict::Rename) => {
                    c.name = self.config.sql.unique_name(&c.name, None);
                    self.config.sql.connections.push(c.clone());
                }
                (None, _) => self.config.sql.connections.push(c.clone()),
            }
            added += 1;
            if let Some(p) = pwd {
                match secrets::set(&runner::secret_key(&c.name), c.user.trim(), &p) {
                    Ok(()) => pwd_saved += 1,
                    Err(_) => pwd_errors += 1,
                }
            }
        }
        for e in ssh {
            let pwd = e.password;
            let mut c = e.conn;
            c.name = c.name.trim().to_string();
            if c.name.is_empty() {
                skipped += 1;
                continue;
            }
            let existing = self.config.ssh.connections.iter().position(|o| o.name.trim().eq_ignore_ascii_case(&c.name));
            match (existing, on_conflict) {
                (Some(_), OnConflict::Skip) => {
                    skipped += 1;
                    continue;
                }
                (Some(i), OnConflict::Replace) => {
                    let old = self.config.ssh.connections[i].name.clone();
                    if old != c.name {
                        secrets::delete(&ssh::secret_key(&old));
                    }
                    self.config.ssh.connections[i] = c.clone();
                }
                (Some(_), OnConflict::Rename) => {
                    c.name = self.config.ssh.unique_name(&c.name, None);
                    self.config.ssh.connections.push(c.clone());
                }
                (None, _) => self.config.ssh.connections.push(c.clone()),
            }
            added += 1;
            if let Some(p) = pwd {
                match secrets::set(&ssh::secret_key(&c.name), c.user.trim(), &p) {
                    Ok(()) => pwd_saved += 1,
                    Err(_) => pwd_errors += 1,
                }
            }
        }
        if let Err(e) = self.config.save() {
            self.status_msg = fill("salvataggio impostazioni: {}", &[&e.to_string()]);
            return;
        }
        // La connessione selezionata può essere stata sostituita: si rilegge lo stato della scheda.
        self.sql_ui.ui.form.reset();
        self.ssh_ui.ui.form.reset();
        self.sql_selected();
        self.ssh_selected();
        let mut msg = fill("Importate {} connessioni", &[&added.to_string()]);
        if pwd_saved > 0 {
            msg.push_str(&fill(" ({} password salvate)", &[&pwd_saved.to_string()]));
        }
        if skipped > 0 {
            msg.push_str(&fill(", {} saltate", &[&skipped.to_string()]));
        }
        if pwd_errors > 0 {
            msg.push_str(&fill(", {} password non salvate nella Gestione credenziali", &[&pwd_errors.to_string()]));
        }
        if undecrypted > 0 {
            msg.push_str(&fill(", {} password non decifrate (importate senza)", &[&undecrypted.to_string()]));
        }
        self.status_msg = msg;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nome_del_file() {
        assert_eq!(file_name("prod"), "prod.spritzer-connections");
        assert_eq!(file_name("a/b:c"), "a_b_c.spritzer-connections");
        assert_eq!(file_name("  "), "connessioni.spritzer-connections");
    }
}
