//! Finestra del prompt: collegamento dalla descrizione a parole ai file probabili (#147, I-12).
//!
//! La logica pura delle fonti (ricerca letterale, tabelle di traduzione, titoli della
//! documentazione, co-occorrenze dallo storico) sta in `entity::prompt::describe`; la ricerca
//! sull'indice del workspace sta in `boundary::system::index` su un thread di background, così il
//! thread UI non aspetta mai.
//!
//! I file proposti restano **probabili**: compaiono come note cliccabili («Usa» / «Scegli» con
//! anteprima del file nella scheda) ed entrano nel «Dopo» soltanto dopo un click, ricordato per
//! la sessione tramite `PromptTermsState`.

use super::App;
use super::prompt_refs_glue::{Found, RefAction, link, mention_note};
use crate::boundary::system::index::{DescribeHandle, DescribeRequest};
use crate::boundary::ui::explorer::{NoteSeverity, PromptNote};
use crate::entity::i18n::{fill, tr};
use crate::entity::prompt::describe::{HistoryEntry, Proposal, Provenance};
use crate::entity::prompt::emit;
use crate::entity::prompt::glossary::{TermKind, extract_terms, normalize};
use crate::entity::prompt::resolve::{Candidate, CandidateKind};
use crate::entity::prompt::review::Family;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::PathBuf;

/// Candidati mostrati al massimo per una singola frase.
const MAX_GROUP_CANDIDATES: usize = 8;

/// Stato della ricerca descrittiva asincrona per la finestra del prompt.
#[derive(Default)]
pub(super) struct DescribeState {
    /// Radice, testo scritto a mano e revisione dello storico dell'ultima ricerca avviata.
    key: Option<(String, String, u64)>,
    handle: Option<DescribeHandle>,
    proposals: Vec<Proposal>,
    history_rev: u64,
}

impl DescribeState {
    /// Dimentica i risultati correnti (apertura finestra, cambio workspace, invio).
    pub(super) fn forget(&mut self) {
        self.key = None;
        self.handle = None;
        self.proposals.clear();
    }

    /// Il testo è cambiato: la ricerca in corso si ferma. I risultati trovati restano finché non
    /// arrivano quelli nuovi.
    pub(super) fn interrupt(&mut self) {
        if self.handle.take().is_some() {
            self.key = None;
        }
    }

    /// Segnala che lo storico dei prompt è cambiato: alla prossima analisi si riesegue la ricerca.
    pub(super) fn bump_history(&mut self) {
        self.history_rev = self.history_rev.wrapping_add(1);
    }
}

impl App {
    /// Risultati arrivati dal thread dell'indice; `true` se il «Dopo» va ricalcolato.
    pub(super) fn prompt_describe_arrived(&mut self) -> bool {
        let Some(handle) = &self.prompt.describe.handle else { return false };
        let Some(proposals) = handle.take() else { return false };
        self.prompt.describe.proposals = proposals;
        self.prompt.describe.handle = None;
        true
    }

    /// Avvia o applica la ricerca descrittiva per la parte scritta a mano di `text`.
    pub(super) fn prompt_describe_apply(
        &mut self,
        root: &str,
        text: &str,
        pasted: &[Range<usize>],
        files: &[String],
        cited: &mut Vec<String>,
        out: &mut Found,
    ) {
        let written = mask_pasted_bytes(text, pasted);
        if written.trim().is_empty() {
            self.prompt.describe.forget();
            return;
        }
        let key = (root.to_string(), written.clone(), self.prompt.describe.history_rev);
        let stale = self.prompt.describe.key.as_ref() != Some(&key);
        if stale && self.prompt.writing {
            // La ricerca legge tutto il progetto: parte quando ci si ferma. Intanto restano a vista
            // i file già trovati per le parole che ci sono ancora.
            self.prompt.postponed = true;
        } else if stale {
            let history = self.prompt_describe_history(root);
            let handle = self.idx.registry.describe(DescribeRequest {
                root: PathBuf::from(root),
                prompt: written,
                history,
            });
            self.prompt.describe.key = Some(key);
            self.prompt.describe.handle = Some(handle);
        }
        let written = mask_pasted_bytes(text, pasted);
        let proposals = still_cited(&self.prompt.describe.proposals, &written);
        if proposals.is_empty() {
            return;
        }
        apply_proposals(text, pasted, &proposals, files, cited, out, |mention| {
            self.prompt_terms_choice_by_name(root, mention)
        });
    }

