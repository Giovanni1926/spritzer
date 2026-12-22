//! Finestra del prompt: storico dei prompt (#170, I-36). Lettura dei transcript e archivio delle
//! impronte in `boundary::system::prompt_history`, regole in `entity::prompt::history`. Qui si
//! avvia la lettura in un thread e si compongono le note sui passaggi ripetuti in almeno tre
//! prompt. I dati letti (`HistoryState::current`) servono anche alle statistiche.

use super::App;
use super::prompt_secrets_glue::mask_notes;
use crate::boundary::system::{prompt_history, usage};
use crate::boundary::ui::explorer::{NoteSeverity, PromptNote};
use crate::control::input::Wake;
use crate::entity::i18n::fill;
use crate::entity::prompt::history::{
    HistoryReport, PromptRecord, RepeatedPassage, TokenSample, report, stats_entries, winnow,
};
use crate::entity::prompt::review::Family;
use crate::entity::prompt::stats::PromptEntry;
use crate::entity::prompt::secret::KnownSecrets;
use std::ops::Range;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Pausa minima fra due letture dei transcript dello stesso workspace.
const RESCAN_AFTER: Duration = Duration::from_secs(30);
/// Note sui passaggi ripetuti mostrate al massimo.
const MAX_NOTES: usize = 3;
/// Caratteri di un passaggio citati nella nota.
const EXCERPT_CHARS: usize = 160;

/// Storico di un workspace: prompt (testo solo in memoria), campioni e riepilogo.
#[derive(Default, PartialEq)]
pub(super) struct HistoryData {
    pub(super) records: Vec<PromptRecord>,
    pub(super) samples: Vec<TokenSample>,
    pub(super) report: HistoryReport,
    /// Ingressi aggregati per la scheda «Statistiche» (#193), senza il testo dei prompt.
    pub(super) entries: Vec<PromptEntry>,
}

#[derive(Default)]
pub(super) struct HistoryState {
    cache: Arc<Mutex<prompt_history::Cache>>,
    /// Risultato del thread di lettura, con la cartella del workspace.
    scanned: Arc<Mutex<Option<(String, HistoryData)>>>,
    /// Storico in uso.
    pub(super) current: Option<(String, Arc<HistoryData>)>,
    /// Ultima lettura chiesta, e se è ancora in corso.
    requested: Option<(String, Instant)>,
    scanning: bool,
}

impl App {
    /// Rilegge in un thread i transcript del workspace attivo, se non lo si è appena fatto.
    pub(super) fn prompt_past_scan(&mut self) {
        let Some(cwd) = self.tabs.get(self.active).map(|t| t.cwd.clone()).filter(|c| !c.is_empty()) else { return };
        let state = &mut self.prompt.past;
        if state.scanning || state.requested.as_ref().is_some_and(|(c, at)| *c == cwd && at.elapsed() < RESCAN_AFTER) {
            return;
        }
        let (Some(projects), Some(store)) = (usage::claude_projects_dir(), prompt_history::store_path()) else { return };
        let (cache, out, waker) = (state.cache.clone(), state.scanned.clone(), self.win.waker());
        let folder = cwd.clone();
        let spawned = std::thread::Builder::new().name("prompt-history".into()).spawn(move || {
            let (scan, _) = prompt_history::update(&mut cache.lock().unwrap_or_else(|e| e.into_inner()), &projects, &folder, &store);
            let report = report(&scan.records, &scan.samples);
            let entries = stats_entries(&scan.records);
            let data = HistoryData { records: scan.records, samples: scan.samples, report, entries };
            *out.lock().unwrap_or_else(|e| e.into_inner()) = Some((folder, data));
            waker.wake(Wake::Usage);
        });
        if spawned.is_ok() {
            state.requested = Some((cwd, Instant::now()));
            state.scanning = true;
        }
    }

    /// Ritira la lettura finita; `true` se lo storico è cambiato e le note vanno rifatte.
    pub(super) fn prompt_past_arrived(&mut self) -> bool {
        let state = &mut self.prompt.past;
        let Some((cwd, data)) = state.scanned.lock().unwrap_or_else(|e| e.into_inner()).take() else { return false };
        state.scanning = false;
        if state.current.as_ref().is_some_and(|(c, d)| *c == cwd && **d == data) {
            return false;
        }
        state.current = Some((cwd, Arc::new(data)));
        self.prompt.describe.bump_history();
        true
    }

