#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use spritzer::boundary::cli::{hook, mcp, ssh_askpass, statusline};
use spritzer::boundary::system::agent_chat::fake;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // Helper SSH_ASKPASS per le connessioni SSH con password salvata nella Gestione credenziali.
    if let Ok(conn) = std::env::var(ssh_askpass::ENV_CONN)
        && !conn.trim().is_empty()
    {
        ssh_askpass::run(&conn, args.first().map(String::as_str));
    }
    match args.first().map(String::as_str) {
        // Senza `println!`: l'eseguibile release è un'app GUI e chi lo lancia (PowerShell) può
        // aver già chiuso la pipe di stdout; un errore di scrittura non deve diventare un panic.
        Some("--version") => {
            use std::io::Write;
            let _ = writeln!(std::io::stdout(), "spritzer {}", env!("CARGO_PKG_VERSION"));
        }
        // Bridge statusLine di Claude Code (src/boundary/cli/statusline.rs): JSON su stdin, nessuna finestra.
        Some(statusline::SUBCOMMAND) => statusline::run(),
        // Bridge hook di Claude Code (src/boundary/cli/hook.rs): stato "attende input" verso la finestra.
        Some(hook::SUBCOMMAND) => hook::run(args.get(1).map(String::as_str)),
        // Server MCP su stdio per gli agenti (src/boundary/cli/mcp.rs): comanda il browser di debug.
        Some(mcp::SUBCOMMAND) => mcp::run(args.get(1).map(String::as_str)),
        // Agente finto delle conversazioni (src/boundary/system/agent_chat/fake.rs): rilegge un file
        // di eventi registrati, per prove e schermate.
        Some(fake::SUBCOMMAND) => std::process::exit(fake::run(&args[1..])),
        // Senza argomenti: l'app come sempre. Con argomenti: avvio come `wt.exe` (-w, -t, ...).
        None => {
            if let Err(e) = spritzer::control::app::run(None) {
                fatal(&e);
            }
        }
        Some(_) => {
            if let Err(e) = spritzer::boundary::cli::launch::run(&args, |l| spritzer::control::app::run(Some(l))) {
                fatal(&e);
            }
        }
    }
}

fn fatal(msg: &str) {
    spritzer::boundary::platform::os::fatal_message(msg);
    std::process::exit(1);
}
