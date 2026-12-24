//! Lint del prompt: regole di scrittura deterministiche, dal documento TECNICHE-PROMPT.md.
//!
//! Le regole sono dati statici ([`RuleId`], [`RuleDef`]); ogni regola ha espressioni regolari
//! italiane e inglesi, un titolo e una nota nelle due lingue, e una gravità che dipende dal punto
//! della sessione in cui si trova il prompt ([`Context`]):
//!
//! - primo prompt o successivo: le regole di [`Severity::High`] al primo diventano
//!   [`Severity::Medium`] o [`Severity::Low`] più tardi;
//! - compattazione recente del contesto: i riferimenti che rimandano a prima della compattazione
//!   tornano una nota di gravità media;
//! - agente di destinazione: con un agente noto (Claude Code, Codex, GitHub Copilot CLI,
//!   opencode, Antigravity) le note puramente stilistiche scendono di un livello, perché quei
//!   client hanno già nel loro prompt di sistema le indicazioni di stile; con un agente
//!   sconosciuto restano piene;
//! - risposte brevi a una domanda dell'agente: nessuna nota.
//!
//! Ogni [`Note`] porta l'intervallo di byte nel testo (estremi a metà esclusi) per sottolinearlo
//! nella finestra «Prima». Una regola si spegne dal workspace passando il suo identificatore in
//! [`Context::disabled`] (vedi `WorkspaceSettings::prompt_lint_disabled`).
//!
//! Le regole di [`RuleId::PROSE`] non hanno espressioni: le loro note vengono dall'analisi della
//! prosa ([`super::prose`]). Stanno qui per spegnersi, riaccendersi e ricordarsi come le altre.

use crate::entity::i18n::Lang;
use regex_lite::Regex;
use std::sync::LazyLock;

/// Gravità di una nota; `High` > `Medium` > `Low`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Low,
    Medium,
    High,
}

impl Severity {
    /// Etichetta per l'interfaccia nella lingua scelta.
    pub fn label(self, lang: Lang) -> &'static str {
        match (lang, self) {
            (Lang::It, Severity::Low) => "bassa",
            (Lang::It, Severity::Medium) => "media",
            (Lang::It, Severity::High) => "alta",
            (Lang::En, Severity::Low) => "low",
            (Lang::En, Severity::Medium) => "medium",
            (Lang::En, Severity::High) => "high",
        }
    }

    fn lower_one(self) -> Severity {
        match self {
            Severity::High => Severity::Medium,
            Severity::Medium | Severity::Low => Severity::Low,
        }
    }
}

/// Identificatore stabile di una regola: è la chiave salvata nelle impostazioni del workspace.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum RuleId {
    VerificaAssente,
    FormaRispostaAssente,
    OperazioneRischiosa,
    VerbiVaghi,
    RiferimentiNonRisolti,
    Enfasi,
    RequisitiAttenuati,
    Negazioni,
    RichiesteSparse,
    MaterialeNonDelimitato,
    ContraddizioniRipetizioni,
    FormuleAVuoto,
    ContrastoRichieste,
    RiferimentoOrfano,
    RipetizioneRichieste,
    FraseEstranea,
}

impl RuleId {
    /// Tutte le regole, nell'ordine della tabella di TECNICHE-PROMPT.md.
    pub const ALL: [RuleId; 16] = [
        RuleId::VerificaAssente,
        RuleId::FormaRispostaAssente,
        RuleId::OperazioneRischiosa,
        RuleId::VerbiVaghi,
        RuleId::RiferimentiNonRisolti,
        RuleId::Enfasi,
        RuleId::RequisitiAttenuati,
        RuleId::Negazioni,
        RuleId::RichiesteSparse,
        RuleId::MaterialeNonDelimitato,
        RuleId::ContraddizioniRipetizioni,
        RuleId::FormuleAVuoto,
        RuleId::ContrastoRichieste,
        RuleId::RiferimentoOrfano,
        RuleId::RipetizioneRichieste,
        RuleId::FraseEstranea,
    ];

    /// Regole dell'analisi della prosa: valgono solo se è accesa.
    pub const PROSE: [RuleId; 4] =
        [RuleId::ContrastoRichieste, RuleId::RiferimentoOrfano, RuleId::RipetizioneRichieste, RuleId::FraseEstranea];

    /// La regola è dell'analisi della prosa.
    pub fn is_prose(self) -> bool {
        RuleId::PROSE.contains(&self)
    }

