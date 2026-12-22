//! Conflitti fra il prompt e i file di istruzioni del workspace (caso I-38).
//!
//! Un file di istruzioni (`CLAUDE.md`, `AGENTS.md`, ...) può dire dove va una certa cosa
//! («Gli studi e gli approfondimenti vanno in `docs/studi/`»), mentre il prompt chiede di
//! metterla altrove («scrivi lo studio in `docs/kb/`»). Qui si estraggono dalle frasi le
//! terne **soggetto, polarità, oggetto** (per esempio `studio`, affermativa, `docs/studi`) e
//! si confrontano per soggetto e oggetto.
//!
//! La nota è **solo informativa e non blocca mai l'invio**: un prompt può voler cambiare una
//! regola di proposito. La precisione conta più della copertura: si riconoscono solo frasi
//! con un verbo chiaro, un soggetto semplice e una destinazione che sembra un percorso; nel
//! dubbio non si produce nessuna nota.
//!
//! Questo modulo è indipendente dalla finestra (`boundary`) e dai lettori dei file di
//! istruzioni: riceve il testo del prompt e i testi dei file già letti.

/// Polarità di una frase: affermativa (va/lascia in un certo posto) o negativa (non va lì).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Polarity {
    Affirmative,
    Negative,
}

/// Terna estratta da una frase: soggetto canonico, polarità, oggetto (destinazione normalizzata).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Triple {
    pub subject: String,
    pub polarity: Polarity,
    pub object: String,
    /// Frase originale (senza elenchi o marcatori Markdown), da citare nella nota.
    pub sentence: String,
}

/// Testo di un file di istruzioni del workspace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstructionFile {
    /// Nome mostrato nella nota (`CLAUDE.md`, `AGENTS.md`, ...).
    pub name: String,
    pub text: String,
}

impl InstructionFile {
    pub fn new(name: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            text: text.into(),
        }
    }
}

/// Possibile conflitto fra una regola dei file di istruzioni e una richiesta del prompt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Conflict {
    /// File di istruzioni che contiene la regola.
    pub file: String,
    /// Frase della regola, originale.
    pub rule: String,
    /// Frase del prompt, originale.
    pub prompt: String,
    /// Soggetto canonico condiviso.
    pub subject: String,
    pub rule_object: String,
    pub prompt_object: String,
}

impl Conflict {
    /// Nota informativa pronta da mostrare accanto al prompt; non impedisce l'invio.
    pub fn note(&self) -> String {
        format!(
            "Possibile conflitto con {}: «{}»; il prompt chiede «{}».",
            self.file, self.rule, self.prompt
        )
    }
}

/// Trova i possibili conflitti fra il prompt e i file di istruzioni.
///
/// Restituisce una nota per ogni coppia regola/prompt in conflitto, nell'ordine in cui
/// compaiono i file e le frasi. Una lista vuota significa nessun conflitto riconosciuto.
/// Non c'è mai un esito «bloccante»: la decisione resta a chi invia.
pub fn find_conflicts(prompt: &str, files: &[InstructionFile]) -> Vec<Conflict> {
    let prompt_triples = extract_triples(prompt);
    if prompt_triples.is_empty() {
        return Vec::new();
    }
    let mut out: Vec<Conflict> = Vec::new();
    for file in files {
        let rules = extract_triples(&file.text);
        for p in &prompt_triples {
            for r in &rules {
                if p.subject != r.subject || !contradict(p, r) {
                    continue;
                }
                let already = out.iter().any(|c| {
                    c.file == file.name && c.rule == r.sentence && c.prompt == p.sentence
                });
                if already {
                    continue;
                }
                out.push(Conflict {
                    file: file.name.clone(),
                    rule: r.sentence.clone(),
                    prompt: p.sentence.clone(),
                    subject: r.subject.clone(),
                    rule_object: r.object.clone(),
                    prompt_object: p.object.clone(),
                });
            }
        }
    }
    out
}

/// Estrae le terne soggetto/polarità/oggetto dalle frasi di un testo.
///
/// Le frasi senza verbo riconosciuto, soggetto utilizzabile o destinazione con forma di
/// percorso vengono ignorate (precisione prima di copertura).
pub fn extract_triples(text: &str) -> Vec<Triple> {
    let mut out = Vec::new();
    for sentence in sentences(text) {
        let subject_objects = parse_sentence(&sentence);
        for (subject, polarity, object) in subject_objects {
            if out.iter().any(|t: &Triple| {
                t.sentence == sentence && t.subject == subject && t.object == object
            }) {
                continue;
            }
            out.push(Triple {
                subject,
                polarity,
                object,
                sentence: sentence.clone(),
            });
        }
    }
    out
}

