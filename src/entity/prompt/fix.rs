//! Suggerimenti applicabili alle note del lint del prompt (#189).
//!
//! Il lint (`lint.rs`) produce [`Note`](super::lint::Note) con regola e intervallo di byte nel
//! testo. Qui stanno le **correzioni meccaniche** per le regole che si possono riscrivere senza
//! chiedere niente a un modello: verbi vaghi, enfasi, requisiti attenuati, formule a vuoto e
//! talune negazioni (solo quelle con un imperativo positivo diretto). Le altre regole non hanno
//! suggerimento: la finestra non mostra «Applica».
//!
//! Tutto è puro e indipendente dalla UI: [`suggest`] calcola la sostituzione per un intervallo
//! nel testo, [`History`] la applica e ricorda le modifiche per annullarle in ordine (Ctrl+Z).
//! Le sostituzioni seguono la lingua del testo (italiano e inglese) e i riassunti la lingua
//! dell'interfaccia ([`Lang`]).

use crate::entity::i18n::Lang;
use std::ops::Range;

/// Le regole del lint con una correzione meccanica.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Mechanical {
    VerbiVaghi,
    Enfasi,
    RequisitiAttenuati,
    Negazioni,
    FormuleAVuoto,
}

impl Mechanical {
    /// Tutte le regole meccaniche.
    pub const ALL: [Mechanical; 5] = [
        Mechanical::VerbiVaghi,
        Mechanical::Enfasi,
        Mechanical::RequisitiAttenuati,
        Mechanical::Negazioni,
        Mechanical::FormuleAVuoto,
    ];

    /// Identificatore stabile: lo stesso di `lint::RuleId::id` (`layout.json`).
    pub const fn id(self) -> &'static str {
        match self {
            Mechanical::VerbiVaghi => "verbi_vaghi",
            Mechanical::Enfasi => "enfasi",
            Mechanical::RequisitiAttenuati => "requisiti_attenuati",
            Mechanical::Negazioni => "negazioni",
            Mechanical::FormuleAVuoto => "formule_a_vuoto",
        }
    }

    /// Regola meccanica a partire dall'identificatore del lint; `None` per le regole che non
    /// hanno una correzione meccanica (o per un identificatore sconosciuto).
    pub fn from_id(id: &str) -> Option<Mechanical> {
        Mechanical::ALL.into_iter().find(|r| r.id() == id)
    }
}

/// Etichetta del pulsante «Applica» nella lingua dell'interfaccia.
pub fn apply_label(lang: Lang) -> &'static str {
    match lang {
        Lang::It => "Applica",
        Lang::En => "Apply",
    }
}

/// Una correzione meccanica proposta per un intervallo del testo.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Suggestion {
    pub rule: Mechanical,
    /// Intervallo di byte nel testo originale (estremo iniziale incluso, finale escluso).
    pub range: Range<usize>,
    /// Testo che deve ancora trovarsi in `range` perché il suggerimento sia applicabile.
    pub source: String,
    /// Testo che sostituisce `range` (anche vuoto, quando la formula va tolta).
    pub replacement: String,
    /// Riassunto per l'utente, nella lingua dell'interfaccia.
    pub summary: String,
}

/// Una modifica applicata, con l'intervallo nel testo risultante e il testo tolto/inserito.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub rule: Mechanical,
    /// Intervallo del testo inserito nel testo **dopo** l'applicazione.
    pub range: Range<usize>,
    pub removed: String,
    pub inserted: String,
}

/// Cronologia delle correzioni applicate: annulla l'ultima con [`History::undo`] (Ctrl+Z).
#[derive(Clone, Debug, Default)]
pub struct History {
    changes: Vec<Change>,
}

impl History {
    pub fn new() -> Self {
        Self::default()
    }

    /// Applica un suggerimento se l'intervallo è ancora valido nel testo corrente e contiene
    /// ancora il testo per cui era stato calcolato.
    pub fn apply(&mut self, text: &mut String, suggestion: &Suggestion) -> Option<Change> {
        if !valid_range(text, &suggestion.range)
            || text.get(suggestion.range.clone()) != Some(suggestion.source.as_str())
        {
            return None;
        }
        let removed = text[suggestion.range.clone()].to_string();
        text.replace_range(suggestion.range.clone(), &suggestion.replacement);
        let range = suggestion.range.start..suggestion.range.start + suggestion.replacement.len();
        let change = Change {
            rule: suggestion.rule,
            range,
            removed,
            inserted: suggestion.replacement.clone(),
        };
        self.changes.push(change.clone());
        Some(change)
    }

