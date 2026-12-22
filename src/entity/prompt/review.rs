//! Gruppi, priorità e presentazione delle note del Prompt Cleaner (#202).
//!
//! Ogni nota porta una famiglia stabile, scelta da chi la produce; da famiglia e gravità si
//! ricavano il gruppo (Da decidere, Consigli, Ortografia, Informazioni) e l'ordine nel gruppo,
//! poi la posizione nel testo. Questo modulo è puro: non conosce la vista né `PromptNote`, riceve
//! solo i metadati delle note ([`Meta`]) e restituisce indici e righe.
//!
//! Le altre regole sono quelle della scheda «Revisione» (STUDIO-PROMPT-CLEANER.md): più consigli
//! della stessa famiglia sono una riga sola con il numero, i consigli oltre il quinto restano
//! dietro «Mostra altri N», un consiglio che cade tutto dentro una cosa da decidere sulla stessa
//! parola aspetta che quella sia risolta, e risolta una nota si passa alla successiva nell'ordine
//! del pannello.

use crate::entity::i18n::Lang;
use std::cmp::Ordering;
use std::ops::Range;

/// Numero di consigli mostrati all'apertura della scheda «Revisione».
pub const MAX_ADVICE: usize = 5;

/// I quattro gruppi del pannello, nell'ordine in cui compaiono.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Group {
    Decide,
    Advice,
    Spelling,
    Info,
}

impl Group {
    /// Titolo del gruppo nella lingua dell'interfaccia.
    pub fn label(self, lang: Lang) -> &'static str {
        match (self, lang) {
            (Group::Decide, Lang::It) => "Da decidere",
            (Group::Decide, Lang::En) => "To decide",
            (Group::Advice, Lang::It) => "Consigli",
            (Group::Advice, Lang::En) => "Suggestions",
            (Group::Spelling, Lang::It) => "Ortografia",
            (Group::Spelling, Lang::En) => "Spelling",
            (Group::Info, Lang::It) => "Informazioni",
            (Group::Info, Lang::En) => "Information",
        }
    }
}

/// Gravità della nota, come la vede la vista: informativa, consiglio, avviso.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Severity {
    Info,
    Suggestion,
    Warning,
}

/// Famiglia stabile di una nota: la sceglie chi produce la nota, non si ricava dal titolo.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Family {
    // Da decidere.
    FileRiferimento,
    CopiaIstruzioni,
    TermineAltrove,
    Variabile,
    FileNonSalvato,
    OperazioneRischiosa,
    AffermazioneSmentita,
    TabellaInesistente,
    MaterialeTagliato,
    VincoloProgetto,
    // Consigli.
    VerificaAssente,
    SessioneNuova,
    NotaPassaggio,
    CaselleMancanti,
    RispostaDomanda,
    ConsegnaBranchCondiviso,
    DivisioneLavoro,
    FileProbabile,
    Contraddizioni,
    VerbiVaghi,
    RequisitiAttenuati,
    RichiesteSparse,
    FormaRisposta,
    MaterialeNonDelimitato,
    Negazioni,
    FormuleAVuoto,
    Enfasi,
    TabelleNonCollegate,
    Link,
    BudgetProgetto,
    VincoliNonValidi,
    FileGrande,
    RegolaPercorsi,
    // Ortografia.
    ParolaSconosciuta,
    DoppieMaiuscole,
    SpazioPunteggiatura,
    Apostrofo,
    // Informazioni.
    ConnessioneUsata,
    AffermazioneConfermata,
    DatiPersonali,
    IstruzioniMateriale,
    RaggioAzione,
    StimaCompito,
    TestoRipetuto,
    ConflittoIstruzioni,
    PesoIstruzioni,
    RiferimentiIstruzioni,
    // Menzione già risolta: non sta nell'elenco delle note, ha un gruppo solo per completezza.
    Menzione,
}