/// Due terne sullo stesso soggetto sono in contraddizione?
///
/// - due affermative: solo se indicano destinazioni diverse (non annidate);
/// - due negative: mai (due divieti diversi convivono);
/// - una affermativa e una negativa: solo se parlano della stessa destinazione.
fn contradict(prompt: &Triple, rule: &Triple) -> bool {
    match (rule.polarity, prompt.polarity) {
        (Polarity::Affirmative, Polarity::Affirmative) => {
            !same_or_nested(&rule.object, &prompt.object)
        }
        (Polarity::Negative, Polarity::Negative) => false,
        _ => rule.object == prompt.object,
    }
}

/// Stesso percorso, oppure uno dentro l'altro (`docs/studi` e `docs/studi/schede`).
fn same_or_nested(a: &str, b: &str) -> bool {
    a == b || b.starts_with(&format!("{a}/")) || a.starts_with(&format!("{b}/"))
}

/// Divide il testo in frasi; salta i blocchi di codice e toglie i marcatori di elenco.
fn sentences(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut in_fence = false;
    for raw_line in text.lines() {
        let trimmed = raw_line.trim();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence {
            continue;
        }
        let line = strip_line_prefix(trimmed).trim();
        if line.is_empty() {
            continue;
        }
        let chars: Vec<char> = line.chars().collect();
        let mut start = 0usize;
        for i in 0..chars.len() {
            if matches!(chars[i], '.' | ';' | '!' | '?') {
                let boundary = i + 1 >= chars.len() || chars[i + 1].is_whitespace();
                if boundary {
                    let s: String = chars[start..=i].iter().collect();
                    let s = s.trim();
                    if !s.is_empty() {
                        out.push(s.to_string());
                    }
                    start = i + 1;
                }
            }
        }
        if start < chars.len() {
            let s: String = chars[start..].iter().collect();
            let s = s.trim();
            if !s.is_empty() {
                out.push(s.to_string());
            }
        }
    }
    out
}

/// Toglie dall'inizio di una riga citazioni, titoli, elenchi puntati e numerati.
fn strip_line_prefix(mut line: &str) -> &str {
    loop {
        let t = line.trim_start();
        let mut stripped: Option<&str> = None;
        for p in ["> ", ">", "- [ ] ", "- [x] ", "- [X] ", "- ", "* ", "+ "] {
            if let Some(r) = t.strip_prefix(p) {
                stripped = Some(r);
                break;
            }
        }
        if stripped.is_none() {
            let hashes = t.chars().take_while(|c| *c == '#').count();
            if (1..=6).contains(&hashes) {
                let rest = &t[hashes..];
                if rest.is_empty() || rest.starts_with(' ') {
                    stripped = Some(rest);
                }
            }
        }
        if stripped.is_none() {
            let digits = t.chars().take_while(|c| c.is_ascii_digit()).count();
            if digits > 0 {
                let rest = &t[digits..];
                let mut chars = rest.chars();
                if let Some(sep) = chars.next() {
                    let after = chars.as_str();
                    if (sep == '.' || sep == ')') && (after.is_empty() || after.starts_with(' ')) {
                        stripped = Some(after);
                    }
                }
            }
        }
        match stripped {
            Some(r) => line = r,
            None => return t,
        }
    }
}

#[derive(Clone, Debug)]
struct Token {
    text: String,
    /// Il token era fra virgolette o backtick nella frase originale.
    quoted: bool,
    /// Dopo il token c'era una virgola o un punto e virgola (separa soggetti in elenco).
    sep_after: bool,
}

fn is_edge_punct(c: char) -> bool {
    matches!(
        c,
        '.' | ','
            | ';'
            | ':'
            | '!'
            | '?'
            | '('
            | ')'
            | '['
            | ']'
            | '{'
            | '}'
            | '<'
            | '>'
            | '*'
            | '_'
            | '#'
            | '~'
            | '`'
            | '"'
            | '\''
            | '«'
            | '»'
            | '“'
            | '”'
    )
}