    /// Voci dello storico dei prompt del workspace attivo, se già caricate.
    fn prompt_describe_history(&self, root: &str) -> Vec<HistoryEntry> {
        let Some((cwd, data)) = &self.prompt.past.current else { return Vec::new() };
        if cwd != root {
            return Vec::new();
        }
        data.records
            .iter()
            .filter_map(|r| {
                let prompt = r.text.as_deref().filter(|t| !t.trim().is_empty())?;
                (!r.files.is_empty()).then(|| HistoryEntry {
                    prompt: prompt.to_string(),
                    files: r.files.clone(),
                })
            })
            .collect()
    }
}

/// Le proposte di una ricerca precedente che valgono ancora: quelle nate da parole citate alla
/// lettera solo se le parole ci sono ancora.
fn still_cited(proposals: &[Proposal], written: &str) -> Vec<Proposal> {
    let cited = |p: &&Proposal| match p.provenance {
        Provenance::Label | Provenance::Translation => find_ci_phrase(written, &p.term).is_some(),
        Provenance::Documentation | Provenance::History => true,
    };
    proposals.iter().filter(cited).cloned().collect()
}

/// Maschera i tratti incollati con spazi mantenendo identici gli offset in byte del testo scritto.
fn mask_pasted_bytes(text: &str, pasted: &[Range<usize>]) -> String {
    if pasted.is_empty() {
        return text.to_string();
    }
    let mut bytes = text.as_bytes().to_vec();
    let len = bytes.len();
    for r in pasted {
        let mut s = r.start.min(len);
        let mut e = r.end.min(len);
        while s < len && !text.is_char_boundary(s) {
            s += 1;
        }
        while e > s && !text.is_char_boundary(e) {
            e -= 1;
        }
        for b in &mut bytes[s..e] {
            if *b != b'\n' && *b != b'\r' {
                *b = b' ';
            }
        }
    }
    String::from_utf8(bytes).unwrap_or_else(|_| text.to_string())
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum GroupKey {
    Term(String),
    Doc(String),
    History(String),
}

struct Group<'a> {
    key: GroupKey,
    items: Vec<&'a Proposal>,
    max_score: u32,
}

