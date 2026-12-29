//! Menu `/` e `@` del campo di una conversazione e allegati (#248), la parte pura: che cosa si sta
//! scrivendo, quali comandi mostrare, quali vanno nel terminale, come si scrive una menzione.

use super::{AgentOptions, Engine, SlashCommand};
use crate::entity::i18n::tr;

/// Che cosa si sta scrivendo prima del cursore. Il testo è la ricerca, senza `/` o `@`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trigger<'a> {
    /// `/` a inizio messaggio: comandi e skill.
    Command(&'a str),
    /// `/` più avanti nel testo: solo skill.
    Skill(&'a str),
    File(&'a str),
}

impl<'a> Trigger<'a> {
    /// Byte prima del cursore che la voce scelta sostituisce (la ricerca e il suo segno).
    pub fn len(self) -> usize {
        match self {
            Trigger::Command(q) | Trigger::Skill(q) | Trigger::File(q) => q.len() + 1,
        }
    }

    pub fn query(self) -> &'a str {
        match self {
            Trigger::Command(q) | Trigger::Skill(q) | Trigger::File(q) => q,
        }
    }
}

/// Comando che esegue Spritzer, uguale per tutti gli agenti.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Local {
    New,
    Resume,
    Model,
    Effort,
    Mode,
    Usage,
    Rename,
    Terminal,
    Exit,
}

/// Nome, descrizione, argomento e azione dei comandi di Spritzer, nell'ordine del menu.
const LOCAL: [(&str, &str, &str, Local); 10] = [
    ("new", "Comincia una conversazione nuova", "[messaggio]", Local::New),
    ("clear", "Svuota il contesto: comincia una conversazione nuova", "", Local::New),
    ("resume", "Riprende una conversazione di questa cartella", "[ricerca]", Local::Resume),
    ("model", "Cambia modello", "[ricerca]", Local::Model),
    ("effort", "Cambia livello di ragionamento", "", Local::Effort),
    ("permissions", "Cambia i permessi dell'agente", "", Local::Mode),
    ("usage", "Mostra consumo e limiti", "", Local::Usage),
    ("rename", "Rinomina la conversazione", "[nome]", Local::Rename),
    ("terminal", "Continua nel terminale", "", Local::Terminal),
    ("exit", "Chiude la conversazione", "", Local::Exit),
];

/// Comandi di Spritzer seguiti da quelli dell'agente. Un comando dell'agente con lo stesso nome
/// sparisce, a meno che sia una skill dell'utente: allora vince lei.
pub fn with_local(agent: &[SlashCommand]) -> Vec<SlashCommand> {
    let skill = |name: &str| agent.iter().any(|c| c.skill && c.name == name);
    let ours = LOCAL.iter().filter(|(name, ..)| !skill(name)).map(|(name, description, hint, _)| SlashCommand {
        name: name.to_string(),
        description: tr(description).to_string(),
        hint: Some(tr(hint).to_string()).filter(|h| !h.is_empty()),
        ..SlashCommand::default()
    });
    let mut all: Vec<SlashCommand> = ours.collect();
    let theirs = agent.iter().filter(|c| c.skill || !LOCAL.iter().any(|(name, ..)| *name == c.name));
    all.extend(theirs.cloned());
    all
}

/// Comando di Spritzer scritto a inizio messaggio e ciò che lo segue; `commands` sono quelli di
/// [`with_local`].
pub fn local<'a>(text: &'a str, commands: &[SlashCommand]) -> Option<(Local, &'a str)> {
    let line = text.trim().strip_prefix('/')?;
    let (word, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
    let (name, .., action) = LOCAL.iter().find(|(name, ..)| *name == word)?;
    (!commands.iter().any(|c| c.skill && c.name == *name)).then_some((*action, rest.trim()))
}

/// Comandi che il motore di `engine` esegue fuori dai turni ([`super::ChatCommand::Aside`]). Copilot
/// ha già i suoi `/mcp` e `/skills`, e non sa copiare una conversazione per `/btw`.
pub fn asides(engine: Engine) -> &'static [&'static str] {
    match engine {
        Engine::Claude | Engine::Codex => &["btw", "mcp", "skills"],
        Engine::Opencode | Engine::Antigravity => &["btw", "mcp"],
        _ => &[],
    }
}

