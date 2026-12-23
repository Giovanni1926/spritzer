//! Template del Prompt Cleaner (issue #220).
//!
//! Dieci template fissi richiamati per nome: dati statici (id stabile, nomi in italiano e
//! inglese, descrizione, domanda della richiesta con esempio, tre sezioni, riga fissa solo per
//! `studio`) e funzioni pure per la ricerca per nome, le sezioni mancanti, i template aperti,
//! l'inserimento di una sezione, la rimozione delle sezioni vuote e lo stato del prompt.
//!
//! Tutto è testo: niente UI, niente disco. Le domande grigie non fanno parte del testo; nel
//! prompt restano solo le righe scritte (titoli compresi).

use crate::entity::i18n::Lang;
use std::ops::Range;

/// Una sezione di un template: titolo e domanda nelle due lingue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Section {
    pub title_it: &'static str,
    pub title_en: &'static str,
    pub question_it: &'static str,
    pub question_en: &'static str,
}

impl Section {
    pub fn title(&self, lang: Lang) -> &'static str {
        match lang {
            Lang::It => self.title_it,
            Lang::En => self.title_en,
        }
    }

    pub fn question(&self, lang: Lang) -> &'static str {
        match lang {
            Lang::It => self.question_it,
            Lang::En => self.question_en,
        }
    }
}

/// Un template del Prompt Cleaner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Template {
    /// Identificatore stabile (usato anche dalle bozze).
    pub id: &'static str,
    /// Nome mostrato nell'interfaccia italiana e in quella inglese.
    pub label_it: &'static str,
    pub label_en: &'static str,
    /// Tutti i nomi che aprono il template, in entrambe le lingue (il primo è `label_it`).
    pub names: &'static [&'static str],
    pub description_it: &'static str,
    pub description_en: &'static str,
    /// Domanda della richiesta, con un esempio.
    pub request_it: &'static str,
    pub request_en: &'static str,
    /// Riga fissa aggiunta all'apertura (solo `studio`).
    pub fixed_line_it: Option<&'static str>,
    pub fixed_line_en: Option<&'static str>,
    pub sections: [Section; 3],
}

impl Template {
    pub fn label(&self, lang: Lang) -> &'static str {
        match lang {
            Lang::It => self.label_it,
            Lang::En => self.label_en,
        }
    }

    pub fn description(&self, lang: Lang) -> &'static str {
        match lang {
            Lang::It => self.description_it,
            Lang::En => self.description_en,
        }
    }

    pub fn request(&self, lang: Lang) -> &'static str {
        match lang {
            Lang::It => self.request_it,
            Lang::En => self.request_en,
        }
    }

    pub fn fixed_line(&self, lang: Lang) -> Option<&'static str> {
        match lang {
            Lang::It => self.fixed_line_it,
            Lang::En => self.fixed_line_en,
        }
    }

    /// Sezione con questo titolo (in italiano o in inglese), senza distinguere maiuscole e accenti.
    pub fn section_by_title(&self, title: &str) -> Option<&'static Section> {
        let want = normalize(title);
        ALL.iter()
            .find(|t| t.id == self.id)?
            .sections
            .iter()
            .find(|s| normalize(s.title_it) == want || normalize(s.title_en) == want)
    }
}

