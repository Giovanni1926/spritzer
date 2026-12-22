//! Finestra del prompt: scadenza della cache della destinazione, suggerimento della sessione
//! nuova e nota di passaggio (I-10, issue #145).
//!
//! Funzioni pure e indipendenti dalla UI e dal file system:
//! - [`cache_ttl`] e [`cache_status`] dicono quanto manca alla scadenza della cache della
//!   destinazione o da quanto è scaduta. La durata è nota solo per Claude Code (un'ora, come
//!   risulta dai transcript); per gli altri agenti il timer non compare finché la loro
//!   documentazione non dà una durata affidabile.
//! - [`suggest_new_session`] applica la regola della sessione nuova: quando il prompt non tocca
//!   nessun file della sessione, la cache scaduta basta da sola, anche sotto la soglia del
//!   contesto; altrimenti serve un contesto grande almeno quanto la soglia.
//! - [`near_compaction`] dice se il contesto è vicino alla compattazione automatica.
//! - [`passage_note`] compone il testo della nota di passaggio (file modificati, comandi con il
//!   loro esito, commit), pronto per «Copia» e per una sessione nuova.
//!
//! La finestra (`prompt_view.rs`), il collegamento all'azione (`prompt_glue.rs`) e i fatti letti
//! dal transcript restano fuori da questo modulo: qui arrivano solo i dati già raccolti.

use std::time::Duration;

use crate::entity::agent_env::Target;
use crate::entity::i18n::Lang;

/// Durata della cache di Claude Code: un'ora (tutte le scritture nei transcript hanno questa
/// durata).
pub const CLAUDE_CACHE_TTL_SECS: u64 = 3_600;
/// Durata della cache di Claude Code.
pub const CLAUDE_CACHE_TTL: Duration = Duration::from_secs(CLAUDE_CACHE_TTL_SECS);

/// Soglia iniziale di contesto (token) oltre la quale, con un prompt che non tocca la sessione,
/// si suggerisce una sessione nuova.
pub const NEW_SESSION_CONTEXT_THRESHOLD: u64 = 100_000;

/// Margine fra la soglia di compattazione e la finestra di autocompact, come in
/// `boundary::system::usage`: la compattazione automatica scatta circa 33.000 token prima della
/// finestra di autocompact.
pub const AUTOCOMPACT_BUFFER_TOKENS: u64 = 33_000;

/// Durata della cache per l'agente di destinazione. `None` se la durata non è documentata in
/// modo affidabile (Codex, opencode, GitHub Copilot CLI, destinazione generica): in quel caso
/// niente timer.
pub fn cache_ttl(agent: Target) -> Option<Duration> {
    match agent {
        Target::Claude => Some(CLAUDE_CACHE_TTL),
        _ => None,
    }
}

/// Come [`cache_ttl`], a partire dal nome dell'app del pane (OSC 7501: `claude-code`, `codex`,
/// `opencode`, `copilot`). Un nome non riconosciuto non ha timer.
pub fn cache_ttl_for_app(app: &str) -> Option<Duration> {
    cache_ttl(Target::from_app(app)?)
}

/// Stato della cache della destinazione calcolato da [`cache_status`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CacheStatus {
    /// Alla scadenza mancano questi secondi.
    Remaining(Duration),
    /// La cache è scaduta da questi secondi.
    Expired(Duration),
}

impl CacheStatus {
    pub fn is_expired(self) -> bool {
        matches!(self, CacheStatus::Expired(_))
    }

    /// Tempo che manca alla scadenza, se non è ancora scaduta.
    pub fn remaining(self) -> Option<Duration> {
        match self {
            CacheStatus::Remaining(d) => Some(d),
            CacheStatus::Expired(_) => None,
        }
    }

    /// Da quanto è scaduta, se è scaduta.
    pub fn expired_for(self) -> Option<Duration> {
        match self {
            CacheStatus::Remaining(_) => None,
            CacheStatus::Expired(d) => Some(d),
        }
    }
}

