//! Bozze del testo «Prima» della finestra del prompt: una bozza per workspace e destinazione,
//! salvata in `%LOCALAPPDATA%\spritzer\prompt-drafts\` (I/O in
//! `src/boundary/system/prompt_drafts.rs`).
//!
//! Qui c'è solo la logica pura: l'insieme delle bozze di un workspace (modello serializzato nel
//! file JSON), il limite di 200 KB del testo e il debounce della scrittura (una breve pausa dopo
//! l'ultima modifica).

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

/// Versione del formato scritto da questa versione di spritzer.
pub const VERSION: u64 = 1;

/// Limite di dimensione del testo di una bozza, in byte UTF-8 (200 KB).
pub const MAX_BYTES: usize = 200 * 1024;

/// Pausa dopo l'ultima modifica prima di scrivere la bozza su disco.
pub const DEBOUNCE: Duration = Duration::from_millis(500);

/// Destinazione di una bozza: id del pane agente a cui il prompt verrebbe inviato.
pub type Destination = u32;

/// Testo che non si può salvare come bozza.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DraftError {
    /// Il testo supera [`MAX_BYTES`].
    TooLarge,
}

impl std::fmt::Display for DraftError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DraftError::TooLarge => f.write_str("la bozza supera il limite di 200 KB"),
        }
    }
}

impl std::error::Error for DraftError {}

/// Controlla il limite di dimensione del testo di una bozza (byte UTF-8).
pub fn check_text(text: &str) -> Result<(), DraftError> {
    if text.len() > MAX_BYTES { Err(DraftError::TooLarge) } else { Ok(()) }
}

/// Chiave normalizzata della cartella del workspace: barre rovesciate, senza prefisso `\\?\`,
/// senza separatore finale (salvo la radice di unità `C:\`), minuscole (su Windows `C:\Proj` e
/// `c:/proj/` sono lo stesso workspace).
pub fn workspace_key(root: &str) -> String {
    let s = root.replace('/', "\\");
    let s = if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = s.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        s
    };
    let t = s.trim_end_matches('\\');
    let t = if t.len() == 2 && t.ends_with(':') { format!("{t}\\") } else { t.to_string() };
    t.to_lowercase()
}

/// Template del Prompt Cleaner richiamati nel «Prima» di una bozza (#224).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DraftTemplates {
    /// Id dei template usati, in ordine di primo uso.
    pub used: Vec<String>,
    /// I template sono ancora aperti (alla riapertura tornano le sezioni mancanti).
    pub open: bool,
}

impl DraftTemplates {
    pub fn new(used: Vec<String>, open: bool) -> Self {
        Self { used, open }
    }

    pub fn is_empty(&self) -> bool {
        self.used.is_empty()
    }
}

/// Bozze di un workspace: testo per destinazione. Si serializza in un file JSON per workspace.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Drafts {
    /// Versione del formato ([`VERSION`]).
    pub v: u64,
    /// Chiave normalizzata del workspace ([`workspace_key`]); serve a riconoscere un file scritto
    /// per un altro workspace nel caso di collisione dell'hash nel nome.
    pub workspace: String,
    /// Testo della bozza per destinazione, in ordine di id.
    pub drafts: BTreeMap<Destination, String>,
    /// Template usati per destinazione (#224); facoltativo: i file di prima non lo hanno.
    pub templates: BTreeMap<Destination, DraftTemplates>,
}

impl Drafts {
    /// Nessuna bozza per il workspace `workspace` (`v` e chiave già impostati).
    pub fn new(workspace: &str) -> Self {
        Self {
            v: VERSION,
            workspace: workspace_key(workspace),
            drafts: BTreeMap::new(),
            templates: BTreeMap::new(),
        }
    }

    pub fn get(&self, destination: Destination) -> Option<&str> {
        self.drafts.get(&destination).map(String::as_str)
    }

    /// Template della bozza di `destination`, se la bozza esiste e li ha.
    pub fn templates(&self, destination: Destination) -> Option<&DraftTemplates> {
        self.templates.get(&destination)
    }

    pub fn len(&self) -> usize {
        self.drafts.len()
    }

    pub fn is_empty(&self) -> bool {
        self.drafts.is_empty()
    }

    pub fn clear(&mut self) {
        self.drafts.clear();
        self.templates.clear();
    }

    /// Destinazioni e testi delle bozze, in ordine di destinazione.
    pub fn iter(&self) -> impl Iterator<Item = (Destination, &str)> {
        self.drafts.iter().map(|(&d, t)| (d, t.as_str()))
    }

