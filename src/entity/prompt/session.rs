//! Regola pura del suggerimento di una sessione nuova (I-09).
//!
//! Se il prompt porta a file che la sessione di destinazione non ha letto nè modificato e il
//! contesto supera la soglia, conviene ripartire da una sessione nuova: la finestra mostra una
//! nota con il comando dell'agente, ma Spritzer non scrive niente nel pane.
//!
//! - Nessuna nota se il prompt non porta a nessun file (non si può dire che il compito sia
//!   scollegato).
//! - Nessuna nota se c'è sovrapposizione fra i file del prompt e quelli della sessione.
//! - La soglia predefinita è [`DEFAULT_NEW_SESSION_TOKENS`] (100.000 token), modificabile in
//!   `config.toml` (`prompt_new_session_tokens`).
//! - I percorsi si confrontano ignorando separatori `/` e `\`, il `./` iniziale e le maiuscole.
//! - Comandi verificati: `/clear` in Claude Code, `/new` in Codex, opencode e GitHub Copilot CLI
//!   (documentazione ufficiale della CLI: «starting a new session with `/new`»).

use std::collections::HashSet;

use crate::entity::agent_env::Target;
use crate::entity::i18n::{self, Lang};

/// Soglia predefinita del contesto, in token, oltre la quale si suggerisce una sessione nuova.
pub const DEFAULT_NEW_SESSION_TOKENS: u64 = 100_000;

/// Testo della nota (italiano: chiave del dizionario di `i18n`). `{}` è il comando.
pub const NEW_SESSION_NOTE: &str = "Il prompt non tocca i file di questa sessione e il contesto è grande: conviene una sessione nuova. Scrivi `{}` nel pane (Spritzer non scrive niente) e poi invia il prompt.";

/// Suggerimento pronto da mostrare nella finestra: comando da dare all'agente e testo localizzato.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewSessionNote {
    /// Comando dell'agente (es. `/clear` o `/new`).
    pub command: &'static str,
    /// Testo della nota nella lingua richiesta, comando già inserito.
    pub text: String,
}

/// Percorso normalizzato per il confronto: separatori `/`, niente `./` iniziale, minuscole.
pub fn normalize_path(path: &str) -> String {
    let mut p = path.trim().replace('\\', "/");
    while let Some(rest) = p.strip_prefix("./") {
        p = rest.to_string();
    }
    p.to_lowercase()
}

fn normalized_set<I, S>(paths: I) -> HashSet<String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    paths.into_iter().map(|p| normalize_path(p.as_ref())).filter(|p| !p.is_empty()).collect()
}

/// Vero se almeno un file del prompt è fra i file letti o modificati dalla sessione.
pub fn shares_files<P: AsRef<str>, S: AsRef<str>>(prompt_files: &[P], session_files: &[S]) -> bool {
    let session = normalized_set(session_files.iter());
    if session.is_empty() {
        return false;
    }
    normalized_set(prompt_files.iter()).iter().any(|p| session.contains(p))
}

/// Comando che apre una sessione nuova nell'agente di destinazione.
/// `None` se il bersaglio non è un singolo agente (`Target::All`).
pub fn new_session_command(agent: Target) -> Option<&'static str> {
    match agent {
        Target::Claude => Some("/clear"),
        Target::Codex | Target::OpenCode | Target::Copilot => Some("/new"),
        Target::All => None,
    }
}

/// Regola pura in una lingua esplicita.
///
/// Restituisce la nota se il prompt porta ad almeno un file, nessuno di quei file è toccato
/// dalla sessione, il contesto supera la soglia e l'agente ha un comando per la sessione nuova.
pub fn note_for_lang<P: AsRef<str>, S: AsRef<str>>(
    lang: Lang,
    prompt_files: &[P],
    session_files: &[S],
    context_tokens: u64,
    threshold_tokens: u64,
    agent: Target,
) -> Option<NewSessionNote> {
    let prompt = normalized_set(prompt_files.iter());
    if prompt.is_empty() || context_tokens <= threshold_tokens {
        return None;
    }
    let session = normalized_set(session_files.iter());
    if prompt.iter().any(|p| session.contains(p)) {
        return None;
    }
    let command = new_session_command(agent)?;
    Some(NewSessionNote { command, text: i18n::fill_lang(lang, NEW_SESSION_NOTE, &[command]) })
}

