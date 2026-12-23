//! Proposta di verifica per la finestra del prompt (studio I-15).
//!
//! Se il prompt non dice come verificare il lavoro, la finestra propone la nota «Verifica
//! assente» con «Applica», che aggiunge `correggi finché <comando> passa`. Il comando e' l'ultimo
//! fallito in una shell della stessa cartella (marcature OSC 133, fornite dal chiamante),
//! altrimenti un candidato del progetto: `cargo test` con un `Cargo.toml`, lo script `test` di
//! `package.json`, gli script con `test` o `check` nel nome, i comandi citati in `CLAUDE.md` o
//! `AGENTS.md`. Se il prompt ha gia' una verifica non c'e' nessuna nota.
//!
//! Il modulo e' puro: il chiamante legge i file del workspace e la cronologia dei comandi delle
//! shell e li passa come dati.

use crate::entity::i18n::Lang;
use serde_json::Value;
use std::collections::HashSet;

/// Identificatore stabile della regola (per disattivarla nelle impostazioni).
pub const RULE_ID: &str = "missing-verification";

/// Titolo della nota in italiano (e' anche la chiave del dizionario i18n).
pub const TITLE_IT: &str = "Manca la verifica";

/// Titolo della nota in inglese.
pub const TITLE_EN: &str = "Missing verification";

/// Da dove viene il comando proposto.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Source {
    /// Ultimo comando fallito in una shell della stessa cartella.
    Terminal,
    /// `cargo test`, perche' c'e' un `Cargo.toml`.
    CargoToml,
    /// Script `test` di `package.json` (`npm test`).
    PackageTest,
    /// Altro script di `package.json` con `test` o `check` nel nome (`npm run <nome>`).
    PackageScript,
    /// Comando citato in `CLAUDE.md` o `AGENTS.md`.
    Instructions,
}

impl Source {
    /// Identificatore stabile per i test e per l'interfaccia.
    pub fn id(self) -> &'static str {
        match self {
            Source::Terminal => "terminal",
            Source::CargoToml => "cargo-toml",
            Source::PackageTest => "package-test",
            Source::PackageScript => "package-script",
            Source::Instructions => "instructions",
        }
    }
}

/// Proposta di verifica: il comando e la sua origine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proposal {
    pub command: String,
    pub source: Source,
}

impl Proposal {
    /// Titolo della nota nella lingua dell'interfaccia.
    pub fn title(&self, lang: Lang) -> &'static str {
        note_title(lang)
    }

    /// Testo che «Applica» aggiunge al prompt, nella lingua dell'interfaccia.
    pub fn apply_sentence(&self, lang: Lang) -> String {
        apply_sentence(&self.command, lang)
    }
}

/// Un comando eseguito in una shell del workspace, con la cartella in cui e' girato e il codice
/// di uscita (preso dalle marcature OSC 133; `None` se la shell non lo ha inviato).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShellCommand<'a> {
    /// Cartella della shell, relativa o assoluta; si confronta come percorso normalizzato.
    pub folder: &'a str,
    /// Riga di comando come l'ha mandata la shell.
    pub command: &'a str,
    /// Codice di uscita del comando (`None` se sconosciuto).
    pub exit: Option<i32>,
}

/// Fatti del progetto che servono a proporre un comando di verifica.
///
/// Il chiamante legge i file dal workspace (il modulo non tocca il disco); un file assente e'
/// `None` o `false`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ProjectFacts<'a> {
    /// Esiste un `Cargo.toml` nella radice del workspace.
    pub cargo_toml: bool,
    /// Contenuto di `package.json`, se c'e'.
    pub package_json: Option<&'a str>,
    /// Contenuto di `CLAUDE.md`, se c'e'.
    pub claude_md: Option<&'a str>,
    /// Contenuto di `AGENTS.md`, se c'e'.
    pub agents_md: Option<&'a str>,
}

/// Titolo della nota «Verifica assente» nella lingua dell'interfaccia.
pub fn note_title(lang: Lang) -> &'static str {
    match lang {
        Lang::It => TITLE_IT,
        Lang::En => TITLE_EN,
    }
}

/// Testo aggiunto da «Applica» per far verificare il lavoro con `command`.
pub fn apply_sentence(command: &str, lang: Lang) -> String {
    match lang {
        Lang::It => format!("correggi finché `{command}` passa"),
        Lang::En => format!("fix until `{command}` passes"),
    }
}

/// Prompt con l'istruzione di «Applica» in coda (su una riga nuova se il prompt non e' vuoto).
pub fn with_apply(prompt: &str, command: &str, lang: Lang) -> String {
    let sentence = apply_sentence(command, lang);
    let prompt = prompt.trim_end();
    if prompt.is_empty() {
        sentence
    } else {
        format!("{prompt}\n{sentence}")
    }
}