    /// Imposta la bozza di `destination` al `text`: il testo vuoto la cancella (con i suoi
    /// template). Un testo oltre [`MAX_BYTES`] dà [`DraftError::TooLarge`] senza toccare la bozza
    /// precedente. `true` se la bozza è cambiata.
    pub fn set(&mut self, destination: Destination, text: &str) -> Result<bool, DraftError> {
        check_text(text)?;
        if text.is_empty() {
            let removed = self.drafts.remove(&destination).is_some();
            let had_templates = self.templates.remove(&destination).is_some();
            return Ok(removed || had_templates);
        }
        if self.drafts.get(&destination).is_some_and(|old| old == text) {
            return Ok(false);
        }
        self.drafts.insert(destination, text.to_string());
        Ok(true)
    }

    /// Imposta testo e template della bozza di `destination` in un solo passo: il testo vuoto o
    /// senza template la cancella. Oltre [`MAX_BYTES`] non tocca nulla.
    pub fn set_with_templates(
        &mut self,
        destination: Destination,
        text: &str,
        templates: &DraftTemplates,
    ) -> Result<bool, DraftError> {
        check_text(text)?;
        if text.is_empty() {
            return self.set(destination, "");
        }
        let mut changed = false;
        if self.drafts.get(&destination).is_none_or(|old| old != text) {
            self.drafts.insert(destination, text.to_string());
            changed = true;
        }
        changed |= self.set_templates(destination, templates);
        Ok(changed)
    }

    /// Sostituisce i template della bozza di `destination` (solo se la bozza esiste); un elenco
    /// vuoto li toglie. `true` se sono cambiati.
    pub fn set_templates(&mut self, destination: Destination, templates: &DraftTemplates) -> bool {
        if !self.drafts.contains_key(&destination) {
            return false;
        }
        if templates.is_empty() {
            return self.templates.remove(&destination).is_some();
        }
        if self.templates.get(&destination).is_some_and(|old| old == templates) {
            return false;
        }
        self.templates.insert(destination, templates.clone());
        true
    }

    /// Toglie la bozza di `destination` (con i suoi template); `true` se c'era.
    pub fn remove(&mut self, destination: Destination) -> bool {
        let removed = self.drafts.remove(&destination).is_some();
        let had_templates = self.templates.remove(&destination).is_some();
        removed || had_templates
    }
}

/// Debounce della scrittura della bozza: ogni modifica rimanda la scadenza di [`DEBOUNCE`]; il
/// salvataggio è dovuto una volta sola quando la pausa finisce senza altre modifiche.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Debounce {
    deadline: Option<Instant>,
}

impl Debounce {
    /// Registra una modifica a `now`: rimanda la scadenza e restituisce il nuovo termine per il
    /// timer (un timer già armato va spostato a questo istante).
    pub fn changed(&mut self, now: Instant) -> Instant {
        let due = now + DEBOUNCE;
        self.deadline = Some(due);
        due
    }

    /// Da chiamare allo scadere del timer: `true` se la pausa è finita (salvare la bozza ora) e
    /// l'attesa si azzera; `false` se il timer è arrivato prima del termine (l'attesa resta).
    pub fn due(&mut self, now: Instant) -> bool {
        match self.deadline {
            Some(d) if d <= now => {
                self.deadline = None;
                true
            }
            _ => false,
        }
    }

    /// C'è una modifica non ancora scritta (da salvare subito alla chiusura della finestra).
    pub fn is_pending(&self) -> bool {
        self.deadline.is_some()
    }

    /// Istante in cui scade la pausa, se c'è una modifica in attesa.
    pub fn deadline(&self) -> Option<Instant> {
        self.deadline
    }

