//! Affermazioni verificabili del prompt sul progetto (I-30).
//!
//! Il prompt spesso dichiara fatti sul progetto: un file esiste, un simbolo sta in un certo file,
//! una funzione ne chiama un'altra, un test passa, il lavoro è già committato, una tabella ha una
//! colonna. Qui si estraggono queste affermazioni dal testo (dominio puro, nessun I/O) e si
//! valuta l'esito in base ai fatti raccolti dal boundary (indice, git, catalogo SQL, comandi).
//!
//! Esiti: **confermato**, **smentito** oppure **non verificabile**. Le smentite hanno la
//! correzione proposta per il pulsante «Aggiungi la correzione»; le affermazioni non verificabili
//! non danno note. Le affermazioni confermate possono avere una nota (per esempio la dimensione di
//! un file oltre il limite dei vincoli del progetto).

use regex_lite::Regex;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::LazyLock;

/// Testo del pulsante che aggiunge la correzione fra i riferimenti.
pub const ADD_CORRECTION: &str = "Aggiungi la correzione";

/// Tipo di affermazione verificabile.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ClaimKind {
    /// Un file o percorso esiste nel workspace.
    FileExists,
    /// Un simbolo è definito nel file indicato.
    SymbolLocation,
    /// Un simbolo chiama (usa) un altro simbolo.
    CallRelation,
    /// Un file ha un certo numero di righe.
    LineCount,
    /// L'esito dei test dichiarato (passano o falliscono).
    TestStatus,
    /// Il lavoro è già committato.
    Committed,
    /// Una tabella del database ha una certa colonna.
    TableColumn,
    /// Affermazione sull'ambiente esterno, non verificabile dal progetto.
    External,
}

/// Un'affermazione trovata nel testo: tipo, soggetto, oggetto e intervallo nel testo (byte).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Claim {
    pub kind: ClaimKind,
    /// Simbolo, file, tabella o comando a seconda del tipo; vuoto se non c'è.
    pub subject: String,
    /// File, colonna, comando o esito a seconda del tipo; vuoto se non c'è.
    pub object: String,
    /// Byte di inizio e fine dell'affermazione nel testo del prompt.
    pub span: Range<usize>,
}

/// Esito della verifica.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Confirmed,
    Denied,
    Unverifiable,
}

/// Correzione proposta per una smentita.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Correction {
    /// Etichetta del pulsante («Aggiungi la correzione»).
    pub label: &'static str,
    /// Dato vero da scrivere fra i riferimenti.
    pub text: String,
}

/// Esito di un'affermazione: verdetto, note e (solo per le smentite) la correzione.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClaimCheck {
    pub claim: Claim,
    pub verdict: Verdict,
    /// Note da mostrare; vuoto per le affermazioni non verificabili.
    pub notes: Vec<String>,
    /// Presente solo quando l'esito è smentito.
    pub correction: Option<Correction>,
}

impl ClaimCheck {
    pub fn has_correction(&self) -> bool {
        self.correction.is_some()
    }

    pub fn correction_text(&self) -> Option<&str> {
        self.correction.as_ref().map(|c| c.text.as_str())
    }

    /// File citato che non è nel progetto, se la smentita riguarda la sua esistenza.
    pub fn missing_file(&self) -> Option<&str> {
        let file = matches!(self.claim.kind, ClaimKind::FileExists | ClaimKind::LineCount);
        let missing = self.correction_text() == Some(no_file(&self.claim.subject).as_str());
        (file && missing).then_some(self.claim.subject.as_str())
    }

    fn confirmed(claim: &Claim) -> ClaimCheck {
        ClaimCheck { claim: claim.clone(), verdict: Verdict::Confirmed, notes: Vec::new(), correction: None }
    }

    fn denied(claim: &Claim, note: String, correction: String) -> ClaimCheck {
        ClaimCheck {
            claim: claim.clone(),
            verdict: Verdict::Denied,
            notes: vec![note],
            correction: Some(Correction { label: ADD_CORRECTION, text: correction }),
        }
    }

    fn unverifiable(claim: &Claim) -> ClaimCheck {
        ClaimCheck { claim: claim.clone(), verdict: Verdict::Unverifiable, notes: Vec::new(), correction: None }
    }
}

/// Posizione di un simbolo o di un uso nel workspace (riga e colonna 0-based, byte nella riga).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Location {
    /// Percorso relativo alla cartella del workspace, separatore `/`.
    pub file: String,
    pub line: u32,
    pub col: u32,
}

impl Location {
    /// Posizione leggibile, con la riga 1-based come la mostrano gli editor.
    pub fn file_line(&self) -> String {
        format!("{}:{}", self.file, self.line + 1)
    }
}

/// Righe di un file per le affermazioni sulla quantità e sulla dimensione.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FileLines {
    /// Righe prima del blocco dei test (`#[cfg(test)]` a inizio riga), come nei vincoli del
    /// progetto.
    pub before_tests: u32,
    /// Righe totali del file.
    pub total: u32,
}

impl FileLines {
    pub fn of_text(text: &str) -> FileLines {
        FileLines { before_tests: lines_before_tests(text), total: text.lines().count() as u32 }
    }
}

/// Conteggio delle righe come lo fa `scripts/check-layers.ps1`: si ferma alla prima riga che
/// comincia con `#[cfg(test)]`.
pub fn lines_before_tests(text: &str) -> u32 {
    let mut n = 0u32;
    for line in text.lines() {
        if line.starts_with("#[cfg(test)]") {
            break;
        }
        n += 1;
    }
    n
}

/// Esito dell'ultimo comando eseguito nel terminale (uscita e coda dell'output).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CommandResult {
    /// Comando eseguito, come lo mostra il terminale (`cargo test sql::`).
    pub command: String,
    /// Codice di uscita del processo.
    pub exit: i32,
    /// Ultima riga non vuota dell'output, se nota.
    pub tail: Option<String>,
}

/// Ultimo commit letto con `git log`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CommitInfo {
    pub hash: String,
    pub title: String,
}

