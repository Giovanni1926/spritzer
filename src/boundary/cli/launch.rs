//! Avvio da riga di comando come `wt.exe` (`spritzer -w <cartella> -t <programma> ...`, analisi in
//! `src/entity/cli_launch.rs`).
//!
//! Se un'altra istanza di spritzer è già aperta il comando va a quella finestra (`WM_COPYDATA`
//! con `dwData` di tipo "avvio", JSON di `Launch`, vedi `platform::os::send_launch`) e questo
//! processo esce; altrimenti parte l'app, ripristina la sessione salvata e poi applica il comando.

use crate::boundary::platform::os;
use crate::entity::cli_launch::{self, Launch};

/// Gestisce gli argomenti non vuoti che non sono sottocomandi. `start` avvia l'app con il
/// comando da applicare dopo il ripristino della sessione.
pub fn run(args: &[String], start: impl FnOnce(Launch) -> Result<(), String>) -> Result<(), String> {
    if cli_launch::wants_help(args) {
        if !os::print_console(cli_launch::HELP, false) {
            os::info_message(cli_launch::HELP);
        }
        return Ok(());
    }
    let launch = match cli_launch::parse(args) {
        Ok(l) => l,
        Err(e) => {
            let text = format!("{e}\n\n{}", cli_launch::HELP);
            // Da terminale l'errore va su stderr con codice 1; senza console resta il MessageBox.
            if os::print_console(&text, true) {
                std::process::exit(1);
            }
            return Err(text);
        }
    };
    let cwd = std::env::current_dir().map(|p| p.to_string_lossy().trim_start_matches(r"\\?\").to_string()).unwrap_or_default();
    let launch = launch.with_default_folder(&cwd);
    match os::find_app_window() {
        Some(window) => {
            if os::send_launch(window, launch.to_json().as_bytes()) {
                Ok(())
            } else {
                Err("la finestra di spritzer già aperta non risponde".into())
            }
        }
        None => start(launch),
    }
}
