//! Riconoscimento a schermo di un agente che attende il tuo input (stato `blocked`), per
//! Claude Code, Codex e Antigravity quando non inviano OSC 7501.
//!
//! Si guardano solo le ultime [`SCAN_ROWS`] righe dell'area attiva, e solo dopo che è arrivato
//! output: i dialoghi di permesso, le domande (AskUserQuestion), l'approvazione del piano e le
//! conferme di Codex sono tutti un elenco di scelte con un cursore (`❯` / `›`) più una riga di
//! suggerimenti tastiera o una domanda. Serve che ci siano entrambi: un solo indizio può
//! comparire nel testo normale (o nella riga di input, se scrivi "❯ 1." a mano).
//!
//! Testi osservati con Claude Code 2.1.341 in una ConPTY (sonda del 2026-12-11):
//! - permesso: `Do you want to proceed?` / `Do you want to create probe.txt?` seguito da
//!   `❯ 1. Yes`, `  2. Yes, and don’t ask again for: whoami *`, `  3. No` e la riga
//!   `tab to amend · ctrl+x r to report unwanted prompt · esc to cancel`;
//! - fiducia nella cartella: `❯ No, exit` / `  Yes, I trust this folder` con
//!   `enter to confirm · esc to cancel` (opzioni senza numero);
//! - AskUserQuestion: `❯ 1. Red` ... `↑/↓ to navigate · enter to select · esc to cancel`;
//! - titolo: `◐ <argomento>` (spinner `◐◓◑◒`) mentre lavora, `✳ <argomento>` a riposo **e
//!   mentre mostra un dialogo**: lo spinner sparisce prima che il dialogo sia a schermo.
//! - Codex (non verificato dal vivo): `› 1. Yes, proceed (y)` ... `Press enter to confirm or
//!   esc to cancel`.
//!
//! Antigravity (`agy` 1.6.3, testi letti dall'eseguibile, non verificati dal vivo): il cursore
//! non è noto, quindi si cercano insieme la domanda (`Run this command?`, `Requesting permission
//! for:`, `Do you trust the contents of this project?`, …) e una riga di scelta che inizia con
//! `Yes, ` o `No, ` (vedi [`awaiting_input_for`]).
//!
//! Il risultato va confermato da due letture uguali a distanza di [`SCAN_DELAY`] (vedi
//! [`Watch`]): un ridisegno di Ink spezzato tra due letture non fa lampeggiare lo stato.
//! [`Infer`] combina schermo, titolo e hook nello stato del pane.

use std::time::{Duration, Instant};

/// Righe in fondo allo schermo da esaminare.
pub const SCAN_ROWS: u16 = 24;
/// Attesa tra l'output e la lettura dello schermo, e tra due letture di conferma.
pub const SCAN_DELAY: Duration = Duration::from_millis(300);

/// Suggerimenti tastiera (in minuscolo) delle richieste in attesa di risposta.
const HINTS: &[&str] = &[
    "esc to cancel",
    "enter to confirm",
    "enter to select",
    "to navigate",
];

/// Domande che accompagnano un elenco numerato di scelte. Da sole non bastano: Claude le usa
/// anche nelle risposte ("Would you like to...").
const QUESTIONS: &[&str] = &[
    "do you want to",
    "would you like to",
    "tell claude what to do",
    "tell codex what to do",
    "allow command?",
    "(esc)",
];

/// Indizi che bastano da soli (schermate "premi invio" senza elenco di scelte).
const STANDALONE: &[&str] = &["press enter to continue"];

/// Caratteri di cornice da togliere a inizio riga (dialoghi disegnati in un riquadro).
fn strip_frame(line: &str) -> &str {
    line.trim_start_matches(|c: char| c.is_whitespace() || matches!(c, '│' | '┃' | '║' | '|'))
}

/// Riga fatta solo di tratti orizzontali (bordo della casella di input di Claude Code).
fn is_rule(line: &str) -> bool {
    let t = line.trim();
    !t.is_empty() && t.chars().all(|c| matches!(c, '─' | '━' | '═' | '-' | '╌' | '╭' | '╮' | '╰' | '╯'))
}

