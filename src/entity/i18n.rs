//! Lingua dell'interfaccia: italiano (predefinito) o inglese, scelta nelle impostazioni e salvata
//! in `config.toml` (`language`). I testi italiani sono le chiavi del dizionario: i punti centrali
//! (testo UI disegnato, voci di menu, dialoghi) traducono da soli le stringhe esatte; i testi
//! composti usano [`fill`] o [`tr`] sui singoli pezzi.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    It,
    En,
}

impl Lang {
    pub fn id(self) -> &'static str {
        match self {
            Lang::It => "it",
            Lang::En => "en",
        }
    }

    pub fn from_id(s: &str) -> Lang {
        if s.trim().eq_ignore_ascii_case("en") { Lang::En } else { Lang::It }
    }

    /// Nome della lingua nel suo idioma (la voce delle impostazioni).
    pub fn label(self) -> &'static str {
        match self {
            Lang::It => "Italiano",
            Lang::En => "English",
        }
    }
}

static CURRENT: AtomicU8 = AtomicU8::new(0);

pub fn lang() -> Lang {
    if CURRENT.load(Ordering::Relaxed) == 1 { Lang::En } else { Lang::It }
}

pub fn set_lang(l: Lang) {
    CURRENT.store(if l == Lang::En { 1 } else { 0 }, Ordering::Relaxed);
}