/// I dieci template, nell'ordine della tabella dello studio.
pub static ALL: [Template; 10] = [
    Template {
        id: "bug",
        label_it: "bug",
        label_en: "bug",
        names: &["bug", "errore"],
        description_it: "qualcosa non funziona",
        description_en: "something is not working",
        request_it: "Cosa non funziona? es. si perde il nome del workspace",
        request_en: "What is not working? e.g. the workspace name is lost",
        fixed_line_it: None,
        fixed_line_en: None,
        sections: [
            Section {
                title_it: "Cosa succede",
                title_en: "What happens",
                question_it: "cosa vedi, e cosa ti aspettavi di vedere?",
                question_en: "what do you see, and what did you expect to see?",
            },
            Section {
                title_it: "Come riprodurlo",
                title_en: "How to reproduce",
                question_it: "cosa stavi facendo quando è successo?",
                question_en: "what were you doing when it happened?",
            },
            Section {
                title_it: "Verifica",
                title_en: "Verification",
                question_it: "come ti accorgi che è a posto?",
                question_en: "how do you know it is fixed?",
            },
        ],
    },
    Template {
        id: "indagine",
        label_it: "indagine",
        label_en: "investigation",
        names: &["indagine", "causa", "investigation"],
        description_it: "capire perché, senza modificare",
        description_en: "understanding why, without changing anything",
        request_it: "Cosa vuoi capire? es. perché il consumo si aggiorna in ritardo",
        request_en: "What do you want to understand? e.g. why the usage updates late",
        fixed_line_it: None,
        fixed_line_en: None,
        sections: [
            Section {
                title_it: "Da quando",
                title_en: "Since when",
                question_it: "quando è cominciato, e cosa è cambiato?",
                question_en: "when did it start, and what changed?",
            },
            Section {
                title_it: "Già escluso",
                title_en: "Already ruled out",
                question_it: "cosa hai già controllato?",
                question_en: "what have you already checked?",
            },
            Section {
                title_it: "Cosa voglio indietro",
                title_en: "What I want back",
                question_it: "solo la causa, o anche una proposta?",
                question_en: "just the cause, or also a proposal?",
            },
        ],
    },
    Template {
        id: "feature",
        label_it: "feature",
        label_en: "feature",
        names: &["feature", "nuovo"],
        description_it: "aggiungere qualcosa",
        description_en: "adding something",
        request_it: "Cosa vuoi aggiungere? es. l’esportazione in CSV",
        request_en: "What do you want to add? e.g. CSV export",
        fixed_line_it: None,
        fixed_line_en: None,
        sections: [
            Section {
                title_it: "Da imitare",
                title_en: "To imitate",
                question_it: "c’è già una parte simile da seguire?",
                question_en: "is there a similar part to follow?",
            },
            Section {
                title_it: "Accettazione",
                title_en: "Acceptance",
                question_it: "cosa deve saper fare per dirla finita?",
                question_en: "what must it be able to do to call it done?",
            },
            Section {
                title_it: "Verifica",
                title_en: "Verification",
                question_it: "come ti accorgi che funziona?",
                question_en: "how do you know it works?",
            },
        ],
    },
    Template {
        id: "refactor",
        label_it: "refactor",
        label_en: "refactor",
        names: &["refactor", "migrazione", "migration"],
        description_it: "riorganizzare o migrare",
        description_en: "reorganizing or migrating",
        request_it: "Cosa vuoi riorganizzare? es. passare al nuovo logger",
        request_en: "What do you want to reorganize? e.g. switching to the new logger",
        fixed_line_it: None,
        fixed_line_en: None,
        sections: [
            Section {
                title_it: "Perimetro",
                title_en: "Scope",
                question_it: "quali parti toccare e quali no?",
                question_en: "which parts to touch and which not?",
            },
            Section {
                title_it: "Resta invariato",
                title_en: "Stays unchanged",
                question_it: "cosa non deve cambiare per chi lo usa?",
                question_en: "what must not change for its users?",
            },
            Section {
                title_it: "Verifica",
                title_en: "Verification",
                question_it: "quale prova dice che non si è rotto niente?",
                question_en: "which test shows nothing is broken?",
            },
        ],
    },
    Template {
        id: "piano",
        label_it: "piano",
        label_en: "plan",
        names: &["piano", "confronto", "plan"],
        description_it: "decidere prima di fare",
        description_en: "deciding before doing",
        request_it: "Cosa vuoi decidere? es. come supportare più finestre",
        request_en: "What do you want to decide? e.g. how to support multiple windows",
        fixed_line_it: None,
        fixed_line_en: None,
        sections: [
            Section {
                title_it: "Vincoli",
                title_en: "Constraints",
                question_it: "cosa non si può cambiare o superare?",
                question_en: "what cannot be changed or exceeded?",
            },
            Section {
                title_it: "Alternative",
                title_en: "Alternatives",
                question_it: "quali strade hai già in mente?",
                question_en: "which options do you already have in mind?",
            },
            Section {
                title_it: "Cosa voglio indietro",
                title_en: "What I want back",
                question_it: "un piano, un confronto, una raccomandazione?",
                question_en: "a plan, a comparison, a recommendation?",
            },
        ],
    },
    Template {
        id: "revisione",
        label_it: "revisione",
        label_en: "review",
        names: &["revisione", "review"],
        description_it: "far controllare un lavoro",
        description_en: "having work reviewed",
        request_it: "Perché vuoi farlo rivedere? es. prima di pubblicarlo",
        request_en: "Why do you want it reviewed? e.g. before publishing",
        fixed_line_it: None,
        fixed_line_en: None,
        sections: [
            Section {
                title_it: "Cosa rivedere",
                title_en: "What to review",
                question_it: "quali file, commit o branch?",
                question_en: "which files, commits or branches?",
            },
            Section {
                title_it: "Su cosa concentrarsi",
                title_en: "What to focus on",
                question_it: "errori, sicurezza, chiarezza…?",
                question_en: "errors, security, clarity…?",
            },
            Section {
                title_it: "Cosa ignorare",
                title_en: "What to ignore",
                question_it: "cosa sai già o non ti interessa?",
                question_en: "what do you already know or don't care about?",
            },
        ],
    },
    Template {
        id: "operazione",
        label_it: "operazione",
        label_en: "operation",
        names: &["operazione", "deploy", "operation"],
        description_it: "merge, deploy, configurazione",
        description_en: "merge, deploy, configuration",
        request_it: "Cosa va eseguito? es. pubblicare la versione 0.9",
        request_en: "What needs to be run? e.g. publishing version 0.9",
        fixed_line_it: None,
        fixed_line_en: None,
        sections: [
            Section {
                title_it: "Dove",
                title_en: "Where",
                question_it: "su quale branch, ambiente o macchina?",
                question_en: "on which branch, environment or machine?",
            },
            Section {
                title_it: "Quando fermarsi",
                title_en: "When to stop",
                question_it: "prima di cosa deve chiederti conferma?",
                question_en: "before what must it ask for your confirmation?",
            },
            Section {
                title_it: "Verifica",
                title_en: "Verification",
                question_it: "come si vede che è riuscita?",
                question_en: "how can you tell it succeeded?",
            },
        ],
    },
    Template {
        id: "dati",
        label_it: "dati",
        label_en: "data",
        names: &["dati", "sql", "data"],
        description_it: "interrogare o analizzare dati",
        description_en: "querying or analyzing data",
        request_it: "Cosa vuoi sapere? es. i clienti fermi da 90 giorni",
        request_en: "What do you want to know? e.g. customers inactive for 90 days",
        fixed_line_it: None,
        fixed_line_en: None,
        sections: [
            Section {
                title_it: "Fonte",
                title_en: "Source",
                question_it: "quali tabelle o file, e quale periodo?",
                question_en: "which tables or files, and which period?",
            },
            Section {
                title_it: "Forma del risultato",
                title_en: "Shape of the result",
                question_it: "una tabella, un numero, un file?",
                question_en: "a table, a number, a file?",
            },
            Section {
                title_it: "Permessi",
                title_en: "Permissions",
                question_it: "sola lettura, o può modificare?",
                question_en: "read-only, or can it modify?",
            },
        ],
    },
    Template {
        id: "documento",
        label_it: "documento",
        label_en: "document",
        names: &["documento", "guida", "document"],
        description_it: "scrivere un testo",
        description_en: "writing a text",
        request_it: "Cosa deve scrivere Claude? es. le note di rilascio",
        request_en: "What should Claude write? e.g. the release notes",
        fixed_line_it: None,
        fixed_line_en: None,
        sections: [
            Section {
                title_it: "Per chi",
                title_en: "For whom",
                question_it: "chi lo leggerà, e cosa sa già?",
                question_en: "who will read it, and what do they already know?",
            },
            Section {
                title_it: "Da cosa partire",
                title_en: "Starting point",
                question_it: "quali file o appunti usare?",
                question_en: "which files or notes to use?",
            },
            Section {
                title_it: "Forma",
                title_en: "Form",
                question_it: "quanto lungo, e c’è un esempio da seguire?",
                question_en: "how long, and is there an example to follow?",
            },
        ],
    },
    Template {
        id: "studio",
        label_it: "studio",
        label_en: "study",
        names: &["studio", "imparare", "study"],
        description_it: "imparare un argomento, fuori dal progetto",
        description_en: "learning a topic, outside the project",
        request_it: "Cosa vuoi studiare? es. gli indici full-text",
        request_en: "What do you want to study? e.g. full-text indexes",
        fixed_line_it: Some("È uno studio: non modificare i file del progetto."),
        fixed_line_en: Some("This is a study: do not modify the project files."),
        sections: [
            Section {
                title_it: "Fonti",
                title_en: "Sources",
                question_it: "da dove partire: siti, libri, documentazione?",
                question_en: "where to start: sites, books, documentation?",
            },
            Section {
                title_it: "Domande",
                title_en: "Questions",
                question_it: "a cosa vuoi saper rispondere alla fine?",
                question_en: "what do you want to be able to answer in the end?",
            },
            Section {
                title_it: "Per il progetto",
                title_en: "For the project",
                question_it: "vuoi ricavarne idee di feature? per quale parte?",
                question_en: "do you want to derive feature ideas from it? for which part?",
            },
        ],
    },
];

/// Il template con questo id stabile, se esiste.
pub fn by_id(id: &str) -> Option<&'static Template> {
    let id = id.trim();
    ALL.iter().find(|t| t.id.eq_ignore_ascii_case(id))
}