/// Il comando fuori turno scritto a inizio messaggio e ciò che lo segue; una skill dell'utente con
/// lo stesso nome vince.
pub fn aside<'a>(text: &'a str, engine: Engine, commands: &[SlashCommand]) -> Option<(&'static str, &'a str)> {
    let line = text.trim().strip_prefix('/')?;
    let (word, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
    let name = asides(engine).iter().copied().find(|n| *n == word)?;
    (!commands.iter().any(|c| c.skill && c.name == name)).then_some((name, rest.trim()))
}

/// `before` è la riga fino al cursore. `/` e `@` valgono a inizio riga o dopo uno spazio, finché non
/// ci sono spazi; a inizio messaggio (`first_line`) `/` propone anche i comandi.
pub fn trigger(before: &str, first_line: bool) -> Option<Trigger<'_>> {
    let start = before.char_indices().rev().find(|(_, c)| c.is_whitespace()).map_or(0, |(i, c)| i + c.len_utf8());
    let word = &before[start..];
    if let Some(q) = word.strip_prefix('/') {
        // `/usr/bin` e simili sono percorsi, non comandi.
        let trigger = if first_line && start == 0 { Trigger::Command(q) } else { Trigger::Skill(q) };
        return (!q.contains('/')).then_some(trigger);
    }
    word.strip_prefix('@').map(Trigger::File)
}

/// Comandi degli agenti che agiscono sulla conversazione: in mezzo al testo non vogliono dire niente.
const SESSION: [&str; 26] = [
    "add-dir", "allow-all", "automation", "autopilot", "compact", "context", "cwd", "env", "goal", "init", "list-dirs", "mcp",
    "memory", "model", "permissions", "plugin", "reload-skills", "remote", "remove-dir", "rename", "reset-allowed-tools", "sandbox",
    "session", "share", "skills", "usage",
];

/// Le voci di `commands` da proporre in mezzo al testo: le skill. Claude Code e Codex dicono quali
/// lo sono (Claude Code poco dopo l'avvio); degli altri si tiene tutto ciò che non è di Spritzer e
/// non agisce sulla conversazione.
pub fn inline(commands: &[SlashCommand], engine: Engine) -> Vec<SlashCommand> {
    let marked = match engine {
        Engine::Codex => true,
        Engine::Claude => commands.iter().any(|c| c.skill),
        _ => false,
    };
    let ours = |name: &str| LOCAL.iter().any(|(n, ..)| *n == name) || asides(engine).contains(&name) || SESSION.contains(&name);
    commands.iter().filter(|c| !c.terminal && (c.skill || !marked && !ours(&c.name))).cloned().collect()
}

/// Skill nominate nel testo con `/nome`, ovunque: dove comincia la barra e nome. La punteggiatura
/// che segue non conta.
pub fn mentioned_skills<'a>(text: &str, skills: impl Iterator<Item = &'a str> + Clone) -> Vec<(usize, &'a str)> {
    let mut found = Vec::new();
    let mut at = 0;
    for piece in text.split_inclusive(char::is_whitespace) {
        if let Some(word) = piece.trim_end().strip_prefix('/') {
            let bare = word.trim_end_matches([',', '.', ';', ':', '!', '?', ')', '"', '\'', '»']);
            let known = |w: &str| skills.clone().find(|s| *s == w);
            found.extend(known(word).or_else(|| known(bare)).map(|s| (at, s)));
        }
        at += piece.len();
    }
    found
}

