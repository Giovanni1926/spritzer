//! Tipo di compito e caselle mancanti del prompt (I-29).
//!
//! Riconosce il tipo di compito (bug, feature, refactor, domanda, revisione, documentazione) da
//! parole chiave e verbi italiani e inglesi. Per ogni tipo le caselle sono dati statici, ognuna
//! con i suoi rilevatori; il risultato elenca le caselle mancanti, le note sulla consegna quando
//! si e' su un branch condiviso, la nota sul perimetro nei refactor e il perimetro dichiarato
//! (che serve anche all'hook `PreToolUse` di I-26).
//!
//! Tutto e' puro testo: il branch corrente arriva da [`crate::boundary::system::git`] a chi chiama.

use crate::entity::i18n::Lang;

/// Tipo di compito riconosciuto nel prompt.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TaskKind {
    Bug,
    Feature,
    Refactor,
    Question,
    Review,
    Documentation,
}

impl TaskKind {
    pub const ALL: [TaskKind; 6] = [
        TaskKind::Bug,
        TaskKind::Feature,
        TaskKind::Refactor,
        TaskKind::Question,
        TaskKind::Review,
        TaskKind::Documentation,
    ];

    /// Identificatore stabile (anche per disattivare le note in seguito).
    pub fn id(self) -> &'static str {
        match self {
            TaskKind::Bug => "bug",
            TaskKind::Feature => "feature",
            TaskKind::Refactor => "refactor",
            TaskKind::Question => "question",
            TaskKind::Review => "review",
            TaskKind::Documentation => "documentation",
        }
    }

    pub fn label(self, lang: Lang) -> &'static str {
        match lang {
            Lang::It => match self {
                TaskKind::Bug => "bug",
                TaskKind::Feature => "feature",
                TaskKind::Refactor => "refactor",
                TaskKind::Question => "domanda",
                TaskKind::Review => "revisione",
                TaskKind::Documentation => "documentazione",
            },
            Lang::En => match self {
                TaskKind::Bug => "bug",
                TaskKind::Feature => "feature",
                TaskKind::Refactor => "refactor",
                TaskKind::Question => "question",
                TaskKind::Review => "review",
                TaskKind::Documentation => "documentation",
            },
        }
    }

    /// Parole chiave e verbi che fanno riconoscere il tipo. Il suffisso `*` indica un prefisso
    /// (per le desinenze italiane e inglesi); altrimenti la parola o frase deve essere intera.
    pub fn keywords(self) -> &'static [&'static str] {
        match self {
            TaskKind::Bug => &[
                "bug", "error*", "errore", "errori", "crash*", "panic*", "panico", "eccezion*",
                "exception*", "traceback", "stack trace", "regression*", "regressione", "rotto",
                "rotta", "non funziona", "non passa", "non va", "non si apre", "si blocca",
                "fallisc*", "fallit*", "sbagliat*", "corregg*", "sistem*", "fix*", "risolv*",
                "ripara*", "debug*", "broken", "wrong", "fails", "failed", "failing",
                "doesn't work", "does not work", "not working",
            ],
            TaskKind::Feature => &[
                "aggiung*", "add", "adding", "implement*", "crea*", "create*", "nuov*", "new",
                "support*", "esport*", "export*", "import*", "integr*", "feature", "voglio",
                "vorrei", "sarebbe utile", "would be nice", "allow*", "abilita*", "let me",
            ],
            TaskKind::Refactor => &[
                "rinomin*", "rename*", "refactor*", "riorganizz*", "estrai*", "extract*",
                "sposta*", "move", "moving", "pulisci", "pulizia", "cleanup", "clean up",
                "semplific*", "simplif*", "ristruttur*", "restructur*", "spezza*", "dividi",
            ],
            TaskKind::Question => &[
                "perche", "come mai", "come faccio", "come si", "cosa fa",
                "che cosa", "cosa significa", "dove sta", "dove si trova", "dove e", "quando e",
                "chi lo", "chi la", "spiegami", "spiega", "dimmi", "why", "how", "what",
                "where", "when", "which", "who", "explain", "what's", "how's",
            ],
            TaskKind::Review => &[
                "rived*", "revision*", "recensisc*", "review*", "code review",
                "controlla il codice", "controlla questa", "controlla il diff",
                "guarda il diff", "ispeziona", "inspect", "verifica il diff", "check this",
                "look over",
            ],
            TaskKind::Documentation => &[
                "document*", "readme", "guida", "guide", "docstring", "commenta", "comment*",
                "docs", "manuale", "wiki", "write docs", "update the docs",
            ],
        }
    }

    /// Le caselle del tipo di compito.
    pub fn boxes(self) -> &'static [CheckBox] {
        match self {
            TaskKind::Bug => BUG_BOXES,
            TaskKind::Feature => FEATURE_BOXES,
            TaskKind::Refactor => REFACTOR_BOXES,
            TaskKind::Question => &[],
            TaskKind::Review => REVIEW_BOXES,
            TaskKind::Documentation => DOCUMENTATION_BOXES,
        }
    }
}

