//! Note ignorate della finestra del prompt (#190, #208).
//!
//! Ogni nota ha «Ignora» (al posto della vecchia casella «fatto/ignorato»): la nota ignorata esce
//! dal conteggio e dal segno nel testo, passa nel gruppo chiuso «Fatte e ignorate» con
//! «Ripristina» e non entra nella checklist `- [ ]` inserita nel testo.
//!
//! L'ignoramento si ricorda per workspace solo per le note del lint, per una nota equivalente
//! ([`NoteKey`]: stessa regola e stesso estratto segnalato, senza badare a maiuscole e
//! spaziature); le altre note si ignorano solo per il prompt corrente. A nuovo invio cadono le
//! note ignorate del prompt corrente, mentre il ricordo del workspace resta e torna ad applicarsi
//! alle note equivalenti dei prompt successivi. Il chiamante conserva [`NotesChecklist::remembered`]
//! nelle impostazioni del workspace e lo ripristina con [`NotesChecklist::with_remembered`].

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Identità stabile di una nota per il ricordo nel workspace.
///
/// Regola ed estratto sono normalizzati (minuscole, spazi compattati), così due note equivalenti
/// prodotte da intervalli diversi o con spaziature e maiuscole differenti hanno la stessa chiave.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct NoteKey {
    pub rule: String,
    pub excerpt: String,
}

impl NoteKey {
    /// Chiave dalla regola e dall'estratto segnalato, normalizzati.
    pub fn new(rule: &str, excerpt: &str) -> Self {
        Self { rule: normalize_rule(rule), excerpt: normalize_excerpt(excerpt) }
    }
}

/// Dati di una nota del lint che servono alla lista di controllo.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    /// Identificatore stabile della regola (per esempio `verbi_vaghi`).
    pub rule: String,
    /// Titolo breve della nota, già nella lingua dell'interfaccia.
    pub title: String,
    /// Testo segnalato nel prompt: distingue due note della stessa regola.
    pub excerpt: String,
}

impl Note {
    pub fn new(rule: impl Into<String>, title: impl Into<String>, excerpt: impl Into<String>) -> Self {
        Self { rule: rule.into(), title: title.into(), excerpt: excerpt.into() }
    }

    /// Chiave normalizzata della nota, per la spunta e per il ricordo nel workspace.
    pub fn key(&self) -> NoteKey {
        NoteKey::new(&self.rule, &self.excerpt)
    }

    /// Riga della nota nell'elenco `- [ ]` inserito nel testo.
    pub fn checklist_item(&self) -> String {
        let title = collapse_ws(&self.title);
        let excerpt = collapse_ws(&self.excerpt);
        match (title.is_empty(), excerpt.is_empty()) {
            (false, false) => format!("{title}: «{excerpt}»"),
            (false, true) => title,
            (true, false) => format!("«{excerpt}»"),
            (true, true) => self.rule.trim().to_string(),
        }
    }
}

/// Stato delle note ignorate per il prompt aperto e ricordo del workspace.
///
/// `ignored` sono le note ignorate del prompt corrente (si azzerano a nuovo invio, comprese quelle
/// non del lint); `remembered` è il ricordo per workspace delle sole note del lint (sopravvive al
/// nuovo invio e si conserva fuori, in `layout.json`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NotesChecklist {
    ignored: BTreeSet<NoteKey>,
    remembered: BTreeSet<NoteKey>,
}

impl NotesChecklist {
    /// Lista vuota, senza note ricordate nel workspace.
    pub fn new() -> Self {
        Self::default()
    }

    /// Lista che riparte dai ricordi di un workspace (le note equivalenti tornano ignorate al
    /// successivo [`sync`](Self::sync)).
    pub fn with_remembered<I: IntoIterator<Item = NoteKey>>(remembered: I) -> Self {
        Self { ignored: BTreeSet::new(), remembered: remembered.into_iter().collect() }
    }