/// Comandi del menu per la ricerca `query`: quelli che iniziano così, poi quelli che la
/// contengono, nell'ordine dell'agente. Quelli solo da terminale non compaiono.
pub fn menu<'a>(commands: &'a [SlashCommand], query: &str) -> Vec<&'a SlashCommand> {
    let q = query.to_lowercase();
    let shown = || commands.iter().filter(|c| !c.terminal);
    let starts = |c: &&SlashCommand| c.name.to_lowercase().starts_with(&q);
    shown().filter(starts).chain(shown().filter(|c| !starts(c) && c.name.to_lowercase().contains(&q))).collect()
}

/// Che cosa mostra il menu `/`.
#[derive(Debug, PartialEq, Eq)]
pub enum CommandMenu<'a> {
    Rows(Vec<&'a SlashCommand>),
    /// L'agente non ha ancora dichiarato i comandi.
    Waiting,
    /// Niente da proporre: ciò che è scritto è testo.
    Closed,
}

/// `awaiting` è [`super::Conversation::awaiting_commands`], a meno che l'agente non sia partito.
pub fn command_menu<'a>(commands: &'a [SlashCommand], query: &str, awaiting: bool) -> CommandMenu<'a> {
    let rows = menu(commands, query);
    if !rows.is_empty() {
        CommandMenu::Rows(rows)
    } else if awaiting {
        CommandMenu::Waiting
    } else {
        CommandMenu::Closed
    }
}

/// Nome del comando solo da terminale scritto a inizio messaggio, se c'è. Un nome sconosciuto non
/// è niente: parte come testo.
pub fn terminal_command<'a>(text: &str, commands: &'a [SlashCommand]) -> Option<&'a str> {
    let word = text.trim_start().strip_prefix('/')?.split_whitespace().next()?;
    commands.iter().find(|c| c.terminal && c.name == word).map(|c| c.name.as_str())
}

/// Se il modello in uso accetta immagini; `None` se l'agente non ha ancora detto niente.
pub fn accepts_images(options: &AgentOptions, model: Option<&str>) -> Option<bool> {
    if *options == AgentOptions::default() {
        return None;
    }
    let chosen = model.and_then(|m| options.models.iter().find(|o| o.id == m));
    Some(chosen.and_then(|o| o.images).unwrap_or(options.images))
}

/// Tipo MIME di un file immagine che si può allegare, dall'estensione.
pub fn image_mime(path: &str) -> Option<&'static str> {
    let ext = path.rsplit_once('.')?.1.to_ascii_lowercase();
    Some(match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        _ => return None,
    })
}

