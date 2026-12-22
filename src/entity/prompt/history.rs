//! Percorsi citati nel prompt che non esistono più: nome nuovo o commit di cancellazione.
//!
//! La parte git sta nel Boundary (`src/boundary/system/git.rs`): [`HistoryEntry`] è la voce
//! che arriva dalla cronologia, dalla più recente. Qui si cerca il percorso sparito e si
//! compone la nota; senza voci (o senza git) non c'è nota e resta quella di file non trovato.

use crate::entity::i18n;

/// Una modifica rilevante vista dalla cronologia git: una rinomina o una cancellazione.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryEntry {
    /// Percorso prima della modifica (relativo alla radice del repository, con `/`).
    pub from: String,
    /// Nuovo percorso se rinominato; `None` se cancellato.
    pub to: Option<String>,
    /// Commit che ha fatto la modifica (abbreviato).
    pub commit: String,
}

/// Destino di un percorso che non esiste più.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fate {
    /// Rinominato in `to` nel commit `commit`.
    Renamed { to: String, commit: String },
    /// Cancellato nel commit `commit`.
    Deleted { commit: String },
}

impl Fate {
    /// Nota per l'utente sul percorso `from`.
    pub fn note(&self, from: &str) -> String {
        match self {
            Fate::Renamed { to, commit } => {
                i18n::fill("«{}» non esiste più: rinominato in «{}» nel commit {}.", &[from, to, commit])
            }
            Fate::Deleted { commit } => {
                i18n::fill("«{}» non esiste più: cancellato nel commit {}.", &[from, commit])
            }
        }
    }
}

/// Chiave di confronto di un percorso citato o di git: `/`, senza `./`, minuscola.
fn norm(p: &str) -> String {
    let p = p.trim().replace('\\', "/");
    let p = p.strip_prefix("./").unwrap_or(&p);
    p.trim_end_matches('/').to_lowercase()
}

/// Destino del percorso `path` fra le voci della cronologia (dalla più recente).
/// La prima voce che lo nomina come percorso di partenza vince.
pub fn fate_of(path: &str, entries: &[HistoryEntry]) -> Option<Fate> {
    let want = norm(path);
    if want.is_empty() {
        return None;
    }
    entries.iter().find(|e| norm(&e.from) == want).map(|e| match &e.to {
        Some(to) => Fate::Renamed { to: to.clone(), commit: e.commit.clone() },
        None => Fate::Deleted { commit: e.commit.clone() },
    })
}

/// Nota per il percorso sparito `path`, oppure `None` se la cronologia non lo conosce
/// (in quel caso resta la nota di file non trovato).
pub fn note(path: &str, entries: &[HistoryEntry]) -> Option<String> {
    let fate = fate_of(path, entries)?;
    let shown = path.trim().replace('\\', "/");
    Some(fate.note(&shown))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn renamed(from: &str, to: &str, commit: &str) -> HistoryEntry {
        HistoryEntry { from: from.into(), to: Some(to.into()), commit: commit.into() }
    }

    fn deleted(from: &str, commit: &str) -> HistoryEntry {
        HistoryEntry { from: from.into(), to: None, commit: commit.into() }
    }

    #[test]
    fn renamed_path_names_new_file_and_commit() {
        let entries = [renamed("src/vecchio.rs", "src/nuovo.rs", "abc1234")];
        let fate = fate_of("src/vecchio.rs", &entries).unwrap();
        assert_eq!(fate, Fate::Renamed { to: "src/nuovo.rs".into(), commit: "abc1234".into() });
        let note = note("src/vecchio.rs", &entries).unwrap();
        assert!(note.contains("src/vecchio.rs") && note.contains("src/nuovo.rs") && note.contains("abc1234"), "{note}");
    }

    #[test]
    fn deleted_path_names_commit() {
        let entries = [deleted("src/tolto.rs", "def5678")];
        assert_eq!(fate_of("src/tolto.rs", &entries), Some(Fate::Deleted { commit: "def5678".into() }));
        let note = note("src/tolto.rs", &entries).unwrap();
        assert!(note.contains("src/tolto.rs") && note.contains("def5678"), "{note}");
    }

    #[test]
    fn unknown_path_has_no_note() {
        let entries = [renamed("src/vecchio.rs", "src/nuovo.rs", "abc1234"), deleted("src/tolto.rs", "def5678")];
        assert_eq!(fate_of("src/mai-esistito.rs", &entries), None);
        assert_eq!(note("src/mai-esistito.rs", &entries), None);
        assert_eq!(note("src/vecchio.rs", &[]), None);
        assert_eq!(note("", &entries), None);
    }

    #[test]
    fn paths_are_compared_normalized_and_newest_wins() {
        // Lo stesso nome può essere stato rinominato, ricreato e rinominato di nuovo.
        let entries = [
            renamed("src/a.rs", "src/c.rs", "2222222"),
            renamed("src/a.rs", "src/b.rs", "1111111"),
            deleted("src\\X.TXT", "3333333"),
        ];
        assert_eq!(
            fate_of("src/a.rs", &entries),
            Some(Fate::Renamed { to: "src/c.rs".into(), commit: "2222222".into() })
        );
        assert_eq!(
            fate_of("./src\\A.RS", &entries),
            Some(Fate::Renamed { to: "src/c.rs".into(), commit: "2222222".into() })
        );
        assert_eq!(fate_of("SRC/x.txt", &entries), Some(Fate::Deleted { commit: "3333333".into() }));
        let note = note("src\\X.TXT", &entries).unwrap();
        assert!(note.contains("src/X.TXT") && note.contains("3333333"), "{note}");
    }
}