impl Family {
    /// Tutte le famiglie, per i test di copertura della tabella famiglia → gruppo.
    pub const ALL: &'static [Family] = &[
        Family::FileRiferimento,
        Family::CopiaIstruzioni,
        Family::TermineAltrove,
        Family::Variabile,
        Family::FileNonSalvato,
        Family::OperazioneRischiosa,
        Family::AffermazioneSmentita,
        Family::TabellaInesistente,
        Family::MaterialeTagliato,
        Family::VincoloProgetto,
        Family::VerificaAssente,
        Family::SessioneNuova,
        Family::NotaPassaggio,
        Family::CaselleMancanti,
        Family::RispostaDomanda,
        Family::ConsegnaBranchCondiviso,
        Family::DivisioneLavoro,
        Family::FileProbabile,
        Family::Contraddizioni,
        Family::VerbiVaghi,
        Family::RequisitiAttenuati,
        Family::RichiesteSparse,
        Family::FormaRisposta,
        Family::MaterialeNonDelimitato,
        Family::Negazioni,
        Family::FormuleAVuoto,
        Family::Enfasi,
        Family::TabelleNonCollegate,
        Family::Link,
        Family::BudgetProgetto,
        Family::VincoliNonValidi,
        Family::FileGrande,
        Family::RegolaPercorsi,
        Family::ParolaSconosciuta,
        Family::DoppieMaiuscole,
        Family::SpazioPunteggiatura,
        Family::Apostrofo,
        Family::ConnessioneUsata,
        Family::AffermazioneConfermata,
        Family::DatiPersonali,
        Family::IstruzioniMateriale,
        Family::RaggioAzione,
        Family::StimaCompito,
        Family::TestoRipetuto,
        Family::ConflittoIstruzioni,
        Family::PesoIstruzioni,
        Family::RiferimentiIstruzioni,
        Family::Menzione,
    ];

    /// Gruppo della nota: la tavola famiglia → gruppo di STUDIO-PROMPT-CLEANER.md.
    ///
    /// La gravità decide per le note che possono essere una cosa da decidere, un consiglio o
    /// un'informazione (variabile, operazione rischiosa) e per i file di istruzioni, dove gli
    /// avvisi vanno in «Da decidere», i suggerimenti in «Consigli» e i pesi in «Informazioni».
    pub fn group(self, severity: Severity) -> Group {
        match self {
            Family::FileRiferimento
            | Family::TermineAltrove
            | Family::FileNonSalvato
            | Family::AffermazioneSmentita
            | Family::TabellaInesistente
            | Family::MaterialeTagliato
            | Family::VincoloProgetto => Group::Decide,
            Family::Variabile => match severity {
                Severity::Info => Group::Info,
                Severity::Suggestion | Severity::Warning => Group::Decide,
            },
            Family::OperazioneRischiosa => match severity {
                Severity::Info => Group::Info,
                Severity::Suggestion => Group::Advice,
                Severity::Warning => Group::Decide,
            },
            Family::CopiaIstruzioni | Family::FileGrande | Family::RegolaPercorsi | Family::PesoIstruzioni | Family::RiferimentiIstruzioni => {
                match severity {
                    Severity::Info => Group::Info,
                    Severity::Suggestion => Group::Advice,
                    Severity::Warning => Group::Decide,
                }
            }
            Family::VerificaAssente
            | Family::SessioneNuova
            | Family::NotaPassaggio
            | Family::CaselleMancanti
            | Family::RispostaDomanda
            | Family::ConsegnaBranchCondiviso
            | Family::DivisioneLavoro
            | Family::FileProbabile
            | Family::Contraddizioni
            | Family::VerbiVaghi
            | Family::RequisitiAttenuati
            | Family::RichiesteSparse
            | Family::FormaRisposta
            | Family::MaterialeNonDelimitato
            | Family::Negazioni
            | Family::FormuleAVuoto
            | Family::Enfasi
            | Family::TabelleNonCollegate
            | Family::Link
            | Family::BudgetProgetto
            | Family::VincoliNonValidi => Group::Advice,
            Family::ParolaSconosciuta
            | Family::DoppieMaiuscole
            | Family::SpazioPunteggiatura
            | Family::Apostrofo => Group::Spelling,
            Family::ConnessioneUsata
            | Family::AffermazioneConfermata
            | Family::DatiPersonali
            | Family::IstruzioniMateriale
            | Family::RaggioAzione
            | Family::StimaCompito
            | Family::TestoRipetuto
            | Family::ConflittoIstruzioni
            | Family::Menzione => Group::Info,
        }
    }

    /// La famiglia è dell'ortografia: il menu della nota offre «Aggiungi al dizionario» per una
    /// parola sconosciuta.
    pub fn is_spelling(self) -> bool {
        matches!(
            self,
            Family::ParolaSconosciuta | Family::DoppieMaiuscole | Family::SpazioPunteggiatura | Family::Apostrofo
        )
    }

    /// Ordine dentro il gruppo (prima i numeri più bassi), poi la posizione nel testo.
    pub fn rank(self, severity: Severity) -> usize {
        match self {
            Family::FileRiferimento => 0,
            Family::CopiaIstruzioni => match self.group(severity) {
                Group::Decide => 1,
                Group::Advice => 24,
                _ => 12,
            },
            Family::TermineAltrove => 2,
            Family::Variabile => match self.group(severity) {
                Group::Decide => 3,
                _ => 0,
            },
            Family::FileNonSalvato => 4,
            Family::OperazioneRischiosa => match self.group(severity) {
                Group::Decide => 5,
                Group::Advice => 8,
                _ => 2,
            },
            Family::AffermazioneSmentita => 6,
            Family::TabellaInesistente => 7,
            Family::MaterialeTagliato => 8,
            Family::VincoloProgetto => 9,
            Family::FileGrande => match self.group(severity) {
                Group::Decide => 10,
                Group::Info => 13,
                _ => 22,
            },
            Family::RegolaPercorsi => match self.group(severity) {
                Group::Decide => 11,
                Group::Info => 14,
                _ => 23,
            },
            Family::PesoIstruzioni => match self.group(severity) {
                Group::Decide => 12,
                Group::Advice => 25,
                _ => 10,
            },
            Family::RiferimentiIstruzioni => match self.group(severity) {
                Group::Decide => 13,
                Group::Advice => 26,
                _ => 11,
            },
            Family::VerificaAssente => 0,
            Family::SessioneNuova => 1,
            Family::NotaPassaggio => 2,
            Family::CaselleMancanti => 3,
            Family::RispostaDomanda => 4,
            Family::ConsegnaBranchCondiviso => 5,
            Family::DivisioneLavoro => 6,
            Family::FileProbabile => 7,
            Family::Contraddizioni => 9,
            Family::VerbiVaghi => 10,
            Family::RequisitiAttenuati => 11,
            Family::RichiesteSparse => 12,
            Family::FormaRisposta => 13,
            Family::MaterialeNonDelimitato => 14,
            Family::Negazioni => 15,
            Family::FormuleAVuoto => 16,
            Family::Enfasi => 17,
            Family::TabelleNonCollegate => 18,
            Family::Link => 19,
            Family::BudgetProgetto => 20,
            Family::VincoliNonValidi => 21,
            Family::ParolaSconosciuta => 0,
            Family::DoppieMaiuscole => 1,
            Family::SpazioPunteggiatura => 2,
            Family::Apostrofo => 3,
            Family::ConnessioneUsata => 1,
            Family::AffermazioneConfermata => 3,
            Family::DatiPersonali => 4,
            Family::IstruzioniMateriale => 5,
            Family::RaggioAzione => 6,
            Family::StimaCompito => 7,
            Family::TestoRipetuto => 8,
            Family::ConflittoIstruzioni => 9,
            Family::Menzione => 15,
        }
    }
}

