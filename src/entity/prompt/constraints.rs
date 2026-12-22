//! Vincoli del progetto (`.spritzer/constraints.json`): righe massime per file, importazioni
//! vietate per cartella e budget. Le regole sono dati: il file si legge in
//! `boundary::system::constraints` e lo usano sia `scripts/check-layers.ps1` sia il controllo
//! dei prompt. Senza file non ci sono vincoli del progetto: restano i controlli generici.
//!
//! Le funzioni qui sono pure: ricevono il testo del prompt e le dimensioni dei file già note
//! all'indice ([`FileFacts`]), e restituiscono le note da mostrare prima dell'invio.

use regex_lite::{Regex, RegexBuilder};
use serde::{Deserialize, Serialize};

/// Contenuto di `.spritzer/constraints.json`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectConstraints {
    /// Righe massime per file (escluse quelle dei test, se `until_test_module`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_lines: Option<MaxLines>,
    /// Importazioni vietate dentro una cartella, con l'espressione regolare da cercare.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub forbidden_imports: Vec<ForbiddenImport>,
    /// Budget di leggerezza del progetto.
    #[serde(skip_serializing_if = "Budget::is_empty")]
    pub budget: Budget,
}

impl ProjectConstraints {
    /// Nessuna regola dichiarata.
    pub fn is_empty(&self) -> bool {
        self.max_lines.is_none() && self.forbidden_imports.is_empty() && self.budget.is_empty()
    }
}

/// Limite di righe per file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MaxLines {
    pub limit: usize,
    /// Conta le righe fino al blocco `#[cfg(test)]` di primo livello (come `check-layers.ps1`).
    pub until_test_module: bool,
}

impl Default for MaxLines {
    fn default() -> Self {
        MaxLines { limit: 1500, until_test_module: true }
    }
}

/// Regola di importazione vietata: dentro `folder` (relativa alla radice del progetto) il prompt
/// non può chiedere codice che corrisponde a `pattern`; `except` esclude sottocartelle.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ForbiddenImport {
    pub name: String,
    pub folder: String,
    pub pattern: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub except: Vec<String>,
    /// Testo della nota; se manca se ne compone uno da cartella e corrispondenza.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

/// Budget di leggerezza del progetto, come lo dichiara il repository.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Budget {
    /// Variazione ammessa del binario in KB (±).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub binary_kb: Option<u32>,
    /// Variazione ammessa della RAM in MB (±).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub memory_mb: Option<u32>,
    /// Nota libera sul budget (es. «±50 KB sul binario release, #105»).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

impl Budget {
    pub fn is_empty(&self) -> bool {
        self.binary_kb.is_none() && self.memory_mb.is_none() && self.note.is_none()
    }

    /// Descrizione breve del budget, se dichiarato.
    pub fn summary(&self) -> Option<String> {
        let mut parts = Vec::new();
        if let Some(kb) = self.binary_kb {
            parts.push(format!("±{kb} KB di binario"));
        }
        if let Some(mb) = self.memory_mb {
            parts.push(format!("±{mb} MB di RAM"));
        }
        if let Some(note) = self.note.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            parts.push(note.to_string());
        }
        if parts.is_empty() { None } else { Some(parts.join(", ")) }
    }
}

/// Dimensioni note di un file del progetto (percorso relativo alla radice, `/` come separatore).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileFacts {
    pub path: String,
    /// Righe di codice secondo [`MaxLines::until_test_module`].
    pub lines: usize,
}

/// Riga o file che il prompt cita, per i controlli sui vincoli.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConstraintKind {
    ForbiddenImport { folder: String, pattern: String },
    MaxLines { file: String, lines: usize, limit: usize },
    Budget,
}

/// Nota da mostrare all'utente prima dell'invio.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConstraintNote {
    pub kind: ConstraintKind,
    pub message: String,
}

