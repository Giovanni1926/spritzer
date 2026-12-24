//! Parole grammaticali e formule: articoli, negazioni, verbi che reggono una richiesta, congiunzioni
//! di condizione, ambienti, titoli.

use std::collections::HashMap;
use std::sync::OnceLock;

use crate::entity::i18n::Lang;

use super::super::{ConditionKind, lexicon};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in super::super) enum Class {
    /// Nome, verbo, aggettivo, codice o numero.
    Content,
    Punct,
    Det,
    /// `nessuna dipendenza`, `no dependencies`.
    NoDet,
    /// `questo`, `this`: articolo o pronome secondo quello che segue.
    Demo,
    /// `tutto`, `nulla`, `everything` da soli.
    All,
    Di,
    Possessive,
    Prep,
    And,
    Or,
    But,
    Then,
    Neg,
    Never,
    Always,
    Only,
    May,
    Adverb,
    Aux,
    Rel,
    Ask,
    /// `lo`, `la`, `le`: pronome davanti a un verbo, articolo davanti a un nome.
    Clitic,
    /// `it`, `them`.
    Object,
    /// `io`, `we`.
    Subject,
}

pub(super) const WORDS_IT: &[(Class, &str)] = &[
    (
        Class::Det,
        "il i gli un uno una un' mio mia miei mie tuo tua tuoi tue suo sua suoi sue nostro nostra nostri nostre ogni \
         qualsiasi qualunque alcun alcuno alcuna alcun' alcuni alcune ciascun ciascuna qualche tutti tutte tutta tutt' \
         entrambi entrambe vari varie altri altre altra",
    ),
    (Class::Clitic, "lo la le l' li mi ti si ci vi ne"),
    (Class::Demo, "questo questa questi queste quest' quello quella quelli quelle quel quei quegli quell' ciò"),
    (Class::NoDet, "nessun nessuno nessuna nessun' zero niente nient'"),
    (Class::All, "tutto nulla altro"),
    (Class::Di, "di d' del dello della dell' dei degli delle"),
    (
        Class::Prep,
        "a ad al allo alla all' ai agli alle da dal dallo dalla dall' dai dagli dalle in nel nello nella nell' nei \
         negli nelle con col coi su sul sullo sulla sull' sui sugli sulle per tra fra sotto sopra dentro presso \
         verso entro oltre attraverso tramite mediante contro riguardo durante senza secondo fino fuori",
    ),
    (Class::And, "e ed nonché"),
    (Class::Or, "o od oppure né ovvero"),
    (Class::But, "ma però bensì tuttavia"),
    (Class::Then, "poi quindi dunque allora dopodiché infine inoltre successivamente"),
    (Class::Neg, "non"),
    (Class::Never, "mai"),
    (Class::Always, "sempre assolutamente tassativamente obbligatoriamente necessariamente rigorosamente"),
    (Class::Only, "solo soltanto solamente esclusivamente unicamente"),
    (Class::May, "eventualmente opzionalmente liberamente magari pure facoltativamente"),
    (
        Class::Adverb,
        "anche ancora già adesso ora subito molto poco troppo più meno bene male così insieme qui qua lì là davvero \
         proprio almeno circa quasi prima dopo invece cioè ecco ok sì no grazie ciao neanche nemmeno neppure po' poter \
         dover voler",
    ),
    (
        Class::Aux,
        "è sono sei siamo siete era erano sarà saranno sarebbe sarebbero sia siano essere essendo ha ho hai abbiamo \
         avete hanno aveva avevano avrà abbia abbiano avere aver viene vengono veniva venga vengano venire va vanno \
         vada vadano andrebbe andrebbero sta stanno sto stai stiamo c'",
    ),
    (Class::Rel, "che cui"),
    (Class::Ask, "come dove cosa cos' quale quali qual quanto quanti quanta quante chi perché com' dov' quando"),
    (Class::Subject, "io tu noi voi loro lui lei essi esse me te"),
];