/// Un rilevatore di casella: la casella e' coperta se almeno un rilevatore trova qualcosa.
#[derive(Clone, Copy, Debug)]
pub enum Detector {
    /// Parole o frasi (stessa sintassi di [`TaskKind::keywords`], con `*` per il prefisso).
    Words(&'static [&'static str]),
    /// Codice fra backtick o blocco di codice.
    Code,
    /// Un percorso o un nome di file.
    Path,
    /// Un log, un'uscita di test o uno stack trace.
    Log,
    /// Un elenco di passi (righe numerate o puntate, o "passi:").
    Steps,
    /// Un perimetro dichiarato nel prompt (cfr. [`declared_scope`]).
    Scope,
}

impl Detector {
    fn matches(self, text: &str, lower: &str) -> bool {
        match self {
            Detector::Words(words) => words.iter().any(|w| find_keyword(lower, w)),
            Detector::Code => text.contains('`'),
            Detector::Path => !extract_paths(text).is_empty(),
            Detector::Log => is_log(lower),
            Detector::Steps => has_steps(text, lower),
            Detector::Scope => !declared_scope(text).is_empty(),
        }
    }
}

/// Una casella (voce da chiedersi) di un tipo di compito.
#[derive(Clone, Copy, Debug)]
pub struct CheckBox {
    pub id: &'static str,
    pub label_it: &'static str,
    pub label_en: &'static str,
    pub detectors: &'static [Detector],
}

impl CheckBox {
    pub fn label(&self, lang: Lang) -> &'static str {
        match lang {
            Lang::It => self.label_it,
            Lang::En => self.label_en,
        }
    }

    fn present(&self, text: &str, lower: &str) -> bool {
        self.detectors.iter().any(|d| d.matches(text, lower))
    }
}

const BUG_BOXES: &[CheckBox] = &[
    CheckBox {
        id: "observed",
        label_it: "comportamento osservato",
        label_en: "observed behavior",
        detectors: &[
            Detector::Words(&[
                "non passa", "non funziona", "non va", "non si apre", "si blocca", "mostra",
                "invece", "fallisc*", "errore", "error*", "crash*", "panic*", "sbagliat*",
                "rotto", "rotta", "fails", "failed", "shows", "instead", "wrong", "broken",
            ]),
            Detector::Log,
        ],
    },
    CheckBox {
        id: "reproduction",
        label_it: "riproduzione",
        label_en: "reproduction",
        detectors: &[
            Detector::Words(&[
                "riproduci", "riproduzione", "per riprodurre", "passi", "passo",
                "quando faccio", "quando si", "reproduce", "reproduction", "steps",
                "how to reproduce", "when i",
            ]),
            Detector::Steps,
            Detector::Log,
        ],
    },
    CheckBox {
        id: "verification",
        label_it: "verifica",
        label_en: "verification",
        detectors: &[Detector::Words(&[
            "verifica", "verificat*", "verify", "verification", "controlla che", "check that",
            "dovrebbe passare", "deve passare", "should pass", "risultato atteso",
            "expected result", "atteso", "senza errori", "e' sistemato",
        ])],
    },
];

const FEATURE_BOXES: &[CheckBox] = &[
    CheckBox {
        id: "start",
        label_it: "punto di avvio",
        label_en: "entry point",
        detectors: &[Detector::Words(&[
            "menu", "pulsante", "bottone", "tasto", "scorciatoia", "pannello", "finestra",
            "tab", "barra", "comando", "button", "shortcut", "toolbar", "command", "panel",
            "window", "screen", "tooltip", "impostazioni", "settings",
        ])],
    },
    CheckBox {
        id: "content",
        label_it: "cosa fa e su quali dati",
        label_en: "what it does and on which data",
        detectors: &[Detector::Words(&[
            "righe", "colonne", "selezione", "tutte", "tutti", "tutte le", "risultat*", "celle",
            "contenuto", "dati", "elementi", "voci", "rows", "columns", "selection", "all",
            "result*", "cells", "content", "data", "items", "entries", "per ogni", "for each",
        ])],
    },
];

const REFACTOR_BOXES: &[CheckBox] = &[
    CheckBox {
        id: "scope",
        label_it: "perimetro",
        label_en: "scope",
        detectors: &[
            Detector::Scope,
            Detector::Words(&[
                "stesso file", "un solo file", "solo questo file", "e chi la chiama",
                "chi lo chiama", "chi la chiama", "chiamanti", "callers", "call sites",
                "tutti gli usi", "all usages", "single file", "same file", "caller*",
            ]),
        ],
    },
    CheckBox {
        id: "behavior",
        label_it: "comportamento invariato",
        label_en: "unchanged behavior",
        detectors: &[Detector::Words(&[
            "stesso comportamento", "senza cambiare", "nessun cambio", "invariato", "invariata",
            "verifica", "test", "same behavior", "unchanged", "no behavior", "verify", "tests",
        ])],
    },
];

const REVIEW_BOXES: &[CheckBox] = &[
    CheckBox {
        id: "subject",
        label_it: "cosa rivedere",
        label_en: "what to review",
        detectors: &[
            Detector::Words(&[
                "diff", "branch", "ramo", "pr", "pull request", "merge request", "commit",
                "modifiche", "changes", "file", "cartella", "codice", "code", "funzione",
                "function", "classe", "class", "questo", "questa", "these", "this",
            ]),
            Detector::Path,
            Detector::Code,
        ],
    },
    CheckBox {
        id: "focus",
        label_it: "cosa controllare",
        label_en: "what to look for",
        detectors: &[Detector::Words(&[
            "correttezza", "sicurezza", "stile", "prestazioni", "errori", "bug", "criteri",
            "focus", "attenzione", "controlla che", "verifica che", "security", "style",
            "performance", "criteria", "look for", "check for", "errors", "correctness",
        ])],
    },
];