fn tokenize(sentence: &str) -> Vec<Token> {
    sentence
        .split_whitespace()
        .filter_map(|raw| {
            let quoted = raw.contains('`')
                || raw.contains('"')
                || raw.contains('«')
                || raw.contains('»')
                || raw.contains('“')
                || raw.contains('”');
            let lower = raw.to_lowercase().replace('’', "'");
            let text = lower.trim_matches(is_edge_punct).to_string();
            if text.is_empty() {
                return None;
            }
            let sep_after = raw.ends_with(',') || raw.ends_with(";");
            Some(Token {
                text,
                quoted,
                sep_after,
            })
        })
        .collect()
}

const REQUEST_VERBS: &[&str] = &[
    "scrivi",
    "scrivere",
    "metti",
    "mettere",
    "salva",
    "salvare",
    "crea",
    "creare",
    "aggiungi",
    "aggiungere",
    "sposta",
    "spostare",
    "porta",
    "portare",
    "tieni",
    "tenere",
    "lascia",
    "lasciare",
    "inserisci",
    "inserire",
    "registra",
    "registrare",
    "aggiorna",
    "aggiornare",
    "organizza",
    "organizzare",
    "archivia",
    "archiviare",
    "conserva",
    "conservare",
    "carica",
    "caricare",
    "copia",
    "copiare",
    "write",
    "put",
    "save",
    "create",
    "add",
    "move",
    "keep",
    "store",
    "place",
    "copy",
];

const PREDICATES: &[&str] = &[
    "va",
    "vanno",
    "sta",
    "stanno",
    "sono",
    "è",
    "finisce",
    "finiscono",
    "vive",
    "vivono",
    "resta",
    "restano",
    "appartiene",
    "appartengono",
    "trova",
    "trovano",
    "trova",
    "mette",
    "mettono",
    "scrive",
    "scrivono",
    "salva",
    "salvano",
    "deve",
    "devono",
    "dovrebbe",
    "dovrebbero",
    "go",
    "goes",
    "belong",
    "belongs",
    "are",
    "is",
    "live",
    "lives",
    "sit",
    "sits",
    "should",
];

const DEST_MARKERS: &[&str] = &[
    "in", "into", "dentro", "sotto", "under", "nella", "nelle", "nello", "negli", "nel",
    "nei",
];

const PATH_FILLERS: &[&str] = &[
    "la", "il", "lo", "i", "gli", "le", "un", "uno", "una", "cartella", "directory", "folder",
    "dir", "di",
];

const FILLERS: &[&str] = &[
    "il", "lo", "la", "i", "gli", "le", "l", "un", "uno", "una", "dei", "degli", "delle",
    "del", "della", "dello", "dell", "al", "alla", "ai", "agli", "alle", "allo", "nel",
    "nella", "nello", "nei", "negli", "nelle", "su", "sul", "sulla", "sui", "sugli", "sulle",
    "con", "col", "per", "di", "da", "dal", "dalla", "dai", "dagli", "dalle", "tra", "fra",
    "tutti", "tutte", "tutto", "tutta", "ogni", "questo", "questa", "questi", "queste",
    "quel", "quella", "quei", "quelle", "suo", "sua", "suoi", "sue", "loro", "nuovo",
    "nuova", "nuovi", "nuove", "eventuale", "eventuali", "altro", "altra", "altri", "altre",
    "non", "the", "a", "an", "all", "every", "this", "that", "these", "those",
];

const CONNECTORS: &[&str] = &[
    "e", "o", "ed", "od", "and", "or", "oppure", "nonché", "nonche", "più", "piu",
];

const REJECT_SUBJECTS: &[&str] = &[
    "in", "di", "da", "a", "per", "con", "su", "tra", "fra", "e", "o", "non", "che", "cosa",
    "come", "dove", "quando", "modo", "caso", "parte", "tutto", "tutte", "niente", "qualcosa",
    "the", "a", "an", "to", "of", "on", "for", "with", "and", "or", "it", "this", "that",
    "is", "are", "be", "should", "must", "will", "write", "put", "save", "create", "add",
    "move", "keep", "store", "place", "copy", "go", "goes", "belong", "belongs", "live",
    "lives", "sit", "sits",
];