/// Riga di un elenco di scelte con il cursore sopra: `❯ 1. Yes`, `› 1. Yes, proceed (y)`,
/// `❯ No, exit`. Restituisce il testo dopo il cursore.
fn selected_choice(line: &str) -> Option<&str> {
    let l = strip_frame(line);
    let rest = l.strip_prefix('❯').or_else(|| l.strip_prefix('›'))?.trim();
    (!rest.is_empty()).then_some(rest)
}

/// Voce di un elenco numerato: `2. Yes, and don't ask again`.
fn is_numbered_choice(line: &str) -> bool {
    let l = strip_frame(line);
    let digits = l.bytes().take_while(u8::is_ascii_digit).count();
    (1..3).contains(&digits) && l[digits..].starts_with(". ")
}

/// `true` se le righe (le ultime dello schermo) mostrano una richiesta che aspetta l'utente.
pub fn awaiting_input(lines: &[String]) -> bool {
    let lower: Vec<String> = lines.iter().map(|l| l.to_lowercase()).collect();
    let has = |cues: &[&str]| lower.iter().any(|l| cues.iter().any(|c| l.contains(c)));
    if has(STANDALONE) {
        return true;
    }
    let (hint, question) = (has(HINTS), has(QUESTIONS));
    if !hint && !question {
        return false;
    }
    // Ogni riga con il cursore `❯`/`›` è candidata. La riga di input di Claude Code (sotto un
    // bordo `────`) e l'eco dei prompt inviati iniziano anch'esse con `❯`, quindi serve un
    // vero elenco: un'altra voce numerata vicina (più una domanda o un suggerimento), oppure,
    // per le scelte senza numero, il cursore rientrato (l'eco dei prompt è in colonna 0), la
    // voce successiva indentata e un suggerimento tastiera.
    lines.iter().enumerate().any(|(sel, line)| {
        let Some(choice) = selected_choice(line) else { return false };
        if sel > 0 && is_rule(&lines[sel - 1]) {
            return false;
        }
        if is_numbered_choice(choice) {
            return lines.iter().enumerate().any(|(i, l)| i != sel && i.abs_diff(sel) <= 8 && is_numbered_choice(l));
        }
        let indented = line.starts_with(' ');
        let below = lines
            .get(sel + 1)
            .is_some_and(|l| l.starts_with("  ") && strip_frame(l).chars().next().is_some_and(char::is_alphanumeric));
        indented && below && hint
    })
}

/// Domande dei dialoghi di Antigravity (in minuscolo).
const AGY_QUESTIONS: &[&str] = &[
    "do you want to proceed?",
    "run this command?",
    "allow access to this",
    "allow calling this tool?",
    "requesting permission for",
    "do you trust the contents of this project?",
];

/// Riga di scelta di Antigravity: `Yes, …` / `No, …` dopo cornice, cursore e numero.
fn is_agy_choice(line: &str) -> bool {
    let l = strip_frame(line).trim_start_matches(|c: char| {
        c.is_whitespace() || c.is_ascii_digit() || matches!(c, '>' | '❯' | '›' | '▸' | '▶' | '●' | '○' | '.' | ')')
    });
    let l = l.to_lowercase();
    l.starts_with("yes, ") || l.starts_with("no, ")
}

/// Come [`awaiting_input`], con in più i dialoghi propri dell'agente `app` (nome come in
/// `PaneState::app`): per Antigravity domanda e almeno una scelta nelle righe sotto.
pub fn awaiting_input_for(app: Option<&str>, lines: &[String]) -> bool {
    if awaiting_input(lines) {
        return true;
    }
    if app != Some("antigravity") {
        return false;
    }
    lines.iter().enumerate().any(|(i, l)| {
        let q = l.to_lowercase();
        AGY_QUESTIONS.iter().any(|c| q.contains(c)) && lines.iter().skip(i + 1).take(8).any(|c| is_agy_choice(c))
    })
}