/// Metadati minimi di una nota per il riordino e la presentazione.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Meta {
    pub family: Family,
    pub severity: Severity,
    pub range: Range<usize>,
}

impl Meta {
    pub fn new(family: Family, severity: Severity, range: Range<usize>) -> Self {
        Self { family, severity, range }
    }

    pub fn group(&self) -> Group {
        self.family.group(self.severity)
    }

    pub fn rank(&self) -> usize {
        self.family.rank(self.severity)
    }
}

/// Confronto fra due note: gruppo, ordine della famiglia nel gruppo, posizione nel testo.
pub fn compare(a: &Meta, b: &Meta) -> Ordering {
    (a.group(), a.rank(), a.range.start, a.range.end).cmp(&(b.group(), b.rank(), b.range.start, b.range.end))
}

/// Indici delle note nell'ordine del pannello. L'ordinamento è stabile: a parità di gruppo,
/// famiglia e posizione resta l'ordine di arrivo.
pub fn order_indices(metas: &[Meta]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..metas.len()).collect();
    order.sort_by(|&a, &b| compare(&metas[a], &metas[b]));
    order
}

/// Vero se il consiglio `index` cade tutto dentro una cosa da decidere sulla stessa parola: in
/// quel caso resta nascosto finché la cosa da decidere non è risolta.
pub fn hidden_by_decision(metas: &[Meta], index: usize) -> bool {
    let Some(meta) = metas.get(index) else { return false };
    if meta.group() != Group::Advice || meta.range.start >= meta.range.end {
        return false;
    }
    metas.iter().enumerate().any(|(j, other)| {
        j != index
            && other.group() == Group::Decide
            && other.range.start <= meta.range.start
            && meta.range.end <= other.range.end
    })
}

