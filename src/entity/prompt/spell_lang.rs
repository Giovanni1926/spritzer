//! Regole di lingua del controllo ortografico: lingua di ogni frase, accenti dimenticati,
//! gergo tecnico coniugato all'italiana, parole composte. Funzioni pure.
//!
//! Un prompt mescola spesso italiano e inglese: la lingua si riconosce frase per frase dalle
//! parole, non dalla lingua dell'interfaccia, e serve a scegliere le regole e le forme proposte.

use std::ops::Range;

use crate::entity::i18n::Lang;

use super::words_en::WORDS as WORDS_EN;
use super::words_it::WORDS as WORDS_IT;
use super::words_tech::WORDS as WORDS_TECH;

/// Vero se `word` (in minuscolo) è nel vocabolario tecnico.
pub fn is_technical(word: &str) -> bool {
    WORDS_TECH.binary_search(&word).is_ok()
}

/// Peso di una parola nel riconoscimento della lingua: positivo italiano, negativo inglese.
/// Le parole comuni di una sola lingua contano il doppio di quelle note solo al dizionario.
pub fn language_weight(word: &str, in_italian: bool, in_english: bool) -> i32 {
    let (it, en) = (WORDS_IT.binary_search(&word).is_ok(), WORDS_EN.binary_search(&word).is_ok());
    match (it, en) {
        (true, false) => 2,
        (false, true) => -2,
        (true, true) => 0,
        _ if is_technical(word) => 0,
        _ => i32::from(in_italian) - i32::from(in_english),
    }
}

/// Lingua di una frase dalla somma dei pesi; a parità resta `previous`.
pub fn sentence_language(weights: impl IntoIterator<Item = i32>, previous: Lang) -> Lang {
    match weights.into_iter().sum::<i32>() {
        0 => previous,
        n if n > 0 => Lang::It,
        _ => Lang::En,
    }
}

/// Vero se il testo fra due parole chiude la frase: punto, interrogativo o esclamativo seguiti da
/// uno spazio, oppure un a capo.
pub fn ends_sentence(between: &str) -> bool {
    let mut chars = between.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\n' || (matches!(c, '.' | '!' | '?' | '…') && chars.peek().is_none_or(|n| !n.is_alphanumeric())) {
            return true;
        }
    }
    false
}

/// Vero se dopo `between` una maiuscola è normale: inizio frase, due punti, virgolette, elenco.
pub fn allows_capital(between: &str) -> bool {
    ends_sentence(between) || between.contains([':', '"', '«', '“', '(', '*', '#', '>', '—', '–'])
}

/// Forma giusta di una parola italiana scritta senza accento o senza una doppia. Solo parole che
/// così non esistono o che in un prompt non si usano mai con l'altro significato (`pero`, `sara`,
/// `carello`): i dizionari le accettano come cognomi o parole rare.
pub fn known_slip(lower: &str) -> Option<&'static str> {
    const FORMS: &[(&str, &str)] = &[
        ("adeso", "adesso"),
        ("affinche", "affinché"),
        ("andra", "andrà"),
        ("attivita", "attività"),
        ("avra", "avrà"),
        ("benche", "benché"),
        ("carelli", "carrelli"),
        ("carello", "carrello"),
        ("cio", "ciò"),
        ("cioe", "cioè"),
        ("citta", "città"),
        ("colona", "colonna"),
        ("colone", "colonne"),
        ("cosi", "così"),
        ("dovra", "dovrà"),
        ("fara", "farà"),
        ("finche", "finché"),
        ("funzionalita", "funzionalità"),
        ("gia", "già"),
        ("giacche", "giacché"),
        ("identita", "identità"),
        ("modalita", "modalità"),
        ("nonche", "nonché"),
        ("perche", "perché"),
        ("percio", "perciò"),
        ("pero", "però"),
        ("piu", "più"),
        ("poiche", "poiché"),
        ("possibilita", "possibilità"),
        ("potra", "potrà"),
        ("priorita", "priorità"),
        ("proprieta", "proprietà"),
        ("puo", "può"),
        ("qualita", "qualità"),
        ("quantita", "quantità"),
        ("sara", "sarà"),
        ("sicche", "sicché"),
        ("sopratutto", "soprattutto"),
        ("tropo", "troppo"),
        ("tuti", "tutti"),
        ("tuto", "tutto"),
        ("velocita", "velocità"),
        ("verra", "verrà"),
        ("visibilita", "visibilità"),
        ("vorra", "vorrà"),
    ];
    FORMS.iter().find(|(plain, _)| *plain == lower).map(|(_, a)| *a)
}