/// `true` se il titolo di Claude Code indica che sta lavorando: inizia con uno spinner
/// seguito da uno spazio. Le versioni fino alla 2.0 usavano caratteri Braille (U+2800–U+28FF),
/// la 2.1.341 usa `◐ ◓ ◑ ◒`; a riposo il simbolo è `✳`.
pub fn title_spinning(title: &str) -> bool {
    let mut chars = title.chars();
    let Some(c) = chars.next() else { return false };
    let spinner = ('\u{2800}'..='\u{28FF}').contains(&c) || ('\u{25D0}'..='\u{25D3}').contains(&c);
    spinner && chars.next() == Some(' ')
}

/// Lettura dello schermo di un pane, con conferma: un valore vale solo se due letture di
/// fila (a [`SCAN_DELAY`] l'una dall'altra) concordano.
#[derive(Clone, Debug, Default)]
pub struct Watch {
    /// Prossima lettura prevista (`None` = nessuna).
    pub due: Option<Instant>,
    /// Ultima lettura.
    last: Option<bool>,
    /// Ultimo valore confermato: richiesta visibile.
    pub shown: bool,
}

impl Watch {
    /// È arrivato output: programma una lettura se non ce n'è già una.
    pub fn touch(&mut self, now: Instant) {
        if self.due.is_none() {
            self.due = Some(now + SCAN_DELAY);
        }
    }

    pub fn is_due(&self, now: Instant) -> bool {
        self.due.is_some_and(|d| d <= now)
    }

    /// Registra una lettura. Restituisce il valore se è confermato (uguale alla lettura
    /// precedente); altrimenti programma una lettura di conferma e restituisce `None`.
    pub fn observe(&mut self, seen: bool, now: Instant) -> Option<bool> {
        self.due = None;
        let confirmed = self.last == Some(seen);
        self.last = Some(seen);
        if confirmed {
            self.shown = seen;
            Some(seen)
        } else {
            self.due = Some(now + SCAN_DELAY);
            None
        }
    }
}

/// Segnale da un hook di Claude Code (`spritzer.exe hook`, vedi `crate::boundary::cli::hook`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Signal {
    Blocked,
    Working,
    Done,
    /// Sessione finita: nessuno stato.
    Clear,
}

/// Cambio di stato deciso dall'inferenza: `Some(None)` = azzera lo stato.
pub type Change = Option<Option<&'static str>>;

/// Stato di Claude Code (o Codex) ricavato senza OSC 7501, da titolo, schermo e hook.
///
/// - titolo con spinner → `working`;
/// - spinner sparito dopo aver lavorato → non subito `done`: Claude Code toglie lo spinner
///   anche quando mostra un dialogo di permesso, quindi prima si guarda lo schermo; se c'è
///   una richiesta è `blocked`, altrimenti `done`;
/// - richiesta a schermo (confermata) → `blocked`; quando sparisce → `working` se il titolo
///   gira, altrimenti `done` (es. Esc sul dialogo: il turno finisce), o nessuno stato se
///   l'agente non aveva ancora lavorato (dialogo di fiducia all'avvio);
/// - hook: `blocked`/`working`/`done` diretti. Un `blocked` arrivato da hook e non visto a
///   schermo non viene tolto da una lettura negativa (il riconoscimento a schermo potrebbe non
///   conoscere quel dialogo): lo tolgono lo spinner, un altro hook o la tua risposta.
#[derive(Clone, Debug, Default)]
pub struct Infer {
    pub watch: Watch,
    spinning: bool,
    /// Ha lavorato dall'ultimo `done`.
    worked: bool,
    /// Spinner sparito: `done` in attesa della lettura dello schermo.
    idle_pending: bool,
    /// `blocked` arrivato da un hook.
    hook_blocked: bool,
}

impl Infer {
    /// Nuovo titolo. `current` è lo stato attuale del pane.
    pub fn on_title(&mut self, title: &str, current: Option<&str>, now: Instant) -> Change {
        let spinning = title_spinning(title);
        let was = std::mem::replace(&mut self.spinning, spinning);
        if spinning {
            if self.watch.shown {
                return None; // il dialogo è ancora a schermo
            }
            self.worked = true;
            self.idle_pending = false;
            self.hook_blocked = false;
            return (current != Some("working")).then_some(Some("working"));
        }
        if was && current == Some("working") {
            // Fine lavoro o dialogo di permesso: decide la lettura dello schermo, subito.
            self.idle_pending = true;
            self.watch.due = Some(now);
        }
        None
    }