/// Menzione di un file: `@percorso` con `/`, fra virgolette se ha spazi.
pub fn mention(path: &str) -> String {
    let path = path.replace('\\', "/");
    if path.contains(char::is_whitespace) { format!("@\"{path}\"") } else { format!("@{path}") }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::chat::{ChatError, ChatEvent, Conversation, ErrorKind, ModelOption, UserMessage};

    fn cmd(name: &str, terminal: bool) -> SlashCommand {
        SlashCommand { name: name.into(), terminal, ..Default::default() }
    }

    #[test]
    fn che_cosa_si_sta_scrivendo() {
        assert_eq!(trigger("/", true), Some(Trigger::Command("")));
        assert_eq!(trigger("/rev", true), Some(Trigger::Command("rev")));
        assert_eq!(trigger("/rev", false), Some(Trigger::Skill("rev")), "riga dopo la prima");
        assert_eq!(trigger("/review main", true), None);
        assert_eq!(trigger("vedi /rev", true), Some(Trigger::Skill("rev")));
        assert_eq!(trigger("vedi /", true).map(Trigger::len), Some(1));
        assert_eq!((trigger("vedi /usr/bin", true), trigger("e/o", true), trigger("vedi /rev ", true)), (None, None, None));
        assert_eq!(trigger("/usr/bin", true), None);
        assert_eq!(trigger("guarda @src/ca", false), Some(Trigger::File("src/ca")));
        assert_eq!(trigger("@", true), Some(Trigger::File("")));
        assert_eq!(trigger("è\u{a0}@x", true), Some(Trigger::File("x")));
        assert_eq!(trigger("mail@x", true), None);
        assert_eq!(trigger("@a b", true), None);
        assert_eq!(trigger("@ca", true).map(Trigger::len), Some(3));
    }

    #[test]
    fn menu_filtrato_senza_i_comandi_del_terminale() {
        let all = [cmd("compact", false), cmd("release-note", false), cmd("login", true), cmd("review", false)];
        let names = |q| menu(&all, q).iter().map(|c| c.name.as_str()).collect::<Vec<_>>();
        assert_eq!(names(""), ["compact", "release-note", "review"]);
        assert_eq!(names("RE"), ["release-note", "review"]);
        assert_eq!(names("e"), ["release-note", "review"]);
        assert_eq!(names("log"), Vec::<&str>::new());
        assert_eq!(terminal_command("/login", &all), Some("login"));
        assert_eq!(terminal_command("  /login adesso", &all), Some("login"));
        assert_eq!(terminal_command("/logi", &all), None);
        assert_eq!(terminal_command("/review", &all), None);
        assert_eq!(terminal_command("/boh", &all), None, "sconosciuto: è testo");
        assert_eq!(terminal_command("vai /login", &all), None);
    }

    #[test]
    fn in_mezzo_al_testo_solo_le_skill() {
        let skill = |n: &str| SlashCommand { skill: true, ..cmd(n, false) };
        let names = |engine, list: &[SlashCommand]| inline(&with_local(list), engine).into_iter().map(|c| c.name).collect::<Vec<_>>();
        let agent = [cmd("compact", false), cmd("review", false), cmd("login", true), cmd("btw", false)];
        assert_eq!(names(Engine::Codex, &agent), Vec::<String>::new());
        assert_eq!(names(Engine::Claude, &agent), ["review"], "non ha ancora detto quali sono skill");
        assert_eq!(names(Engine::Claude, &[&agent[..], &[skill("tdd")]].concat()), ["tdd"]);
        assert_eq!(names(Engine::Opencode, &[cmd("tdd", false), cmd("init", false), cmd("mcp", false)]), ["tdd"]);
    }

    #[test]
    fn skill_nominate_nel_testo() {
        let found = |t: &str| mentioned_skills(t, ["tdd", "pr"].into_iter());
        assert_eq!(found("/tdd poi\nfai /pr."), [(0, "tdd"), (13, "pr")]);
        assert_eq!(found("è /pr, sì"), [(3, "pr")]);
        assert_eq!(found("a/pr /prx /pr/x tdd"), []);
    }

    #[test]
    fn i_comandi_di_spritzer_valgono_per_tutti() {
        // `clear` nel terminale di Copilot, `compact` dell'agente, una skill che si chiama `usage`.
        let skill = SlashCommand { skill: true, ..cmd("usage", false) };
        let all = with_local(&[cmd("clear", true), cmd("compact", false), cmd("login", true), skill]);
        let count = |n: &str| all.iter().filter(|c| c.name == n).count();
        assert_eq!((count("clear"), count("usage"), count("compact"), count("new")), (1, 1, 1, 1));
        assert_eq!(terminal_command("/clear", &all), None, "non rimanda più al terminale");
        assert_eq!(terminal_command("/login", &all), Some("login"));
        assert_eq!(local("/clear", &all), Some((Local::New, "")));
        assert_eq!(local(" /new  sistema i test\nadesso ", &all), Some((Local::New, "sistema i test\nadesso")));
        assert_eq!(local("/usage", &all), None, "vince la skill dell'utente");
        assert_eq!(local("/compact", &all), None, "è dell'agente");
        assert_eq!((local("/newer", &all), local("vai /new", &all), local("new", &all)), (None, None, None));
        assert_eq!(menu(&all, "").first().map(|c| c.name.as_str()), Some("new"));
    }

    /// Ciò che il menu mostra scrivendo `/` dopo ognuno degli eventi, nell'ordine in cui arrivano.
    fn shown(events: Vec<ChatEvent>) -> Vec<&'static str> {
        let mut c = Conversation::default();
        let look = |c: &Conversation| match command_menu(c.slash_commands(), "", c.awaiting_commands()) {
            CommandMenu::Rows(_) => "voci",
            CommandMenu::Waiting => "attesa",
            CommandMenu::Closed => "niente",
        };
        let mut out = vec![look(&c)];
        for e in events {
            c.apply(e, 1);
            out.push(look(&c));
        }
        out
    }

    fn options() -> ChatEvent {
        ChatEvent::Options { options: AgentOptions { images: true, ..Default::default() } }
    }

    fn declared(names: &[&str]) -> ChatEvent {
        ChatEvent::Commands { commands: names.iter().map(|n| cmd(n, false)).collect() }
    }

    #[test]
    fn comandi_fuori_turno() {
        assert_eq!(aside(" /btw che ora è? ", Engine::Claude, &[]), Some(("btw", "che ora è?")));
        assert_eq!(aside("/mcp", Engine::Codex, &[]), Some(("mcp", "")));
        assert_eq!(aside("/mcp", Engine::Copilot, &[]), None, "è un comando suo");
        assert_eq!(aside("/skills", Engine::Opencode, &[]), None);
        assert_eq!((aside("/mcpx", Engine::Claude, &[]), aside("vedi /btw", Engine::Claude, &[])), (None, None));
        let skill = SlashCommand { skill: true, ..cmd("btw", false) };
        assert_eq!(aside("/btw x", Engine::Claude, &[skill]), None);
    }

    #[test]
    fn attesa_dei_comandi_in_ogni_ordine() {
        // Le opzioni arrivano in un giro e i comandi in un altro: si aspetta ancora.
        assert_eq!(shown(vec![options(), declared(&["a"])]), ["attesa", "attesa", "voci"]);
        assert_eq!(shown(vec![declared(&["a"]), options()]), ["attesa", "voci", "voci"]);
        assert_eq!(shown(vec![options(), declared(&[])]), ["attesa", "attesa", "niente"], "elenco vuoto");
        let session = ChatEvent::Session { id: None, title: None, version: None };
        assert_eq!(shown(vec![session, options()]), ["attesa", "attesa", "attesa"]);
    }

    #[test]
    fn l_attesa_finisce_anche_senza_comandi() {
        let exited = ChatEvent::Exited { code: Some(1), stderr: String::new() };
        let error = ChatEvent::Error { error: ChatError::new(ErrorKind::Process, "no") };
        let user = ChatEvent::User { message: UserMessage::text("ciao") };
        for end in [exited, error, ChatEvent::TurnStarted, user] {
            assert_eq!(shown(vec![options(), end.clone()]), ["attesa", "attesa", "niente"], "{end:?}");
            // Se poi arrivano, si vedono.
            assert_eq!(shown(vec![end, declared(&["a"])]), ["attesa", "niente", "voci"]);
        }
    }

    #[test]
    fn immagini_secondo_il_modello() {
        assert_eq!(accepts_images(&AgentOptions::default(), None), None);
        let mut o = AgentOptions { images: true, ..Default::default() };
        o.models = vec![ModelOption { id: "p".into(), images: Some(false), ..Default::default() }];
        assert_eq!(accepts_images(&o, None), Some(true));
        assert_eq!(accepts_images(&o, Some("p")), Some(false));
        assert_eq!(accepts_images(&o, Some("altro")), Some(true));
    }

    #[test]
    fn menzioni_e_tipi() {
        assert_eq!(mention("src\\a.rs"), "@src/a.rs");
        assert_eq!(mention("C:\\Mie cose\\a.rs"), "@\"C:/Mie cose/a.rs\"");
        assert_eq!(image_mime("A.JPG"), Some("image/jpeg"));
        assert_eq!(image_mime("a.rs"), None);
        assert_eq!(image_mime("png"), None);
    }
}