/// Estrae destinazione (indice del marker e oggetto normalizzato) dalla frase.
fn find_destination(tokens: &[Token]) -> Option<(usize, String)> {
    for (d, tok) in tokens.iter().enumerate() {
        if !DEST_MARKERS.contains(&tok.text.as_str()) {
            continue;
        }
        let mut i = d + 1;
        while i < tokens.len() && PATH_FILLERS.contains(&tokens[i].text.as_str()) {
            i += 1;
        }
        if i >= tokens.len() {
            continue;
        }
        if looks_like_path(&tokens[i]) {
            return Some((d, normalize_path(&tokens[i].text)));
        }
    }
    None
}

fn looks_like_path(tok: &Token) -> bool {
    let s = tok.text.as_str();
    if s.is_empty() {
        return false;
    }
    if s.contains('/') || s.contains('\\') {
        return true;
    }
    if s.starts_with('.') {
        return true;
    }
    if tok.quoted {
        return true;
    }
    if has_extension(s) {
        return true;
    }
    matches!(
        s,
        "tests"
            | "test"
            | "docs"
            | "src"
            | "tools"
            | "scripts"
            | "assets"
            | "site"
            | "features"
            | "kb"
            | "config"
            | "target"
            | "dist"
            | "app"
    )
}

fn has_extension(s: &str) -> bool {
    let Some(pos) = s.rfind('.') else {
        return false;
    };
    let pre = &s[..pos];
    let ext = &s[pos + 1..];
    !pre.is_empty()
        && !ext.is_empty()
        && ext.len() <= 5
        && ext.chars().all(|c| c.is_ascii_alphanumeric())
}

fn normalize_path(s: &str) -> String {
    let mut p = s.replace('\\', "/");
    while let Some(rest) = p.strip_prefix("./") {
        p = rest.to_string();
    }
    while p.len() > 1 && p.ends_with('/') {
        p.pop();
    }
    p
}

/// Trova soggetti e polarità nella parte della frase prima della destinazione.
fn parse_prefix(before: &[Token], object: &str) -> Vec<(String, Polarity, String)> {
    let Some((subject_tokens, polarity)) = split_subject(before) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for segment in split_segments(subject_tokens) {
        let Some(head) = segment_head(&segment) else {
            continue;
        };
        if !subject_is_usable(&head) {
            continue;
        }
        let subject = canonical_subject(&head);
        if !out.iter().any(|(s, _, _)| s == &subject) {
            out.push((subject, polarity, object.to_string()));
        }
    }
    out
}

fn split_subject(before: &[Token]) -> Option<(&[Token], Polarity)> {
    if before.is_empty() {
        return None;
    }
    // 1. Verbo all'inizio (imperativo: «scrivi lo studio in ...»).
    let mut start = 0usize;
    while start < before.len()
        && matches!(
            before[start].text.as_str(),
            "per" | "favore" | "please" | "poi" | "quindi" | "allora" | "ora"
        )
    {
        start += 1;
    }
    if start < before.len() && before[start].text == "non" {
        if start + 1 < before.len() && REQUEST_VERBS.contains(&before[start + 1].text.as_str()) {
            let subject = &before[start + 2..];
            if !subject.is_empty() {
                return Some((subject, Polarity::Negative));
            }
        }
    }
    if start < before.len() && REQUEST_VERBS.contains(&before[start].text.as_str()) {
        let subject = &before[start + 1..];
        if !subject.is_empty() {
            return Some((subject, Polarity::Affirmative));
        }
    }

    // 2. Predicato in fondo al soggetto («gli studi vanno in ...»).
    let mut pred_idx = None;
    for (i, tok) in before.iter().enumerate().skip(1) {
        if PREDICATES.contains(&tok.text.as_str()) {
            pred_idx = Some(i);
            break;
        }
    }
    let pred_idx = pred_idx?;
    let mut end = pred_idx;
    // Toglie il riflessivo che precede il predicato («si trovano», «si mettono»).
    if end > 0 && matches!(before[end - 1].text.as_str(), "si" | "ci" | "vi") {
        end -= 1;
    }
    let mut polarity = Polarity::Affirmative;
    if end > 0 && before[end - 1].text == "non" {
        polarity = Polarity::Negative;
        end -= 1;
    } else if before.first().map(|t| t.text == "non").unwrap_or(false) {
        polarity = Polarity::Negative;
    }
    if end == 0 {
        return None;
    }
    Some((&before[..end], polarity))
}