/// Una voce dell'elenco di completamento: l'elenco «template» o un template.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Candidate {
    /// La voce speciale «template»: completa la parola e mostra tutti i template.
    List,
    Template(&'static Template),
}

impl Candidate {
    pub fn label(&self, lang: Lang) -> &'static str {
        match self {
            Candidate::List => "template",
            Candidate::Template(t) => t.label(lang),
        }
    }

    pub fn description(&self, lang: Lang) -> &'static str {
        match self {
            Candidate::List => match lang {
                Lang::It => "mostra la lista",
                Lang::En => "shows the list",
            },
            Candidate::Template(t) => t.description(lang),
        }
    }

    pub fn id(&self) -> &'static str {
        match self {
            Candidate::List => "template",
            Candidate::Template(t) => t.id,
        }
    }

    pub fn template(&self) -> Option<&'static Template> {
        match self {
            Candidate::List => None,
            Candidate::Template(t) => Some(t),
        }
    }
}

/// Una voce trovata dalla ricerca per nome, con il nome che ha combaciato.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SearchHit {
    pub candidate: Candidate,
    /// Nome (o parola) che ha combaciato, per mostrare in grigio il resto della parola.
    pub matched: &'static str,
}

impl SearchHit {
    /// La parte di `matched` che segue il testo digitato (per il completamento in grigio).
    pub fn completion(&self, typed: &str) -> &'static str {
        let q = normalize(typed.trim());
        let m = normalize(self.matched);
        if q.is_empty() || !m.starts_with(&q) {
            return "";
        }
        let n = q.chars().count();
        let byte = self.matched.char_indices().nth(n).map(|(i, _)| i).unwrap_or(self.matched.len());
        &self.matched[byte..]
    }
}

/// Ricerca per nome: da due lettere, senza contare maiuscole e accenti, per inizio di parola.
///
/// `template` dà tutti i template; un suo inizio (`templ`) dà la voce che completa la parola.
/// Un nome esatto vince sugli altri; i nomi italiani e inglesi valgono sempre.
pub fn search(query: &str) -> Vec<SearchHit> {
    let q = normalize(query.trim());
    if q.chars().count() < 2 {
        return Vec::new();
    }
    let list = "template";
    if q == list {
        return ALL
            .iter()
            .map(|t| SearchHit {
                candidate: Candidate::Template(t),
                matched: t.names.first().copied().unwrap_or(t.label_it),
            })
            .collect();
    }
    if list.starts_with(&q) {
        return vec![SearchHit { candidate: Candidate::List, matched: "template" }];
    }

    let exact: Vec<SearchHit> = ALL
        .iter()
        .filter_map(|t| {
            t.names.iter().find(|n| normalize(n) == q).map(|n| {
                SearchHit { candidate: Candidate::Template(t), matched: n }
            })
        })
        .collect();
    if !exact.is_empty() {
        return exact;
    }

    ALL.iter()
        .filter_map(|t| {
            t.names.iter().find(|n| starts_word(n, &q)).map(|n| {
                SearchHit { candidate: Candidate::Template(t), matched: n }
            })
        })
        .collect()
}