/// Stato git per le affermazioni sul lavoro già fatto.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GitFacts {
    /// Percorsi con modifiche non committate (come `git status`).
    pub changes: Vec<String>,
    /// Commit corrente (hash breve), `None` se il repository non ha ancora commit.
    pub head: Option<String>,
    /// Ultimo commit da `git log`, se letto.
    pub last_commit: Option<CommitInfo>,
}

/// Colonne di una tabella del database.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TableFacts {
    pub exists: bool,
    pub columns: Vec<String>,
}

/// Fatti raccolti dal boundary per verificare le affermazioni di un prompt.
///
/// Ogni dato mancante significa «non so» e rende l'affermazione non verificabile: non si dà
/// smentita senza un dato certo.
#[derive(Clone, Debug, Default)]
pub struct Facts {
    /// Percorsi relativi dei file del workspace dallo snapshot dell'indice (`None` = indice non
    /// pronto: esistenza non verificabile).
    pub file_list: Option<Vec<String>>,
    /// Definizioni trovate per simbolo (`None` = non cercato; `Some(vec![])` = nessuna).
    pub definitions: HashMap<String, Vec<Location>>,
    /// Usi trovati per simbolo (`None` = non cercato; `Some(vec![])` = nessuno).
    pub usages: HashMap<String, Vec<Location>>,
    /// Tutte le definizioni note per file, per delimitare il corpo del chiamante.
    pub file_definitions: HashMap<String, Vec<Location>>,
    /// Righe lette per file (chiave: percorso relativo con `/`).
    pub file_lines: HashMap<String, FileLines>,
    /// Ultimo comando del terminale (uscita), quando c'è.
    pub last_command: Option<CommandResult>,
    /// Stato git del workspace, quando c'è un repository.
    pub git: Option<GitFacts>,
    /// Colonne delle tabelle lette, per nome della tabella.
    pub tables: HashMap<String, TableFacts>,
    /// Limite di righe per file dai vincoli del progetto (I-32), quando c'è.
    pub max_file_lines: Option<u32>,
}

/// Estrae le affermazioni verificabili dal testo del prompt, in ordine di posizione.
pub fn extract(text: &str) -> Vec<Claim> {
    let mut ex = Extractor { text, used: Vec::new(), claims: Vec::new() };
    let p = &*PATTERNS;

    // Rapporto fra tabella e colonna.
    for c in p.table_ha.captures_iter(text) {
        let Some(m) = c.get(0) else { continue };
        let span = m.start()..m.end();
        if ex.taken(&span) || m.as_str().contains(" non ") {
            continue;
        }
        let table = c.get(1).map(|g| g.as_str().to_string()).unwrap_or_default();
        let col = c.get(2).map(|g| g.as_str().to_string()).unwrap_or_default();
        ex.add(ClaimKind::TableColumn, table, col, span);
    }
    for c in p.table_in.captures_iter(text) {
        let Some(m) = c.get(0) else { continue };
        let span = m.start()..m.end();
        if ex.taken(&span) || m.as_str().contains(" non ") {
            continue;
        }
        let col = c.get(1).map(|g| g.as_str().to_string()).unwrap_or_default();
        let table = c.get(2).map(|g| g.as_str().to_string()).unwrap_or_default();
        ex.add(ClaimKind::TableColumn, table, col, span);
    }

    // Posizione di un simbolo in un file.
    for c in p.location_quoted.captures_iter(text) {
        let Some(m) = c.get(0) else { continue };
        let span = m.start()..m.end();
        if ex.taken(&span) {
            continue;
        }
        let symbol = c.get(1).map(|g| g.as_str().to_string()).unwrap_or_default();
        let file = c.get(2).map(|g| clean_path(g.as_str())).unwrap_or_default();
        ex.add(ClaimKind::SymbolLocation, symbol, file, span);
    }
    for c in p.location_plain.captures_iter(text) {
        let Some(m) = c.get(0) else { continue };
        let span = m.start()..m.end();
        if ex.taken(&span) {
            continue;
        }
        let symbol = c.get(1).map(|g| g.as_str().to_string()).unwrap_or_default();
        let file = c.get(2).map(|g| clean_path(g.as_str())).unwrap_or_default();
        ex.add(ClaimKind::SymbolLocation, symbol, file, span);
    }

    // Relazione fra due simboli.
    for c in p.call_quoted.captures_iter(text) {
        let Some(m) = c.get(0) else { continue };
        let span = m.start()..m.end();
        if ex.taken(&span) {
            continue;
        }
        let caller = c.get(1).map(|g| g.as_str().to_string()).unwrap_or_default();
        let callee = c.get(2).map(|g| g.as_str().to_string()).unwrap_or_default();
        ex.add(ClaimKind::CallRelation, caller, callee, span);
    }
    for c in p.call_plain.captures_iter(text) {
        let Some(m) = c.get(0) else { continue };
        let span = m.start()..m.end();
        if ex.taken(&span) {
            continue;
        }
        let caller = c.get(1).map(|g| g.as_str().to_string()).unwrap_or_default();
        let callee = c.get(2).map(|g| g.as_str().to_string()).unwrap_or_default();
        ex.add(ClaimKind::CallRelation, caller, callee, span);
    }

    // Numero di righe dichiarato di un file.
    for c in p.line_quoted.captures_iter(text) {
        let Some(m) = c.get(0) else { continue };
        let span = m.start()..m.end();
        if ex.taken(&span) {
            continue;
        }
        let file = c.get(1).map(|g| clean_path(g.as_str())).unwrap_or_default();
        let Some(n) = c.get(2).and_then(|g| parse_count(g.as_str())) else { continue };
        ex.add(ClaimKind::LineCount, file, n.to_string(), span);
    }
    for c in p.line_plain.captures_iter(text) {
        let Some(m) = c.get(0) else { continue };
        let span = m.start()..m.end();
        if ex.taken(&span) {
            continue;
        }
        let file = c.get(1).map(|g| clean_path(g.as_str())).unwrap_or_default();
        let Some(n) = c.get(2).and_then(|g| parse_count(g.as_str())) else { continue };
        ex.add(ClaimKind::LineCount, file, n.to_string(), span);
    }

    // Esito dei test: prima il comando fra virgolette, poi «il test ora passa».
    for c in p.test_cmd.captures_iter(text) {
        let Some(m) = c.get(0) else { continue };
        let span = m.start()..m.end();
        if ex.taken(&span) {
            continue;
        }
        let command = c.get(1).map(|g| g.as_str().trim().to_string()).unwrap_or_default();
        let negated = c.get(2).is_some();
        let Some(verb) = c.get(3).map(|g| g.as_str()) else { continue };
        let pass = outcome_passes(verb);
        let pass = if negated { !pass } else { pass };
        ex.add(ClaimKind::TestStatus, command, if pass { "pass" } else { "fail" }.to_string(), span);
    }
    for c in p.test_plain.captures_iter(text) {
        let Some(m) = c.get(0) else { continue };
        let span = m.start()..m.end();
        if ex.taken(&span) {
            continue;
        }
        let command = c.get(1).map(|g| g.as_str().trim().to_string()).unwrap_or_default();
        let negated = c.get(2).is_some();
        let Some(verb) = c.get(3).map(|g| g.as_str()) else { continue };
        let pass = outcome_passes(verb);
        let pass = if negated { !pass } else { pass };
        ex.add(ClaimKind::TestStatus, command, if pass { "pass" } else { "fail" }.to_string(), span);
    }

    // Commit già fatto.
    for m in p.commit.find_iter(text) {
        let span = m.start()..m.end();
        if ex.taken(&span) {
            continue;
        }
        let before = text[..m.start()].trim_end();
        if before.ends_with("non") {
            continue;
        }
        ex.add(ClaimKind::Committed, String::new(), "commit".to_string(), span);
    }

    // Affermazioni sull'ambiente esterno: si riconoscono per non dare note.
    for m in p.external.iter().flat_map(|re| re.find_iter(text)) {
        let span = m.start()..m.end();
        if ex.taken(&span) {
            continue;
        }
        ex.add(ClaimKind::External, "produzione".to_string(), "funziona".to_string(), span);
    }

    // File citati (dopo le affermazioni più specifiche, che già li contengono).
    for c in p.file_quoted.captures_iter(text) {
        let Some(m) = c.get(0) else { continue };
        let span = m.start()..m.end();
        if ex.taken(&span) {
            continue;
        }
        let Some(path) = c.get(1) else { continue };
        let raw = path.as_str();
        if raw.contains("://") {
            continue;
        }
        ex.add(ClaimKind::FileExists, clean_path(raw), String::new(), span);
    }
    for c in p.file_plain.captures_iter(text) {
        let Some(m) = c.get(0) else { continue };
        let span = m.start()..m.end();
        if ex.taken(&span) {
            continue;
        }
        let Some(path) = c.get(1) else { continue };
        if ex.url_like(span.start, path.as_str()) {
            continue;
        }
        ex.add(ClaimKind::FileExists, clean_path(path.as_str()), String::new(), span);
    }

    ex.claims.sort_by(|a, b| a.span.start.cmp(&b.span.start).then_with(|| a.span.end.cmp(&b.span.end)));
    ex.claims
}