/// Trasforma le proposte di `describe::resolve` in note cliccabili (o riferimenti già scelti).
pub(super) fn apply_proposals(
    text: &str,
    pasted: &[Range<usize>],
    proposals: &[Proposal],
    workspace_files: &[String],
    cited: &mut Vec<String>,
    out: &mut Found,
    mut lookup_choice: impl FnMut(&str) -> Option<Candidate>,
) {
    if proposals.is_empty() {
        return;
    }
    let written = mask_pasted_bytes(text, pasted);

    // Raggruppa per frase (etichette/traduzioni), documento (documentazione) o parole (storico).
    let mut groups: Vec<Group<'_>> = Vec::new();
    let mut index_of: HashMap<GroupKey, usize> = HashMap::new();
    let mut resolved_paths: Vec<String> = Vec::with_capacity(proposals.len());

    for p in proposals {
        let resolved_path = if p.provenance == Provenance::History {
            match resolve_history_path(&p.path, workspace_files) {
                Some(path) => path,
                None => continue,
            }
        } else {
            p.path.clone()
        };
        resolved_paths.push(resolved_path);
    }

    let mut path_idx = 0usize;
    for p in proposals {
        if p.provenance == Provenance::History && resolve_history_path(&p.path, workspace_files).is_none() {
            continue;
        }
        let _ = path_idx;
        path_idx += 1;

        let key = match p.provenance {
            Provenance::Label | Provenance::Translation => GroupKey::Term(p.term.to_lowercase()),
            Provenance::Documentation => GroupKey::Doc(
                p.origin
                    .as_ref()
                    .map(|o| o.to_lowercase())
                    .unwrap_or_else(|| p.term.to_lowercase()),
            ),
            Provenance::History => GroupKey::History(p.term.to_lowercase()),
        };
        if let Some(&idx) = index_of.get(&key) {
            let g = &mut groups[idx];
            g.max_score = g.max_score.max(p.score);
            g.items.push(p);
        } else {
            let idx = groups.len();
            index_of.insert(key.clone(), idx);
            groups.push(Group { key, items: vec![p], max_score: p.score });
        }
    }

    groups.sort_by(|a, b| b.max_score.cmp(&a.max_score));

    for group in groups {
        let (range, mention) = find_group_span(text, &written, &group);
        if !range.is_empty()
            && (out.resolved.iter().any(|r| r.start < range.end && range.start < r.end)
                || out.notes.iter().any(|(n, _)| n.range == range))
        {
            continue;
        }

        let mut seen_cand: HashSet<(String, Option<u32>)> = HashSet::new();
        let mut candidates: Vec<Candidate> = Vec::new();
        for p in &group.items {
            let path = if p.provenance == Provenance::History {
                match resolve_history_path(&p.path, workspace_files) {
                    Some(path) => path,
                    None => continue,
                }
            } else {
                p.path.clone()
            };
            let line0 = p.line.map(|l| l.saturating_sub(1));
            if !seen_cand.insert((path.clone(), line0)) {
                continue;
            }
            candidates.push(Candidate {
                name: p.term.clone(),
                file: Some(path),
                line: line0,
                col: 0,
                kind: CandidateKind::File,
            });
            if candidates.len() >= MAX_GROUP_CANDIDATES {
                break;
            }
        }
        if candidates.is_empty() {
            continue;
        }

        // Se l'utente ha già cliccato un candidato in questa sessione, entra nel «Dopo».
        if let Some(chosen) = lookup_choice(&mention) {
            if let Some(path) = &chosen.file {
                if !cited.contains(path) {
                    cited.push(path.clone());
                }
                out.files.push(path.clone());
            }
            if !range.is_empty() {
                out.resolved.push(range.clone());
                if let Some(l) = link(&chosen) {
                    out.mentions.push(mention_note(range, l));
                }
            }
            out.references.push(emit::Reference::code(&mention, chosen.label()));
            continue;
        }

        // Risultato ancora probabile: solo elenco/scheda cliccabile, MAI in `out.references`.
        out.files.extend(candidates.iter().filter_map(|c| c.file.clone()));
        let origin_text = origin_summary(&group);
        if candidates.len() == 1 {
            let c = candidates.into_iter().next().unwrap();
            let note = PromptNote {
                range,
                title: tr("Nome non trovato").to_string(),
                message: fill("«{}» potrebbe riferirsi a {} ({})", &[&mention, &c.label(), &origin_text]),
                severity: NoteSeverity::Suggestion,
                family: Family::FileProbabile,
                action: Some(tr("Usa").to_string()),
                secondary_action: None,
                choices: Vec::new(),
                files: vec![link(&c)],
            };
            out.notes.push((note, RefAction::Use(mention, c)));
        } else {
            let note = PromptNote {
                range,
                title: tr("Quale file intendi?").to_string(),
                message: fill(
                    "«{}» si trova in {} punti ({})",
                    &[&mention, &candidates.len().to_string(), &origin_text],
                ),
                severity: NoteSeverity::Suggestion,
                family: Family::FileProbabile,
                action: Some(tr("Scegli").to_string()),
                secondary_action: None,
                choices: candidates.iter().map(Candidate::label).collect(),
                files: candidates.iter().map(link).collect(),
            };
            out.notes.push((note, RefAction::Choose(mention, candidates)));
        }
    }
}