/// Contrazione inglese scritta senza apostrofo (`dont`, `doesnt`): i dizionari propongono parole
/// lontane. `cant` e `wont` esistono, ma in un prompt sono sempre contrazioni.
pub fn english_slip(lower: &str) -> Option<&'static str> {
    Some(match lower {
        "arent" => "aren't",
        "cant" => "can't",
        "couldnt" => "couldn't",
        "didnt" => "didn't",
        "doesnt" | "dosent" | "dosnt" | "doesent" => "doesn't",
        "dont" => "don't",
        "hadnt" => "hadn't",
        "hasnt" => "hasn't",
        "havent" => "haven't",
        "isnt" => "isn't",
        "shouldnt" => "shouldn't",
        "thats" => "that's",
        "theres" => "there's",
        "theyre" => "they're",
        "wasnt" => "wasn't",
        "werent" => "weren't",
        "whats" => "what's",
        "wont" => "won't",
        "wouldnt" => "wouldn't",
        "youre" => "you're",
        _ => return None,
    })
}

/// Accento sbagliato o di troppo su una parola italiana corta o comune (`perchè`, `pò`, `fà`).
pub fn wrong_accent(lower: &str) -> Option<&'static str> {
    Some(match lower {
        "pò" => "po'",
        "fà" => "fa",
        "và" => "va",
        "sò" => "so",
        "stà" => "sta",
        "quì" => "qui",
        "quà" => "qua",
        "nè" => "né",
        "sè" => "sé",
        "perchè" => "perché",
        "poichè" => "poiché",
        "finchè" => "finché",
        "affinchè" => "affinché",
        "benchè" => "benché",
        "giacchè" => "giacché",
        "nonchè" => "nonché",
        "sicchè" => "sicché",
        _ => return None,
    })
}

/// Forma giusta di una parola che in `lang` si scrive sempre in un altro modo.
pub fn slip(lower: &str, lang: Lang) -> Option<&'static str> {
    match lang {
        Lang::It => wrong_accent(lower).or_else(|| known_slip(lower)),
        Lang::En => english_slip(lower),
    }
}

/// Parola accentata per una scritta con l'apostrofo in coda (`sara'` → `sarà`): `None` per i
/// troncamenti giusti (`po'`, `va'`). Chi chiama verifica che la forma esista.
pub fn accent_for_apostrophe(base: &str) -> Option<String> {
    if matches!(base, "po" | "mo" | "be" | "va" | "fa" | "da" | "di" | "sta" | "to" | "ca" | "de" | "co" | "su" | "a" | "i" | "vabbe") {
        return None;
    }
    if let Some(form) = known_slip(base) {
        return Some(form.to_string());
    }
    let last = base.chars().last()?;
    let accented = match last {
        'e' if base.ends_with("che") => 'é',
        'a' => 'à',
        'e' => 'è',
        'i' => 'ì',
        'o' => 'ò',
        'u' => 'ù',
        _ => return None,
    };
    let mut out = base[..base.len() - last.len_utf8()].to_string();
    out.push(accented);
    Some(out)
}