    /// Identificatore stabile (snake_case) usato in `layout.json`.
    pub const fn id(self) -> &'static str {
        match self {
            RuleId::VerificaAssente => "verifica_assente",
            RuleId::FormaRispostaAssente => "forma_risposta_assente",
            RuleId::OperazioneRischiosa => "operazione_rischiosa",
            RuleId::VerbiVaghi => "verbi_vaghi",
            RuleId::RiferimentiNonRisolti => "riferimenti_non_risolti",
            RuleId::Enfasi => "enfasi",
            RuleId::RequisitiAttenuati => "requisiti_attenuati",
            RuleId::Negazioni => "negazioni",
            RuleId::RichiesteSparse => "richieste_sparse",
            RuleId::MaterialeNonDelimitato => "materiale_non_delimitato",
            RuleId::ContraddizioniRipetizioni => "contraddizioni_ripetizioni",
            RuleId::FormuleAVuoto => "formule_a_vuoto",
            RuleId::ContrastoRichieste => "contrasto_richieste",
            RuleId::RiferimentoOrfano => "riferimento_orfano",
            RuleId::RipetizioneRichieste => "ripetizione_richieste",
            RuleId::FraseEstranea => "frase_estranea",
        }
    }

    /// Regola a partire dall'identificatore salvato; `None` se sconosciuto.
    pub fn from_id(id: &str) -> Option<RuleId> {
        RuleId::ALL.into_iter().find(|r| r.id() == id)
    }

    /// Titolo breve della regola, per le impostazioni del workspace.
    pub fn title(self, lang: Lang) -> &'static str {
        match self {
            RuleId::VerificaAssente => match lang {
                Lang::It => "Manca la verifica",
                Lang::En => "Missing verification",
            },
            RuleId::FormaRispostaAssente => match lang {
                Lang::It => "Forma della risposta assente",
                Lang::En => "Missing answer format",
            },
            RuleId::OperazioneRischiosa => match lang {
                Lang::It => "Operazione rischiosa senza vincoli",
                Lang::En => "Risky operation without constraints",
            },
            RuleId::VerbiVaghi => match lang {
                Lang::It => "Verbi vaghi",
                Lang::En => "Vague verbs",
            },
            RuleId::RiferimentiNonRisolti => match lang {
                Lang::It => "Riferimenti non risolti",
                Lang::En => "Unresolved references",
            },
            RuleId::Enfasi => match lang {
                Lang::It => "Enfasi",
                Lang::En => "Emphasis",
            },
            RuleId::RequisitiAttenuati => match lang {
                Lang::It => "Requisiti attenuati",
                Lang::En => "Weakened requirements",
            },
            RuleId::Negazioni => match lang {
                Lang::It => "Negazioni",
                Lang::En => "Negations",
            },
            RuleId::RichiesteSparse => match lang {
                Lang::It => "Richieste sparse nella prosa",
                Lang::En => "Scattered requests in prose",
            },
            RuleId::MaterialeNonDelimitato => match lang {
                Lang::It => "Materiale non delimitato",
                Lang::En => "Undelimited material",
            },
            RuleId::ContraddizioniRipetizioni => match lang {
                Lang::It => "Contraddizioni e ripetizioni",
                Lang::En => "Contradictions and repetitions",
            },
            RuleId::FormuleAVuoto => match lang {
                Lang::It => "Formule a vuoto",
                Lang::En => "Empty phrasing",
            },
            RuleId::ContrastoRichieste => match lang {
                Lang::It => "Richieste in contrasto",
                Lang::En => "Conflicting requests",
            },
            RuleId::RiferimentoOrfano => match lang {
                Lang::It => "Riferimento non chiaro",
                Lang::En => "Unclear reference",
            },
            RuleId::RipetizioneRichieste => match lang {
                Lang::It => "Richiesta ripetuta",
                Lang::En => "Repeated request",
            },
            RuleId::FraseEstranea => match lang {
                Lang::It => "Frase fuori tema",
                Lang::En => "Off-topic sentence",
            },
        }
    }

    /// Testo della nota suggerito all'utente, nella lingua dell'interfaccia.
    pub fn message(self, lang: Lang) -> &'static str {
        match self {
            RuleId::VerificaAssente => match lang {
                Lang::It => "Nessun comando, test o risultato atteso: l'agente non sa come verificare di aver finito.",
                Lang::En => "No command, test or expected result: the agent has no way to verify it is done.",
            },
            RuleId::FormaRispostaAssente => match lang {
                Lang::It => "Non dici che cosa restituire (diff, elenco, tabella, solo codice): indica la forma della risposta.",
                Lang::En => "You do not say what to return (diff, list, table, code only): state the answer format.",
            },
            RuleId::OperazioneRischiosa => match lang {
                Lang::It => "Operazione rischiosa senza un perimetro vicino: indica che cosa si può toccare o una verifica prima di procedere.",
                Lang::En => "Risky operation without a nearby scope: say what may be touched or a check before proceeding.",
            },
            RuleId::VerbiVaghi => match lang {
                Lang::It => "Verbo vago senza un file o un simbolo nella stessa frase: nomina il file, la funzione e il sintomo.",
                Lang::En => "Vague verb without a file or symbol in the same sentence: name the file, function and symptom.",
            },
            RuleId::RiferimentiNonRisolti => match lang {
                Lang::It => "Il riferimento rimanda a qualcosa che l'agente non ha: scrivi il file, il simbolo o il testo a cui ti riferisci.",
                Lang::En => "The reference points to something the agent does not have: write the file, symbol or text you mean.",
            },
            RuleId::Enfasi => match lang {
                Lang::It => "Parole d'allarme o maiuscole: scrivi la regola in modo piano; l'enfasi non la rende più forte.",
                Lang::En => "Alarm words or capitals: state the rule plainly; emphasis does not make it stronger.",
            },
            RuleId::RequisitiAttenuati => match lang {
                Lang::It => "«se possibile», «prova a», «magari» rendono facoltativo un requisito: toglili.",
                Lang::En => "“if possible”, “try to”, “maybe” make a requirement optional: remove them.",
            },
            RuleId::Negazioni => match lang {
                Lang::It => "Formula negativa: di' la forma positiva che vuoi.",
                Lang::En => "Negative phrasing: state the positive form you want.",
            },
            RuleId::RichiesteSparse => match lang {
                Lang::It => "Più richieste indipendenti nello stesso paragrafo: mettile in un elenco numerato, una per riga.",
                Lang::En => "Several independent requests in one paragraph: put them in a numbered list, one per line.",
            },
            RuleId::MaterialeNonDelimitato => match lang {
                Lang::It => "Blocco lungo senza tag o recinzione: racchiudilo in un tag o in un blocco e metti la domanda dopo.",
                Lang::En => "Long block without a tag or fence: wrap it in a tag or a code block and put the question after it.",
            },
            RuleId::ContraddizioniRipetizioni => match lang {
                Lang::It => "Contraddizione: la stessa cosa chiesta in modi opposti; tieni una sola regola.",
                Lang::En => "Contradiction: the same thing asked in opposite ways; keep one rule.",
            },
            RuleId::FormuleAVuoto => match lang {
                Lang::It => "Formula a vuoto («pensa passo passo», «sii accurato»): non aggiunge nulla; nomina il controllo da fare.",
                Lang::En => "Empty phrasing (“think step by step”, “be accurate”): it adds nothing; name the check to run.",
            },
            RuleId::ContrastoRichieste => match lang {
                Lang::It => "Due richieste che non possono valere insieme: tienine una o scrivi quando vale l'altra.",
                Lang::En => "Two requests that cannot both hold: keep one or say when the other applies.",
            },
            RuleId::RiferimentoOrfano => match lang {
                Lang::It => "Un pronome senza niente a cui riferirsi: scrivi il nome.",
                Lang::En => "A pronoun with nothing to refer to: write the name.",
            },
            RuleId::RipetizioneRichieste => match lang {
                Lang::It => "Due frasi che chiedono la stessa cosa: basta scriverla una volta.",
                Lang::En => "Two sentences asking for the same thing: writing it once is enough.",
            },
            RuleId::FraseEstranea => match lang {
                Lang::It => "Una frase che non c'entra con le altre richieste.",
                Lang::En => "A sentence unrelated to the other requests.",
            },
        }
    }
}

/// Una nota del lint: regola, titolo e testo localizzati, gravità e intervallo di byte nel testo.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    pub rule: RuleId,
    pub title: &'static str,
    pub message: String,
    pub severity: Severity,
    /// Intervallo di byte nel testo (estremo iniziale incluso, finale escluso).
    pub range: std::ops::Range<usize>,
}

/// Contesto del punto della sessione in cui si trova il prompt.
#[derive(Clone, Debug)]
pub struct Context<'a> {
    /// Primo prompt della sessione di destinazione.
    pub first_prompt: bool,
    /// Il contesto è stato compattato di recente: quello che precede è solo un riassunto.
    pub compacted_recently: bool,
    /// Agente di destinazione (nome o identificatore); `None` se non scelto o sconosciuto.
    pub agent: Option<&'a str>,
    /// Il prompt risponde a una domanda dell'agente.
    pub answering_question: bool,
    /// Testo dell'ultima risposta dell'agente, se c'è: dà un antecedente ai riferimenti.
    pub last_reply: Option<&'a str>,
    /// Lingua dei titoli e delle note.
    pub lang: Lang,
    /// Identificatori delle regole spente nel workspace (`RuleId::id`).
    pub disabled: Vec<String>,
    /// Il prompt ha usato un template del Prompt Cleaner: niente note sulle caselle mancanti
    /// né sulla verifica assente (#223).
    pub template_used: bool,
}

impl<'a> Default for Context<'a> {
    fn default() -> Self {
        Self {
            first_prompt: false,
            compacted_recently: false,
            agent: None,
            answering_question: false,
            last_reply: None,
            lang: Lang::It,
            disabled: Vec::new(),
            template_used: false,
        }
    }
}

impl<'a> Context<'a> {
    pub fn new() -> Self {
        Self::default()
    }
}

