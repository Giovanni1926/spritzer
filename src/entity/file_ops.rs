//! Regole pure per copiare e spostare file nell'albero dell'explorer: nomi delle copie,
//! destinazioni vietate, voci su cui agisce un'operazione sulla selezione multipla dell'albero.
//! Niente accesso al disco (lo fa `boundary::system::file_ops`).

use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// Nome di una copia: «nome - copia.ext» per `n = 1`, «nome - copia (2).ext» per `n = 2`...
/// Per le cartelle (`dir`) il punto nel nome non separa un'estensione.
pub fn copy_name(name: &str, n: usize, dir: bool) -> String {
    let (stem, ext) = if dir {
        (name, "")
    } else {
        match name.rfind('.') {
            // Un punto iniziale (".gitignore") non è un'estensione.
            Some(i) if i > 0 => (&name[..i], &name[i..]),
            _ => (name, ""),
        }
    };
    if n <= 1 {
        format!("{stem} - copia{ext}")
    } else {
        format!("{stem} - copia ({n}){ext}")
    }
}

/// Primo nome libero fra «nome - copia», «nome - copia (2)»... secondo `exists`.
pub fn unique_copy_name(name: &str, dir: bool, exists: impl Fn(&str) -> bool) -> String {
    (1..)
        .map(|n| copy_name(name, n, dir))
        .find(|c| !exists(c))
        .unwrap_or_else(|| copy_name(name, 1, dir))
}

fn norm(p: &Path) -> String {
    p.to_string_lossy().replace('/', "\\").trim_end_matches('\\').to_lowercase()
}

/// Stesso percorso (Windows ignora maiuscole/minuscole e il tipo di barra).
pub fn same_path(a: &Path, b: &Path) -> bool {
    norm(a) == norm(b)
}

/// `path` è `base` o sta dentro `base`.
pub fn is_inside(path: &Path, base: &Path) -> bool {
    let (p, b) = (norm(path), norm(base));
    p == b || p.strip_prefix(&b).is_some_and(|r| r.starts_with('\\'))
}

/// Cosa fare di `src` rilasciato/incollato nella cartella `dest`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Si può fare.
    Ok,
    /// Nessuna operazione: spostare nella cartella in cui già si trova.
    Noop,
    /// Vietato: una cartella dentro sé stessa o una sua sottocartella.
    Forbidden,
}

/// Verifica `src` → `dest` (cartella). `mv` = spostamento (false = copia).
pub fn verdict(src: &Path, dest: &Path, mv: bool) -> Verdict {
    if is_inside(dest, src) && !same_path(dest, src.parent().unwrap_or(Path::new(""))) {
        return Verdict::Forbidden;
    }
    if mv && src.parent().is_some_and(|p| same_path(p, dest)) {
        return Verdict::Noop;
    }
    Verdict::Ok
}

/// Voci su cui agisce un'operazione su più voci: tolte quelle che stanno dentro un'altra voce
/// dell'elenco (una cartella porta con sé il suo contenuto) e i doppioni; l'ordine resta.
pub fn top_level(paths: &[PathBuf]) -> Vec<PathBuf> {
    let all: HashSet<String> = paths.iter().map(|p| norm(p)).collect();
    let mut seen = HashSet::new();
    paths
        .iter()
        .filter(|p| seen.insert(norm(p)) && !p.ancestors().skip(1).any(|a| !a.as_os_str().is_empty() && all.contains(&norm(a))))
        .cloned()
        .collect()
}

/// Voci su cui agisce un comando (menu contestuale, trascinamento) partito dalla riga `row`:
/// tutta la selezione se la riga ne fa parte, altrimenti la sola riga.
pub fn acting_on(selection: &[PathBuf], row: &Path) -> Vec<PathBuf> {
    if selection.iter().any(|p| same_path(p, row)) { top_level(selection) } else { vec![row.to_path_buf()] }
}

/// Testo per «Copia come percorso»: un percorso per riga, separati da CRLF.
pub fn paths_text(paths: &[PathBuf]) -> String {
    paths.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join("\r\n")
}

