//! Versioni di spritzer per l'avviso di aggiornamento: confronto `x.y.z` e lettura del file
//! `SHA256SUMS.txt` della release (lo stesso che usa `install.ps1`).

/// Versione `x.y.z` (eventuale `v` iniziale e suffissi `-…`/`+…` ignorati).
pub fn parse(v: &str) -> Option<(u64, u64, u64)> {
    let v = v.trim().trim_start_matches('v');
    let core = v.split(['-', '+']).next()?;
    let mut it = core.split('.').map(|p| p.parse::<u64>().ok());
    let r = (it.next()??, it.next().flatten().unwrap_or(0), it.next().flatten().unwrap_or(0));
    Some(r)
}

/// Vero se `candidate` è più recente di `current`.
pub fn newer(candidate: &str, current: &str) -> bool {
    matches!((parse(candidate), parse(current)), (Some(a), Some(b)) if a > b)
}

/// Versione del pacchetto Windows x64 elencato in `SHA256SUMS.txt` (righe `<hash>  <file>`,
/// file `spritzer-<versione>-x86_64-pc-windows-msvc.zip`); la più alta se ce n'è più d'una.
pub fn version_in_sums(text: &str) -> Option<String> {
    text.lines()
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            let hash = parts.next()?;
            let file = parts.next()?.trim_start_matches('*');
            if hash.len() != 64 || !hash.chars().all(|c| c.is_ascii_hexdigit()) {
                return None;
            }
            let v = file.strip_prefix("spritzer-")?.strip_suffix("-x86_64-pc-windows-msvc.zip")?;
            parse(v).map(|_| v.to_string())
        })
        .max_by_key(|v| parse(v))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compare_versions() {
        assert_eq!(parse("v0.1.2"), Some((0, 1, 2)));
        assert_eq!(parse("1.2"), Some((1, 2, 0)));
        assert_eq!(parse("0.2.0-beta.1"), Some((0, 2, 0)));
        assert_eq!(parse("abc"), None);
        assert!(newer("0.1.2", "0.1.1"));
        assert!(newer("0.10.0", "0.9.9"), "confronto numerico, non di testo");
        assert!(!newer("0.1.1", "0.1.1"));
        assert!(!newer("0.1.0", "0.1.1"));
        assert!(!newer("rotto", "0.1.1"));
    }

    #[test]
    fn sums_file() {
        let h = "a".repeat(64);
        let text = format!(
            "{h}  spritzer-0.1.2-x86_64-pc-windows-msvc.zip\n{h}  install.ps1\n{h} *spritzer-0.1.10-x86_64-pc-windows-msvc.zip\nrotta\n"
        );
        assert_eq!(version_in_sums(&text).as_deref(), Some("0.1.10"));
        assert_eq!(version_in_sums(&format!("{h}  install.ps1\n")), None);
        assert_eq!(version_in_sums("corto  spritzer-0.1.2-x86_64-pc-windows-msvc.zip"), None);
    }
}