/// Quanto manca alla scadenza della cache di `agent`, dato l'istante dell'ultima risposta
/// (`last_response_at`, secondi Unix) e l'istante attuale (`now`, secondi Unix).
///
/// `None` quando la durata della cache non è nota per quell'agente o quando l'ultima risposta
/// non è nota: senza questi dati non si mostra nessun timer.
pub fn cache_status(agent: Target, last_response_at: Option<i64>, now: i64) -> Option<CacheStatus> {
    let ttl = cache_ttl(agent)?;
    let last = last_response_at?;
    let ttl_secs = i64::try_from(ttl.as_secs()).unwrap_or(i64::MAX);
    let deadline = last.saturating_add(ttl_secs);
    let diff = deadline.saturating_sub(now);
    if diff > 0 {
        Some(CacheStatus::Remaining(Duration::from_secs(
            diff.unsigned_abs(),
        )))
    } else {
        Some(CacheStatus::Expired(Duration::from_secs(
            diff.unsigned_abs(),
        )))
    }
}

/// Vero se la cache della destinazione è scaduta. Falso quando la durata non è nota o non si sa
/// quando è arrivata l'ultima risposta.
pub fn cache_expired(agent: Target, last_response_at: Option<i64>, now: i64) -> bool {
    cache_status(agent, last_response_at, now).is_some_and(CacheStatus::is_expired)
}

/// Regola del suggerimento «Invia in una sessione nuova».
///
/// Un prompt che tocca la sessione non la propone mai. Se invece il prompt non tocca nessuno dei
/// file della sessione, la proposta compare quando il contesto ha almeno
/// [`NEW_SESSION_CONTEXT_THRESHOLD`] token oppure quando la cache è già scaduta: in quel caso il
/// contesto verrebbe riscritto comunque, anche sotto soglia.
pub fn suggest_new_session(
    touches_session: bool,
    context_tokens: Option<u64>,
    cache_expired: bool,
) -> bool {
    if touches_session {
        return false;
    }
    cache_expired || context_tokens.is_some_and(|t| t >= NEW_SESSION_CONTEXT_THRESHOLD)
}

/// Come [`suggest_new_session`], calcolando la scadenza della cache dall'agente di destinazione,
/// dall'ora dell'ultima risposta e dall'ora attuale.
pub fn suggest_new_session_at(
    touches_session: bool,
    context_tokens: Option<u64>,
    agent: Target,
    last_response_at: Option<i64>,
    now: i64,
) -> bool {
    suggest_new_session(
        touches_session,
        context_tokens,
        cache_expired(agent, last_response_at, now),
    )
}

/// Vero se il contesto è vicino alla compattazione automatica: almeno la finestra di
/// autocompact meno [`AUTOCOMPACT_BUFFER_TOKENS`]. `autocompact_window` è la finestra di
/// autocompact della destinazione; senza finestra nota (`0`) non si propone la nota.
pub fn near_compaction(context_tokens: u64, autocompact_window: u64) -> bool {
    if autocompact_window == 0 {
        return false;
    }
    context_tokens >= autocompact_window.saturating_sub(AUTOCOMPACT_BUFFER_TOKENS)
}

/// Un comando eseguito nella sessione, con il suo esito se noto (`None` quando la shell non ha
/// riportato il codice di uscita).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CommandOutcome {
    pub command: String,
    pub exit_code: Option<i32>,
}

impl CommandOutcome {
    pub fn new(command: impl Into<String>, exit_code: Option<i32>) -> Self {
        Self {
            command: command.into(),
            exit_code,
        }
    }
}

/// Un commit fatto nella sessione: hash (anche abbreviato) e messaggio.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CommitFact {
    pub hash: String,
    pub summary: String,
}

impl CommitFact {
    pub fn new(hash: impl Into<String>, summary: impl Into<String>) -> Self {
        Self {
            hash: hash.into(),
            summary: summary.into(),
        }
    }
}

/// Fatti della sessione da cui si compone la nota di passaggio.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PassageFacts {
    /// File toccati dalla sessione, nell'ordine in cui sono comparsi.
    pub modified_files: Vec<String>,
    /// Comandi eseguiti, in ordine cronologico (comando e codice di uscita).
    pub commands: Vec<CommandOutcome>,
    /// Commit fatti nella sessione.
    pub commits: Vec<CommitFact>,
}

