//! Note di «Analizza la prosa» (#275): dai risultati di `entity::prompt::prose` a quello che si legge
//! nel riquadro di SmallMonk. Tutto puro: lo stato e i thread stanno in `chat_prose_glue.rs`.

use crate::entity::chat::monk::{MarkStyle, NoteTone};
use crate::entity::i18n::{fill, tr};
use crate::entity::prompt::prose::findings::replacement;
use crate::entity::prompt::prose::{Finding, FindingKind};
use std::ops::Range;
use std::path::Path;

/// Note al massimo per i contrasti con i file di istruzioni.
const MAX_AGAINST: usize = 5;
/// Correzioni di refusi citate in una nota.
const MAX_FIXES: usize = 3;
/// Lunghezza del testo citato in un pulsante e della regola citata in una nota.
const BUTTON_CHARS: usize = 40;
const RULE_CHARS: usize = 90;

/// Nota su un testo, con gli intervalli in byte.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ProseNote {
    pub range: Range<usize>,
    /// L'altra frase, per le note che ne riguardano due.
    pub other: Option<Range<usize>>,
    pub title: String,
    pub message: String,
    pub tone: NoteTone,
    /// Segno sul testo; le informazioni non ne hanno.
    pub mark: Option<MarkStyle>,
    pub fix: Option<Fix>,
    pub link: Option<Link>,
}

/// Correzione proposta: il pulsante e che cosa scrive, dove.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Fix {
    pub label: String,
    pub range: Range<usize>,
    pub text: String,
}

/// Riga di un file di istruzioni.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Link {
    /// Come si mostra (`CLAUDE.md:12`).
    pub label: String,
    /// Percorso relativo alla cartella dei file di istruzioni, con `/`, o assoluto.
    pub path: String,
    /// Da zero.
    pub line: u32,
}

/// Quello che serve per scegliere e scrivere le note.
pub(super) struct Facts<'a> {
    pub text: &'a str,
    /// L'agente ha già risposto o c'è un allegato: un pronome può riferirsi a quello.
    pub antecedent: bool,
}

/// Contrasto con una regola di un file di istruzioni.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Against {
    /// Frase del prompt.
    pub range: Range<usize>,
    pub reason: String,
    /// La regola com'è scritta nel file.
    pub rule: String,
    /// Nome del file (`CLAUDE.md`, `~/.claude/CLAUDE.md`).
    pub file: String,
    /// Da zero.
    pub line: u32,
}

fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Testo su una riga, tagliato a `max` caratteri su una parola intera.
pub(super) fn short(text: &str, max: usize) -> String {
    let line = one_line(text);
    if line.chars().count() <= max {
        return line;
    }
    let cut: String = line.chars().take(max).collect();
    let cut = cut.rsplit_once(' ').map_or(cut.as_str(), |(head, _)| head);
    format!("{}…", cut.trim_end_matches([',', ';', ':', '.']))
}

// ---- Dai risultati alle note ----

fn title_of(kind: FindingKind) -> &'static str {
    tr(match kind {
        FindingKind::Contrast => "Richieste in contrasto",
        FindingKind::Orphan => "Riferimento non chiaro",
        FindingKind::Repetition => "Richiesta ripetuta",
        FindingKind::Stray => "Frase fuori tema",
        FindingKind::Vague => "Verbi vaghi",
    })
}

/// Nota di un risultato; `None` se il testo segnalato non c'è o se il pronome ha già un riferimento.
pub(super) fn note(f: &Finding, facts: &Facts) -> Option<ProseNote> {
    facts.text.get(f.range.clone()).filter(|t| !t.is_empty())?;
    if f.kind == FindingKind::Orphan && facts.antecedent {
        return None;
    }
    // Un contrasto certo va deciso; il resto è un consiglio.
    let decide = f.kind == FindingKind::Contrast && f.certain;
    Some(ProseNote {
        range: f.range.clone(),
        other: f.other.clone(),
        title: title_of(f.kind).to_string(),
        message: message(f),
        tone: if decide { NoteTone::Decide } else { NoteTone::Advice },
        mark: match f.kind {
            // Un consiglio di stile non segna il testo: il punto si vede aprendo la nota.
            FindingKind::Vague => None,
            _ if decide => Some(MarkStyle::Line),
            _ => Some(MarkStyle::Dots),
        },
        fix: fix(f, facts.text),
        link: None,
    })
}

