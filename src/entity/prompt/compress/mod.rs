//! Riduzioni reversibili del materiale incollato, per tipo di blocco (I-03).
//!
//! Ogni modulo (`ansi`, `whitespace`, `drain`, `trace`, `json`, `grid`, `secret`) trasforma il testo del suo
//! tipo e restituisce il testo ridotto più l'elenco delle trasformazioni reversibili
//! ([`Change`]): annullando una voce, il frammento originale torna byte per byte.
//!
//! Tutto è puro: nessuna dipendenza da sistema, interfaccia o indice del workspace (per `trace`
//! l'elenco dei file del workspace arriva come parametro).

pub mod ansi;
pub mod drain;
pub mod grid;
pub mod json;
pub mod secret;
pub mod trace;
pub mod whitespace;

/// Tipo di riduzione, per mostrare le voci e annullarle una alla volta.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Sequenze di escape ANSI tolte da una riga.
    Ansi,
    /// Spazi e righe vuote che non portano dati tolti da log, JSON e griglie.
    Whitespace,
    /// Numeri, id o percorsi mascherati in una riga di log.
    DrainMask,
    /// Righe uguali di un log raggruppate in `[xN] modello`.
    DrainGroup,
    /// Frame di stack trace fuori dal workspace riassunti.
    Trace,
    /// JSON ridotto alla forma con un esempio per forma degli elementi.
    Json,
    /// Griglia ridotta a intestazione, prime righe e conteggio.
    Grid,
    /// Stringhe ad alta entropia oscurate.
    Secret,
}

impl Kind {
    /// Nome stabile della riduzione (per chiavi, test e salvataggi).
    pub fn id(self) -> &'static str {
        match self {
            Kind::Ansi => "ansi",
            Kind::Whitespace => "whitespace",
            Kind::DrainMask => "drain-mask",
            Kind::DrainGroup => "drain-group",
            Kind::Trace => "trace",
            Kind::Json => "json",
            Kind::Grid => "grid",
            Kind::Secret => "secret",
        }
    }
}

/// Una riduzione reversibile: il frammento originale (`before`) e quello ridotto (`after`).
///
/// `nth` è l'indice a base zero dell'occorrenza di `after` nel testo ridotto, per annullare
/// l'occorrenza giusta quando lo stesso testo compare più volte.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub kind: Kind,
    pub before: String,
    pub after: String,
    pub nth: usize,
}

impl Change {
    /// Annulla questa riduzione nel testo dato: sostituisce l'occorrenza ridotta con l'originale.
    /// Ritorna `None` se il frammento ridotto non è più presente (per esempio perché il testo è
    /// cambiato dopo la riduzione).
    pub fn undo_in(&self, text: &str) -> Option<String> {
        if self.after.is_empty() {
            return if self.before.is_empty() { Some(text.to_string()) } else { None };
        }
        let mut from = 0;
        let mut pos = None;
        for _ in 0..=self.nth {
            let p = text[from..].find(&self.after)?;
            pos = Some(from + p);
            from += p + self.after.len();
        }
        let pos = pos?;
        let mut out = String::with_capacity(text.len() - self.after.len() + self.before.len());
        out.push_str(&text[..pos]);
        out.push_str(&self.before);
        out.push_str(&text[pos + self.after.len()..]);
        Some(out)
    }
}

/// Testo ridotto e voci reversibili che lo riportano all'originale.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Compressed {
    pub text: String,
    pub changes: Vec<Change>,
}

impl Compressed {
    /// Testo lasciato com'era, senza voci.
    pub fn unchanged(text: &str) -> Self {
        Self { text: text.to_string(), changes: Vec::new() }
    }

    /// Vero se almeno una riduzione è stata applicata.
    pub fn changed(&self) -> bool {
        !self.changes.is_empty()
    }

    /// Annulla tutte le riduzioni, in ordine inverso; `None` se qualche voce non si ritrova.
    pub fn undo_all(&self) -> Option<String> {
        let mut text = self.text.clone();
        for change in self.changes.iter().rev() {
            text = change.undo_in(&text)?;
        }
        Some(text)
    }

    /// Annulla la voce `index` sul testo dato, che può essere già stato ridotto da altri moduli
    /// (per esempio si annulla solo il raggruppamento righe tenendo lo stack trace ridotto).
    pub fn undo_entry(&self, index: usize, text: &str) -> Option<String> {
        self.changes.get(index)?.undo_in(text)
    }
}

/// Costruttore interno delle voci, che attribuisce a ogni frammento ridotto l'indice della sua
/// occorrenza nel testo ridotto prodotto finora.
pub(crate) struct Recorder {
    changes: Vec<Change>,
}

impl Recorder {
    pub(crate) fn new() -> Self {
        Self { changes: Vec::new() }
    }

    pub(crate) fn push(
        &mut self,
        kind: Kind,
        before: String,
        after: String,
        output_so_far: &str,
    ) {
        let nth = if after.is_empty() {
            0
        } else {
            output_so_far.matches(&after).count()
        };
        self.changes.push(Change { kind, before, after, nth });
    }

