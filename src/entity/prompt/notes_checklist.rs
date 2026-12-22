//! Lista di controllo delle note del lint nella finestra del prompt (#190).
//!
//! Ogni nota del lint ha una casella «fatto/ignorato». Le note spuntate restano visibili (in
//! grigio) ma escono dal conteggio dei punti ancora aperti; il pulsante «Inserisci come checklist
//! nel testo» aggiunge al testo solo i punti non spuntati, come elenco Markdown `- [ ]`.
//!
//! L'ignoramento si ricorda per workspace per una nota equivalente ([`NoteKey`]: stessa regola e
//! stesso estratto segnalato, senza badare a maiuscole e spaziature) e si azzera a nuovo invio: le
//! spunte del prompt corrente cadono, mentre il ricordo del workspace resta e torna ad applicarsi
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

/// Stato della lista di controllo per il prompt aperto e ricordo del workspace.
///
/// `checked` sono le spunte del prompt corrente (si azzerano a nuovo invio); `remembered` è il
/// ricordo per workspace delle note ignorate (sopravvive al nuovo invio e si conserva fuori).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NotesChecklist {
    checked: BTreeSet<NoteKey>,
    remembered: BTreeSet<NoteKey>,
}

impl NotesChecklist {
    /// Lista vuota, senza note ricordate nel workspace.
    pub fn new() -> Self {
        Self::default()
    }

    /// Lista che riparte dai ricordi di un workspace (le note equivalenti tornano spuntate al
    /// successivo [`sync`](Self::sync)).
    pub fn with_remembered<I: IntoIterator<Item = NoteKey>>(remembered: I) -> Self {
        Self { checked: BTreeSet::new(), remembered: remembered.into_iter().collect() }
    }

    /// Sostituisce i ricordi del workspace, per esempio cambiando workspace.
    pub fn set_remembered<I: IntoIterator<Item = NoteKey>>(&mut self, remembered: I) {
        self.remembered = remembered.into_iter().collect();
    }

    /// Note ignorate da conservare nelle impostazioni del workspace.
    pub fn remembered(&self) -> &BTreeSet<NoteKey> {
        &self.remembered
    }

    /// La nota è spuntata nel prompt corrente.
    pub fn is_checked(&self, note: &Note) -> bool {
        self.checked.contains(&note.key())
    }

    /// Applica i ricordi del workspace alle note presenti: quelle equivalenti a una nota ignorata
    /// diventano spuntate. Da chiamare quando l'elenco delle note viene ricalcolato.
    pub fn sync(&mut self, notes: &[Note]) {
        for note in notes {
            let key = note.key();
            if self.remembered.contains(&key) {
                self.checked.insert(key);
            }
        }
    }

    /// Spunta o toglie la spunta a una nota; restituisce il nuovo stato (spuntata = `true`).
    ///
    /// Spuntare ricorda la nota nel workspace; togliere la spunta la dimentica anche lì, così non
    /// torna spuntata al successivo [`sync`](Self::sync).
    pub fn toggle(&mut self, note: &Note) -> bool {
        let key = note.key();
        let was_checked = self.checked.remove(&key);
        let was_remembered = self.remembered.remove(&key);
        if was_checked || was_remembered {
            false
        } else {
            self.checked.insert(key.clone());
            self.remembered.insert(key);
            true
        }
    }

    /// Azzera le spunte del prompt corrente a nuovo invio; il ricordo del workspace resta.
    pub fn reset_for_new_send(&mut self) {
        self.checked.clear();
    }

    /// Numero di note non spuntate: le spuntate restano visibili ma fuori dal conteggio.
    pub fn remaining(&self, notes: &[Note]) -> usize {
        notes.iter().filter(|n| !self.is_checked(n)).count()
    }

    /// Numero di note spuntate fra quelle presenti.
    pub fn checked_count(&self, notes: &[Note]) -> usize {
        notes.iter().filter(|n| self.is_checked(n)).count()
    }

    /// Righe della checklist dei soli punti non spuntati.
    pub fn checklist_lines(&self, notes: &[Note]) -> Vec<String> {
        notes
            .iter()
            .filter(|n| !self.is_checked(n))
            .map(|n| format!("- [ ] {}", n.checklist_item()))
            .collect()
    }

    /// Testo della checklist dei soli punti non spuntati (righe separate da nuova riga).
    pub fn checklist_text(&self, notes: &[Note]) -> String {
        self.checklist_lines(notes).join("\n")
    }