fn split_segments(tokens: &[Token]) -> Vec<Vec<&Token>> {
    let mut segments: Vec<Vec<&Token>> = vec![Vec::new()];
    for tok in tokens {
        if CONNECTORS.contains(&tok.text.as_str()) {
            segments.push(Vec::new());
            continue;
        }
        segments.last_mut().unwrap().push(tok);
        if tok.sep_after {
            segments.push(Vec::new());
        }
    }
    segments
}

/// Parola con l'articolo eliso tolto («l'studio» → «studio»).
fn strip_elision(word: &str) -> &str {
    for prefix in [
        "dell'", "dall'", "nell'", "sull'", "all'", "quest'", "l'", "un'", "senz'",
    ] {
        if let Some(rest) = word.strip_prefix(prefix) {
            if !rest.is_empty() {
                return rest;
            }
        }
    }
    word
}

fn segment_head(segment: &[&Token]) -> Option<String> {
    for tok in segment {
        let w = strip_elision(tok.text.as_str());
        if w.is_empty() || FILLERS.contains(&w) || CONNECTORS.contains(&w) {
            continue;
        }
        let w = w.trim_matches(is_edge_punct);
        if w.is_empty() {
            continue;
        }
        return Some(w.to_string());
    }
    None
}

fn subject_is_usable(word: &str) -> bool {
    word.chars().count() >= 2
        && word.chars().all(|c| c.is_alphabetic())
        && !REJECT_SUBJECTS.contains(&word)
}

fn canonical_subject(word: &str) -> String {
    let mapped = match word {
        "studi" | "studies" => Some("studio"),
        "studio" | "study" => Some("studio"),
        "approfondimenti" | "approfondimento" => Some("approfondimento"),
        "documenti" | "documento" => Some("documento"),
        "guide" | "guida" | "guides" => Some("guida"),
        "regole" | "regola" | "rules" => Some("regola"),
        "esempi" | "esempio" | "examples" | "example" => Some("esempio"),
        "piani" | "piano" | "plans" | "plan" => Some("piano"),
        "test" | "tests" => Some("test"),
        "file" | "files" => Some("file"),
        "docs" => Some("docs"),
        "kb" => Some("kb"),
        "screenshot" | "screenshots" => Some("screenshot"),
        "note" | "nota" | "notes" => Some("nota"),
        "fonti" | "fonte" => Some("fonte"),
        "immagini" | "immagine" | "images" | "image" => Some("immagine"),
        "pagine" | "pagina" | "pages" | "page" => Some("pagina"),
        "schede" | "scheda" => Some("scheda"),
        "ricerche" | "ricerca" => Some("ricerca"),
        "funzioni" | "funzione" => Some("funzione"),
        "connessioni" | "connessione" => Some("connessione"),
        "sessioni" | "sessione" => Some("sessione"),
        "impostazioni" | "impostazione" => Some("impostazione"),
        "configurazioni" | "configurazione" => Some("configurazione"),
        "domande" | "domanda" => Some("domanda"),
        "risposte" | "risposta" => Some("risposta"),
        "frasi" | "frase" => Some("frase"),
        "parole" | "parola" => Some("parola"),
        "righe" | "riga" => Some("riga"),
        "colonne" | "colonna" => Some("colonna"),
        "finestre" | "finestra" => Some("finestra"),
        "pannelli" | "pannello" => Some("pannello"),
        "comandi" | "comando" => Some("comando"),
        "tasti" | "tasto" => Some("tasto"),
        "codici" | "codice" => Some("codice"),
        "indici" | "indice" => Some("indice"),
        "utenti" | "utente" => Some("utente"),
        "agenti" | "agente" => Some("agente"),
        "clienti" | "cliente" => Some("cliente"),
        "servizi" | "servizio" => Some("servizio"),
        _ => None,
    };
    if let Some(m) = mapped {
        return m.to_string();
    }
    if word.ends_with("ioni") && word.chars().count() > 4 {
        return format!("{}ione", &word[..word.len() - 4]);
    }
    if word.ends_with("oni") && word.chars().count() > 3 {
        return format!("{}one", &word[..word.len() - 3]);
    }
    if word.ends_with("che") && word.chars().count() > 4 {
        return format!("{}ca", &word[..word.len() - 3]);
    }
    if word.ends_with("ghe") && word.chars().count() > 4 {
        return format!("{}ga", &word[..word.len() - 3]);
    }
    if word.ends_with('i') && word.chars().count() > 2 {
        return format!("{}o", &word[..word.len() - 1]);
    }
    word.to_string()
}