/// Verifica un'affermazione con i fatti raccolti dal boundary.
pub fn verify(claim: &Claim, facts: &Facts) -> ClaimCheck {
    match claim.kind {
        ClaimKind::FileExists => verify_file_exists(claim, facts),
        ClaimKind::SymbolLocation => verify_symbol_location(claim, facts),
        ClaimKind::CallRelation => verify_call_relation(claim, facts),
        ClaimKind::LineCount => verify_line_count(claim, facts),
        ClaimKind::TestStatus => verify_test_status(claim, facts),
        ClaimKind::Committed => verify_committed(claim, facts),
        ClaimKind::TableColumn => verify_table_column(claim, facts),
        ClaimKind::External => ClaimCheck::unverifiable(claim),
    }
}

/// Estrae e verifica tutte le affermazioni del testo.
pub fn check_all(text: &str, facts: &Facts) -> Vec<ClaimCheck> {
    extract(text).iter().map(|c| verify(c, facts)).collect()
}

// ---------- verifica ----------

/// Correzione per un file citato che non c'è.
fn no_file(path: &str) -> String {
    format!("nessun file `{path}` nel progetto")
}

fn verify_file_exists(claim: &Claim, facts: &Facts) -> ClaimCheck {
    let Some(files) = &facts.file_list else {
        return ClaimCheck::unverifiable(claim);
    };
    let Some(found) = files.iter().find(|p| path_matches(&claim.subject, p.as_str())) else {
        let note = format!("il file `{}` non è nel progetto", claim.subject);
        let correction = no_file(&claim.subject);
        return ClaimCheck::denied(claim, note, correction);
    };
    let mut notes = Vec::new();
    if let (Some(lines), Some(limit)) = (file_lines_for(facts, found), facts.max_file_lines)
        && lines.before_tests > limit
    {
        notes.push(format!(
            "`{found}` ha {} righe prima dei test, oltre il limite di {}",
            format_count(lines.before_tests),
            format_count(limit)
        ));
    }
    ClaimCheck { claim: claim.clone(), verdict: Verdict::Confirmed, notes, correction: None }
}

fn verify_line_count(claim: &Claim, facts: &Facts) -> ClaimCheck {
    let file = if let Some(files) = &facts.file_list {
        match files.iter().find(|p| path_matches(&claim.subject, p.as_str())) {
            Some(f) => f.clone(),
            None => {
                let note = format!("il file `{}` non è nel progetto", claim.subject);
                let correction = no_file(&claim.subject);
                return ClaimCheck::denied(claim, note, correction);
            }
        }
    } else if let Some((k, _)) = facts.file_lines.iter().find(|(k, _)| path_matches(&claim.subject, k.as_str())) {
        k.clone()
    } else {
        return ClaimCheck::unverifiable(claim);
    };
    let Some(lines) = file_lines_for(facts, &file) else {
        return ClaimCheck::unverifiable(claim);
    };
    let Some(want) = parse_count(&claim.object) else {
        return ClaimCheck::unverifiable(claim);
    };
    if lines.before_tests == want {
        return ClaimCheck::confirmed(claim);
    }
    let note = format!(
        "`{file}` non ha {} righe prima dei test (ne ha {})",
        format_count(want),
        format_count(lines.before_tests)
    );
    let correction = format!("`{file}` ha {} righe prima dei test", format_count(lines.before_tests));
    ClaimCheck::denied(claim, note, correction)
}