/// `true` se il prompt dice gia' come verificare il lavoro: una verifica esplicita, un comando
/// di verifica da eseguire, oppure l'esito che deve passare.
pub fn has_verification(prompt: &str) -> bool {
    let toks = tokens(prompt);
    if toks.is_empty() {
        return false;
    }
    // Intenzione esplicita di verificare o assicurarsi del risultato.
    if toks.iter().any(|t| t.starts_with("verif") || t.starts_with("assicur") || t == "ensure") {
        return true;
    }
    // «controlla che ...», «check that ...», «controlla i test»: serve un oggetto verificabile.
    for (i, t) in toks.iter().enumerate() {
        if t.starts_with("controll") || t == "check" {
            let after = window_after(&toks, i, 4);
            if after.iter().any(|x| *x == "che" || *x == "that" || is_verification_target(x)) {
                return true;
            }
        }
    }
    // Comando di verifica da eseguire: «esegui cargo test», «run the tests», «lancia pytest».
    for (i, t) in toks.iter().enumerate() {
        if matches!(
            t.as_str(),
            "esegui" | "eseguire" | "eseguo" | "lancia" | "lanciare" | "lancio" | "run" | "execute"
                | "prova" | "provare"
        ) {
            let after = window_after(&toks, i, 5);
            if after.iter().any(|x| is_verification_target(x)) {
                return true;
            }
        }
    }
    // «finché ... passa», «until ... passes», «fai passare i test».
    if contains_seq(&toks, &["fai", "passare"]) || contains_seq(&toks, &["make", "sure"]) {
        return true;
    }
    for (i, t) in toks.iter().enumerate() {
        if t == "finche" || t == "finché" || t == "until" {
            let after = window_after(&toks, i, 8);
            if after.iter().any(|x| matches!(x.as_str(), "passa" | "passano" | "passino" | "passa'" | "pass" | "passes" | "passing")) {
                return true;
            }
        }
    }
    // Esito atteso scritto nel prompt.
    const OUTCOMES: &[&[&str]] = &[
        &["deve", "passare"],
        &["devono", "passare"],
        &["dovrebbe", "passare"],
        &["dovrebbero", "passare"],
        &["non", "deve", "fallire"],
        &["non", "devono", "fallire"],
        &["should", "pass"],
        &["must", "pass"],
        &["must", "not", "fail"],
        &["risultato", "atteso"],
        &["expected", "result"],
        &["senza", "errori"],
        &["senza", "error"],
        &["no", "errors"],
    ];
    OUTCOMES.iter().any(|seq| contains_seq(&toks, seq))
}

/// Comando di verifica dichiarato nel prompt, se c'e' ed e' riconoscibile: e' quello che la
/// finestra registra nel file dei controlli per l'hook `Stop` (#160).
///
/// Ordine: un comando fra backtick (`cargo test sql::`), poi il comando che segue una frase di
/// verifica («finche ...», «verifica con ...», «esegui ...»), infine il primo comando noto del
/// testo quando il prompt dichiara comunque una verifica. `None` se il prompt non dichiara una
/// verifica o non nomina un comando eseguibile.
pub fn declared_verification(prompt: &str) -> Option<String> {
    if !has_verification(prompt) {
        return None;
    }
    if let Some(command) = verification_from_code(prompt) {
        return Some(command);
    }
    if let Some(command) = verification_from_trigger(prompt) {
        return Some(command);
    }
    command_from_prompt(prompt)
}

const VERIFY_TRIGGERS: &[&str] = &[
    "finche",
    "finché",
    "finche'",
    "until",
    "verifica con",
    "verificare con",
    "verifica tramite",
    "verificare tramite",
    "verifica usando",
    "verificare usando",
    "verifica che",
    "verificare che",
    "verifica se",
    "controlla che",
    "controllare che",
    "check that",
    "verify with",
    "verify that",
    "ensure",
    "assicurati che",
    "assicurarsi che",
    "make sure",
    "esegui",
    "eseguire",
    "eseguo",
    "lancia",
    "lanciare",
    "lancio",
    "run",
    "execute",
    "prova",
    "provare",
];

const COMMAND_STOP_WORDS: &[&str] = &[
    "passa", "passano", "passino", "passa'", "pass", "passes", "passing", "passi", "passare",
    "deve", "devono", "dovrebbe", "dovrebbero", "should", "must", "correggi", "correggere",
    "e", "and", "poi", "then", "prima", "before", "dopo", "after", "senza", "without", "che",
    "that", "per", "to",
];

fn trim_command_token(raw: &str) -> &str {
    raw.trim_matches(|c: char| matches!(c, '`' | '"' | '\'' | '(' | ')' | '[' | ']' | '{' | '}' | ',' | ';' | '!' | '?' | '.'))
}

fn verification_from_code(text: &str) -> Option<String> {
    let mut candidates: Vec<String> = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find('`') {
        let after = &rest[start + 1..];
        let Some(end) = after.find('`') else { break };
        let span = after[..end].trim();
        if looks_like_command(span) {
            candidates.push(span.to_string());
        }
        rest = &after[end + 1..];
    }
    candidates
        .iter()
        .find(|c| looks_like_verification(c))
        .cloned()
        .or_else(|| candidates.into_iter().next())
}