pub(super) const WORDS_EN: &[(Class, &str)] = &[
    (
        Class::Det,
        "the a an my your our their his her its every each all any some both several many few another other more most",
    ),
    (Class::Demo, "this that these those"),
    (Class::NoDet, "no zero"),
    (Class::All, "everything anything nothing something else none"),
    (Class::Di, "of"),
    (Class::Possessive, "'s"),
    (
        Class::Prep,
        "to in on at by for from with into onto within inside under over through via as about between against during \
         without per like than toward towards across around up down off out",
    ),
    (Class::And, "and plus"),
    (Class::Or, "or nor neither either"),
    (Class::But, "but however yet"),
    (Class::Then, "then so also next finally afterwards additionally"),
    (
        Class::Neg,
        "not don't doesn't didn't isn't aren't wasn't weren't can't cannot won't shouldn't mustn't needn't haven't \
         hasn't hadn't couldn't wouldn't",
    ),
    (Class::Never, "never"),
    (Class::Always, "always absolutely strictly"),
    (Class::Only, "only solely exclusively"),
    (Class::May, "optionally possibly freely maybe perhaps"),
    (
        Class::Adverb,
        "please just now first again still already here there too very really actually simply directly together \
         instead ok okay yes thanks well even currently longer anymore ever myself yourself itself themselves \
         ourselves",
    ),
    (Class::Aux, "is are was were am be been being has have had do does did will would 're 've 'll 'd 'm"),
    (Class::Rel, "which who whom whose"),
    (Class::Ask, "what how why where whether when"),
    (Class::Object, "it them"),
    (Class::Subject, "i we you they he she me us"),
];

pub(super) fn class_table(lang: Lang) -> &'static HashMap<&'static str, Class> {
    static TABLES: OnceLock<[HashMap<&'static str, Class>; 2]> = OnceLock::new();
    let read = |lists: &'static [(Class, &'static str)]| {
        lists.iter().flat_map(|(class, list)| list.split_whitespace().map(|w| (w, *class))).collect()
    };
    &TABLES.get_or_init(|| [read(WORDS_IT), read(WORDS_EN)])[usize::from(lang == Lang::En)]
}

pub(in super::super) fn other(lang: Lang) -> Lang {
    if lang == Lang::It { Lang::En } else { Lang::It }
}

/// Classe di una parola: nella lingua della frase, poi nell'altra se qui non è un'altra parola.
pub(super) fn class_of(word: &str, lang: Lang) -> Class {
    if let Some(class) = class_table(lang).get(word) {
        return *class;
    }
    // Parole di una lingua che nell'altra sono nomi comuni (`AI`, `so`, `per`).
    let clash = matches!(word, "ai" | "al" | "con" | "da" | "la" | "le" | "ne" | "su" | "sei" | "era");
    if let Some(class) = class_table(other(lang)).get(word)
        && !(lang == Lang::It && lexicon::knows_italian(word))
        && !(lang == Lang::En && clash)
    {
        return *class;
    }
    let adverb = word.strip_suffix("mente").is_some_and(|w| w.len() > 3)
        || (lang == Lang::En
            && word.len() > 5
            && word.ends_with("ly")
            && !matches!(word, "family" | "assembly" | "anomaly"));
    if adverb && lexicon::english_verb(word).is_none() { Class::Adverb } else { Class::Content }
}

/// Cosa fa alla richiesta la formula che la introduce.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Gov {
    Must,
    Should,
    May,
    Ban,
    /// `non serve`, `no need to`: si può fare a meno.
    Weak,
    /// `assicurati che`, `I want you to`: conta quello che segue.
    Wrap,
    WrapMust,
    /// `can you`: una richiesta anche con il punto interrogativo.
    Polite,
    /// `tieni presente che`, `note that`: quello che segue è un fatto.
    Tell,
}