/// Conta le righe di `text`; con `until_test_module` si ferma al `#[cfg(test)]` di primo livello.
pub fn count_code_lines(text: &str, until_test_module: bool) -> usize {
    let mut n = 0;
    for line in text.lines() {
        if until_test_module && line.starts_with("#[cfg(test)]") {
            break;
        }
        n += 1;
    }
    n
}

/// Controlla il prompt contro i vincoli del progetto.
///
/// `files` sono le dimensioni dei file del workspace già note all'indice: servono a risolvere i
/// nomi di file citati senza cartella (`usage.rs`) e a dare la nota sulle righe. Un vincolo
/// violato produce una [`ConstraintNote`]; un progetto senza vincoli non produce nulla.
pub fn check_prompt(c: &ProjectConstraints, prompt: &str, files: &[FileFacts]) -> Vec<ConstraintNote> {
    let mut notes: Vec<ConstraintNote> = Vec::new();
    let mentions = path_mentions(prompt);

    for rule in &c.forbidden_imports {
        let Some(found) = forbidden_match(prompt, rule) else { continue };
        if mentions.iter().any(|m| mention_touches_folder(m, rule, files)) {
            let message = rule
                .message
                .clone()
                .unwrap_or_else(|| format!("{} non può usare «{}»", rule.folder, found));
            push_note(
                &mut notes,
                ConstraintNote {
                    kind: ConstraintKind::ForbiddenImport { folder: rule.folder.clone(), pattern: rule.pattern.clone() },
                    message,
                },
            );
        }
    }

    if let Some(max) = &c.max_lines {
        let mut seen: Vec<String> = Vec::new();
        for mention in &mentions {
            for file in resolve_files(mention, files) {
                if file.lines <= max.limit || seen.iter().any(|p| p.eq_ignore_ascii_case(&file.path)) {
                    continue;
                }
                seen.push(file.path.clone());
                let before = if max.until_test_module { " prima dei test" } else { "" };
                let message = format!(
                    "{} ha {} righe{} contro il limite di {} del file dei vincoli",
                    file.path,
                    it_number(file.lines),
                    before,
                    it_number(max.limit)
                );
                push_note(
                    &mut notes,
                    ConstraintNote {
                        kind: ConstraintKind::MaxLines { file: file.path.clone(), lines: file.lines, limit: max.limit },
                        message,
                    },
                );
            }
        }
    }

    if !c.budget.is_empty() && asks_new_dependency(prompt) {
        if let Some(summary) = c.budget.summary() {
            push_note(
                &mut notes,
                ConstraintNote {
                    kind: ConstraintKind::Budget,
                    message: format!("il progetto ha un budget di {summary}: valuta il peso della dipendenza richiesta"),
                },
            );
        }
    }

    notes
}

fn push_note(notes: &mut Vec<ConstraintNote>, note: ConstraintNote) {
    if !notes.iter().any(|n| n.kind == note.kind) {
        notes.push(note);
    }
}

fn forbidden_match<'a>(prompt: &'a str, rule: &ForbiddenImport) -> Option<&'a str> {
    let re = Regex::new(&rule.pattern).ok()?;
    let m = re.find(prompt)?;
    if m.as_str().is_empty() { None } else { Some(m.as_str()) }
}

/// Una citazione (file o cartella) cade dentro `rule.folder`? Un nome di file senza cartella si
/// risolve con i file noti; un percorso esplicito basta da solo.
fn mention_touches_folder(mention: &str, rule: &ForbiddenImport, files: &[FileFacts]) -> bool {
    let in_rule = |p: &str| in_folder(p, &rule.folder) && !rule.except.iter().any(|e| in_folder(p, e));
    if mention.contains('/') {
        return in_rule(mention);
    }
    resolve_files(mention, files).into_iter().any(|f| in_rule(&f.path))
}

fn in_folder(path: &str, folder: &str) -> bool {
    let p = norm_path(path);
    let f = norm_path(folder);
    let f = f.trim_end_matches('/');
    p == f || p.starts_with(&format!("{f}/"))
}