/// Regola pura nella lingua dell'interfaccia (vedi [`note_for_lang`]).
pub fn new_session_note<P: AsRef<str>, S: AsRef<str>>(
    prompt_files: &[P],
    session_files: &[S],
    context_tokens: u64,
    threshold_tokens: u64,
    agent: Target,
) -> Option<NewSessionNote> {
    note_for_lang(i18n::lang(), prompt_files, session_files, context_tokens, threshold_tokens, agent)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(paths: &[&str]) -> Vec<String> {
        paths.iter().map(|p| p.to_string()).collect()
    }

    /// Casi I-09 di `docs/studi/ESEMPI-FINESTRA-PROMPT.md`: sessione Claude Code a 150.000
    /// token che ha toccato `sql.rs` (entity e boundary).
    fn i09_prompt() -> Vec<String> {
        files(&["src/boundary/system/usage.rs"])
    }

    fn i09_session() -> Vec<String> {
        files(&["src/entity/sql.rs", "src/boundary/system/sql.rs"])
    }

    #[test]
    fn i09_caso1_prompt_su_altra_area() {
        let note = note_for_lang(
            Lang::It,
            &i09_prompt(),
            &i09_session(),
            150_000,
            DEFAULT_NEW_SESSION_TOKENS,
            Target::Claude,
        )
        .expect("nota attesa");
        assert_eq!(note.command, "/clear");
        assert!(note.text.contains("`/clear`"));
        assert!(note.text.contains("sessione nuova"));
    }

    #[test]
    fn i09_caso2_file_in_comune() {
        let prompt = files(&["src/entity/sql.rs"]);
        assert!(note_for_lang(
            Lang::It,
            &prompt,
            &i09_session(),
            150_000,
            DEFAULT_NEW_SESSION_TOKENS,
            Target::Claude,
        )
        .is_none());
    }

    #[test]
    fn i09_caso3_prompt_senza_file() {
        // "spiegami come funziona la cache dei prompt": nessun file risolto.
        let none: Vec<String> = Vec::new();
        assert!(note_for_lang(
            Lang::It,
            &none,
            &i09_session(),
            150_000,
            DEFAULT_NEW_SESSION_TOKENS,
            Target::Claude,
        )
        .is_none());
        // Anche una lista con sole stringhe vuote non porta a nessun file.
        assert!(note_for_lang(
            Lang::It,
            &files(&[""]),
            &i09_session(),
            150_000,
            DEFAULT_NEW_SESSION_TOKENS,
            Target::Claude,
        )
        .is_none());
    }

    #[test]
    fn i09_caso4_contesto_sotto_soglia() {
        assert!(note_for_lang(
            Lang::It,
            &i09_prompt(),
            &i09_session(),
            90_000,
            DEFAULT_NEW_SESSION_TOKENS,
            Target::Claude,
        )
        .is_none());
    }

    #[test]
    fn i09_caso5_codex_e_gli_altri_agenti() {
        let note = note_for_lang(
            Lang::It,
            &i09_prompt(),
            &i09_session(),
            150_000,
            DEFAULT_NEW_SESSION_TOKENS,
            Target::Codex,
        )
        .unwrap();
        assert_eq!(note.command, "/new");
        assert!(note.text.contains("`/new`"));
        for agent in [Target::OpenCode, Target::Copilot] {
            let n = note_for_lang(
                Lang::It,
                &i09_prompt(),
                &i09_session(),
                150_000,
                DEFAULT_NEW_SESSION_TOKENS,
                agent,
            )
            .unwrap();
            assert_eq!(n.command, "/new");
        }
        assert_eq!(new_session_command(Target::All), None);
    }

    #[test]
    fn soglia_al_limite_e_personalizzata() {
        let at = |tokens, threshold| {
            note_for_lang(
                Lang::It,
                &i09_prompt(),
                &i09_session(),
                tokens,
                threshold,
                Target::Claude,
            )
        };
        // 100.000 esatti non supera la soglia; 100.001 sì.
        assert!(at(100_000, DEFAULT_NEW_SESSION_TOKENS).is_none());
        assert!(at(100_001, DEFAULT_NEW_SESSION_TOKENS).is_some());
        // Soglia presa dalla configurazione.
        assert!(at(200_000, 200_000).is_none());
        assert!(at(200_001, 200_000).is_some());
    }

    #[test]
    fn percorso_confrontato_normalizzato() {
        assert_eq!(normalize_path(".\\Src\\Entity\\SQL.rs"), "src/entity/sql.rs");
        assert_eq!(normalize_path("./src/entity/sql.rs"), "src/entity/sql.rs");
        assert_eq!(normalize_path("  src\\entity\\sql.rs "), "src/entity/sql.rs");
        let prompt = files(&["./src/entity/SQL.rs"]);
        let session = files(&["src\\entity\\sql.rs"]);
        assert!(shares_files(&prompt, &session));
        assert!(!shares_files(&files(&["src/entity/sql.rs"]), &files(&[])));
        assert!(shares_files(&files(&["src/a.rs"]), &files(&["src/b.rs", "SRC/A.RS"])));
        assert!(!shares_files(&files(&[]), &files(&["src/a.rs"])));
    }

    #[test]
    fn sessione_senza_file_apri_suggerimento() {
        let none: Vec<String> = Vec::new();
        let note = note_for_lang(
            Lang::It,
            &i09_prompt(),
            &none,
            150_000,
            DEFAULT_NEW_SESSION_TOKENS,
            Target::Claude,
        );
        assert!(note.is_some());
    }

    #[test]
    fn nota_tradotta_in_inglese() {
        let it = note_for_lang(
            Lang::It,
            &i09_prompt(),
            &i09_session(),
            150_000,
            DEFAULT_NEW_SESSION_TOKENS,
            Target::Claude,
        )
        .unwrap();
        let en = note_for_lang(
            Lang::En,
            &i09_prompt(),
            &i09_session(),
            150_000,
            DEFAULT_NEW_SESSION_TOKENS,
            Target::Claude,
        )
        .unwrap();
        assert_eq!(en.command, "/clear");
        assert!(en.text.contains("`/clear`"));
        assert_ne!(en.text, it.text);
        assert!(en.text.contains("new session"));
        assert_eq!(new_session_note(
            &i09_prompt(),
            &i09_session(),
            150_000,
            DEFAULT_NEW_SESSION_TOKENS,
            Target::Claude,
        )
        .map(|n| n.command),
        Some("/clear"));
    }
}