/// Un comando noto che comincia subito dopo `start` (salta spazi, backtick e virgolette).
/// Si ferma a fine riga, a punteggiatura di clausola o alle parole che chiudono la frase.
fn command_at(text: &str, start: usize) -> Option<String> {
    let mut rest = text.get(start..)?.trim_start_matches(|c: char| c.is_whitespace() || matches!(c, '`' | '"' | '\''));
    let mut out: Vec<String> = Vec::new();
    while !rest.is_empty() {
        if rest.starts_with('\n') || rest.starts_with('\r') {
            break;
        }
        let end = rest
            .find(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | '!' | '?' | '(' | ')' | '[' | ']' | '{' | '}'))
            .unwrap_or(rest.len());
        let raw = &rest[..end];
        let delim = rest[end..].chars().next();
        let token = trim_command_token(raw);
        if !token.is_empty() {
            let lower = token.to_lowercase();
            if out.is_empty() {
                if !command_runner(token) {
                    return None;
                }
                out.push(token.to_string());
            } else {
                if COMMAND_STOP_WORDS.contains(&lower.as_str()) {
                    break;
                }
                out.push(token.to_string());
                if out.len() >= 12 {
                    break;
                }
            }
            if raw.ends_with('.') {
                break;
            }
        }
        match delim {
            Some(c) if c == '\n' || c == '\r' => break,
            Some(c) if c.is_whitespace() => {
                let after = &rest[end..];
                let skip = after.len() - after.trim_start_matches(|c: char| c.is_whitespace() && c != '\n' && c != '\r').len();
                if skip == 0 {
                    break;
                }
                rest = &after[skip..];
            }
            Some(c) if matches!(c, ',' | ';' | '!' | '?' | '(' | ')' | '[' | ']' | '{' | '}') => break,
            Some(c) => rest = &rest[end + c.len_utf8()..],
            None => break,
        }
    }
    (!out.is_empty()).then(|| out.join(" "))
}

/// Comando noto dopo una frase che introduce una verifica («finche cargo test passa»).
fn verification_from_trigger(text: &str) -> Option<String> {
    let lower = text.to_lowercase();
    let mut hits: Vec<(usize, usize)> = Vec::new();
    for trigger in VERIFY_TRIGGERS {
        let mut from = 0;
        while let Some(rel) = lower[from..].find(trigger) {
            let start = from + rel;
            let end = start + trigger.len();
            let before = lower[..start].chars().next_back();
            let after = lower[end..].chars().next();
            let whole = |c: Option<char>| c.is_none_or(|c| !(c.is_alphanumeric() || c == '_'));
            if whole(before) && whole(after) && text.is_char_boundary(start) && text.is_char_boundary(end) {
                hits.push((start, end));
            }
            from = start + trigger.len();
        }
    }
    hits.sort_unstable();
    hits.dedup();
    for (_, end) in hits {
        if let Some(command) = command_at(text, end) {
            return Some(command);
        }
    }
    None
}

/// Primo comando noto nel testo (per «cargo test deve passare» senza frase introduttiva).
fn command_from_prompt(text: &str) -> Option<String> {
    let mut offset = 0;
    for raw in text.split_whitespace() {
        let start = text[offset..].find(raw).map(|i| offset + i).unwrap_or(offset);
        offset = start + raw.len();
        let word = trim_command_token(raw.trim_matches('`'));
        if word.is_empty() {
            continue;
        }
        if command_runner(word) {
            if let Some(command) = command_at(text, start) {
                return Some(command);
            }
        }
    }
    None
}

/// Ultimo comando fallito in una shell della cartella `folder`.
///
/// Si confrontano le cartelle normalizzate (`/` come separatore, senza `/` finale, senza badare
/// a maiuscole/minuscole). I comandi con codice di uscita `None` o `0` non sono falliti.
pub fn last_failed_command<'a>(history: &[ShellCommand<'a>], folder: &str) -> Option<&'a str> {
    let want = normalize_folder(folder);
    history.iter().rev().find_map(|h| {
        let failed = h.exit.is_some_and(|code| code != 0);
        let same = normalize_folder(h.folder) == want;
        (failed && same && !h.command.trim().is_empty()).then_some(h.command)
    })
}