/// Una riga del pannello: più consigli della stessa famiglia stanno nella stessa riga con il
/// numero; le altre note stanno da sole.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub family: Family,
    pub group: Group,
    /// Indici delle note nella riga, nell'ordine del pannello (per un consiglio unito, nell'ordine
    /// del testo).
    pub indices: Vec<usize>,
}

impl Row {
    /// Numero di note unite nella riga («Verbo vago ×3»).
    pub fn count(&self) -> usize {
        self.indices.len()
    }
}

/// Disposizione completa delle note: righe ordinate e unite, indici nascosti perché coperti da
/// una cosa da decidere, e quanti consigli restano oltre i primi [`MAX_ADVICE`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Arrangement {
    pub rows: Vec<Row>,
    /// Indici delle note nascoste (consigli coperti da una cosa da decidere).
    pub hidden: Vec<usize>,
    /// Righe di consigli oltre le prime [`MAX_ADVICE`], dietro «Mostra altri N».
    pub more_advice: usize,
}

impl Arrangement {
    /// Consigli mostrati all'apertura (al massimo [`MAX_ADVICE`] righe).
    pub fn shown_advice(&self) -> usize {
        self.rows.iter().filter(|r| r.group == Group::Advice).count().min(MAX_ADVICE)
    }

    /// Note consigli racchiuse nelle righe mostrate all'apertura.
    pub fn shown_advice_notes(&self) -> usize {
        self.rows
            .iter()
            .filter(|r| r.group == Group::Advice)
            .take(MAX_ADVICE)
            .map(Row::count)
            .sum()
    }
}

/// Dispone le note: toglie i consigli coperti da una cosa da decidere, ordina le rimanenti e unisce
/// i consigli della stessa famiglia in una riga.
pub fn arrange(metas: &[Meta]) -> Arrangement {
    let hidden: Vec<usize> = (0..metas.len()).filter(|&i| hidden_by_decision(metas, i)).collect();
    let order: Vec<usize> = order_indices(metas).into_iter().filter(|i| !hidden.contains(i)).collect();
    let mut rows: Vec<Row> = Vec::new();
    for i in order {
        let m = &metas[i];
        let group = m.group();
        if group == Group::Advice
            && let Some(last) = rows.last_mut()
            && last.group == Group::Advice
            && last.family == m.family
        {
            last.indices.push(i);
            continue;
        }
        rows.push(Row { family: m.family, group, indices: vec![i] });
    }
    let advice_rows = rows.iter().filter(|r| r.group == Group::Advice).count();
    let more_advice = advice_rows.saturating_sub(MAX_ADVICE);
    Arrangement { rows, hidden, more_advice }
}

/// Prima nota visibile dopo la nota `resolved` nell'ordine del pannello; `None` a fine elenco.
/// A fine di un gruppo si passa alla prima del gruppo successivo.
pub fn next_after(metas: &[Meta], resolved: usize) -> Option<usize> {
    let arrangement = arrange(metas);
    let sequence: Vec<usize> = arrangement.rows.iter().flat_map(|r| r.indices.iter().copied()).collect();
    let pos = sequence.iter().position(|&i| i == resolved)?;
    sequence.get(pos + 1).copied()
}

/// Prima nota visibile dell'elenco che, nell'ordine del pannello, viene dopo la nota risolta
/// `anchor` (che può non esserci più nell'elenco nuovo). A fine di un gruppo si passa al primo
/// del gruppo successivo; a fine elenco `None`.
pub fn next_after_meta(metas: &[Meta], anchor: &Meta) -> Option<usize> {
    let arrangement = arrange(metas);
    arrangement
        .rows
        .iter()
        .flat_map(|r| r.indices.iter().copied())
        .find(|&i| compare(&metas[i], anchor) == Ordering::Greater)
}