/// Le sezioni di più template aperti, sommate nell'ordine di apertura; una sezione in comune
/// compare una volta sola, con la domanda del primo template che la contiene.
pub fn combined_sections(open: &[&'static Template]) -> Vec<&'static Section> {
    let mut out: Vec<&'static Section> = Vec::new();
    for t in open {
        for s in &t.sections {
            if !out.iter().any(|x| same_section(x, s)) {
                out.push(s);
            }
        }
    }
    out
}

/// Le sezioni mancanti: quelle il cui titolo, in una delle due lingue, non apre già una riga
/// del testo. Un titolo dentro una frase non conta.
pub fn missing_sections(open: &[&'static Template], text: &str) -> Vec<&'static Section> {
    let combined = combined_sections(open);
    combined
        .into_iter()
        .filter(|s| !text.lines().any(|line| opens_section(line, s)))
        .collect()
}

/// La sezione il cui titolo apre la riga (in italiano o in inglese), con il testo dopo i due
/// punti. Un titolo dentro una frase non conta.
pub fn line_section(line: &str) -> Option<(&'static Section, &str)> {
    for t in &ALL {
        for s in &t.sections {
            if let Some(rest) = strip_title_colon(line, s.title_it) {
                return Some((s, rest));
            }
            if let Some(rest) = strip_title_colon(line, s.title_en) {
                return Some((s, rest));
            }
        }
    }
    None
}

/// La riga è un titolo di sezione ancora vuoto (solo spazi dopo i due punti)?
pub fn empty_section_line(line: &str) -> Option<&'static Section> {
    let (s, rest) = line_section(line)?;
    rest.trim().is_empty().then_some(s)
}

/// Domanda da mostrare in grigio dopo un titolo vuoto: quella del primo template aperto che
/// contiene la sezione, altrimenti quella del primo template che la offre.
pub fn question_for_section(section: &Section, open: &[&'static Template], lang: Lang) -> &'static str {
    combined_sections(open)
        .into_iter()
        .find(|s| same_section(s, section))
        .unwrap_or(section)
        .question(lang)
}

/// C'è una richiesta scritta? Valgono le righe che non sono titoli di sezione né righe fisse
/// dei template (come quella di `studio`).
pub fn request_present(text: &str) -> bool {
    text.lines().any(|line| {
        line_section(line).is_none()
            && !ALL.iter().any(|t| {
                [t.fixed_line_it, t.fixed_line_en]
                    .into_iter()
                    .flatten()
                    .any(|fixed| line == fixed)
            })
            && !line.trim().is_empty()
    })
}

/// Domanda della richiesta del template aperto per ultimo.
pub fn request_question(open: &[&'static Template], lang: Lang) -> Option<&'static str> {
    open.last().map(|t| t.request(lang))
}

/// Testo dopo aver tolto le sezioni vuote, con gli intervalli riportati sul testo nuovo e gli
/// intervalli tolti nel testo originale (per riportare le posizioni delle note).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cleaned {
    pub text: String,
    pub ranges: Vec<Range<usize>>,
    pub removed: Vec<Range<usize>>,
}

/// Toglie dal testo i titoli di sezione vuoti e riporta `ranges` (intervalli in byte del testo
/// originale) sul testo nuovo.
///
/// Una sezione è vuota se dopo il titolo non c'è niente fino alla sezione successiva o alla fine:
/// il contenuto può stare anche nelle righe sotto. I titoli dentro una frase non contano.
pub fn strip_empty_sections(text: &str, ranges: &[Range<usize>]) -> Cleaned {
    if text.is_empty() {
        return Cleaned { text: String::new(), ranges: ranges.to_vec(), removed: Vec::new() };
    }
    let lines = split_lines(text);
    let is_title: Vec<bool> = lines
        .iter()
        .map(|l| line_after_title(&text[l.start..l.content_end]).is_some())
        .collect();

    let mut removed: Vec<Range<usize>> = Vec::new();
    for i in 0..lines.len() {
        if !is_title[i] {
            continue;
        }
        let line = &text[lines[i].start..lines[i].content_end];
        let rest = line_after_title(line).unwrap_or("");
        if !rest.trim().is_empty() {
            continue;
        }
        let mut has_content = false;
        for j in (i + 1)..lines.len() {
            if is_title[j] {
                break;
            }
            let l = &text[lines[j].start..lines[j].content_end];
            if !l.trim().is_empty() {
                has_content = true;
                break;
            }
        }
        if has_content {
            continue;
        }
        // La sezione vuota comprende anche le righe bianche che la seguono fino alla prossima
        // sezione (o alla fine).
        let mut last = i;
        while last + 1 < lines.len()
            && !is_title[last + 1]
            && text[lines[last + 1].start..lines[last + 1].content_end].trim().is_empty()
        {
            last += 1;
        }
        let first = &lines[i];
        let l = &lines[last];
        let span = if l.end > l.content_end {
            first.start..l.end
        } else if i > 0 {
            lines[i - 1].content_end..l.end
        } else {
            first.start..l.end
        };
        removed.push(span);
    }
    let removed = merge_ranges(removed);
    if removed.is_empty() {
        return Cleaned { text: text.to_string(), ranges: ranges.to_vec(), removed: Vec::new() };
    }

    let mut new_text = String::with_capacity(text.len());
    let mut pos = 0usize;
    for sp in &removed {
        if sp.start > pos {
            new_text.push_str(&text[pos..sp.start]);
        }
        if sp.end > pos {
            pos = sp.end;
        }
    }
    if pos < text.len() {
        new_text.push_str(&text[pos..]);
    }

    let mapped = ranges
        .iter()
        .map(|r| {
            let start = map_pos(r.start.min(text.len()), &removed).min(new_text.len());
            let end = map_pos(r.end.min(text.len()), &removed).min(new_text.len());
            start..end.max(start)
        })
        .collect();
    Cleaned { text: new_text, ranges: mapped, removed }
}

/// Riporta una posizione del testo senza sezioni vuote al testo originale.
pub fn map_cleaned_pos(pos: usize, removed: &[Range<usize>]) -> usize {
    let mut shift = 0usize;
    for sp in removed {
        let new_start = sp.start.saturating_sub(shift);
        let new_end = sp.end.saturating_sub(shift);
        if pos <= new_start {
            return pos + shift;
        }
        if pos < new_end {
            return sp.start;
        }
        shift += sp.end - sp.start;
    }
    pos + shift
}

/// Riporta un intervallo del testo senza sezioni vuote al testo originale.
pub fn map_cleaned_range(range: Range<usize>, removed: &[Range<usize>]) -> Range<usize> {
    let start = map_cleaned_pos(range.start, removed);
    let end = map_cleaned_pos(range.end.max(range.start), removed).max(start);
    start..end
}

/// Toglie dal testo le righe dei titoli di sezione vuoti (di qualunque template), lasciando
/// intatto il resto e senza spazi in coda.
pub fn without_empty_titles(text: &str) -> String {
    let lines: Vec<&str> = text
        .split('\n')
        .filter(|line| empty_section_line(line).is_none())
        .collect();
    lines.join("\n").trim_end().to_string()
}

/// Inserisce `section` come in [`insert_section`], togliendo prima gli altri titoli di sezione
/// rimasti vuoti (come quando si passa a un'altra sezione senza scrivere quella in corso).
pub fn compile_section(
    text: &str,
    open: &[&'static Template],
    section: &'static Section,
    lang: Lang,
) -> Insertion {
    let base = without_empty_titles(text);
    insert_section(&base, open, section, lang)
}

/// Toglie la riga `line` (0-based) se è il titolo di una sezione ancora vuoto: testo nuovo e
/// posizione (byte) del cursore, alla fine del testo rimasto prima della riga tolta. `None` se
/// la riga non è un titolo vuoto o non esiste.
pub fn remove_empty_title_line(text: &str, line: usize) -> Option<(String, usize)> {
    let mut lines: Vec<&str> = text.split('\n').collect();
    if line >= lines.len() || empty_section_line(lines[line]).is_none() {
        return None;
    }
    lines.remove(line);
    let prefix = lines[..line.min(lines.len())].join("\n");
    let prima = prefix.trim_end();
    let cursor = prima.len();
    let out = if line >= lines.len() {
        prima.to_string()
    } else {
        lines.join("\n")
    };
    Some((out, cursor))
}

/// Risultato dell'inserimento di una sezione: testo nuovo e posizione in byte del cursore.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Insertion {
    pub text: String,
    pub cursor: usize,
}

/// Inserisce la riga `"<Titolo>: "` di `section` al suo posto nell'ordine dei template aperti,
/// con il cursore subito dopo, e una riga vuota fra la richiesta e la prima sezione.
pub fn insert_section(
    text: &str,
    open: &[&'static Template],
    section: &'static Section,
    lang: Lang,
) -> Insertion {
    let combined = combined_sections(open);
    let target_idx = combined
        .iter()
        .position(|s| same_section(s, section))
        .unwrap_or(combined.len());

    let eol = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let lines = split_lines(text);
    let mut existing: Option<&Line> = None;
    let mut first_later: Option<&Line> = None;
    let mut any_combined_title = false;
    for l in &lines {
        let line = &text[l.start..l.content_end];
        if let Some(idx) = combined.iter().position(|s| opens_section(line, s)) {
            any_combined_title = true;
            if idx == target_idx {
                existing = Some(l);
                break;
            }
            if idx > target_idx && first_later.is_none() {
                first_later = Some(l);
            }
        }
    }

    if let Some(l) = existing {
        let line = &text[l.start..l.content_end];
        let cursor = match line.find(':') {
            Some(c) => {
                let mut p = l.start + c + 1;
                if text[p..].starts_with(' ') {
                    p += 1;
                }
                p
            }
            None => l.content_end,
        };
        return Insertion { text: text.to_string(), cursor };
    }

    let title = section.title(lang);
    let inserted = format!("{title}: ");
    if let Some(l) = first_later {
        let new_text = format!("{}{inserted}{eol}{}", &text[..l.start], &text[l.start..]);
        let cursor = l.start + inserted.len();
        return Insertion { text: new_text, cursor };
    }

    if !any_combined_title {
        if text.is_empty() {
            let cursor = inserted.len();
            return Insertion { text: inserted, cursor };
        }
        let trailing = trailing_line_breaks(text);
        let sep = match trailing {
            0 => format!("{eol}{eol}"),
            1 => eol.to_string(),
            _ => String::new(),
        };
        let mut new_text = String::with_capacity(text.len() + sep.len() + inserted.len());
        new_text.push_str(text);
        new_text.push_str(&sep);
        new_text.push_str(&inserted);
        let cursor = new_text.len();
        return Insertion { text: new_text, cursor };
    }

    let sep = if text.ends_with('\n') { "" } else { eol };
    let mut new_text = String::with_capacity(text.len() + sep.len() + inserted.len());
    new_text.push_str(text);
    new_text.push_str(sep);
    new_text.push_str(&inserted);
    let cursor = new_text.len();
    Insertion { text: new_text, cursor }
}

/// Stato dei template di un prompt: template usati in ordine e quali sono ancora aperti.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TemplateState {
    used: Vec<&'static Template>,
    open: Vec<&'static Template>,
}

impl TemplateState {
    pub fn new() -> Self {
        Self::default()
    }

    /// Template usati in questo prompt, in ordine di primo uso.
    pub fn used(&self) -> &[&'static Template] {
        &self.used
    }

    /// Template attualmente aperti, in ordine di apertura.
    pub fn open(&self) -> &[&'static Template] {
        &self.open
    }

    pub fn is_empty(&self) -> bool {
        self.used.is_empty()
    }

    /// C'è almeno un template aperto (non chiuso con `Esc`).
    pub fn is_open(&self) -> bool {
        !self.open.is_empty()
    }

    /// Apre un template: entra fra i usati e fra gli aperti; riaprire lo stesso non cambia niente.
    pub fn open_template(&mut self, template: &'static Template) {
        if !self.used.iter().any(|t| t.id == template.id) {
            self.used.push(template);
        }
        if !self.open.iter().any(|t| t.id == template.id) {
            self.open.push(template);
        }
    }

    /// Chiude tutti i template aperti (`Esc`): il testo resta e i template restano fra i usati.
    pub fn close_all(&mut self) {
        self.open.clear();
    }

    /// Annulla l'apertura di un template (`Ctrl+Z`): toglie solo quello dagli aperti e, se non
    /// era già usato prima, anche dai usati.
    pub fn undo_open(&mut self, template: &'static Template, was_used: bool) {
        self.open.retain(|t| t.id != template.id);
        if !was_used {
            self.used.retain(|t| t.id != template.id);
        }
    }

    /// Azzera lo stato del prompt (dopo invio, «Scarta bozza» o testo svuotato).
    pub fn clear(&mut self) {
        self.used.clear();
        self.open.clear();
    }

    /// Id dei template usati, in ordine (per la bozza).
    pub fn used_ids(&self) -> Vec<&'static str> {
        self.used.iter().map(|t| t.id).collect()
    }

    /// Id dei template aperti, in ordine.
    pub fn open_ids(&self) -> Vec<&'static str> {
        self.open.iter().map(|t| t.id).collect()
    }

    /// Le sezioni mancanti dei template aperti.
    pub fn missing_sections(&self, text: &str) -> Vec<&'static Section> {
        missing_sections(&self.open, text)
    }

    /// Ricostruisce lo stato da una bozza: id sconosciuti ignorati, doppioni tolti. Se `open` è
    /// vero, i template usati tornano aperti.
    pub fn restore(ids: &[&str], open: bool) -> Self {
        let mut state = Self::default();
        for id in ids {
            if let Some(t) = by_id(id) {
                if !state.used.iter().any(|x| x.id == t.id) {
                    state.used.push(t);
                }
            }
        }
        if open {
            state.open = state.used.clone();
        }
        state
    }
}

// ---------- testo ----------

fn fold_char(c: char) -> char {
    let c = c.to_lowercase().next().unwrap_or(c);
    match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' => 'a',
        'è' | 'é' | 'ê' | 'ë' => 'e',
        'ì' | 'í' | 'î' | 'ï' => 'i',
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' => 'o',
        'ù' | 'ú' | 'û' | 'ü' => 'u',
        '’' => '\'',
        _ => c,
    }
}

fn normalize(text: &str) -> String {
    text.chars().map(fold_char).collect()
}

/// L'inizio di una parola di `name` combacia con `q` (già normalizzato)?
fn starts_word(name: &str, q: &str) -> bool {
    normalize(name)
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .any(|w| !w.is_empty() && w.starts_with(q))
}

fn same_section(a: &Section, b: &Section) -> bool {
    normalize(a.title_it) == normalize(b.title_it)
        || normalize(a.title_en) == normalize(b.title_en)
}

fn strip_title_colon<'a>(line: &'a str, title: &str) -> Option<&'a str> {
    let trimmed = line.trim_start();
    let want: Vec<char> = title.chars().map(fold_char).collect();
    let mut matched = 0usize;
    let mut end_byte = None;
    for (byte, c) in trimmed.char_indices() {
        if matched == want.len() {
            break;
        }
        if fold_char(c) != want[matched] {
            return None;
        }
        matched += 1;
        if matched == want.len() {
            end_byte = Some(byte + c.len_utf8());
            break;
        }
    }
    let end = end_byte?;
    trimmed[end..].strip_prefix(':')
}