    /// Note sui passaggi ripetuti del workspace attivo, per il testo `text` del «Prima».
    pub(super) fn prompt_past_notes(&self, text: &str) -> Vec<PromptNote> {
        let Some((cwd, data)) = &self.prompt.past.current else { return Vec::new() };
        if data.report.repeated.is_empty() || self.tabs.get(self.active).is_none_or(|t| t.cwd != *cwd) {
            return Vec::new();
        }
        past_notes(&data.report.repeated, &data.records, text, &self.prompt_known_secrets())
    }
}

/// Note sui passaggi ripetuti: prima quelli che stanno anche in `text` (sottolineati), poi gli
/// altri, fino a [`MAX_NOTES`]. Il testo citato non riporta i segreti noti.
fn past_notes(passages: &[RepeatedPassage], records: &[PromptRecord], text: &str, known: &KnownSecrets) -> Vec<PromptNote> {
    let current = winnow(text);
    let range_of = |p: &RepeatedPassage| -> Range<usize> {
        let mut found = current.iter().filter(|w| p.hashes.contains(&w.hash));
        let Some(first) = found.next() else { return 0..0 };
        first.start..found.last().map_or(first.end, |w| w.end)
    };
    let mut ordered: Vec<(Range<usize>, &RepeatedPassage)> = passages.iter().map(|p| (range_of(p), p)).collect();
    // Ordinamento stabile: a parità resta l'ordine per numero di prompt.
    ordered.sort_by_key(|(r, _)| r.is_empty());

    let mut shown: Vec<String> = Vec::new();
    let mut notes = Vec::new();
    for (range, p) in ordered {
        if notes.len() == MAX_NOTES {
            break;
        }
        let quote = p.text.as_deref().map(|t| excerpt(t, records, known));
        if let Some(q) = &quote {
            let bare = q.trim_end_matches('…');
            if shown.iter().any(|s| s.contains(bare) || bare.contains(s.as_str())) {
                continue;
            }
            shown.push(bare.to_string());
        }
        notes.push(note(range, p, quote));
    }
    mask_notes(&mut notes, known);
    notes
}

/// Il passaggio da citare, oscurato sul prompt intero (un segreto a cavallo del bordo sparisce
/// per intero), su una riga e accorciato.
fn excerpt(passage: &str, records: &[PromptRecord], known: &KnownSecrets) -> String {
    let source = records.iter().filter_map(|r| r.text.as_deref()).find_map(|t| t.find(passage).map(|at| (t, at)));
    let masked = match source {
        Some((full, at)) => {
            let (masked, ranges) = known.mask_pasted(full, std::slice::from_ref(&(at..at + passage.len())));
            ranges.first().and_then(|r| masked.text.get(r.clone())).unwrap_or_default().to_string()
        }
        None => known.obscure(passage).text,
    };
    let line = masked.split_whitespace().collect::<Vec<_>>().join(" ");
    match line.char_indices().nth(EXCERPT_CHARS) {
        Some((cut, _)) => format!("{}…", &line[..cut]),
        None => line,
    }
}

fn note(range: Range<usize>, p: &RepeatedPassage, quote: Option<String>) -> PromptNote {
    let count = p.prompts.to_string();
    let advice = fill("Conviene farne un comando slash o una regola nei file di istruzioni (CLAUDE.md, AGENTS.md).", &[]);
    let message = match &quote {
        Some(q) => {
            let mut m = fill("«{}» compare in {} prompt.", &[q, &count]);
            if !p.missing_sessions.is_empty() {
                m.push(' ');
                m.push_str(&fill("Transcript cancellato per le sessioni {}.", &[&session_list(&p.missing_sessions)]));
            }
            m
        }
        None => fill(
            "Un passaggio compare in {} prompt delle sessioni {}; i transcript sono stati cancellati e il testo non c'è più.",
            &[&count, &session_list(&p.sessions)],
        ),
    };
    PromptNote {
        range,
        title: fill("Testo ripetuto in {} prompt", &[&count]),
        message: format!("{message} {advice}"),
        severity: NoteSeverity::Info,
        family: Family::TestoRipetuto,
        action: None,
        secondary_action: None,
        choices: Vec::new(),
        files: Vec::new(),
    }
}