/// Motivo della nota, con le parole lette in un altro modo («nn» letto «non»).
fn message(f: &Finding) -> String {
    f.fixes.iter().take(MAX_FIXES).fold(f.reason.clone(), |message, fix| {
        format!("{message} {}", fill("«{}» è letto come «{}».", &[&fix.from, &fix.to]))
    })
}

/// Correzione, se c'è un modo sicuro di sistemare il testo.
pub(super) fn fix(f: &Finding, text: &str) -> Option<Fix> {
    match f.kind {
        FindingKind::Contrast => {
            let (range, exception) = f.rewrite.clone()?;
            text.get(range.clone())?;
            let shown = short(exception.trim_start_matches([',', ' ']), BUTTON_CHARS);
            Some(Fix { label: fill("Aggiungi «{}»", &[&shown]), range, text: exception })
        }
        FindingKind::Repetition => {
            let range = removal(text, f.range.clone())?;
            Some(Fix { label: tr("Togli questa frase").to_string(), range, text: String::new() })
        }
        FindingKind::Vague => {
            let better = replacement(text.get(f.range.clone())?)?;
            Some(Fix { label: tr("Applica").to_string(), range: f.range.clone(), text: better })
        }
        FindingKind::Orphan | FindingKind::Stray => None,
    }
}

/// Note dei contrasti con i file di istruzioni, sempre informative. `home` è la cartella
/// dell'utente, per aprire i file `~/…`.
pub(super) fn against_notes(found: &[Against], home: Option<&Path>) -> Vec<ProseNote> {
    let mut seen: Vec<(Range<usize>, String)> = Vec::new();
    let mut out = Vec::new();
    for a in found {
        // La stessa regola sta spesso sia in CLAUDE.md sia in AGENTS.md.
        let key = (a.range.clone(), one_line(&a.rule).to_lowercase());
        if seen.contains(&key) || out.len() == MAX_AGAINST {
            continue;
        }
        seen.push(key);
        let place = format!("{}:{}", a.file, a.line + 1);
        out.push(ProseNote {
            range: a.range.clone(),
            other: None,
            title: tr("Conflitto con le istruzioni").to_string(),
            message: against_message(a, &place),
            tone: NoteTone::Info,
            mark: None,
            fix: None,
            link: Some(Link { label: place, path: spot_path(&a.file, home), line: a.line }),
        });
    }
    out
}

/// Il motivo, la regola (se non la cita già) e dove sta.
fn against_message(a: &Against, place: &str) -> String {
    let head: String = one_line(&a.rule).chars().take(20).collect();
    let head = head.trim_end().to_lowercase();
    let told = if !head.is_empty() && one_line(&a.reason).to_lowercase().contains(&head) {
        fill("È in {}.", &[place])
    } else {
        fill("In {} c'è scritto «{}».", &[place, &short(&a.rule, RULE_CHARS)])
    };
    format!("{} {told}", a.reason)
}

/// Percorso da aprire: quello del workspace com'è, quello dell'utente per intero.
fn spot_path(file: &str, home: Option<&Path>) -> String {
    match (file.strip_prefix("~/"), home) {
        (Some(rest), Some(home)) => format!("{}/{rest}", home.to_string_lossy().trim_end_matches(['/', '\\'])),
        _ => file.to_string(),
    }
}

// ---- Togliere una frase ----

/// Segno d'elenco, casella o citazione all'inizio di una riga.
fn is_marker(lead: &str) -> bool {
    let lead = lead.trim().trim_start_matches('>').trim_start();
    let lead = ["[ ]", "[x]", "[X]"].iter().find_map(|b| lead.strip_suffix(b)).unwrap_or(lead).trim_end();
    lead.is_empty()
        || matches!(lead, "-" | "*" | "+" | "•")
        || lead.strip_suffix(['.', ')']).is_some_and(|n| !n.is_empty() && n.len() <= 3 && n.chars().all(|c| c.is_ascii_alphanumeric()))
}