pub(super) const GOVERNORS_IT: &[(Gov, &str)] = &[
    (
        Gov::Must,
        "devi|dovete|deve|devono|dovrai|dovrà|dovranno|dobbiamo|bisogna|occorre|è necessario|è obbligatorio|\
         è obbligatoria|è fondamentale|è importante|è indispensabile|è essenziale|obbligatorio|obbligatoria|\
         ci vuole|ci vogliono",
    ),
    (Gov::Should, "dovresti|dovrebbe|dovrebbero|dovreste|dovremmo|è meglio|è preferibile|meglio|conviene"),
    (
        Gov::May,
        "puoi|potete|può|possono|potresti|potrebbe|potrebbero|è possibile|è consentito|è permesso|è ammesso|\
         consentito|fai quello che vuoi con|fai come vuoi con|fai ciò che vuoi con|sei libero di|sentiti libero di|\
         va bene|è ok|non esitare a",
    ),
    (
        Gov::Ban,
        "vietato|è vietato|vietata|vietati|vietate|proibito|è proibito|proibita|proibiti|proibite|divieto di|guai a|\
         evita di|evita|evitate di|evitate|evitare di|evitare|evitando di|evitando|smetti di|smettila di|\
         in nessun caso|per nessun motivo|per nessuna ragione|da non|non è consentito|non è permesso|non è ammesso|\
         non sono ammessi|non sono ammesse|non sono consentiti|non sono consentite|non provare a",
    ),
    (
        Gov::Weak,
        "non serve|non servono|non occorre|non occorrono|non è necessario|non è obbligatorio|non è richiesto|\
         non richiede|non richiedono|non necessita di|non necessitano di|non ha bisogno di|non hanno bisogno di|\
         non vogliono|non mi serve|non mi servono|non ci vuole|non ci vogliono|non c' è bisogno di|\
         non c' è bisogno che|non devi per forza|non devi necessariamente|non hai bisogno di|non preoccuparti di|\
         è inutile|inutile",
    ),
    (Gov::WrapMust, "non dimenticare di|non dimenticarti di|non scordare di|non scordarti di"),
    (
        Gov::Wrap,
        "fai attenzione a|fa attenzione a|fate attenzione a|presta attenzione a|stai attento a|attento a|attenzione a|\
         assicurati di|assicurati che|assicurarsi di|assicurarsi che|accertati di|accertati che|ricorda di|\
         ricordati di|fai in modo che|fai in modo di|fa in modo che|fare in modo che|fare in modo di|cerca di|prova a|\
         tenta di|vorrei che tu|vorrei che|vorrei|voglio che tu|voglio che|voglio|mi serve che|mi serve|mi servono|\
         mi servirebbe|mi servirebbero|serve|servono|servirebbe|servirebbero|ho bisogno che|ho bisogno di|\
         abbiamo bisogno di|mi piacerebbe che|mi piacerebbe|sarebbe bello che|sarebbe bello|sarebbe utile|\
         ti chiedo di|ti chiederei di|ti prego di|vi prego di|si prega di|vai a|procedi a|\
         inizia a|comincia a|continua a|limitati a",
    ),
    (
        Gov::Tell,
        "tieni presente che|tieni conto che|considera che|nota che|ricorda che|sappi che|supponi che|assumi che|\
         fai finta che|fai conto che|vedo che|credo che|penso che|sembra che|pare che",
    ),
    (Gov::Polite, "riesci a|riusciresti a|mi puoi|mi potresti"),
];

pub(super) const GOVERNORS_EN: &[(Gov, &str)] = &[
    (
        Gov::Must,
        "you must|must|we must|you have to|have to|has to|you need to|need to|needs to|you shall|shall|is required to|\
         are required to|it is required to|it 's required to|it is important to|it 's important to|\
         it is important that|it 's important that|it is essential to|it is essential that",
    ),
    (Gov::Should, "you should|should|we should|ought to|you 'd better"),
    (
        Gov::May,
        "do whatever you want with|do what you want with|you can|you may|you could|you might|can|may|might|could|\
         feel free to|free to|you 're free to|you are free to|is allowed to|are allowed to|allowed to|\
         you 're allowed to|you are allowed to|it 's ok to|it 's okay to|it 's fine to|it is ok to|it is fine to|\
         ok to|okay to|don't hesitate to|do not hesitate to",
    ),
    (
        Gov::Ban,
        "cannot|can't|can not|you cannot|you can't|mustn't|must not|you must not|you mustn't|shouldn't|should not|\
         you should not|you shouldn't|may not|you may not|not allowed to|is not allowed to|are not allowed to|\
         you are not allowed to|you 're not allowed to|aren't allowed to|isn't allowed to|forbidden to|\
         it is forbidden to|it 's forbidden to|forbidden|prohibited|banned|refrain from|avoid|avoiding|stop|\
         i don't want you to|i don't want to|i don't want|i do not want you to|i do not want|we don't want|\
         under no circumstances",
    ),
    (
        Gov::Weak,
        "don't need to|do not need to|doesn't need to|does not need to|don't have to|do not have to|\
         you don't need to|you don't have to|you do not need to|you do not have to|no need to|there 's no need to|\
         there is no need to|needn't|you needn't|not necessary to|it is not necessary to|it 's not necessary to|\
         not required to|don't worry about|do not worry about|don't bother with|don't bother|\
         don't need|doesn't need|do not need|does not need|you don't need|you do not need|we don't need|\
         i don't need|don't require|doesn't require|do not require|does not require|need no|needs no|no need for|\
         there 's no need for|there is no need for",
    ),
    (Gov::WrapMust, "don't forget to|do not forget to|never forget to"),
    (
        Gov::Wrap,
        "be careful|take care to|make sure to|make sure that|make sure you|make sure|be sure to|ensure that|ensure|\
         remember to|try to|i want you to|i want to|i want|i 'd like you to|i 'd like to|i 'd like|\
         i would like you to|i would like to|i would like|i need you to|i need to|i need|we need to|we want to|\
         let 's|lets|go ahead and|help me to|help me|continue to|it would be nice to|it would be great to|\
         would be nice to|i ask you to|we need|we want|i 'd love",
    ),
    (
        Gov::Tell,
        "note that|keep in mind that|keep in mind|remember that|bear in mind that|assume that|assume|suppose that|\
         suppose|it seems that|it looks like|i think that|i think|i see that",
    ),
    (Gov::Polite, "can you|could you|would you|will you|you will|you 'll"),
];