    pub(crate) fn finish(self, text: String) -> Compressed {
        Compressed { text, changes: self.changes }
    }
}

/// Righe del testo, ciascuna con il proprio terminatore (`\n` o `\r\n`), come `split_inclusive`.
pub(crate) fn lines(text: &str) -> Vec<&str> {
    text.split_inclusive('\n').collect()
}

/// Contenuto di una riga e il suo terminatore.
pub(crate) fn split_ending(line: &str) -> (&str, &str) {
    if let Some(content) = line.strip_suffix("\r\n") {
        (content, &line[content.len()..])
    } else if let Some(content) = line.strip_suffix('\n') {
        (content, &line[content.len()..])
    } else {
        (line, "")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOG: &str = include_str!("testdata/cargo_test_sql.log");

    fn workspace() -> Vec<String> {
        vec!["src/entity/sql.rs".to_string()]
    }

    fn colored(text: &str) -> String {
        let mut out = String::new();
        for line in lines(text) {
            let (content, ending) = split_ending(line);
            out.push_str("\x1b[32m");
            out.push_str(content);
            out.push_str("\x1b[0m");
            out.push_str(ending);
        }
        out
    }

    fn reduce_log(log: &str) -> (Compressed, Compressed) {
        let drained = drain::compress(log);
        let traced = trace::compress(&drained.text, &workspace());
        (drained, traced)
    }

    fn tokens(text: &str) -> f64 {
        // Rapporto misurato sui transcript: 2,1 caratteri per token.
        text.chars().count() as f64 / 2.1
    }

    #[test]
    fn case_i03_1_log_is_reduced_to_about_380_tokens() {
        let (drained, traced) = reduce_log(LOG);
        let before = tokens(LOG);
        let after = tokens(&traced.text);
        assert!(
            (1900.0..=2300.0).contains(&before),
            "peso iniziale inatteso: {before:.0} token"
        );
        assert!(
            (250.0..=500.0).contains(&after),
            "peso ridotto inatteso: {after:.0} token"
        );
        assert!(after / before <= 0.25);

        // Le 38 righe ok sono diventate un solo modello.
        assert_eq!(traced.text.matches("[x38] test <NOME> ... ok").count(), 1);
        assert_eq!(traced.text.matches(" ... ok").count(), 1);
        // Restano intere FAILED, il panic con left/right e il riepilogo.
        assert!(traced.text.contains("test entity::sql::tests::split_plsql_units ... FAILED"));
        assert!(traced.text.contains("assertion `left == right` failed"));
        assert!(traced.text.contains("  left: 3"));
        assert!(traced.text.contains(" right: 2"));
        assert!(traced.text.contains("test result: FAILED. 38 passed; 1 failed"));
        // Stack trace: restano i frame 4 e 5 del workspace e il conteggio degli altri.
        assert!(traced.text.contains("frame del workspace:"));
        assert!(traced.text.contains("4: spritzer::entity::sql::tests::split_plsql_units"));
        assert!(traced.text.contains("5: spritzer::entity::sql::tests::split_plsql_units::closure$0"));
        assert!(traced.text.contains(".\\src\\entity\\sql.rs:2014"));
        assert!(traced.text.contains(".\\src\\entity\\sql.rs:1985"));
        assert!(traced.text.contains("6 frame di std e core omessi"));
        assert!(!traced.text.contains("begin_panic_handler"));
        // Le riduzioni si annullano byte per byte.
        assert_eq!(traced.undo_all().as_deref(), Some(drained.text.as_str()));
        assert_eq!(drained.undo_all().as_deref(), Some(LOG));
    }

    #[test]
    fn case_i03_2_colored_log_gives_same_result_as_plain() {
        let colored_log = colored(LOG);
        let (_, plain_out) = reduce_log(LOG);
        let stripped = ansi::compress(&colored_log);
        assert_eq!(stripped.text, LOG);
        assert_eq!(stripped.undo_all().as_deref(), Some(colored_log.as_str()));
        let (_, color_out) = reduce_log(&stripped.text);
        assert_eq!(color_out.text, plain_out.text);
    }

    #[test]
    fn case_i03_5_undo_grouping_restores_38_lines_and_keeps_trace() {
        let (drained, traced) = reduce_log(LOG);
        let group_index = drained
            .changes
            .iter()
            .position(|c| c.kind == Kind::DrainGroup)
            .expect("voce delle righe raggruppate");
        let restored = drained
            .undo_entry(group_index, &traced.text)
            .expect("annulla solo il raggruppamento");
        let original_ok: String = lines(LOG)
            .iter()
            .filter(|line| line.contains(" ... ok"))
            .copied()
            .collect();
        let restored_ok: String = lines(&restored)
            .iter()
            .filter(|line| line.contains(" ... ok"))
            .copied()
            .collect();
        assert_eq!(restored_ok.matches("... ok").count(), 38);
        assert_eq!(restored_ok, original_ok);
        // Le altre riduzioni restano (stack trace ridotto e mascheramento del conteggio).
        assert!(restored.contains("frame del workspace:"));
        assert!(restored.contains("6 frame di std e core omessi"));
        assert!(restored.contains("running <N> tests"));
    }
}
