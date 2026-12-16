//! Percorsi di file trascinati sulla finestra, pronti da incollare in un terminale: virgolette e
//! traduzione secondo la shell del pane (Windows, WSL, sandbox Linux).

/// Percorso Windows per cmd/PowerShell: tra `"…"` solo se contiene spazi o caratteri speciali.
pub fn windows_arg(path: &str) -> String {
    if path.is_empty() || path.chars().any(|c| c.is_whitespace() || "&()[]{}^=;!'+,`~%\"$#@|<>".contains(c)) {
        format!("\"{}\"", path.replace('"', ""))
    } else {
        path.to_string()
    }
}

/// Quota per una shell POSIX con `'…'` solo se serve (`'` diventa `'\''`).
pub fn posix_quote(s: &str) -> String {
    let safe = !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || "/._-+:,@%=".contains(c));
    if safe {
        s.to_string()
    } else {
        format!("'{}'", s.replace('\'', "'\\''"))
    }
}

/// `C:\a b\c` → `/mnt/c/a b/c`. I percorsi UNC o senza lettera di unità restano com'è (con `/`).
pub fn wsl_path(path: &str) -> String {
    let b = path.as_bytes();
    if b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':' {
        let rest = path[2..].replace('\\', "/");
        let rest = rest.trim_start_matches('/');
        let drive = (b[0] as char).to_ascii_lowercase();
        if rest.is_empty() { format!("/mnt/{drive}") } else { format!("/mnt/{drive}/{rest}") }
    } else {
        path.replace('\\', "/")
    }
}

/// Argomento per una shell WSL: percorso tradotto e quotato.
pub fn wsl_arg(path: &str) -> String {
    posix_quote(&wsl_path(path))
}

/// Percorso dentro la sandbox: se `path` sta nella cartella `mount` (montata su `/work`) diventa
/// `/work/<relativo>` quotato; `None` se è fuori o non c'è nessuna cartella montata.
pub fn sandbox_arg(path: &str, mount: &str) -> Option<String> {
    let norm = |s: &str| s.replace('/', "\\").trim_end_matches('\\').to_string();
    let (m, p) = (norm(mount), norm(path));
    if m.is_empty() {
        return None;
    }
    let (ml, pl) = (m.to_lowercase(), p.to_lowercase());
    let rel = if pl == ml {
        ""
    } else if pl.starts_with(&ml) && pl.as_bytes().get(ml.len()) == Some(&b'\\') {
        &p[ml.len() + 1..]
    } else {
        return None;
    };
    let full = if rel.is_empty() { "/work".to_string() } else { format!("/work/{}", rel.replace('\\', "/")) };
    Some(posix_quote(&full))
}

/// Unisce gli argomenti con uno spazio.
pub fn join(args: impl IntoIterator<Item = String>) -> String {
    args.into_iter().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows() {
        assert_eq!(windows_arg(r"C:\a\b.txt"), r"C:\a\b.txt");
        assert_eq!(windows_arg(r"C:\a b\c.txt"), r#""C:\a b\c.txt""#);
        assert_eq!(windows_arg(r"C:\a&b"), r#""C:\a&b""#);
    }

    #[test]
    fn wsl() {
        assert_eq!(wsl_path(r"C:\a b\c"), "/mnt/c/a b/c");
        assert_eq!(wsl_arg(r"C:\a b\c"), "'/mnt/c/a b/c'");
        assert_eq!(wsl_arg(r"D:\x\y.txt"), "/mnt/d/x/y.txt");
        assert_eq!(wsl_arg(r"C:\it's"), r"'/mnt/c/it'\''s'");
    }

    #[test]
    fn sandbox() {
        assert_eq!(sandbox_arg(r"C:\p\src\a b.rs", r"C:\p").as_deref(), Some("'/work/src/a b.rs'"));
        assert_eq!(sandbox_arg(r"c:\P\x.rs", r"C:\p\").as_deref(), Some("/work/x.rs"));
        assert_eq!(sandbox_arg(r"C:\p", r"C:\p").as_deref(), Some("/work"));
        assert_eq!(sandbox_arg(r"C:\pp\x", r"C:\p"), None);
        assert_eq!(sandbox_arg(r"C:\q\x", ""), None);
    }
}