/// Comandi del progetto candidati alla verifica, nell'ordine di priorita':
/// `cargo test` con un `Cargo.toml`, lo script `test` di `package.json`, gli altri script con
/// `test` o `check` nel nome, i comandi citati in `CLAUDE.md` e `AGENTS.md` (prima quelli che
/// sembrano di verifica). I doppioni si tolgono tenendo la prima occorrenza.
pub fn project_candidates(facts: &ProjectFacts<'_>) -> Vec<Proposal> {
    let mut out: Vec<Proposal> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut push = |command: String, source: Source, out: &mut Vec<Proposal>| {
        let key = command.trim().to_string();
        if !key.is_empty() && seen.insert(key.clone()) {
            out.push(Proposal { command: key, source });
        }
    };

    if facts.cargo_toml {
        push("cargo test".to_string(), Source::CargoToml, &mut out);
    }
    if let Some(json) = facts.package_json {
        for p in package_scripts(json) {
            push(p.command, p.source, &mut out);
        }
    }
    let mut instructions: Vec<Proposal> = Vec::new();
    if let Some(md) = facts.claude_md {
        instructions.extend(instructions_candidates(md));
    }
    if let Some(md) = facts.agents_md {
        instructions.extend(instructions_candidates(md));
    }
    // Prima i comandi che sembrano di verifica, poi gli altri citati nelle istruzioni.
    let (verify, rest): (Vec<_>, Vec<_>) =
        instructions.into_iter().partition(|p| looks_like_verification(&p.command));
    for p in verify.into_iter().chain(rest) {
        push(p.command, Source::Instructions, &mut out);
    }
    out
}

/// Propone una verifica per `prompt`: `None` se il prompt dice gia' come verificare o se non
/// c'e' nessun comando candidato.
///
/// Ordine: ultimo comando fallito in una shell della cartella del workspace, poi i candidati del
/// progetto ([`project_candidates`]).
pub fn propose(
    prompt: &str,
    folder: &str,
    history: &[ShellCommand<'_>],
    facts: &ProjectFacts<'_>,
) -> Option<Proposal> {
    if has_verification(prompt) {
        return None;
    }
    if let Some(command) = last_failed_command(history, folder) {
        return Some(Proposal { command: command.to_string(), source: Source::Terminal });
    }
    project_candidates(facts).into_iter().next()
}

/// Estrae il comando di verifica dichiarato nel prompt, se presente e riconoscibile come comando
/// eseguibile (usato dai controlli dell'hook `Stop` di #160).
///
/// Restituisce `None` se il prompt non dichiara una verifica ([`has_verification`] e' falso) o se
/// la verifica e' scritta solo a parole senza un comando preciso.
pub fn declared_command(prompt: &str) -> Option<String> {
    if !has_verification(prompt) {
        return None;
    }
    // 1. Clausola esplicita «finche' <comando> passa» / «until <command> passes» (anche con
    // backtick come quella inserita da «Applica»).
    if let Some(cmd) = command_in_until_clause(prompt) {
        return Some(cmd);
    }
    // 2. Code span fra backtick che contiene un comando eseguibile (preferendo quelli di verifica).
    let backtick_cmds: Vec<String> = inline_code_spans(prompt)
        .into_iter()
        .filter_map(normalize_command)
        .collect();
    if let Some(cmd) = backtick_cmds.iter().find(|c| looks_like_verification(c)) {
        return Some(cmd.clone());
    }
    if let Some(cmd) = backtick_cmds.first() {
        return Some(cmd.clone());
    }
    // 3. Comando non racchiuso fra backtick dopo verbi o parole chiave di verifica.
    extract_unquoted_command(prompt)
}

/// Comando fra «finche'/until» e «passa/passes», con o senza backtick.
fn command_in_until_clause(prompt: &str) -> Option<String> {
    let lower = prompt.to_lowercase();
    for marker in ["finché", "finche", "until"] {
        let mut search_from = 0;
        while let Some(rel) = lower[search_from..].find(marker) {
            let start = search_from + rel;
            let after_idx = start + marker.len();
            search_from = after_idx;
            if !is_word_boundary_before(&lower, start)
                || !is_word_boundary_after(&lower, after_idx)
            {
                continue;
            }
            let slice = &prompt[after_idx..];
            let slice_lower = &lower[after_idx..];
            let end_rel = ["passano", "passino", "passing", "passes", "passa", "pass"]
                .iter()
                .filter_map(|kw| find_whole_word(slice_lower, kw))
                .min();
            let Some(end_rel) = end_rel else { continue };
            let between = &slice[..end_rel];
            for span in inline_code_spans(between) {
                if let Some(cmd) = normalize_command(span) {
                    return Some(cmd);
                }
            }
            let plain = between.trim().trim_matches('`').trim();
            if let Some(cmd) = normalize_command(plain) {
                return Some(cmd);
            }
        }
    }
    None
}

/// Estrae un comando non racchiuso fra backtick (es. `verifica con cargo test`,
/// `esegui scripts/check-layers.ps1`).
fn extract_unquoted_command(prompt: &str) -> Option<String> {
    // Togliamo il contenuto fra backtick cosi' eventuali nomi di file o frammenti non interferiscono.
    let mut candidates: Vec<String> = Vec::new();
    for line in prompt.lines() {
        let words: Vec<&str> = line.split_whitespace().collect();
        let mut i = 0;
        while i < words.len() {
            let clean = trim_token_edges(words[i]);
            if clean.contains('`') || !looks_like_command(clean) {
                i += 1;
                continue;
            }
            let mut parts = vec![clean];
            let mut j = i + 1;
            while j < words.len() {
                let raw = words[j];
                let stripped = trim_token_edges(raw);
                if stripped.is_empty() || stripped.contains('`') {
                    break;
                }
                let lower = stripped.to_lowercase();
                if matches!(
                    lower.as_str(),
                    "dopo" | "prima" | "per" | "e" | "ed" | "and" | "then" | "before" | "after"
                        | "passa" | "passano" | "passino" | "pass" | "passes" | "passing"
                        | "deve" | "devono" | "dovrebbe" | "dovrebbero" | "should" | "must"
                        | "che" | "that" | "senza" | "con" | "with"
                ) {
                    break;
                }
                parts.push(stripped);
                j += 1;
                if raw.ends_with(['.', ',', ';', ':', '!', '?', ')']) {
                    break;
                }
            }
            let joined = parts.join(" ");
            if looks_like_command(&joined) {
                candidates.push(joined);
            }
            i = j;
        }
    }
    candidates
        .iter()
        .find(|c| looks_like_verification(c))
        .or_else(|| candidates.first())
        .cloned()
}

fn trim_token_edges(s: &str) -> &str {
    s.trim_matches(|c: char| matches!(c, ',' | ';' | ':' | '!' | '?' | ')' | '(' | '"' | '\'' | '«' | '»' | '“' | '”'))
        .trim_end_matches('.')
}

fn is_word_boundary_before(s: &str, idx: usize) -> bool {
    s[..idx].chars().next_back().is_none_or(|c| !c.is_alphanumeric())
}

fn is_word_boundary_after(s: &str, idx: usize) -> bool {
    s[idx..].chars().next().is_none_or(|c| !c.is_alphanumeric())
}

fn find_whole_word(haystack: &str, word: &str) -> Option<usize> {
    let mut from = 0;
    while let Some(rel) = haystack[from..].find(word) {
        let idx = from + rel;
        let end = idx + word.len();
        if is_word_boundary_before(haystack, idx) && is_word_boundary_after(haystack, end) {
            return Some(idx);
        }
        from = end;
    }
    None
}

/// Script di `package.json` che possono verificare il lavoro: `test` come `npm test`, gli altri
/// con `test` o `check` nel nome come `npm run <nome>`.
fn package_scripts(json: &str) -> Vec<Proposal> {
    let Ok(value) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let Some(scripts) = value.get("scripts").and_then(Value::as_object) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    if scripts.get("test").is_some_and(Value::is_string) {
        out.push(Proposal { command: "npm test".to_string(), source: Source::PackageTest });
    }
    for (name, body) in scripts {
        if name == "test" || !body.is_string() {
            continue;
        }
        let lower = name.to_lowercase();
        if lower.contains("test") || lower.contains("check") {
            out.push(Proposal {
                command: format!("npm run {name}"),
                source: Source::PackageScript,
            });
        }
    }
    out
}

/// Comandi citati in un file di istruzioni Markdown: righe di blocchi recintati, code span fra
/// backtick e voci di elenco che cominciano con un comando.
fn instructions_candidates(markdown: &str) -> Vec<Proposal> {
    let mut out = Vec::new();
    let mut in_fence = false;
    for line in markdown.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence {
            if let Some(cmd) = normalize_command(trimmed) {
                out.push(Proposal { command: cmd, source: Source::Instructions });
            }
            continue;
        }
        for span in inline_code_spans(trimmed) {
            if let Some(cmd) = normalize_command(span) {
                out.push(Proposal { command: cmd, source: Source::Instructions });
            }
        }
        let bullet = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
            .or_else(|| trimmed.strip_prefix("+ "));
        if let Some(rest) = bullet {
            if let Some(cmd) = normalize_command(rest.trim()) {
                if cmd.split_whitespace().count() <= 6 {
                    out.push(Proposal { command: cmd, source: Source::Instructions });
                }
            }
        }
    }
    out
}