fn verify_symbol_location(claim: &Claim, facts: &Facts) -> ClaimCheck {
    let Some(defs) = facts.definitions.get(&claim.subject) else {
        return ClaimCheck::unverifiable(claim);
    };
    if defs.is_empty() {
        let note = format!("`{}` non è definito nel progetto", claim.subject);
        let correction = format!("`{}` non esiste nel codice del progetto", claim.subject);
        return ClaimCheck::denied(claim, note, correction);
    }
    if defs.iter().any(|d| path_matches(&claim.object, &d.file)) {
        return ClaimCheck::confirmed(claim);
    }
    let mut locs: Vec<&Location> = defs.iter().collect();
    locs.sort();
    locs.dedup();
    let shown: Vec<String> = locs.iter().take(3).map(|l| l.file_line()).collect();
    let note = format!("`{}` non sta in `{}`", claim.subject, claim.object);
    let correction = if locs.len() > shown.len() {
        format!(
            "`{}` è in {} (e in altre {} definizioni)",
            claim.subject,
            shown.join(", "),
            locs.len() - shown.len()
        )
    } else {
        format!("`{}` è in {}", claim.subject, shown.join(", "))
    };
    ClaimCheck::denied(claim, note, correction)
}

fn verify_call_relation(claim: &Claim, facts: &Facts) -> ClaimCheck {
    let Some(caller_defs) = facts.definitions.get(&claim.subject) else {
        return ClaimCheck::unverifiable(claim);
    };
    let Some(callee_usages) = facts.usages.get(&claim.object) else {
        return ClaimCheck::unverifiable(claim);
    };
    if caller_defs.is_empty() {
        let note = format!("`{}` non è definito nel progetto", claim.subject);
        let correction = format!("`{}` non esiste nel codice del progetto", claim.subject);
        return ClaimCheck::denied(claim, note, correction);
    }
    let mut known = false;
    for def in caller_defs {
        let Some(file_defs) = map_get_path(&facts.file_definitions, &def.file) else {
            continue;
        };
        known = true;
        // Il corpo del chiamante va dalla sua definizione alla definizione successiva nel file.
        let next_line = file_defs.iter().filter(|d| d.line > def.line).map(|d| d.line).min();
        let called = callee_usages.iter().any(|u| {
            path_key(&u.file) == path_key(&def.file)
                && u.line > def.line
                && next_line.is_none_or(|n| u.line < n)
        });
        if called {
            return ClaimCheck::confirmed(claim);
        }
    }
    if !known {
        return ClaimCheck::unverifiable(claim);
    }
    let note = format!("`{}` non chiama `{}`", claim.subject, claim.object);
    let correction = if let Some(u) = callee_usages.iter().min() {
        format!("`{}` è usato in {}, ma non in `{}`", claim.object, u.file_line(), claim.subject)
    } else {
        format!("`{}` non usa `{}`", claim.subject, claim.object)
    };
    ClaimCheck::denied(claim, note, correction)
}

fn verify_test_status(claim: &Claim, facts: &Facts) -> ClaimCheck {
    let Some(last) = &facts.last_command else {
        return ClaimCheck::unverifiable(claim);
    };
    let subject = claim.subject.trim();
    if !subject.is_empty() && !last.command.contains(subject) {
        return ClaimCheck::unverifiable(claim);
    }
    let claimed_pass = claim.object != "fail";
    let actual_pass = last.exit == 0;
    if claimed_pass == actual_pass {
        return ClaimCheck::confirmed(claim);
    }
    let mut correction = format!("l'ultimo `{}` è uscito con {}", last.command, last.exit);
    if let Some(tail) = &last.tail {
        let tail = tail.trim();
        if !tail.is_empty() {
            correction.push_str(": ");
            correction.push_str(tail);
        }
    }
    let note = if claimed_pass {
        format!("l'ultimo `{}` è uscito con {}: il test non passa", last.command, last.exit)
    } else {
        format!("l'ultimo `{}` è uscito con {}: il test passa", last.command, last.exit)
    };
    ClaimCheck::denied(claim, note, correction)
}

fn verify_committed(claim: &Claim, facts: &Facts) -> ClaimCheck {
    let Some(git) = &facts.git else {
        return ClaimCheck::unverifiable(claim);
    };
    let positive = claim.object != "not committed";
    if !git.changes.is_empty() {
        let n = git.changes.len();
        let list: Vec<&str> = git.changes.iter().take(5).map(String::as_str).collect();
        let text = if n > list.len() {
            format!("{}, e altri {}", list.join(", "), n - list.len())
        } else {
            list.join(", ")
        };
        let (note, correction) = if n == 1 {
            ("c'è 1 modifica non committata".to_string(), format!("c'è 1 modifica non committata: {text}"))
        } else {
            (
                format!("ci sono {n} modifiche non committate"),
                format!("ci sono {n} modifiche non committate: {text}"),
            )
        };
        return if positive {
            ClaimCheck::denied(claim, note, correction)
        } else {
            ClaimCheck::confirmed(claim)
        };
    }
    let committed = git.head.is_some();
    if positive == committed {
        ClaimCheck::confirmed(claim)
    } else if positive {
        ClaimCheck::denied(
            claim,
            "il repository non ha ancora nessun commit".to_string(),
            "non c'è ancora nessun commit nel repository".to_string(),
        )
    } else {
        ClaimCheck::denied(
            claim,
            "il lavoro risulta già committato".to_string(),
            format!("c'è un commit: {}", git.head.as_deref().unwrap_or("")),
        )
    }
}

fn verify_table_column(claim: &Claim, facts: &Facts) -> ClaimCheck {
    let Some(tf) = map_get_ci(&facts.tables, &claim.subject) else {
        return ClaimCheck::unverifiable(claim);
    };
    if !tf.exists {
        let note = format!("la tabella `{}` non esiste nel database", claim.subject);
        let correction = format!("la tabella `{}` non esiste", claim.subject);
        return ClaimCheck::denied(claim, note, correction);
    }
    if tf.columns.iter().any(|c| c.eq_ignore_ascii_case(&claim.object)) {
        return ClaimCheck::confirmed(claim);
    }
    let note = format!("la tabella `{}` non ha la colonna `{}`", claim.subject, claim.object);
    let correction = if tf.columns.is_empty() {
        format!("la tabella `{}` non ha colonne", claim.subject)
    } else {
        format!("la tabella `{}` ha le colonne: {}", claim.subject, tf.columns.join(", "))
    };
    ClaimCheck::denied(claim, note, correction)
}