/// Domanda della conferma unica per eliminare `paths` (già passate da [`top_level`]): per una voce
/// il suo nome, per più voci il loro numero. `None` se non c'è niente da eliminare.
pub fn delete_question(paths: &[PathBuf], is_dir: impl Fn(&Path) -> bool) -> Option<String> {
    use crate::entity::i18n::fill;
    match paths {
        [] => None,
        [p] => {
            let name = p.file_name()?.to_string_lossy().into_owned();
            Some(if is_dir(p) {
                fill("Eliminare definitivamente la cartella «{}»\ne tutto quello che contiene?", &[&name])
            } else {
                fill("Eliminare definitivamente «{}»?", &[&name])
            })
        }
        _ => {
            let n = paths.len().to_string();
            Some(if paths.iter().any(|p| is_dir(p)) {
                fill("Eliminare definitivamente {} elementi?\nLe cartelle si eliminano con tutto quello che contengono.", &[&n])
            } else {
                fill("Eliminare definitivamente {} elementi?", &[&n])
            })
        }
    }
}

/// Verifica di un gruppo di voci `srcs` rilasciato nella cartella `dest`: vietato se lo è per una
/// voce (una cartella dentro sé stessa), nessuna operazione se nessuna voce cambierebbe posto.
pub fn drop_verdict(srcs: &[PathBuf], dest: &Path, mv: bool) -> Verdict {
    let mut out = Verdict::Noop;
    for s in srcs {
        match verdict(s, dest, mv) {
            Verdict::Forbidden => return Verdict::Forbidden,
            Verdict::Ok => out = Verdict::Ok,
            Verdict::Noop => {}
        }
    }
    out
}

/// Operazione pianificata: da `src` a `target` (percorso finale completo).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub src: PathBuf,
    pub target: PathBuf,
    pub mv: bool,
    /// Il target esiste e va sostituito.
    pub overwrite: bool,
}

/// Sostituisce il prefisso `from` di `path` con `to` (per seguire un file spostato).
pub fn rebase(path: &Path, from: &Path, to: &Path) -> Option<PathBuf> {
    if !is_inside(path, from) {
        return None;
    }
    let rest = path.strip_prefix(from).ok()?;
    Some(if rest.as_os_str().is_empty() { to.to_path_buf() } else { to.join(rest) })
}

/// Passo eseguito sul disco da un'operazione dell'albero; il suo inverso riporta indietro
/// l'operazione.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// Sposta o rinomina `from` in `to`.
    Move { from: PathBuf, to: PathBuf },
    /// Copia `from` in `to`.
    Copy { from: PathBuf, to: PathBuf },
    /// Elimina definitivamente `path` (per togliere una copia annullandola).
    Remove { path: PathBuf },
}

/// Tipo di operazione sul file system dell'albero, per il messaggio in barra di stato.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpKind {
    Copy,
    Move,
    Delete,
}

/// Operazione completata e annullabile: i passi fatti (`forward`, da rieseguire per rifarla), i
/// passi che la annullano (`undo`) e i dati per il messaggio.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UndoEntry {
    pub kind: OpKind,
    /// Nome (del primo elemento) per il messaggio di una voce sola.
    pub name: String,
    /// Quante voci ha toccato l'operazione.
    pub count: usize,
    pub forward: Vec<Step>,
    pub undo: Vec<Step>,
}

impl UndoEntry {
    /// Costruisce la voce calcolando l'inverso dei passi.
    pub fn new(kind: OpKind, name: impl Into<String>, count: usize, forward: Vec<Step>) -> Self {
        let undo = inverse_steps(&forward);
        Self { kind, name: name.into(), count, forward, undo }
    }
}