/// Verifica e risolve un percorso citato dallo storico rispetto ai file del workspace.
fn resolve_history_path(path: &str, workspace_files: &[String]) -> Option<String> {
    if workspace_files.is_empty() {
        return Some(path.to_string());
    }
    if let Some(exact) = workspace_files.iter().find(|f| *f == path) {
        return Some(exact.clone());
    }
    if !path.contains('/') {
        let suffix = format!("/{path}");
        let mut matches = workspace_files.iter().filter(|f| f.ends_with(&suffix));
        if let (Some(first), None) = (matches.next(), matches.next()) {
            return Some(first.clone());
        }
    }
    None
}

/// Descrizione leggibile della fonte del gruppo.
fn origin_summary(group: &Group<'_>) -> String {
    let first = group.items[0];
    let label = tr(first.provenance.label());
    match (first.provenance, &first.origin) {
        (Provenance::Translation | Provenance::Documentation, Some(origin)) => format!("{label}: {origin}"),
        _ => label.to_string(),
    }
}

/// Trova il tratto di `written` (e di `text`) a cui riferire la nota e la chiave della menzione.
fn find_group_span(text: &str, written: &str, group: &Group<'_>) -> (Range<usize>, String) {
    let primary = group.items[0].term.clone();
    match &group.key {
        GroupKey::Term(_) => {
            for p in &group.items {
                if let Some(r) = find_ci_phrase(written, &p.term) {
                    return (r.clone(), text[r].to_string());
                }
            }
            (0..0, primary)
        }
        GroupKey::Doc(_) | GroupKey::History(_) => {
            let mut want_words: HashSet<String> = HashSet::new();
            for p in &group.items {
                for w in split_words(&p.term) {
                    want_words.insert(w.to_lowercase());
                }
            }
            // Cerca il gruppo nominale nel prompt che condivide più parole con i titoli/parole.
            let mut best_ng: Option<(usize, Range<usize>)> = None;
            for t in extract_terms(written) {
                if t.kind != TermKind::NounGroup {
                    continue;
                }
                let norm_words: Vec<String> = normalize(&t.text)
                    .split_whitespace()
                    .map(str::to_string)
                    .collect();
                let overlap = norm_words
                    .iter()
                    .filter(|w| want_words.contains(w.as_str()) || want_words.iter().any(|x| normalize(x) == **w))
                    .count();
                if overlap == 0 {
                    continue;
                }
                if let Some(r) = find_ci_phrase(written, &t.text) {
                    if best_ng.as_ref().is_none_or(|(b, _)| overlap > *b) {
                        best_ng = Some((overlap, r));
                    }
                }
            }
            if let Some((_, r)) = best_ng {
                return (r.clone(), text[r].to_string());
            }
            for p in &group.items {
                if let Some(r) = find_ci_phrase(written, &p.term) {
                    return (r.clone(), text[r].to_string());
                }
            }
            for w in split_words(&primary) {
                if w.chars().count() >= 3 {
                    if let Some(r) = find_ci_phrase(written, w) {
                        return (r.clone(), text[r].to_string());
                    }
                }
            }
            (0..0, primary)
        }
    }
}

fn split_words(s: &str) -> Vec<&str> {
    s.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect()
}