fn resolve_files<'a>(mention: &str, files: &'a [FileFacts]) -> Vec<&'a FileFacts> {
    let m = norm_path(mention);
    let m = m.trim_end_matches('/');
    if m.is_empty() {
        return Vec::new();
    }
    let exact: Vec<_> = files.iter().filter(|f| norm_path(&f.path).trim_end_matches('/') == m).collect();
    if !exact.is_empty() {
        return exact;
    }
    let suffix = format!("/{m}");
    files.iter().filter(|f| norm_path(&f.path).ends_with(&suffix)).collect()
}

/// Percorsi e nomi di file citati nel prompt (fra backtick o no), normalizzati con `/`.
pub fn path_mentions(prompt: &str) -> Vec<String> {
    let Ok(re) = Regex::new(r"[A-Za-z0-9_.\-/\\]+") else { return Vec::new() };
    let mut out: Vec<String> = Vec::new();
    for m in re.find_iter(prompt) {
        let raw = m.as_str();
        if !looks_like_path(raw) {
            continue;
        }
        let p = raw.replace('\\', "/");
        let p = p.strip_prefix("./").unwrap_or(&p).trim_end_matches('/').to_string();
        if !p.is_empty() && !out.iter().any(|x| x.eq_ignore_ascii_case(&p)) {
            out.push(p);
        }
    }
    out
}

fn looks_like_path(token: &str) -> bool {
    if token.contains('/') || token.contains('\\') {
        return true;
    }
    // `nome.estensione`: una parola con un punto seguito da lettere o cifre (non un numero con
    // migliaia come `1.500` e non un metodo come `self.foo`).
    let Some((stem, ext)) = token.rsplit_once('.') else { return false };
    !stem.is_empty()
        && !ext.is_empty()
        && ext.len() <= 8
        && ext.chars().all(|c| c.is_ascii_alphanumeric())
        && stem.parse::<u32>().is_err()
}

fn norm_path(p: &str) -> String {
    let p = p.replace('\\', "/");
    let p = p.strip_prefix("./").unwrap_or(&p);
    p.trim_end_matches('/').to_lowercase()
}

fn asks_new_dependency(prompt: &str) -> bool {
    let Ok(re) = RegexBuilder::new(
        r"\b(aggiungi|aggiungere|usa|usare|installa|installare|introduci|introdurre|add|use|install)\b[^\n]{0,60}\b(crate|libreria|librerie|dipendenza|dipendenze|library|libraries|dependency|dependencies|pacchetto|packages?)\b",
    )
    .case_insensitive(true)
    .build()
    else {
        return false;
    };
    re.is_match(prompt)
        || RegexBuilder::new(
            r"\b(nuova|nuovo|new|add|aggiungi)\s+(crate|libreria|dipendenza|library|dependency)\b",
        )
        .case_insensitive(true)
        .build()
        .map(|r| r.is_match(prompt))
        .unwrap_or(false)
}