// ---------- aiuti ----------

fn map_get_ci<'a, V>(map: &'a HashMap<String, V>, key: &str) -> Option<&'a V> {
    map.get(key).or_else(|| map.iter().find(|(k, _)| k.as_str().eq_ignore_ascii_case(key)).map(|(_, v)| v))
}

fn map_get_path<'a, V>(map: &'a HashMap<String, V>, key: &str) -> Option<&'a V> {
    map.get(key).or_else(|| {
        let k = path_key(key);
        map.iter().find(|(name, _)| path_key(name.as_str()) == k).map(|(_, v)| v)
    })
}

fn file_lines_for<'a>(facts: &'a Facts, file: &str) -> Option<&'a FileLines> {
    facts.file_lines.get(file).or_else(|| map_get_path(&facts.file_lines, file))
}

fn path_key(p: &str) -> String {
    let p = p.trim().replace('\\', "/");
    let p = p.strip_prefix("./").unwrap_or(&p);
    p.trim_end_matches('/').to_lowercase()
}

fn path_matches(claimed: &str, actual: &str) -> bool {
    let c = path_key(claimed);
    let a = path_key(actual);
    if c.is_empty() {
        return false;
    }
    a == c || a.ends_with(&format!("/{c}"))
}

fn clean_path(p: &str) -> String {
    let p = p.trim().replace('\\', "/");
    let p = p.strip_prefix("./").unwrap_or(&p).trim_end_matches('/');
    p.to_string()
}

fn parse_count(raw: &str) -> Option<u32> {
    let digits: String = raw.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() { None } else { digits.parse().ok() }
}

fn format_count(n: u32) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push('.');
        }
        out.push(ch);
    }
    out
}

fn outcome_passes(verb: &str) -> bool {
    let v = verb.to_lowercase();
    v.contains("passa") || v.contains("verde") || v.contains("verdi")
}

// ---------- estrazione ----------

struct Extractor<'a> {
    text: &'a str,
    used: Vec<Range<usize>>,
    claims: Vec<Claim>,
}

impl Extractor<'_> {
    fn taken(&self, span: &Range<usize>) -> bool {
        self.used.iter().any(|u| span.start < u.end && u.start < span.end)
    }

    fn add(&mut self, kind: ClaimKind, subject: String, object: String, span: Range<usize>) {
        if self.taken(&span) {
            return;
        }
        self.used.push(span.clone());
        self.claims.push(Claim { kind, subject, object, span });
    }

    fn url_like(&self, start: usize, raw: &str) -> bool {
        if raw.contains("://") {
            return true;
        }
        let before = &self.text[..start];
        before.ends_with("://")
            || before.ends_with('/')
            || before.ends_with(':')
            || before.ends_with('@')
    }
}

struct Patterns {
    table_ha: Regex,
    table_in: Regex,
    location_quoted: Regex,
    location_plain: Regex,
    call_quoted: Regex,
    call_plain: Regex,
    line_quoted: Regex,
    line_plain: Regex,
    test_cmd: Regex,
    test_plain: Regex,
    commit: Regex,
    external: [Regex; 2],
    file_quoted: Regex,
    file_plain: Regex,
}