/// Vero per i verbi inglesi del mestiere coniugati all'italiana (`committato`, `mergiarlo`).
pub fn is_conjugated_jargon(lower: &str) -> bool {
    const STEMS: &[&str] = &[
        "autocommitt", "benchmark", "build", "buildd", "bump", "bypass", "cach", "committ", "customizz", "debugg",
        "deploy", "deserializz", "downgrad", "download", "downloadd", "dropp", "fetch", "fix", "fixx", "fork", "forkk",
        "hardcod", "lint", "lintt", "logg", "merg", "mergi", "mock", "mockk", "parametrizz", "pars", "pass",
        "patch", "pinn", "push", "pusch", "rebas", "refactor", "refactorizz", "releas", "renderizz", "reset", "resett",
        "runn", "scroll", "serializz", "sett", "skipp", "splitt", "squash", "stag", "stagi", "stash", "stream",
        "streamm", "stub", "stubb", "swapp", "switch", "switchi", "toggl", "tokenizz", "trigger", "upgrad",
        "upload", "uploadd", "version", "wrapp", "zoom", "zoomm",
    ];
    const ENDINGS: &[&str] = &[
        "o", "i", "a", "iamo", "ate", "ano", "ino", "are", "ato", "ata", "ati", "ando", "ava", "avano", "erà",
        "eranno", "erebbe", "herà", "hi", "hiamo", "hino", "iate", "arlo", "arla", "arli", "arle", "arne", "arsi",
        "armi", "arci", "alo", "ala", "ali", "ale", "atelo", "atela", "ateli", "andolo", "andola", "andoli", "andole",
        "abile", "abili", "asse", "assero", "amento", "aggio", "atura",
    ];
    STEMS.iter().any(|s| lower.strip_prefix(s).is_some_and(|rest| ENDINGS.contains(&rest)))
}

/// Resto di una parola composta con un prefisso comune (`multiriga` → `riga`), se è abbastanza
/// lungo da non essere un caso.
pub fn compound_rest(lower: &str) -> Option<&str> {
    const PREFIXES: &[&str] = &[
        "anti", "auto", "inter", "iper", "macro", "meta", "micro", "mini", "mono", "multi", "non", "post", "pre",
        "pseudo", "ri", "re", "semi", "sotto", "sub", "super", "un",
    ];
    PREFIXES
        .iter()
        .filter_map(|p| lower.strip_prefix(p).filter(|r| r.chars().count() >= if p.len() > 3 { 4 } else { 5 }))
        .min_by_key(|r| r.len())
}

/// `form` con le maiuscole della parola scritta: tutta maiuscola o con l'iniziale maiuscola.
pub fn match_case(form: &str, typed: &str) -> String {
    let mut letters = typed.chars().filter(|c| c.is_alphabetic());
    let first_upper = letters.next().is_some_and(char::is_uppercase);
    let mut rest = letters.peekable();
    if first_upper && rest.peek().is_some() && rest.all(char::is_uppercase) {
        return form.to_uppercase();
    }
    if !first_upper {
        return form.to_string();
    }
    let mut chars = form.chars();
    chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

/// Come sono scritte le maiuscole di una parola.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Casing {
    /// Minuscola o con la sola iniziale maiuscola.
    Plain,
    /// Due maiuscole di fila in una parola mista (`PARola`, `ConPTY`).
    DoubleCapital,
    /// Maiuscole interne (`statusLine`): un identificatore o un marchio.
    Identifier,
    /// Sigla: poche lettere tutte maiuscole, anche al plurale inglese (`APIs`).
    Acronym,
}

/// Lettere massime di una sigla: oltre, una parola tutta maiuscola è una parola gridata.
const MAX_ACRONYM: usize = 5;

pub fn casing(token: &str) -> Casing {
    let letters: Vec<char> = token.chars().filter(|c| c.is_alphabetic()).collect();
    let upper = letters.iter().filter(|c| c.is_uppercase()).count();
    if upper == letters.len() && upper > 1 {
        return if upper <= MAX_ACRONYM { Casing::Acronym } else { Casing::Plain };
    }
    if upper >= 2 && upper + 1 == letters.len() && letters.last() == Some(&'s') {
        return Casing::Acronym;
    }
    if letters.windows(2).any(|w| w[0].is_uppercase() && w[1].is_uppercase()) {
        return Casing::DoubleCapital;
    }
    if letters.iter().skip(1).any(|c| c.is_uppercase()) { Casing::Identifier } else { Casing::Plain }
}

