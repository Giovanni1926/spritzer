//! Oscuramento per valore esatto dei segreti noti: variabili `$env` segrete degli agenti
//! (`agent_env`) e password/stringhe di connessione SQL (`sql`).
//!
//! Un segreto noto si sostituisce sempre, anche se debole, con il nome al posto del valore
//! (`‹DB_PASSWORD›`, `‹prova›`). I valori stanno solo in memoria e solo durante l'analisi:
//! `Debug` li nasconde e il risultato ([`Masked`]) riporta solo i nomi oscurati, mai i valori.
//! La pipeline della finestra del prompt maschera il testo prima di ogni riduzione
//! ([`KnownSecrets::mask_pasted`]): un colore ANSI o un `\r` in mezzo al valore, o la forma
//! con gli escape del JSON, non lo fanno passare.

use crate::entity::agent_env::AgentEnv;
use crate::entity::sql::SqlConnection;
use std::fmt;
use std::ops::Range;

/// Delimitatori dell'etichetta che sostituisce il valore.
pub const OPEN: char = '‹';
pub const CLOSE: char = '›';

/// Un segreto noto: nome (etichetta) e valore da oscurare. `Debug` non mostra il valore.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret {
    name: String,
    value: String,
}

impl Secret {
    /// Crea un segreto noto; `None` se il nome è vuoto o il valore è vuoto.
    pub fn new(name: &str, value: &str) -> Option<Self> {
        if name.trim().is_empty() || value.is_empty() {
            return None;
        }
        Some(Self { name: name.to_string(), value: value.to_string() })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    fn value(&self) -> &str {
        &self.value
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Secret").field("name", &self.name).field("value", &"<nascosto>").finish()
    }
}

/// Insieme dei segreti noti, tenuto solo in memoria durante l'analisi.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct KnownSecrets {
    secrets: Vec<Secret>,
}

impl fmt::Debug for KnownSecrets {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names: Vec<&str> = self.secrets.iter().map(|s| s.name()).collect();
        f.debug_struct("KnownSecrets").field("names", &names).finish()
    }
}

impl KnownSecrets {
    pub fn new() -> Self {
        Self::default()
    }

    /// Aggiunge un segreto noto (nome vuoto, valore vuoto o nome vuoto vengono ignorati).
    pub fn push(&mut self, name: &str, value: &str) {
        if let Some(s) = Secret::new(name, value) {
            self.secrets.push(s);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.secrets.is_empty()
    }

    pub fn len(&self) -> usize {
        self.secrets.len()
    }

    /// Nomi dei segreti noti, senza i valori.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.secrets.iter().map(|s| s.name())
    }

    /// Aggiunge le variabili `$env` segrete in uso (`AgentEnv::secret_values`).
    pub fn add_agent_env(&mut self, env: &AgentEnv) {
        for (name, value) in env.secret_values() {
            self.push(&name, &value);
        }
    }

    /// Aggiunge le password (lette da `password_of` per nome di connessione) e le stringhe di
    /// connessione complete delle connessioni SQL.
    pub fn add_sql_connections(&mut self, connections: &[SqlConnection], password_of: &dyn Fn(&str) -> Option<String>) {
        for c in connections {
            let pwd = password_of(&c.name);
            for (name, value) in c.secret_values(pwd.as_deref()) {
                self.push(&name, &value);
            }
        }
    }

    /// Raccoglie i segreti noti dai punti esistenti: variabili `$env` degli agenti e connessioni
    /// SQL (con `password_of` che fornisce la password salvata per nome).
    pub fn collect(env: &AgentEnv, connections: &[SqlConnection], password_of: &dyn Fn(&str) -> Option<String>) -> Self {
        let mut out = Self::new();
        out.add_agent_env(env);
        out.add_sql_connections(connections, password_of);
        out
    }

    /// Oscura nel testo ogni occorrenza esatta dei valori noti con `‹nome›`, scegliendo la
    /// corrispondenza più lunga all'inizio di ogni posizione. Il confronto è esatto (sensibile
    /// alle maiuscole) ma salta sequenze ANSI e `\r`; vale anche per la forma JSON del valore.
    /// Le etichette già presenti non vengono toccate, quindi oscurare due volte non cambia
    /// nulla. Ritorna il testo e i nomi distinti oscurati, in ordine.
    pub fn obscure(&self, text: &str) -> Masked {
        let (spans, names) = self.spans(text);
        Masked { text: replace(text, &spans), names }
    }