/// Agenti di destinazione noti: le loro note di stile scendono di un livello.
pub fn is_known_agent(agent: &str) -> bool {
    let a = agent.trim().to_ascii_lowercase();
    ["claude", "codex", "copilot", "opencode", "antigravity"].iter().any(|k| a.contains(k))
}

/// Le risposte brevi a una domanda dell'agente non ricevono note.
pub fn is_short_answer(text: &str) -> bool {
    text.chars().count() <= 80
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Filter {
    /// Ogni occorrenza delle espressioni della regola.
    Always,
    /// L'intero testo non deve corrispondere alle espressioni di filtro.
    WithoutAny,
    /// La frase dell'occorrenza non deve corrispondere alle espressioni di filtro.
    SentenceWithout,
    /// La frase dell'occorrenza deve corrispondere alle espressioni di filtro.
    SentenceWith,
    /// Riferimenti che dipendono dal contesto della sessione.
    Deictic,
    /// Occorrenze raggruppate per paragrafo, almeno `min_group`.
    ParagraphGroup,
    /// Blocco lungo non delimitato, oppure domanda prima di un blocco lungo.
    UndelimitedMaterial,
    /// «sempre X» e «mai X» sullo stesso termine.
    Contradiction,
}

struct RuleDef {
    id: RuleId,
    patterns: &'static [&'static str],
    filters: &'static [&'static str],
    filter: Filter,
    first: Severity,
    later: Severity,
    compaction: Option<Severity>,
    agent_sensitive: bool,
    once: bool,
    min_group: usize,
}

const IMPERATIVE: &str = r"(?i)\b(?:aggiungi|correggi|crea|modifica|elimina|sistema|implementa|aggiusta|rinomina|sposta|controlla|verifica|aggiorna|scrivi|leggi|pulisci|prova|fai|usa|metti|togli|add|fix|create|modify|remove|update|write|check|run|move|rename|delete|refactor|implement|use|make|put)\b";

static RULES: [RuleDef; 12] = [
    RuleDef {
        id: RuleId::VerificaAssente,
        patterns: &[IMPERATIVE],
        filters: &[
            r"(?i)(?:\bcargo\s+(?:test|check|build)\b|\bnpm\s+(?:test|run)\b|\bpnpm\s+(?:test|run)\b|\byarn\s+(?:test|run)\b|\bpytest\b|\bgo\s+test\b|\bdotnet\s+test\b|\b(?:un\s+)?test\b|\bverifica(?:re)?\b|\bcontrolla(?:re)?\b|\batteso\b|\bexpected\b|\bassert\w*\b|\bpassa\b|\bdeve\s+passare\b|\bshould\s+pass\b|\bverify\b|\bcheck\b|\bvalidate\b|`[^`]+`)",
        ],
        filter: Filter::WithoutAny,
        first: Severity::High,
        later: Severity::Medium,
        compaction: None,
        agent_sensitive: false,
        once: true,
        min_group: 0,
    },
    RuleDef {
        id: RuleId::FormaRispostaAssente,
        patterns: &[IMPERATIVE],
        filters: &[
            r"(?i)(?:\bdiff\b|\belenco\b|\blista\b|\btabella\b|\btable\b|\blist\b|\bsolo\s+codice\b|\bonly\s+code\b|\briepilogo\b|\bsummary\b|\breport\b|\bformato\b|\bformat\b|\brispondi\b|\brespon(?:di|se)\b|\boutput\b|\bjson\b|\bmarkdown\b|\bprosa\b|\bprose\b|\buna\s+riga\b|\bone\s+line\b)",
        ],
        filter: Filter::WithoutAny,
        first: Severity::Medium,
        later: Severity::Low,
        compaction: None,
        agent_sensitive: false,
        once: true,
        min_group: 0,
    },
    RuleDef {
        id: RuleId::OperazioneRischiosa,
        patterns: &[
            r"(?i)(?:\b(?:drop\s+(?:table|database|schema|index)|delete\s+from|delete|truncate|rm\s+-rf|rm\s+-fr|migrazione|migrazioni|migration|produzione|production|deploy|rebase|push\s+--force|force[- ]push|reset\s+--hard|git\s+push|push|drop)\b)",
        ],
        filters: &[
            r"(?i)(?:\bsolo\b|\bsoltanto\b|\bonly\b|\bperimetro\b|\bscope\b|\blimitat[oa]\b|\besclusivam?ente\b|\btranne\b|\bexcept\b|\bbackup\b|\bprima\s+di\b|\bbefore\b|\bcome\s+si\s+riconosc\w*\b)",
        ],
        filter: Filter::SentenceWithout,
        first: Severity::High,
        later: Severity::High,
        compaction: None,
        agent_sensitive: false,
        once: false,
        min_group: 0,
    },
    RuleDef {
        id: RuleId::VerbiVaghi,
        patterns: &[
            r"(?i)\b(?:sistema|sistemare|sistemi|sistemiamo|migliora|migliorare|migliori|miglioriamo|ottimizza|ottimizzare|ottimizzi|dai\s+un['’]occhiata|date\s+un['’]occhiata|fix|improve|optimize|optimise|look\s+at|sort\s+out)\b",
        ],
        filters: &[
            r"(?i)(?:`[^`]+`|\b[\w./\\-]+\.(?:rs|ts|tsx|js|jsx|py|md|json|toml|ps1|cs|java|go|c|h|cpp|sql|yaml|yml|html|css|txt)\b|\b\w+::\w+)",
            r"\b[a-z][a-z0-9]*_[a-z0-9_]+\b",
            r"\b[a-z]+[A-Z][A-Za-z0-9]*\b",
        ],
        filter: Filter::SentenceWithout,
        first: Severity::High,
        later: Severity::Medium,
        compaction: None,
        agent_sensitive: false,
        once: false,
        min_group: 0,
    },
    RuleDef {
        id: RuleId::RiferimentiNonRisolti,
        patterns: &[
            r"(?i)(?:\b(?:sistemalo|sistemala|sistemali|sistemale|aggiustalo|aggiustala|fallo|falla|vedilo|controllalo|modificalo|correggilo|cambialo|eliminalo|aprilo|chiudilo|fix\s+it|do\s+it|change\s+it|the\s+above|as\s+before|as\s+we\s+said|the\s+other\s+(?:file|one)|come\s+dicevamo(?:\s+prima)?|come\s+dicevo|come\s+prima|quell[oaie]\s+di\s+prima)\b|l['’]altro\s+file)",
        ],
        filters: &[],
        filter: Filter::Deictic,
        first: Severity::High,
        later: Severity::Medium,
        compaction: Some(Severity::Medium),
        agent_sensitive: false,
        once: false,
        min_group: 0,
    },
    RuleDef {
        id: RuleId::Enfasi,
        patterns: &[r"\b[A-ZÀ-Ý]{3,}\b", r"!{2,}"],
        filters: &[],
        filter: Filter::Always,
        first: Severity::Medium,
        later: Severity::Low,
        compaction: None,
        agent_sensitive: true,
        once: false,
        min_group: 0,
    },
    RuleDef {
        id: RuleId::RequisitiAttenuati,
        patterns: &[
            r"(?i)\b(?:se\s+possibile|prova\s+a|prova\s+pure|magari|se\s+riesci|se\s+puoi|if\s+possible|try\s+to|maybe|perhaps|if\s+you\s+can)\b",
        ],
        filters: &[IMPERATIVE],
        filter: Filter::SentenceWith,
        first: Severity::Medium,
        later: Severity::Medium,
        compaction: None,
        agent_sensitive: true,
        once: false,
        min_group: 0,
    },
    RuleDef {
        id: RuleId::Negazioni,
        patterns: &[
            r"(?i)\b(?:non\s+(?:usare|utilizzare|fare|scrivere|mettere|aggiungere)|evita(?:re)?|eviti|mai|never|do\s+not\s+use|don['’]t\s+use|don['’]t|avoid|not\s+use)\b",
        ],
        filters: &[],
        filter: Filter::Always,
        first: Severity::Low,
        later: Severity::Low,
        compaction: None,
        agent_sensitive: true,
        once: false,
        min_group: 0,
    },
    RuleDef {
        id: RuleId::RichiesteSparse,
        patterns: &[IMPERATIVE],
        filters: &[],
        filter: Filter::ParagraphGroup,
        first: Severity::Medium,
        later: Severity::Medium,
        compaction: None,
        agent_sensitive: false,
        once: false,
        min_group: 3,
    },
    RuleDef {
        id: RuleId::MaterialeNonDelimitato,
        patterns: &[],
        filters: &[],
        filter: Filter::UndelimitedMaterial,
        first: Severity::Medium,
        later: Severity::Medium,
        compaction: None,
        agent_sensitive: false,
        once: false,
        min_group: 0,
    },
    RuleDef {
        id: RuleId::ContraddizioniRipetizioni,
        patterns: &[],
        filters: &[],
        filter: Filter::Contradiction,
        first: Severity::High,
        later: Severity::Medium,
        compaction: None,
        agent_sensitive: false,
        once: false,
        min_group: 0,
    },
    RuleDef {
        id: RuleId::FormuleAVuoto,
        patterns: &[
            r"(?i)\b(?:pensa\s+passo\s+passo|pensa\s+bene|sii\s+accurato|sii\s+preciso|ricontrolla|doppio\s+controllo|rifai\s+il\s+controllo|think\s+step\s+by\s+step|think\s+carefully|be\s+(?:careful|accurate)|double[- ]check|recheck|make\s+sure\s+everything\s+is\s+correct)\b",
        ],
        filters: &[],
        filter: Filter::Always,
        first: Severity::Medium,
        later: Severity::Low,
        compaction: None,
        agent_sensitive: true,
        once: false,
        min_group: 0,
    },
];