/// Testo dopo `Titolo:` se la riga apre con il titolo di una sezione qualsiasi.
fn line_after_title(line: &str) -> Option<&str> {
    for t in &ALL {
        for s in &t.sections {
            if let Some(rest) = strip_title_colon(line, s.title_it) {
                return Some(rest);
            }
            if let Some(rest) = strip_title_colon(line, s.title_en) {
                return Some(rest);
            }
        }
    }
    None
}

fn opens_section(line: &str, section: &Section) -> bool {
    let l = normalize(line.trim_start());
    [section.title_it, section.title_en].iter().any(|title| {
        let t = normalize(title);
        l.strip_prefix(t.as_str()).is_some_and(|rest| rest.starts_with(':'))
    })
}

struct Line {
    start: usize,
    content_end: usize,
    /// Fine della riga compreso il fine riga (`\r\n` o `\n`), se c'è.
    end: usize,
}

fn split_lines(text: &str) -> Vec<Line> {
    let mut out = Vec::new();
    let mut start = 0usize;
    while start < text.len() {
        let rest = &text[start..];
        if let Some(rel) = rest.find('\n') {
            let nl = start + rel;
            let content_end = if nl > start && text.as_bytes()[nl - 1] == b'\r' { nl - 1 } else { nl };
            out.push(Line { start, content_end, end: nl + 1 });
            start = nl + 1;
        } else {
            out.push(Line { start, content_end: text.len(), end: text.len() });
            start = text.len();
        }
    }
    out
}

fn merge_ranges(mut spans: Vec<Range<usize>>) -> Vec<Range<usize>> {
    spans.sort_by_key(|r| r.start);
    let mut out: Vec<Range<usize>> = Vec::new();
    for r in spans {
        if r.start >= r.end {
            continue;
        }
        if let Some(last) = out.last_mut() {
            if r.start <= last.end {
                last.end = last.end.max(r.end);
                continue;
            }
        }
        out.push(r);
    }
    out
}

