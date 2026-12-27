//! Menu `/` e `@` del campo di una conversazione e allegati (#248), la parte pura: che cosa si sta
//! scrivendo, quali comandi mostrare, quali vanno nel terminale, come si scrive una menzione.

use super::{AgentOptions, SlashCommand};

/// Che cosa si sta scrivendo prima del cursore. Il testo è la ricerca, senza `/` o `@`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trigger<'a> {
    Command(&'a str),
    File(&'a str),
}

impl<'a> Trigger<'a> {
    /// Byte prima del cursore che la voce scelta sostituisce (la ricerca e il suo segno).
    pub fn len(self) -> usize {
        match self {
            Trigger::Command(q) | Trigger::File(q) => q.len() + 1,
        }
    }

    pub fn query(self) -> &'a str {
        match self {
            Trigger::Command(q) | Trigger::File(q) => q,
        }
    }
}

/// `before` è la riga fino al cursore. `/` vale solo a inizio messaggio (`first_line`), senza
/// spazi dopo; `@` a inizio riga o dopo uno spazio, finché non ci sono spazi.
pub fn trigger(before: &str, first_line: bool) -> Option<Trigger<'_>> {
    if first_line
        && let Some(q) = before.strip_prefix('/')
        && !q.contains(char::is_whitespace)
        // `/usr/bin` e simili sono percorsi, non comandi.
        && !q.contains('/')
    {
        return Some(Trigger::Command(q));
    }
    let start = before.char_indices().rev().find(|(_, c)| c.is_whitespace()).map_or(0, |(i, c)| i + c.len_utf8());
    before[start..].strip_prefix('@').map(Trigger::File)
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
        assert_eq!(trigger("/rev", false), None, "solo a inizio messaggio");
        assert_eq!(trigger("/review main", true), None);
        assert_eq!(trigger("vedi /rev", true), None);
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