/// Numero con il separatore italiano delle migliaia: 1817 → `1.817`.
pub fn it_number(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push('.');
        }
        out.push(ch);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    // I nomi che le regole vietano si compongono a pezzi: `scripts/check-layers.ps1` cerca le
    // stesse espressioni anche nel codice dei test, e qui servono solo a costruire esempi di
    // prompt.
    const SYS: &str = "windows";
    const BOUNDARY: &str = "boundary";
    const WEBVIEW: &str = concat!("webview2", "_com");

    fn repo_constraints() -> ProjectConstraints {
        serde_json::from_str(include_str!("../../../.spritzer/constraints.json")).unwrap()
    }

    fn files() -> Vec<FileFacts> {
        vec![
            FileFacts { path: "src/entity/sql.rs".into(), lines: 900 },
            FileFacts { path: "src/boundary/system/usage.rs".into(), lines: 1817 },
            FileFacts { path: "src/boundary/system/sql.rs".into(), lines: 900 },
            FileFacts { path: "src/boundary/platform/win32/mod.rs".into(), lines: 120 },
        ]
    }

    #[test]
    fn repo_file_has_todays_rules() {
        let c = repo_constraints();
        assert_eq!(c.max_lines.as_ref().map(|m| m.limit), Some(1500));
        assert!(c.max_lines.as_ref().is_some_and(|m| m.until_test_module));
        assert_eq!(c.forbidden_imports.len(), 4);
        assert!(c.forbidden_imports.iter().any(|r| r.folder == "src/entity"
            && r.pattern.contains("crate::(control|boundary)")));
        let boundary = c.forbidden_imports.iter().find(|r| r.folder == "src/boundary").unwrap();
        assert_eq!(boundary.except, vec!["src/boundary/platform".to_string()]);
        assert_eq!(c.budget.binary_kb, Some(50));
    }

    #[test]
    fn empty_constraints_give_no_notes() {
        let c = ProjectConstraints::default();
        assert!(c.is_empty());
        let prompt = format!("in `src/entity/sql.rs` leggi il registro con `{SYS}::Win32::System::Registry`");
        assert!(check_prompt(&c, &prompt, &files()).is_empty());
    }

    #[test]
    fn i32_system_api_in_entity() {
        let c = repo_constraints();
        let prompt = format!("in `src/entity/sql.rs` leggi il registro con `{SYS}::Win32::System::Registry`");
        let notes = check_prompt(&c, &prompt, &files());
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].message, "src/entity non può usare le API di sistema");
        assert!(matches!(notes[0].kind, ConstraintKind::ForbiddenImport { .. }));
    }

    #[test]
    fn i32_entity_cannot_use_control_or_boundary() {
        let c = repo_constraints();
        let prompt = format!("in `src/entity/foo.rs` chiama crate::{BOUNDARY}::system::usage");
        let notes = check_prompt(&c, &prompt, &files());
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].message, "src/entity non può usare control o boundary");
    }

    #[test]
    fn i32_add_to_file_over_limit() {
        let c = repo_constraints();
        let prompt = "aggiungi a `usage.rs` una funzione per leggere il transcript";
        let notes = check_prompt(&c, prompt, &files());
        assert_eq!(notes.len(), 1);
        assert!(notes[0].message.contains("src/boundary/system/usage.rs ha 1.817 righe prima dei test"));
        assert!(notes[0].message.contains("limite di 1.500 del file dei vincoli"));
    }

    #[test]
    fn file_at_or_below_limit_has_no_note() {
        let c = repo_constraints();
        let prompt = "aggiungi a `src/boundary/system/sql.rs` una funzione";
        assert!(check_prompt(&c, prompt, &files()).is_empty());
        let exact = vec![FileFacts { path: "src/a.rs".into(), lines: 1500 }];
        assert!(check_prompt(&c, "modifica `src/a.rs`", &exact).is_empty());
        let over = vec![FileFacts { path: "src/a.rs".into(), lines: 1501 }];
        let notes = check_prompt(&c, "modifica `src/a.rs`", &over);
        assert_eq!(notes.len(), 1);
        assert!(notes[0].message.contains("1.501"));
    }

    #[test]
    fn platform_is_excluded_from_boundary_rule() {
        let c = repo_constraints();
        let prompt = format!("in `src/boundary/platform/win32/mod.rs` usa {SYS}::Win32::System");
        assert!(check_prompt(&c, &prompt, &files()).is_empty());
    }

    #[test]
    fn control_and_boundary_system_api_are_flagged() {
        let c = repo_constraints();
        let control = format!("in `src/control/app.rs` usa `std::os::{SYS}::process::CommandExt`");
        let notes = check_prompt(&c, &control, &files());
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].message, "src/control non può usare le API di sistema");
        let boundary = format!("in src/boundary/system/foo.rs imports {WEBVIEW}::Callback");
        let notes = check_prompt(&c, &boundary, &files());
        assert_eq!(notes.len(), 1);
        assert!(notes[0].message.starts_with("boundary fuori da platform"));
    }

    #[test]
    fn allowed_prompt_gives_no_note() {
        let c = repo_constraints();
        let prompt = "in `src/entity/sql.rs` aggiungi una funzione pura che ordina le istruzioni";
        assert!(check_prompt(&c, prompt, &files()).is_empty());
    }

    #[test]
    fn bare_filename_resolved_against_facts() {
        let c = repo_constraints();
        // `sql.rs` esiste anche in entity e boundary: il nome senza cartella non basta a dire che
        // sia in entity, ma `usage.rs` è univoco e sta in boundary/system.
        let prompt = format!("in `usage.rs` usa {SYS}::Win32");
        // Nel test isolato `usage.rs` resta sotto il limite di righe: interessa solo la regola
        // sugli import vietati.
        let mut under_limit = files();
        under_limit.iter_mut().find(|f| f.path.ends_with("/usage.rs")).unwrap().lines = 900;
        let usage = check_prompt(&c, &prompt, &under_limit);
        assert_eq!(usage.len(), 1);
        assert_eq!(usage[0].kind, ConstraintKind::ForbiddenImport {
            folder: "src/boundary".into(),
            pattern: c.forbidden_imports[3].pattern.clone(),
        });
    }

    #[test]
    fn multiple_mentions_do_not_duplicate_notes() {
        let c = repo_constraints();
        let prompt = "aggiungi a `usage.rs` e di nuovo a `usage.rs` e a `src/boundary/system/usage.rs`";
        let notes = check_prompt(&c, prompt, &files());
        assert_eq!(notes.len(), 1);
    }

    #[test]
    fn budget_note_only_for_new_dependency() {
        let c = repo_constraints();
        let prompt = "aggiungi il crate per leggere i PDF";
        let notes = check_prompt(&c, prompt, &files());
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].kind, ConstraintKind::Budget);
        assert!(notes[0].message.contains("±50 KB di binario"));
        assert!(check_prompt(&c, "correggi il conteggio delle righe", &files()).is_empty());
    }

    #[test]
    fn count_code_lines_stops_at_tests() {
        let text = "fn a() {}\nfn b() {}\n#[cfg(test)]\nmod tests {\n    #[test] fn t() {}\n}\n";
        assert_eq!(count_code_lines(text, true), 2);
        assert_eq!(count_code_lines(text, false), 6);
        assert_eq!(count_code_lines("", true), 0);
    }

    #[test]
    fn italian_thousands() {
        assert_eq!(it_number(0), "0");
        assert_eq!(it_number(999), "999");
        assert_eq!(it_number(1000), "1.000");
        assert_eq!(it_number(1500), "1.500");
        assert_eq!(it_number(1817), "1.817");
        assert_eq!(it_number(1234567), "1.234.567");
    }

    #[test]
    fn missing_fields_use_defaults() {
        let c: ProjectConstraints = serde_json::from_str(r#"{"max_lines":{"limit":800}}"#).unwrap();
        let max = c.max_lines.unwrap();
        assert_eq!(max.limit, 800);
        assert!(max.until_test_module);
        let c: ProjectConstraints = serde_json::from_str(r#"{"forbidden_imports":[{"folder":"src/entity","pattern":"tokio::"}]}"#).unwrap();
        assert_eq!(c.forbidden_imports[0].folder, "src/entity");
        assert!(c.forbidden_imports[0].except.is_empty());
        assert!(c.max_lines.is_none());
        assert!(c.budget.is_empty());
    }

    #[test]
    fn round_trip() {
        let c = repo_constraints();
        let back: ProjectConstraints = serde_json::from_str(&serde_json::to_string(&c).unwrap()).unwrap();
        assert_eq!(back, c);
    }

    #[test]
    fn invalid_rule_pattern_is_ignored() {
        let c = ProjectConstraints {
            forbidden_imports: vec![ForbiddenImport {
                name: "rotta".into(),
                folder: "src/entity".into(),
                pattern: "(".into(),
                except: Vec::new(),
                message: None,
            }],
            ..ProjectConstraints::default()
        };
        assert!(check_prompt(&c, "in `src/entity/a.rs` (", &[]).is_empty());
    }
}
