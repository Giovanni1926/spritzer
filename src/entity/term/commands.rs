//! Comandi terminati nei pane e righe del loro output: modello puro per la riga di contesto
//! dell'hook `UserPromptSubmit` e per lo strumento MCP `terminal_tail`.
//!
//! Il contenuto dell'output non esce mai nella riga di contesto: lì vanno solo pane, comando,
//! codice di uscita e numero di righe. L'agente chiede le righe a parte con `terminal_tail`.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Oltre questo numero di comandi registrati si scartano i più vecchi.
pub const MAX_COMMANDS: usize = 500;
/// Lunghezza massima del comando mostrato nella riga di contesto.
const MAX_COMMAND_CHARS: usize = 200;

/// Comando terminato in un pane, con il suo output completo (lato app).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandRecord {
    pub pane: u32,
    pub command: String,
    /// Codice di uscita, se noto (marcatura OSC 133 D).
    #[serde(default)]
    pub exit: Option<i32>,
    /// Righe dell'output del comando.
    #[serde(default)]
    pub output: Vec<String>,
}

impl CommandRecord {
    pub fn summary(&self) -> CommandSummary {
        CommandSummary {
            pane: self.pane,
            command: self.command.clone(),
            exit: self.exit,
            lines: self.output.len(),
        }
    }
}

/// Riepilogo di un comando finito: quello che arriva all'hook, senza il contenuto dell'output.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandSummary {
    pub pane: u32,
    pub command: String,
    #[serde(default)]
    pub exit: Option<i32>,
    pub lines: usize,
}

impl CommandSummary {
    /// Una sola riga leggibile: `pane 3: cargo test sql:: (uscita 101, 57 righe)`.
    pub fn context_line(&self) -> String {
        let exit = self.exit.map(|c| c.to_string()).unwrap_or_else(|| "n/d".into());
        format!("pane {}: {} (uscita {}, {} righe)", self.pane, one_line(&self.command), exit, self.lines)
    }
}

/// Righe di contesto da mettere in `additionalContext`, una per comando; vuota se non ce ne sono.
pub fn format_context(summaries: &[CommandSummary]) -> String {
    summaries.iter().map(CommandSummary::context_line).collect::<Vec<_>>().join("\n")
}

/// Comando su una sola riga e di lunghezza contenuta.
fn one_line(command: &str) -> String {
    let flat: String = command.chars().map(|c| if c == '\r' || c == '\n' || c == '\t' { ' ' } else { c }).collect();
    let flat = flat.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= MAX_COMMAND_CHARS {
        flat
    } else {
        let mut s: String = flat.chars().take(MAX_COMMAND_CHARS).collect();
        s.push('…');
        s
    }
}

/// Elenco dei comandi finiti di un workspace, con un cursore di lettura per ogni agente che
/// chiede "dall'ultimo turno".
#[derive(Clone, Debug, Default)]
pub struct CommandLog {
    commands: Vec<CommandRecord>,
    /// Indice assoluto del primo elemento in `commands` (cresce quando si scartano i vecchi).
    base: usize,
    /// Prossimo indice assoluto da leggere, per chiave del lettore (di solito il pane agente).
    cursors: HashMap<u32, usize>,
}

impl CommandLog {
    /// Registra un comando terminato; oltre [`MAX_COMMANDS`] scarta il più vecchio.
    pub fn record(&mut self, rec: CommandRecord) {
        if self.commands.len() >= MAX_COMMANDS {
            self.commands.remove(0);
            self.base += 1;
        }
        self.commands.push(rec);
    }

    /// Riepiloghi dei comandi finiti dopo l'ultima lettura del `reader`; aggiorna il cursore.
    /// La prima lettura parte dall'inizio del registro.
    pub fn since_last_turn(&mut self, reader: u32) -> Vec<CommandSummary> {
        let next = self.base + self.commands.len();
        let cursor = self.cursors.get(&reader).copied().unwrap_or(self.base);
        let start = cursor.max(self.base).saturating_sub(self.base).min(self.commands.len());
        let out = self.commands[start..].iter().map(CommandRecord::summary).collect();
        self.cursors.insert(reader, next);
        out
    }