const DOCUMENTATION_BOXES: &[CheckBox] = &[
    CheckBox {
        id: "target",
        label_it: "documento da aggiornare",
        label_en: "document to update",
        detectors: &[
            Detector::Words(&[
                "readme", "docs/", "documentazione", "guida", "pagina", "sezione", "wiki",
                "manuale", "docstring", "commento", "guide", "page", "section", "manual",
                "docs", "documentation",
            ]),
            Detector::Path,
        ],
    },
    CheckBox {
        id: "content",
        label_it: "cosa spiegare",
        label_en: "what to explain",
        detectors: &[Detector::Words(&[
            "spiega", "descrivi", "descrivere", "aggiungi", "sezione", "argomento", "esempio",
            "passi", "come", "cosa", "perche", "explain", "describe", "add", "example",
            "steps", "how", "what", "why", "topic",
        ])],
    },
];

/// Una casella mancante nel prompt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MissingBox {
    pub id: &'static str,
    pub label_it: &'static str,
    pub label_en: &'static str,
}

impl MissingBox {
    pub fn label(&self, lang: Lang) -> &'static str {
        match lang {
            Lang::It => self.label_it,
            Lang::En => self.label_en,
        }
    }
}

/// Categoria di una nota.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NoteKind {
    MissingBox,
    Delivery,
    Scope,
}

/// Una nota prodotta dall'analisi del tipo di compito.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Note {
    /// Casella mancante (identificata da `kind` e `id`).
    Missing {
        kind: TaskKind,
        id: &'static str,
        label_it: &'static str,
        label_en: &'static str,
    },
    /// Per una domanda la consegna e' una risposta, non una modifica.
    QuestionAnswer,
    /// Su un branch condiviso la consegna va detta esplicitamente.
    SharedBranchDelivery { branch: String },
    /// Nei refactor va detto se il perimetro tocca solo il file o anche i chiamanti.
    RefactorScope,
}

impl Note {
    pub fn kind(&self) -> NoteKind {
        match self {
            Note::Missing { .. } => NoteKind::MissingBox,
            Note::QuestionAnswer | Note::SharedBranchDelivery { .. } => NoteKind::Delivery,
            Note::RefactorScope => NoteKind::Scope,
        }
    }

    /// Regola che ha prodotto la nota (stabile, per disattivarla).
    pub fn rule(&self) -> &'static str {
        match self {
            Note::Missing { id, .. } => id,
            Note::QuestionAnswer => "delivery-answer",
            Note::SharedBranchDelivery { .. } => "delivery-shared-branch",
            Note::RefactorScope => "refactor-scope",
        }
    }

    /// Testo mostrato all'utente nella lingua dell'interfaccia.
    pub fn text(&self, lang: Lang) -> String {
        match self {
            Note::Missing { label_it, label_en, .. } => {
                let label = if lang == Lang::En { label_en } else { label_it };
                match lang {
                    Lang::It => format!("Manca: {}.", label),
                    Lang::En => format!("Missing: {}.", label),
                }
            }
            Note::QuestionAnswer => match lang {
                Lang::It => "Consegna: una risposta.".to_string(),
                Lang::En => "Delivery: an answer.".to_string(),
            },
            Note::SharedBranchDelivery { branch } => match lang {
                Lang::It => format!(
                    "Consegna: sei su {branch}, un branch condiviso: indica la consegna (commit, branch nuovo, push o PR)."
                ),
                Lang::En => format!(
                    "Delivery: you are on {branch}, a shared branch: state the delivery (commit, new branch, push or PR)."
                ),
            },
            Note::RefactorScope => match lang {
                Lang::It => {
                    "Perimetro: indica se la modifica resta in un solo file o tocca anche chi lo chiama."
                        .to_string()
                }
                Lang::En => {
                    "Scope: state whether the change stays in one file or also touches its callers."
                        .to_string()
                }
            },
        }
    }
}

/// Come consegnare il lavoro (parole esplicite nel prompt).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Delivery {
    pub commit: bool,
    pub push: bool,
    pub new_branch: bool,
    pub pull_request: bool,
    pub answer: bool,
}

impl Delivery {
    /// Il prompt dice almeno una volta come consegnare.
    pub fn stated(self) -> bool {
        self.commit || self.push || self.new_branch || self.pull_request || self.answer
    }
}

/// Risultato dell'analisi del tipo di compito.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Analysis {
    pub kind: Option<TaskKind>,
    pub missing: Vec<MissingBox>,
    pub notes: Vec<Note>,
    /// Percorsi dichiarati come perimetro (anche per l'hook di I-26); vuoto se non dichiarato.
    pub scope: Vec<String>,
    pub delivery: Delivery,
}

impl Analysis {
    /// I testi delle note nella lingua richiesta.
    pub fn note_texts(&self, lang: Lang) -> Vec<String> {
        self.notes.iter().map(|n| n.text(lang)).collect()
    }
}

