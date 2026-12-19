//! Link locali dell'anteprima Markdown: risoluzione di un target relativo, assoluto o `file://`
//! rispetto alla cartella del file `.md`.

use std::path::{Component, Path, PathBuf};

/// File o cartella esistente a cui punta un link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalTarget {
    pub path: PathBuf,
    pub is_dir: bool,
    /// Ancora dopo il `#` (già decodificata), se c'è e non è vuota.
    pub anchor: Option<String>,
}

/// Risolve `link` rispetto a `base` (cartella del file `.md`). `None` se il link non è locale
/// (http, mailto, altri schemi, sola ancora) o il percorso non esiste.
pub fn resolve(base: &Path, link: &str) -> Option<LocalTarget> {
    let link = link.trim();
    let (raw, frag) = match link.split_once('#') {
        Some((p, f)) => (p, Some(f)),
        None => (link, None),
    };
    let raw = raw.split('?').next().unwrap_or_default();
    if raw.is_empty() {
        return None;
    }
    let low = raw.to_ascii_lowercase();
    let local = if low.starts_with("file:") {
        file_url_path(raw)?
    } else if has_scheme(raw) {
        return None;
    } else {
        raw.to_string()
    };
    let decoded = percent_decode(&local);
    let p = Path::new(&decoded);
    let joined = if p.is_absolute() || decoded.starts_with(['/', '\\']) { p.to_path_buf() } else { base.join(p) };
    let path = normalize(&joined);
    let meta = std::fs::metadata(&path).ok()?;
    let anchor = frag.map(percent_decode).filter(|a| !a.is_empty());
    Some(LocalTarget { path, is_dir: meta.is_dir(), anchor })
}

/// `scheme:` di almeno due lettere (una sola lettera è un'unità di disco: `C:\x`).
fn has_scheme(s: &str) -> bool {
    match s.find(':') {
        Some(i) if i >= 2 => s[..i].chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.')),
        _ => false,
    }
}

/// Parte di percorso di un `file:` URL: `file:///C:/a` → `C:/a`, `file://host/s/a` → `//host/s/a`.
fn file_url_path(url: &str) -> Option<String> {
    let rest = url[5..].strip_prefix("//")?;
    let (host, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i + 1..]),
        None => (rest, ""),
    };
    if !host.is_empty() && !host.eq_ignore_ascii_case("localhost") {
        return Some(format!("//{host}/{path}"));
    }
    // `/C:/a` → `C:/a`; `/home/a` resta assoluto.
    let b = path.as_bytes();
    if b.len() >= 2 && b[0].is_ascii_alphabetic() && (b[1] == b'|' || b[1] == b':') {
        return Some(format!("{}:{}", b[0] as char, &path[2..]));
    }
    Some(format!("/{path}"))
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let (Some(h), Some(l)) = ((b[i + 1] as char).to_digit(16), (b[i + 2] as char).to_digit(16))
        {
            out.push((h * 16 + l) as u8);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Toglie `.` e risolve `..` senza toccare il disco (niente prefisso `\\?\`).
fn normalize(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push("..");
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("spritzer-mdlink-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("docs/sub dir")).unwrap();
        std::fs::write(d.join("docs/a.md"), "x").unwrap();
        std::fs::write(d.join("docs/sub dir/b c.md"), "x").unwrap();
        std::fs::write(d.join("root.txt"), "x").unwrap();
        d
    }

    #[test]
    fn relative_file_and_dir() {
        let d = tmp("rel");
        let base = d.join("docs");
        let t = resolve(&base, "a.md").unwrap();
        assert_eq!((t.path, t.is_dir, t.anchor), (base.join("a.md"), false, None));
        let t = resolve(&base, "./sub%20dir").unwrap();
        assert!(t.is_dir);
        assert_eq!(t.path, base.join("sub dir"));
        let t = resolve(&base, "sub dir/").unwrap();
        assert!(t.is_dir);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn parent_and_separators() {
        let d = tmp("par");
        let base = d.join("docs");
        assert_eq!(resolve(&base, "../root.txt").unwrap().path, d.join("root.txt"));
        assert_eq!(resolve(&base, "sub%20dir\\b%20c.md").unwrap().path, base.join("sub dir").join("b c.md"));
        assert_eq!(resolve(&base, "sub dir/../a.md").unwrap().path, base.join("a.md"));
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn absolute_and_file_url() {
        let d = tmp("abs");
        let base = d.join("docs");
        let abs = d.join("root.txt");
        assert_eq!(resolve(&base, &abs.to_string_lossy()).unwrap().path, abs);
        let s = abs.to_string_lossy().replace('\\', "/");
        let url = if s.starts_with('/') { format!("file://{s}") } else { format!("file:///{s}") };
        assert_eq!(resolve(&base, &url).unwrap().path, abs);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn anchor_is_kept() {
        let d = tmp("anc");
        let base = d.join("docs");
        let t = resolve(&base, "a.md#Una%20Sezione").unwrap();
        assert_eq!(t.path, base.join("a.md"));
        assert_eq!(t.anchor.as_deref(), Some("Una Sezione"));
        assert_eq!(resolve(&base, "a.md#").unwrap().anchor, None);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn missing_and_external_are_none() {
        let d = tmp("none");
        let base = d.join("docs");
        assert!(resolve(&base, "nope.md").is_none());
        assert!(resolve(&base, "#solo-ancora").is_none());
        assert!(resolve(&base, "").is_none());
        assert!(resolve(&base, "https://example.com/a.md").is_none());
        assert!(resolve(&base, "mailto:a@b.it").is_none());
        assert!(resolve(&base, "file:///non/esiste/proprio").is_none());
        let _ = std::fs::remove_dir_all(d);
    }
}
