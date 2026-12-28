//! Note dell'analisi della prosa nel Prompt Cleaner: dai risultati di `entity::prompt::prose` alle
//! note della finestra, senza doppioni con quelle del lint. Tutto puro: lo stato e i thread stanno
//! in `prompt_prose_glue.rs`. Le usa anche la conversazione (`chat_prose_glue.rs`).

use crate::entity::prompt::known::{Known, segment_known};
use crate::entity::prompt::segment::{BlockKind, Origin};
use std::ops::Range;
use std::path::Path;

use super::prompt_glue::NoteDo;
use super::prompt_secrets_glue::mask_notes;
use crate::boundary::ui::explorer::{ContrastRef, FileLink, LintRef, NoteSeverity, PromptAnalysis, PromptNote};
use crate::entity::i18n::{Lang, fill, tr};
use crate::entity::prompt::fix;
use crate::entity::prompt::lint::RuleId;
use crate::entity::prompt::preview::CodeSpot;
use crate::entity::prompt::prose::{Finding, FindingKind};
use crate::entity::prompt::review::{self, Family};
use crate::entity::prompt::secret::KnownSecrets;

/// Note al massimo per i contrasti con i file di istruzioni.
const MAX_AGAINST: usize = 5;
/// Correzioni di refusi citate in una nota.
const MAX_FIXES: usize = 3;
/// Lunghezza del testo citato in un pulsante e della regola citata in una nota.
const BUTTON_CHARS: usize = 40;
const RULE_CHARS: usize = 90;

/// Nota pronta per la finestra, con quello che le serve per entrare fra le altre.
#[derive(Clone)]
pub(super) struct ProseNote {
    pub note: PromptNote,
    pub action: NoteDo,
    /// Regola che la spegne; `None` per i confronti con i file di istruzioni.
    pub rule: Option<RuleId>,
    /// L'altra frase, per le note che ne riguardano due.
    pub other: Option<Range<usize>>,
}

/// Quello che serve per scegliere e scrivere le note.
pub(super) struct Facts<'a> {
    pub text: &'a str,
    pub lang: Lang,
    /// Regole spente nel workspace.
    pub disabled: &'a [String],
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
    /// Nome del file come nelle altre note (`CLAUDE.md`, `~/.claude/CLAUDE.md`).
    pub file: String,
    /// Riga e colonna (byte), da zero.
    pub line: u32,
    pub col: u32,
}