struct CompiledRule {
    def: &'static RuleDef,
    patterns: Vec<Regex>,
    filters: Vec<Regex>,
}

static COMPILED: LazyLock<Vec<CompiledRule>> = LazyLock::new(|| {
    RULES
        .iter()
        .map(|def| CompiledRule {
            def,
            patterns: def.patterns.iter().map(|p| Regex::new(p).expect("regex del lint valida")).collect(),
            filters: def.filters.iter().map(|p| Regex::new(p).expect("filtro del lint valido")).collect(),
        })
        .collect()
});

/// Intervalli di codice Markdown (recinzioni e code inline): lì le parole sono codice, non prosa.
fn code_ranges(text: &str) -> Vec<(usize, usize)> {
    let mut ranges = Vec::new();
    let mut offset = 0usize;
    let mut fence: Option<usize> = None;
    let mut inline: Option<usize> = None;
    for line in text.split_inclusive('\n') {
        let line_start = offset;
        offset += line.len();
        let content = line.trim_end_matches(['\n', '\r']);
        let trimmed = content.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            if let Some(start) = inline.take() {
                ranges.push((start, line_start));
            }
            if let Some(start) = fence.take() {
                ranges.push((start, line_start + content.len()));
            } else {
                fence = Some(line_start);
            }
            continue;
        }
        if fence.is_some() {
            continue;
        }
        for (i, c) in content.char_indices() {
            if c == '`' {
                let pos = line_start + i;
                if let Some(start) = inline.take() {
                    ranges.push((start, pos + 1));
                } else {
                    inline = Some(pos);
                }
            }
        }
    }
    if let Some(start) = fence {
        ranges.push((start, text.len()));
    }
    if let Some(start) = inline {
        ranges.push((start, text.len()));
    }
    ranges.retain(|(s, e)| s <= e);
    ranges
}

fn in_ranges(pos: usize, ranges: &[(usize, usize)]) -> bool {
    ranges.iter().any(|&(s, e)| pos >= s && pos < e)
}

/// Estremi (byte) della frase che contiene l'intervallo `start..end`.
fn sentence_bounds(text: &str, start: usize, end: usize) -> (usize, usize) {
    let is_break_at = |i: usize| {
        let ch = text[i..].chars().next().unwrap_or('\n');
        match ch {
            '\n' | '!' | '?' => true,
            // Un punto chiude la frase se è a fine testo o seguito da spazio: dentro un nome
            // di file (`sql.rs`) o un numero (`0.3`) non chiude nulla.
            '.' => text[i + 1..].chars().next().is_none_or(char::is_whitespace),
            _ => false,
        }
    };
    let before = text[..start]
        .char_indices()
        .rev()
        .find(|&(i, _)| is_break_at(i))
        .map(|(i, c)| i + c.len_utf8())
        .unwrap_or(0);
    let after = text[end..]
        .char_indices()
        .find(|&(i, _)| is_break_at(end + i))
        .map(|(i, _)| end + i)
        .unwrap_or(text.len());
    (before, after)
}

/// C'è una riga vuota intera dentro `s`: il primo e l'ultimo pezzo sono parti di riga (il rientro
/// davanti a una parola non è una riga vuota).
fn has_blank_line(s: &str) -> bool {
    let mut lines = s.split('\n').skip(1).peekable();
    std::iter::from_fn(|| lines.next().filter(|_| lines.peek().is_some())).any(|l| l.trim().is_empty())
}

static LIST_ITEM_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*(?:[-*+]|\d{1,3}[.)])\s+").expect("regex elenco valida"));

/// Byte in cui comincia un'unità di richieste: ogni voce di elenco (numerato, `-`, `*`, `- [ ]`)
/// e la prima riga non rientrata dopo una voce. Le righe rientrate continuano la voce.
fn list_boundaries(text: &str) -> Vec<usize> {
    let mut out = Vec::new();
    let mut in_item = false;
    for (start, _, line) in line_spans(text) {
        if LIST_ITEM_RE.is_match(line) {
            out.push(start);
            in_item = true;
        } else if in_item && !line.trim().is_empty() && !line.starts_with([' ', '\t']) {
            out.push(start);
            in_item = false;
        }
    }
    out
}

/// «controlla che …», «verifica con …»: è il criterio di riuscita, non un'altra richiesta.
fn is_check_clause(text: &str, start: usize, end: usize) -> bool {
    let verb = text[start..end].to_lowercase();
    if !matches!(verb.as_str(), "controlla" | "verifica" | "check") {
        return false;
    }
    let next = text[end..].split_whitespace().next().unwrap_or_default().to_lowercase();
    matches!(next.as_str(), "che" | "con" | "that" | "with")
}

