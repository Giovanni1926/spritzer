//! Helper `SSH_ASKPASS` invocato da `ssh.exe` quando una connessione SSH ha una password salvata
//! nella Gestione credenziali di Windows.
//!
//! `spawn_pane` imposta `SPRITZER_SSH_ASKPASS=<nome connessione>`, `SSH_ASKPASS=<spritzer.exe>`,
//! `SSH_ASKPASS_REQUIRE=force` e `DISPLAY=spritzer`. Quando `ssh.exe` chiede la password chiama
//! questo eseguibile passando il testo del prompt in `argv[1]`: qui si verifica che chieda una
//! password (mai una conferma host key) e la si stampa su stdout leggendola dalla Gestione
//! credenziali, senza mai passarla in chiaro negli argomenti o nell'ambiente.

use crate::boundary::platform::secrets;
use crate::boundary::system::ssh;
use std::io::Write;

/// Variabile d'ambiente che attiva questa modalità (contiene il nome della connessione SSH).
pub const ENV_CONN: &str = "SPRITZER_SSH_ASKPASS";

/// Esegue il bridge e termina il processo: 0 se ha fornito la password, 1 altrimenti.
pub fn run(conn_name: &str, prompt: Option<&str>) -> ! {
    let asks_password = prompt.is_none_or(|p| {
        let low = p.to_ascii_lowercase();
        low.contains("password") || low.contains("passphrase")
    });
    if asks_password
        && let Some(pwd) = secrets::get(&ssh::secret_key(conn_name))
        && writeln!(std::io::stdout(), "{pwd}").is_ok()
    {
        std::process::exit(0);
    }
    std::process::exit(1);
}