/// Contenuto dei code span `...` di una riga (senza i backtick).
fn inline_code_spans(line: &str) -> Vec<&str> {
    let mut spans = Vec::new();
    let mut rest = line;
    while let Some(start) = rest.find('`') {
        let after = &rest[start + 1..];
        let Some(end) = after.find('`') else {
            break;
        };
        spans.push(&after[..end]);
        rest = &after[end + 1..];
    }
    spans
}

/// Normalizza una riga di comando (toglie il prompt `$ `, `> `, `PS> `) e la tiene solo se
/// sembra un comando eseguibile.
fn normalize_command(line: &str) -> Option<String> {
    let mut s = line.trim();
    for prefix in ["$ ", "> ", "PS> ", "PS C:\\> "] {
        if let Some(rest) = s.strip_prefix(prefix) {
            s = rest.trim();
            break;
        }
    }
    if looks_like_command(s) {
        Some(s.to_string())
    } else {
        None
    }
}

/// `true` se il token e' un runner noto o uno script locale `.ps1`/`.sh`/`.bat`/`.cmd`.
fn command_runner(token: &str) -> bool {
    const RUNNERS: &[&str] = &[
        "cargo", "npm", "npx", "pnpm", "yarn", "bun", "node", "deno", "python", "python3", "py",
        "pytest", "go", "dotnet", "make", "just", "zig", "tsc", "vitest", "jest", "mocha",
        "playwright", "pwsh", "powershell", "bash", "sh", "cmd",
    ];
    let lower = token.to_lowercase();
    let base = lower.rsplit(['/', '\\']).next().unwrap_or(&lower);
    let base = base.strip_suffix(".exe").unwrap_or(base);
    if RUNNERS.contains(&base) {
        return true;
    }
    let script = lower.ends_with(".ps1")
        || lower.ends_with(".sh")
        || lower.ends_with(".bat")
        || lower.ends_with(".cmd");
    let local = lower.starts_with("./")
        || lower.starts_with(".\\")
        || lower.starts_with("scripts/")
        || lower.starts_with("scripts\\");
    script && local
}