fn line_spans(text: &str) -> Vec<(usize, usize, &str)> {
    let mut out = Vec::new();
    let mut offset = 0usize;
    for line in text.split_inclusive('\n') {
        let content = line.trim_end_matches(['\n', '\r']);
        out.push((offset, offset + content.len(), content));
        offset += line.len();
    }
    out
}

fn looks_like_material(line: &str) -> bool {
    let t = line.trim();
    if t.is_empty() {
        return false;
    }
    let lower = t.to_ascii_lowercase();
    let keyword = ["select ", "insert ", "update ", "delete ", "error", "warn", "info", " at ", "traceback", "exception", "cargo ", "$ ", "> ", "ps "]
        .iter()
        .any(|k| lower.contains(k));
    let punct = t
        .chars()
        .filter(|c| matches!(c, ':' | '|' | ',' | ';' | '{' | '}' | '[' | ']' | '=' | '<' | '>' | '(' | ')' | '"' | '\''))
        .count();
    let digits = t.chars().filter(|c| c.is_ascii_digit()).count();
    let letters = t.chars().filter(|c| c.is_alphabetic()).count().max(1);
    let indented = line.starts_with(' ') || line.starts_with('\t');
    keyword || punct >= 2 || digits * 2 >= letters || indented
}

const LONG_MATERIAL_LINES: usize = 10;
const QUESTION_BLOCK_LINES: usize = 6;

/// Blocchi lunghi non delimitati e domande prima di un blocco lungo.
fn undelimited_spans(text: &str) -> Vec<(usize, usize)> {
    let lines = line_spans(text);
    let mut spans: Vec<(usize, usize)> = Vec::new();
    // Blocchi lunghi senza recinzione né tag.
    let mut run: Vec<(usize, usize, &str)> = Vec::new();
    let mut in_fence = false;
    for (start, end, line) in &lines {
        let trimmed = line.trim_start();
        let is_fence = trimmed.starts_with("```") || trimmed.starts_with("~~~");
        if is_fence || in_fence {
            if !run.is_empty() {
                push_material_run(&mut spans, &run, LONG_MATERIAL_LINES);
                run.clear();
            }
            if is_fence {
                in_fence = !in_fence;
            }
            continue;
        }
        if line.trim().is_empty() {
            push_material_run(&mut spans, &run, LONG_MATERIAL_LINES);
            run.clear();
        } else {
            run.push((*start, *end, *line));
        }
    }
    push_material_run(&mut spans, &run, LONG_MATERIAL_LINES);

    // Domanda subito prima di un blocco lungo (anche delimitato): il materiale va in cima.
    let mut i = 0usize;
    while i < lines.len() {
        let line = lines[i].2;
        if line.trim().is_empty() {
            i += 1;
            continue;
        }
        let mut j = i + 1;
        while j < lines.len() && lines[j].2.trim().is_empty() {
            j += 1;
        }
        let mut k = j;
        let mut material = 0usize;
        let mut total = 0usize;
        while k < lines.len() && !lines[k].2.trim().is_empty() {
            total += 1;
            if looks_like_material(lines[k].2) {
                material += 1;
            }
            k += 1;
        }
        let question_before = line.trim_end().ends_with('?');
        if question_before && total >= QUESTION_BLOCK_LINES && material * 2 >= total {
            let block_start = lines[j].0;
            let block_end = lines[k - 1].1;
            let already = spans.iter().any(|&(s, e)| s == block_start && e == block_end || s <= block_start && block_end <= e);
            if !already {
                spans.push((block_start, block_end));
            }
        }
        i += 1;
    }
    spans.sort();
    spans
}

fn push_material_run(spans: &mut Vec<(usize, usize)>, run: &[(usize, usize, &str)], min: usize) {
    if run.len() < min {
        return;
    }
    let material = run.iter().filter(|(_, _, l)| looks_like_material(l)).count();
    if material * 2 >= run.len() {
        spans.push((run[0].0, run[run.len() - 1].1));
    }
}

static CONTRADICTION_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\b(?:sempre|always|mai|never)\s+([a-zà-ÿ][a-zà-ÿ0-9_-]*)").expect("regex contraddizioni valida"));

fn contradiction_spans(text: &str, code: &[(usize, usize)]) -> Vec<(usize, usize)> {
    let mut seen: Vec<(String, bool, usize, usize)> = Vec::new();
    let mut spans: Vec<(usize, usize)> = Vec::new();
    for cap in CONTRADICTION_RE.captures_iter(text) {
        let Some(m) = cap.get(0) else { continue };
        if in_ranges(m.start(), code) {
            continue;
        }
        let Some(term) = cap.get(1) else { continue };
        let term = term.as_str().to_lowercase();
        let lower = m.as_str().to_ascii_lowercase();
        let always = lower.starts_with("sempre") || lower.starts_with("always");
        if let Some((_, _, start, end)) = seen.iter().find(|(t, a, _, _)| *t == term && *a != always) {
            spans.push(((*start).min(m.start()), (*end).max(m.end())));
        }
        seen.push((term, always, m.start(), m.end()));
    }
    spans.sort();
    spans.dedup();
    spans
}

fn severity_for(def: &RuleDef, ctx: &Context) -> Severity {
    let mut sev = if ctx.first_prompt { def.first } else { def.later };
    if ctx.compacted_recently {
        if let Some(c) = def.compaction {
            sev = c;
        }
    }
    if def.agent_sensitive && ctx.agent.is_some_and(is_known_agent) {
        sev = sev.lower_one();
    }
    sev
}

fn deictic_severity(ctx: &Context) -> Option<Severity> {
    if ctx.compacted_recently {
        return Some(Severity::Medium);
    }
    if ctx.first_prompt {
        return Some(Severity::High);
    }
    if ctx.last_reply.is_some_and(|r| !r.trim().is_empty()) {
        return None;
    }
    Some(Severity::Medium)
}

/// Il testo con le frasi in cui «operazione rischiosa» tace (hanno un perimetro o una verifica) e
/// il codice Markdown sostituiti da spazi: i byte restano quelli del testo scritto. Serve alla
/// valutazione del rischio sui permessi veri (#155), che vale solo dove varrebbe la regola.
pub fn risk_scope(text: &str) -> String {
    let filters = COMPILED.iter().find(|r| r.def.id == RuleId::OperazioneRischiosa).map(|r| &r.filters);
    let mut hidden = code_ranges(text);
    let mut pos = 0;
    while pos < text.len() {
        let (_, end) = sentence_bounds(text, pos, pos);
        if filters.is_some_and(|f| f.iter().any(|f| f.is_match(&text[pos..end]))) {
            hidden.push((pos, end));
        }
        pos = end + text[end..].chars().next().map_or(1, char::len_utf8);
    }
    text.char_indices()
        .flat_map(|(i, c)| {
            let gone = c != '\n' && in_ranges(i, &hidden);
            std::iter::repeat_n(if gone { ' ' } else { c }, if gone { c.len_utf8() } else { 1 })
        })
        .collect()
}