    /// Lettura dello schermo: `seen` = c'è una richiesta in attesa.
    pub fn on_scan(&mut self, seen: bool, current: Option<&str>, now: Instant) -> Change {
        let was_shown = self.watch.shown;
        match self.watch.observe(seen, now)? {
            true => {
                self.idle_pending = false;
                (current != Some("blocked")).then_some(Some("blocked"))
            }
            false => {
                let idle = std::mem::take(&mut self.idle_pending);
                if current == Some("blocked") {
                    if !was_shown && self.hook_blocked {
                        return None;
                    }
                    self.hook_blocked = false;
                    return Some(self.after_blocked());
                }
                if idle && current == Some("working") {
                    self.worked = false;
                    return Some(Some("done"));
                }
                None
            }
        }
    }

    fn after_blocked(&mut self) -> Option<&'static str> {
        if self.spinning {
            Some("working")
        } else if std::mem::take(&mut self.worked) {
            Some("done")
        } else {
            None
        }
    }

    /// Segnale da un hook.
    pub fn on_hook(&mut self, sig: Signal, current: Option<&str>) -> Change {
        let new = match sig {
            Signal::Blocked => {
                self.hook_blocked = true;
                Some("blocked")
            }
            Signal::Working => {
                self.hook_blocked = false;
                self.worked = true;
                Some("working")
            }
            Signal::Done => {
                self.hook_blocked = false;
                self.worked = false;
                self.idle_pending = false;
                Some("done")
            }
            Signal::Clear => {
                *self = Self { watch: std::mem::take(&mut self.watch), ..Default::default() };
                None
            }
        };
        (current != new).then_some(new)
    }

    /// Hai scritto nel pane mentre era `blocked` per un hook: al prossimo segnale (spinner,
    /// lettura dello schermo, hook) il `blocked` non viene più trattenuto.
    pub fn on_user_input(&mut self) {
        self.hook_blocked = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(s: &str) -> Vec<String> {
        s.lines().map(str::to_string).collect()
    }

    #[test]
    fn claude_permission_prompts() {
        let bash = lines(
            " Bash command\n\n   npm test\n   Run tests\n\n Do you want to proceed?\n ❯ 1. Yes\n   2. Yes, and don't ask again for npm test commands in C:\\proj\n   3. No\n\n Esc to cancel · Tab to amend · ctrl+e to explain",
        );
        assert!(awaiting_input(&bash));
        let boxed = lines(
            "╭──────────╮\n│ Do you want to make this edit to main.rs?\n│ ❯ 1. Yes\n│   2. Yes, allow all edits during this session (shift+tab)\n│   3. No, and tell Claude what to do differently (esc)\n╰──────────╯",
        );
        assert!(awaiting_input(&boxed));
        let plan = lines(" Would you like to proceed?\n\n ❯ 1. Yes, and auto-accept edits\n   2. Yes, and manually approve edits\n   3. No, keep planning");
        assert!(awaiting_input(&plan));
    }

    #[test]
    fn trust_dialog_and_questions() {
        let trust = lines(" Security guide\n\n ❯ No, exit\n   Yes, I trust this folder\n\n enter to confirm · esc to cancel");
        assert!(awaiting_input(&trust));
        let ask = lines(" ☐ Color\n\n Which color do you prefer?\n\n ❯ 1. Red\n   2. Blue\n   3. Type something.\n\n Enter to select · ↑/↓ to navigate · Esc to cancel");
        assert!(awaiting_input(&ask));
        assert!(awaiting_input(&lines("Login successful. Press Enter to continue…")));
    }

    #[test]
    fn codex_approval() {
        let codex = lines(
            "  Would you like to run the following command?\n\n  $ cargo test\n\n› 1. Yes, proceed (y)\n  2. Yes, and don't ask again for this command (a)\n  3. No, and tell Codex what to do differently (esc)\n\n  Press enter to confirm or esc to cancel",
        );
        assert!(awaiting_input(&codex));
    }

    #[test]
    fn antigravity_dialogs() {
        let agy = Some("antigravity");
        let cmd = lines("  Run this command?\n\n  $ cargo test\n\n  > Yes, allow once\n    Yes, and always allow 'cargo' (Persist to settings)\n    No, deny access");
        assert!(awaiting_input_for(agy, &cmd));
        // Solo per Antigravity: per gli altri il cursore `>` non basta.
        assert!(!awaiting_input_for(Some("claude-code"), &cmd));
        assert!(!awaiting_input(&cmd));
        let trust = lines("│ Do you trust the contents of this project?\n│ 1. Yes, I trust this folder\n│ 2. No, exit");
        assert!(awaiting_input_for(agy, &trust));
        // Domanda senza scelte, scelte senza domanda, scelte troppo lontane: non è un dialogo.
        assert!(!awaiting_input_for(agy, &lines("Run this command?\nsto pensando")));
        assert!(!awaiting_input_for(agy, &lines("  Yes, allow once\n  No, deny access")));
        let far = format!("Run this command?\n{}Yes, allow once", "x\n".repeat(10));
        assert!(!awaiting_input_for(agy, &lines(&far)));
        // I dialoghi comuni valgono anche per lui.
        assert!(awaiting_input_for(agy, &lines("Press Enter to continue")));
    }

    #[test]
    fn normal_screens_are_not_prompts() {
        // Riga di input di Claude Code, anche con testo che sembra una scelta.
        let idle = lines("────────────\n❯ Try \"refactor <filepath>\"\n────────────\n  ? for shortcuts");
        assert!(!awaiting_input(&idle));
        let typed = lines("────────────\n❯ 1. Yes do you want to proceed?\n────────────\n  ? for shortcuts");
        assert!(!awaiting_input(&typed));
        // Lavoro in corso: elenco numerato nell'output ma nessun cursore di scelta.
        let work = lines("● Plan:\n  1. Read the file\n  2. Do you want to see it?\n✻ Thinking… (esc to interrupt)");
        assert!(!awaiting_input(&work));
        assert!(!awaiting_input(&[]));
    }

    /// Schermate reali di Claude Code 2.1.341 (sonda in ConPTY, 100x30), righe accorciate.
    #[test]
    fn claude_2_1_real_screens() {
        let write = lines(
            "❯ Create a file named probe.txt containing the word hi. Do it directly with the Write tool, no\n  questions.\n● Write(probe.txt)\n────────\n Create file\n probe.txt\n╌╌╌╌\n  1 hi\n╌╌╌╌\n Do you want to create probe.txt?\n ❯ 1. Yes\n   2. Yes, and switch to accept edits (auto-approve file edits and common file commands) for this\n      session (shift+tab)\n   3. No\n tab to amend · ctrl+x r to report unwanted prompt · esc to cancel",
        );
        assert!(awaiting_input(&write));
        let ask = lines(
            "❯ Use the AskUserQuestion tool to ask me whether I prefer red or blue. Nothing else.\n────────\n  Ask · Color\n  Which color do you prefer, red or blue?\n  ❯ 1. Red\n       You prefer red.\n    2. Blue\n       You prefer blue.\n    3. Type something else\n  ↑/↓ to navigate · enter to select · esc to cancel",
        );
        assert!(awaiting_input(&ask));
        let interrupted = lines(
            "❯ Run the shell command whoami /user with the Bash tool.\n  Did not run 1 call\n  ⎿  $ whoami //user\n  ⎿  Interrupted · What should Claude do instead?\n────────\n❯\n────────\n  Opus 5.5\n  ⏸ manual mode on",
        );
        assert!(!awaiting_input(&interrupted));
        // Eco di un prompt su due righe e risposta di Claude con una domanda: non è un dialogo.
        let reply = lines(
            "❯ Create a file named probe.txt containing the word hi. Do it directly with the Write tool, no\n  questions.\n● Done. Would you like to add more? (esc)\n────────\n❯\n────────",
        );
        assert!(!awaiting_input(&reply));
    }

    #[test]
    fn spinner_in_title() {
        assert!(title_spinning("⠂ Refactor"));
        assert!(title_spinning("◐ Probe.txt file creation"));
        assert!(title_spinning("◒ Claude Code"));
        assert!(!title_spinning("✳ Probe.txt file creation"));
        assert!(!title_spinning("Claude Code"));
        assert!(!title_spinning(""));
    }

    #[test]
    fn watch_needs_two_equal_reads() {
        let t = Instant::now();
        let mut w = Watch::default();
        w.touch(t);
        assert!(!w.is_due(t));
        assert!(w.is_due(t + SCAN_DELAY));
        // Prima lettura: non ancora confermata, ne programma un'altra.
        assert_eq!(w.observe(true, t), None);
        assert!(w.due.is_some());
        assert_eq!(w.observe(true, t), Some(true));
        assert!(w.due.is_none() && w.shown);
        // Ridisegno a metà: una lettura negativa isolata non cambia nulla.
        assert_eq!(w.observe(false, t), None);
        assert_eq!(w.observe(true, t), None);
        assert!(w.shown);
        assert_eq!(w.observe(false, t), None);
        assert_eq!(w.observe(false, t), Some(false));
        assert!(!w.shown);
    }

    /// Applica i cambi come fa l'app e tiene la sequenza degli stati.
    struct Sim {
        inf: Infer,
        state: Option<&'static str>,
        log: Vec<Option<&'static str>>,
        t: Instant,
    }

    impl Sim {
        fn new() -> Self {
            Self { inf: Infer::default(), state: None, log: Vec::new(), t: Instant::now() }
        }
        fn apply(&mut self, c: Change) {
            if let Some(s) = c {
                self.state = s;
                self.log.push(s);
            }
        }
        fn title(&mut self, t: &str) {
            let c = self.inf.on_title(t, self.state, self.t);
            self.apply(c);
        }
        /// Lettura confermata (due letture uguali).
        fn screen(&mut self, seen: bool) {
            for _ in 0..2 {
                let c = self.inf.on_scan(seen, self.state, self.t);
                self.apply(c);
            }
        }
        fn hook(&mut self, s: Signal) {
            let c = self.inf.on_hook(s, self.state);
            self.apply(c);
        }
    }

    #[test]
    fn permission_prompt_is_blocked_not_done() {
        let mut s = Sim::new();
        s.title("✳ Claude Code");
        s.title("◐ Probe");
        // Il dialogo toglie lo spinner: niente `done`, decide lo schermo (subito).
        s.title("✳ Probe");
        assert!(s.inf.watch.is_due(s.t));
        s.screen(true);
        assert_eq!(s.log, [Some("working"), Some("blocked")]);
        // Approvato: il dialogo sparisce e lo spinner riparte (stesso blocco di output).
        s.title("◑ Probe");
        s.screen(false);
        s.title("✳ Probe");
        s.screen(false);
        assert_eq!(s.log, [Some("working"), Some("blocked"), Some("working"), Some("done")]);
    }

    #[test]
    fn rejected_prompt_ends_done_and_trust_dialog_clears() {
        let mut s = Sim::new();
        s.title("◐ Bash");
        s.title("✳ Bash");
        s.screen(true);
        // Esc: il titolo non cambia, il dialogo sparisce.
        s.screen(false);
        assert_eq!(s.log, [Some("working"), Some("blocked"), Some("done")]);
        // Dialogo di fiducia all'avvio: blocked, poi nessuno stato.
        let mut s = Sim::new();
        s.screen(true);
        s.screen(false);
        assert_eq!(s.log, [Some("blocked"), None]);
    }

    #[test]
    fn hooks_drive_state_and_hold_blocked() {
        let mut s = Sim::new();
        s.hook(Signal::Working);
        s.hook(Signal::Blocked);
        s.hook(Signal::Blocked); // ripetuto: nessun nuovo cambio (niente doppio suono)
        assert_eq!(s.log, [Some("working"), Some("blocked")]);
        // Lo schermo non riconosce il dialogo: una lettura negativa non toglie il blocked.
        s.screen(false);
        assert_eq!(s.state, Some("blocked"));
        // La tua risposta lo sblocca alla lettura successiva.
        s.inf.on_user_input();
        s.screen(false);
        assert_eq!(s.state, Some("done"));
        s.hook(Signal::Working);
        s.hook(Signal::Done);
        s.hook(Signal::Clear);
        assert_eq!(s.log[3..], [Some("working"), Some("done"), None]);
    }
}