    /// Calcola e applica la correzione meccanica per la regola e l'intervallo dati.
    pub fn apply_rule(
        &mut self,
        text: &mut String,
        rule_id: &str,
        range: Range<usize>,
        lang: Lang,
    ) -> Option<Change> {
        let suggestion = suggest(rule_id, text, range, lang)?;
        self.apply(text, &suggestion)
    }

    /// Annulla l'ultima applicazione; restituisce la modifica inversa (l'intervallo è quello
    /// del testo ripristinato). Se il testo nell'intervallo è stato cambiato a mano dopo
    /// l'applicazione, non tocca niente e restituisce `None`.
    pub fn undo(&mut self, text: &mut String) -> Option<Change> {
        let last = self.changes.last()?;
        if text.get(last.range.clone()) != Some(last.inserted.as_str()) {
            return None;
        }
        text.replace_range(last.range.clone(), &last.removed);
        let range = last.range.start..last.range.start + last.removed.len();
        let change = self.changes.pop().unwrap();
        Some(Change {
            rule: change.rule,
            range,
            removed: change.inserted,
            inserted: change.removed,
        })
    }

    pub fn can_undo(&self) -> bool {
        !self.changes.is_empty()
    }

    pub fn len(&self) -> usize {
        self.changes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.changes.is_empty()
    }

    pub fn clear(&mut self) {
        self.changes.clear();
    }
}

fn valid_range(text: &str, range: &Range<usize>) -> bool {
    range.start < range.end
        && range.end <= text.len()
        && text.is_char_boundary(range.start)
        && text.is_char_boundary(range.end)
}

/// Calcola la correzione meccanica per un intervallo del testo, se la regola ne ha una.
///
/// `rule_id` è l'identificatore stabile della regola (`lint::RuleId::id`). Restituisce `None`
/// per le regole senza correzione meccanica, per intervalli non validi o non allineati ai
/// confini UTF-8.
pub fn suggest(
    rule_id: &str,
    text: &str,
    range: Range<usize>,
    lang: Lang,
) -> Option<Suggestion> {
    let rule = Mechanical::from_id(rule_id)?;
    if range.start >= range.end || range.end > text.len() {
        return None;
    }
    if !text.is_char_boundary(range.start) || !text.is_char_boundary(range.end) {
        return None;
    }
    let original = text[range.clone()].to_string();
    let key = normalize_key(&original);

    let (range, replacement) = match rule {
        Mechanical::VerbiVaghi => {
            let mapped = vague_replacement(&key)?;
            (range, match_case(&original, mapped))
        }
        Mechanical::Enfasi => {
            let fixed = if original.chars().all(|c| c == '!') {
                "!".to_string()
            } else if original.chars().any(|c| c.is_uppercase())
                && !original.chars().any(|c| c.is_lowercase())
            {
                original.chars().flat_map(char::to_lowercase).collect()
            } else {
                return None;
            };
            (range, fixed)
        }
        Mechanical::RequisitiAttenuati => {
            if !is_softened(&key) {
                return None;
            }
            remove_span(text, &range)
        }
        Mechanical::FormuleAVuoto => {
            if !is_empty_phrase(&key) {
                return None;
            }
            remove_span(text, &range)
        }
        Mechanical::Negazioni => {
            let positive = positive_negation(&key)?;
            (range, match_case(&original, positive))
        }
    };
    let source = text[range.clone()].to_string();

    let summary = match (lang, rule) {
        (Lang::It, Mechanical::VerbiVaghi) => {
            format!("Sostituisci «{original}» con «{replacement}»")
        }
        (Lang::En, Mechanical::VerbiVaghi) => {
            format!("Replace “{original}” with “{replacement}”")
        }
        (Lang::It, Mechanical::Enfasi) => format!("Togli l'enfasi: «{replacement}»"),
        (Lang::En, Mechanical::Enfasi) => format!("Remove emphasis: “{replacement}”"),
        (Lang::It, Mechanical::RequisitiAttenuati) => format!("Togli «{original}»"),
        (Lang::En, Mechanical::RequisitiAttenuati) => format!("Remove “{original}”"),
        (Lang::It, Mechanical::Negazioni) => {
            format!("Usa la forma positiva: «{replacement}»")
        }
        (Lang::En, Mechanical::Negazioni) => {
            format!("Use the positive form: “{replacement}”")
        }
        (Lang::It, Mechanical::FormuleAVuoto) => format!("Togli «{original}»"),
        (Lang::En, Mechanical::FormuleAVuoto) => format!("Remove “{original}”"),
    };

    Some(Suggestion {
        rule,
        range,
        source,
        replacement,
        summary,
    })
}