fn overlap(a: &Range<usize>, b: &Range<usize>) -> bool {
    a.start < b.end && b.start < a.end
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

fn rule_of(kind: FindingKind) -> RuleId {
    match kind {
        FindingKind::Contrast => RuleId::ContrastoRichieste,
        FindingKind::Orphan => RuleId::RiferimentoOrfano,
        FindingKind::Repetition => RuleId::RipetizioneRichieste,
        FindingKind::Stray => RuleId::FraseEstranea,
        FindingKind::Vague => RuleId::VerbiVaghi,
    }
}

fn family_of(kind: FindingKind) -> Family {
    match kind {
        FindingKind::Contrast => Family::ContrastoRichieste,
        FindingKind::Orphan => Family::RiferimentoOrfano,
        FindingKind::Repetition => Family::RipetizioneRichieste,
        FindingKind::Stray => Family::FraseEstranea,
        FindingKind::Vague => Family::VerbiVaghi,
    }
}

/// Note dei risultati nel testo del prompt, senza quelle spente.
pub(super) fn notes(findings: &[Finding], facts: &Facts) -> Vec<ProseNote> {
    findings
        .iter()
        .filter(|f| f.kind != FindingKind::Orphan || !facts.antecedent)
        .filter(|f| !facts.disabled.iter().any(|d| d == rule_of(f.kind).id()))
        .filter(|f| facts.text.get(f.range.clone()).is_some_and(|t| !t.is_empty()))
        .map(|f| note(f, facts))
        .collect()
}

fn note(f: &Finding, facts: &Facts) -> ProseNote {
    let rule = rule_of(f.kind);
    let (label, action) = button(f, facts).map_or((None, NoteDo::Nothing), |(label, action)| (Some(label), action));
    ProseNote {
        note: PromptNote {
            range: f.range.clone(),
            title: rule.title(facts.lang).to_string(),
            message: message(f),
            severity: if f.kind == FindingKind::Contrast && f.certain { NoteSeverity::Warning } else { NoteSeverity::Suggestion },
            family: family_of(f.kind),
            action: label,
            secondary_action: None,
            choices: Vec::new(),
            files: Vec::new(),
        },
        action,
        rule: Some(rule),
        other: f.other.clone(),
    }
}

/// Motivo della nota, con le parole lette in un altro modo («nn» letto «non»).
fn message(f: &Finding) -> String {
    f.fixes.iter().take(MAX_FIXES).fold(f.reason.clone(), |message, fix| {
        format!("{message} {}", fill("«{}» è letto come «{}».", &[&fix.from, &fix.to]))
    })
}

/// Pulsante della nota, se c'è un modo sicuro di sistemare il testo.
fn button(f: &Finding, facts: &Facts) -> Option<(String, NoteDo)> {
    match f.kind {
        FindingKind::Contrast => {
            let (range, text) = f.rewrite.clone()?;
            facts.text.get(range.clone())?;
            let shown = short(text.trim_start_matches([',', ' ']), BUTTON_CHARS);
            Some((fill("Aggiungi «{}»", &[&shown]), NoteDo::Edit { range, replacement: text }))
        }
        FindingKind::Repetition => {
            let range = removal(facts.text, f.range.clone())?;
            Some((tr("Togli questa frase").to_string(), NoteDo::Edit { range, replacement: String::new() }))
        }
        FindingKind::Vague => {
            let suggestion = fix::suggest(RuleId::VerbiVaghi.id(), facts.text, f.range.clone(), facts.lang)?;
            Some((fix::apply_label(facts.lang).to_string(), NoteDo::Fix(suggestion)))
        }
        FindingKind::Orphan | FindingKind::Stray => None,
    }
}

/// Note dei contrasti con i file di istruzioni, sempre informative. `present` sono le note che la
/// finestra ha già: dove ce n'è una sullo stesso file e sulla stessa frase non se ne aggiunge
/// un'altra. `home` è la cartella dell'utente, per aprire i file `~/…`.
pub(super) fn against_notes(found: &[Against], present: &[PromptNote], home: Option<&Path>) -> Vec<ProseNote> {
    let mut seen: Vec<(Range<usize>, String)> = Vec::new();
    let mut out = Vec::new();
    for a in found {
        // La stessa regola sta spesso sia in CLAUDE.md sia in AGENTS.md.
        let key = (a.range.clone(), one_line(&a.rule).to_lowercase());
        let told = present
            .iter()
            .any(|n| n.family == Family::ConflittoIstruzioni && overlap(&n.range, &a.range) && n.message.contains(&a.file));
        if told || seen.contains(&key) || out.len() == MAX_AGAINST {
            continue;
        }
        seen.push(key);
        let place = format!("{}:{}", a.file, a.line + 1);
        out.push(ProseNote {
            note: PromptNote {
                range: a.range.clone(),
                title: tr("Conflitto con le istruzioni").to_string(),
                message: against_message(a, &place),
                severity: NoteSeverity::Info,
                family: Family::ConflittoIstruzioni,
                action: None,
                secondary_action: None,
                choices: Vec::new(),
                files: vec![Some(FileLink {
                    label: place,
                    spot: CodeSpot { path: spot_path(&a.file, home), line: Some(a.line), col: a.col, name: String::new() },
                })],
            },
            action: NoteDo::Nothing,
            rule: None,
            other: None,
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

// ---- Fra le altre note ----

/// Aggiunge le note a quelle della finestra. Sullo stesso punto ne resta una: vince quella
/// dell'analisi della prosa, che dice di più, tranne con i file citati e le operazioni rischiose.
/// Le note citano pezzi del testo: escono senza i valori di `secrets`.
pub(super) fn merge(analysis: &mut PromptAnalysis, actions: &mut Vec<NoteDo>, found: Vec<ProseNote>, secrets: &KnownSecrets) {
    if analysis.notes.len() != actions.len() {
        return;
    }
    for mut p in found {
        // Prima di entrare: la coppia si riconosce dal motivo della nota, già oscurato.
        mask_notes(std::slice::from_mut(&mut p.note), secrets);
        let range = p.note.range.clone();
        match p.note.family {
            Family::ContrastoRichieste => {
                if let Some(other) = &p.other {
                    drop_lint(analysis, actions, RuleId::ContraddizioniRipetizioni, &|r| joins(r, &range, other));
                }
            }
            Family::RiferimentoOrfano => {
                if resolved(analysis, &range) {
                    continue;
                }
                drop_lint(analysis, actions, RuleId::RiferimentiNonRisolti, &|r| overlap(r, &range));
            }
            Family::VerbiVaghi => {
                drop_lint(analysis, actions, RuleId::RequisitiAttenuati, &|r| overlap(r, &range));
                // La nota del lint tiene intervallo e pulsante: cambia solo il motivo.
                if let Some(i) = lint_note(analysis, RuleId::VerbiVaghi, &|r| overlap(r, &range)) {
                    analysis.notes[i].message = p.note.message;
                    continue;
                }
            }
            _ => {}
        }
        if let Some(rule) = p.rule {
            // `LintRef` riconosce la nota dal titolo: è quello della regola, nella stessa lingua.
            let title = [Lang::It, Lang::En].map(|l| rule.title(l)).into_iter().find(|t| *t == p.note.title);
            if let Some(title) = title {
                analysis.rules.push(LintRef { range: range.clone(), title, rule });
            }
        }
        if let Some(other) = p.other {
            analysis.contrasts.push(ContrastRef { range, message: p.note.message.clone(), other });
        }
        analysis.notes.push(p.note);
        actions.push(p.action);
    }
}

/// La nota del lint in `r` va da una frase all'altra («sempre …, mai …»).
fn joins(r: &Range<usize>, a: &Range<usize>, b: &Range<usize>) -> bool {
    let last = r.end.saturating_sub(1);
    (a.contains(&r.start) && b.contains(&last)) || (b.contains(&r.start) && a.contains(&last))
}

/// Il punto ha già un riferimento risolto o una nota su quale file si intende.
fn resolved(analysis: &PromptAnalysis, range: &Range<usize>) -> bool {
    let file = |n: &PromptNote| {
        n.family == Family::FileRiferimento && overlap(&n.range, range) && !analysis.rules.iter().any(|r| names(r, n))
    };
    analysis.mentions.iter().any(|m| overlap(&m.range, range)) || analysis.notes.iter().any(file)
}

fn names(r: &LintRef, n: &PromptNote) -> bool {
    r.range == n.range && r.title == n.title
}

/// Indice della prima nota del lint di quella regola in un intervallo che va bene a `at`.
fn lint_note(analysis: &PromptAnalysis, rule: RuleId, at: &dyn Fn(&Range<usize>) -> bool) -> Option<usize> {
    analysis.notes.iter().position(|n| at(&n.range) && analysis.rules.iter().any(|r| r.rule == rule && names(r, n)))
}

fn drop_lint(analysis: &mut PromptAnalysis, actions: &mut Vec<NoteDo>, rule: RuleId, at: &dyn Fn(&Range<usize>) -> bool) {
    while let Some(i) = lint_note(analysis, rule, at) {
        let note = analysis.notes.remove(i);
        actions.remove(i);
        analysis.rules.retain(|r| r.rule != rule || !names(r, &note));
    }
}

// ---- Testo segnalato ----

/// Le due frasi di una nota su una coppia, nell'ordine del testo; altrimenti il testo segnalato.
fn excerpt(analysis: &PromptAnalysis, i: usize, text: &str) -> String {
    let Some(note) = analysis.notes.get(i) else { return String::new() };
    let of = |r: &Range<usize>| text.get(r.start.min(text.len())..r.end.min(text.len())).unwrap_or_default().to_string();
    match analysis.other_range(i) {
        Some(other) if other.start <= note.range.start => format!("{}» / «{}", of(&other), of(&note.range)),
        Some(other) => format!("{}» / «{}", of(&note.range), of(&other)),
        None => of(&note.range),
    }
}

/// Note da far aspettare mentre si scrive, nell'ordine di `analysis.notes`: quelle su due frasi
/// aspettano sull'una e sull'altra.
pub(super) fn hold_candidates(analysis: &PromptAnalysis, text: &str) -> Vec<review::Candidate> {
    let candidate = |(i, n): (usize, &PromptNote)| {
        let meta = n.review_meta();
        let key = review::NoteKey::new(meta.family, meta.severity, n.title.clone(), excerpt(analysis, i, text));
        review::Candidate::new(meta.range, key).with_other(analysis.other_range(i))
    };
    analysis.notes.iter().enumerate().map(candidate).collect()
}

/// Testo da ricordare con «Ignora». Di una coppia servono tutte e due le frasi; di un pronome la
/// frase che lo contiene, o ignorarne uno li ignorerebbe tutti. `hide` toglie i segreti noti da un
/// testo più lungo di quello segnalato.
pub(super) fn ignored_excerpt(analysis: &PromptAnalysis, i: usize, text: &str, hide: &dyn Fn(&str) -> String) -> String {
    let Some(note) = analysis.notes.get(i) else { return String::new() };
    if note.family == Family::RiferimentoOrfano {
        let sentence = review::current_sentence(text, note.range.end);
        return hide(text.get(sentence).unwrap_or_default().trim());
    }
    match analysis.other_range(i) {
        Some(_) => hide(&excerpt(analysis, i, text)),
        None => excerpt(analysis, i, text),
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

// ---- Risultati di un testo appena cambiato ----

/// Parte di `old` diversa da `new` e di quanto si sposta quello che la segue.
fn edited(old: &str, new: &str) -> (Range<usize>, isize) {
    let (a, b) = (old.as_bytes(), new.as_bytes());
    let head = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let left = a.len().min(b.len()) - head;
    let tail = a.iter().rev().zip(b.iter().rev()).take(left).take_while(|(x, y)| x == y).count();
    (head..a.len() - tail, b.len() as isize - a.len() as isize)
}

/// Risultati calcolati su `old` portati su `new`, senza quelli che toccano la parte cambiata.
pub(super) fn shifted(findings: &[Finding], against: &[Against], old: &str, new: &str) -> (Vec<Finding>, Vec<Against>) {
    let (edit, delta) = edited(old, new);
    let shift = |r: &Range<usize>| -> Option<Range<usize>> {
        // Chi continua a scrivere in fondo a una frase non perde la sua nota.
        let moved = if r.end <= edit.start {
            r.clone()
        } else if r.start >= edit.end && r.start > edit.start {
            r.start.checked_add_signed(delta)?..r.end.checked_add_signed(delta)?
        } else {
            return None;
        };
        new.get(moved.clone()).is_some().then_some(moved)
    };
    let findings = findings
        .iter()
        .filter_map(|f| {
            Some(Finding {
                range: shift(&f.range)?,
                other: match &f.other {
                    Some(o) => Some(shift(o)?),
                    None => None,
                },
                // Senza il suo posto sicuro la nota resta, ma senza pulsante.
                rewrite: f.rewrite.as_ref().and_then(|(r, t)| Some((shift(r)?, t.clone()))),
                ..f.clone()
            })
        })
        .collect();
    let against = against.iter().filter_map(|a| Some(Against { range: shift(&a.range)?, ..a.clone() })).collect();
    (findings, against)
}

/// Prosa incollata (byte) che si legge come se fosse scritta a mano: oltre è un documento.
const MAX_PASTED_PROSE: usize = 4000;

/// Tratti di `text` che l'analisi della prosa salta. Un prompt preparato altrove e incollato va letto
/// come uno scritto qui: del materiale restano fuori codice, log, dati e i blocchi di provenienza nota.
pub(super) fn unread(text: &str, pasted: &[Range<usize>], known: &[Known], material: &[Range<usize>]) -> Vec<Range<usize>> {
    let prose: Vec<Range<usize>> = segment_known(text, pasted, known)
        .into_iter()
        .filter(|(b, k)| k.is_none() && b.origin == Origin::Pasted && b.kind == BlockKind::Prose)
        .map(|(b, _)| b.range)
        .collect();
    if prose.iter().map(Range::len).sum::<usize>() > MAX_PASTED_PROSE {
        return material.to_vec();
    }
    let mut out = Vec::new();
    for m in material {
        let mut at = m.start;
        for p in prose.iter().filter(|p| p.start < m.end && m.start < p.end) {
            if at < p.start {
                out.push(at..p.start);
            }
            at = at.max(p.end);
        }
        if at < m.end {
            out.push(at..m.end);
        }
    }
    // Le righe vuote fra due paragrafi incollati non sono materiale.
    out.retain(|r| !text[r.clone()].trim().is_empty());
    out
}

#[cfg(test)]
mod tests {
    use super::super::prompt_glue::{checklist_entries, reorder_notes, to_original};
    use super::*;
    use crate::boundary::ui::explorer::NoteSeverity::{Info, Suggestion, Warning};
    use crate::entity::prompt::prose::WordFix;
    use crate::entity::prompt::review::Group;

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

    fn facts<'a>(text: &'a str) -> Facts<'a> {
        Facts { text, lang: Lang::It, disabled: &[], antecedent: false }
    }

    fn one(f: Finding, text: &str) -> ProseNote {
        notes(&[f], &facts(text)).remove(0)
    }

    fn merged(analysis: &mut PromptAnalysis, actions: &mut Vec<NoteDo>, found: Vec<ProseNote>) {
        merge(analysis, actions, found, &KnownSecrets::new());
        assert_eq!(analysis.notes.len(), actions.len());
    }

    /// Una nota del lint già in elenco.
    fn lint(rule: RuleId, family: Family, range: Range<usize>) -> (PromptAnalysis, Vec<NoteDo>) {
        let title = rule.title(Lang::It);
        let mut a = PromptAnalysis::default();
        a.notes.push(plain(family, title, range.clone()));
        a.rules.push(LintRef { range, title, rule });
        (a, vec![NoteDo::Nothing])
    }

    fn plain(family: Family, title: &str, range: Range<usize>) -> PromptNote {
        PromptNote {
            range,
            title: title.into(),
            message: "nota di prima".into(),
            severity: Suggestion,
            family,
            action: None,
            secondary_action: None,
            choices: Vec::new(),
            files: Vec::new(),
        }
    }

    // ---- Dai risultati alle note ----

    #[test]
    fn a_contrast_marks_both_sentences_and_offers_the_exception() {
        let (ban, zod) = ("Non aggiungere dipendenze", "Installa zod per la validazione");
        let end = at(DEPS, ban).end;
        let f = Finding { rewrite: Some((end..end, ", tranne zod".into())), ..contrast(DEPS, ban, zod) };
        let mut a = PromptAnalysis::default();
        let mut actions = Vec::new();
        merged(&mut a, &mut actions, notes(&[f], &facts(DEPS)));
        let n = &a.notes[0];
        assert_eq!((n.title.as_str(), n.family, n.severity), ("Richieste in contrasto", Family::ContrastoRichieste, Warning));
        assert_eq!((n.message.as_str(), n.action.as_deref()), ("il motivo", Some("Aggiungi «tranne zod»")));
        assert_eq!(&DEPS[n.range.clone()], zod);
        assert_eq!(&DEPS[a.other_range(0).expect("coppia")], ban);
        assert!(matches!(&actions[0], NoteDo::Edit { range, replacement } if *range == (end..end) && replacement == ", tranne zod"));
        // Conta fra le cose da decidere, e si può spegnere la regola.
        assert_eq!(n.review_meta().family.group(n.review_meta().severity), Group::Decide);
        assert_eq!(a.rules, [LintRef { range: n.range.clone(), title: "Richieste in contrasto", rule: RuleId::ContrastoRichieste }]);
    }

    #[test]
    fn an_unsure_contrast_is_advice_without_a_button() {
        let f = Finding { certain: false, ..contrast(DEPS, "Non aggiungere dipendenze", "Installa zod per la validazione") };
        let p = one(f, DEPS);
        assert_eq!((p.note.severity, p.note.action.clone()), (Suggestion, None));
        assert!(matches!(p.action, NoteDo::Nothing));
        assert_eq!(p.note.review_meta().family.group(p.note.review_meta().severity), Group::Advice);
    }

    #[test]
    fn every_kind_has_its_family_and_rule() {
        let text = "Ottimizza la query. Mantienila com'è. Aggiungi 100 grammi di guanciale. Ottimizza la query.";
        let cases = [
            (FindingKind::Orphan, at(text, "la com"), Family::RiferimentoOrfano, RuleId::RiferimentoOrfano),
            (FindingKind::Stray, at(text, "Aggiungi 100 grammi di guanciale"), Family::FraseEstranea, RuleId::FraseEstranea),
            (FindingKind::Vague, at(text, "Ottimizza"), Family::VerbiVaghi, RuleId::VerbiVaghi),
        ];
        for (kind, range, family, rule) in cases {
            let p = one(finding(kind, range, None), text);
            assert_eq!((p.note.family, p.rule, p.note.severity), (family, Some(rule), Suggestion), "{kind:?}");
            assert_eq!((p.note.title.as_str(), p.note.message.as_str()), (rule.title(Lang::It), "il motivo"));
            // Spenta nel workspace non esce.
            let disabled = [rule.id().to_string()];
            let f = finding(kind, 0..9, None);
            assert!(notes(&[f], &Facts { disabled: &disabled, ..facts(text) }).is_empty(), "{kind:?}");
        }
        let (first, second) = (at(text, "Ottimizza la query"), text.rfind("Ottimizza").unwrap()..text.len() - 1);
        let p = one(finding(FindingKind::Repetition, second.clone(), Some(first)), text);
        assert_eq!((p.note.family, p.note.action.as_deref()), (Family::RipetizioneRichieste, Some("Togli questa frase")));
        assert!(matches!(p.action, NoteDo::Edit { ref range, ref replacement } if replacement.is_empty() && text[range.clone()] == text[second.start - 1..]));
    }

    #[test]
    fn a_pronoun_is_fine_with_a_reply_or_an_attachment() {
        let f = [finding(FindingKind::Orphan, 0..3, None)];
        assert_eq!(notes(&f, &facts("Lo sposti")).len(), 1);
        assert!(notes(&f, &Facts { antecedent: true, ..facts("Lo sposti") }).is_empty());
    }

    #[test]
    fn the_message_says_how_a_typo_was_read() {
        let text = "nn aggiungere dipendenze. Installa zod.";
        let fix = |from: &str, to: &str| WordFix { range: 0..2, from: from.into(), to: to.into() };
        let f = Finding { fixes: vec![fix("nn", "non")], ..contrast(text, "nn aggiungere dipendenze", "Installa zod") };
        assert_eq!(one(f.clone(), text).note.message, "il motivo «nn» è letto come «non».");
        let many = Finding { fixes: ["a", "b", "c", "d"].map(|w| fix(w, "x")).to_vec(), ..f };
        assert_eq!(one(many, text).note.message.matches("letto come").count(), MAX_FIXES);
    }

    #[test]
    fn broken_ranges_are_dropped() {
        let text = "è così";
        assert!(notes(&[finding(FindingKind::Stray, 0..1, None), finding(FindingKind::Stray, 3..99, None)], &facts(text)).is_empty());
    }

    // ---- Doppioni ----

    #[test]
    fn a_contrast_replaces_always_never_of_the_lint_on_the_same_pair() {
        let text = "Usa sempre i tab. Scrivi il test. Non usare mai i tab.";
        let (first, second) = ("Usa sempre i tab", "Non usare mai i tab");
        let span = at(text, "sempre").start..at(text, "mai").end;
        let (mut a, mut actions) = lint(RuleId::ContraddizioniRipetizioni, Family::Contraddizioni, span.clone());
        merged(&mut a, &mut actions, notes(&[contrast(text, first, second)], &facts(text)));
        assert_eq!(a.notes.iter().map(|n| n.family).collect::<Vec<_>>(), [Family::ContrastoRichieste]);
        assert_eq!(a.rules.len(), 1);
        // Su altre frasi restano tutte e due.
        let (mut a, mut actions) = lint(RuleId::ContraddizioniRipetizioni, Family::Contraddizioni, span);
        merged(&mut a, &mut actions, notes(&[contrast(text, first, "Scrivi il test")], &facts(text)));
        assert_eq!(a.notes.len(), 2);
    }

    #[test]
    fn an_orphan_replaces_the_unresolved_reference_but_not_a_known_file() {
        let text = "Aggiorna quel file e poi mantienilo.";
        let range = at(text, "quel file");
        let f = || notes(&[finding(FindingKind::Orphan, range.clone(), None)], &facts(text));
        let (mut a, mut actions) = lint(RuleId::RiferimentiNonRisolti, Family::FileRiferimento, range.clone());
        merged(&mut a, &mut actions, f());
        assert_eq!(a.notes.iter().map(|n| n.family).collect::<Vec<_>>(), [Family::RiferimentoOrfano]);
        // Il file è già riconosciuto, o la finestra chiede già quale.
        let mut a = PromptAnalysis { mentions: vec![plain(Family::Menzione, "src/a.rs", range.clone())], ..Default::default() };
        merged(&mut a, &mut Vec::new(), f());
        assert!(a.notes.is_empty());
        let mut a = PromptAnalysis { notes: vec![plain(Family::FileRiferimento, "Quale file?", range.clone())], ..Default::default() };
        merged(&mut a, &mut vec![NoteDo::Nothing], f());
        assert_eq!(a.notes.iter().map(|n| n.title.as_str()).collect::<Vec<_>>(), ["Quale file?"]);
    }

    #[test]
    fn a_vague_verb_keeps_one_note_with_the_better_reason() {
        let text = "Ottimizza la query.";
        let f = || notes(&[finding(FindingKind::Vague, 0..9, None)], &facts(text));
        let (mut a, mut actions) = lint(RuleId::VerbiVaghi, Family::VerbiVaghi, 0..9);
        merged(&mut a, &mut actions, f());
        assert_eq!((a.notes.len(), a.notes[0].message.as_str()), (1, "il motivo"));
        let (mut a, mut actions) = lint(RuleId::RequisitiAttenuati, Family::RequisitiAttenuati, 3..12);
        merged(&mut a, &mut actions, f());
        assert_eq!(a.notes.iter().map(|n| n.family).collect::<Vec<_>>(), [Family::VerbiVaghi]);
    }

    #[test]
    fn risky_operations_stay() {
        let text = "Non cancellare le righe. Cancella le righe vecchie.";
        let (mut a, mut actions) = lint(RuleId::OperazioneRischiosa, Family::OperazioneRischiosa, at(text, "Cancella le righe vecchie"));
        merged(&mut a, &mut actions, notes(&[contrast(text, "Non cancellare le righe", "Cancella le righe vecchie")], &facts(text)));
        assert_eq!(a.notes.len(), 2);
    }

    // ---- Come le altre note ----

    #[test]
    fn a_secret_is_hidden_and_the_pair_survives() {
        let mut secrets = KnownSecrets::new();
        secrets.push("DB_PASSWORD", "estate2024");
        let text = "Usa la password estate2024. Non usare estate2024.";
        let f = Finding { reason: "Prima «estate2024», poi no.".into(), ..contrast(text, "Usa la password estate2024", "Non usare estate2024") };
        let (mut a, mut actions) = (PromptAnalysis::default(), Vec::new());
        merge(&mut a, &mut actions, notes(&[f], &facts(text)), &secrets);
        assert!(!a.notes[0].message.contains("estate2024"), "{}", a.notes[0].message);
        assert!(a.other_range(0).is_some());
        // Nemmeno quello che si ricorda nel workspace.
        let entries = checklist_entries(&a, text, &secrets);
        assert!(entries[0].2 && !format!("{:?}", entries[0].1).contains("estate2024"));
    }

    #[test]
    fn both_sentences_go_back_to_the_original_text() {
        // Nel «Prima» c'è un titolo vuoto di 10 byte fra la prima e la seconda frase.
        let removed = std::slice::from_ref(&(27..37));
        let end = at(DEPS, "Non aggiungere dipendenze").end;
        let f = Finding { rewrite: Some((end..end, ", tranne zod".into())), ..contrast(DEPS, "Non aggiungere dipendenze", "Installa zod per la validazione") };
        let (mut a, mut actions) = (PromptAnalysis::default(), Vec::new());
        merged(&mut a, &mut actions, notes(&[f], &facts(DEPS)));
        let clean = a.notes[0].range.clone();
        to_original(&mut a, &mut actions, removed);
        assert_eq!(a.notes[0].range, clean.start + 10..clean.end + 10);
        assert_eq!(a.other_range(0), Some(0..end));
        assert_eq!(a.rules[0].range, a.notes[0].range);
        assert!(matches!(&actions[0], NoteDo::Edit { range, .. } if *range == (end..end)));
    }

    #[test]
    fn the_pair_follows_its_note_when_notes_are_sorted() {
        let mut a = PromptAnalysis { notes: vec![plain(Family::Enfasi, "Enfasi", 0..3)], ..Default::default() };
        let mut actions = vec![NoteDo::Nothing];
        merged(&mut a, &mut actions, notes(&[contrast(DEPS, "Non aggiungere dipendenze", "Installa zod per la validazione")], &facts(DEPS)));
        reorder_notes(&mut a.notes, &mut actions);
        assert_eq!(a.notes[0].family, Family::ContrastoRichieste);
        assert!(a.other_range(0).is_some() && a.other_range(1).is_none());
    }

    #[test]
    fn a_pair_waits_while_either_sentence_is_being_written() {
        let mut a = PromptAnalysis::default();
        merged(&mut a, &mut Vec::new(), notes(&[contrast(DEPS, "Non aggiungere dipendenze", "Installa zod per la validazione")], &facts(DEPS)));
        let candidates = hold_candidates(&a, DEPS);
        for (part, held) in [("Non agg", true), ("Rinomina", false), ("Installa", true)] {
            let hold = review::HoldState::default().apply(&candidates, DEPS, at(DEPS, part).end, false);
            assert_eq!(hold.held.len() == 1, held, "{part}");
        }
    }

    #[test]
    fn ignoring_remembers_both_sentences_or_the_whole_one() {
        let mut a = PromptAnalysis::default();
        let text = "Non aggiungere dipendenze. Mantienila uguale. Installa zod.";
        let found = [
            contrast(text, "Non aggiungere dipendenze", "Installa zod"),
            finding(FindingKind::Orphan, at(text, "la uguale"), None),
            Finding { reason: "altro motivo".into(), ..finding(FindingKind::Stray, at(text, "Installa zod"), None) },
        ];
        merged(&mut a, &mut Vec::new(), notes(&found, &facts(text)));
        let excerpt = |i| ignored_excerpt(&a, i, text, &|s| s.to_string());
        assert_eq!(excerpt(0), "Non aggiungere dipendenze» / «Installa zod");
        assert_eq!(excerpt(1), "Mantienila uguale.");
        assert_eq!(excerpt(2), "Installa zod");
        // Si ricordano nel workspace come le note del lint.
        let entries = checklist_entries(&a, text, &KnownSecrets::new());
        assert!(entries.iter().all(|(_, _, remember)| *remember));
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

    // ---- Testo appena cambiato ----

    #[test]
    fn results_move_with_the_text_until_the_next_analysis() {
        let end = at(DEPS, "Non aggiungere dipendenze").end;
        let f = Finding { rewrite: Some((end..end, ", tranne zod".into())), ..contrast(DEPS, "Non aggiungere dipendenze", "Installa zod per la validazione") };
        let a = Against { range: at(DEPS, "Rinomina il campo"), reason: "r".into(), rule: "x".into(), file: "CLAUDE.md".into(), line: 0, col: 0 };
        let new = DEPS.replace("il campo", "il campo `à`");
        let (moved, against) = shifted(&[f.clone()], &[a.clone()], DEPS, &new);
        assert_eq!(&new[moved[0].range.clone()], "Installa zod per la validazione");
        assert_eq!(&new[moved[0].other.clone().unwrap()], "Non aggiungere dipendenze");
        assert!(moved[0].rewrite.is_some());
        assert_eq!(against.len(), 1, "si scrive in fondo alla frase");
        assert!(shifted(&[], &[a.clone()], DEPS, &DEPS.replace("Rinomina", "Sposta")).1.is_empty(), "la frase è cambiata");
        // Scrivere in una delle due frasi toglie la nota.
        for changed in [DEPS.replace("zod", "zoo"), DEPS.replace("Non aggiungere", "Aggiungi")] {
            assert!(shifted(&[f.clone()], &[], DEPS, &changed).0.is_empty(), "{changed}");
        }
        let same = shifted(&[f], &[a], DEPS, DEPS);
        assert_eq!((same.0.len(), same.1.len()), (1, 1));
    }

    // ---- File di istruzioni ----

    fn against(range: Range<usize>, rule: &str, file: &str, line: u32) -> Against {
        Against { range, reason: "Qui invece lo chiedi.".into(), rule: rule.into(), file: file.into(), line, col: 2 }
    }

    #[test]
    fn a_rule_of_the_file_is_quoted_with_its_place() {
        let home = Path::new(r"C:\Users\x");
        let found = [against(0..4, "Non fare\n  push", "CLAUDE.md", 11), against(5..9, "Usa npm", "~/.claude/CLAUDE.md", 0)];
        let out = against_notes(&found, &[], Some(home));
        let n = &out[0].note;
        assert_eq!((n.severity, n.family, n.action.clone()), (Info, Family::ConflittoIstruzioni, None));
        assert_eq!(n.message, "Qui invece lo chiedi. In CLAUDE.md:12 c'è scritto «Non fare push».");
        let link = n.files[0].as_ref().expect("collegamento");
        assert_eq!((link.label.as_str(), link.spot.path.as_str(), link.spot.line, link.spot.col), ("CLAUDE.md:12", "CLAUDE.md", Some(11), 2));
        assert_eq!(out[1].note.files[0].as_ref().unwrap().spot.path, r"C:\Users\x/.claude/CLAUDE.md");
        let (mut a, mut actions) = (PromptAnalysis::default(), Vec::new());
        merged(&mut a, &mut actions, out);
        assert!(a.contrasts.is_empty() && a.rules.is_empty());
        // Se il motivo cita già la regola, resta solo il posto.
        let told = Against { reason: "«non fare push» lo vieta, qui invece lo chiedi.".into(), ..found[0].clone() };
        assert_eq!(against_notes(&[told], &[], None)[0].note.message, "«non fare push» lo vieta, qui invece lo chiedi. È in CLAUDE.md:12.");
    }

    #[test]
    fn rules_give_few_notes_without_repeating() {
        // La stessa regola in due file conta una volta.
        let twice = [against(0..4, "Non fare push", "CLAUDE.md", 0), against(0..4, "non fare  push", "AGENTS.md", 3)];
        assert_eq!(against_notes(&twice, &[], None).len(), 1);
        let many: Vec<Against> = (0..9).map(|i| against(0..4, &format!("Regola {i}"), "CLAUDE.md", i)).collect();
        assert_eq!(against_notes(&many, &[], None).len(), MAX_AGAINST);
        // C'è già una nota su quel file e su quella frase.
        let mut present = plain(Family::ConflittoIstruzioni, "Conflitto con le istruzioni", 2..9);
        present.message = "CLAUDE.md dice di usare npm.".into();
        assert!(against_notes(&twice[..1], &[present.clone()], None).is_empty());
        present.range = 5..9;
        assert_eq!(against_notes(&twice[..1], &[present], None).len(), 1);
    }

    #[test]
    fn long_texts_are_cut_on_a_word() {
        assert_eq!(short("uno  due\ntre", 40), "uno due tre");
        assert_eq!(short("uno due, tre quattro", 9), "uno due…");
    }

    #[test]
    fn a_pasted_prompt_is_read_and_pasted_code_is_not() {
        let prompt = "Prepara l'esportazione mensile degli ordini.\n\nIl report deve essere anonimo.\n\nMostra il nome del cliente in ogni riga del report.";
        let whole = std::slice::from_ref(&(0..prompt.len())).to_vec();
        assert!(unread(prompt, &whole, &[], &whole).is_empty());
        // Con una riga scritta sotto non cambia.
        let more = format!("{prompt}\n\nAggiungi i test.");
        assert!(unread(&more, &whole, &[], &whole).is_empty());
        let code = "fn main() {\n    let x = 1;\n    println!(\"{x}\");\n}\n";
        let text = format!("Correggi questo.\n\n{code}");
        let pasted = [text.len() - code.len()..text.len()];
        let kept: usize = unread(&text, &pasted, &[], &pasted).iter().map(Range::len).sum();
        assert!(kept + 2 >= code.len(), "{kept}");
        // Un documento lungo resta materiale.
        let long = "Il cliente racconta come usa il programma ogni giorno. ".repeat(100);
        let all = std::slice::from_ref(&(0..long.len())).to_vec();
        assert_eq!(unread(&long, &all, &[], &all), all);
    }
}