fn map_pos(pos: usize, removed: &[Range<usize>]) -> usize {
    let mut shift = 0usize;
    for sp in removed {
        if pos <= sp.start {
            break;
        }
        if pos >= sp.end {
            shift += sp.end - sp.start;
        } else {
            return sp.start.saturating_sub(shift);
        }
    }
    pos.saturating_sub(shift)
}

fn trailing_line_breaks(text: &str) -> usize {
    let mut s = text;
    let mut n = 0usize;
    loop {
        if let Some(rest) = s.strip_suffix("\r\n") {
            s = rest;
            n += 1;
        } else if let Some(rest) = s.strip_suffix('\n') {
            s = rest;
            n += 1;
        } else {
            break;
        }
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(id: &str) -> &'static Template {
        by_id(id).unwrap()
    }

    #[test]
    fn ten_templates_with_data() {
        assert_eq!(ALL.len(), 10);
        let ids: Vec<&str> = ALL.iter().map(|t| t.id).collect();
        assert_eq!(
            ids,
            vec![
                "bug", "indagine", "feature", "refactor", "piano", "revisione", "operazione",
                "dati", "documento", "studio"
            ]
        );
        for tpl in &ALL {
            assert_eq!(tpl.sections.len(), 3);
            assert!(!tpl.names.is_empty());
            assert!(tpl.names.contains(&tpl.label_it));
            assert!(tpl.names.contains(&tpl.label_en));
            for s in &tpl.sections {
                assert!(!s.title_it.is_empty() && !s.title_en.is_empty());
                assert!(!s.question_it.is_empty() && !s.question_en.is_empty());
            }
        }
        assert_eq!(t("studio").fixed_line(Lang::It), Some("È uno studio: non modificare i file del progetto."));
        assert_eq!(
            t("studio").fixed_line(Lang::En),
            Some("This is a study: do not modify the project files.")
        );
        assert_eq!(t("bug").fixed_line(Lang::It), None);
        assert_eq!(t("documento").label(Lang::It), "documento");
        assert_eq!(t("documento").label(Lang::En), "document");
        assert_eq!(t("bug").request(Lang::It), "Cosa non funziona? es. si perde il nome del workspace");
        assert_eq!(t("bug").sections[0].question(Lang::It), "cosa vedi, e cosa ti aspettavi di vedere?");
    }

    #[test]
    fn search_needs_two_letters() {
        assert!(search("").is_empty());
        assert!(search("b").is_empty());
        assert!(search(" b ").is_empty());
        assert!(search("er").len() == 1);
    }

    #[test]
    fn search_exact_name_wins() {
        let hits = search("bug");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].candidate.template().unwrap().id, "bug");
        assert_eq!(hits[0].matched, "bug");

        let hits = search("review");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].candidate.template().unwrap().id, "revisione");
        assert_eq!(hits[0].matched, "review");

        // Un nome esatto non viene mescolato con i prefissi di altri nomi.
        let hits = search("data");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].candidate.template().unwrap().id, "dati");
    }

    #[test]
    fn search_aliases_english_and_accents() {
        assert_eq!(search("errore")[0].candidate.template().unwrap().id, "bug");
        assert_eq!(search("INVEST")[0].candidate.template().unwrap().id, "indagine");
        assert_eq!(search("migraz")[0].candidate.template().unwrap().id, "refactor");
        assert_eq!(search("SQL")[0].candidate.template().unwrap().id, "dati");
        assert_eq!(search("causà")[0].candidate.template().unwrap().id, "indagine");
        assert_eq!(search("guida")[0].candidate.template().unwrap().id, "documento");
        assert_eq!(search("impar")[0].candidate.template().unwrap().id, "studio");
        assert_eq!(search("confronto")[0].candidate.template().unwrap().id, "piano");
    }

    #[test]
    fn search_matches_word_start_only() {
        // «orre» non è l'inizio di «errore».
        assert!(search("orre").is_empty());
        assert!(search("zione").is_empty());
        let hits = search("revi");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].candidate.template().unwrap().id, "revisione");
    }

    #[test]
    fn search_template_lists_all_and_its_prefix_completes() {
        let all = search("template");
        assert_eq!(all.len(), 10);
        assert!(all.iter().all(|h| h.candidate.template().is_some()));

        for prefix in ["te", "tem", "templ", "templa", "templat"] {
            let hits = search(prefix);
            assert_eq!(hits.len(), 1, "prefisso {prefix}");
            assert_eq!(hits[0].candidate, Candidate::List);
            assert_eq!(hits[0].matched, "template");
            assert_eq!(hits[0].completion(prefix), &"template"[prefix.len()..]);
        }
        assert!(search("templatex").is_empty());
    }

    #[test]
    fn search_hit_completion_and_candidate_texts() {
        let hits = search("err");
        assert_eq!(hits[0].matched, "errore");
        assert_eq!(hits[0].completion("err"), "ore");
        assert_eq!(hits[0].completion("ERR"), "ore");
        let hits = search("inv");
        assert_eq!(hits[0].completion("inv"), "estigation");
        assert_eq!(hits[0].candidate.label(Lang::En), "investigation");
        assert_eq!(hits[0].candidate.description(Lang::It), "capire perché, senza modificare");
        assert_eq!(Candidate::List.description(Lang::En), "shows the list");
    }

    #[test]
    fn missing_sections_empty_text_and_crlf() {
        let bug = [t("bug")];
        let missing = missing_sections(&bug, "");
        let titles: Vec<&str> = missing.iter().map(|s| s.title_it).collect();
        assert_eq!(titles, vec!["Cosa succede", "Come riprodurlo", "Verifica"]);

        let text = "R\r\n\r\nCosa succede: si perde il nome\r\n\r\nVerifica: cargo test\r\n";
        let missing = missing_sections(&bug, text);
        assert_eq!(missing.len(), 1);
        assert_eq!(missing[0].title_it, "Come riprodurlo");
    }

    #[test]
    fn missing_sections_either_language_and_manual_titles_in_sentence() {
        let bug = [t("bug")];
        // Titolo inglese scritto col template in italiano: conta comunque.
        let text = "R\n\nWhat happens: x\nHow to reproduce: y\nVerification: z";
        assert!(missing_sections(&bug, text).is_empty());

        // Titoli dentro una frase non contano.
        let text = "R\n\nHo scritto Verifica: dentro una frase\n- Cosa succede: punto elenco";
        let missing = missing_sections(&bug, text);
        assert_eq!(missing.len(), 3);

        // Maiuscole e accenti non cambiano il riconoscimento del titolo.
        let text = "R\n\ncosa succede: x\nCOME RIPRODURLO: y\nverifica: z";
        assert!(missing_sections(&bug, text).is_empty());
    }

    #[test]
    fn two_templates_share_verification_with_first_question() {
        let bug = t("bug");
        let feature = t("feature");
        let open = [bug, feature];
        let combined = combined_sections(&open);
        let titles: Vec<&str> = combined.iter().map(|s| s.title_it).collect();
        assert_eq!(
            titles,
            vec![
                "Cosa succede",
                "Come riprodurlo",
                "Verifica",
                "Da imitare",
                "Accettazione"
            ]
        );
        let verifica = combined.iter().find(|s| s.title_it == "Verifica").unwrap();
        assert_eq!(verifica.question_it, bug.sections[2].question_it);
        assert_ne!(verifica.question_it, feature.sections[2].question_it);

        // Una presente nel testo si toglie da tutte.
        let missing = missing_sections(&open, "R\n\nVerifica: cargo test\nAccettazione: x");
        let titles: Vec<&str> = missing.iter().map(|s| s.title_it).collect();
        assert_eq!(titles, vec!["Cosa succede", "Come riprodurlo", "Da imitare"]);
    }

    #[test]
    fn insert_first_section_after_request_with_blank_line() {
        let feature = t("feature");
        let open = [feature];
        let acc = &feature.sections[1];

        let r = insert_section("", &open, acc, Lang::It);
        assert_eq!(r.text, "Accettazione: ");
        assert_eq!(r.cursor, "Accettazione: ".len());

        let r = insert_section("Aggiungi CSV", &open, acc, Lang::It);
        assert_eq!(r.text, "Aggiungi CSV\n\nAccettazione: ");
        assert_eq!(r.cursor, r.text.len());

        let r = insert_section("Aggiungi CSV\r\n", &open, acc, Lang::It);
        assert_eq!(r.text, "Aggiungi CSV\r\n\r\nAccettazione: ");
        assert_eq!(r.cursor, r.text.len());

        let r = insert_section("Aggiungi CSV\r\n\r\n", &open, acc, Lang::En);
        assert_eq!(r.text, "Aggiungi CSV\r\n\r\nAcceptance: ");
        assert_eq!(r.cursor, r.text.len());
    }

    #[test]
    fn insert_section_keeps_template_order() {
        let feature = t("feature");
        let open = [feature];
        let da_imitare = &feature.sections[0];
        let accettazione = &feature.sections[1];
        let verifica = &feature.sections[2];

        // Compilate in ordine diverso: il testo finale le ordina come il template.
        let r = insert_section("R", &open, verifica, Lang::It);
        let r = insert_section(&r.text, &open, da_imitare, Lang::It);
        let r = insert_section(&r.text, &open, accettazione, Lang::It);
        assert_eq!(
            r.text,
            "R\n\nDa imitare: \nAccettazione: \nVerifica: "
        );

        // CRLF ovunque.
        let r = insert_section("R\r\n\r\nVerifica: cargo test", &open, accettazione, Lang::It);
        assert_eq!(
            r.text,
            "R\r\n\r\nAccettazione: \r\nVerifica: cargo test"
        );
        let cursor_pos = r.text.find("Accettazione: ").unwrap() + "Accettazione: ".len();
        assert_eq!(r.cursor, cursor_pos);
    }

    #[test]
    fn insert_section_with_two_templates_and_english_title() {
        let bug = t("bug");
        let feature = t("feature");
        let open = [bug, feature];
        let text = "R\n\nCosa succede: x\nCome riprodurlo: y\nVerifica: z";
        let r = insert_section(text, &open, &feature.sections[0], Lang::It);
        assert_eq!(r.text, format!("{text}\nDa imitare: "));
        assert_eq!(r.cursor, r.text.len());

        let r = insert_section(text, &open, &bug.sections[0], Lang::En);
        // La sezione esiste già: niente cambia, il cursore va dopo «Cosa succede: ».
        assert_eq!(r.text, text);
        assert_eq!(r.cursor, text.find("Cosa succede: ").unwrap() + "Cosa succede: ".len());

        let r = insert_section("R", &open, &feature.sections[1], Lang::En);
        assert_eq!(r.text, "R\n\nAcceptance: ");
    }

    #[test]
    fn strip_empty_sections_empty_text_and_crlf_with_ranges() {
        let c = strip_empty_sections("", &[]);
        assert_eq!(c.text, "");
        assert!(c.ranges.is_empty());

        let text = "Richiesta\r\n\r\nCosa succede: \r\nVerifica: cargo test\r\n";
        // Intervallo sulla richiesta (non toccato) e su «cargo test» (spostato).
        let richiesta = 0.."Richiesta".len();
        let cargo_start = text.find("cargo test").unwrap();
        let cargo = cargo_start..cargo_start + "cargo test".len();
        let c = strip_empty_sections(text, &[richiesta.clone(), cargo.clone()]);
        assert_eq!(c.text, "Richiesta\r\n\r\nVerifica: cargo test\r\n");
        assert_eq!(c.ranges[0], richiesta);
        let new_start = c.text.find("cargo test").unwrap();
        assert_eq!(c.ranges[1], new_start..new_start + "cargo test".len());
    }

    #[test]
    fn strip_empty_sections_content_on_lines_below_is_not_empty() {
        let text = "Richiesta\n\nFonti:\n\nUn libro e un sito\n\nDomande: \n\n   \nPer il progetto: idee\n";
        let c = strip_empty_sections(text, &[]);
        assert_eq!(
            c.text,
            "Richiesta\n\nFonti:\n\nUn libro e un sito\n\nPer il progetto: idee\n"
        );
    }

    #[test]
    fn strip_empty_sections_removes_empty_titles_in_middle_and_at_end() {
        let text = "R\n\nCosa succede: x\nVerifica: \nCome riprodurlo: y\nDomande: ";
        let c = strip_empty_sections(text, &[]);
        assert_eq!(c.text, "R\n\nCosa succede: x\nCome riprodurlo: y");
    }

    #[test]
    fn strip_empty_sections_ignores_title_in_sentence_and_unknown_titles() {
        let text = "R\n\nQuesto dice Verifica: ma è una frase\nAltro titolo: \n";
        let c = strip_empty_sections(text, &[]);
        assert_eq!(c.text, text);
    }

    #[test]
    fn strip_empty_sections_moves_intervals_and_clamps_inside_removed() {
        let text = "R\n\nFonti: \nDomande: a\nFine";
        let start_inside = text.find("Fonti").unwrap() + 1;
        let end_after = text.len();
        let c = strip_empty_sections(text, &[start_inside..start_inside + 1, end_after..end_after]);
        assert_eq!(c.text, "R\n\nDomande: a\nFine");
        let pos = c.text.find("Domande").unwrap();
        assert_eq!(c.ranges[0], pos..pos);
        assert_eq!(c.ranges[1], c.text.len()..c.text.len());
    }

    #[test]
    fn state_used_order_open_close_and_reopen() {
        let bug = t("bug");
        let feature = t("feature");
        let mut st = TemplateState::default();
        assert!(st.is_empty());
        assert!(!st.is_open());

        st.open_template(bug);
        assert!(st.is_open());
        assert_eq!(st.used_ids(), vec!["bug"]);
        assert_eq!(st.open_ids(), vec!["bug"]);

        st.open_template(feature);
        st.open_template(bug);
        assert_eq!(st.used_ids(), vec!["bug", "feature"]);
        assert_eq!(st.open_ids(), vec!["bug", "feature"]);

        st.close_all();
        assert!(!st.is_open());
        assert_eq!(st.used_ids(), vec!["bug", "feature"]);
        assert!(st.open_ids().is_empty());
        assert_eq!(st.missing_sections(""), Vec::<&'static Section>::new());

        // Dopo Esc, aprire un altro template apre solo quello.
        st.open_template(bug);
        assert_eq!(st.open_ids(), vec!["bug"]);
        assert_eq!(st.used_ids(), vec!["bug", "feature"]);

        st.clear();
        assert!(st.is_empty());
        assert!(!st.is_open());
    }

    #[test]
    fn state_missing_sections_follows_open_templates() {
        let mut st = TemplateState::new();
        st.open_template(t("bug"));
        st.open_template(t("feature"));
        let missing = st.missing_sections("R\n\nVerifica: x");
        let titles: Vec<&str> = missing.iter().map(|s| s.title_it).collect();
        assert_eq!(titles, vec!["Cosa succede", "Come riprodurlo", "Da imitare", "Accettazione"]);
    }

    #[test]
    fn state_restore_from_draft_ids_ignores_unknown_and_duplicates() {
        let st = TemplateState::restore(&["bug", "sconosciuto", "bug", "feature"], true);
        assert!(st.is_open());
        assert_eq!(st.used_ids(), vec!["bug", "feature"]);
        assert_eq!(st.open_ids(), vec!["bug", "feature"]);

        let st = TemplateState::restore(&["feature"], false);
        assert!(!st.is_open());
        assert_eq!(st.used_ids(), vec!["feature"]);
        assert!(st.open_ids().is_empty());

        assert!(TemplateState::restore(&[], true).is_empty());
    }

    #[test]
    fn line_section_recognizes_titles_in_both_languages_and_empty_ones() {
        let (s, rest) = line_section("Verifica: ").unwrap();
        assert_eq!(s.title_it, "Verifica");
        assert_eq!(rest, " ");
        assert!(empty_section_line("Verifica: ").is_some());
        assert!(empty_section_line("Verifica: cargo test").is_none());
        assert!(empty_section_line("Una frase con Verifica: dentro").is_none());
        assert!(line_section("what happens: x").is_some());
        assert!(empty_section_line("cosa succede:   ").is_some());
        assert!(line_section("Cosa succede senza due punti").is_none());
    }

    #[test]
    fn question_follows_the_open_templates_then_the_first_template() {
        let bug = t("bug");
        let feature = t("feature");
        assert_eq!(
            question_for_section(&bug.sections[2], &[], Lang::It),
            "come ti accorgi che è a posto?"
        );
        assert_eq!(
            question_for_section(&feature.sections[2], &[feature], Lang::It),
            "come ti accorgi che funziona?"
        );
        // Con più template aperti vale la domanda del primo che contiene la sezione.
        assert_eq!(
            question_for_section(&feature.sections[2], &[bug, feature], Lang::It),
            "come ti accorgi che è a posto?"
        );
        assert_eq!(request_question(&[bug, feature], Lang::It), Some(feature.request_it));
        assert_eq!(request_question(&[], Lang::It), None);
    }

    #[test]
    fn request_present_ignores_titles_fixed_lines_and_blanks() {
        assert!(!request_present(""));
        assert!(!request_present("\n\n"));
        assert!(!request_present("Verifica: \nCosa succede: "));
        assert!(!request_present("\nÈ uno studio: non modificare i file del progetto."));
        assert!(request_present("Richiesta"));
        // Una riga di sezione con contenuto non è la richiesta: le sezioni restano spente.
        assert!(!request_present("Cosa succede: si perde il nome"));
        assert!(request_present("Richiesta\nCosa succede: si perde il nome"));
        assert!(request_present("Richiesta\nÈ uno studio: non modificare i file del progetto."));
    }

    #[test]
    fn compile_section_removes_other_empty_titles_and_keeps_order() {
        let bug = t("bug");
        let feature = t("feature");
        let open = [bug, feature];
        // Tra due sezioni già scritte.
        let r = compile_section(
            "Richiesta\n\nCosa succede: x\nVerifica: y",
            &open,
            &bug.sections[1],
            Lang::It,
        );
        assert_eq!(
            r.text,
            "Richiesta\n\nCosa succede: x\nCome riprodurlo: \nVerifica: y"
        );
        // Un titolo rimasto vuoto sparisce quando si passa a un'altra sezione.
        let r = compile_section("Richiesta\n\nCosa succede: \n", &open, &bug.sections[1], Lang::It);
        assert_eq!(r.text, "Richiesta\n\nCome riprodurlo: ");
        assert_eq!(r.cursor, r.text.len());
    }

    #[test]
    fn remove_empty_title_line_last_middle_and_not_a_title() {
        let (text, cursor) = remove_empty_title_line("Richiesta\n\nVerifica: ", 2).unwrap();
        assert_eq!(text, "Richiesta");
        assert_eq!(cursor, "Richiesta".len());

        let (text, cursor) =
            remove_empty_title_line("Richiesta\n\nCosa succede: x\nVerifica: \nCome riprodurlo: y", 3).unwrap();
        assert_eq!(text, "Richiesta\n\nCosa succede: x\nCome riprodurlo: y");
        assert_eq!(cursor, "Richiesta\n\nCosa succede: x".len());

        assert!(remove_empty_title_line("Richiesta\n\nVerifica: cargo test", 2).is_none());
        assert!(remove_empty_title_line("Richiesta", 5).is_none());
    }

    #[test]
    fn cleaned_ranges_map_back_to_original_positions() {
        let text = "Introduzione\n\nFonti: \nDomande: a\nFine";
        let start = text.find("a\nFine").unwrap();
        let c = strip_empty_sections(text, &[start..start + 1]);
        assert_eq!(c.text, "Introduzione\n\nDomande: a\nFine");
        assert_eq!(&c.text[c.ranges[0].clone()], "a");
        assert_eq!(c.removed.len(), 1);
        let back = map_cleaned_range(c.ranges[0].clone(), &c.removed);
        assert_eq!(&text[back], "a");
        assert_eq!(map_cleaned_pos(c.text.len(), &c.removed), text.len());
    }
}