fn normalize_key(s: &str) -> String {
    let lowered = s.to_lowercase().replace(['’', '‘'], "'");
    lowered.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn is_softened(key: &str) -> bool {
    matches!(
        key,
        "se possibile"
            | "prova a"
            | "prova pure"
            | "magari"
            | "se riesci"
            | "se puoi"
            | "if possible"
            | "try to"
            | "maybe"
            | "perhaps"
            | "if you can"
    )
}

fn is_empty_phrase(key: &str) -> bool {
    matches!(
        key,
        "pensa passo passo"
            | "pensa bene"
            | "sii accurato"
            | "sii preciso"
            | "ricontrolla"
            | "doppio controllo"
            | "rifai il controllo"
            | "think step by step"
            | "think carefully"
            | "be careful"
            | "be accurate"
            | "double-check"
            | "double check"
            | "recheck"
            | "make sure everything is correct"
    )
}

fn vague_replacement(key: &str) -> Option<&'static str> {
    Some(match key {
        "sistema" => "correggi",
        "sistemare" => "correggere",
        "sistemi" => "correggi",
        "sistemiamo" => "correggiamo",
        "migliora" => "rifinisci",
        "migliorare" => "rifinire",
        "migliori" => "rifinisci",
        "miglioriamo" => "rifiniamo",
        "ottimizza" => "rendi più efficiente",
        "ottimizzare" => "rendere più efficiente",
        "ottimizzi" => "rendi più efficiente",
        "dai un'occhiata" => "esamina",
        "date un'occhiata" => "esaminate",
        "fix" => "correct",
        "improve" => "refine",
        "optimize" | "optimise" => "tune",
        "look at" => "examine",
        "sort out" => "resolve",
        _ => return None,
    })
}

/// Solo le negazioni con un imperativo positivo diretto: «evita», «mai», «never», «avoid» e
/// «don't» da soli restano senza correzione meccanica.
fn positive_negation(key: &str) -> Option<&'static str> {
    Some(match key {
        "non usare" => "usa",
        "non utilizzare" => "utilizza",
        "non fare" => "fai",
        "non scrivere" => "scrivi",
        "non mettere" => "metti",
        "non aggiungere" => "aggiungi",
        "do not use" | "not use" | "don't use" => "use",
        _ => return None,
    })
}

fn match_case(original: &str, replacement: &str) -> String {
    let letters: Vec<char> = original.chars().filter(|c| c.is_alphabetic()).collect();
    if !letters.is_empty() && letters.iter().all(|c| c.is_uppercase()) {
        replacement.chars().flat_map(char::to_uppercase).collect()
    } else if original.chars().next().is_some_and(char::is_uppercase) {
        capitalize_first(replacement)
    } else {
        replacement.to_string()
    }
}

fn capitalize_first(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) => c.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

fn skip_spaces(text: &str, mut i: usize) -> usize {
    while let Some(c) = text[i..].chars().next() {
        if c == ' ' || c == '\t' {
            i += c.len_utf8();
        } else {
            break;
        }
    }
    i
}

fn strip_leading_conjunction(text: &str, mut q: usize) -> usize {
    let rest = &text[q..];
    for conj in ["e ", "ed ", "and ", "poi ", "then "] {
        if rest
            .get(..conj.len())
            .is_some_and(|s| s.eq_ignore_ascii_case(conj))
        {
            q = skip_spaces(text, q + conj.len());
            return q;
        }
    }
    q
}

fn strip_trailing_conjunction(text: &str, p: usize) -> usize {
    let mut end = p;
    for conj in [" e", " ed", " and", " poi", " then"] {
        if end >= conj.len()
            && text.get(end - conj.len()..end)
                .is_some_and(|s| s.eq_ignore_ascii_case(conj))
        {
            end -= conj.len();
            while let Some(c) = text[..end].chars().next_back() {
                if matches!(c, ' ' | '\t' | ',') {
                    end -= c.len_utf8();
                } else {
                    break;
                }
            }
            break;
        }
    }
    end
}