/// Indice della nota precedente visibile prima di `from`, a giro; per `Alt+Su`/`Alt+Giù`.
pub fn step_visible(metas: &[Meta], from: Option<usize>, forward: bool) -> Option<usize> {
    let arrangement = arrange(metas);
    let sequence: Vec<usize> = arrangement.rows.iter().flat_map(|r| r.indices.iter().copied()).collect();
    if sequence.is_empty() {
        return None;
    }
    match (from.and_then(|i| sequence.iter().position(|&x| x == i)), forward) {
        (Some(p), true) => sequence.get((p + 1) % sequence.len()).copied(),
        (Some(p), false) => sequence.get((p + sequence.len() - 1) % sequence.len()).copied(),
        (None, true) => sequence.first().copied(),
        (None, false) => sequence.last().copied(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meta(family: Family, severity: Severity, range: Range<usize>) -> Meta {
        Meta::new(family, severity, range)
    }

    #[test]
    fn every_family_has_a_group_and_a_label() {
        for &family in Family::ALL {
            for severity in [Severity::Info, Severity::Suggestion, Severity::Warning] {
                let group = family.group(severity);
                assert!(!group.label(Lang::It).is_empty(), "{family:?}");
                assert!(!group.label(Lang::En).is_empty(), "{family:?}");
                // L'ordine è definito in ogni gruppo in cui la famiglia può cadere.
                let _ = family.rank(severity);
            }
        }
    }

    #[test]
    fn the_study_table_maps_families_to_groups() {
        use Family::*;
        use Group::*;
        use Severity::{Suggestion, Warning};
        let cases = [
            (FileRiferimento, Suggestion, Decide),
            (TermineAltrove, Warning, Decide),
            (Variabile, Warning, Decide),
            (Variabile, Suggestion, Decide),
            (Variabile, Severity::Info, Info),
            (FileNonSalvato, Warning, Decide),
            (OperazioneRischiosa, Warning, Decide),
            (OperazioneRischiosa, Suggestion, Advice),
            (OperazioneRischiosa, Severity::Info, Info),
            (AffermazioneSmentita, Warning, Decide),
            (TabellaInesistente, Warning, Decide),
            (MaterialeTagliato, Warning, Decide),
            (VincoloProgetto, Warning, Decide),
            (VerificaAssente, Suggestion, Advice),
            (SessioneNuova, Suggestion, Advice),
            (NotaPassaggio, Suggestion, Advice),
            (CaselleMancanti, Suggestion, Advice),
            (ConsegnaBranchCondiviso, Warning, Advice),
            (DivisioneLavoro, Severity::Info, Advice),
            (FileProbabile, Suggestion, Advice),
            (Contraddizioni, Suggestion, Advice),
            (VerbiVaghi, Suggestion, Advice),
            (RequisitiAttenuati, Suggestion, Advice),
            (RichiesteSparse, Suggestion, Advice),
            (FormaRisposta, Suggestion, Advice),
            (MaterialeNonDelimitato, Suggestion, Advice),
            (Negazioni, Suggestion, Advice),
            (FormuleAVuoto, Suggestion, Advice),
            (Enfasi, Suggestion, Advice),
            (TabelleNonCollegate, Suggestion, Advice),
            (Link, Warning, Advice),
            (BudgetProgetto, Suggestion, Advice),
            (VincoliNonValidi, Warning, Advice),
            (ParolaSconosciuta, Suggestion, Spelling),
            (DoppieMaiuscole, Suggestion, Spelling),
            (SpazioPunteggiatura, Suggestion, Spelling),
            (Apostrofo, Suggestion, Spelling),
            (ConnessioneUsata, Severity::Info, Info),
            (AffermazioneConfermata, Suggestion, Info),
            (DatiPersonali, Severity::Info, Info),
            (IstruzioniMateriale, Warning, Info),
            (RaggioAzione, Severity::Info, Info),
            (StimaCompito, Severity::Info, Info),
            (TestoRipetuto, Severity::Info, Info),
            (ConflittoIstruzioni, Severity::Info, Info),
        ];
        for (family, severity, expected) in cases {
            assert_eq!(family.group(severity), expected, "{family:?}/{severity:?}");
        }
    }

    #[test]
    fn spelling_families_are_recognized() {
        assert!(Family::ParolaSconosciuta.is_spelling());
        assert!(Family::Apostrofo.is_spelling());
        assert!(!Family::VerbiVaghi.is_spelling());
        assert!(!Family::FileNonSalvato.is_spelling());
    }

    #[test]
    fn instructions_group_by_severity() {
        use Family::*;
        // Avvisi in Da decidere, suggerimenti in Consigli, pesi in Informazioni.
        assert_eq!(FileRiferimento.group(Severity::Warning), Group::Decide);
        assert_eq!(CopiaIstruzioni.group(Severity::Warning), Group::Decide);
        assert_eq!(CopiaIstruzioni.group(Severity::Suggestion), Group::Advice);
        assert_eq!(FileGrande.group(Severity::Suggestion), Group::Advice);
        assert_eq!(RegolaPercorsi.group(Severity::Suggestion), Group::Advice);
        assert_eq!(PesoIstruzioni.group(Severity::Info), Group::Info);
        assert_eq!(RiferimentiIstruzioni.group(Severity::Info), Group::Info);
    }

    #[test]
    fn order_puts_groups_then_families_then_text() {
        let metas = [
            meta(Family::Enfasi, Severity::Suggestion, 4..8),
            meta(Family::VerbiVaghi, Severity::Suggestion, 20..25),
            meta(Family::Apostrofo, Severity::Suggestion, 2..3),
            meta(Family::FileRiferimento, Severity::Warning, 30..35),
            meta(Family::Variabile, Severity::Info, 10..12),
            meta(Family::VerbiVaghi, Severity::Suggestion, 1..5),
            meta(Family::VerificaAssente, Severity::Warning, 0..0),
        ];
        let order = order_indices(&metas);
        let groups: Vec<Group> = order.iter().map(|&i| metas[i].group()).collect();
        assert_eq!(
            groups,
            [
                Group::Decide,
                Group::Advice,
                Group::Advice,
                Group::Advice,
                Group::Advice,
                Group::Spelling,
                Group::Info,
            ]
        );
        // Decide: FileRiferimento. Consigli: Verifica assente (rank 0), Verbi vaghi per testo
        // (rank 10), poi Enfasi (rank 17). Ortografia: Apostrofo. Informazioni: Variabile.
        assert_eq!(order, vec![3, 6, 5, 1, 0, 2, 4]);
    }

    #[test]
    fn merge_advice_of_the_same_family_into_one_row_with_count() {
        let metas = [
            meta(Family::VerbiVaghi, Severity::Suggestion, 10..15),
            meta(Family::VerbiVaghi, Severity::Suggestion, 2..7),
            meta(Family::Enfasi, Severity::Suggestion, 20..24),
            meta(Family::VerbiVaghi, Severity::Suggestion, 30..35),
            meta(Family::FileRiferimento, Severity::Warning, 0..1),
        ];
        let arranged = arrange(&metas);
        // FileRiferimento da solo; i tre verbi vaghi in una riga ordinata per testo; enfasi da sola.
        let rows: Vec<(Family, Vec<usize>)> =
            arranged.rows.iter().map(|r| (r.family, r.indices.clone())).collect();
        assert_eq!(
            rows,
            vec![
                (Family::FileRiferimento, vec![4]),
                (Family::VerbiVaghi, vec![1, 0, 3]),
                (Family::Enfasi, vec![2]),
            ]
        );
        assert_eq!(arranged.rows[1].count(), 3);
    }

    #[test]
    fn first_five_advice_rows_are_shown_and_the_rest_counted() {
        let metas: Vec<Meta> = [
            Family::VerbiVaghi,
            Family::Enfasi,
            Family::FormaRisposta,
            Family::Negazioni,
            Family::RichiesteSparse,
            Family::MaterialeNonDelimitato,
            Family::FormuleAVuoto,
        ]
        .into_iter()
        .enumerate()
        .map(|(i, f)| meta(f, Severity::Suggestion, i * 10..i * 10 + 2))
        .collect();
        let arranged = arrange(&metas);
        assert_eq!(arranged.rows.iter().filter(|r| r.group == Group::Advice).count(), 7);
        assert_eq!(arranged.shown_advice(), MAX_ADVICE);
        assert_eq!(arranged.more_advice, 2);
        assert_eq!(arranged.shown_advice_notes(), MAX_ADVICE);
    }

    #[test]
    fn advice_inside_a_decision_on_the_same_word_stays_hidden_until_resolved() {
        let decision = meta(Family::FileRiferimento, Severity::Warning, 0..5);
        let inside = meta(Family::VerbiVaghi, Severity::Suggestion, 1..4);
        let outside = meta(Family::Enfasi, Severity::Suggestion, 6..9);
        let metas = [decision.clone(), inside.clone(), outside.clone()];
        assert!(hidden_by_decision(&metas, 1));
        assert!(!hidden_by_decision(&metas, 2));
        let arranged = arrange(&metas);
        assert_eq!(arranged.hidden, vec![1]);
        assert!(arranged.rows.iter().all(|r| r.indices != vec![1]));
        // Risolta la cosa da decidere, il consiglio compare.
        let resolved = [inside.clone(), outside.clone()];
        assert!(!hidden_by_decision(&resolved, 0));
        let after = arrange(&resolved);
        assert!(after.hidden.is_empty());
        assert_eq!(after.rows.iter().map(|r| r.indices[0]).collect::<Vec<_>>(), vec![0, 1]);
    }

    #[test]
    fn next_note_crosses_group_and_stops_at_the_end() {
        let metas = [
            meta(Family::VerbiVaghi, Severity::Suggestion, 10..12),
            meta(Family::VerificaAssente, Severity::Warning, 0..0),
            meta(Family::FileRiferimento, Severity::Warning, 20..25),
            meta(Family::FileNonSalvato, Severity::Warning, 30..34),
            meta(Family::Enfasi, Severity::Suggestion, 1..2),
        ];
        // Ordine: FileRiferimento (2), FileNonSalvato (3), VerificaAssente (1), Verbi vaghi (0),
        // Enfasi (4).
        assert_eq!(next_after(&metas, 2), Some(3));
        // Fine gruppo «Da decidere» → inizio «Consigli».
        assert_eq!(next_after(&metas, 3), Some(1));
        assert_eq!(next_after(&metas, 1), Some(0));
        assert_eq!(next_after(&metas, 0), Some(4));
        // Fine elenco.
        assert_eq!(next_after(&metas, 4), None);
    }

    #[test]
    fn next_note_skips_a_hidden_advice() {
        let metas = [
            meta(Family::FileRiferimento, Severity::Warning, 0..5),
            meta(Family::VerbiVaghi, Severity::Suggestion, 1..4),
            meta(Family::Enfasi, Severity::Suggestion, 6..9),
        ];
        assert_eq!(next_after(&metas, 0), Some(2));
    }

    #[test]
    fn next_after_meta_follows_the_new_order_and_opens_unmasked_advice() {
        let anchor = meta(Family::FileRiferimento, Severity::Warning, 0..5);
        // Tolta la cosa da decidere, il consiglio prima nascosto è il successivo.
        let metas = [
            meta(Family::VerbiVaghi, Severity::Suggestion, 1..4),
            meta(Family::Enfasi, Severity::Suggestion, 6..9),
        ];
        assert_eq!(next_after_meta(&metas, &anchor), Some(0));
        let decide_first = meta(Family::FileRiferimento, Severity::Warning, 20..25);
        let decide_last = meta(Family::FileNonSalvato, Severity::Warning, 30..34);
        let advice_last = meta(Family::Enfasi, Severity::Suggestion, 6..9);
        let all = [
            meta(Family::VerbiVaghi, Severity::Suggestion, 1..4),
            decide_first.clone(),
            decide_last.clone(),
            advice_last.clone(),
        ];
        // Dentro «Da decidere» passa alla cosa successiva.
        assert_eq!(next_after_meta(&all, &decide_first), Some(2));
        // Fine gruppo «Da decidere» → primo «Consigli».
        assert_eq!(next_after_meta(&all, &decide_last), Some(0));
        // Fine elenco: nessuna nota successiva.
        assert_eq!(next_after_meta(&all, &advice_last), None);
        // Ortografia e Informazioni vengono dopo i Consigli, come nel pannello.
        let late = [
            meta(Family::ParolaSconosciuta, Severity::Suggestion, 0..3),
            meta(Family::FileRiferimento, Severity::Warning, 10..12),
        ];
        assert_eq!(next_after_meta(&late, &meta(Family::FileRiferimento, Severity::Warning, 10..12)), Some(0));
    }

    #[test]
    fn visible_steps_wrap_and_start_from_ends() {
        let metas = [
            meta(Family::Enfasi, Severity::Suggestion, 10..12),
            meta(Family::FileRiferimento, Severity::Warning, 0..4),
        ];
        assert_eq!(step_visible(&metas, None, true), Some(1));
        assert_eq!(step_visible(&metas, None, false), Some(0));
        assert_eq!(step_visible(&metas, Some(1), true), Some(0));
        assert_eq!(step_visible(&metas, Some(0), true), Some(1));
        assert_eq!(step_visible(&metas, Some(0), false), Some(1));
    }
}