/// Intervallo da togliere per eliminare la frase in `range` senza lasciare spazi, segni d'elenco o
/// righe vuote in più. `None` se `range` è solo una parte di una frase.
pub(super) fn removal(text: &str, range: Range<usize>) -> Option<Range<usize>> {
    text.get(range.clone()).filter(|t| !t.trim().is_empty())?;
    let line_start = text[..range.start].rfind('\n').map_or(0, |i| i + 1);
    let line_end = text[range.end..].find('\n').map_or(text.len(), |i| range.end + i);
    let lead = &text[line_start..range.start];
    let tail = &text[range.end..line_end];
    let closing = tail.len() - tail.trim_start_matches(['.', '!', '?', ';', '…']).len();
    let rest = &tail[closing..];
    let next = range.end + closing + (rest.len() - rest.trim_start().len());
    let alone = rest.trim().is_empty();
    if closing == 0 && !alone {
        return None;
    }
    if is_marker(lead) {
        return Some(if alone { whole_lines(text, line_start, line_end) } else { range.start..next });
    }
    let before = lead.trim_end();
    if !before.ends_with(['.', '!', '?', ';', ':', '…']) {
        return None;
    }
    // In fondo alla riga vanno via anche gli spazi che la separavano da quella prima.
    Some(if alone { line_start + before.len()..line_end } else { range.start..next })
}