    /// Come [`KnownSecrets::obscure`], spostando gli intervalli incollati (byte) sul testo
    /// oscurato: un estremo caduto dentro un valore si allarga all'etichetta intera.
    pub fn mask_pasted(&self, text: &str, pasted: &[Range<usize>]) -> (Masked, Vec<Range<usize>>) {
        let (spans, names) = self.spans(text);
        let map = |p: usize, end: bool| {
            let mut delta = 0isize;
            for (r, label) in &spans {
                if p <= r.start {
                    break;
                }
                if p < r.end {
                    let start = (r.start as isize + delta) as usize;
                    return if end { start + label.len() } else { start };
                }
                delta += label.len() as isize - r.len() as isize;
            }
            (p as isize + delta) as usize
        };
        let pasted = pasted.iter().map(|r| map(r.start, false)..map(r.end, true)).collect();
        (Masked { text: replace(text, &spans), names }, pasted)
    }

    /// Tratti di `text` da sostituire, in ordine, ciascuno con la sua etichetta, e i nomi.
    fn spans(&self, text: &str) -> (Vec<(Range<usize>, String)>, Vec<String>) {
        let (mut spans, mut names) = (Vec::new(), Vec::<String>::new());
        if self.secrets.is_empty() {
            return (spans, names);
        }
        // Forme da cercare: il valore e, se diverso, come compare dentro una stringa JSON.
        let mut forms: Vec<(Vec<u8>, &str)> = Vec::new();
        for s in &self.secrets {
            let plain = s.value().replace('\r', "");
            let json = serde_json::to_string(&plain).ok().map(|j| j[1..j.len() - 1].to_string());
            for form in [Some(plain), json].into_iter().flatten() {
                if !form.is_empty() && !forms.iter().any(|(f, n)| f == form.as_bytes() && *n == s.name()) {
                    forms.push((form.into_bytes(), s.name()));
                }
            }
        }
        forms.sort_by_key(|(f, _)| std::cmp::Reverse(f.len()));
        let labels: Vec<String> = self.secrets.iter().map(|s| format!("{OPEN}{}{CLOSE}", s.name())).collect();
        let (visible, at) = visible_bytes(text);
        let mut i = 0;
        while i < visible.len() {
            let rest = &visible[i..];
            if let Some(l) = labels.iter().find(|l| rest.starts_with(l.as_bytes())) {
                i += l.len();
            } else if let Some((form, name)) = forms.iter().find(|(f, _)| rest.starts_with(f)) {
                let last = at[i + form.len() - 1];
                spans.push((at[i]..last + 1, format!("{OPEN}{name}{CLOSE}")));
                if !names.iter().any(|n| n == name) {
                    names.push((*name).to_string());
                }
                i += form.len();
            } else {
                i += 1;
            }
        }
        (spans, names)
    }
}

/// Byte del testo senza sequenze di escape ANSI e `\r`, con la posizione originale di ciascuno.
fn visible_bytes(text: &str) -> (Vec<u8>, Vec<usize>) {
    let b = text.as_bytes();
    let (mut out, mut at) = (Vec::with_capacity(b.len()), Vec::with_capacity(b.len()));
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'\r' => i += 1,
            0x1b => match b.get(i + 1) {
                // CSI: fino al byte finale.
                Some(b'[') => {
                    i += 2;
                    while i < b.len() && !(0x40..=0x7e).contains(&b[i]) {
                        i += 1;
                    }
                    i += 1;
                }
                // OSC: fino a BEL o ESC \.
                Some(b']') => {
                    i += 2;
                    while i < b.len() && b[i] != 0x07 && b[i] != 0x1b {
                        i += 1;
                    }
                    i += if b.get(i) == Some(&0x1b) { 2 } else { 1 };
                }
                Some(b'(' | b')') => i += 3,
                _ => i += 1,
            },
            c => {
                out.push(c);
                at.push(i);
                i += 1;
            }
        }
    }
    (out, at)
}

fn replace(text: &str, spans: &[(Range<usize>, String)]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut from = 0;
    for (r, label) in spans {
        out.push_str(&text[from..r.start]);
        out.push_str(label);
        from = r.end;
    }
    out.push_str(&text[from..]);
    out
}

/// Testo oscurato e nomi dei segreti che sono comparsi (mai i valori).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Masked {
    pub text: String,
    /// Nomi distinti dei segreti oscurati, in ordine di prima comparsa.
    pub names: Vec<String>,
}

impl Masked {
    pub fn changed(&self) -> bool {
        !self.names.is_empty()
    }
}