/// Passi che annullano `steps`, nell'ordine in cui vanno eseguiti (inverso, dal fondo).
pub fn inverse_steps(steps: &[Step]) -> Vec<Step> {
    steps
        .iter()
        .rev()
        .map(|s| match s {
            Step::Move { from, to } => Step::Move { from: to.clone(), to: from.clone() },
            Step::Copy { to, .. } => Step::Remove { path: to.clone() },
            Step::Remove { path } => Step::Remove { path: path.clone() },
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_names() {
        assert_eq!(copy_name("a.txt", 1, false), "a - copia.txt");
        assert_eq!(copy_name("a.txt", 2, false), "a - copia (2).txt");
        assert_eq!(copy_name("a.tar.gz", 1, false), "a.tar - copia.gz");
        assert_eq!(copy_name(".gitignore", 1, false), ".gitignore - copia");
        assert_eq!(copy_name("noext", 3, false), "noext - copia (3)");
        assert_eq!(copy_name("v1.2", 1, true), "v1.2 - copia");
    }

    #[test]
    fn unique_names() {
        let taken = ["a - copia.txt", "a - copia (2).txt"];
        assert_eq!(unique_copy_name("a.txt", false, |n| taken.contains(&n)), "a - copia (3).txt");
        assert_eq!(unique_copy_name("b.txt", false, |_| false), "b - copia.txt");
    }

    #[test]
    fn verdicts() {
        let p = Path::new;
        assert_eq!(verdict(p("C:\\r\\a"), p("C:\\r\\a"), true), Verdict::Forbidden);
        assert_eq!(verdict(p("C:\\r\\a"), p("C:\\r\\a\\b"), true), Verdict::Forbidden);
        assert_eq!(verdict(p("C:\\r\\a"), p("C:\\r\\a\\b"), false), Verdict::Forbidden);
        assert_eq!(verdict(p("C:\\r\\a"), p("C:\\r"), true), Verdict::Noop);
        assert_eq!(verdict(p("C:\\r\\a"), p("c:\\R"), true), Verdict::Noop);
        assert_eq!(verdict(p("C:\\r\\a"), p("C:\\r"), false), Verdict::Ok);
        assert_eq!(verdict(p("C:\\r\\a"), p("C:\\r\\ab"), true), Verdict::Ok);
        assert_eq!(verdict(p("C:\\r\\a.txt"), p("C:\\r\\d"), true), Verdict::Ok);
    }

    #[test]
    fn top_level_drops_children_and_duplicates() {
        let v = |s: &[&str]| s.iter().map(PathBuf::from).collect::<Vec<_>>();
        // Figli (anche profondi) di una cartella dell'elenco: tolti, prima o dopo che sia.
        assert_eq!(
            top_level(&v(&["C:\\r\\a\\f.txt", "C:\\r\\a", "C:\\r\\a\\s\\g.txt", "C:\\r\\ab", "C:\\r\\b.txt"])),
            v(&["C:\\r\\a", "C:\\r\\ab", "C:\\r\\b.txt"])
        );
        // Doppioni (anche con maiuscole diverse): il primo resta.
        assert_eq!(top_level(&v(&["C:\\r\\x", "c:\\R\\X", "C:\\r\\y"])), v(&["C:\\r\\x", "C:\\r\\y"]));
        assert!(top_level(&[]).is_empty());
    }

    #[test]
    fn acting_on_selection_or_row() {
        let sel = vec![PathBuf::from("C:\\r\\a"), PathBuf::from("C:\\r\\a\\f.txt"), PathBuf::from("C:\\r\\b.txt")];
        assert_eq!(acting_on(&sel, Path::new("C:\\r\\b.txt")), vec![PathBuf::from("C:\\r\\a"), PathBuf::from("C:\\r\\b.txt")]);
        assert_eq!(acting_on(&sel, Path::new("C:\\r\\a\\f.txt")).len(), 2, "anche dalla riga di un figlio vale tutta la selezione");
        assert_eq!(acting_on(&sel, Path::new("C:\\r\\c.txt")), vec![PathBuf::from("C:\\r\\c.txt")]);
        assert_eq!(acting_on(&[], Path::new("C:\\r\\c.txt")), vec![PathBuf::from("C:\\r\\c.txt")]);
    }

    #[test]
    fn paths_text_joins_one_per_line_with_crlf() {
        let p = |s: &str| PathBuf::from(s);
        assert_eq!(paths_text(&[]), "");
        assert_eq!(paths_text(&[p("C:\\r\\a.txt")]), "C:\\r\\a.txt");
        let sel = vec![p("C:\\r\\a"), p("C:\\r\\a\\f.txt"), p("C:\\r\\b.txt")];
        let paths = acting_on(&sel, Path::new("C:\\r\\b.txt"));
        assert_eq!(paths_text(&paths), "C:\\r\\a\r\nC:\\r\\b.txt");
    }

    #[test]
    fn delete_questions() {
        let dir = |p: &Path| !p.to_string_lossy().contains('.');
        assert_eq!(delete_question(&[], dir), None);
        assert_eq!(delete_question(&[PathBuf::from("C:\\r\\b.txt")], dir).unwrap(), "Eliminare definitivamente «b.txt»?");
        assert!(delete_question(&[PathBuf::from("C:\\r\\a")], dir).unwrap().contains("la cartella «a»"));
        let two = [PathBuf::from("C:\\r\\b.txt"), PathBuf::from("C:\\r\\c.txt")];
        assert_eq!(delete_question(&two, dir).unwrap(), "Eliminare definitivamente 2 elementi?");
        let three = [PathBuf::from("C:\\r\\a"), PathBuf::from("C:\\r\\b.txt"), PathBuf::from("C:\\r\\c.txt")];
        let q = delete_question(&three, dir).unwrap();
        assert!(q.starts_with("Eliminare definitivamente 3 elementi?") && q.contains("cartelle"));
    }

    #[test]
    fn drop_verdicts_for_groups() {
        let v = |s: &[&str]| s.iter().map(PathBuf::from).collect::<Vec<_>>();
        let p = Path::new;
        assert_eq!(drop_verdict(&v(&["C:\\r\\a.txt", "C:\\r\\b.txt"]), p("C:\\r\\d"), true), Verdict::Ok);
        // Una cartella del gruppo dentro sé stessa: vietato per tutto il gruppo.
        assert_eq!(drop_verdict(&v(&["C:\\r\\a.txt", "C:\\r\\d"]), p("C:\\r\\d\\s"), true), Verdict::Forbidden);
        assert_eq!(drop_verdict(&v(&["C:\\r\\a.txt", "C:\\r\\d"]), p("C:\\r\\d"), false), Verdict::Forbidden);
        // Tutte già nella cartella: niente da fare; basta una che cambia posto.
        assert_eq!(drop_verdict(&v(&["C:\\r\\a.txt", "C:\\r\\b.txt"]), p("C:\\r"), true), Verdict::Noop);
        assert_eq!(drop_verdict(&v(&["C:\\r\\a.txt", "C:\\r\\d\\c.txt"]), p("C:\\r"), true), Verdict::Ok);
        assert_eq!(drop_verdict(&v(&["C:\\r\\a.txt"]), p("C:\\r"), false), Verdict::Ok, "copia nella stessa cartella");
        assert_eq!(drop_verdict(&[], p("C:\\r"), true), Verdict::Noop);
    }

    #[test]
    fn rebasing() {
        let p = Path::new;
        assert_eq!(rebase(p("C:\\r\\a\\f.txt"), p("C:\\r\\a"), p("C:\\r\\d\\a")), Some(PathBuf::from("C:\\r\\d\\a\\f.txt")));
        assert_eq!(rebase(p("C:\\r\\a"), p("C:\\r\\a"), p("C:\\r\\d\\a")), Some(PathBuf::from("C:\\r\\d\\a")));
        assert_eq!(rebase(p("C:\\r\\ab"), p("C:\\r\\a"), p("C:\\x")), None);
    }

    #[test]
    fn undo_steps_are_the_inverse_in_reverse_order() {
        let p = PathBuf::from;
        let steps = vec![
            Step::Move { from: p("C:\\r\\x"), to: p("C:\\bk\\x") },
            Step::Copy { from: p("C:\\r\\a.txt"), to: p("C:\\r\\d\\a.txt") },
        ];
        assert_eq!(
            inverse_steps(&steps),
            vec![
                Step::Remove { path: p("C:\\r\\d\\a.txt") },
                Step::Move { from: p("C:\\bk\\x"), to: p("C:\\r\\x") },
            ]
        );
        let e = UndoEntry::new(OpKind::Copy, "a.txt", 1, steps);
        assert_eq!(e.forward.len(), 2);
        assert_eq!(e.undo.len(), 2);
    }
}