    /// Sostituisce i ricordi del workspace, per esempio cambiando workspace.
    pub fn set_remembered<I: IntoIterator<Item = NoteKey>>(&mut self, remembered: I) {
        self.remembered = remembered.into_iter().collect();
    }

    /// Note del lint ignorate da conservare nelle impostazioni del workspace.
    pub fn remembered(&self) -> &BTreeSet<NoteKey> {
        &self.remembered
    }

    /// La nota è ignorata nel prompt corrente.
    pub fn is_ignored(&self, note: &Note) -> bool {
        self.ignored.contains(&note.key())
    }

    /// Alias storico di [`is_ignored`](Self::is_ignored).
    pub fn is_checked(&self, note: &Note) -> bool {
        self.is_ignored(note)
    }

    /// Applica i ricordi del workspace alle note del lint presenti: quelle equivalenti a una nota
    /// ignorata diventano ignorate. Da chiamare quando l'elenco delle note viene ricalcolato.
    pub fn sync(&mut self, notes: &[Note]) {
        for note in notes {
            let key = note.key();
            if self.remembered.contains(&key) {
                self.ignored.insert(key);
            }
        }
    }

    /// Ignora una nota nel prompt corrente; con `remember` la ricorda anche nel workspace (solo
    /// per le note del lint). Restituisce `true` se lo stato è cambiato.
    pub fn ignore(&mut self, note: &Note, remember: bool) -> bool {
        let key = note.key();
        let mut changed = self.ignored.insert(key.clone());
        if remember {
            changed |= self.remembered.insert(key);
        }
        changed
    }

    /// Ripristina una nota ignorata nel prompt corrente; con `remember` la dimentica anche nel
    /// workspace. Restituisce `true` se lo stato è cambiato.
    pub fn restore(&mut self, note: &Note, remember: bool) -> bool {
        let key = note.key();
        let mut changed = self.ignored.remove(&key);
        if remember {
            changed |= self.remembered.remove(&key);
        }
        changed
    }

    /// Azzera le note ignorate del prompt corrente a nuovo invio; il ricordo del workspace resta.
    pub fn reset_for_new_send(&mut self) {
        self.ignored.clear();
    }

    /// Numero di note ancora aperte (non ignorate).
    pub fn remaining(&self, notes: &[Note]) -> usize {
        notes.iter().filter(|n| !self.is_ignored(n)).count()
    }

    /// Numero di note ignorate fra quelle presenti.
    pub fn checked_count(&self, notes: &[Note]) -> usize {
        notes.iter().filter(|n| self.is_ignored(n)).count()
    }

    /// Righe della checklist dei soli punti aperti (non ignorati).
    pub fn checklist_lines(&self, notes: &[Note]) -> Vec<String> {
        notes
            .iter()
            .filter(|n| !self.is_ignored(n))
            .map(|n| format!("- [ ] {}", n.checklist_item()))
            .collect()
    }

    /// Testo della checklist dei soli punti aperti (righe separate da nuova riga).
    pub fn checklist_text(&self, notes: &[Note]) -> String {
        self.checklist_lines(notes).join("\n")
    }

    /// Aggiunge al testo del «Prima» la checklist dei punti aperti.
    ///
    /// Restituisce `false` e non tocca il testo se tutte le note sono ignorate (o non ce ne sono).
    pub fn insert_checklist(&self, text: &mut String, notes: &[Note]) -> bool {
        let lines = self.checklist_lines(notes);
        if lines.is_empty() {
            return false;
        }
        if !text.is_empty() {
            if !text.ends_with('\n') {
                text.push('\n');
            }
            if !text.ends_with("\n\n") {
                text.push('\n');
            }
        }
        for (i, line) in lines.iter().enumerate() {
            if i > 0 {
                text.push('\n');
            }
            text.push_str(line);
        }
        true
    }
}

fn normalize_rule(rule: &str) -> String {
    rule.trim().to_lowercase()
}