/// Scorciatoia: [`KnownSecrets::obscure`].
pub fn obscure(text: &str, secrets: &KnownSecrets) -> Masked {
    secrets.obscure(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::agent_env::{AgentEnv, EnvVar, Profile, Target};

    fn secrets(pairs: &[(&str, &str)]) -> KnownSecrets {
        let mut s = KnownSecrets::new();
        for (n, v) in pairs {
            s.push(n, v);
        }
        s
    }

    #[test]
    fn obscures_exact_value_with_name_log_case() {
        let s = secrets(&[("DB_PASSWORD", "estate2024")]);
        let m = obscure("Connection failed: password=estate2024", &s);
        assert_eq!(m.text, "Connection failed: password=‹DB_PASSWORD›");
        assert_eq!(m.names, ["DB_PASSWORD"]);
        assert!(m.changed());
        // Il valore non compare nel Debug né nell'elenco dei nomi.
        assert!(!format!("{s:?}").contains("estate2024"));
        assert!(!format!("{m:?}").contains("estate2024"));
        assert!(!m.names.iter().any(|n| n == "estate2024"));
    }

    #[test]
    fn obscures_weak_short_and_repeated_values() {
        let s = secrets(&[("PW", "a"), ("T", "123")]);
        let m = obscure("a 123 a", &s);
        assert_eq!(m.text, "‹PW› ‹T› ‹PW›");
        assert_eq!(m.names, ["PW", "T"]);
    }

    #[test]
    fn longest_match_wins_and_labels_are_not_reprocessed() {
        let s = secrets(&[("SHORT", "abc"), ("LONG", "abcdef")]);
        assert_eq!(obscure("abcdef abc", &s).text, "‹LONG› ‹SHORT›");
        // Un segreto non riscrive l'etichetta appena inserita.
        let s = secrets(&[("NOME", "X"), ("ALTRO", "NOME")]);
        assert_eq!(obscure("X NOME", &s).text, "‹NOME› ‹ALTRO›");
    }

    #[test]
    fn exact_match_inside_longer_token_and_unicode() {
        let s = secrets(&[("PWD", "è;2")]);
        let m = obscure("ok è;2 fine è;20", &s);
        assert_eq!(m.text, "ok ‹PWD› fine ‹PWD›0");
        assert_eq!(m.names, ["PWD"]);
    }

    #[test]
    fn empty_and_invalid_secrets_are_ignored() {
        let mut s = KnownSecrets::new();
        s.push("NOME", "");
        s.push("", "valore");
        s.push("  ", "valore");
        assert!(s.is_empty());
        assert_eq!(obscure("testo", &s), Masked { text: "testo".into(), names: vec![] });
        assert!(!obscure("testo", &s).changed());
    }

    #[test]
    fn collects_agent_env_and_sql_secrets() {
        let mut env = AgentEnv::default();
        env.vars = vec![
            EnvVar { secret: true, ..EnvVar::new("DB_PASSWORD", "estate2024") },
            EnvVar { secret: false, ..EnvVar::new("PLAIN", "visibile") },
        ];
        env.profiles = vec![Profile { name: "dev".into(), vars: vec![EnvVar { secret: true, ..EnvVar::new("API_KEY", "sk-prova") }] }];
        env.active = Some("dev".into());
        let conns = vec![SqlConnection {
            name: "prova".into(),
            driver: "PostgreSQL Unicode".into(),
            server: "pg".into(),
            user: "u".into(),
            ..SqlConnection::default()
        }];
        let lookup = |name: &str| if name == "prova" { Some("s3greto;1".to_string()) } else { None };
        let known = KnownSecrets::collect(&env, &conns, &lookup);
        // Password da sola, stringa di connessione completa (senza password, come la mostra
        // l'anteprima, più PWD tra graffe) e nessun valore dentro l'elenco dei nomi.
        let sql_vals = conns[0].secret_values(Some("s3greto;1"));
        assert_eq!(sql_vals[0], ("prova".into(), "s3greto;1".into()));
        assert_eq!(sql_vals[1], ("prova".into(), format!("{};PWD={{s3greto;1}}", conns[0].connection_string())));
        assert_eq!(sql_vals.len(), 2);
        assert!(!known.names().any(|n| n == "estate2024" || n == "s3greto;1"));
        assert_eq!(known.names().collect::<Vec<_>>(), ["DB_PASSWORD", "API_KEY", "prova", "prova"]);
        let log = "password=estate2024 key=sk-prova plain=visibile";
        let m = known.obscure(log);
        assert_eq!(m.text, "password=‹DB_PASSWORD› key=‹API_KEY› plain=visibile");
        assert_eq!(m.names, ["DB_PASSWORD", "API_KEY"]);
        // Stringa di connessione completa: la password sparisce con il nome della connessione.
        let full = &sql_vals[1].1;
        let m = known.obscure(&format!("conn: {full}"));
        assert_eq!(m.text, "conn: ‹prova›");
        assert_eq!(m.names, ["prova"]);
        // Password da sola.
        let m = known.obscure("pwd s3greto;1 qui");
        assert_eq!(m.text, "pwd ‹prova› qui");
    }

    #[test]
    fn sql_connection_without_password_has_no_secret_values() {
        let conn = SqlConnection { name: "prova".into(), server: "pg".into(), ..SqlConnection::default() };
        assert!(conn.secret_values(None).is_empty());
        assert!(conn.secret_values(Some("")).is_empty());
        let mut known = KnownSecrets::new();
        known.add_sql_connections(&[conn], &|_| None);
        assert!(known.is_empty());
    }

    #[test]
    fn sql_connection_with_integrated_auth_obscures_password_but_has_no_full_string() {
        use crate::entity::sql::Auth;
        let conn = SqlConnection { name: "prova".into(), auth: Auth::Integrated, server: "pg".into(), ..SqlConnection::default() };
        let vals = conn.secret_values(Some("s3greto"));
        assert_eq!(vals, vec![("prova".into(), "s3greto".into())]);
        // Nome vuoto: etichetta generica «SQL».
        let unnamed = SqlConnection { auth: Auth::Password, server: "pg".into(), user: "u".into(), ..SqlConnection::default() };
        assert_eq!(unnamed.secret_values(Some("p"))[0].0, "SQL");
    }

    #[test]
    fn agent_env_secret_values_are_collected_while_profile_overrides() {
        let mut env = AgentEnv::default();
        env.vars = vec![EnvVar { secret: true, target: Target::All, ..EnvVar::new("DB_PASSWORD", "vecchia") }];
        env.profiles = vec![Profile {
            name: "p".into(),
            vars: vec![EnvVar { secret: true, target: Target::Claude, ..EnvVar::new("db_password", "nuova") }],
        }];
        env.active = Some("p".into());
        let vals = env.secret_values();
        assert!(vals.iter().any(|(n, v)| n == "db_password" && v == "nuova"));
        // Per gli agenti senza override resta la variabile comune.
        assert!(vals.iter().any(|(n, v)| n == "DB_PASSWORD" && v == "vecchia"));
        let mut known = KnownSecrets::new();
        known.add_agent_env(&env);
        assert_eq!(known.obscure("vecchia nuova").text, "‹DB_PASSWORD› ‹db_password›");
    }

    #[test]
    fn value_split_by_ansi_or_crlf_is_still_obscured() {
        let s = secrets(&[("PWD", "finta-pass"), ("PEM", "riga1\r\nriga2")]);
        let m = obscure("a \x1b[31mfinta\x1b[0m-pa\x1b]0;t\x07ss\x1b[0m b", &s);
        assert_eq!(m.text, "a \x1b[31m‹PWD›\x1b[0m b");
        assert_eq!(obscure("x riga1\nriga2 y", &s).text, "x ‹PEM› y");
        assert_eq!(obscure("x riga1\r\nriga2 y", &s).text, "x ‹PEM› y");
    }

    #[test]
    fn json_escaped_form_is_obscured() {
        let s = secrets(&[("PWD", "fin\"ta\\x")]);
        assert_eq!(obscure(r#"{"p":"fin\"ta\\x"}"#, &s).text, r#"{"p":"‹PWD›"}"#);
    }

    #[test]
    fn obscuring_twice_changes_nothing_even_with_values_inside_labels() {
        let s = secrets(&[("PW", "P")]);
        let once = obscure("P e basta", &s);
        assert_eq!(once.text, "‹PW› e basta");
        assert_eq!(obscure(&once.text, &s), Masked { text: once.text.clone(), names: vec![] });
    }

    #[test]
    fn pasted_ranges_follow_the_labels() {
        let s = secrets(&[("NOME_LUNGO", "ab")]);
        let text = "x ab y ab z";
        let (m, p) = s.mask_pasted(text, &[0..1, 3..6, 7..text.len()]);
        assert_eq!(m.text, "x ‹NOME_LUNGO› y ‹NOME_LUNGO› z");
        let parts: Vec<&str> = p.iter().map(|r| &m.text[r.clone()]).collect();
        assert_eq!(parts, ["x", "‹NOME_LUNGO› y", "‹NOME_LUNGO› z"]);
    }
}