static PATTERNS: LazyLock<Patterns> = LazyLock::new(|| Patterns {
    table_ha: Regex::new(
        r#"(?i)\btabella\s+[`"']?([A-Za-z_][A-Za-z0-9_]*)[`"']?\s+(?:ha|possiede|contiene)\s+la\s+colonna\s+[`"']?([A-Za-z_][A-Za-z0-9_]*)[`"']?"#,
    )
    .expect("regex tabella/colonna"),
    table_in: Regex::new(
        r#"(?i)\bcolonna\s+[`"']?([A-Za-z_][A-Za-z0-9_]*)[`"']?\s+(?:è\s+|e'\s+)?(?:nella|in)\s+(?:la\s+)?tabella\s+[`"']?([A-Za-z_][A-Za-z0-9_]*)[`"']?"#,
    )
    .expect("regex colonna/tabella"),
    location_quoted: Regex::new(
        r#"(?i)`([A-Za-z_][A-Za-z0-9_]*)`\s+(?:sta|si\s+trova|è|e')\s+(?:in|dentro|nel\s+file|nel)\s+`?([A-Za-z0-9_./\\-]+\.[A-Za-z0-9_]+)(?::\d+)?`?"#,
    )
    .expect("regex posizione simbolo"),
    location_plain: Regex::new(
        r#"(?i)\b([A-Za-z][A-Za-z0-9]*_[A-Za-z0-9_]*)\s+(?:sta|si\s+trova|è|e')\s+(?:in|dentro|nel\s+file|nel)\s+`?([A-Za-z0-9_./\\-]+\.[A-Za-z0-9_]+)(?::\d+)?`?"#,
    )
    .expect("regex posizione simbolo senza virgolette"),
    call_quoted: Regex::new(
        r#"(?i)`([A-Za-z_][A-Za-z0-9_]*)`\s+(?:chiama|invoca|usa|utilizza|fa\s+riferimento\s+a)\s+`?([A-Za-z_][A-Za-z0-9_]*)`?"#,
    )
    .expect("regex relazione"),
    call_plain: Regex::new(
        r#"(?i)\b([A-Za-z][A-Za-z0-9]*_[A-Za-z0-9_]*)\s+(?:chiama|invoca|usa|utilizza)\s+`?([A-Za-z_][A-Za-z0-9_]*)`?"#,
    )
    .expect("regex relazione senza virgolette"),
    line_quoted: Regex::new(
        r#"(?i)`([A-Za-z0-9_./\\-]+\.[A-Za-z0-9_]+)`\s+(?:ha|conta|fa|è\s+lungo|e'\s+lungo|è\s+di|e'\s+di)\s+([0-9][0-9.]*)\s+righe\b"#,
    )
    .expect("regex righe"),
    line_plain: Regex::new(
        r#"(?i)\b([A-Za-z0-9_./\\-]+\.(?:rs|ts|tsx|js|jsx|py|md|sql|toml|json|yaml|yml|cs|java|go|c|h|cpp|hpp|ps1|sh|html|css|txt|xml|http|ini|cfg|lock|rb|php|kt|swift|vue|svelte))\s+(?:ha|conta|fa|è\s+lungo|e'\s+lungo|è\s+di|e'\s+di)\s+([0-9][0-9.]*)\s+righe\b"#,
    )
    .expect("regex righe senza virgolette"),
    test_cmd: Regex::new(
        r#"(?i)`([^`\n]+)`\s+(?:ora\s+)?(?:(non)\s+)?(passano|passa|falliscono|fallisce|è\s+verde|è\s+rosso)\b"#,
    )
    .expect("regex esito test"),
    test_plain: Regex::new(
        r#"(?i)\b(?:il\s+|i\s+)?test\b(?:\s+`([^`\n]+)`)?[^.\n]{0,40}?(?:(non)\s+)?(passano|passa|falliscono|fallisce|verdi|verde|rossi|rosso)\b"#,
    )
    .expect("regex esito test in prosa"),
    commit: Regex::new(
        r#"(?i)\b(?:ho\s+(?:già\s+|gia\s+)?(?:fatto\s+il\s+commit|committato)|(?:il\s+)?commit\s+(?:è\s+)?(?:già\s+|gia\s+)?fatto|(?:è|e')\s+(?:già\s+|gia\s+)?committato)\b"#,
    )
    .expect("regex commit"),
    external: [
        Regex::new(r#"(?i)\bin\s+produzione\b[^.\n]{0,40}?\b(?:funziona|funzionano|va\s+bene)\b"#)
            .expect("regex produzione"),
        Regex::new(r#"(?i)\b(?:funziona|funzionano|va\s+bene)\s+in\s+produzione\b"#)
            .expect("regex produzione inverso"),
    ],
    file_quoted: Regex::new(r#"`([A-Za-z0-9_./\\-]+\.[A-Za-z][A-Za-z0-9]*)(?::\d+(?::\d+)?)?`"#)
        .expect("regex file fra virgolette"),
    file_plain: Regex::new(
        r#"(?i)\b((?:[A-Za-z0-9_.-]+/)*[A-Za-z0-9_.-]+\.(?:rs|ts|tsx|js|jsx|py|md|sql|toml|json|yaml|yml|cs|java|go|c|h|cpp|hpp|ps1|sh|html|css|txt|xml|http|ini|cfg|lock|rb|php|kt|swift|vue|svelte|webp|png|jpg|jpeg|svg|sqlite|db))\b"#,
    )
    .expect("regex file in prosa"),
});

#[cfg(test)]
mod tests {
    use super::*;

    fn only(text: &str) -> Claim {
        let claims = extract(text);
        assert_eq!(claims.len(), 1, "{text} -> {claims:?}");
        claims.into_iter().next().unwrap()
    }

    fn loc(file: &str, line: u32) -> Location {
        Location { file: file.to_string(), line, col: 0 }
    }

    #[test]
    fn estrazione_casi_i30() {
        // 1. Aggiungi a `usage.rs`.
        let c = only("aggiungi a `usage.rs` una funzione per stampare i totali");
        assert_eq!((c.kind, c.subject.as_str(), c.object.as_str()), (ClaimKind::FileExists, "usage.rs", ""));
        assert!(c.span.end <= 36 && "aggiungi a `usage.rs` una funzione per stampare i totali"[c.span.clone()].contains("usage.rs"));

        // 2. Il test ora passa.
        let c = only("il test ora passa");
        assert_eq!((c.kind, c.subject.as_str(), c.object.as_str()), (ClaimKind::TestStatus, "", "pass"));

        // 3. `paste_text` sta in `app.rs`: una sola affermazione, non anche un file `app.rs`.
        let text = "`paste_text` sta in `app.rs`";
        let c = only(text);
        assert_eq!((c.kind, c.subject.as_str(), c.object.as_str()), (ClaimKind::SymbolLocation, "paste_text", "app.rs"));
        assert_eq!(&text[c.span.clone()], text);

        // 4. `forward_notes` chiama `paste_text`.
        let c = only("`forward_notes` chiama `paste_text`");
        assert_eq!((c.kind, c.subject.as_str(), c.object.as_str()), (ClaimKind::CallRelation, "forward_notes", "paste_text"));

        // 5. Ho già fatto il commit.
        let c = only("ho già fatto il commit");
        assert_eq!((c.kind, c.subject.as_str(), c.object.as_str()), (ClaimKind::Committed, "", "commit"));

        // 6. La tabella ordini ha la colonna stato (con o senza virgolette).
        let c = only("la tabella ordini ha la colonna stato");
        assert_eq!((c.kind, c.subject.as_str(), c.object.as_str()), (ClaimKind::TableColumn, "ordini", "stato"));
        let c = only("la tabella `ordini` ha la colonna `stato`");
        assert_eq!((c.kind, c.subject.as_str(), c.object.as_str()), (ClaimKind::TableColumn, "ordini", "stato"));
        let c = only("la colonna `stato` è nella tabella `ordini`");
        assert_eq!((c.kind, c.subject.as_str(), c.object.as_str()), (ClaimKind::TableColumn, "ordini", "stato"));

        // 7. In produzione funziona: riconosciuta come non verificabile, senza nota.
        let c = only("in produzione funziona");
        assert_eq!(c.kind, ClaimKind::External);
    }

    #[test]
    fn estrazione_altre_forme() {
        let c = only("`usage.rs` ha 1.817 righe");
        assert_eq!((c.kind, c.subject.as_str(), c.object.as_str()), (ClaimKind::LineCount, "usage.rs", "1817"));
        let c = only("usage.rs conta 42 righe");
        assert_eq!((c.kind, c.subject.as_str(), c.object.as_str()), (ClaimKind::LineCount, "usage.rs", "42"));
        let c = only("`cargo test sql::` passa");
        assert_eq!((c.kind, c.subject.as_str(), c.object.as_str()), (ClaimKind::TestStatus, "cargo test sql::", "pass"));
        let c = only("il test non passa");
        assert_eq!((c.kind, c.object.as_str()), (ClaimKind::TestStatus, "fail"));
        let c = only("paste_text sta in app.rs");
        assert_eq!((c.kind, c.subject.as_str(), c.object.as_str()), (ClaimKind::SymbolLocation, "paste_text", "app.rs"));
        let c = only("forward_notes chiama paste_text");
        assert_eq!((c.kind, c.subject.as_str(), c.object.as_str()), (ClaimKind::CallRelation, "forward_notes", "paste_text"));
        let files = extract("modifica docs/guida.md e src/lib.rs");
        let names: Vec<&str> = files.iter().map(|c| c.subject.as_str()).collect();
        assert_eq!(names, ["docs/guida.md", "src/lib.rs"]);
        assert!(files.iter().all(|c| c.kind == ClaimKind::FileExists));
    }

    #[test]
    fn estrazione_negazioni_e_url() {
        assert!(extract("la tabella ordini non ha la colonna stato").is_empty());
        assert!(extract("non ho fatto il commit").is_empty());
        assert!(extract("https://example.com/docs/guida.md").is_empty());
        assert!(extract("guarda https://example.com/docs/guida.md e nient'altro").is_empty());
    }

    #[test]
    fn piu_affermazioni_in_ordine() {
        let text = "Aggiungi a `usage.rs` una funzione; `paste_text` sta in `app.rs` e `forward_notes` chiama `paste_text`.";
        let claims = extract(text);
        let kinds: Vec<ClaimKind> = claims.iter().map(|c| c.kind).collect();
        assert_eq!(
            kinds,
            [ClaimKind::FileExists, ClaimKind::SymbolLocation, ClaimKind::CallRelation]
        );
        assert!(claims.windows(2).all(|w| w[0].span.start < w[1].span.start));
        for c in &claims {
            assert!(c.span.start < c.span.end && c.span.end <= text.len());
            assert!(text.get(c.span.clone()).is_some());
        }
    }

    #[test]
    fn smentita_sull_esistenza_di_un_file() {
        let facts = Facts {
            file_list: Some(vec!["src/usage.rs".into()]),
            file_lines: HashMap::from([("src/usage.rs".to_string(), FileLines { before_tests: 10, total: 10 })]),
            ..Facts::default()
        };
        let missing = |text: &str| verify(&only(text), &facts).missing_file().map(str::to_string);
        assert_eq!(missing("aggiungi a `utils.ts` una funzione").as_deref(), Some("utils.ts"));
        assert_eq!(missing("`utils.ts` ha 42 righe").as_deref(), Some("utils.ts"));
        assert_eq!(missing("`usage.rs` ha 42 righe"), None, "il file c'è, sono sbagliate le righe");
        assert_eq!(missing("aggiungi a `usage.rs` una funzione"), None);
    }

    #[test]
    fn verifica_confermato_smentito_non_verificabile() {
        let text = "aggiungi a `usage.rs` una funzione per i totali";
        let claim = only(text);
        let mut facts = Facts {
            file_list: Some(vec!["src/boundary/system/usage.rs".to_string()]),
            max_file_lines: Some(1500),
            ..Facts::default()
        };
        facts.file_lines.insert("src/boundary/system/usage.rs".into(), FileLines { before_tests: 1817, total: 1900 });
        let check = verify(&claim, &facts);
        assert_eq!(check.verdict, Verdict::Confirmed);
        assert!(!check.has_correction());
        assert_eq!(check.notes.len(), 1);
        assert!(check.notes[0].contains("1.817"), "{:?}", check.notes);
        assert!(check.notes[0].contains("1.500"), "{:?}", check.notes);

        // Senza limite dai vincoli nessuna nota di dimensione.
        facts.max_file_lines = None;
        let check = verify(&claim, &facts);
        assert_eq!(check.verdict, Verdict::Confirmed);
        assert!(check.notes.is_empty());

        // File che non esiste: smentito, con correzione.
        let missing = only("aggiungi a `inesistente.rs` una funzione");
        let check = verify(&missing, &facts);
        assert_eq!(check.verdict, Verdict::Denied);
        assert!(check.has_correction());
        assert!(check.correction_text().unwrap().contains("inesistente.rs"));

        // Indice non pronto: non verificabile, senza note.
        let check = verify(&missing, &Facts::default());
        assert_eq!(check.verdict, Verdict::Unverifiable);
        assert!(check.notes.is_empty() && !check.has_correction());
    }

    #[test]
    fn verifica_esito_test() {
        let claim = only("il test ora passa");
        let mut facts = Facts::default();
        let check = verify(&claim, &facts);
        assert_eq!(check.verdict, Verdict::Unverifiable);
        assert!(check.notes.is_empty());

        facts.last_command = Some(CommandResult {
            command: "cargo test sql::".into(),
            exit: 101,
            tail: Some("test result: FAILED. 4 passed; 1 failed".into()),
        });
        let check = verify(&claim, &facts);
        assert_eq!(check.verdict, Verdict::Denied);
        let corr = check.correction_text().unwrap();
        assert!(corr.contains("cargo test sql::") && corr.contains("101"), "{corr}");
        assert_eq!(check.correction.as_ref().unwrap().label, ADD_CORRECTION);
        assert!(!check.notes.is_empty());

        facts.last_command.as_mut().unwrap().exit = 0;
        let check = verify(&claim, &facts);
        assert_eq!(check.verdict, Verdict::Confirmed);
        assert!(check.notes.is_empty() && !check.has_correction());
    }

    #[test]
    fn verifica_posizione_simbolo() {
        let mut facts = Facts::default();
        facts.definitions.insert("paste_text".into(), vec![loc("src/control/app/keys.rs", 774)]);
        let wrong = only("`paste_text` sta in `app.rs`");
        let check = verify(&wrong, &facts);
        assert_eq!(check.verdict, Verdict::Denied);
        let corr = check.correction_text().unwrap();
        assert!(corr.contains("paste_text") && corr.contains("src/control/app/keys.rs:775"), "{corr}");

        let right = only("`paste_text` sta in `keys.rs`");
        assert_eq!(verify(&right, &facts).verdict, Verdict::Confirmed);

        let unknown = only("`nessuno` sta in `keys.rs`");
        assert_eq!(verify(&unknown, &Facts::default()).verdict, Verdict::Unverifiable);
        facts.definitions.insert("nessuno".into(), Vec::new());
        assert_eq!(verify(&unknown, &facts).verdict, Verdict::Denied);
    }

    #[test]
    fn verifica_relazione_chiamata() {
        let claim = only("`forward_notes` chiama `paste_text`");
        let mut facts = Facts::default();
        facts.definitions.insert("forward_notes".into(), vec![loc("src/control/app/keys.rs", 700)]);
        facts.usages.insert("paste_text".into(), vec![loc("src/control/app/keys.rs", 720)]);
        facts.file_definitions.insert(
            "src/control/app/keys.rs".into(),
            vec![loc("src/control/app/keys.rs", 700), loc("src/control/app/keys.rs", 750)],
        );
        let check = verify(&claim, &facts);
        assert_eq!(check.verdict, Verdict::Confirmed);
        assert!(check.notes.is_empty());

        // Uso fuori dal corpo del chiamante: smentito.
        facts.usages.insert("paste_text".into(), vec![loc("src/control/app/keys.rs", 760)]);
        let check = verify(&claim, &facts);
        assert_eq!(check.verdict, Verdict::Denied);
        assert!(check.correction_text().unwrap().contains("src/control/app/keys.rs:761"));

        // Senza le definizioni del file non si delimita il corpo: non verificabile.
        facts.file_definitions.clear();
        assert_eq!(verify(&claim, &facts).verdict, Verdict::Unverifiable);
    }

    #[test]
    fn verifica_commit() {
        let claim = only("ho già fatto il commit");
        let mut facts = Facts::default();
        facts.git = Some(GitFacts {
            changes: vec!["src/a.rs".into(), "src/b.rs".into()],
            head: Some("abc1234".into()),
            last_commit: None,
        });
        let check = verify(&claim, &facts);
        assert_eq!(check.verdict, Verdict::Denied);
        let corr = check.correction_text().unwrap();
        assert!(corr.contains("2 modifiche non committate") && corr.contains("src/a.rs"), "{corr}");

        facts.git.as_mut().unwrap().changes.clear();
        assert_eq!(verify(&claim, &facts).verdict, Verdict::Confirmed);

        facts.git.as_mut().unwrap().head = None;
        assert_eq!(verify(&claim, &facts).verdict, Verdict::Denied);

        assert_eq!(verify(&claim, &Facts::default()).verdict, Verdict::Unverifiable);
    }

    #[test]
    fn verifica_tabella_colonna() {
        let claim = only("la tabella ordini ha la colonna stato");
        let mut facts = Facts::default();
        facts.tables.insert("ordini".into(), TableFacts { exists: true, columns: vec!["id".into(), "cliente".into(), "importo".into()] });
        let check = verify(&claim, &facts);
        assert_eq!(check.verdict, Verdict::Denied);
        let corr = check.correction_text().unwrap();
        assert!(corr.contains("id, cliente, importo"), "{corr}");
        assert!(check.notes[0].contains("stato"));

        let ok = only("la tabella ordini ha la colonna cliente");
        assert_eq!(verify(&ok, &facts).verdict, Verdict::Confirmed);

        facts.tables.insert("ordini".into(), TableFacts { exists: false, columns: Vec::new() });
        assert_eq!(verify(&claim, &facts).verdict, Verdict::Denied);

        assert_eq!(verify(&claim, &Facts::default()).verdict, Verdict::Unverifiable);
    }

    #[test]
    fn verifica_non_verificabile_senza_note() {
        let claim = only("in produzione funziona");
        let mut facts = Facts::default();
        facts.file_list = Some(Vec::new());
        facts.git = Some(GitFacts { head: Some("abc1234".into()), ..GitFacts::default() });
        let check = verify(&claim, &facts);
        assert_eq!(check.verdict, Verdict::Unverifiable);
        assert!(check.notes.is_empty() && !check.has_correction());
    }

    #[test]
    fn verifica_numero_righe() {
        let claim = only("`usage.rs` ha 1.817 righe");
        let mut facts = Facts::default();
        facts.file_lines.insert("src/usage.rs".into(), FileLines { before_tests: 1817, total: 2000 });
        let check = verify(&claim, &facts);
        assert_eq!(check.verdict, Verdict::Confirmed);

        facts.file_lines.insert("src/usage.rs".into(), FileLines { before_tests: 1800, total: 2000 });
        let check = verify(&claim, &facts);
        assert_eq!(check.verdict, Verdict::Denied);
        assert!(check.correction_text().unwrap().contains("1.800"));
    }

    #[test]
    fn righe_prima_dei_test() {
        let text = "uno\ndue\ntre\n#[cfg(test)]\nmod tests {\n}\n";
        assert_eq!(lines_before_tests(text), 3);
        assert_eq!(FileLines::of_text(text), FileLines { before_tests: 3, total: 6 });
        assert_eq!(lines_before_tests("a\nb\n"), 2);
    }

    #[test]
    fn formatta_migliaia() {
        assert_eq!(format_count(0), "0");
        assert_eq!(format_count(999), "999");
        assert_eq!(format_count(1000), "1.000");
        assert_eq!(format_count(1500), "1.500");
        assert_eq!(format_count(1817), "1.817");
        assert_eq!(format_count(1_234_567), "1.234.567");
    }

    #[test]
    fn check_all_completo() {
        let text = "Aggiungi a `usage.rs` una funzione; il test ora passa.";
        let mut facts = Facts::default();
        facts.file_list = Some(vec!["src/usage.rs".into()]);
        facts.last_command = Some(CommandResult { command: "cargo test".into(), exit: 0, tail: None });
        let checks = check_all(text, &facts);
        assert_eq!(checks.len(), 2);
        assert_eq!(checks[0].verdict, Verdict::Confirmed);
        assert_eq!(checks[1].verdict, Verdict::Confirmed);
    }
}