    /// Aggiunge al testo del «Prima» la checklist dei punti non spuntati.
    ///
    /// Restituisce `false` e non tocca il testo se tutte le note sono spuntate (o non ce ne sono).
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
    fn spunta_e_toglie_la_spunta() {
        let notes = sample_notes();
        let mut c = NotesChecklist::new();
        assert!(!c.is_checked(&notes[0]));
        assert!(c.toggle(&notes[0]));
        assert!(c.is_checked(&notes[0]));
        assert!(c.remembered().contains(&notes[0].key()));
        assert!(!c.toggle(&notes[0]));
        assert!(!c.is_checked(&notes[0]));
        assert!(c.remembered().is_empty());
    }

    #[test]
    fn conteggio_fuori_le_spuntate() {
        let notes = sample_notes();
        let mut c = NotesChecklist::new();
        assert_eq!(c.remaining(&notes), 3);
        assert_eq!(c.checked_count(&notes), 0);
        c.toggle(&notes[0]);
        assert_eq!(c.remaining(&notes), 2);
        assert_eq!(c.checked_count(&notes), 1);
        c.toggle(&notes[1]);
        assert_eq!(c.remaining(&notes), 1);
        c.toggle(&notes[0]);
        assert_eq!(c.remaining(&notes), 2);
    }

    #[test]
    fn inserimento_checklist_nel_testo() {
        let notes = sample_notes();
        let mut c = NotesChecklist::new();
        c.toggle(&notes[1]);
        let mut text = "Sistema il bug".to_string();
        assert!(c.insert_checklist(&mut text, &notes));
        assert_eq!(
            text,
            "Sistema il bug\n\n- [ ] Verbi vaghi: «sistema»\n- [ ] Verifica assente"
        );
        // Le note spuntate non entrano nella checklist.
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

        // Tutte spuntate: nessun cambiamento.
        c.toggle(&notes[0]);
        c.toggle(&notes[2]);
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
        c.toggle(&a);
        c.sync(&[b.clone()]);
        assert!(c.is_checked(&b));
        assert_eq!(c.remaining(&[b]), 0);
        // Regola diversa: non equivalente.
        let other = note("enfasi", "Enfasi", "sistema il bug");
        assert_ne!(a.key(), other.key());
        assert!(!c.is_checked(&other));
    }

    #[test]
    fn ricordo_per_workspace_di_nota_equivalente() {
        let notes = sample_notes();
        let mut wa = NotesChecklist::new();
        wa.toggle(&notes[0]);
        let remembered: Vec<NoteKey> = wa.remembered().iter().cloned().collect();

        // Un nuovo prompt nello stesso workspace riparte dai ricordi.
        let mut wa2 = NotesChecklist::with_remembered(remembered.clone());
        wa2.sync(&notes);
        assert!(wa2.is_checked(&notes[0]));
        assert_eq!(wa2.remaining(&notes), 2);
        // Una nota equivalente con spaziature e maiuscole diverse è ricordata.
        let equivalent = note("verbi_vaghi", "Verbi vaghi", "  SISTEMA  ");
        let mut wa3 = NotesChecklist::with_remembered(remembered);
        wa3.sync(&[equivalent.clone()]);
        assert!(wa3.is_checked(&equivalent));

        // Un altro workspace non ha il ricordo.
        let mut wb = NotesChecklist::new();
        wb.sync(&notes);
        assert!(!wb.is_checked(&notes[0]));
        assert_eq!(wb.remaining(&notes), 3);
    }

    #[test]
    fn reset_a_nuovo_invio() {
        let notes = sample_notes();
        let mut c = NotesChecklist::new();
        c.toggle(&notes[0]);
        c.sync(&notes);
        assert_eq!(c.remaining(&notes), 2);

        // A nuovo invio cadono le spunte del prompt...
        c.reset_for_new_send();
        assert!(!c.is_checked(&notes[0]));
        assert_eq!(c.remaining(&notes), 3);

        // ...ma il ricordo del workspace resta e si riapplica alle note equivalenti.
        assert!(c.remembered().contains(&notes[0].key()));
        c.sync(&notes);
        assert!(c.is_checked(&notes[0]));
        assert_eq!(c.remaining(&notes), 2);

        // Togliere la spunta dimentica la nota anche nel workspace.
        assert!(!c.toggle(&notes[0]));
        c.reset_for_new_send();
        c.sync(&notes);
        assert!(!c.is_checked(&notes[0]));
        assert_eq!(c.remaining(&notes), 3);
    }

    #[test]
    fn riga_checklist_senza_estratto_o_vuota() {
        assert_eq!(note("r", "Titolo", "").checklist_item(), "Titolo");
        assert_eq!(note("r", "", "estratto").checklist_item(), "«estratto»");
        assert_eq!(note(" regola ", "", " ").checklist_item(), "regola");
    }
}
