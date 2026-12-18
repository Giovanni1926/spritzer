//! Uscita del programma di un pane: avvio non riuscito.

/// Messaggio per un programma uscito subito con il codice `code`, con le ultime righe che ha
/// scritto; `None` se è uscito senza errori.
pub fn start_failure(code: u32, rows: &[String]) -> Option<String> {
    if code == 0 {
        return None;
    }
    let text: Vec<&str> = rows.iter().map(|r| r.trim()).filter(|r| !r.is_empty()).collect();
    let tail = text[text.len().saturating_sub(12)..].join("\n");
    Some(crate::entity::i18n::fill("Il programma si è chiuso subito (codice {}).\n\n{}", &[&code.to_string(), &tail]).trim_end().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Codice 0: nessun errore; altrimenti codice e ultime 12 righe non vuote, senza spazi ai bordi.
    #[test]
    fn start_failure_message() {
        assert_eq!(start_failure(0, &["errore".into()]), None);
        let rows: Vec<String> = (1..=15).map(|i| format!("  riga {i}  ")).chain(["".into(), "   ".into()]).collect();
        let msg = start_failure(2, &rows).unwrap();
        assert!(msg.contains("(codice 2)"), "{msg}");
        assert!(!msg.contains("riga 3\n"), "{msg}");
        assert!(msg.contains("riga 4\n"), "{msg}");
        assert!(msg.ends_with("riga 15"), "{msg}");
        assert!(start_failure(1, &[]).unwrap().ends_with("(codice 1)."));
    }
}