    /// Azzera l'attesa: dopo il salvataggio, un invio riuscito o lo scarto della bozza.
    pub fn cancel(&mut self) {
        self.deadline = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limit_is_200_kb_of_utf8() {
        assert_eq!(MAX_BYTES, 204_800);
        assert_eq!(check_text(&"a".repeat(MAX_BYTES)), Ok(()));
        assert_eq!(check_text(&"a".repeat(MAX_BYTES + 1)), Err(DraftError::TooLarge));
        // Si contano i byte, non i caratteri: due byte per carattere superano il limite a metà.
        let two_bytes = "\u{e8}";
        assert_eq!(two_bytes.len(), 2);
        assert_eq!(check_text(&two_bytes.repeat(MAX_BYTES / 2)), Ok(()));
        assert_eq!(check_text(&two_bytes.repeat(MAX_BYTES / 2 + 1)), Err(DraftError::TooLarge));
        assert_eq!(DraftError::TooLarge.to_string(), "la bozza supera il limite di 200 KB");
    }

    #[test]
    fn drafts_per_destination_empty_deletes_and_too_large_keeps_old() {
        let mut d = Drafts::new(r"C:\Proj");
        assert_eq!(d.v, VERSION);
        assert_eq!(d.workspace, r"c:\proj");
        assert!(d.is_empty());
        assert_eq!(d.len(), 0);
        assert_eq!(d.get(3), None);

        assert_eq!(d.set(3, "ciao"), Ok(true));
        assert_eq!(d.set(3, "ciao"), Ok(false));
        assert_eq!(d.get(3), Some("ciao"));
        assert_eq!(d.set(7, "altro"), Ok(true));
        assert_eq!(d.len(), 2);
        assert_eq!(d.iter().collect::<Vec<_>>(), vec![(3, "ciao"), (7, "altro")]);

        // Il testo vuoto cancella solo la sua destinazione.
        assert_eq!(d.set(3, ""), Ok(true));
        assert_eq!(d.set(3, ""), Ok(false));
        assert_eq!(d.get(3), None);
        assert_eq!(d.get(7), Some("altro"));

        // Oltre il limite non tocca la bozza esistente.
        assert_eq!(d.set(7, &"x".repeat(MAX_BYTES + 1)), Err(DraftError::TooLarge));
        assert_eq!(d.get(7), Some("altro"));
        assert_eq!(d.set(7, &"x".repeat(MAX_BYTES)), Ok(true));
        assert_eq!(d.get(7).map(str::len), Some(MAX_BYTES));

        assert!(d.remove(7));
        assert!(!d.remove(7));
        assert!(d.is_empty());
        d.set(1, "a").unwrap();
        d.set(2, "b").unwrap();
        d.clear();
        assert!(d.is_empty());
    }

    #[test]
    fn templates_stay_with_their_draft_and_clear_with_it() {
        let mut d = Drafts::new(r"C:\Proj");
        let two = DraftTemplates::new(vec!["bug".into(), "feature".into()], true);
        assert_eq!(d.set_with_templates(3, "richiesta", &two), Ok(true));
        assert_eq!(d.templates(3), Some(&two));
        assert_eq!(d.templates(7), None);

        // Riscrivere lo stesso testo con gli stessi template non è un cambiamento.
        assert_eq!(d.set_with_templates(3, "richiesta", &two), Ok(false));
        // Aggiornare solo il testo non tocca i template.
        assert_eq!(d.set(3, "richiesta lunga"), Ok(true));
        assert_eq!(d.templates(3), Some(&two));
        // Un elenco vuoto toglie i template.
        assert!(d.set_templates(3, &DraftTemplates::default()));
        assert_eq!(d.templates(3), None);
        // Un testo vuoto cancella bozza e template; oltre il limite non tocca nulla.
        assert!(d.set_templates(3, &two));
        assert_eq!(d.set_with_templates(3, "x".repeat(MAX_BYTES + 1).as_str(), &two), Err(DraftError::TooLarge));
        assert_eq!(d.get(3), Some("richiesta lunga"));
        assert_eq!(d.set(3, ""), Ok(true));
        assert_eq!(d.get(3), None);
        assert_eq!(d.templates(3), None);

        // I template senza bozza non si salvano.
        let mut d = Drafts::new(r"C:\Proj");
        assert!(!d.set_templates(1, &two));
        assert!(d.templates(1).is_none());
    }

    #[test]
    fn old_json_without_templates_reads_with_empty_templates() {
        let json = r#"{"v":1,"workspace":"c:\\proj","drafts":{"3":"ciao"}}"#;
        let d: Drafts = serde_json::from_str(json).unwrap();
        assert_eq!(d.get(3), Some("ciao"));
        assert_eq!(d.templates(3), None);
    }

    #[test]
    fn workspace_key_normalizes_separators_case_and_prefix() {
        assert_eq!(workspace_key(r"C:\Proj\"), r"c:\proj");
        assert_eq!(workspace_key("c:/proj"), r"c:\proj");
        assert_eq!(workspace_key(r"\\?\C:\Proj"), r"c:\proj");
        assert_eq!(workspace_key(r"C:\"), r"c:\");
        assert_eq!(workspace_key("C:"), r"c:\");
        assert_eq!(workspace_key(r"\\?\UNC\server\Share\proj"), r"\\server\share\proj");
        assert_eq!(workspace_key(r"\\server\Share\proj\"), r"\\server\share\proj");
    }

    #[test]
    fn debounce_arms_extends_and_fires_once() {
        let t0 = Instant::now();
        let mut b = Debounce::default();
        assert!(!b.is_pending());
        assert_eq!(b.deadline(), None);
        assert!(!b.due(t0));

        let first = b.changed(t0);
        assert_eq!(first, t0 + DEBOUNCE);
        assert!(b.is_pending());
        assert_eq!(b.deadline(), Some(first));
        assert!(!b.due(t0 + Duration::from_millis(499)));

        // Una modifica successiva sposta il termine.
        let t1 = t0 + Duration::from_millis(300);
        let second = b.changed(t1);
        assert_eq!(second, t1 + DEBOUNCE);
        assert!(!b.due(first));
        assert!(b.is_pending());
        assert!(b.due(second));
        assert!(!b.is_pending());
        assert!(!b.due(second + Duration::from_secs(1)));

        // Annulla: nessun salvataggio.
        b.changed(t1);
        b.cancel();
        assert!(!b.is_pending());
        assert!(!b.due(t1 + DEBOUNCE));
    }
}
