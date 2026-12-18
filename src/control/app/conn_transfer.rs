//! «Importa…» ed «Esporta…» delle connessioni nelle schede «SQL» e «SSH» delle impostazioni: file
//! `.spritzer-connections` (formato e cifratura in src/entity/conn_transfer.rs).
//!
//! Esportazione: tutte le connessioni della scheda (dalle impostazioni generali) o quella
//! selezionata. Le password SQL salvate nella Gestione credenziali si esportano solo se l'utente lo
//! sceglie, cifrate con una password chiesta due volte. Le connessioni SSH non hanno password.
//!
//! Importazione: qualsiasi file di connessioni, da entrambe le schede (SQL e SSH insieme). La
//! password si chiede solo se il file ne contiene; i nomi già usati si rinominano, si sostituiscono
//! o si saltano (una scelta per tutte). Le password decifrate vanno nella Gestione credenziali.

use super::App;
use super::conn_editor::{Page, Sel};
use super::ssh_settings::colors;
use crate::boundary::platform::secrets;
use crate::boundary::platform::window::MessageKind;
use crate::boundary::system::sql as runner;
use crate::boundary::ui::form::{Button, Id, Item, Style, Tone};
use crate::entity::conn_transfer::{self as ct, Bundle, OnConflict, SqlExport};
use crate::entity::i18n::{fill, tr};

/// Pulsanti (comuni alle due schede, fuori dagli id delle schede).
pub(super) const B_IMPORT: Id = 900;
pub(super) const B_EXPORT_ALL: Id = 901;
pub(super) const B_EXPORT_ONE: Id = 902;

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
            Page::Ssh => tr("File .spritzer-connections: solo i dati delle connessioni, mai i file delle chiavi private"),
        };
        vec![
            Item::Section("Importa ed esporta".into()),
            Item::Buttons(vec![Button::new(B_IMPORT, "Importa connessioni…", Style::Normal), Button::new(B_EXPORT_ALL, "Esporta tutte…", Style::Normal).enabled(n > 0)]),
            Item::Note { text: note.to_string(), tone: Tone::Muted, copy: None },
        ]
    }

    /// Pulsanti di importazione ed esportazione; `false` se `id` non è uno di questi.
    pub(super) fn transfer_button(&mut self, p: Page, id: Id) -> bool {
        match id {
            B_IMPORT => self.transfer_import(),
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
                let v: Vec<_> = pick(self.config.ssh.connections.len()).map(|i| self.config.ssh.connections[i].clone()).collect();
                let base = match (one, v.first()) {
                    (Some(_), Some(c)) => c.name.clone(),
                    _ => tr("connessioni-ssh").to_string(),
                };
                (Vec::new(), v, base)
            }
        };
        if sql.is_empty() && ssh.is_empty() {
            return;
        }
        let saved = sql.iter().filter(|e| e.password.is_some()).count();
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

    fn transfer_import(&mut self) {
        let Some(path) = self.win.pick_file("Importa connessioni", &start_dir()) else { return };
        let text = match std::fs::metadata(&path) {
            Ok(m) if m.len() > MAX_FILE => Err(tr("file troppo grande").to_string()),
            Ok(_) => std::fs::read_to_string(&path).map_err(|e| e.to_string()),
            Err(e) => Err(e.to_string()),
        };
        let bundle = match text.and_then(|t| Bundle::parse(&t)) {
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
        let mut passwords: Vec<Option<String>> = vec![None; bundle.sql.len()];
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
                    Some(Ok(p)) => passwords[i] = Some(p),
                    Some(Err(err)) => {
                        let _ = self.win.message(&fill("Password di «{}»: {}", &[e.conn.name.trim(), &err]), MessageKind::Error, colors(self.theme));
                        return;
                    }
                    None => {}
                }
            }
        }
        // Nomi già usati: una scelta per tutti.
        let taken_sql = bundle.sql.iter().filter(|e| self.config.sql.find(e.conn.name.trim()).is_some()).count();
        let taken_ssh = bundle.ssh.iter().filter(|c| self.config.ssh.connections.iter().any(|o| o.name.trim().eq_ignore_ascii_case(c.name.trim()))).count();
        let mut on_conflict = OnConflict::Rename;
        if taken_sql + taken_ssh > 0 {
            let text = fill("{} connessioni del file hanno lo stesso nome di una già salvata. Cosa faccio con quelle?", &[&(taken_sql + taken_ssh).to_string()]);
            on_conflict = match self.win.choose(&text, &["Rinomina", "Sostituisci", "Salta"], colors(self.theme)) {
                Some(0) => OnConflict::Rename,
                Some(1) => OnConflict::Replace,
                Some(_) => OnConflict::Skip,
                None => return,
            };
        }
        let (mut added, mut skipped, mut pwd_errors) = (0usize, 0usize, 0usize);
        for (e, pwd) in bundle.sql.into_iter().zip(passwords) {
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
            if let Some(p) = pwd
                && secrets::set(&runner::secret_key(&c.name), c.user.trim(), &p).is_err()
            {
                pwd_errors += 1;
            }
        }
        for mut c in bundle.ssh {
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
                (Some(i), OnConflict::Replace) => self.config.ssh.connections[i] = c,
                (Some(_), OnConflict::Rename) => {
                    c.name = self.config.ssh.unique_name(&c.name, None);
                    self.config.ssh.connections.push(c);
                }
                (None, _) => self.config.ssh.connections.push(c),
            }
            added += 1;
        }
        if let Err(e) = self.config.save() {
            self.status_msg = fill("salvataggio impostazioni: {}", &[&e.to_string()]);
            return;
        }
        // La connessione selezionata può essere stata sostituita: si rilegge lo stato della scheda.
        self.sql_ui.ui.form.reset();
        self.ssh_ui.ui.form.reset();
        let mut msg = fill("Importate {} connessioni", &[&added.to_string()]);
        if skipped > 0 {
            msg.push_str(&fill(", {} saltate", &[&skipped.to_string()]));
        }
        if pwd_errors > 0 {
            msg.push_str(&fill(", {} password non salvate nella Gestione credenziali", &[&pwd_errors.to_string()]));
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