/// `true` se il testo comincia con un comando che si puo' eseguire in una shell (runner noti o
/// uno script `.ps1`/`.sh`/`.bat`/`.cmd`).
fn looks_like_command(s: &str) -> bool {
    if s.is_empty() || s.len() > 160 || s.contains('\n') {
        return false;
    }
    if s.starts_with('#') || s.starts_with("//") {
        return false;
    }
    if s.contains("&&") || s.contains("||") || s.contains('|') || s.contains(';') {
        return false;
    }
    let first = s.split_whitespace().next().unwrap_or("");
    command_runner(first)
}

/// `true` se il comando sembra di verifica (test, check, lint, build, verifica, formato...).
fn looks_like_verification(command: &str) -> bool {
    let lower = command.to_lowercase();
    [
        "test", "check", "lint", "clippy", "build", "verify", "fmt", "format", "typecheck",
        "tsc", "spec", "vet", "jest", "mocha", "vitest", "pytest",
    ]
    .iter()
    .any(|word| lower.contains(word))
}

/// Raccoglie i comandi con cui il prompt chiede di verificare.
fn is_verification_target(token: &str) -> bool {
    matches!(
        token,
        "test" | "tests" | "testing" | "cargo" | "npm" | "npx" | "pnpm" | "yarn" | "bun"
            | "pytest" | "vitest" | "jest" | "mocha" | "clippy" | "lint" | "check" | "build"
            | "compila" | "compilare" | "compili" | "funziona" | "funzionare" | "funziona'"
            | "works" | "work" | "passa" | "passano" | "pass" | "passes" | "script" | "scripts"
            | "comando" | "command"
    )
}

/// Token alfanumerici in minuscolo: la punteggiatura e i backtick separano le parole.
fn tokens(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
        .map(str::to_string)
        .collect()
}

/// Fino a `n` token dopo l'indice `i`.
fn window_after(toks: &[String], i: usize, n: usize) -> &[String] {
    let end = (i + 1 + n).min(toks.len());
    &toks[i + 1..end]
}

/// `true` se la sequenza di parole compare di seguito nei token.
fn contains_seq(toks: &[String], seq: &[&str]) -> bool {
    !seq.is_empty()
        && seq.len() <= toks.len()
        && toks.windows(seq.len()).any(|w| w.iter().zip(seq).all(|(a, b)| a == b))
}