/// Cosa introduce una condizione, un tempo, un'eccezione; `None` per cause e concessioni, che non
/// limitano la richiesta. Il terzo valore dice se segue un verbo coniugato.
pub(super) type Mark = (Option<ConditionKind>, bool);

pub(super) const MARKS: &[(Option<ConditionKind>, bool, &str)] = &[
    (Some(ConditionKind::Otherwise), false, "altrimenti|in caso contrario|sennò|se no|otherwise|or else|else"),
    (
        Some(ConditionKind::If),
        true,
        "se|solo se|soltanto se|quando|solo quando|qualora|nel caso in cui|nel caso|ogni volta che|purché|\
         a condizione che|a patto che|mentre|finché|fintanto che|if|only if|when|only when|whenever|in case|\
         as long as|provided that|while",
    ),
    (Some(ConditionKind::If), false, "in caso di|nel caso di|in case of|in the event of"),
    (
        Some(ConditionKind::Before),
        true,
        "finché non|finche non|fino a quando non|fino a che non|fin quando non|fino a quando|prima che|until|till",
    ),
    (
        Some(ConditionKind::Before),
        false,
        "prima di|prima del|prima dello|prima della|prima dell'|prima dei|prima degli|prima delle|before|prior to",
    ),
    (Some(ConditionKind::After), true, "una volta che|dopo che|non appena|appena|as soon as"),
    (
        Some(ConditionKind::After),
        false,
        "una volta|dopo aver|dopo avere|dopo essere|dopo|after|once|alla fine|al termine|at the end",
    ),
    (Some(ConditionKind::Except), true, "a meno che non|a meno che|salvo che|tranne che|unless"),
    (
        Some(ConditionKind::Except),
        false,
        "tranne|eccetto|fuorché|salvo|a parte|a meno di|ad eccezione di|ad eccezione del|ad eccezione della|\
         ad eccezione dei|ad eccezione delle|ad eccezione degli|ad eccezione dell'|a eccezione di|\
         con l' eccezione di|fuori da|fuori dal|fuori dalla|al di fuori di|al di fuori del|al di fuori della|\
         outside of|outside|senza|without|fatta eccezione per|all' infuori di|esclusi|escluse|escluso|esclusa|\
         except for|except|apart from|aside from|other than|excluding|with the exception of",
    ),
    (
        None,
        true,
        "anche se|anche quando|come se|perché|poiché|siccome|dato che|visto che|in quanto|in modo che|così che|\
         affinché|nonostante|sebbene|benché|even if|even though|as if|because|since|so that|although|though|\
         except that",
    ),
    (
        None,
        false,
        "invece di|invece del|invece della|invece dei|invece delle|invece degli|anziché|al posto di|al posto del|\
         al posto dello|al posto dell'|al posto della|al posto dei|al posto degli|al posto delle|invece dell'|\
         invece dello|in sostituzione di|in sostituzione del|in sostituzione della|piuttosto che|instead of|\
         rather than|in place of",
    ),
];

pub(super) type Phrases<T> = HashMap<&'static str, Vec<(Vec<&'static str>, T)>>;

/// Formule per prima parola, dalla più lunga.
pub(super) fn phrases<T: Copy>(lists: impl IntoIterator<Item = (T, &'static str)>) -> Phrases<T> {
    let mut out: Phrases<T> = HashMap::new();
    for (value, list) in lists {
        for phrase in list.split('|') {
            let words: Vec<&str> = phrase.split_whitespace().collect();
            out.entry(words[0]).or_default().push((words, value));
        }
    }
    out.values_mut().for_each(|v| v.sort_by_key(|(w, _)| std::cmp::Reverse(w.len())));
    out
}

pub(super) fn governors(lang: Lang) -> &'static Phrases<Gov> {
    static TABLES: OnceLock<[Phrases<Gov>; 2]> = OnceLock::new();
    let tables = TABLES.get_or_init(|| [phrases(GOVERNORS_IT.iter().copied()), phrases(GOVERNORS_EN.iter().copied())]);
    &tables[usize::from(lang == Lang::En)]
}