impl PassageFacts {
    /// Vero se non c'è niente da mettere nella nota (voci vuote o fatte solo di spazi escluse).
    pub fn is_empty(&self) -> bool {
        self.modified_files.iter().all(|p| p.trim().is_empty())
            && self.commands.iter().all(|c| c.command.trim().is_empty())
            && self
                .commits
                .iter()
                .all(|c| c.hash.trim().is_empty() && c.summary.trim().is_empty())
    }
}

/// Testo della nota di passaggio da mandare in una sessione nuova al posto della compattazione:
/// file modificati, comandi con il loro esito e commit. Le sezioni vuote si omettono; se non
/// c'è niente da dire la nota è vuota. I file sono deduplicati senza distinguere le maiuscole
/// (come i percorsi di Windows); i comandi restano in ordine con tutte le loro esecuzioni, così
/// si vede un test fallito con 101 e poi passato con 0.
pub fn passage_note(facts: &PassageFacts, lang: Lang) -> String {
    let mut sections: Vec<String> = Vec::new();

    let mut files: Vec<&str> = Vec::new();
    for p in &facts.modified_files {
        let p = p.trim();
        if !p.is_empty() && !files.iter().any(|x| x.eq_ignore_ascii_case(p)) {
            files.push(p);
        }
    }

    let commands: Vec<(&str, Option<i32>)> = facts
        .commands
        .iter()
        .filter_map(|c| {
            let cmd = c.command.trim();
            (!cmd.is_empty()).then_some((cmd, c.exit_code))
        })
        .collect();

    let mut commits: Vec<(&str, &str)> = Vec::new();
    for c in &facts.commits {
        let hash = c.hash.trim();
        let summary = c.summary.trim();
        if hash.is_empty() && summary.is_empty() {
            continue;
        }
        let duplicate = !hash.is_empty()
            && commits
                .iter()
                .any(|(h, _)| !h.is_empty() && h.eq_ignore_ascii_case(hash));
        if !duplicate {
            commits.push((hash, summary));
        }
    }

    let (title, files_heading, commands_heading, commits_heading) = match lang {
        Lang::It => ("Nota di passaggio", "File modificati", "Comandi", "Commit"),
        Lang::En => ("Handoff note", "Modified files", "Commands", "Commits"),
    };

    if !files.is_empty() {
        let mut s = format!("## {files_heading}");
        for f in files {
            s.push_str("\n- ");
            s.push_str(f);
        }
        sections.push(s);
    }

    if !commands.is_empty() {
        let mut s = format!("## {commands_heading}");
        for (cmd, code) in commands {
            s.push_str("\n- `");
            s.push_str(cmd);
            s.push_str("`: ");
            match (lang, code) {
                (Lang::It, Some(code)) => {
                    s.push_str("uscito con ");
                    s.push_str(&code.to_string());
                }
                (Lang::It, None) => s.push_str("esito sconosciuto"),
                (Lang::En, Some(code)) => {
                    s.push_str("exited with ");
                    s.push_str(&code.to_string());
                }
                (Lang::En, None) => s.push_str("exit status unknown"),
            }
        }
        sections.push(s);
    }

    if !commits.is_empty() {
        let mut s = format!("## {commits_heading}");
        for (hash, summary) in commits {
            s.push_str("\n- ");
            if !hash.is_empty() {
                s.push_str(hash);
            }
            if !summary.is_empty() {
                if !hash.is_empty() {
                    s.push(' ');
                }
                s.push_str(summary);
            }
        }
        sections.push(s);
    }

    if sections.is_empty() {
        return String::new();
    }
    let mut out = format!("# {title}");
    for sec in sections {
        out.push_str("\n\n");
        out.push_str(&sec);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ttl_only_for_claude() {
        assert_eq!(cache_ttl(Target::Claude), Some(Duration::from_secs(3_600)));
        assert_eq!(cache_ttl(Target::Codex), None);
        assert_eq!(cache_ttl(Target::OpenCode), None);
        assert_eq!(cache_ttl(Target::Copilot), None);
        assert_eq!(cache_ttl(Target::All), None);
        assert_eq!(
            cache_ttl_for_app("claude-code"),
            Some(Duration::from_secs(3_600))
        );
        assert_eq!(
            cache_ttl_for_app("claude"),
            Some(Duration::from_secs(3_600))
        );
        assert_eq!(cache_ttl_for_app("codex"), None);
        assert_eq!(cache_ttl_for_app("opencode"), None);
        assert_eq!(cache_ttl_for_app("copilot"), None);
        assert_eq!(cache_ttl_for_app("sconosciuto"), None);
    }

    #[test]
    fn claude_cache_timer_and_expiry() {
        // Ultima risposta alle 14:00 (orari simulati in secondi da un'origine comune).
        let last = Some(14 * 3_600);
        // Alle 14:40 mancano 20 minuti.
        let s = cache_status(Target::Claude, last, 14 * 3_600 + 40 * 60).unwrap();
        assert_eq!(s, CacheStatus::Remaining(Duration::from_secs(20 * 60)));
        assert!(!s.is_expired());
        assert_eq!(s.remaining(), Some(Duration::from_secs(20 * 60)));
        assert_eq!(s.expired_for(), None);
        assert!(!cache_expired(Target::Claude, last, 14 * 3_600 + 40 * 60));

        // Alle 15:10 è scaduta da 10 minuti.
        let s = cache_status(Target::Claude, last, 15 * 3_600 + 10 * 60).unwrap();
        assert_eq!(s, CacheStatus::Expired(Duration::from_secs(10 * 60)));
        assert!(s.is_expired());
        assert_eq!(s.remaining(), None);
        assert_eq!(s.expired_for(), Some(Duration::from_secs(10 * 60)));
        assert!(cache_expired(Target::Claude, last, 15 * 3_600 + 10 * 60));

        // Un secondo prima della scadenza si è ancora nella cache; allo scadere esatto no.
        let s = cache_status(Target::Claude, last, 15 * 3_600 - 1).unwrap();
        assert_eq!(s, CacheStatus::Remaining(Duration::from_secs(1)));
        let s = cache_status(Target::Claude, last, 15 * 3_600).unwrap();
        assert_eq!(s, CacheStatus::Expired(Duration::from_secs(0)));
    }

    #[test]
    fn no_timer_without_duration_or_last_response() {
        let last = Some(14 * 3_600);
        assert_eq!(cache_status(Target::Codex, last, 16 * 3_600), None);
        assert_eq!(cache_status(Target::OpenCode, last, 16 * 3_600), None);
        assert_eq!(cache_status(Target::Copilot, last, 16 * 3_600), None);
        assert_eq!(cache_status(Target::Claude, None, 16 * 3_600), None);
        assert!(!cache_expired(Target::Codex, last, 16 * 3_600));
        assert!(!cache_expired(Target::Claude, None, 16 * 3_600));
    }

    #[test]
    fn new_session_rule() {
        // Sotto soglia e cache valida: niente proposta.
        assert!(!suggest_new_session(false, Some(50_000), false));
        // Alla soglia: proposta anche con cache valida.
        assert!(suggest_new_session(false, Some(100_000), false));
        assert!(suggest_new_session(false, Some(101_000), false));
        assert!(!suggest_new_session(false, Some(99_999), false));
        // Sotto soglia ma cache scaduta: proposta, perché il contesto va riscritto comunque.
        assert!(suggest_new_session(false, Some(10_000), true));
        assert!(suggest_new_session(false, None, true));
        assert!(!suggest_new_session(false, None, false));
        // Un prompt che tocca la sessione non propone mai la sessione nuova.
        assert!(!suggest_new_session(true, Some(200_000), true));
        assert!(!suggest_new_session(true, Some(200_000), false));
        // Contesto ignoto e cache valida: sotto soglia.
        assert!(!suggest_new_session(false, None, false));
    }

    #[test]
    fn new_session_rule_uses_cache_status_of_destination() {
        let last = Some(14 * 3_600);
        let now = 15 * 3_600 + 10 * 60;
        // Claude con cache scaduta e compito scollegato: proposta sotto soglia.
        assert!(suggest_new_session_at(
            false,
            Some(20_000),
            Target::Claude,
            last,
            now
        ));
        // Stesso orario con Codex (durata non nota): resta la regola della soglia.
        assert!(!suggest_new_session_at(
            false,
            Some(20_000),
            Target::Codex,
            last,
            now
        ));
        assert!(suggest_new_session_at(
            false,
            Some(100_000),
            Target::Codex,
            last,
            now
        ));
        // Prima della scadenza di Claude: sotto soglia non si propone.
        assert!(!suggest_new_session_at(
            false,
            Some(20_000),
            Target::Claude,
            last,
            14 * 3_600 + 40 * 60
        ));
        // Anche con cache scaduta, un prompt che tocca la sessione non la propone.
        assert!(!suggest_new_session_at(
            true,
            Some(20_000),
            Target::Claude,
            last,
            now
        ));
    }

    #[test]
    fn near_automatic_compaction() {
        // Finestra 200.000: soglia a 200.000 - 33.000 = 167.000.
        assert!(!near_compaction(166_999, 200_000));
        assert!(near_compaction(167_000, 200_000));
        assert!(near_compaction(190_000, 200_000));
        // Senza finestra nota non si propone.
        assert!(!near_compaction(500_000, 0));
        // Finestra piccola sotto il margine: soglia a zero.
        assert!(near_compaction(0, 20_000));
    }

    #[test]
    fn passage_note_with_files_commands_and_commits() {
        let facts = PassageFacts {
            modified_files: vec![
                "src/entity/sql.rs".into(),
                " src/entity/sql.rs ".into(),
                "SRC/entity/sql.rs".into(),
                "src/control/app/prompt_glue.rs".into(),
                "".into(),
            ],
            commands: vec![
                CommandOutcome::new("cargo test sql::", Some(101)),
                CommandOutcome::new(" cargo test sql:: ", Some(0)),
                CommandOutcome::new("git status", None),
                CommandOutcome::new("   ", Some(0)),
            ],
            commits: vec![
                CommitFact::new("abc1234", "Finestra del prompt: nota di passaggio"),
                CommitFact::new("ABC1234", "duplicato"),
                CommitFact::new("def5678", ""),
                CommitFact::default(),
            ],
        };
        let it = passage_note(&facts, Lang::It);
        assert_eq!(
            it,
            "# Nota di passaggio\n\n\
## File modificati\n\
- src/entity/sql.rs\n\
- src/control/app/prompt_glue.rs\n\n\
## Comandi\n\
- `cargo test sql::`: uscito con 101\n\
- `cargo test sql::`: uscito con 0\n\
- `git status`: esito sconosciuto\n\n\
## Commit\n\
- abc1234 Finestra del prompt: nota di passaggio\n\
- def5678"
        );
        // Le stesse sezioni in inglese.
        assert!(it.contains("Nota di passaggio"));
        let en = passage_note(&facts, Lang::En);
        assert!(en.starts_with("# Handoff note\n\n## Modified files\n"));
        assert!(en.contains("- `cargo test sql::`: exited with 101\n"));
        assert!(en.contains("- `cargo test sql::`: exited with 0\n"));
        assert!(en.contains("- `git status`: exit status unknown\n"));
        assert!(en.contains("## Commits\n- abc1234 Finestra del prompt: nota di passaggio"));
    }

    #[test]
    fn passage_note_omits_empty_sections_and_is_empty_without_facts() {
        let empty = PassageFacts::default();
        assert!(empty.is_empty());
        assert_eq!(passage_note(&empty, Lang::It), "");

        let blanks = PassageFacts {
            modified_files: vec![" ".into()],
            commands: vec![CommandOutcome::new("  ", Some(1))],
            commits: vec![CommitFact::new(" ", " ")],
        };
        assert!(blanks.is_empty());
        assert_eq!(passage_note(&blanks, Lang::En), "");

        let only_commands = PassageFacts {
            commands: vec![CommandOutcome::new("cargo test", Some(0))],
            ..Default::default()
        };
        assert_eq!(
            passage_note(&only_commands, Lang::It),
            "# Nota di passaggio\n\n## Comandi\n- `cargo test`: uscito con 0"
        );

        let only_files = PassageFacts {
            modified_files: vec!["docs/kb/agenti.md".into()],
            ..Default::default()
        };
        assert_eq!(
            passage_note(&only_files, Lang::It),
            "# Nota di passaggio\n\n## File modificati\n- docs/kb/agenti.md"
        );

        let only_commits = PassageFacts {
            commits: vec![CommitFact::new("abc1234", "Messaggio")],
            ..Default::default()
        };
        assert_eq!(
            passage_note(&only_commits, Lang::It),
            "# Nota di passaggio\n\n## Commit\n- abc1234 Messaggio"
        );
    }
}