/// Cerca `needle` in `hay` senza distinguere maiuscole/minuscole, restituendo i byte esatti
/// in `hay` (ai confini di parola).
fn find_ci_phrase(hay: &str, needle: &str) -> Option<Range<usize>> {
    let n_chars: Vec<char> = needle.trim().chars().collect();
    if n_chars.is_empty() {
        return None;
    }
    let h_indices: Vec<(usize, char)> = hay.char_indices().collect();
    if h_indices.len() < n_chars.len() {
        return None;
    }
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    for i in 0..=h_indices.len() - n_chars.len() {
        let matched = h_indices[i..i + n_chars.len()]
            .iter()
            .zip(&n_chars)
            .all(|((_, hc), nc)| hc.to_lowercase().eq(nc.to_lowercase()));
        if !matched {
            continue;
        }
        let start = h_indices[i].0;
        let end_idx = i + n_chars.len();
        let end = h_indices.get(end_idx).map_or(hay.len(), |(p, _)| *p);
        let before_ok = i == 0 || !is_word(h_indices[i - 1].1);
        let after_ok = end_idx == h_indices.len() || !is_word(h_indices[end_idx].1);
        if before_ok && after_ok {
            return Some(start..end);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn proposal(path: &str, line: Option<u32>, provenance: Provenance, term: &str, origin: Option<&str>, score: u32) -> Proposal {
        Proposal {
            path: path.to_string(),
            line,
            provenance,
            term: term.to_string(),
            origin: origin.map(str::to_string),
            score,
        }
    }

    #[test]
    fn while_writing_only_proposals_still_in_the_text_stay() {
        let old = [
            proposal("src/a.tsx", None, Provenance::Label, "Salva bozza", None, 90),
            proposal("src/b.tsx", None, Provenance::Translation, "Esporta", None, 80),
            proposal("docs/c.md", None, Provenance::Documentation, "bozze", None, 70),
        ];
        let paths = |text: &str| still_cited(&old, text).into_iter().map(|p| p.path).collect::<Vec<_>>();
        assert_eq!(paths("il pulsante salva bozza e poi esporta"), ["src/a.tsx", "src/b.tsx", "docs/c.md"]);
        assert_eq!(paths("il pulsante salva"), ["docs/c.md"], "le parole citate non ci sono più");
    }

    #[test]
    fn literal_label_without_translation_tables_stays_probable_until_clicked() {
        let text = "il pulsante Salva bozza non salva";
        let proposals = vec![proposal(
            "src/components/Editor.tsx",
            Some(3),
            Provenance::Label,
            "Salva bozza",
            None,
            100,
        )];
        let files = vec!["src/components/Editor.tsx".to_string(), "package.json".to_string()];
        let mut cited = Vec::new();
        let mut out = Found::default();
        apply_proposals(text, &[], &proposals, &files, &mut cited, &mut out, |_| None);

        // Non entra nel «Dopo» finché non viene cliccato.
        assert!(out.references.is_empty());
        assert!(out.resolved.is_empty());
        assert_eq!(out.notes.len(), 1);
        let (note, action) = &out.notes[0];
        assert_eq!(&text[note.range.clone()], "Salva bozza");
        assert_eq!(note.action.as_deref(), Some("Usa"));
        let RefAction::Use(mention, chosen) = action.clone() else { panic!("atteso RefAction::Use") };
        assert_eq!(chosen.label(), "src/components/Editor.tsx:3");

        // Dopo il click: entra nei riferimenti («Dopo») e sparisce la nota.
        let mut cited2 = Vec::new();
        let mut out2 = Found::default();
        apply_proposals(text, &[], &proposals, &files, &mut cited2, &mut out2, |m| {
            (m == mention).then(|| chosen.clone())
        });
        assert!(out2.notes.is_empty());
        assert_eq!(out2.references, vec![emit::Reference::code("Salva bozza", "src/components/Editor.tsx:3")]);
        assert_eq!(out2.mentions.len(), 1);
        assert_eq!(cited2, vec!["src/components/Editor.tsx"]);
    }

    #[test]
    fn translation_proposals_group_into_choose_and_enter_after_on_click() {
        let text = "the Detach into a window item does nothing";
        let proposals = vec![
            proposal(
                "src/boundary/ui/explorer/mod.rs",
                Some(1967),
                Provenance::Translation,
                "Detach into a window",
                Some("src/entity/i18n.rs:571"),
                95,
            ),
            proposal(
                "src/boundary/ui/explorer/mod.rs",
                Some(2633),
                Provenance::Translation,
                "Detach into a window",
                Some("src/entity/i18n.rs:571"),
                95,
            ),
        ];
        let files = vec!["src/boundary/ui/explorer/mod.rs".into(), "src/entity/i18n.rs".into()];
        let mut cited = Vec::new();
        let mut out = Found::default();
        apply_proposals(text, &[], &proposals, &files, &mut cited, &mut out, |_| None);

        assert!(out.references.is_empty());
        assert_eq!(out.notes.len(), 1);
        let (note, action) = &out.notes[0];
        assert_eq!(&text[note.range.clone()], "Detach into a window");
        assert_eq!(note.choices, vec!["src/boundary/ui/explorer/mod.rs:1967", "src/boundary/ui/explorer/mod.rs:2633"]);
        assert!(note.message.contains("src/entity/i18n.rs:571"), "{}", note.message);
        let RefAction::Choose(mention, cands) = action.clone() else { panic!("atteso Choose") };

        // Scelta del primo candidato -> entra nel «Dopo» con il numero di riga esatto.
        let mut cited2 = Vec::new();
        let mut out2 = Found::default();
        apply_proposals(text, &[], &proposals, &files, &mut cited2, &mut out2, |m| {
            (m == mention).then(|| cands[0].clone())
        });
        assert!(out2.notes.is_empty());
        assert_eq!(
            out2.references,
            vec![emit::Reference::code("Detach into a window", "src/boundary/ui/explorer/mod.rs:1967")]
        );
    }

    #[test]
    fn documentation_proposals_from_same_doc_group_on_noun_phrase() {
        let text = "il pannello del consumo non si aggiorna";
        let proposals = vec![
            proposal(
                "src/boundary/ui/usage_panel.rs",
                Some(1),
                Provenance::Documentation,
                "Pannello consumo",
                Some("docs/kb/consumo.md"),
                86,
            ),
            proposal(
                "src/boundary/system/usage.rs",
                Some(1),
                Provenance::Documentation,
                "Barra del consumo",
                Some("docs/kb/consumo.md"),
                78,
            ),
        ];
        let files = vec!["src/boundary/ui/usage_panel.rs".into(), "src/boundary/system/usage.rs".into()];
        let mut cited = Vec::new();
        let mut out = Found::default();
        apply_proposals(text, &[], &proposals, &files, &mut cited, &mut out, |_| None);

        assert!(out.references.is_empty());
        assert_eq!(out.notes.len(), 1);
        let (note, _) = &out.notes[0];
        assert_eq!(&text[note.range.clone()], "pannello del consumo");
        assert_eq!(note.choices, vec!["src/boundary/ui/usage_panel.rs:1", "src/boundary/system/usage.rs:1"]);
        assert!(note.message.contains("docs/kb/consumo.md"), "{}", note.message);
    }

    #[test]
    fn history_cooccurrence_filters_missing_files_and_resolves_bare_names() {
        let text = "controlla il pannello consumo";
        let proposals = vec![
            proposal("usage.rs", None, Provenance::History, "pannello consumo", Some("storico dei prompt"), 50),
            proposal("vecchio.rs", None, Provenance::History, "pannello consumo", Some("storico dei prompt"), 40),
        ];
        let files = vec!["src/boundary/system/usage.rs".into()];
        let mut cited = Vec::new();
        let mut out = Found::default();
        apply_proposals(text, &[], &proposals, &files, &mut cited, &mut out, |_| None);

        assert!(out.references.is_empty());
        assert_eq!(out.notes.len(), 1);
        let (note, action) = &out.notes[0];
        assert_eq!(note.title, "Nome non trovato");
        assert!(matches!(action, RefAction::Use(_, c) if c.label() == "src/boundary/system/usage.rs"));
    }

    #[test]
    fn pasted_text_is_masked_preserving_written_byte_offsets() {
        let log = "il pulsante Salva bozza\n";
        let text = format!("{log}la voce Stacca in una finestra non funziona");
        let pasted = [0..log.len()];
        let masked = mask_pasted_bytes(&text, &pasted);
        assert_eq!(masked.len(), text.len());
        assert!(!masked.contains("Salva bozza"));

        let proposals = vec![proposal(
            "src/boundary/ui/explorer/mod.rs",
            Some(1967),
            Provenance::Label,
            "Stacca in una finestra",
            None,
            100,
        )];
        let mut cited = Vec::new();
        let mut out = Found::default();
        apply_proposals(&text, &pasted, &proposals, &[], &mut cited, &mut out, |_| None);
        assert_eq!(out.notes.len(), 1);
        assert_eq!(&text[out.notes[0].0.range.clone()], "Stacca in una finestra");
    }
}