fn parse_sentence(sentence: &str) -> Vec<(String, Polarity, String)> {
    let tokens = tokenize(sentence);
    let Some((dest_idx, object)) = find_destination(&tokens) else {
        return Vec::new();
    };
    if dest_idx == 0 {
        return Vec::new();
    }
    parse_prefix(&tokens[..dest_idx], &object)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn claude(text: &str) -> InstructionFile {
        InstructionFile::new("CLAUDE.md", text)
    }

    const RULE_STUDI: &str = "Gli studi e gli approfondimenti vanno in `docs/studi/`.";

    #[test]
    fn i38_prompt_in_altro_posto_produce_una_nota() {
        let files = [claude(RULE_STUDI)];
        let conflicts = find_conflicts("scrivi lo studio in `docs/kb/`", &files);
        assert_eq!(conflicts.len(), 1, "{conflicts:#?}");
        let c = &conflicts[0];
        assert_eq!(c.file, "CLAUDE.md");
        assert_eq!(c.subject, "studio");
        assert_eq!(c.rule_object, "docs/studi");
        assert_eq!(c.prompt_object, "docs/kb");
        assert_eq!(c.rule, RULE_STUDI);
        let note = c.note();
        assert!(note.contains("CLAUDE.md"), "{note}");
        assert!(note.contains("docs/studi"), "{note}");
        assert!(note.contains("docs/kb"), "{note}");
        assert!(note.contains("Possibile conflitto"), "{note}");
    }

    #[test]
    fn i38_prompt_stesso_posto_nessuna_nota() {
        let files = [claude(RULE_STUDI)];
        let conflicts = find_conflicts("scrivi lo studio in `docs/studi/`", &files);
        assert!(conflicts.is_empty(), "{conflicts:#?}");
    }

    #[test]
    fn i38_prompt_altro_soggetto_nessuna_nota() {
        let files = [claude(RULE_STUDI)];
        let conflicts = find_conflicts("scrivi il riassunto in `docs/kb/`", &files);
        assert!(conflicts.is_empty(), "{conflicts:#?}");
    }

    #[test]
    fn non_blocca_mai_cioe_non_restituisce_esiti_ma_solo_note() {
        // L'API non ha un concetto di blocco: al massimo restituisce note informative.
        let files = [claude(RULE_STUDI)];
        let conflicts = find_conflicts("scrivi lo studio in `docs/kb/`", &files);
        assert_eq!(conflicts.len(), 1);
        assert!(!conflicts[0].note().to_lowercase().contains("blocca"));
    }

    #[test]
    fn stesso_percorso_annidato_non_e_conflitto() {
        let files = [claude(RULE_STUDI)];
        assert!(find_conflicts("scrivi lo studio in `docs/studi/schede/`", &files).is_empty());
        assert!(find_conflicts("metti lo studio in docs/studi", &files).is_empty());
    }

    #[test]
    fn percorsi_diversi_non_annidati_sono_conflitto() {
        let files = [claude("I test vanno in `tests/`.")];
        let conflicts = find_conflicts("metti i test in `src/test/`", &files);
        assert_eq!(conflicts.len(), 1);
        assert_eq!(conflicts[0].subject, "test");
    }

    #[test]
    fn negazione_contro_affermazione_stesso_oggetto() {
        let files = [claude("Gli studi vanno in `docs/studi/`.")];
        let conflicts = find_conflicts("non scrivere lo studio in docs/studi/", &files);
        assert_eq!(conflicts.len(), 1, "{conflicts:#?}");
        let conflicts2 = find_conflicts("lo studio non va in docs/studi/", &files);
        assert_eq!(conflicts2.len(), 1, "{conflicts2:#?}");
    }

    #[test]
    fn negazione_su_altro_oggetto_non_e_conflitto() {
        let files = [claude("Gli studi vanno in `docs/studi/`.")];
        assert!(find_conflicts("non scrivere lo studio in `docs/kb/`", &files).is_empty());
    }

    #[test]
    fn due_divieti_diversi_non_sono_conflitto() {
        let files = [claude("Gli studi non vanno in `docs/kb/`.")];
        assert!(find_conflicts("non scrivere lo studio in `docs/tmp/`", &files).is_empty());
    }

    #[test]
    fn soggetti_in_elenco_e_plurali_singolari() {
        let files = [claude("Gli studi, gli approfondimenti e i piani vanno in `docs/studi/`.")];
        let triples = extract_triples(RULE_STUDI);
        let subjects: Vec<_> = triples.iter().map(|t| t.subject.as_str()).collect();
        assert_eq!(subjects, vec!["studio", "approfondimento"]);

        let conflicts = find_conflicts("metti lo studio in docs/kb/", &files);
        assert_eq!(conflicts.len(), 1, "{conflicts:#?}");
        let conflicts = find_conflicts("metti i piani in docs/kb/", &files);
        assert_eq!(conflicts.len(), 1, "{conflicts:#?}");
    }

    #[test]
    fn una_sola_nota_per_coppia_di_frasi() {
        let files = [claude(
            "Gli studi e gli approfondimenti vanno in `docs/studi/`.",
        )];
        let conflicts =
            find_conflicts("scrivi gli studi e gli approfondimenti in `docs/kb/`", &files);
        assert_eq!(conflicts.len(), 1, "{conflicts:#?}");
    }

    #[test]
    fn cita_il_file_giusto_fra_piu_file() {
        let files = [
            InstructionFile::new("CLAUDE.md", "I test vanno in `tests/`."),
            InstructionFile::new("AGENTS.md", RULE_STUDI),
        ];
        let conflicts = find_conflicts("scrivi lo studio in `docs/kb/`", &files);
        assert_eq!(conflicts.len(), 1);
        assert_eq!(conflicts[0].file, "AGENTS.md");
        assert_eq!(conflicts[0].rule, RULE_STUDI);
    }

    #[test]
    fn marcatori_markdown_e_elenchi() {
        let files = [claude(
            "- **Studi**:\n  1. Gli studi vanno in `docs/studi/` (obbligatorio).\n",
        )];
        let conflicts = find_conflicts("scrivi lo studio in docs/kb/", &files);
        assert_eq!(conflicts.len(), 1, "{conflicts:#?}");
        assert_eq!(conflicts[0].rule, "Gli studi vanno in `docs/studi/` (obbligatorio).");
    }

    #[test]
    fn blocchi_di_codice_ignorati() {
        let files = [claude(
            "Esempio:\n```\nGli studi vanno in `docs/studi/`.\n```\n",
        )];
        assert!(find_conflicts("scrivi lo studio in `docs/kb/`", &files).is_empty());
    }

    #[test]
    fn frasi_senza_verbo_o_senza_percorso_ignorate() {
        let files = [claude(
            "Gli studi sono importanti.\nIl codice in `src/` usa Rust.\nCiao mondo in italiano.\n",
        )];
        assert!(find_conflicts("scrivi lo studio in `docs/kb/`", &files).is_empty());
        assert!(extract_triples("scrivi lo studio in italiano").is_empty());
    }

    #[test]
    fn inglese_minimo() {
        let files = [claude("Studies go in `docs/studi/`.")];
        let conflicts = find_conflicts("Write the study in `docs/kb/`", &files);
        assert_eq!(conflicts.len(), 1, "{conflicts:#?}");
        assert_eq!(conflicts[0].subject, "studio");
    }

    #[test]
    fn percorsi_con_backslash_normalizzati() {
        let files = [claude("Gli studi vanno in `docs\\studi\\`.")];
        let conflicts = find_conflicts("scrivi lo studio in docs/kb", &files);
        assert_eq!(conflicts.len(), 1);
        assert_eq!(conflicts[0].rule_object, "docs/studi");
        assert_eq!(conflicts[0].prompt_object, "docs/kb");
    }

    #[test]
    fn polarita_e_riflessivi() {
        let t = extract_triples("I test si trovano in `tests/`.");
        assert_eq!(t.len(), 1);
        assert_eq!(t[0].subject, "test");
        assert_eq!(t[0].polarity, Polarity::Affirmative);
        let t = extract_triples("I test non si trovano in `tests/`.");
        assert_eq!(t.len(), 1);
        assert_eq!(t[0].polarity, Polarity::Negative);
    }

    #[test]
    fn prompt_senza_parole_chiave_nessuna_nota() {
        let files = [claude(RULE_STUDI)];
        assert!(find_conflicts("ciao come stai", &files).is_empty());
        assert!(find_conflicts("", &files).is_empty());
        assert!(find_conflicts("scrivi lo studio in `docs/kb/`", &[]).is_empty());
    }
}