/// Parti di una parola con apostrofi, con la posizione di ognuna in `token`.
pub fn apostrophe_parts(token: &str) -> Vec<(Range<usize>, &str)> {
    let mut out = Vec::new();
    let mut start = 0;
    for (i, c) in token.char_indices().filter(|(_, c)| matches!(c, '\'' | '’')) {
        if i > start {
            out.push((start..i, &token[start..i]));
        }
        start = i + c.len_utf8();
    }
    if start < token.len() {
        out.push((start..token.len(), &token[start..]));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn technical_words_are_sorted_and_lowercase() {
        assert!(WORDS_TECH.windows(2).all(|p| p[0] < p[1]));
        assert!(WORDS_TECH.iter().all(|w| w.chars().all(|c| c.is_ascii_lowercase())));
        assert!(is_technical("worktree") && !is_technical("carello"));
    }

    #[test]
    fn a_sentence_language_comes_from_its_words() {
        let lang = |words: &[&str]| sentence_language(words.iter().map(|w| language_weight(w, false, false)), Lang::It);
        assert_eq!(lang(&["apri", "la", "finestra", "del", "browser"]), Lang::It);
        assert_eq!(lang(&["the", "house", "is", "open"]), Lang::En);
        assert_eq!(lang(&["zzz"]), Lang::It, "senza indizi resta la lingua di prima");
        assert_eq!(sentence_language([language_weight("carrello", true, false)], Lang::En), Lang::It);
        assert_eq!(sentence_language([language_weight("basket", false, true)], Lang::It), Lang::En);
    }

    #[test]
    fn sentences_end_at_full_stops_and_line_breaks() {
        assert!(ends_sentence(". ") && ends_sentence("\n") && ends_sentence("? ") && ends_sentence("."));
        assert!(!ends_sentence(", ") && !ends_sentence(" "));
        assert!(!ends_sentence(" .gitignore "), "il punto di un nome non chiude la frase");
        assert!(allows_capital(": ") && allows_capital(" «") && !allows_capital(" "));
    }

    #[test]
    fn accents_forgotten_or_wrong_have_their_form() {
        assert_eq!(known_slip("cosi"), Some("così"));
        assert_eq!(known_slip("carello"), Some("carrello"));
        assert_eq!(known_slip("casa"), None);
        assert_eq!(wrong_accent("perchè"), Some("perché"));
        assert_eq!(wrong_accent("è"), None);
        assert_eq!((slip("perchè", Lang::It), slip("carello", Lang::It)), (Some("perché"), Some("carrello")));
        assert_eq!((slip("carello", Lang::En), slip("casa", Lang::It)), (None, None));
        assert_eq!(accent_for_apostrophe("sara").as_deref(), Some("sarà"));
        assert_eq!(accent_for_apostrophe("bonta").as_deref(), Some("bontà"));
        assert_eq!(accent_for_apostrophe("anziche").as_deref(), Some("anziché"));
        assert_eq!(accent_for_apostrophe("po"), None);
        assert_eq!(accent_for_apostrophe("user"), None);
    }

    #[test]
    fn jargon_verbs_and_compounds_are_words() {
        for w in ["committato", "committa", "pushare", "mergiarlo", "refactorizza", "deployato", "debuggando", "loggare"] {
            assert!(is_conjugated_jargon(w), "{w}");
        }
        for w in ["comitato", "mergono", "pushh", "committ"] {
            assert!(!is_conjugated_jargon(w), "{w}");
        }
        assert_eq!(compound_rest("multiriga"), Some("riga"));
        assert_eq!(compound_rest("rinominare"), Some("nominare"));
        assert_eq!(compound_rest("riga"), None);
    }

    #[test]
    fn casing_tells_words_from_identifiers_and_acronyms() {
        assert_eq!(casing("Parola"), Casing::Plain);
        assert_eq!(casing("PARola"), Casing::DoubleCapital);
        assert_eq!(casing("statusLine"), Casing::Identifier);
        assert_eq!(casing("API"), Casing::Acronym);
        assert_eq!(casing("APIs"), Casing::Acronym);
        assert_eq!(casing("ATTENZIONE"), Casing::Plain);
        assert_eq!(match_case("carrello", "Carello"), "Carrello");
        assert_eq!(match_case("carrello", "CARELLO"), "CARRELLO");
        assert_eq!(match_case("Roma", "roma"), "Roma");
    }

    #[test]
    fn apostrophe_parts_keep_their_position() {
        let t = "dell’acqua";
        let parts = apostrophe_parts(t);
        assert_eq!(parts.iter().map(|p| p.1).collect::<Vec<_>>(), ["dell", "acqua"]);
        assert_eq!(&t[parts[1].0.clone()], "acqua");
        assert_eq!(apostrophe_parts("'casa'").len(), 1);
    }
}