/// Analizza `text` (il prompt) e il branch corrente, se noto.
pub fn analyze(text: &str, branch: Option<&str>) -> Analysis {
    let lower = normalize(text);
    let kind = classify_lower(&lower);
    let scope = declared_scope(text);
    let delivery = detect_delivery(text);

    let mut missing = Vec::new();
    if let Some(kind) = kind {
        for b in kind.boxes() {
            if !b.present(text, &lower) {
                missing.push(MissingBox { id: b.id, label_it: b.label_it, label_en: b.label_en });
            }
        }
    }

    let mut notes = Vec::new();
    for m in &missing {
        // Il perimetro mancante nei refactor ha la nota piu' specifica piu' sotto.
        if kind == Some(TaskKind::Refactor) && m.id == "scope" {
            continue;
        }
        notes.push(Note::Missing {
            kind: kind.unwrap_or(TaskKind::Bug),
            id: m.id,
            label_it: m.label_it,
            label_en: m.label_en,
        });
    }

    match kind {
        Some(TaskKind::Question) => notes.push(Note::QuestionAnswer),
        Some(TaskKind::Refactor) if scope.is_empty() => notes.push(Note::RefactorScope),
        _ => {}
    }

    if kind != Some(TaskKind::Question)
        && !delivery.stated()
        && let Some(branch) = branch.filter(|b| is_shared_branch(b))
    {
        notes.push(Note::SharedBranchDelivery { branch: branch.trim().to_string() });
    }

    Analysis { kind, missing, notes, scope, delivery }
}

/// Riconosce il tipo di compito; `None` se il prompt non da' indizi sufficienti.
pub fn classify(text: &str) -> Option<TaskKind> {
    classify_lower(&normalize(text))
}

fn classify_lower(lower: &str) -> Option<TaskKind> {
    // A parita' di parole chiave vince il tipo la cui prima parola chiave compare prima nel testo
    // (es. "documenta la nuova esportazione nella guida" e' documentazione, non feature).
    let mut best: Option<(TaskKind, usize, usize)> = None;
    for kind in TaskKind::ALL {
        let mut score = 0usize;
        let mut first: Option<usize> = None;
        for kw in kind.keywords() {
            if let Some(pos) = find_keyword_pos(lower, kw) {
                score += 1;
                first = Some(first.map_or(pos, |f| f.min(pos)));
            }
        }
        if kind == TaskKind::Question
            && let Some(pos) = lower.find('?')
        {
            score += 1;
            first = Some(first.map_or(pos, |f| f.min(pos)));
        }
        if score == 0 {
            continue;
        }
        let pos = first.unwrap_or(usize::MAX);
        let better = match best {
            None => true,
            Some((_, best_score, best_pos)) => {
                score > best_score || (score == best_score && pos < best_pos)
            }
        };
        if better {
            best = Some((kind, score, pos));
        }
    }
    best.map(|(kind, _, _)| kind)
}

/// Branch condivisi su cui una modifica non va lasciata senza una consegna dichiarata.
pub const SHARED_BRANCHES: &[&str] = &["main", "master", "develop", "trunk"];

/// Il branch e' uno dei branch condivisi (main, master, develop, trunk)?
pub fn is_shared_branch(branch: &str) -> bool {
    let b = branch.trim();
    let b = b.strip_prefix("refs/heads/").unwrap_or(b);
    SHARED_BRANCHES.iter().any(|s| s.eq_ignore_ascii_case(b))
}

/// Consegne esplicite presenti nel prompt.
pub fn detect_delivery(text: &str) -> Delivery {
    let lower = normalize(text);
    let any = |words: &[&str]| words.iter().any(|w| find_keyword(&lower, w));
    Delivery {
        commit: any(&["commit", "committa", "committare", "fai il commit", "do the commit"]),
        push: any(&["push", "pusha", "pushare", "spingi", "spingere"]),
        new_branch: any(&[
            "branch nuovo",
            "nuovo branch",
            "nuovo ramo",
            "ramo nuovo",
            "crea un branch",
            "crea il branch",
            "apri un branch",
            "su un branch",
            "su un nuovo branch",
            "new branch",
            "create a branch",
            "create branch",
            "feature branch",
        ]),
        pull_request: any(&[
            "pull request",
            "pr",
            "merge request",
            "apri una pr",
            "apri la pr",
            "open a pr",
            "open pr",
        ]),
        answer: any(&[
            "rispondi",
            "risposta",
            "rispondere",
            "solo la risposta",
            "answer",
            "reply",
            "just answer",
        ]),
    }
}

// ---------- testo ----------