    /// Ultime `rows` righe dell'output dell'ultimo comando finito nel `pane`; `None` se nel pane
    /// non è stato registrato nessun comando.
    pub fn tail(&self, pane: u32, rows: usize) -> Option<Vec<String>> {
        let rec = self.commands.iter().rev().find(|c| c.pane == pane)?;
        let n = rows.min(rec.output.len());
        Some(rec.output[rec.output.len() - n..].to_vec())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(pane: u32, command: &str, exit: Option<i32>, lines: &[&str]) -> CommandRecord {
        CommandRecord {
            pane,
            command: command.into(),
            exit,
            output: lines.iter().map(|s| s.to_string()).collect(),
        }
    }

    #[test]
    fn context_line_has_fields_and_no_output_content() {
        let r = rec(3, "cargo test sql::", Some(101), &["running 0 tests", "error: test failed", "fatto"]);
        let s = r.summary();
        assert_eq!(s.lines, 3);
        let line = s.context_line();
        assert_eq!(line, "pane 3: cargo test sql:: (uscita 101, 3 righe)");
        assert!(!line.contains("running 0 tests"));
        assert!(!line.contains("error: test failed"));
    }

    #[test]
    fn multi_line_command_and_missing_exit_stay_on_one_line() {
        let s = CommandSummary { pane: 7, command: "cargo test\r\n  sql::".into(), exit: None, lines: 57 };
        let line = s.context_line();
        assert_eq!(line, "pane 7: cargo test sql:: (uscita n/d, 57 righe)");
        assert!(!line.contains('\n'));
        let long = CommandSummary { pane: 1, command: "x".repeat(300), exit: Some(0), lines: 0 };
        let long_line = long.context_line();
        assert!(long_line.contains('…'));
        assert!(!long_line.contains(&"x".repeat(MAX_COMMAND_CHARS + 1)));
        assert_eq!(long_line.lines().count(), 1);
    }

    #[test]
    fn format_context_is_one_line_per_command() {
        let a = rec(1, "git status", Some(0), &["clean"]).summary();
        let b = rec(2, "cargo test", Some(101), &["a", "b"]).summary();
        assert_eq!(format_context(&[]), "");
        assert_eq!(
            format_context(&[a, b]),
            "pane 1: git status (uscita 0, 1 righe)\npane 2: cargo test (uscita 101, 2 righe)"
        );
    }

    #[test]
    fn since_last_turn_returns_new_commands_only() {
        let mut log = CommandLog::default();
        assert!(log.since_last_turn(10).is_empty());
        log.record(rec(1, "primo", Some(0), &["uno"]));
        log.record(rec(2, "secondo", Some(1), &["due", "tre"]));
        let got = log.since_last_turn(10);
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].command, "primo");
        assert_eq!(got[1].lines, 2);
        // Nessun comando nuovo: nessuna riga.
        assert!(log.since_last_turn(10).is_empty());
        // Un altro lettore parte dall'inizio del registro.
        assert_eq!(log.since_last_turn(11).len(), 2);
        log.record(rec(1, "terzo", None, &[]));
        let got = log.since_last_turn(10);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].command, "terzo");
        assert_eq!(got[0].exit, None);
    }

    #[test]
    fn record_cap_keeps_cursor_valid() {
        let mut log = CommandLog::default();
        for i in 0..MAX_COMMANDS {
            log.record(rec(1, &format!("c{i}"), Some(0), &[]));
        }
        log.since_last_turn(1);
        let extra = 5;
        for i in 0..extra {
            log.record(rec(1, &format!("n{i}"), Some(0), &[]));
        }
        let got = log.since_last_turn(1);
        assert_eq!(got.len(), 5);
        assert_eq!(got[0].command, "n0");
        assert_eq!(got[4].command, "n4");
        assert_eq!(log.commands.len(), MAX_COMMANDS);
    }

    #[test]
    fn tail_returns_last_rows_of_latest_command_in_pane() {
        let mut log = CommandLog::default();
        log.record(rec(1, "uno", Some(0), &["a", "b"]));
        log.record(rec(2, "altro", Some(0), &["x"]));
        log.record(rec(1, "due", Some(101), &["1", "2", "3", "4", "5"]));
        assert_eq!(log.tail(1, 2), Some(vec!["4".to_string(), "5".to_string()]));
        assert_eq!(log.tail(1, 10), Some(vec!["1", "2", "3", "4", "5"].into_iter().map(String::from).collect()));
        assert_eq!(log.tail(2, 1), Some(vec!["x".to_string()]));
        assert_eq!(log.tail(1, 0), Some(vec![]));
        assert_eq!(log.tail(9, 3), None);
        let mut empty = CommandLog::default();
        empty.record(rec(4, "vero", Some(0), &[]));
        assert_eq!(empty.tail(4, 5), Some(vec![]));
    }
}