fn normalize_excerpt(excerpt: &str) -> String {
    collapse_ws(excerpt).to_lowercase()
}

fn collapse_ws(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(rule: &str, title: &str, excerpt: &str) -> Note {
        Note::new(rule, title, excerpt)
    }

    fn sample_notes() -> Vec<Note> {
        vec![
            note("verbi_vaghi", "Verbi vaghi", "sistema"),
            note("enfasi", "Enfasi", "IMPORTANTE"),
            note("verifica_assente", "Verifica assente", ""),
        ]
    }

    #[test]
    fn ignora_e_ripristina() {
        let notes = sample_notes();
        let mut c = NotesChecklist::new();
        assert!(!c.is_ignored(&notes[0]));
        assert!(c.ignore(&notes[0], true));
        assert!(c.is_ignored(&notes[0]));
        assert!(c.remembered().contains(&notes[0].key()));
        // Una seconda volta non cambia nulla.
        assert!(!c.ignore(&notes[0], true));
        assert!(c.restore(&notes[0], true));
        assert!(!c.is_ignored(&notes[0]));
        assert!(c.remembered().is_empty());
        assert!(!c.restore(&notes[0], true));
    }

    #[test]
    fn non_lint_si_ignora_solo_nel_prompt_corrente() {
        let notes = sample_notes();
        let mut c = NotesChecklist::new();
        c.ignore(&notes[0], false);
        assert!(c.is_ignored(&notes[0]));
        assert!(c.remembered().is_empty(), "senza ricordo nel workspace");
        c.reset_for_new_send();
        assert!(!c.is_ignored(&notes[0]), "a nuovo invio torna aperta");
    }

    #[test]
    fn conteggio_fuori_le_ignorate() {
        let notes = sample_notes();
        let mut c = NotesChecklist::new();
        assert_eq!(c.remaining(&notes), 3);
        assert_eq!(c.checked_count(&notes), 0);
        c.ignore(&notes[0], true);
        assert_eq!(c.remaining(&notes), 2);
        assert_eq!(c.checked_count(&notes), 1);
        c.ignore(&notes[1], true);
        assert_eq!(c.remaining(&notes), 1);
        c.restore(&notes[0], true);
        assert_eq!(c.remaining(&notes), 2);
    }

    #[test]
    fn inserimento_checklist_nel_testo_senza_le_ignorate() {
        let notes = sample_notes();
        let mut c = NotesChecklist::new();
        c.ignore(&notes[1], true);
        let mut text = "Sistema il bug".to_string();
        assert!(c.insert_checklist(&mut text, &notes));
        assert_eq!(
            text,
            "Sistema il bug\n\n- [ ] Verbi vaghi: «sistema»\n- [ ] Verifica assente"
        );
        // Le note ignorate non entrano nella checklist.
        assert!(!text.contains("Enfasi"));

        // Testo vuoto: nessuna riga vuota iniziale.
        let mut empty = String::new();
        assert!(c.insert_checklist(&mut empty, &notes));
        assert_eq!(empty, "- [ ] Verbi vaghi: «sistema»\n- [ ] Verifica assente");

        // Testo già chiuso da una nuova riga: resta una sola riga vuota di separazione.
        let mut with_nl = "Fai X\n".to_string();
        assert!(c.insert_checklist(&mut with_nl, &notes));
        assert_eq!(
            with_nl,
            "Fai X\n\n- [ ] Verbi vaghi: «sistema»\n- [ ] Verifica assente"
        );

        // Tutte ignorate: nessun cambiamento.
        c.ignore(&notes[0], true);
        c.ignore(&notes[2], true);
        let mut untouched = "Fai X".to_string();
        assert!(!c.insert_checklist(&mut untouched, &notes));
        assert_eq!(untouched, "Fai X");
        assert!(c.checklist_text(&notes).is_empty());
    }

    #[test]
    fn nota_equivalente_ignora_maiuscole_e_spaziature() {
        let a = note("Verbi_Vaghi ", "Verbi vaghi", "  Sistema   il bug ");
        let b = note("verbi_vaghi", "Verbi vaghi", "sistema il bug");
        assert_eq!(a.key(), b.key());
        let mut c = NotesChecklist::new();
        c.ignore(&a, true);
        c.sync(&[b.clone()]);
        assert!(c.is_ignored(&b));
        assert_eq!(c.remaining(&[b]), 0);
        // Regola diversa: non equivalente.
        let other = note("enfasi", "Enfasi", "sistema il bug");
        assert_ne!(a.key(), other.key());
        assert!(!c.is_ignored(&other));
    }

    #[test]
    fn ricordo_per_workspace_di_nota_equivalente() {
        let notes = sample_notes();
        let mut wa = NotesChecklist::new();
        wa.ignore(&notes[0], true);
        let remembered: Vec<NoteKey> = wa.remembered().iter().cloned().collect();

        // Un nuovo prompt nello stesso workspace riparte dai ricordi.
        let mut wa2 = NotesChecklist::with_remembered(remembered.clone());
        wa2.sync(&notes);
        assert!(wa2.is_ignored(&notes[0]));
        assert_eq!(wa2.remaining(&notes), 2);
        // Una nota equivalente con spaziature e maiuscole diverse è ricordata.
        let equivalent = note("verbi_vaghi", "Verbi vaghi", "  SISTEMA  ");
        let mut wa3 = NotesChecklist::with_remembered(remembered);
        wa3.sync(&[equivalent.clone()]);
        assert!(wa3.is_ignored(&equivalent));

        // Un altro workspace non ha il ricordo.
        let mut wb = NotesChecklist::new();
        wb.sync(&notes);
        assert!(!wb.is_ignored(&notes[0]));
        assert_eq!(wb.remaining(&notes), 3);
    }

    #[test]
    fn reset_a_nuovo_invio() {
        let notes = sample_notes();
        let mut c = NotesChecklist::new();
        c.ignore(&notes[0], true);
        c.sync(&notes);
        assert_eq!(c.remaining(&notes), 2);

        // A nuovo invio cadono le note ignorate del prompt...
        c.reset_for_new_send();
        assert!(!c.is_ignored(&notes[0]));
        assert_eq!(c.remaining(&notes), 3);

        // ...ma il ricordo del workspace resta e si riapplica alle note equivalenti.
        assert!(c.remembered().contains(&notes[0].key()));
        c.sync(&notes);
        assert!(c.is_ignored(&notes[0]));
        assert_eq!(c.remaining(&notes), 2);

        // Ripristinare dimentica la nota anche nel workspace.
        assert!(c.restore(&notes[0], true));
        c.reset_for_new_send();
        c.sync(&notes);
        assert!(!c.is_ignored(&notes[0]));
        assert_eq!(c.remaining(&notes), 3);
    }

    #[test]
    fn chiavi_di_layout_di_oggi_restano_valide() {
        // Le chiavi salvate in `prompt_notes_ignored` hanno rule ed excerpt normalizzati.
        let json = r#"{"rule":"enfasi","excerpt":"subito"}"#;
        let key: NoteKey = serde_json::from_str(json).unwrap();
        assert_eq!(key, NoteKey::new("Enfasi", "  SUBITO "));
        let mut c = NotesChecklist::with_remembered([key]);
        let note = note("enfasi", "Enfasi", "SUBITO");
        c.sync(&[note.clone()]);
        assert!(c.is_ignored(&note));
    }

    #[test]
    fn riga_checklist_senza_estratto_o_vuota() {
        assert_eq!(note("r", "Titolo", "").checklist_item(), "Titolo");
        assert_eq!(note("r", "", "estratto").checklist_item(), "«estratto»");
        assert_eq!(note(" regola ", "", " ").checklist_item(), "regola");
    }
}