fn normalize(text: &str) -> String {
    text.chars()
        .flat_map(|c| c.to_lowercase())
        .map(|c| match c {
            'à' | 'á' | 'â' | 'ã' | 'ä' => 'a',
            'è' | 'é' | 'ê' | 'ë' => 'e',
            'ì' | 'í' | 'î' | 'ï' => 'i',
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' => 'o',
            'ù' | 'ú' | 'û' | 'ü' => 'u',
            '’' => '\'',
            _ => c,
        })
        .collect()
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn find_keyword(hay: &str, kw: &str) -> bool {
    find_keyword_pos(hay, kw).is_some()
}

fn find_keyword_pos(hay: &str, kw: &str) -> Option<usize> {
    let hay = normalize(hay);
    let kw = normalize(kw);
    match kw.strip_suffix('*') {
        Some(stem) if !stem.is_empty() => find_prefix_pos(&hay, stem),
        _ => find_exact_pos(&hay, &kw),
    }
}

fn find_exact_pos(hay: &str, needle: &str) -> Option<usize> {
    if needle.is_empty() {
        return None;
    }
    let mut start = 0;
    while let Some(rel) = hay[start..].find(needle) {
        let pos = start + rel;
        let end = pos + needle.len();
        let before = hay[..pos].chars().next_back();
        let after = hay[end..].chars().next();
        if before.is_none_or(|c| !is_word_char(c)) && after.is_none_or(|c| !is_word_char(c)) {
            return Some(pos);
        }
        start = pos + hay[pos..].chars().next().map_or(1, |c| c.len_utf8());
    }
    None
}

fn find_prefix_pos(hay: &str, stem: &str) -> Option<usize> {
    if stem.is_empty() {
        return None;
    }
    let mut start = 0;
    while let Some(rel) = hay[start..].find(stem) {
        let pos = start + rel;
        let before = hay[..pos].chars().next_back();
        if before.is_none_or(|c| !is_word_char(c)) {
            return Some(pos);
        }
        start = pos + hay[pos..].chars().next().map_or(1, |c| c.len_utf8());
    }
    None
}

fn is_log(lower: &str) -> bool {
    [
        "panicked at",
        "stack backtrace",
        "thread '",
        "traceback",
        "test result:",
        "failures:",
        "error[",
        "caused by",
        "exception",
    ]
    .iter()
    .any(|m| lower.contains(m))
}

fn has_steps(text: &str, lower: &str) -> bool {
    if lower.contains("passi:") || lower.contains("steps:") {
        return true;
    }
    let mut n = 0usize;
    for line in text.lines() {
        let l = line.trim_start();
        let numbered = {
            let digits: String = l.chars().take_while(|c| c.is_ascii_digit()).collect();
            !digits.is_empty()
                && (l[digits.len()..].starts_with('.') || l[digits.len()..].starts_with(')'))
        };
        let bullet = l.starts_with("- ") || l.starts_with("* ") || l.starts_with("• ");
        if numbered || bullet {
            n += 1;
            if n >= 2 {
                return true;
            }
        }
    }
    false
}

// ---------- perimetro dichiarato ----------

const SCOPE_TRIGGERS: &[&str] = &[
    "solo",
    "soltanto",
    "solamente",
    "only",
    "just",
    "limita a",
    "limita il",
    "limita la",
    "limita i",
    "limita gli",
    "limita le",
    "limitata a",
    "limitato a",
    "limitati a",
    "limitate a",
    "limitare a",
    "limit to",
    "limited to",
    "restrict to",
    "restricted to",
    "confina a",
    "confina il",
    "confina la",
];

/// I percorsi dichiarati come perimetro nel prompt ("modifica solo `src/entity/sql.rs`").
pub fn declared_scope(text: &str) -> Vec<String> {
    let lower = text.to_lowercase();
    let mut ends = Vec::new();
    for trigger in SCOPE_TRIGGERS {
        ends.extend(keyword_end_positions(&lower, trigger));
    }
    ends.sort_unstable();
    ends.dedup();

    let mut out: Vec<String> = Vec::new();
    for end in ends {
        let mut end = end.min(text.len());
        while end < text.len() && !text.is_char_boundary(end) {
            end += 1;
        }
        let clause = clause_after(text, end);
        for p in extract_paths(clause) {
            if !out.iter().any(|x| x.eq_ignore_ascii_case(&p)) {
                out.push(p);
            }
        }
    }
    out
}

fn keyword_end_positions(hay: &str, kw: &str) -> Vec<usize> {
    let mut out = Vec::new();
    let mut start = 0;
    while let Some(rel) = hay[start..].find(kw) {
        let pos = start + rel;
        let end = pos + kw.len();
        let before = hay[..pos].chars().next_back();
        let after = hay[end..].chars().next();
        if before.is_none_or(|c| !is_word_char(c)) && after.is_none_or(|c| !is_word_char(c)) {
            out.push(end);
        }
        start = pos + hay[pos..].chars().next().map_or(1, |c| c.len_utf8());
    }
    out
}

fn clause_after(text: &str, start: usize) -> &str {
    let mut end = text.len();
    let mut in_tick = false;
    for (i, c) in text[start..].char_indices() {
        let abs = start + i;
        if c == '`' {
            in_tick = !in_tick;
            continue;
        }
        if in_tick {
            continue;
        }
        if matches!(c, '\n' | ';' | '?' | '!') {
            end = abs;
            break;
        }
        if c == ':' {
            let next = text[abs + c.len_utf8()..].chars().next();
            if next.is_none_or(char::is_whitespace) {
                end = abs;
                break;
            }
        }
        if c == '.' {
            let next = text[abs + c.len_utf8()..].chars().next();
            if next.is_none_or(|n| n.is_whitespace() || matches!(n, ')' | ']' | '"' | '\'' | '`')) {
                end = abs;
                break;
            }
        }
    }
    &text[start..end]
}

/// Un tratto fra backtick e' un percorso e non un comando: se ha spazi deve comunque sembrare
/// un percorso (la prima parola ha separatori o un'estensione, nessun argomento con `-`).
fn tick_span_is_path(span: &str) -> bool {
    let trimmed = span.trim();
    if trimmed.is_empty() {
        return false;
    }
    let words: Vec<&str> = trimmed.split_whitespace().collect();
    if words.len() <= 1 {
        return is_path_like(&clean_token(trimmed));
    }
    if words.iter().any(|w| w.starts_with('-')) {
        return false;
    }
    is_path_like(&clean_token(words[0])) && is_path_like(&clean_token(trimmed))
}

fn extract_paths(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut push = |raw: &str| {
        let p = clean_token(raw);
        if is_path_like(&p) {
            let p = p.replace('\\', "/");
            let p = p.trim_matches('/').to_string();
            if !p.is_empty() && !out.iter().any(|x| x.eq_ignore_ascii_case(&p)) {
                out.push(p);
            }
        }
    };

    // Prima i tratti fra backtick, cosi' i percorsi con spazi restano interi. I comandi fra
    // backtick (es. `cargo test --manifest-path Cargo.toml`) non sono file del perimetro e il
    // loro contenuto non viene scandito come parole.
    let mut rest = String::with_capacity(text.len());
    let mut last = 0usize;
    let mut i = 0usize;
    while i < text.len() {
        if text.as_bytes()[i] == b'`' {
            rest.push_str(&text[last..i]);
            let after = i + 1;
            if let Some(rel) = text[after..].find('`') {
                let span = &text[after..after + rel];
                if tick_span_is_path(span) {
                    push(span);
                }
                rest.push(' ');
                i = after + rel + 1;
            } else {
                let span = &text[after..];
                if tick_span_is_path(span) {
                    push(span);
                }
                rest.push(' ');
                i = text.len();
            }
            last = i;
        } else {
            i += 1;
        }
    }
    rest.push_str(&text[last..]);

    for raw in rest.split_whitespace() {
        push(raw);
    }
    out
}

fn clean_token(raw: &str) -> String {
    raw.trim()
        .trim_matches(|c: char| {
            matches!(c, '"' | '\'' | '(' | ')' | '[' | ']' | '{' | '}' | ',' | ';' | ':' | '`')
        })
        .trim_end_matches('.')
        .to_string()
}

fn is_path_like(token: &str) -> bool {
    if token.len() < 3 || token.starts_with("http://") || token.starts_with("https://") {
        return false;
    }
    if matches!(token, "e.g" | "i.e" | "etc") {
        return false;
    }
    if token.contains('/') || token.contains('\\') {
        return true;
    }
    let Some((base, ext)) = token.rsplit_once('.') else {
        return false;
    };
    if base.is_empty() || base.len() > 64 {
        return false;
    }
    (1..=6).contains(&ext.len()) && ext.chars().all(|c| c.is_ascii_alphabetic())
}

/// Normalizza un percorso per il confronto con il perimetro.
fn norm_scope_path(p: &str) -> String {
    let mut s = p.trim().replace('\\', "/");
    while let Some(rest) = s.strip_prefix("./") {
        s = rest.to_string();
    }
    s.trim_start_matches('/').trim_end_matches('/').to_lowercase()
}

/// `path` e' dentro il perimetro dichiarato? Un perimetro vuoto lascia passare tutto (non e'
/// stato dichiarato); una cartella lascia passare i file sotto; un nome di file senza cartella
/// vale per quel nome ovunque.
pub fn in_scope(scope: &[String], path: &str) -> bool {
    if scope.is_empty() {
        return true;
    }
    let p = norm_scope_path(path);
    if p.is_empty() {
        return false;
    }
    scope.iter().any(|s| {
        let s = norm_scope_path(s);
        if s.is_empty() {
            return false;
        }
        p == s
            || p.starts_with(&format!("{s}/"))
            || (!s.contains('/') && p.ends_with(&format!("/{s}")))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_each_type_italian() {
        assert_eq!(classify("correggi il crash quando salvo il file"), Some(TaskKind::Bug));
        assert_eq!(
            classify("aggiungi alla griglia SQL un'esportazione in CSV"),
            Some(TaskKind::Feature)
        );
        assert_eq!(
            classify("rinomina `parse_status` in `parse_porcelain`"),
            Some(TaskKind::Refactor)
        );
        assert_eq!(
            classify("perché il pannello del consumo mostra il 50%?"),
            Some(TaskKind::Question)
        );
        assert_eq!(classify("rivedi queste modifiche alla finestra"), Some(TaskKind::Review));
        assert_eq!(classify("documenta la nuova esportazione nella guida"), Some(TaskKind::Documentation));
    }

    #[test]
    fn classifies_each_type_english() {
        assert_eq!(classify("fix the crash when saving a file"), Some(TaskKind::Bug));
        assert_eq!(classify("add CSV export to the SQL grid"), Some(TaskKind::Feature));
        assert_eq!(classify("rename parse_status to parse_porcelain"), Some(TaskKind::Refactor));
        assert_eq!(classify("why does the usage panel show 50%?"), Some(TaskKind::Question));
        assert_eq!(classify("review this diff"), Some(TaskKind::Review));
        assert_eq!(classify("document this function in the README"), Some(TaskKind::Documentation));
    }

    #[test]
    fn unknown_prompt_has_no_type() {
        assert_eq!(classify("ciao, buongiorno"), None);
        assert_eq!(classify(""), None);
    }

    #[test]
    fn i29_case_feature_on_develop() {
        let text = "aggiungi alla griglia SQL un'esportazione in CSV";
        let a = analyze(text, Some("develop"));
        assert_eq!(a.kind, Some(TaskKind::Feature));
        let ids: Vec<&str> = a.missing.iter().map(|m| m.id).collect();
        assert!(ids.contains(&"start"), "manca il punto di avvio: {ids:?}");
        assert!(ids.contains(&"content"), "manca che cosa esporta: {ids:?}");
        assert!(a.notes.iter().any(|n| n.kind() == NoteKind::Delivery));
        let delivery_note = a
            .notes
            .iter()
            .find(|n| matches!(n, Note::SharedBranchDelivery { .. }))
            .expect("nota sulla consegna su branch condiviso");
        let msg = delivery_note.text(Lang::It);
        assert!(msg.contains("develop"));
        assert!(msg.contains("commit"));
        assert!(msg.contains("branch nuovo"));
        assert!(msg.contains("PR"));
    }

    #[test]
    fn i29_case_question_has_no_missing_boxes() {
        let text = "perché il pannello del consumo mostra il 50%?";
        let a = analyze(text, Some("develop"));
        assert_eq!(a.kind, Some(TaskKind::Question));
        assert!(a.missing.is_empty());
        assert_eq!(a.notes, vec![Note::QuestionAnswer]);
        assert!(a.notes[0].text(Lang::It).contains("risposta"));
        assert!(a.scope.is_empty());
    }

    #[test]
    fn i29_case_refactor_scope_note() {
        let text = "rinomina `parse_status` in `parse_porcelain`";
        let a = analyze(text, Some("feature/164-tipo-compito"));
        assert_eq!(a.kind, Some(TaskKind::Refactor));
        assert_eq!(a.scope, Vec::<String>::new(), "un simbolo fra backtick non e' un percorso");
        let ids: Vec<&str> = a.missing.iter().map(|m| m.id).collect();
        assert!(ids.contains(&"scope"));
        let note = a
            .notes
            .iter()
            .find(|n| matches!(n, Note::RefactorScope))
            .expect("nota sul perimetro");
        assert_eq!(note.kind(), NoteKind::Scope);
        let msg = note.text(Lang::It).to_lowercase();
        assert!(msg.contains("perimetro"));
        assert!(msg.contains("chi lo chiama"));
    }

    #[test]
    fn refactor_with_declared_scope_has_no_scope_note() {
        let text = "rinomina `parse_status` in `parse_porcelain`, modifica solo `src/boundary/system/git.rs`";
        let a = analyze(text, Some("feature/x"));
        assert_eq!(a.kind, Some(TaskKind::Refactor));
        assert_eq!(a.scope, vec!["src/boundary/system/git.rs"]);
        assert!(!a.missing.iter().any(|m| m.id == "scope"));
        assert!(!a.notes.iter().any(|n| matches!(n, Note::RefactorScope)));
    }

    #[test]
    fn i29_case_bug_with_log_only_needs_verification() {
        let text = "il test di split non passa più dopo le modifiche di ieri, sistemalo\n\nrunning 39 tests\ntest entity::sql::tests::split_plsql_units ... FAILED\nthread 'entity::sql::tests::split_plsql_units' panicked at src\\entity\\sql.rs:2014:9:\nstack backtrace:\n   0: std::panicking::begin_panic_handler\ntest result: FAILED. 38 passed; 1 failed";
        let a = analyze(text, Some("feature/x"));
        assert_eq!(a.kind, Some(TaskKind::Bug));
        let ids: Vec<&str> = a.missing.iter().map(|m| m.id).collect();
        assert_eq!(ids, vec!["verification"]);
        assert!(a.notes.iter().any(|n| n.rule() == "verification"));
        assert!(a.notes.iter().all(|n| !matches!(n, Note::SharedBranchDelivery { .. })));
    }

    #[test]
    fn bug_with_all_boxes_has_no_notes() {
        let text = "correggi il bug: il pannello mostra 50% invece di 100%.\nRiproduzione:\n1. apri il pannello\n2. premi aggiorna\nVerifica: dovrebbe passare senza errori.";
        let a = analyze(text, Some("feature/x"));
        assert_eq!(a.kind, Some(TaskKind::Bug));
        assert!(a.missing.is_empty(), "caselle mancanti: {:?}", a.missing);
        assert!(a.notes.is_empty(), "note: {:?}", a.notes);
    }

    #[test]
    fn review_and_documentation_boxes() {
        let review = "rivedi questo diff controllando sicurezza e stile";
        let a = analyze(review, Some("feature/x"));
        assert_eq!(a.kind, Some(TaskKind::Review));
        assert!(a.missing.is_empty(), "caselle mancanti: {:?}", a.missing);

        let docs = "documenta la nuova esportazione nella guida, spiega come si usa";
        let a = analyze(docs, Some("feature/x"));
        assert_eq!(a.kind, Some(TaskKind::Documentation));
        assert!(a.missing.is_empty(), "caselle mancanti: {:?}", a.missing);

        let vague_review = "rivedi questo";
        let a = analyze(vague_review, Some("feature/x"));
        assert_eq!(a.kind, Some(TaskKind::Review));
        assert!(a.missing.iter().any(|m| m.id == "focus"));
    }

    #[test]
    fn shared_branch_delivery_note_only_when_not_stated() {
        let text = "aggiungi un pulsante nella barra";
        let stated = format!("{text}, fai il commit su un branch nuovo");
        let a = analyze(&stated, Some("main"));
        assert!(a.delivery.commit);
        assert!(a.delivery.new_branch);
        assert!(!a.notes.iter().any(|n| matches!(n, Note::SharedBranchDelivery { .. })));

        for branch in ["main", "master", "develop", "trunk", "refs/heads/develop", "Develop"] {
            let a = analyze(text, Some(branch));
            assert!(
                a.notes.iter().any(|n| matches!(n, Note::SharedBranchDelivery { .. })),
                "branch {branch} deve avere la nota sulla consegna"
            );
        }
        for branch in ["feature/164", "(abc1234)"] {
            let a = analyze(text, Some(branch));
            assert!(!a.notes.iter().any(|n| matches!(n, Note::SharedBranchDelivery { .. })));
        }
        let a = analyze(text, None);
        assert!(!a.notes.iter().any(|n| matches!(n, Note::SharedBranchDelivery { .. })));
    }

    #[test]
    fn delivery_keywords() {
        let d = detect_delivery("fai il commit e apri una PR");
        assert!(d.commit && d.pull_request);
        assert!(!d.push && !d.new_branch && !d.answer);
        let d = detect_delivery("push on a new branch");
        assert!(d.push && d.new_branch && !d.commit);
        let d = detect_delivery("rispondi solo con la causa");
        assert!(d.answer && !d.commit);
        let d = detect_delivery("rimuovi il commit precedente");
        assert!(d.commit);
    }

    #[test]
    fn declared_scope_extracts_paths() {
        assert_eq!(declared_scope("modifica solo `src/entity/sql.rs`"), vec!["src/entity/sql.rs"]);
        assert_eq!(
            declared_scope("modify only `src/entity/sql.rs` and `tests/sql.rs`"),
            vec!["src/entity/sql.rs", "tests/sql.rs"]
        );
        assert_eq!(declared_scope("solo git.rs"), vec!["git.rs"]);
        assert_eq!(declared_scope("limita a src/boundary/system/"), vec!["src/boundary/system"]);
        assert!(declared_scope("rinomina `parse_status` in `parse_porcelain`").is_empty());
        assert!(declared_scope("manca solo la verifica").is_empty());
        assert_eq!(
            declared_scope("modifica solo `src/a.rs`. poi altro a.rs"),
            vec!["src/a.rs"]
        );
        assert_eq!(
            declared_scope("modifica solo `src/my file.rs`"),
            vec!["src/my file.rs"]
        );
    }

    #[test]
    fn declared_scope_ignores_verify_command_and_manifest() {
        let prompt = "Solo `target/e2e/proj/src/calc.rs`: correggi la somma finché `cargo test --manifest-path target/e2e/proj/Cargo.toml` passa";
        assert_eq!(
            declared_scope(prompt),
            vec!["target/e2e/proj/src/calc.rs"]
        );
        assert_eq!(
            declared_scope("Solo `src/a.rs`: esegui cargo test --manifest-path Cargo.toml"),
            vec!["src/a.rs"]
        );
    }

    #[test]
    fn in_scope_checks_files_and_directories() {
        let scope = vec!["src/entity/sql.rs".to_string()];
        assert!(in_scope(&scope, "src/entity/sql.rs"));
        assert!(in_scope(&scope, "src\\entity\\sql.rs"));
        assert!(in_scope(&scope, "./src/entity/sql.rs"));
        assert!(!in_scope(&scope, "src/entity/git.rs"));

        let dir = vec!["src/entity".to_string()];
        assert!(in_scope(&dir, "src/entity/sql.rs"));
        assert!(!in_scope(&dir, "src/boundary/sql.rs"));

        let file = vec!["git.rs".to_string()];
        assert!(in_scope(&file, "src/boundary/system/git.rs"));
        assert!(!in_scope(&file, "src/boundary/system/git.rs.bak"));

        assert!(in_scope(&[], "anything"));
        assert!(!in_scope(&dir, ""));
    }

    #[test]
    fn note_texts_english() {
        let a = analyze("aggiungi un pulsante nella barra", Some("develop"));
        let texts = a.note_texts(Lang::En);
        assert!(texts.iter().any(|t| t.contains("Delivery")));
        assert!(texts.iter().any(|t| t.starts_with("Missing:")));
        let q = analyze("perché?", None);
        assert_eq!(q.note_texts(Lang::En), vec!["Delivery: an answer."]);
    }

    #[test]
    fn accents_and_prefix_matching() {
        assert!(find_keyword("perché il pannello", "perche"));
        assert!(find_keyword("rinominare la funzione", "rinomin*"));
        assert!(!find_keyword("nomino la variabile", "rinomin*"));
        assert!(!find_keyword("address the issue", "add"));
        assert!(find_keyword("add a button", "add"));
    }

    #[test]
    fn classification_tie_prefers_earliest_keyword() {
        assert_eq!(
            classify("documenta la nuova esportazione nella guida"),
            Some(TaskKind::Documentation)
        );
        assert_eq!(classify("rivedi la guida"), Some(TaskKind::Review));
    }
}