/// Traduzione di un testo italiano fisso; in italiano torna il testo stesso.
pub fn tr(it: &'static str) -> &'static str {
    t(lang(), it)
}

pub fn t(l: Lang, it: &'static str) -> &'static str {
    if l == Lang::It { return it; }
    en().get(it).copied().unwrap_or(it)
}

/// Traduzione di un testo qualsiasi: traduce solo le stringhe esatte del dizionario
/// (i nomi di file, i titoli dei terminali e gli errori di sistema passano invariati).
pub fn tr_str(s: &str) -> &str {
    if lang() == Lang::It { return s; }
    en().get(s).copied().unwrap_or(s)
}

/// Testo tradotto con i valori al posto di `{}`, in ordine.
pub fn fill(it: &'static str, values: &[&str]) -> String {
    fill_lang(lang(), it, values)
}

pub fn fill_lang(l: Lang, it: &'static str, values: &[&str]) -> String {
    let mut s = t(l, it).to_string();
    for v in values {
        s = s.replacen("{}", v, 1);
    }
    s
}

fn en() -> &'static HashMap<&'static str, &'static str> {
    static MAP: OnceLock<HashMap<&'static str, &'static str>> = OnceLock::new();
    MAP.get_or_init(|| EN.iter().copied().collect())
}

/// Traduzioni inglesi (chiave = testo italiano, valore = inglese). I testi composti usano `{}`.
static EN: &[(&str, &str)] = &[
    // Menu dell'intestazione.
    ("Split verticale", "Split vertically"),
    ("Split orizzontale", "Split horizontally"),
    ("Scambia", "Swap"),
    ("Rinomina", "Rename"),
    ("Inoltra note all'agente", "Send notes to the agent"),
    ("Errori browser", "Browser errors"),
    ("Chiudi", "Close"),
    // Workspace e menu ▾.
    ("Nuova shell qui", "New shell here"),
    ("Nuovo workspace da cartella…", "New workspace from folder…"),
    ("Nuovo workspace in un worktree…", "New workspace in a worktree…"),
    ("Apri worktree esistente", "Open existing worktree"),
    ("Avvia in {}", "Start in {}"),
    ("WORKSPACE", "WORKSPACE"),
    ("AGENTI", "AGENTS"),
    ("Nessun agente attivo", "No active agents"),
    ("nascosta", "hidden"),
    ("compressa", "collapsed"),
    ("espansa", "expanded"),
    ("{} shell", "{} shells"),
    ("MODIFICHE", "CHANGES"),
    ("nessuna modifica", "no changes"),
    ("worktree", "worktree"),
    // Programmi avviabili.
    ("non installato", "not installed"),
    ("predefinita", "default"),
    ("premi un tasto per chiudere", "press a key to close"),
    // Launcher.
    ("Avvia programma o template…", "Launch a program or template…"),
    ("Nessun risultato", "No results"),
    ("↑↓ scegli · Invio avvia · Esc chiudi · template in config.toml ([[templates]])", "↑↓ choose · Enter launches · Esc closes · templates in config.toml ([[templates]])"),
    // Ricerca nel terminale.
    ("cerca…", "search…"),
    ("nessuna occorrenza", "no matches"),
    // Pannello errori del browser.
    ("Nessun errore di console o di rete catturato.", "No console or network errors captured."),
    ("↑↓ scorri · Esc chiudi · Invio inoltra all'agente", "↑↓ scroll · Esc closes · Enter sends to the agent"),
    // Explorer: menu contestuale e dialoghi.
    ("Nuovo file…", "New file…"),
    ("Nuova cartella…", "New folder…"),
    ("Rinomina…", "Rename…"),
    ("Elimina", "Delete"),
    ("Nuovo file", "New file"),
    ("Nuova cartella", "New folder"),
    ("Nome del file in «{}»", "File name in “{}”"),
    ("Nome della cartella in «{}»", "Folder name in “{}”"),
    ("Nuovo nome per «{}»", "New name for “{}”"),
    ("Eliminare definitivamente la cartella «{}»\ne tutto quello che contiene?", "Permanently delete the folder “{}”\nand everything inside it?"),
    ("Eliminare definitivamente «{}»?", "Permanently delete “{}”?"),
    ("«{}» è stato modificato.\n\nSalvare le modifiche?", "“{}” has been modified.\n\nSave the changes?"),
    ("(cartella vuota)", "(empty folder)"),
    ("FILE", "FILES"),
    ("cartella sconosciuta", "unknown folder"),
    ("Esiste già «{}».", "“{}” already exists."),
    ("Il nome è vuoto.", "The name is empty."),
    ("Nome non valido.", "Invalid name."),
    ("Il nome non può contenere «{}».", "The name cannot contain “{}”."),
    ("Il nome non può finire con uno spazio o un punto.", "The name cannot end with a space or a dot."),
    ("«{}» è un nome riservato di Windows.", "“{}” is a name reserved by Windows."),
    ("Impossibile creare il file:\n{}", "Could not create the file:\n{}"),
    ("Impossibile creare la cartella:\n{}", "Could not create the folder:\n{}"),
    ("Impossibile rinominare:\n{}", "Could not rename:\n{}"),
    ("Impossibile eliminare:\n{}", "Could not delete:\n{}"),
    // Editor e anteprima.
    ("Salva", "Save"),
    ("Anteprima", "Preview"),
    ("Affiancata", "Split"),
    ("Modifica", "Edit"),
    ("Cerca nel file", "Find in file"),
    ("nessun risultato", "no results"),
    ("{} risultati", "{} results"),
    ("1 risultato", "1 result"),
    ("Rg {}, Col {}", "Ln {}, Col {}"),
    ("{} righe selezionate", "{} lines selected"),
    ("{} selezionati", "{} selected"),
    ("Spazi: 4", "Spaces: 4"),
    ("(documento vuoto)", "(empty document)"),
    ("immagine", "image"),
    ("Diagramma Mermaid in preparazione…", "Mermaid diagram loading…"),
    ("Diagramma non disegnabile: {}", "Diagram not renderable: {}"),
    ("Impossibile leggere il file:\n{}", "Could not read the file:\n{}"),
    ("Il file è troppo grande ({} MB): il limite è 5 MB.", "The file is too large ({} MB): the limit is 5 MB."),
    ("Il file sembra binario: non può essere aperto nell'editor.", "The file looks binary: it cannot be opened in the editor."),
    ("Il file non è testo UTF-8: non può essere aperto nell'editor.", "The file is not UTF-8 text: it cannot be opened in the editor."),
    ("Salvataggio non riuscito:\n{}", "Save failed:\n{}"),
    // Impostazioni.
    ("Impostazioni", "Settings"),
    ("Tema", "Theme"),
    ("Font", "Font"),
    ("Dimensione font", "Font size"),
    ("Suono: agente ha finito", "Sound: agent finished"),
    ("Suono: agente attende il tuo input", "Sound: agent is waiting for your input"),
    ("Suona solo se non stai guardando l'agente", "Only sound when not looking at the agent"),
    ("Barra consumo agenti", "Agent usage bar"),
    ("Piano Claude", "Claude plan"),
    ("Piano Codex", "Codex plan"),
    ("Collega Claude Code (statusLine)", "Link Claude Code (statusLine)"),
    ("Collega Claude Code (hook attesa input)", "Link Claude Code (waiting-input hook)"),
    ("Apertura dei link", "Link opening"),
    ("Terminali affiancati nella pagina", "Side-by-side terminals per page"),
    ("Lingua", "Language"),
    ("Sì", "Yes"),
    ("No", "No"),
    ("No (sempre)", "No (always)"),
    ("browser interno", "internal browser"),
    ("browser di sistema", "system browser"),
    ("auto (localhost interno)", "auto (localhost internal)"),
    ("{} (gli altri in tab)", "{} (the rest as tabs)"),
    // Impostazioni: scheda «Linux sandbox».
    ("Generali", "General"),
    ("Memoria", "Memory"),
    ("CPU", "CPUs"),
    ("Rete", "Network"),
    ("Cartella su /work", "Folder on /work"),
    ("/work modificabile", "Writable /work"),
    ("Sì (internet tramite spritzer)", "Yes (internet through spritzer)"),
    ("No (isolata)", "No (isolated)"),
    ("cartella del pane, se è un progetto", "pane folder, if it is a project"),
    ("cartella del pane, sempre", "pane folder, always"),
    ("cartella fissa (manca mount_dir)", "fixed folder (mount_dir missing)"),
    ("nessuna", "none"),
    ("Sì (la sandbox può scrivere)", "Yes (the sandbox can write)"),
    ("No (sola lettura)", "No (read-only)"),
    ("vale per le nuove sandbox", "applies to new sandboxes"),
    ("modificabile", "writable"),
    ("sola lettura", "read-only"),
    ("/work non montata", "/work not mounted"),
    ("Impostazioni → Linux sandbox", "Settings → Linux sandbox"),
    ("{} è la radice di un disco", "{} is the root of a drive"),
    ("{} contiene la tua home", "{} contains your home folder"),
    ("{} contiene dati personali ({})", "{} holds personal data ({})"),
    ("{} è una cartella di sistema", "{} is a system folder"),
    ("manca mount_dir in [sandbox] di config.toml", "mount_dir missing in [sandbox] of config.toml"),
    ("↑↓ scegli · ←→ cambia · PgSu/PgGiù scheda · Esc chiudi", "↑↓ choose · ←→ change · PgUp/PgDn tab · Esc closes"),
    ("↑↓ scegli · ←→ cambia (con anteprima del suono) · PgSu/PgGiù scheda · Esc chiudi", "↑↓ choose · ←→ change (with sound preview) · PgUp/PgDn tab · Esc closes"),
    ("Valgono per le nuove sandbox · cartella fissa: mount_dir in [sandbox] di config.toml", "Applies to new sandboxes · fixed folder: mount_dir in [sandbox] of config.toml"),
    ("↑↓ scegli · ←→ cambia (con anteprima del suono) · Esc chiudi", "↑↓ choose · ←→ change (with sound preview) · Esc closes"),
    ("Suono da file .wav: imposta il percorso in %APPDATA%\\spritzer\\config.toml", "Sound from a .wav file: set the path in %APPDATA%\\spritzer\\config.toml"),
    // Suoni.
    ("Nessuno", "None"),
    ("Goccia d'acqua", "Water drop"),
    ("Campanella morbida", "Soft bell"),
    ("Ciotola tibetana", "Tibetan bowl"),
    ("Bolla", "Bubble"),
    ("Marimba", "Marimba"),
    ("Due note dolci", "Two soft notes"),
    ("Notifica", "Notification"),
    ("Messaggio", "Message"),
    ("Promemoria", "Reminder"),
    ("Posta", "Mail"),
    ("Esclamazione", "Exclamation"),
    ("Asterisco", "Asterisk"),
    ("Errore critico", "Critical error"),
    // Piani e pannello consumo.
    ("Non impostato", "Not set"),
    ("Automatico", "Automatic"),
    ("Automatico (non rilevato)", "Automatic (not detected)"),
    ("API (pay-as-you-go)", "API (pay-as-you-go)"),
    ("Personalizzato", "Custom"),
    ("Consumo agenti", "Agent usage"),
    ("alle {}", "at {}"),
    ("{} s fa", "{}s ago"),
    ("{} min fa", "{}m ago"),
    ("{} h fa", "{}h ago"),
    ("{} g fa", "{}d ago"),
    ("SESSIONI", "SESSIONS"),
    ("nessuna sessione in questa cartella", "no sessions in this folder"),
    ("lettura delle sessioni…", "reading sessions…"),
    ("Riprendi la sessione", "Resume session"),
    ("Fork della sessione", "Fork session"),
    ("Vai al terminale", "Go to terminal"),
    ("Copia l'id della sessione", "Copy session id"),
    ("sessione attiva in un terminale fuori da spritzer: ripresa in un nuovo terminale", "session is running in a terminal outside spritzer: resumed in a new terminal"),
    ("{} · {} token", "{} · {} tokens"),
    (" · reset tra {} ({})", " · resets in {} ({})"),
    ("{}% usato", "{}% used"),
    ("Spesa stimata (prezzi API)", "Estimated spend (API prices)"),
    ("Valore a prezzi API (non addebitato con l'abbonamento)", "Value at API prices (not charged with the subscription)"),
    ("Costo stimato (prezzi API)", "Estimated cost (API prices)"),
    ("Oggi", "Today"),
    ("Ultimi 7 giorni", "Last 7 days"),
    ("Mese corrente", "Current month"),
    ("Cache", "Cache"),
    ("Cache r/w", "Cache r/w"),
    ("Modello (mese)", "Model (month)"),
    ("Input", "Input"),
    ("Output", "Output"),
    ("Costo", "Cost"),
    ("+ = modello senza prezzo noto: costo parziale", "+ = model without a known price: partial cost"),
    ("Nessuna sessione attiva negli ultimi 15 minuti", "No active sessions in the last 15 minutes"),
    ("Sessioni attive", "Active sessions"),
    ("Modello", "Model"),
    ("Token", "Tokens"),
    ("Ultima", "Last"),
    ("Lettura di transcript e rollout in corso…", "Reading transcripts and rollouts…"),
    ("Claude Code · piano {}", "Claude Code · {} plan"),
    ("Codex · piano {}", "Codex · {} plan"),
    ("Limite 5 ore", "5-hour limit"),
    ("Limite settimanale", "Weekly limit"),
    ("Limite di spesa", "Spend limit"),
    ("Limiti reali dalla statusLine di Claude Code ({})", "Real limits from the Claude Code statusLine ({})"),
    ("Nessun limite di piano: API a consumo", "No plan limits: pay-as-you-go API"),
    ("~{}% ({} di ~{}) · reset tra {} ({})", "~{}% ({} of ~{}) · resets in {} ({})"),
    ("Blocco 5 ore (stima)", "5-hour block (estimate)"),
    ("Soglia indicativa (valori della comunità, non ufficiali)", "Indicative threshold (community values, not official)"),
    ("{} · {} token · reset tra {} ({})", "{} · {} tokens · resets in {} ({})"),
    ("nessun messaggio nelle ultime 5 ore", "no messages in the last 5 hours"),
    ("Limiti reali 5 h / settimana: collega la statusLine nelle impostazioni (⚙)", "Real 5h/weekly limits: link the statusLine in settings (⚙)"),
    ("Nessuna cartella ~/.claude/projects", "No ~/.claude/projects folder"),
    ("Nessuna cartella ~/.codex/sessions", "No ~/.codex/sessions folder"),
    ("Limite {} giorni", "{} day limit"),
    ("Limite {} ore", "{} hour limit"),
    ("Limiti dall'ultimo rollout ({})", "Limits from the latest rollout ({})"),
    ("Nessun limite di piano: chiave API a consumo", "No plan limits: pay-as-you-go API key"),
    ("Nessun rate_limits recente nei rollout", "No recent rate_limits in the rollouts"),
    // Collegamento a Claude Code.
    ("Premi di nuovo per scollegare", "Press again to unlink"),
    ("Collegato", "Linked"),
    ("Premi di nuovo per collegare", "Press again to link"),
    ("Non collegato", "Not linked"),
    ("statusLine di Claude Code ripristinata (backup accanto a settings.json)", "Claude Code statusLine restored (backup next to settings.json)"),
    ("Claude Code collegato: i limiti 5h/settimana arrivano al prossimo aggiornamento della statusLine", "Claude Code linked: 5h/weekly limits arrive with the next statusLine update"),
    ("Hook di Claude Code tolti (backup accanto a settings.json)", "Claude Code hooks removed (backup next to settings.json)"),
    ("Hook collegati: vale per le sessioni di Claude Code avviate da ora", "Hooks linked: it applies to Claude Code sessions started from now on"),
    ("claude_settings_write_error", "claude_settings_write_error"),
    // Barra di stato e messaggi dell'app.
    ("agenti: {} al lavoro, {} in attesa", "agents: {} working, {} waiting"),
    ("Ctrl+B per i comandi", "Ctrl+B for commands"),
    ("frecce focus", "arrows focus"),
    ("chiudi", "close"),
    ("avvia", "launch"),
    ("consumo", "usage"),
    ("sidebar compr./espandi", "sidebar collapse/expand"),
    ("nascondi", "hide"),
    ("prefix:", "prefix:"),
    ("comprimi/espandi", "collapse/expand"),
    ("nascondi/mostra", "hide/show"),
    ("dom", "Sun"),
    ("lun", "Mon"),
    ("mar", "Tue"),
    ("mer", "Wed"),
    ("gio", "Thu"),
    ("ven", "Fri"),
    ("sab", "Sat"),
    ("sett.", "wk"),
    ("note del browser incollate in «{}»: premi Invio per mandarle", "browser notes pasted into “{}”: press Enter to send them"),
    ("nessuna nota", "no notes"),
    ("nessun errore", "no errors"),
    ("impossibile avviare il terminale: {}", "could not start the terminal: {}"),
    ("riapertura: {}", "reopen: {}"),
    ("salvataggio layout: {}", "layout save: {}"),
    ("nuovo workspace: {}", "new workspace: {}"),
    ("nuova shell: {}", "new shell: {}"),
    ("salvataggio impostazioni: {}", "settings save: {}"),
    ("sidebar {}  ·  {}", "sidebar {}  ·  {}"),
    ("limite di {} terminali nella pagina: «{}» è passato in una tab", "limit of {} terminals per page: “{}” moved to a tab"),
    ("spazio insufficiente per un altro terminale ({}×{}): «{}» è passato in una tab", "not enough room for another terminal ({}×{}): “{}” moved to a tab"),
    ("«{}» sta ancora lavorando.", "“{}” is still working."),
    ("{} agenti stanno ancora lavorando:\n\n{}", "{} agents are still working:\n\n{}"),
    ("{}\n\nChiudere spritzer comunque? Le shell e gli agenti verranno chiusi.", "{}\n\nClose spritzer anyway? Shells and agents will be closed."),
    ("Chiudere spritzer?", "Close spritzer?"),
    ("Chiudere il workspace?", "Close the workspace?"),
    (
        "{}\n\nChiudere il workspace «{}» comunque? I suoi terminali verranno chiusi.",
        "{}\n\nClose the workspace “{}” anyway? Its terminals will be closed.",
    ),
    ("Nessun terminale (solo workspace)", "No terminal (workspace only)"),
    ("Nessun terminale in questo workspace", "No terminals in this workspace"),
    ("«+» o Ctrl+B Spazio per aprirne uno", "“+” or Ctrl+B Space to open one"),
    // Terminali: chiudi, in background, mostra (src/boundary/ui/header.rs).
    ("Chiudere il terminale?", "Close the terminal?"),
    ("{}\n\nChiudere il terminale comunque?", "{}\n\nClose the terminal anyway?"),
    ("Mostra", "Show"),
    ("Invia in background", "Send to background"),
    ("Mostra i terminali in background", "Show background terminals"),
    ("Tutti i terminali sono in background", "All terminals are in the background"),
    ("Clic su una tab in alto per mostrarne uno", "Click a tab at the top to show one"),
    ("«{}» è in background", "“{}” is in the background"),
    // Git, worktree ed errori.
    ("git non disponibile: {}", "git is not available: {}"),
    ("git {} non riuscito", "git {} failed"),
    ("la cartella del workspace non è un repository git", "the workspace folder is not a git repository"),
    ("Nuovo worktree", "New worktree"),
    ("Branch del nuovo worktree di {}", "Branch of the new worktree of {}"),
    ("Impossibile creare il worktree:\n\n{}", "Could not create the worktree:\n\n{}"),
    ("«{}» non è un nome di branch valido", "“{}” is not a valid branch name"),
    ("la cartella {} esiste già", "the folder {} already exists"),
    ("worktree rimosso: {}", "worktree removed: {}"),
    ("Impossibile rimuovere il worktree:\n\n{}", "Could not remove the worktree:\n\n{}"),
    ("Il worktree «{}» (branch {}) ha modifiche non committate o file non tracciati: non viene rimosso.\n\n{}", "The worktree “{}” (branch {}) has uncommitted changes or untracked files: it will not be removed.\n\n{}"),
    ("Il workspace era il worktree «{}» (branch {}), senza modifiche.\n\nRimuovere la cartella del worktree?\n{}\n\nIl branch resta nel repository.", "The workspace was the worktree “{}” (branch {}), with no changes.\n\nRemove the worktree folder?\n{}\n\nThe branch stays in the repository."),
    // Popup e dialoghi.
    ("Invio conferma · Esc annulla", "Enter confirms · Esc cancels"),
    ("Annulla", "Cancel"),
    ("Chiudi comunque", "Close anyway"),
    // Errori del browser e pagina d'errore.
    ("connessione rifiutata", "connection refused"),
    ("connessione interrotta", "connection interrupted"),
    ("connessione reimpostata", "connection reset"),
    ("rete non disponibile", "network unavailable"),
    ("nome host non risolto", "host name not resolved"),
    ("server irraggiungibile", "server unreachable"),
    ("tempo scaduto", "timed out"),
    ("Indirizzo  (Ctrl+L)", "Address  (Ctrl+L)"),
    ("Nessun errore di console o di rete.", "No console or network errors."),
    ("Errori console e rete", "Console and network errors"),
    ("Svuota", "Clear"),
    ("{} non risponde", "{} is not responding"),
    ("Nessuna risposta da <code>{}</code>", "No response from <code>{}</code>"),
    ("Il server non è raggiungibile ({}). Se lo stai ancora avviando, la pagina si carica da sola appena risponde.", "The server cannot be reached ({}). If it is still starting, the page loads by itself as soon as it responds."),
    ("Nuovo tentativo tra <span id=\"s\">{}</span> s…", "Retrying in <span id=\"s\">{}</span> s…"),
    ("Riprova ora", "Retry now"),
    // Barra consumo e riquadro (src/boundary/system/usage.rs).
    ("g", "d"),
    ("contesto", "context"),
    (" · sessione {} tok (in {} · out {} · cache {})", " · session {} tok (in {} · out {} · cache {})"),
    ("spesa ~", "spend ~"),
    ("valore API ~", "API value ~"),
    (" · limiti: collega la statusLine (⚙)", " · limits: link the statusLine (⚙)"),
    ("Limite {}", "Limit {}"),
    (" · reset tra {}", " · resets in {}"),
    (" al giorno", " per day"),
    (" a settimana", " per week"),
    (" al mese", " per month"),
    ("Nessuna sessione trovata per questa cartella", "No session found for this folder"),
    ("Limiti 5 h / settimana: collega la statusLine nelle impostazioni", "5h/weekly limits: link the statusLine in settings"),
    ("Claude Code non ha inviato rate_limits (piano API/Team o prima risposta)", "Claude Code did not send rate_limits (API/Team plan or first response)"),
    ("Il rollout non contiene ancora rate_limits", "The rollout does not contain rate_limits yet"),
    ("Costo secondo Claude Code", "Cost according to Claude Code"),
    ("Token della sessione", "Session tokens"),
    ("{} (in {} · out {} · cache {})", "{} (in {} · out {} · cache {})"),
    ("Contesto {} / {} ({}%)", "Context {} / {} ({}%)"),
    ("MCP incluso in sistema + tool: non separabile dai file locali", "MCP is included in system + tools: it cannot be separated from local files"),
    ("~ = stima (prima risposta, dimensione dei file, soglie documentate)", "~ = estimate (first response, file sizes, documented thresholds)"),
    ("Dati: transcript + statusLine ({})", "Data: transcript + statusLine ({})"),
    ("Dati: transcript locale", "Data: local transcript"),
    ("Dati: rollout locale di Codex", "Data: local Codex rollout"),
    ("Valore a prezzi API (non addebitato)", "Value at API prices (not charged)"),
    ("Usato", "Used"),
    ("Sistema + tool + MCP", "System + tools + MCP"),
    ("Memoria (CLAUDE.md)", "Memory (CLAUDE.md)"),
    ("Messaggi", "Messages"),
    ("Libero", "Free"),
    ("Buffer autocompact", "Autocompact buffer"),
    ("Oltre la soglia di autocompact", "Beyond the autocompact threshold"),
    ("Istruzioni + tool + 1° messaggio", "Instructions + tools + 1st message"),
    ("spesa", "spend"),
    ("Pro: limite di sessione 5 h + limite settimanale (tutti i modelli)", "Pro: 5-hour session limit + weekly limit (all models)"),
    ("Max: 5 h + settimanale, più un settimanale separato per Fable", "Max: 5-hour + weekly, plus a separate weekly limit for Fable"),
    ("Ultra: settimanale 10× Pro; nessun limite 5 h se verificato", "Ultra: 10× Pro weekly; no 5-hour limit if verified"),
    ("Team/Enterprise: limiti per posto o spesa del gateway", "Team/Enterprise: per-seat limits or gateway spend"),
    ("API: nessun limite di piano, si paga a consumo per token", "API: no plan limits, pay-as-you-go per token"),
    ("Free/Go: limiti inclusi ridotti (5 h e/o settimanali)", "Free/Go: reduced included limits (5-hour and/or weekly)"),
    ("Plus/Business: messaggi per finestra di 5 h + settimanale", "Plus/Business: messages per 5-hour window + weekly"),
    ("Pro: al momento nessun limite 5 h; può valere il settimanale", "Pro: currently no 5-hour limit; the weekly one may apply"),
    ("Enterprise/Edu: a crediti (prezzi flessibili) o come Plus", "Enterprise/Edu: credits (flexible pricing) or like Plus"),
    ("API key: prezzi API OpenAI, fuori dai limiti di ChatGPT", "API key: OpenAI API prices, outside ChatGPT limits"),
    ("Piano non impostato: sceglilo nelle impostazioni (⚙)", "Plan not set: choose it in settings (⚙)"),
    ("Nuovo workspace: scegli la cartella", "New workspace: choose the folder"),
    ("Doppio click", "Double-click"),
    ("Spazio", "Space"),
    ("copy mode: frecce/hjkl muovi · w b parole · 0 $ riga · PgSu PgGiù g G · v/Spazio seleziona · y/Invio copia · Esc/q esci", "copy mode: arrows/hjkl move · w b words · 0 $ line · PgUp PgDn g G · v/Space select · y/Enter copy · Esc/q exit"),
    ("nessuna sessione trovata per questa cartella", "no session found for this folder"),
    ("Budget", "Budget"),
    ("↑↓ PgSu/PgGiù rotella scorri · Esc chiudi · Ctrl+B u riapre · aggiornato ogni 5 s", "↑↓ PgUp/PgDn wheel scrolls · Esc closes · Ctrl+B u reopens · updated every 5 s"),
    ("USERPROFILE non impostato", "USERPROFILE is not set"),
    ("percorso di spritzer.exe sconosciuto", "spritzer.exe path is unknown"),
    ("Premi di nuovo ←/→ per confermare la modifica di {}", "Press again ←/→ to confirm the change to {}"),
    ("settings.json non è un oggetto JSON", "settings.json is not a JSON object"),
    ("settings.json non è un oggetto", "settings.json is not an object"),
    ("settings.json non valido: {}", "invalid settings.json: {}"),
    ("lettura settings.json: {}", "reading settings.json: {}"),
    ("backup di settings.json: {}", "backup of settings.json: {}"),
    ("settings.json: \"hooks\" non è un oggetto", "settings.json: \"hooks\" is not an object"),
    ("tasto vuoto", "empty key"),
    ("tasto mancante in \"{}\"", "missing key in \"{}\""),
    ("modificatore sconosciuto \"{}\" in \"{}\"", "unknown modifier \"{}\" in \"{}\""),
    ("tasto sconosciuto \"{}\"", "unknown key \"{}\""),
    ("tasto \"{}\" non usabile con modificatori", "key \"{}\" cannot be used with modifiers"),
    ("keys.prefix \"{}\": serve un accordo (es. Ctrl+A)", "keys.prefix \"{}\": a chord is required (e.g. Ctrl+A)"),
    ("keys.prefix: {}", "keys.prefix: {}"),
    ("keys.prefix_bindings: {}", "keys.prefix_bindings: {}"),
    ("keys.bindings \"{}\": serve un modificatore (es. Ctrl+{})", "keys.bindings \"{}\": a modifier is required (e.g. Ctrl+{})"),
    ("keys.bindings: {}", "keys.bindings: {}"),
    // Connessioni SSH (src/control/app/ssh_settings.rs, src/control/workspace.rs). «Generali» è
    // già fra le voci della scheda «Linux sandbox».
    ("Nessuna connessione salvata", "No saved connections"),
    ("Senza gruppo", "No group"),
    ("Eseguibile ssh", "ssh executable"),
    ("ssh.exe (OpenSSH di Windows)", "ssh.exe (Windows OpenSSH)"),
    ("Host da ~/.ssh/config", "Hosts from ~/.ssh/config"),
    ("Sì ({} host)", "Yes ({} hosts)"),
    ("spento (vale ~/.ssh/config)", "off (~/.ssh/config applies)"),
    ("ogni {} s", "every {} s"),
    ("+ Nuova connessione", "+ New connection"),
    ("utente@host:porta", "user@host:port"),
    ("{} · Invio la salva", "{} · Enter saves it"),
    ("← Connessioni", "← Connections"),
    ("(senza nome)", "(no name)"),
    ("(= nome, anche alias di ~/.ssh/config)", "(= name, also a ~/.ssh/config alias)"),
    ("(da ~/.ssh/config o locale)", "(from ~/.ssh/config or local)"),
    ("22 (predefinita)", "22 (default)"),
    ("(agente o chiavi predefinite)", "(agent or default keys)"),
    ("(shell di login)", "(login shell)"),
    ("(nessuno)", "(none)"),
    ("(nessuna)", "(none)"),
    ("Nome", "Name"),
    ("Utente", "User"),
    ("Porta", "Port"),
    ("File chiave (IdentityFile)", "Key file (IdentityFile)"),
    ("Gruppo", "Group"),
    ("Comando remoto", "Remote command"),
    ("Cartella remota iniziale", "Initial remote folder"),
    ("Opzioni -o (separate da ;)", "-o options (separated by ;)"),
    ("Riga di comando", "Command line"),
    ("▶ Apri connessione", "▶ Open connection"),
    ("Elimina connessione", "Delete connection"),
    ("Invio modifica · Canc elimina · Esc chiude", "Enter edits · Del deletes · Esc closes"),
    ("Invio copia l'host tra le connessioni salvate, per raggrupparlo", "Enter copies the host into the saved connections, to group it"),
    ("←→ sposta in un gruppo esistente · Invio scrivi un gruppo nuovo", "←→ moves to an existing group · Enter types a new group"),
    ("Invio modifica · Canc elimina · Esc torna all'elenco", "Enter edits · Del deletes · Esc goes back to the list"),
    ("↑↓ scegli · Invio modifica/apri · ←→ cambia · PgSu/PgGiù scheda · Esc chiudi", "↑↓ choose · Enter edits/opens · ←→ changes · PgUp/PgDn tab · Esc closes"),
    ("Password e passphrase non vengono salvate: le chiede ssh nel terminale (o usa ssh-agent)", "Passwords and passphrases are never saved: ssh asks for them in the terminal (or use ssh-agent)"),
    ("Eseguibile ssh (vuoto = ssh.exe di Windows OpenSSH)", "ssh executable (empty = Windows OpenSSH ssh.exe)"),
    ("Secondi fra due keep-alive (0 = spento)", "Seconds between keep-alives (0 = off)"),
    ("keep-alive non valido: {}", "invalid keep-alive: {}"),
    ("Nuova connessione: host, utente@host o utente@host:porta", "New connection: host, user@host or user@host:port"),
    ("destinazione non valida: {}", "invalid destination: {}"),
    ("Nome della connessione", "Connection name"),
    ("Host o indirizzo IP (anche un alias di ~/.ssh/config)", "Host or IP address (also a ~/.ssh/config alias)"),
    ("Utente remoto (vuoto = da ~/.ssh/config o locale)", "Remote user (empty = from ~/.ssh/config or local)"),
    ("Porta (vuoto = 22 o quella di ~/.ssh/config)", "Port (empty = 22 or the one in ~/.ssh/config)"),
    ("File della chiave privata (IdentityFile)", "Private key file (IdentityFile)"),
    ("Gruppo (vuoto = senza gruppo)", "Group (empty = no group)"),
    ("Comando remoto (vuoto = shell di login)", "Remote command (empty = login shell)"),
    ("Cartella remota iniziale (es. ~/progetti)", "Initial remote folder (e.g. ~/projects)"),
    ("ProxyJump (es. utente@bastione:22)", "ProxyJump (e.g. user@bastion:22)"),
    ("Opzioni -o separate da ; (es. StrictHostKeyChecking=accept-new)", "-o options separated by ; (e.g. StrictHostKeyChecking=accept-new)"),
    ("il nome della connessione non può essere vuoto", "the connection name cannot be empty"),
    ("esiste già una connessione «{}»", "a connection “{}” already exists"),
    ("porta non valida: {}", "invalid port: {}"),
    ("Eliminare la connessione «{}»? Le shell già aperte restano aperte.", "Delete the connection “{}”? Shells already open stay open."),
    ("Elimina connessione SSH", "Delete SSH connection"),
    // API explorer (src/boundary/ui/explorer/api_form.rs, src/entity/http_file.rs, src/boundary/platform/win32/http.rs).
    ("Modulo", "Form"),
    ("Sorgente", "Source"),
    ("Nuova richiesta API…", "New API request…"),
    ("Variabili", "Variables"),
    ("Testo", "Text"),
    ("Nessuna", "None"),
    ("Invia", "Send"),
    ("Copia", "Copy"),
    ("Errore", "Error"),
    ("Valore", "Value"),
    ("Chiave", "Key"),
    ("Formatta", "Format"),
    ("Grezzo", "Raw"),
    ("nessuno", "none"),
    ("Ctrl+Invio", "Ctrl+Enter"),
    ("Richiesta:", "Request:"),
    ("Ambiente:", "Environment:"),
    ("Nuova richiesta", "New request"),
    ("Nessuna richiesta", "No request"),
    ("Nessun ambiente", "No environment"),
    ("Crea http-client.env.json", "Create http-client.env.json"),
    ("Apri http-client.env.json", "Open http-client.env.json"),
    ("{} header", "{} headers"),
    ("+ Aggiungi", "+ Add"),
    ("La richiesta non ha un URL.", "The request has no URL."),
    ("Corpo non leggibile da {}: {}", "Cannot read the body from {}: {}"),
    ("Variabili non definite: {}", "Undefined variables: {}"),
    ("{} byte di dati binari ({}): «Salva risposta…» li scrive su file.", "{} bytes of binary data ({}): “Save response…” writes them to a file."),
    ("Importa WSDL", "Import WSDL"),
    ("Importa WSDL…", "Import WSDL…"),
    ("URL o file del WSDL (relativo alla cartella della richiesta)", "WSDL URL or file (relative to the request's folder)"),
    ("Salva risposta", "Save response"),
    ("Salva risposta…", "Save response…"),
    ("Nome del file (accanto alla richiesta)", "File name (next to the request)"),
    ("Nome di file non valido: «{}»", "Invalid file name: “{}”"),
    ("«{}» esiste già. Sostituirlo?", "“{}” already exists. Replace it?"),
    ("Manca la riga «METODO URL» della richiesta: scrivi l'URL qui sotto o correggi il Sorgente.", "The “METHOD URL” request line is missing: type the URL below or fix the Source."),
    ("URL (es. https://api.example.com/users)", "URL (e.g. https://api.example.com/users)"),
    ("«{}» non definita", "“{}” is not defined"),
    ("(valore generato a ogni invio)", "(value generated at each send)"),
    ("Ambiente «{}»: {} variabili da {}", "Environment “{}”: {} variables from {}"),
    ("Nessun ambiente scelto (menu «Ambiente» in alto).", "No environment selected (“Environment” menu above)."),
    ("Nessun http-client.env.json: si crea dal menu «Ambiente».", "No http-client.env.json: create it from the “Environment” menu."),
    ("I parametri si leggono e scrivono nella query dell'URL.", "Parameters are read from and written to the URL query."),
    ("Scritto come «Authorization: Basic utente password», codificato in base64 all'invio.", "Written as “Authorization: Basic user password”, base64-encoded when sent."),
    ("Scritto come «Authorization: Bearer token»; puoi usare {{variabili}}.", "Written as “Authorization: Bearer token”; you can use {{variables}}."),
    ("Header Authorization personalizzato: {}", "Custom Authorization header: {}"),
    ("Nessuna autenticazione.", "No authentication."),
    ("{} · azione «{}»", "{} · action “{}”"),
    ("Non è una richiesta SOAP: scegli la versione o importa un WSDL.", "Not a SOAP request: choose the version or import a WSDL."),
    ("Caricamento del WSDL…", "Loading the WSDL…"),
    ("Operazioni (clic: genera busta, header e URL):", "Operations (click: generates envelope, headers and URL):"),
    ("«Importa WSDL…» legge le operazioni del servizio da un URL (…?WSDL) o da un file.", "“Import WSDL…” reads the service operations from a URL (…?WSDL) or a file."),
    ("Premi «Invia» (Ctrl+Invio) per vedere la risposta.", "Press “Send” (Ctrl+Enter) to see the response."),
    ("Invio in corso…", "Sending…"),
    ("nome dell'host non risolto", "host name not resolved"),
    ("connessione rifiutata o host non raggiungibile", "connection refused or host unreachable"),
    ("connessione interrotta dal server", "connection closed by the server"),
    ("risposta del server non valida", "invalid server response"),
    ("redirect non riuscito", "redirect failed"),
    ("errore TLS/certificato", "TLS/certificate error"),
    ("il server chiede un certificato client", "the server requires a client certificate"),
    ("certificato del server non valido", "invalid server certificate"),
    ("connessione non riuscita", "connection failed"),
    ("richiesta non riuscita", "request failed"),
    ("invio non riuscito", "send failed"),
    ("nessuna risposta", "no response"),
    ("risposta non valida", "invalid response"),
    ("lettura non riuscita", "read failed"),
    ("timeout non impostabile", "cannot set the timeout"),
    // Subagent di Claude Code (colonna AGENTI e pannello di dettaglio).
    ("Tipo", "Type"),
    ("Stato", "Status"),
    ("Durata", "Duration"),
    ("Strumenti usati", "Tools used"),
    ("Ultima attività", "Last activity"),
    ("Inizio del prompt", "Prompt (start)"),
    ("Apri transcript", "Open transcript"),
    ("al lavoro", "working"),
    ("completato", "done"),
    ("fallito", "failed"),
    ("Esc chiudi · Invio apre il transcript", "Esc close · Enter opens the transcript"),
    ("transcript non ancora disponibile", "transcript not available yet"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dictionary_has_unique_keys() {
        assert_eq!(EN.len(), en().len(), "chiavi duplicate nel dizionario inglese");
    }

    #[test]
    fn translates_known_and_leaves_unknown() {
        assert_eq!(t(Lang::It, "Salva"), "Salva");
        assert_eq!(t(Lang::En, "Salva"), "Save");
        assert_eq!(t(Lang::En, "testo sconosciuto"), "testo sconosciuto");
    }

    #[test]
    fn fill_substitutes_in_order() {
        assert_eq!(fill_lang(Lang::En, "«{}» sta ancora lavorando.", &["Claude"]), "“Claude” is still working.");
        assert_eq!(fill_lang(Lang::It, "«{}» sta ancora lavorando.", &["Claude"]), "«Claude» sta ancora lavorando.");
    }

    #[test]
    fn language_ids_and_labels() {
        assert_eq!(Lang::from_id("EN"), Lang::En);
        assert_eq!(Lang::from_id(""), Lang::It);
        assert_eq!((Lang::It.label(), Lang::En.label()), ("Italiano", "English"));
    }
}