/// Cartella normalizzata per il confronto: `/`, niente `/` finale, minuscole.
fn normalize_folder(folder: &str) -> String {
    let slash = folder.trim().replace('\\', "/");
    let trimmed = slash.trim_end_matches('/');
    if trimmed.is_empty() {
        String::new()
    } else {
        trimmed.to_lowercase()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shell<'a>(folder: &'a str, command: &'a str, exit: Option<i32>) -> ShellCommand<'a> {
        ShellCommand { folder, command, exit }
    }

    #[test]
    fn prompt_with_verification_has_no_note() {
        for prompt in [
            "verifica con cargo test",
            "correggi split finché `cargo test` passa",
            "correggi split finche cargo test passa",
            "correggi il bug: `cargo test` deve passare",
            "aggiungi la funzione e controlla che i test passino",
            "assicurati che i test passino",
            "esegui `cargo test` dopo la modifica",
            "run the tests before finishing",
            "fix the bug, make sure cargo test passes",
            "fix it until npm test passes",
            "il risultato atteso e' senza errori",
            "esegui scripts/check-layers.ps1",
        ] {
            assert!(has_verification(prompt), "dovrebbe avere una verifica: {prompt}");
        }
    }

    #[test]
    fn prompt_without_verification_gets_note() {
        for prompt in [
            "correggi split, non gestisce i blocchi PL/SQL",
            "correggi il salvataggio della bozza",
            "aggiungi un test per la funzione di split",
            "rivedi il diff di sql.rs",
            "cargo test fallisce su sql::",
            "",
        ] {
            assert!(!has_verification(prompt), "non dovrebbe avere una verifica: {prompt}");
        }
    }

    #[test]
    fn last_failed_is_taken_from_same_folder() {
        let history = [
            shell("C:\\proj\\web", "npm run build", Some(1)),
            shell("C:\\proj", "cargo test", Some(1)),
            shell("C:\\proj", "cargo fmt --check", Some(0)),
            shell("C:\\proj", "cargo clippy", Some(2)),
            shell("C:\\proj", "cargo test sql::", None),
            shell("C:\\proj\\sub", "cargo test sub::", Some(1)),
        ];
        assert_eq!(last_failed_command(&history, "c:\\proj\\"), Some("cargo clippy"));
        assert_eq!(last_failed_command(&history, "C:/proj"), Some("cargo clippy"));
        assert_eq!(last_failed_command(&history, "C:\\altra"), None);
        assert_eq!(last_failed_command(&[], "C:\\proj"), None);
        let only_ok = [shell("C:\\proj", "cargo test", Some(0))];
        assert_eq!(last_failed_command(&only_ok, "C:\\proj"), None);
    }

    #[test]
    fn cargo_project_proposes_cargo_test() {
        let facts = ProjectFacts { cargo_toml: true, ..Default::default() };
        let got = project_candidates(&facts);
        assert_eq!(got, vec![Proposal { command: "cargo test".into(), source: Source::CargoToml }]);
    }

    #[test]
    fn package_json_proposes_test_and_check_scripts() {
        let json = r#"{
            "name": "sito",
            "scripts": {
                "build": "vite build",
                "check": "tsc --noEmit",
                "test": "vitest",
                "test:unit": "vitest run",
                "lint": "eslint .",
                "pretest": "node setup.js"
            }
        }"#;
        let facts = ProjectFacts { package_json: Some(json), ..Default::default() };
        let cmds: Vec<(String, Source)> =
            project_candidates(&facts).into_iter().map(|p| (p.command, p.source)).collect();
        assert_eq!(cmds[0], ("npm test".to_string(), Source::PackageTest));
        assert_eq!(cmds[1], ("npm run check".to_string(), Source::PackageScript));
        assert_eq!(cmds[2], ("npm run test:unit".to_string(), Source::PackageScript));
        assert!(cmds.iter().any(|(c, _)| c == "npm run pretest"));
        assert!(!cmds.iter().any(|(c, _)| c == "npm run build" || c == "npm run lint"));

        // package.json senza script test: nessun `npm test`.
        let no_test = r#"{"scripts": {"build": "x"}}"#;
        let facts = ProjectFacts { package_json: Some(no_test), ..Default::default() };
        assert!(project_candidates(&facts).is_empty());

        // JSON non valido o senza scripts: nessun candidato e nessun panico.
        for bad in ["{", "{}", r#"{"scripts": []}"#] {
            let facts = ProjectFacts { package_json: Some(bad), ..Default::default() };
            assert!(project_candidates(&facts).is_empty());
        }
    }

    #[test]
    fn instructions_supply_commands() {
        let claude = r"# Progetto

Prima di committare esegui `cargo test` e `.\scripts\check-layers.ps1`.

```sh
$ cargo clippy --all-targets
# commento
cargo test --all-targets
```

- `cargo fmt --check`
- vedi `src/entity/sql.rs` per il modello
";
        let facts = ProjectFacts { claude_md: Some(claude), ..Default::default() };
        let cmds: Vec<String> = project_candidates(&facts).into_iter().map(|p| p.command).collect();
        assert!(cmds.contains(&"cargo test".to_string()));
        assert!(cmds.contains(&".\\scripts\\check-layers.ps1".to_string()));
        assert!(cmds.contains(&"cargo clippy --all-targets".to_string()));
        assert!(cmds.contains(&"cargo test --all-targets".to_string()));
        assert!(cmds.contains(&"cargo fmt --check".to_string()));
        assert!(!cmds.iter().any(|c| c.contains("src/entity") || c.contains("commento")));
        // I comandi di verifica vengono prima di quelli che non lo sembrano.
        let verify_pos = cmds.iter().position(|c| c == "cargo test").unwrap();
        assert_eq!(verify_pos, 0);
    }

    #[test]
    fn agents_md_is_used_and_duplicates_removed() {
        let facts = ProjectFacts {
            cargo_toml: true,
            claude_md: Some("Esegui `cargo test`."),
            agents_md: Some("Comandi:\n\n```\ncargo test\nnpm run check\n```"),
            ..Default::default()
        };
        let cmds: Vec<String> = project_candidates(&facts).into_iter().map(|p| p.command).collect();
        assert_eq!(cmds.iter().filter(|c| *c == "cargo test").count(), 1);
        assert!(cmds.contains(&"npm run check".to_string()));
    }

    #[test]
    fn propose_uses_terminal_then_project_then_nothing() {
        let facts = ProjectFacts {
            cargo_toml: true,
            package_json: Some(r#"{"scripts":{"test":"vitest"}}"#),
            ..Default::default()
        };
        let history = [shell("C:\\proj", "cargo test sql::", Some(101))];
        let got = propose("correggi split, non gestisce i blocchi PL/SQL", "C:\\proj", &history, &facts)
            .unwrap();
        assert_eq!(got.command, "cargo test sql::");
        assert_eq!(got.source, Source::Terminal);

        // Stessa cartella, nessun fallito: si ripiega sul progetto (`cargo test` prima di npm).
        let got = propose("correggi split, non gestisce i blocchi PL/SQL", "C:\\proj", &[], &facts)
            .unwrap();
        assert_eq!(got.command, "cargo test");
        assert_eq!(got.source, Source::CargoToml);

        // Altro workspace senza Cargo.toml: lo script test di package.json.
        let web = ProjectFacts {
            package_json: Some(r#"{"scripts":{"test":"vitest"}}"#),
            ..Default::default()
        };
        let got = propose("correggi il salvataggio della bozza", "C:\\web", &[], &web).unwrap();
        assert_eq!(got.command, "npm test");
        assert_eq!(got.source, Source::PackageTest);

        // Il prompt ha gia' una verifica: nessuna nota anche con comandi falliti.
        assert!(propose("verifica con cargo test", "C:\\proj", &history, &facts).is_none());

        // Nessun comando disponibile: nessuna proposta.
        let empty = ProjectFacts::default();
        assert!(propose("correggi la bozza", "C:\\vuoto", &[], &empty).is_none());
    }

    #[test]
    fn declared_verification_extracts_command_from_prompt() {
        // Comando fra backtick (anche con argomenti).
        assert_eq!(
            declared_verification("correggi finché `cargo test sql::` passa"),
            Some("cargo test sql::".into())
        );
        assert_eq!(
            declared_verification("correggi il bug: `cargo test` deve passare"),
            Some("cargo test".into())
        );
        assert_eq!(
            declared_verification("esegui `cargo test` dopo la modifica"),
            Some("cargo test".into())
        );
        // Senza backtick: comando dopo la frase di verifica.
        assert_eq!(
            declared_verification("correggi split finche cargo test passa"),
            Some("cargo test".into())
        );
        assert_eq!(declared_verification("verifica con cargo test"), Some("cargo test".into()));
        assert_eq!(
            declared_verification("fix it until npm test passes"),
            Some("npm test".into())
        );
        assert_eq!(
            declared_verification("esegui scripts/check-layers.ps1"),
            Some("scripts/check-layers.ps1".into())
        );
        assert_eq!(
            declared_verification("cargo test deve passare"),
            Some("cargo test".into())
        );
        // Verifica dichiarata senza un comando eseguibile: niente da registrare.
        assert_eq!(declared_verification("run the tests before finishing"), None);
        assert_eq!(declared_verification("assicurati che i test passino"), None);
        // Nessuna verifica dichiarata: niente comando anche se il testo cita `cargo test`.
        assert_eq!(declared_verification("cargo test fallisce su sql::"), None);
        assert_eq!(declared_verification("aggiungi un test per la funzione"), None);
        assert_eq!(declared_verification("correggi il salvataggio della bozza"), None);
        assert_eq!(declared_verification(""), None);
    }

    #[test]
    fn apply_sentence_and_title() {
        assert_eq!(note_title(Lang::It), "Manca la verifica");
        assert_eq!(note_title(Lang::En), "Missing verification");
        assert_eq!(
            apply_sentence("cargo test sql::", Lang::It),
            "correggi finché `cargo test sql::` passa"
        );
        assert_eq!(apply_sentence("npm test", Lang::En), "fix until `npm test` passes");
        assert_eq!(
            with_apply("correggi split, non gestisce i blocchi PL/SQL", "cargo test sql::", Lang::It),
            "correggi split, non gestisce i blocchi PL/SQL\ncorreggi finché `cargo test sql::` passa"
        );
        assert_eq!(with_apply("  ", "npm test", Lang::It), "correggi finché `npm test` passa");
    }

    #[test]
    fn declared_command_extracts_verification_commands_only() {
        assert_eq!(
            declared_command("correggi split, non gestisce i blocchi PL/SQL\ncorreggi finché `cargo test sql::` passa").as_deref(),
            Some("cargo test sql::")
        );
        assert_eq!(
            declared_command("fix until `npm run test:unit` passes").as_deref(),
            Some("npm run test:unit")
        );
        assert_eq!(declared_command("verifica con cargo test").as_deref(), Some("cargo test"));
        assert_eq!(
            declared_command("esegui `cargo test` dopo la modifica").as_deref(),
            Some("cargo test")
        );
        assert_eq!(
            declared_command("esegui scripts/check-layers.ps1").as_deref(),
            Some("scripts/check-layers.ps1")
        );
        assert_eq!(
            declared_command("correggi `split` in `src/entity/sql.rs` e verifica con `cargo test sql::`").as_deref(),
            Some("cargo test sql::")
        );
        assert_eq!(declared_command("correggi split finche cargo test passa").as_deref(), Some("cargo test"));
        assert_eq!(declared_command("verifica che i test passino"), None);
        assert_eq!(declared_command("run the tests before finishing"), None);
        assert_eq!(declared_command("cargo test fallisce su sql::"), None);
        assert_eq!(declared_command(""), None);
    }
}