/// Toglie la formula `range` e ripulisce separatori, spazi e congiunzioni attorno, così
/// «se possibile, correggi» diventa «Correggi» e «correggi, se possibile, il bug» diventa
/// «correggi il bug». Restituisce l'intervallo effettivo da sostituire (può includere spazi,
/// punteggiatura adiacenti o la prima lettera da mettere in maiuscolo) e il testo nuovo.
fn remove_span(text: &str, range: &Range<usize>) -> (Range<usize>, String) {
    let before = &text[..range.start];
    let after = &text[range.end..];

    let mut p = before.trim_end_matches([' ', '\t']).len();
    let mut q = range.end + (after.len() - after.trim_start_matches([' ', '\t']).len());

    let left_sep = text[..p].ends_with([',', ';', ':']);
    let right_sep = text[q..].starts_with([',', ';', ':']);
    if left_sep && (right_sep || q == text.len()) {
        p -= 1;
    }
    if right_sep {
        q += 1;
        q = skip_spaces(text, q);
    }
    // «Fai una cosa. Pensa passo passo. Correggi.»: togliendo la frase resta un solo punto.
    if matches!(text[..p].chars().next_back(), Some('.' | '!' | '?'))
        && matches!(text[q..].chars().next(), Some('.' | '!' | '?'))
    {
        q += 1;
        q = skip_spaces(text, q);
    }

    if p == 0 {
        // Inizio di frase o di riga: togli la punteggiatura rimasta e la congiunzione iniziale.
        while text[q..].starts_with(['.', ',', ';', ':']) {
            q += 1;
            q = skip_spaces(text, q);
        }
        q = strip_leading_conjunction(text, q);
        if let Some(c) = text[q..].chars().next().filter(|c| c.is_alphabetic()) {
            let upper: String = c.to_uppercase().collect();
            let next_q = q + c.len_utf8();
            return (0..next_q, upper);
        }
        return (0..q, String::new());
    }

    if q == text.len() {
        let new_p = strip_trailing_conjunction(text, p);
        return (new_p..q, String::new());
    }

    let left_char = text[..p].chars().next_back();
    let right_char = text[q..].chars().next();
    let no_space = matches!(left_char, Some('\n' | '\r'))
        || matches!(right_char, Some('\n' | '\r' | '.' | ',' | ';' | ':' | '!' | '?' | ')'))
        || matches!(left_char, Some('('));
    let join = if no_space { "" } else { " " };
    (p..q, join.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn find_range(text: &str, needle: &str) -> Range<usize> {
        let start = text.find(needle).expect("testo presente");
        start..start + needle.len()
    }

    fn suggestion(rule: &str, text: &str, needle: &str, lang: Lang) -> Suggestion {
        let range = find_range(text, needle);
        suggest(rule, text, range, lang).expect("suggerimento presente")
    }

    #[test]
    fn mechanical_ids_match_lint_rule_ids() {
        let ids: Vec<&str> = Mechanical::ALL.iter().map(|r| r.id()).collect();
        assert_eq!(
            ids,
            vec![
                "verbi_vaghi",
                "enfasi",
                "requisiti_attenuati",
                "negazioni",
                "formule_a_vuoto"
            ]
        );
        for r in Mechanical::ALL {
            assert_eq!(Mechanical::from_id(r.id()), Some(r));
        }
        assert_eq!(Mechanical::from_id("verifica_assente"), None);
        assert_eq!(apply_label(Lang::It), "Applica");
        assert_eq!(apply_label(Lang::En), "Apply");
    }

    #[test]
    fn rules_without_mechanical_fix_have_no_suggestion() {
        let text = "correggi il bug di login";
        let range = find_range(text, "correggi");
        for id in [
            "verifica_assente",
            "forma_risposta_assente",
            "operazione_rischiosa",
            "riferimenti_non_risolti",
            "richieste_sparse",
            "materiale_non_delimitato",
            "contraddizioni_ripetizioni",
            "non_esiste",
        ] {
            assert_eq!(suggest(id, text, range.clone(), Lang::It), None, "regola {id}");
        }
    }

    #[test]
    fn vague_verbs_are_replaced_in_italian_and_english() {
        let it = "sistema il parser";
        let s = suggestion("verbi_vaghi", it, "sistema", Lang::It);
        assert_eq!(s.replacement, "correggi");
        assert_eq!(s.summary, "Sostituisci «sistema» con «correggi»");
        assert_eq!(s.range, 0..7);

        let it = "Dai un’occhiata al parser";
        let s = suggestion("verbi_vaghi", it, "Dai un’occhiata", Lang::It);
        assert_eq!(s.replacement, "Esamina");

        let en = "fix the parser";
        let s = suggestion("verbi_vaghi", en, "fix", Lang::En);
        assert_eq!(s.replacement, "correct");
        assert_eq!(s.summary, "Replace “fix” with “correct”");
    }

    #[test]
    fn emphasis_is_lowered_and_exclamations_reduced() {
        let text = "IMPORTANTE: fai presto!!";
        let word = suggestion("enfasi", text, "IMPORTANTE", Lang::It);
        assert_eq!(word.replacement, "importante");
        assert_eq!(word.summary, "Togli l'enfasi: «importante»");

        let marks = suggestion("enfasi", text, "!!", Lang::En);
        assert_eq!(marks.replacement, "!");
        assert_eq!(marks.summary, "Remove emphasis: “!”");
    }

    #[test]
    fn softened_requirements_are_removed_cleanly() {
        let cases = [
            ("se possibile correggi il bug", "se possibile", "Correggi il bug"),
            ("correggi, se possibile, il bug", "se possibile", "correggi il bug"),
            ("se possibile, correggi il bug", "se possibile", "Correggi il bug"),
            ("correggi se possibile il bug", "se possibile", "correggi il bug"),
            ("try to fix the bug", "try to", "Fix the bug"),
            ("fix, if possible, the bug", "if possible", "fix the bug"),
            ("maybe fix the bug", "maybe", "Fix the bug"),
        ];
        for (text, needle, expected) in cases {
            let s = suggestion("requisiti_attenuati", text, needle, Lang::En);
            let mut out = text.to_string();
            let mut history = History::new();
            assert!(history.apply(&mut out, &s).is_some(), "caso {text:?}");
            assert_eq!(out, expected, "caso {text:?}");
        }
    }

    #[test]
    fn empty_phrases_are_removed_cleanly() {
        let cases = [
            ("pensa passo passo e correggi il bug", "pensa passo passo", "Correggi il bug"),
            ("correggi il bug e pensa passo passo", "pensa passo passo", "correggi il bug"),
            ("Fai una cosa. Pensa passo passo. Correggi.", "Pensa passo passo", "Fai una cosa. Correggi."),
            ("think step by step and fix the bug", "think step by step", "Fix the bug"),
            ("be accurate: fix the bug", "be accurate", "Fix the bug"),
        ];
        for (text, needle, expected) in cases {
            let s = suggestion("formule_a_vuoto", text, needle, Lang::It);
            let mut out = text.to_string();
            let mut history = History::new();
            assert!(history.apply(&mut out, &s).is_some(), "caso {text:?}");
            assert_eq!(out, expected, "caso {text:?}");
        }
    }

    #[test]
    fn only_direct_negations_have_a_positive_rewrite() {
        let cases = [
            ("non usare le liste", "non usare", "usa"),
            ("Non utilizzare le liste", "Non utilizzare", "Utilizza"),
            ("NON AGGIUNGERE file", "NON AGGIUNGERE", "AGGIUNGI"),
            ("do not use lists", "do not use", "use"),
            ("Don't use lists", "Don't use", "Use"),
        ];
        for (text, needle, expected) in cases {
            let s = suggestion("negazioni", text, needle, Lang::En);
            assert_eq!(s.replacement, expected, "caso {text:?}");
        }
        for (text, needle) in [
            ("evita le liste", "evita"),
            ("mai le liste", "mai"),
            ("never use lists", "never"),
            ("avoid lists", "avoid"),
            ("don't touch it", "don't"),
        ] {
            let range = find_range(text, needle);
            assert_eq!(
                suggest("negazioni", text, range, Lang::It),
                None,
                "caso {text:?}"
            );
        }
    }

    #[test]
    fn suggestions_follow_the_interface_language() {
        let text = "non usare le liste";
        let it = suggestion("negazioni", text, "non usare", Lang::It);
        let en = suggestion("negazioni", text, "non usare", Lang::En);
        assert!(it.summary.starts_with("Usa la forma positiva"));
        assert!(en.summary.starts_with("Use the positive form"));
        assert_eq!(it.replacement, en.replacement);
    }

    #[test]
    fn utf8_ranges_are_byte_ranges() {
        let text = "è già così: NON USARE «x»";
        let s = suggestion("negazioni", text, "NON USARE", Lang::It);
        assert_eq!(&text[s.range.clone()], "NON USARE");
        assert_eq!(s.replacement, "USA");
        assert_eq!(s.range.start, text.find("NON USARE").unwrap());

        // Una sostituzione dell'intervallo stesso spezza il testo solo sui confini di carattere.
        let mut out = text.to_string();
        out.replace_range(s.range.clone(), &s.replacement);
        assert_eq!(out, "è già così: USA «x»");

        let bad = suggest("enfasi", text, 1..4, Lang::It);
        assert_eq!(bad, None);
    }

    #[test]
    fn apply_and_undo_are_lifo_and_exact() {
        let mut text = "IMPORTANTE: se possibile correggi il bug!!".to_string();
        let original = text.clone();
        let mut history = History::new();
        assert!(!history.can_undo());

        // Applica in ordine: enfasi, requisiti attenuati, enfasi.
        let r1 = find_range(&text, "IMPORTANTE");
        let c1 = history
            .apply_rule(&mut text, "enfasi", r1, Lang::It)
            .expect("prima applicazione");
        assert_eq!(text, "importante: se possibile correggi il bug!!");
        assert_eq!(c1.rule, Mechanical::Enfasi);

        let r2 = find_range(&text, "se possibile ");
        let c2 = history
            .apply_rule(&mut text, "requisiti_attenuati", r2, Lang::It)
            .expect("seconda applicazione");
        assert_eq!(text, "importante: correggi il bug!!");
        assert_eq!(c2.removed.trim(), "se possibile");

        let r3 = find_range(&text, "!!");
        history
            .apply_rule(&mut text, "enfasi", r3, Lang::It)
            .expect("terza applicazione");
        assert_eq!(text, "importante: correggi il bug!");
        assert_eq!(history.len(), 3);

        // Ctrl+Z tre volte: torna esattamente all'originale.
        assert!(history.undo(&mut text).is_some());
        assert_eq!(text, "importante: correggi il bug!!");
        assert!(history.undo(&mut text).is_some());
        assert_eq!(text, "importante: se possibile correggi il bug!!");
        let undone = history.undo(&mut text).expect("ultima");
        assert_eq!(text, original);
        assert_eq!(undone.rule, Mechanical::Enfasi);
        assert!(!history.can_undo());
        assert!(history.undo(&mut text).is_none());
    }

    #[test]
    fn undo_refuses_after_manual_edit_of_inserted_text() {
        let mut text = "sistema il bug".to_string();
        let mut history = History::new();
        history
            .apply_rule(&mut text, "verbi_vaghi", 0..7, Lang::It)
            .expect("applicata");
        assert_eq!(text, "correggi il bug");
        text.replace_range(0..8, "modifica");
        assert_eq!(history.undo(&mut text), None);
        assert_eq!(text, "modifica il bug");
        assert!(history.can_undo());
        history.clear();
        assert!(!history.can_undo());
    }

    #[test]
    fn stale_or_invalid_ranges_do_not_panic() {
        let mut text = "sistema il bug".to_string();
        let mut history = History::new();
        let stale = Suggestion {
            rule: Mechanical::VerbiVaghi,
            range: 0..7,
            source: "sistema".into(),
            replacement: "correggi".into(),
            summary: String::new(),
        };
        assert!(history.apply(&mut text, &stale).is_some());
        // Dopo l'applicazione l'intervallo non coincide più con la parola originale.
        assert!(history.apply(&mut text, &stale).is_none());
        assert!(suggest("verbi_vaghi", "sistema", 0..999, Lang::It).is_none());
        assert!(suggest("verbi_vaghi", "sistema", 3..3, Lang::It).is_none());
        assert!(suggest("verbi_vaghi", "sistema", 2..1, Lang::It).is_none());
    }
}