pub(super) fn marks() -> &'static Phrases<Mark> {
    static TABLE: OnceLock<Phrases<Mark>> = OnceLock::new();
    TABLE.get_or_init(|| phrases(MARKS.iter().map(|(kind, finite, list)| ((*kind, *finite), *list))))
}

/// Ambienti in forma stabile. Le parole senza preposizione valgono solo come titolo (`Staging:`).
pub(super) const ENVIRONMENTS: &[(&str, &str)] = &[
    (
        "local",
        "in locale|in local|in sviluppo|in dev|in debug|in development|in ambiente di sviluppo|in ambiente locale|\
         nell' ambiente di sviluppo|localmente|locally|su localhost|on localhost|in localhost|su dev|on dev|\
         in the dev environment|in the development environment|in the local environment|sulla mia macchina|\
         on my machine",
    ),
    (
        "ci",
        "in ci|nella ci|sulla ci|su ci|on ci|in the ci|in pipeline|nella pipeline|in the pipeline|in the ci pipeline|\
         nella pipeline di ci|nella pipeline ci",
    ),
    (
        "test",
        "nei test|in test|negli unit test|in ambiente di test|nell' ambiente di test|nella suite di test|in tests|\
         in the tests|in unit tests|in the test suite|in the test environment",
    ),
    (
        "staging",
        "in staging|su staging|on staging|to staging|into staging|in collaudo|in ambiente di staging|\
         nell' ambiente di staging|in ambiente di collaudo|in preproduzione|in pre-produzione|in preprod|\
         in the staging environment",
    ),
    ("preview", "in preview|on preview|to preview|nella preview|nelle preview|in anteprima|in the preview environment"),
    (
        "production",
        "in produzione|in prod|in production|su produzione|su prod|on production|on prod|to production|to prod|\
         into production|in live|sul server live|sui server live|nell' ambiente di produzione|\
         in ambiente di produzione|in the production environment",
    ),
];

pub(super) const ENVIRONMENT_TITLES: &[(&str, &str)] = &[
    ("local", "locale|in locale|sviluppo|dev|development|local"),
    ("ci", "ci|pipeline"),
    ("staging", "staging|collaudo|preprod"),
    ("preview", "preview|anteprima"),
    ("production", "produzione|prod|production"),
];

pub(super) fn environments() -> &'static Phrases<&'static str> {
    static TABLE: OnceLock<Phrases<&'static str>> = OnceLock::new();
    TABLE.get_or_init(|| phrases(ENVIRONMENTS.iter().copied()))
}

/// Ambiente detto con il solo nome, dopo un altro: `in dev, staging e produzione`.
pub(super) fn bare_environment(word: &str) -> Option<&'static str> {
    Some(match word {
        "locale" | "local" | "dev" | "sviluppo" | "development" => "local",
        "ci" => "ci",
        "staging" | "collaudo" | "preprod" => "staging",
        "preview" | "anteprima" => "preview",
        "produzione" | "production" | "prod" => "production",
        _ => return None,
    })
}

/// Titoli che danno il loro peso a quello che introducono.
pub(super) const BAN_TITLES: &str = "vietato|vietati|divieti|proibito|fuori ambito|fuori scope|fuori dallo scope|\
     out of scope|non-goals|non goals|non-goal|non obiettivi|don't|don'ts|dont|do not|avoid|never|forbidden|\
     not allowed|da evitare|evitare|evita|cosa evitare|cosa non fare|cose da non fare|da non fare|non fare|\
     what not to do|mai";
pub(super) const MAY_TITLES: &str =
    "consentito|permesso|opzionale|opzionali|facoltativo|nice to have|nice-to-have|optional|allowed|bonus|puoi";
pub(super) const MUST_TITLES: &str =
    "obbligatorio|obbligatori|obblighi|must|must have|must-have|required|mandatory|sempre|always|devi";
/// Titoli sotto cui una frase senza verbo descrive, non chiede.
pub(super) const CONTEXT_TITLES: &str = "contesto|problema|situazione|background|context|problem|issue|errore|error|\
     bug|stack|stato attuale|comportamento attuale|current behavior|current behaviour|current state|descrizione|\
     description|esempio|esempi|example|examples|steps to reproduce|passi per riprodurre|ambiente|environment|note|\
     nota|notes";

pub(super) fn listed(list: &str, title: &str) -> bool {
    list.split('|').any(|t| t == title)
}
