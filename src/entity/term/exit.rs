//! Uscita del programma di un pane: avvio non riuscito.

use crate::entity::i18n::{fill, tr};

/// Avvio non riuscito: testo da mostrare e se proporre il pulsante «Apri config.toml».
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StartFailure {
    pub text: String,
    /// Il comando non è stato trovato: serve installarlo o correggerlo in `config.toml`.
    pub command_not_found: bool,
}

/// `true` se il codice o l'output dicono che il comando non è stato trovato (`cmd.exe`: 9009
/// oppure «non è riconosciuto» / «is not recognized»).
pub fn command_not_found(code: u32, rows: &[&str]) -> bool {
    if code == 9009 {
        return true;
    }
    rows.iter().any(|r| {
        let s = r.to_lowercase();
        s.contains("non è riconosciuto") || s.contains("non e' riconosciuto") || s.contains("is not recognized")
    })
}

/// Messaggio per un programma uscito subito con il codice `code`, con le ultime righe che ha
/// scritto; `None` se è uscito senza errori. `command` è il comando cercato e `config_key` la
/// chiave di `config.toml` da correggere (`claude_command`, `codex_command`, …), se c'è.
pub fn start_failure(code: u32, rows: &[String], command: &str, config_key: Option<&str>) -> Option<StartFailure> {
    if code == 0 {
        return None;
    }
    let text: Vec<&str> = rows.iter().map(|r| r.trim()).filter(|r| !r.is_empty()).collect();
    let tail = text[text.len().saturating_sub(12)..].join("\n");
    let not_found = command_not_found(code, &text);
    let head = if not_found {
        let command = command.trim();
        match (command.is_empty(), config_key) {
            (false, Some(key)) => fill(
                "Il comando «{}» non è stato trovato. L'agente va installato oppure il comando va corretto in config.toml ({}).",
                &[command, key],
            ),
            (false, None) => fill(
                "Il comando «{}» non è stato trovato. Va installato oppure il comando va corretto in config.toml.",
                &[command],
            ),
            (true, Some(key)) => fill("Il comando non è stato trovato. Va installato oppure va corretto in config.toml ({}).", &[key]),
            (true, None) => tr("Il comando non è stato trovato. Va installato oppure va corretto in config.toml.").to_string(),
        }
    } else {
        fill("Il programma si è chiuso subito (codice {}).", &[&code.to_string()])
    };
    let text = if tail.is_empty() { head } else { format!("{head}\n\n{tail}") };
    Some(StartFailure { text, command_not_found: not_found })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Codice 0: nessun errore; altrimenti codice e ultime 12 righe non vuote, senza spazi ai bordi.
    #[test]
    fn start_failure_message() {
        assert_eq!(start_failure(0, &["errore".into()], "claude", Some("claude_command")), None);
        let rows: Vec<String> = (1..=15).map(|i| format!("  riga {i}  ")).chain(["".into(), "   ".into()]).collect();
        let msg = start_failure(2, &rows, "claude", Some("claude_command")).unwrap();
        assert!(!msg.command_not_found);
        assert!(msg.text.contains("(codice 2)"), "{}", msg.text);
        assert!(!msg.text.contains("riga 3\n"), "{}", msg.text);
        assert!(msg.text.contains("riga 4\n"), "{}", msg.text);
        assert!(msg.text.ends_with("riga 15"), "{}", msg.text);
        assert!(start_failure(1, &[], "claude", Some("claude_command")).unwrap().text.ends_with("(codice 1)."));
    }

    /// Il comando non trovato si riconosce dal codice 9009 o dal testo di cmd (italiano/inglese).
    #[test]
    fn command_not_found_detection() {
        assert!(command_not_found(9009, &[]));
        assert!(command_not_found(1, &["'claude' non è riconosciuto come comando interno o esterno"]));
        assert!(command_not_found(1, &["'claude' is not recognized as an internal or external command"]));
        assert!(command_not_found(1, &["non e' riconosciuto"]));
        assert!(!command_not_found(1, &["errore generico"]));
        assert!(!command_not_found(2, &[]));
    }

    /// Comando non trovato: dice quale comando è stato cercato, la chiave di config.toml e
    /// mantiene sotto le ultime righe dell'output.
    #[test]
    fn agent_not_found_message() {
        let rows = vec!["'claude' non è riconosciuto come comando interno o esterno".to_string()];
        let msg = start_failure(9009, &rows, "claude", Some("claude_command")).unwrap();
        assert!(msg.command_not_found);
        assert!(msg.text.contains("«claude»"), "{}", msg.text);
        assert!(msg.text.contains("config.toml"), "{}", msg.text);
        assert!(msg.text.contains("claude_command"), "{}", msg.text);
        assert!(msg.text.contains("non è riconosciuto"), "{}", msg.text);
        let msg = start_failure(9009, &[], "mio-agente", None).unwrap();
        assert!(msg.command_not_found);
        assert!(msg.text.contains("«mio-agente»"), "{}", msg.text);
        assert!(!msg.text.contains("claude"), "{}", msg.text);
        let msg = start_failure(1, &["'codex' non è riconosciuto come comando interno o esterno".into()], "", Some("codex_command")).unwrap();
        assert!(msg.text.contains("config.toml (codex_command)."), "{}", msg.text);
    }
}