/// Esegue il lint del prompt: tutte le note, ordinate per posizione nel testo.
pub fn lint(text: &str, ctx: &Context) -> Vec<Note> {
    if ctx.answering_question && is_short_answer(text) {
        return Vec::new();
    }
    let mut notes: Vec<(usize, Note)> = Vec::new();
    for cr in COMPILED.iter() {
        let def = cr.def;
        if ctx.disabled.iter().any(|d| d == def.id.id()) {
            continue;
        }
        if def.patterns.is_empty() {
            let spans = match def.filter {
                Filter::UndelimitedMaterial => undelimited_spans(text),
                Filter::Contradiction => contradiction_spans(text, &[]),
                _ => Vec::new(),
            };
            for (start, end) in spans {
                let sev = severity_for(def, ctx);
                notes.push((
                    notes.len(),
                    Note {
                        rule: def.id,
                        title: def.id.title(ctx.lang),
                        message: def.id.message(ctx.lang).to_string(),
                        severity: sev,
                        range: start..end,
                    },
                ));
            }
            continue;
        }
        let code = code_ranges(text);
        let mut hits: Vec<(usize, usize, Severity)> = Vec::new();
        match def.filter {
            Filter::Always => {
                for re in &cr.patterns {
                    for m in re.find_iter(text) {
                        if in_ranges(m.start(), &code) {
                            continue;
                        }
                        hits.push((m.start(), m.end(), severity_for(def, ctx)));
                    }
                }
            }
            Filter::WithoutAny => {
                if cr.filters.iter().any(|re| re.is_match(text)) {
                    continue;
                }
                'outer: for re in &cr.patterns {
                    for m in re.find_iter(text) {
                        if in_ranges(m.start(), &code) {
                            continue;
                        }
                        hits.push((m.start(), m.end(), severity_for(def, ctx)));
                        if def.once {
                            break 'outer;
                        }
                    }
                }
            }
            Filter::SentenceWithout => {
                for re in &cr.patterns {
                    for m in re.find_iter(text) {
                        if in_ranges(m.start(), &code) {
                            continue;
                        }
                        let (s, e) = sentence_bounds(text, m.start(), m.end());
                        let sentence = &text[s..e];
                        if cr.filters.iter().any(|f| f.is_match(sentence)) {
                            continue;
                        }
                        hits.push((m.start(), m.end(), severity_for(def, ctx)));
                    }
                }
            }
            Filter::SentenceWith => {
                for re in &cr.patterns {
                    for m in re.find_iter(text) {
                        if in_ranges(m.start(), &code) {
                            continue;
                        }
                        let (s, e) = sentence_bounds(text, m.start(), m.end());
                        let sentence = &text[s..e];
                        if !cr.filters.iter().any(|f| f.is_match(sentence)) {
                            continue;
                        }
                        hits.push((m.start(), m.end(), severity_for(def, ctx)));
                    }
                }
            }
            Filter::Deictic => {
                if let Some(sev) = deictic_severity(ctx) {
                    for re in &cr.patterns {
                        for m in re.find_iter(text) {
                            if in_ranges(m.start(), &code) {
                                continue;
                            }
                            hits.push((m.start(), m.end(), sev));
                        }
                    }
                }
            }
            Filter::ParagraphGroup => {
                let mut all: Vec<(usize, usize)> = Vec::new();
                for re in &cr.patterns {
                    for m in re.find_iter(text) {
                        if in_ranges(m.start(), &code) || is_check_clause(text, m.start(), m.end()) {
                            continue;
                        }
                        all.push((m.start(), m.end()));
                    }
                }
                all.sort();
                all.dedup();
                let sev = severity_for(def, ctx);
                let boundaries = list_boundaries(text);
                let mut cluster: Vec<(usize, usize)> = Vec::new();
                for m in all {
                    if let Some(last) = cluster.last() {
                        if has_blank_line(&text[last.1..m.0]) || boundaries.iter().any(|&b| last.0 < b && b <= m.0) {
                            if cluster.len() >= def.min_group {
                                hits.push((cluster[0].0, cluster[cluster.len() - 1].1, sev));
                            }
                            cluster.clear();
                        }
                    }
                    cluster.push(m);
                }
                if cluster.len() >= def.min_group {
                    hits.push((cluster[0].0, cluster[cluster.len() - 1].1, sev));
                }
            }
            Filter::UndelimitedMaterial | Filter::Contradiction => {}
        }
        hits.sort_by_key(|&(s, e, _)| (s, e));
        // Overlap dello stesso intervallo (per esempio due espressioni della stessa regola).
        let mut last_end = 0usize;
        let mut count = 0usize;
        for (s, e, sev) in hits {
            if s < last_end {
                continue;
            }
            notes.push((
                notes.len(),
                Note {
                    rule: def.id,
                    title: def.id.title(ctx.lang),
                    message: def.id.message(ctx.lang).to_string(),
                    severity: sev,
                    range: s..e,
                },
            ));
            last_end = e;
            count += 1;
            if def.once && count >= 1 {
                break;
            }
        }
    }
    notes.sort_by_key(|(order, n)| (n.range.start, n.range.end, *order));
    notes.into_iter().map(|(_, n)| n).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn first_ctx() -> Context<'static> {
        Context { first_prompt: true, ..Context::new() }
    }

    fn rules(text: &str, ctx: &Context) -> Vec<RuleId> {
        lint(text, ctx).into_iter().map(|n| n.rule).collect()
    }

    #[test]
    fn ids_are_stable_unique_and_round_trip() {
        let mut ids: Vec<&str> = RuleId::ALL.iter().map(|r| r.id()).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), RuleId::ALL.len());
        assert_eq!(RULES.len() + RuleId::PROSE.len(), RuleId::ALL.len());
        for r in RuleId::ALL {
            assert_eq!(RuleId::from_id(r.id()), Some(r));
            // Quelle dell'analisi della prosa non hanno espressioni.
            assert_eq!(RULES.iter().any(|d| d.id == r), !r.is_prose());
            assert!(!r.title(Lang::It).is_empty());
            assert!(!r.title(Lang::En).is_empty());
            assert!(!r.message(Lang::It).is_empty());
            assert!(!r.message(Lang::En).is_empty());
        }
        assert_eq!(RuleId::from_id("non_esiste"), None);
    }

    #[test]
    fn i13_case_1_first_prompt_deictic_is_high() {
        let ctx = first_ctx();
        let notes = lint("sistemalo", &ctx);
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].rule, RuleId::RiferimentiNonRisolti);
        assert_eq!(notes[0].severity, Severity::High);
        assert_eq!(notes[0].range, 0..9);
    }

    #[test]
    fn i13_case_2_after_reply_with_antecedent_no_note() {
        let ctx = Context { last_reply: Some("Il crash avviene in src/main.rs alla riga 42."), ..Context::new() };
        assert!(lint("sistemalo", &ctx).is_empty());
    }

    #[test]
    fn i13_case_3_after_compaction_deictic_is_medium() {
        let ctx = Context {
            compacted_recently: true,
            last_reply: Some("Riassunto della sessione precedente."),
            ..Context::new()
        };
        let notes = lint("come dicevamo prima", &ctx);
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].rule, RuleId::RiferimentiNonRisolti);
        assert_eq!(notes[0].severity, Severity::Medium);
        assert_eq!(&"come dicevamo prima"[notes[0].range.clone()], "come dicevamo prima");
    }

    #[test]
    fn i13_case_4_short_answer_to_question_has_no_notes() {
        let ctx = Context { answering_question: true, first_prompt: true, ..Context::new() };
        assert!(lint("no, intendevo l'altro file", &ctx).is_empty());
        // Una risposta lunga a una domanda si controlla come un prompt normale.
        let long = format!("no, intendevo l'altro file: {}", "x".repeat(100));
        assert!(lint(&long, &ctx).iter().any(|n| n.rule == RuleId::RiferimentiNonRisolti));
    }

    #[test]
    fn i13_case_5_disabled_rule_stays_off_in_workspace() {
        let ctx = Context {
            first_prompt: true,
            disabled: vec![RuleId::RiferimentiNonRisolti.id().to_string()],
            ..Context::new()
        };
        assert!(lint("sistemalo", &ctx).is_empty());
    }

    #[test]
    fn i13_case_6_other_workspace_rule_is_active_again() {
        let ctx = first_ctx();
        let notes = lint("sistemalo", &ctx);
        assert_eq!(notes.iter().map(|n| n.rule).collect::<Vec<_>>(), vec![RuleId::RiferimentiNonRisolti]);
    }

    #[test]
    fn every_rule_has_a_positive_example() {
        let ctx = first_ctx();
        let cases = [
            (RuleId::VerificaAssente, "correggi il bug di login"),
            (RuleId::FormaRispostaAssente, "aggiungi un pulsante nella barra"),
            (RuleId::OperazioneRischiosa, "esegui DROP TABLE ordini"),
            (RuleId::VerbiVaghi, "migliora la gestione degli errori"),
            (RuleId::RiferimentiNonRisolti, "sistemalo"),
            (RuleId::Enfasi, "IMPORTANTE: fai presto"),
            (RuleId::RequisitiAttenuati, "se possibile correggi il bug"),
            (RuleId::Negazioni, "non usare le liste"),
            (RuleId::RichiesteSparse, "aggiungi il file, correggi il test, aggiorna il doc"),
            (
                RuleId::MaterialeNonDelimitato,
                "errore riga 1: foo = 1\nriga 2: bar = 2\nriga 3: baz = 3\nriga 4: foo = 4\nriga 5: bar = 5\nriga 6: baz = 6\nriga 7: foo = 7\nriga 8: bar = 8\nriga 9: baz = 9\nriga 10: foo = 10",
            ),
            (RuleId::ContraddizioniRipetizioni, "sempre con i test, mai con i test"),
            (RuleId::FormuleAVuoto, "pensa passo passo e correggi il bug"),
        ];
        for (rule, text) in cases {
            let ids = rules(text, &ctx);
            assert!(ids.contains(&rule), "nessuna nota {rule:?} per {text:?}: {ids:?}");
        }
    }

    #[test]
    fn every_rule_has_a_negative_example() {
        let ctx = first_ctx();
        let cases = [
            (RuleId::VerificaAssente, "correggi il bug di login e verifica con cargo test"),
            (RuleId::FormaRispostaAssente, "aggiungi un pulsante nella barra; rispondi con il diff"),
            (RuleId::OperazioneRischiosa, "esegui DROP TABLE ordini solo sul database di prova"),
            (RuleId::VerbiVaghi, "migliora src/entity/sql.rs nella funzione split"),
            (RuleId::RiferimentiNonRisolti, "correggi il bug in src/main.rs riga 42"),
            (RuleId::Enfasi, "aggiungi un test per il caso vuoto"),
            (RuleId::RequisitiAttenuati, "se possibile, che bella giornata"),
            (RuleId::Negazioni, "usa un elenco numerato"),
            (RuleId::RichiesteSparse, "aggiungi il file e verifica con cargo test"),
            (RuleId::MaterialeNonDelimitato, "```\nerrore = 1\n```\nspiega questo errore"),
            (RuleId::ContraddizioniRipetizioni, "sempre con i test"),
            (RuleId::FormuleAVuoto, "correggi il bug e verifica con cargo test"),
        ];
        for (rule, text) in cases {
            let ids = rules(text, &ctx);
            assert!(!ids.contains(&rule), "nota {rule:?} inattesa per {text:?}: {ids:?}");
        }
    }

    #[test]
    fn notes_have_valid_utf8_ranges_at_their_trigger() {
        let ctx = first_ctx();
        let text = "IMPORTANTE: sistemalo";
        let notes = lint(text, &ctx);
        let deictic = notes.iter().find(|n| n.rule == RuleId::RiferimentiNonRisolti).unwrap();
        assert_eq!(&text[deictic.range.clone()], "sistemalo");
        let emphasis = notes.iter().find(|n| n.rule == RuleId::Enfasi).unwrap();
        assert_eq!(&text[emphasis.range.clone()], "IMPORTANTE");
    }

    #[test]
    fn severity_changes_between_first_and_later_prompt() {
        let first = lint("sistemalo", &first_ctx());
        assert_eq!(first[0].severity, Severity::High);
        let later = Context { last_reply: None, ..Context::new() };
        let later_notes = lint("sistemalo", &later);
        assert_eq!(later_notes[0].severity, Severity::Medium);
    }

    #[test]
    fn severity_changes_with_known_destination_agent() {
        let unknown = first_ctx();
        let known = Context { first_prompt: true, agent: Some("claude-code"), ..Context::new() };
        let a = lint("IMPORTANTE: fai presto", &unknown);
        let b = lint("IMPORTANTE: fai presto", &known);
        assert_eq!(a.iter().find(|n| n.rule == RuleId::Enfasi).unwrap().severity, Severity::Medium);
        assert_eq!(b.iter().find(|n| n.rule == RuleId::Enfasi).unwrap().severity, Severity::Low);
        assert_eq!(b.iter().find(|n| n.rule == RuleId::Enfasi).unwrap().range, 0..10);
        assert!(is_known_agent("Claude Code"));
        assert!(is_known_agent("codex-cli"));
        assert!(is_known_agent("opencode"));
        assert!(is_known_agent("GitHub Copilot CLI"));
        assert!(!is_known_agent("agente sconosciuto"));
    }

    #[test]
    fn vague_verb_needs_a_reference_in_the_same_sentence() {
        let ctx = first_ctx();
        let vague = lint("migliora la gestione degli errori", &ctx);
        assert!(vague.iter().any(|n| n.rule == RuleId::VerbiVaghi));
        // La seconda frase ha il riferimento ma la prima no: resta la nota sulla prima.
        let mixed = lint("migliora la gestione. In src/entity/sql.rs correggi split", &ctx);
        assert!(mixed.iter().any(|n| n.rule == RuleId::VerbiVaghi));
        let good = lint("migliora la funzione `parse` in src/config.rs", &ctx);
        assert!(!good.iter().any(|n| n.rule == RuleId::VerbiVaghi));
    }

    #[test]
    fn attenuation_needs_an_imperative_in_the_same_sentence() {
        let ctx = first_ctx();
        assert!(rules("prova a correggere il test", &ctx).contains(&RuleId::RequisitiAttenuati));
        assert!(!rules("magari domani piove", &ctx).contains(&RuleId::RequisitiAttenuati));
    }

    #[test]
    fn emphasis_and_negation_do_not_flag_code_spans() {
        let ctx = first_ctx();
        let notes = lint("correggi `DROP TABLE` e verifica con cargo test", &ctx);
        assert!(!notes.iter().any(|n| n.rule == RuleId::OperazioneRischiosa));
        let fenced = "correggi questo:\n```\nIMPORTANTE NON usare MAI\n```\nverifica con cargo test";
        let notes = lint(fenced, &ctx);
        for rule in [RuleId::Enfasi, RuleId::Negazioni, RuleId::OperazioneRischiosa] {
            assert!(!notes.iter().any(|n| n.rule == rule), "nota {rule:?} in un blocco di codice");
        }
    }

    #[test]
    fn emphasis_matches_capitals_and_double_bang() {
        let ctx = first_ctx();
        let notes = lint("fai questo adesso!!", &ctx);
        let e = notes.iter().find(|n| n.rule == RuleId::Enfasi).unwrap();
        assert_eq!(e.range, 17..19);
        let notes = lint("MAI e poi sempre", &ctx);
        assert!(notes.iter().any(|n| n.rule == RuleId::Enfasi));
        let notes = lint("non usare le liste", &ctx);
        assert!(notes.iter().any(|n| n.rule == RuleId::Negazioni));
        assert!(!notes.iter().any(|n| n.rule == RuleId::Enfasi));
    }

    #[test]
    fn risky_operation_needs_no_scope_in_the_same_sentence() {
        let ctx = first_ctx();
        assert!(rules("fai un rebase e poi push", &ctx).contains(&RuleId::OperazioneRischiosa));
        assert!(!rules("fai un rebase e poi push solo sul branch di prova", &ctx).contains(&RuleId::OperazioneRischiosa));
    }

    #[test]
    fn sparse_requests_are_counted_per_paragraph() {
        let ctx = first_ctx();
        let same = "aggiungi il file, correggi il test e aggiorna il doc";
        let notes = lint(same, &ctx);
        let n = notes.iter().find(|n| n.rule == RuleId::RichiesteSparse).unwrap();
        assert_eq!(&same[n.range.clone()], "aggiungi il file, correggi il test e aggiorna");
        let split = "aggiungi il file\n\ncorreggi il test\n\naggiorna il doc";
        assert!(!rules(split, &ctx).contains(&RuleId::RichiesteSparse));
    }

    #[test]
    fn requests_already_in_a_list_are_not_sparse() {
        let ctx = first_ctx();
        let sparse = |t: &str| rules(t, &ctx).contains(&RuleId::RichiesteSparse);
        let numbered = "1. Correggi src/cart.ts: il totale deve includere lo sconto.\n2. Aggiorna src/orders.ts con la nuova firma.\n3. Aggiungi un test in tests/cart.test.ts e controlla che npm test passi.";
        assert!(!sparse(numbered));
        assert!(!sparse("- aggiungi il file\n- correggi il test\n- aggiorna il doc"));
        assert!(!sparse("* aggiungi il file\r\n* correggi il test\r\n* aggiorna il doc"));
        assert!(!sparse("- [ ] aggiungi il file\n- [x] correggi il test\n- [ ] aggiorna il doc"));
        assert!(!sparse("1) aggiungi il file\n  e correggi il test\n2) aggiorna il doc\n  poi scrivi la nota"));
        assert!(!sparse("Fai queste cose:\n- correggi il test\n- aggiorna il doc\nPoi scrivi una nota."));
    }

    #[test]
    fn sparse_requests_inside_one_item_or_prose_are_still_flagged() {
        let ctx = first_ctx();
        let item = "- leggi il file\n- aggiungi il file, correggi il test e aggiorna il doc";
        let notes = lint(item, &ctx);
        let n = notes.iter().find(|n| n.rule == RuleId::RichiesteSparse).unwrap();
        assert_eq!(&item[n.range.clone()], "aggiungi il file, correggi il test e aggiorna");
        let prose = "Correggi il totale, aggiorna la firma, aggiungi un test e controlla che passi.";
        assert!(rules(prose, &ctx).contains(&RuleId::RichiesteSparse));
        let continued = "1. aggiungi il file\n   correggi il test\n   aggiorna il doc";
        assert!(rules(continued, &ctx).contains(&RuleId::RichiesteSparse));
    }

    #[test]
    fn indentation_is_not_a_blank_line() {
        assert!(!has_blank_line("il file\n   "));
        assert!(!has_blank_line("il file\r\n\t"));
        assert!(has_blank_line("il file\n\n   "));
        assert!(has_blank_line("il file\r\n  \r\n"));
        let ctx = first_ctx();
        assert!(rules("aggiungi il file\n  correggi il test\n  aggiorna il doc", &ctx).contains(&RuleId::RichiesteSparse));
        assert!(!rules("aggiungi il file\n  \n  correggi il test\n\n  aggiorna il doc", &ctx).contains(&RuleId::RichiesteSparse));
    }

    #[test]
    fn undelimited_material_and_question_before_long_block() {
        let ctx = first_ctx();
        let block = (1..=12).map(|i| format!("linea {i}: valore = {i}")).collect::<Vec<_>>().join("\n");
        let notes = lint(&block, &ctx);
        let n = notes.iter().find(|n| n.rule == RuleId::MaterialeNonDelimitato).unwrap();
        assert_eq!(n.range.start, 0);
        assert_eq!(n.range.end, block.len());
        let fenced = format!("```\n{block}\n```\nspiega questo errore");
        assert!(!rules(&fenced, &ctx).contains(&RuleId::MaterialeNonDelimitato));
        let question = format!("Che cosa significa questo errore?\n{block}");
        let notes = lint(&question, &ctx);
        assert!(notes.iter().any(|n| n.rule == RuleId::MaterialeNonDelimitato));
    }

    #[test]
    fn contradiction_between_always_and_never_on_same_term() {
        let ctx = first_ctx();
        let text = "sempre test prima, mai test dopo";
        let notes = lint(text, &ctx);
        let n = notes.iter().find(|n| n.rule == RuleId::ContraddizioniRipetizioni).unwrap();
        assert_eq!(n.range.start, 0);
        assert_eq!(&text[n.range.clone()], "sempre test prima, mai test");
        assert!(!rules("sempre con i test", &ctx).contains(&RuleId::ContraddizioniRipetizioni));
        assert!(rules("always test, never test", &ctx).contains(&RuleId::ContraddizioniRipetizioni));
    }

    #[test]
    fn notes_are_localized() {
        let ctx = Context { first_prompt: true, lang: Lang::En, ..Context::new() };
        let notes = lint("sistemalo", &ctx);
        assert_eq!(notes[0].title, "Unresolved references");
        assert!(notes[0].message.contains("The reference points"));
        assert_eq!(Severity::High.label(Lang::It), "alta");
        assert_eq!(Severity::High.label(Lang::En), "high");
    }

    #[test]
    fn multiple_notes_are_sorted_by_position() {
        let ctx = first_ctx();
        let text = "MAI usare MAI questo";
        let notes = lint(text, &ctx);
        let starts: Vec<usize> = notes.iter().map(|n| n.range.start).collect();
        let mut sorted = starts.clone();
        sorted.sort();
        assert_eq!(starts, sorted);
        // «MAI» è sia enfasi sia negazione: due note distinte sullo stesso intervallo,
        // ognuna con la sua regola.
        let same: Vec<_> = notes.iter().filter(|n| n.range == (0..3)).collect();
        assert_eq!(same.len(), 2);
        assert_ne!(same[0].rule, same[1].rule);
    }
}
