//! Regole pure per copiare e spostare file nell'albero dell'explorer: nomi delle copie,
//! destinazioni vietate. Niente accesso al disco (lo fa `boundary::system::file_ops`).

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
    fn rebasing() {
        let p = Path::new;
        assert_eq!(rebase(p("C:\\r\\a\\f.txt"), p("C:\\r\\a"), p("C:\\r\\d\\a")), Some(PathBuf::from("C:\\r\\d\\a\\f.txt")));
        assert_eq!(rebase(p("C:\\r\\a"), p("C:\\r\\a"), p("C:\\r\\d\\a")), Some(PathBuf::from("C:\\r\\d\\a")));
        assert_eq!(rebase(p("C:\\r\\ab"), p("C:\\r\\a"), p("C:\\x")), None);
    }
}