/// Righe intere con il loro a capo; se restano due righe vuote di fila ne va via una.
fn whole_lines(text: &str, start: usize, end: usize) -> Range<usize> {
    if end == text.len() {
        // Ultima riga: va via l'a capo che la precede.
        let before = text[..start].trim_end_matches(['\n', '\r']);
        return before.len()..end;
    }
    let mut end = end + 1;
    let above = text[..start].strip_suffix('\n').map(|t| t.rsplit('\n').next().unwrap_or(t));
    if above.is_none_or(|line| line.trim().is_empty()) {
        while let Some(len) = text[end..].find('\n').map(|i| i + 1).filter(|len| text[end..end + len].trim().is_empty()) {
            end += len;
        }
    }
    start..end
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::prompt::prose::WordFix;

    const DEPS: &str = "Non aggiungere dipendenze. Rinomina il campo. Installa zod per la validazione.";

    fn at(text: &str, part: &str) -> Range<usize> {
        let start = text.find(part).unwrap_or_else(|| panic!("«{part}» non è nel testo"));
        start..start + part.len()
    }

    fn finding(kind: FindingKind, range: Range<usize>, other: Option<Range<usize>>) -> Finding {
        Finding { kind, range, other, certain: false, reason: "il motivo".into(), rewrite: None, fixes: Vec::new() }
    }

    fn contrast(text: &str, a: &str, b: &str) -> Finding {
        Finding { certain: true, ..finding(FindingKind::Contrast, at(text, b), Some(at(text, a))) }
    }

    fn facts(text: &str) -> Facts<'_> {
        Facts { text, antecedent: false }
    }

    fn one(f: &Finding, text: &str) -> ProseNote {
        note(f, &facts(text)).expect("nota")
    }

    // ---- Dai risultati alle note ----

    #[test]
    fn a_contrast_marks_both_sentences_and_offers_the_exception() {
        let (ban, zod) = ("Non aggiungere dipendenze", "Installa zod per la validazione");
        let end = at(DEPS, ban).end;
        let n = one(&Finding { rewrite: Some((end..end, ", tranne zod".into())), ..contrast(DEPS, ban, zod) }, DEPS);
        assert_eq!((n.title.as_str(), n.message.as_str()), ("Richieste in contrasto", "il motivo"));
        assert_eq!((n.tone, n.mark), (NoteTone::Decide, Some(MarkStyle::Line)));
        assert_eq!((&DEPS[n.range], &DEPS[n.other.expect("coppia")]), (zod, ban));
        assert_eq!(n.fix, Some(Fix { label: "Aggiungi «tranne zod»".into(), range: end..end, text: ", tranne zod".into() }));
    }

    #[test]
    fn an_unsure_contrast_is_advice_without_a_button() {
        let n = one(&Finding { certain: false, ..contrast(DEPS, "Non aggiungere dipendenze", "Installa zod per la validazione") }, DEPS);
        assert_eq!((n.tone, n.mark, n.fix), (NoteTone::Advice, Some(MarkStyle::Dots), None));
    }

    #[test]
    fn every_kind_has_its_title_and_button() {
        let text = "Ottimizza la query. Mantienila com'è. Aggiungi 100 grammi di guanciale. Ottimizza la query.";
        let cases = [
            (FindingKind::Orphan, at(text, "la com"), "Riferimento non chiaro", None),
            (FindingKind::Stray, at(text, "Aggiungi 100 grammi di guanciale"), "Frase fuori tema", None),
            (FindingKind::Vague, at(text, "Ottimizza"), "Verbi vaghi", Some(("Applica", "Rendi più efficiente"))),
        ];
        for (kind, range, title, button) in cases {
            let n = one(&finding(kind, range, None), text);
            assert_eq!((n.title.as_str(), n.message.as_str(), n.tone), (title, "il motivo", NoteTone::Advice), "{kind:?}");
            assert_eq!(n.mark, (kind != FindingKind::Vague).then_some(MarkStyle::Dots), "{kind:?}");
            assert_eq!(n.fix.as_ref().map(|f| (f.label.as_str(), f.text.as_str())), button, "{kind:?}");
        }
        let (first, second) = (at(text, "Ottimizza la query"), text.rfind("Ottimizza").unwrap()..text.len() - 1);
        let n = one(&finding(FindingKind::Repetition, second.clone(), Some(first)), text);
        let fix = n.fix.expect("pulsante");
        assert_eq!((n.title.as_str(), fix.label.as_str(), fix.text.as_str()), ("Richiesta ripetuta", "Togli questa frase", ""));
        assert_eq!(&text[fix.range], &text[second.start - 1..]);
    }

    #[test]
    fn a_pronoun_is_fine_with_a_reply_or_an_attachment() {
        let f = finding(FindingKind::Orphan, 0..3, None);
        assert!(note(&f, &facts("Lo sposti")).is_some());
        assert!(note(&f, &Facts { antecedent: true, ..facts("Lo sposti") }).is_none());
    }

    #[test]
    fn the_message_says_how_a_typo_was_read() {
        let text = "nn aggiungere dipendenze. Installa zod.";
        let fix = |from: &str, to: &str| WordFix { range: 0..2, from: from.into(), to: to.into() };
        let f = Finding { fixes: vec![fix("nn", "non")], ..contrast(text, "nn aggiungere dipendenze", "Installa zod") };
        assert_eq!(one(&f, text).message, "il motivo «nn» è letto come «non».");
        let many = Finding { fixes: ["a", "b", "c", "d"].map(|w| fix(w, "x")).to_vec(), ..f };
        assert_eq!(one(&many, text).message.matches("letto come").count(), MAX_FIXES);
    }

    #[test]
    fn broken_ranges_are_dropped() {
        for range in [0..1, 3..99, 2..2] {
            assert_eq!(note(&finding(FindingKind::Stray, range.clone(), None), &facts("è così")), None, "{range:?}");
        }
    }

    // ---- Togliere una frase ----

    fn without(text: &str, part: &str) -> Option<String> {
        let start = text.rfind(part).expect("frase");
        let range = removal(text, start..start + part.len())?;
        let mut out = text.to_string();
        out.replace_range(range, "");
        Some(out)
    }

    #[test]
    fn a_sentence_goes_away_without_leftovers() {
        let cases = [
            // In mezzo, in fondo e in testa alla riga.
            ("Uno due. Tre. Quattro.", "Tre", "Uno due. Quattro."),
            ("Uno due. Tre.", "Tre", "Uno due."),
            ("Tre. Uno due.", "Tre", "Uno due."),
            ("Uno due.\nCinque sei. Tre!\nQuattro.", "Tre", "Uno due.\nCinque sei.\nQuattro."),
            // Righe intere, con o senza segno d'elenco.
            ("Uno.\nTre\nQuattro.", "Tre", "Uno.\nQuattro."),
            ("- uno\n- tre\n- quattro", "tre", "- uno\n- quattro"),
            ("- uno\n- tre", "tre", "- uno"),
            ("1. uno\n2. tre.\n", "tre", "1. uno\n"),
            ("- [ ] uno\n- [x] tre\n", "tre", "- [ ] uno\n"),
            ("> - tre\n> - uno", "tre", "> - uno"),
            // Una riga vuota sola fra i paragrafi rimasti.
            ("Uno.\n\nTre.\n\nQuattro.", "Tre", "Uno.\n\nQuattro."),
            ("Uno.\r\n\r\nTre.", "Tre", "Uno."),
            ("Tre.", "Tre", ""),
        ];
        for (text, part, expected) in cases {
            assert_eq!(without(text, part).as_deref(), Some(expected), "{text:?}");
        }
    }

    #[test]
    fn a_piece_of_a_sentence_cannot_be_removed() {
        for (text, part) in [("Uno due e tre.", "tre"), ("Tre e quattro.", "Tre"), ("Uno, tre, quattro", "tre")] {
            assert_eq!(without(text, part), None, "{text}");
        }
        assert_eq!(removal("Uno.  ", 4..6), None);
    }

    // ---- File di istruzioni ----

    fn against(range: Range<usize>, rule: &str, file: &str, line: u32) -> Against {
        Against { range, reason: "Qui invece lo chiedi.".into(), rule: rule.into(), file: file.into(), line }
    }

    #[test]
    fn a_rule_of_the_file_is_quoted_with_its_place() {
        let home = Path::new(r"C:\Users\x");
        let found = [against(0..4, "Non fare\n  push", "CLAUDE.md", 11), against(5..9, "Usa npm", "~/.claude/CLAUDE.md", 0)];
        let out = against_notes(&found, Some(home));
        let n = &out[0];
        assert_eq!((n.title.as_str(), n.tone, n.mark, &n.fix, &n.other), ("Conflitto con le istruzioni", NoteTone::Info, None, &None, &None));
        assert_eq!(n.message, "Qui invece lo chiedi. In CLAUDE.md:12 c'è scritto «Non fare push».");
        assert_eq!(n.link, Some(Link { label: "CLAUDE.md:12".into(), path: "CLAUDE.md".into(), line: 11 }));
        assert_eq!(out[1].link.as_ref().unwrap().path, r"C:\Users\x/.claude/CLAUDE.md");
        // Se il motivo cita già la regola, resta solo il posto.
        let told = Against { reason: "«non fare push» lo vieta, qui invece lo chiedi.".into(), ..found[0].clone() };
        assert_eq!(against_notes(&[told], None)[0].message, "«non fare push» lo vieta, qui invece lo chiedi. È in CLAUDE.md:12.");
    }

    #[test]
    fn rules_give_few_notes_without_repeating() {
        // La stessa regola in due file conta una volta.
        let twice = [against(0..4, "Non fare push", "CLAUDE.md", 0), against(0..4, "non fare  push", "AGENTS.md", 3)];
        assert_eq!(against_notes(&twice, None).len(), 1);
        let many: Vec<Against> = (0..9).map(|i| against(0..4, &format!("Regola {i}"), "CLAUDE.md", i)).collect();
        assert_eq!(against_notes(&many, None).len(), MAX_AGAINST);
    }

    #[test]
    fn long_texts_are_cut_on_a_word() {
        assert_eq!(short("uno  due\ntre", 40), "uno due tre");
        assert_eq!(short("uno due, tre quattro", 9), "uno due…");
    }
}