/// Sessioni abbreviate come nella sezione SESSIONI: i primi otto caratteri.
fn session_list(sessions: &[String]) -> String {
    sessions.iter().map(|s| s.chars().take(8).collect::<String>()).collect::<Vec<_>>().join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::prompt::history::{fingerprints, repeated_passages};

    const PHRASE: &str = "rispondi in italiano e prima di finire esegui cargo test";

    fn records(texts: &[&str]) -> Vec<PromptRecord> {
        texts
            .iter()
            .enumerate()
            .map(|(i, t)| PromptRecord {
                session: format!("sessione-{i}"),
                fingerprints: fingerprints(t),
                text: Some(t.to_string()),
                ..Default::default()
            })
            .collect()
    }

    fn notes(records: &[PromptRecord], text: &str, known: &KnownSecrets) -> Vec<PromptNote> {
        past_notes(&repeated_passages(records), records, text, known)
    }

    fn repeated(phrase: &str) -> Vec<PromptRecord> {
        records(&[&format!("uno {phrase}"), &format!("due {phrase}"), &format!("tre {phrase}")])
    }

    #[test]
    fn note_quotes_the_passage_and_underlines_it_in_the_prompt() {
        let r = repeated(PHRASE);
        let elsewhere = notes(&r, "", &KnownSecrets::new());
        assert_eq!(elsewhere.len(), 1);
        assert!(elsewhere[0].message.contains("cargo test") && elsewhere[0].message.contains("CLAUDE.md"));
        assert_eq!(elsewhere[0].range, 0..0);
        let text = format!("adesso {PHRASE}");
        let here = notes(&r, &text, &KnownSecrets::new());
        let underlined = &text[here[0].range.clone()];
        assert!(!underlined.is_empty() && PHRASE.contains(underlined), "{underlined}");
    }

    #[test]
    fn missing_transcripts_are_listed_and_without_any_text_nothing_is_quoted() {
        let mut r = repeated(PHRASE);
        r[1].text = None;
        let some = notes(&r, "", &KnownSecrets::new());
        assert!(some[0].message.contains("sessione"), "{}", some[0].message);
        for p in &mut r {
            p.text = None;
        }
        let none = notes(&r, "", &KnownSecrets::new());
        assert_eq!(none.len(), 1);
        assert!(!none[0].message.contains("italiano"));
    }

    #[test]
    fn known_secrets_are_not_quoted_even_when_cut_by_the_passage() {
        let mut known = KnownSecrets::new();
        known.push("DB_PASSWORD", "estate-2024-mare");
        let r = repeated("collegati al database con la password estate-2024-mare prima di tutto");
        let out = notes(&r, "", &known);
        assert!(!out.is_empty());
        for n in &out {
            assert!(!n.message.contains("estate") && !n.message.contains("mare"), "{}", n.message);
            assert!(n.message.contains("‹DB_PASSWORD›"));
        }
        // Il passaggio comincia a metà del valore.
        let cut = excerpt("2024-mare prima di tutto", &r, &known);
        assert_eq!(cut, "‹DB_PASSWORD› prima di tutto");
    }

    #[test]
    fn long_passages_are_shortened_and_notes_are_limited() {
        let long = (0..200).map(|i| format!("parola{i}")).collect::<Vec<_>>().join(" ");
        let out = notes(&repeated(&long), "", &KnownSecrets::new());
        assert!(out[0].message.contains('…'));
        let mut many = Vec::new();
        for g in 0..5 {
            let phrase = (0..12).map(|i| format!("gruppo{g}x{i}")).collect::<Vec<_>>().join(" ");
            many.extend(repeated(&phrase));
        }
        assert_eq!(notes(&many, "", &KnownSecrets::new()).len(), MAX_NOTES);
    }
}
