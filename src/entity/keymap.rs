//! Mappa dei tasti: azioni, scorciatoie di default e override dalla sezione `[keys]` di
//! `config.toml`. Due tabelle: i tasti dopo il prefix (`Ctrl+B` + tasto) e le scorciatoie
//! dirette (accordi senza prefix). Il prefix stesso è un accordo (default `Ctrl+B`).
//!
//! I tasti dopo il prefix possono essere un carattere (`WM_CHAR`, dipende dal layout: `%`, `"`)
//! o un accordo (`WM_KEYDOWN`: frecce, `Alt+Left`, `Ctrl+B`...). Le scorciatoie dirette sono
//! sempre accordi.

use crate::entity::config::KeysConfig;

/// Comando eseguibile da tastiera.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    SplitVertical,
    SplitHorizontal,
    FocusLeft,
    FocusRight,
    FocusUp,
    FocusDown,
    ResizeLeft,
    ResizeRight,
    ResizeUp,
    ResizeDown,
    Zoom,
    ClosePane,
    SwapPane,
    NewTab,
    NextTab,
    PrevTab,
    /// Indice 0-based (`goto-tab-1` .. `goto-tab-9`).
    GotoTab(u8),
    CloseTab,
    Explorer,
    Settings,
    Usage,
    Launcher,
    /// Conversazione nuova con un agente, in un pane.
    NewChat,
    CopyMode,
    SidebarCollapse,
    SidebarHide,
    /// Menu per scegliere il workspace attivo.
    Workspaces,
    /// Invia al terminale il prefix stesso (es. `Ctrl+B Ctrl+B` -> ^B).
    SendPrefix,
    CopySelection,
    /// Copia se c'è una selezione, altrimenti invia l'interruzione (Ctrl+C).
    CopyOrInterrupt,
    /// Seleziona tutto lo schermo (scrollback compreso).
    SelectAll,
    /// Ricerca nel testo e nello scrollback.
    Search,
    Paste,
    FontBigger,
    FontSmaller,
    FontReset,
    ScrollPageUp,
    ScrollPageDown,
    /// Inoltra le note del browser di debug all'agente della shell attiva (incolla nel pane).
    BrowserForwardNotes,
    /// Mostra/nasconde il pannello degli errori del browser di debug.
    BrowserErrors,
    /// Apre il browser interno sull'URL negli appunti.
    BrowserOpenClipboard,
    /// Attiva/disattiva la modalità annotazione nel browser interno.
    BrowserAnnotate,
    /// Formatta il documento o la selezione nell'editor aperto.
    FormatDocument,
    /// Chiude la tab del documento a vista nel pannello dell'editor (solo con il pannello attivo).
    CloseFileTab,
    /// Tab successiva dei documenti del pannello dell'editor (solo con il pannello attivo).
    NextFileTab,
    /// Tab precedente dei documenti del pannello dell'editor (solo con il pannello attivo).
    PrevFileTab,
    /// Cerca file per nome nel workspace (anche con il doppio `Shift`).
    FindFile,
    /// Cerca nei file del workspace («Find in Path»).
    FindInFiles,
    /// Sposta il documento a vista nell'altro gruppo del pannello dell'editor diviso in due
    /// colonne, creandolo se serve («Apri a lato»; solo con il pannello attivo).
    OpenToSide,
    /// Apre il foglio delle scorciatoie (Ctrl+B ?, F1).
    ShowShortcuts,
    /// Apre la finestra del prompt dalla tab corrente (scorciatoia globale configurabile,
    /// nessuna di default).
    PromptWindow,
    /// Finestra del prompt: invia il testo del Prima (Ctrl+Invio).
    PromptSend,
    /// Finestra del prompt: incolla e invia senza anteprima (Ctrl+Shift+Invio).
    PromptPasteAndSend,
    /// Finestra del prompt: copia il testo del Prima (Ctrl+Shift+C).
    PromptCopy,
    /// Finestra del prompt: cattura una regione dello schermo come allegato (Ctrl+Shift+S).
    PromptCapture,
    /// Finestra del prompt: annulla l'ultima trasformazione (Ctrl+Z).
    PromptUndo,
    /// Finestra del prompt: nota precedente (Alt+Su).
    PromptPrevNote,
    /// Finestra del prompt: nota successiva (Alt+Giù).
    PromptNextNote,
    /// Finestra del prompt: applica la nota corrente (Alt+Invio).
    PromptApplyNote,
}

const NAMES: &[(&str, Action)] = &[
    ("split-vertical", Action::SplitVertical),
    ("split-horizontal", Action::SplitHorizontal),
    ("focus-left", Action::FocusLeft),
    ("focus-right", Action::FocusRight),
    ("focus-up", Action::FocusUp),
    ("focus-down", Action::FocusDown),
    ("resize-left", Action::ResizeLeft),
    ("resize-right", Action::ResizeRight),
    ("resize-up", Action::ResizeUp),
    ("resize-down", Action::ResizeDown),
    ("zoom", Action::Zoom),
    ("close-pane", Action::ClosePane),
    ("swap-pane", Action::SwapPane),
    ("new-tab", Action::NewTab),
    ("next-tab", Action::NextTab),
    ("prev-tab", Action::PrevTab),
    ("close-tab", Action::CloseTab),
    ("explorer", Action::Explorer),
    ("settings", Action::Settings),
    ("usage", Action::Usage),
    ("launcher", Action::Launcher),
    ("new-chat", Action::NewChat),
    ("copy-mode", Action::CopyMode),
    ("sidebar-collapse", Action::SidebarCollapse),
    ("sidebar-hide", Action::SidebarHide),
    ("workspaces", Action::Workspaces),
    ("send-prefix", Action::SendPrefix),
    ("copy", Action::CopySelection),
    ("copy-or-interrupt", Action::CopyOrInterrupt),
    ("select-all", Action::SelectAll),
    ("search", Action::Search),
    ("paste", Action::Paste),
    ("font-bigger", Action::FontBigger),
    ("font-smaller", Action::FontSmaller),
    ("font-reset", Action::FontReset),
    ("scroll-page-up", Action::ScrollPageUp),
    ("scroll-page-down", Action::ScrollPageDown),
    ("browser-forward-notes", Action::BrowserForwardNotes),
    ("browser-errors", Action::BrowserErrors),
    ("browser-open-clipboard", Action::BrowserOpenClipboard),
    ("browser-annotate", Action::BrowserAnnotate),
    ("format-document", Action::FormatDocument),
    ("close-file-tab", Action::CloseFileTab),
    ("next-file-tab", Action::NextFileTab),
    ("prev-file-tab", Action::PrevFileTab),
    ("find-file", Action::FindFile),
    ("find-in-files", Action::FindInFiles),
    ("open-to-side", Action::OpenToSide),
    ("show-shortcuts", Action::ShowShortcuts),
    ("prompt-window", Action::PromptWindow),
    ("prompt-send", Action::PromptSend),
    ("prompt-paste-send", Action::PromptPasteAndSend),
    ("prompt-copy", Action::PromptCopy),
    ("prompt-capture", Action::PromptCapture),
    ("prompt-undo", Action::PromptUndo),
    ("prompt-prev-note", Action::PromptPrevNote),
    ("prompt-next-note", Action::PromptNextNote),
    ("prompt-apply-note", Action::PromptApplyNote),
];

impl Action {
    /// Nome usato in `config.toml`.
    #[allow(dead_code)]
    pub fn name(self) -> String {
        if let Action::GotoTab(n) = self {
            return format!("goto-tab-{}", n + 1);
        }
        NAMES.iter().find(|(_, a)| *a == self).map(|(n, _)| n.to_string()).unwrap_or_default()
    }

    pub fn from_name(s: &str) -> Option<Action> {
        let s = s.trim().to_ascii_lowercase();
        if let Some(n) = s.strip_prefix("goto-tab-") {
            return match n.parse::<u8>() {
                Ok(n @ 1..=9) => Some(Action::GotoTab(n - 1)),
                _ => None,
            };
        }
        NAMES.iter().find(|(n, _)| *n == s).map(|(_, a)| *a)
    }

    /// Azione globale che apre la finestra del prompt.
    pub fn is_prompt_window(self) -> bool {
        matches!(self, Action::PromptWindow)
    }

    /// Azione che vale solo con la finestra del prompt in primo piano (non è una scorciatoia
    /// globale e non va cercata nella tabella diretta).
    pub fn is_prompt_local(self) -> bool {
        matches!(
            self,
            Action::PromptSend
                | Action::PromptPasteAndSend
                | Action::PromptCopy
                | Action::PromptCapture
                | Action::PromptUndo
                | Action::PromptPrevNote
                | Action::PromptNextNote
                | Action::PromptApplyNote
        )
    }
}

/// Area del foglio delle scorciatoie.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Area {
    Pane,
    Tabs,
    Explorer,
    Search,
    Agents,
    Prompt,
}

impl Area {
    pub const ALL: [Area; 6] = [Area::Pane, Area::Tabs, Area::Explorer, Area::Search, Area::Agents, Area::Prompt];

    pub fn label(self) -> &'static str {
        let tr = crate::entity::i18n::tr;
        match self {
            Area::Pane => tr("Pane"),
            Area::Tabs => tr("Tab e workspace"),
            Area::Explorer => tr("Explorer ed editor"),
            Area::Search => tr("Ricerca"),
            Area::Agents => tr("Agenti"),
            Area::Prompt => crate::entity::console::PROMPT_CLEANER,
        }
    }
}

/// Voce dell'elenco delle azioni: azione, nome mostrato, descrizione e area.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActionInfo {
    pub action: Action,
    pub label: String,
    pub description: String,
    pub area: Area,
}

/// Nome leggibile di un'azione (per il foglio delle scorciatoie).
pub fn action_label(a: Action) -> String {
    use Action::*;
    let tr = crate::entity::i18n::tr;
    match a {
        GotoTab(n) => crate::entity::i18n::fill("Vai al workspace {}", &[&(n + 1).to_string()]),
        SplitVertical => tr("Dividi verticalmente").into(),
        SplitHorizontal => tr("Dividi orizzontalmente").into(),
        FocusLeft => tr("Focus a sinistra").into(),
        FocusRight => tr("Focus a destra").into(),
        FocusUp => tr("Focus in alto").into(),
        FocusDown => tr("Focus in basso").into(),
        ResizeLeft => tr("Ridimensiona a sinistra").into(),
        ResizeRight => tr("Ridimensiona a destra").into(),
        ResizeUp => tr("Ridimensiona in alto").into(),
        ResizeDown => tr("Ridimensiona in basso").into(),
        Zoom => tr("Zoom del pane").into(),
        ClosePane => tr("Chiudi il pane").into(),
        SwapPane => tr("Scambia i pane").into(),
        NewTab => tr("Nuovo workspace").into(),
        NextTab => tr("Workspace successivo").into(),
        PrevTab => tr("Workspace precedente").into(),
        CloseTab => tr("Chiudi il workspace").into(),
        Explorer => tr("Mostra o nascondi l'explorer").into(),
        Settings => tr("Impostazioni").into(),
        Usage => tr("Pannello consumo agenti").into(),
        Launcher => tr("Launcher dei programmi").into(),
        NewChat => tr("Nuova conversazione").into(),
        CopyMode => tr("Modalità copia").into(),
        SidebarCollapse => tr("Comprimi o espandi la sidebar").into(),
        SidebarHide => tr("Nascondi o mostra la sidebar").into(),
        Workspaces => tr("Scegli il workspace").into(),
        SendPrefix => tr("Invia il prefix al terminale").into(),
        CopySelection => tr("Copia la selezione").into(),
        CopyOrInterrupt => tr("Copia o interrompi").into(),
        SelectAll => tr("Seleziona tutto").into(),
        Search => tr("Cerca nel terminale").into(),
        Paste => tr("Incolla").into(),
        FontBigger => tr("Testo più grande").into(),
        FontSmaller => tr("Testo più piccolo").into(),
        FontReset => tr("Testo predefinito").into(),
        ScrollPageUp => tr("Scorri su di una pagina").into(),
        ScrollPageDown => tr("Scorri giù di una pagina").into(),
        BrowserForwardNotes => tr("Inoltra le note del browser all'agente").into(),
        BrowserErrors => tr("Errori del browser").into(),
        BrowserOpenClipboard => tr("Apri l'URL negli appunti").into(),
        BrowserAnnotate => tr("Annota nel browser").into(),
        FormatDocument => tr("Formatta il documento").into(),
        CloseFileTab => tr("Chiudi la tab del documento").into(),
        NextFileTab => tr("Tab del documento successiva").into(),
        PrevFileTab => tr("Tab del documento precedente").into(),
        FindFile => tr("Cerca file").into(),
        FindInFiles => tr("Cerca nei file").into(),
        OpenToSide => tr("Apri a lato").into(),
        ShowShortcuts => tr("Foglio delle scorciatoie").into(),
        PromptWindow => tr("Apri Prompt Cleaner").into(),
        PromptSend => tr("Invia il prompt").into(),
        PromptPasteAndSend => tr("Incolla e invia senza anteprima").into(),
        PromptCopy => tr("Copia il testo «Dopo»").into(),
        PromptCapture => tr("Cattura una regione dello schermo").into(),
        PromptUndo => tr("Annulla l'ultima trasformazione").into(),
        PromptPrevNote => tr("Nota precedente").into(),
        PromptNextNote => tr("Nota successiva").into(),
        PromptApplyNote => tr("Applica la nota corrente").into(),
    }
}

/// Descrizione estesa di un'azione (per il foglio delle scorciatoie e i tooltip); vuota per le
/// azioni che non ne hanno una.
pub fn action_description(a: Action) -> String {
    use Action::*;
    let tr = crate::entity::i18n::tr;
    match a {
        PromptWindow => tr("Apre Prompt Cleaner dalla tab corrente; di default non ha tasti").into(),
        PromptSend => tr("Invia alla destinazione il testo «Dopo»").into(),
        PromptPasteAndSend => tr("Aggiunge gli appunti al «Prima» e invia subito, con i controlli di «Invia»").into(),
        PromptCopy => tr("Copia negli appunti il «Dopo», come il pulsante «Copia»").into(),
        PromptCapture => tr("Apre la cattura di una regione dello schermo da allegare al «Prima»").into(),
        PromptUndo => tr("Annulla la scrittura nel «Prima»; finita quella, l'ultima trasformazione").into(),
        PromptPrevNote => tr("Passa alla nota precedente").into(),
        PromptNextNote => tr("Passa alla nota successiva").into(),
        PromptApplyNote => tr("Applica al Prima la nota corrente").into(),
        _ => String::new(),
    }
}

/// Area del foglio a cui appartiene un'azione.
pub fn action_area(a: Action) -> Area {
    use Action::*;
    match a {
        SplitVertical | SplitHorizontal | FocusLeft | FocusRight | FocusUp | FocusDown | ResizeLeft | ResizeRight | ResizeUp | ResizeDown | Zoom
        | ClosePane | SwapPane | CopyMode | SendPrefix | CopySelection | CopyOrInterrupt | SelectAll | Paste | FontBigger | FontSmaller | FontReset
        | ScrollPageUp | ScrollPageDown => Area::Pane,
        NewTab | NextTab | PrevTab | GotoTab(_) | CloseTab | Workspaces | Launcher | SidebarCollapse | SidebarHide | Settings | ShowShortcuts => Area::Tabs,
        Explorer | FormatDocument | CloseFileTab | NextFileTab | PrevFileTab | OpenToSide => Area::Explorer,
        Search | FindFile | FindInFiles => Area::Search,
        NewChat | Usage | BrowserForwardNotes | BrowserErrors | BrowserOpenClipboard | BrowserAnnotate => Area::Agents,
        PromptWindow | PromptSend | PromptPasteAndSend | PromptCopy | PromptCapture | PromptUndo | PromptPrevNote | PromptNextNote | PromptApplyNote => Area::Prompt,
    }
}

/// Tutte le azioni con nome e area, nell'ordine del foglio delle scorciatoie.
pub fn action_catalog() -> Vec<ActionInfo> {
    use Action::*;
    const ORDER: &[Action] = &[
        SplitVertical,
        SplitHorizontal,
        FocusLeft,
        FocusRight,
        FocusUp,
        FocusDown,
        ResizeLeft,
        ResizeRight,
        ResizeUp,
        ResizeDown,
        Zoom,
        ClosePane,
        SwapPane,
        NewTab,
        NextTab,
        PrevTab,
        GotoTab(0),
        GotoTab(1),
        GotoTab(2),
        GotoTab(3),
        GotoTab(4),
        GotoTab(5),
        GotoTab(6),
        GotoTab(7),
        GotoTab(8),
        CloseTab,
        Workspaces,
        Launcher,
        NewChat,
        SidebarCollapse,
        SidebarHide,
        Settings,
        ShowShortcuts,
        Explorer,
        FormatDocument,
        CloseFileTab,
        NextFileTab,
        PrevFileTab,
        OpenToSide,
        Search,
        FindFile,
        FindInFiles,
        Usage,
        BrowserForwardNotes,
        BrowserErrors,
        BrowserOpenClipboard,
        BrowserAnnotate,
        CopyMode,
        SendPrefix,
        CopySelection,
        CopyOrInterrupt,
        SelectAll,
        Paste,
        FontBigger,
        FontSmaller,
        FontReset,
        ScrollPageUp,
        ScrollPageDown,
        PromptWindow,
        PromptSend,
        PromptPasteAndSend,
        PromptCopy,
        PromptCapture,
        PromptUndo,
        PromptPrevNote,
        PromptNextNote,
        PromptApplyNote,
    ];
    ORDER
        .iter()
        .map(|&action| ActionInfo { action, label: action_label(action), description: action_description(action), area: action_area(action) })
        .collect()
}

/// Riga del foglio delle scorciatoie: azione, area, tasti attivi (con il prefix configurato),
/// descrizione e conflitto con tasti già presi da editor o terminale.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShortcutRow {
    pub action: Action,
    pub label: String,
    pub area: Area,
    pub keys: Vec<String>,
    pub description: String,
    pub conflict: Option<String>,
}

/// Accordo di tasti: virtual-key + modificatori.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Chord {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub win: bool,
    pub vk: u16,
}

impl Chord {
    const fn new(ctrl: bool, alt: bool, shift: bool, vk: u16) -> Chord {
        Chord { ctrl, alt, shift, win: false, vk }
    }
}

/// Tasto dopo il prefix o scorciatoia: carattere (`WM_CHAR`) o accordo (`WM_KEYDOWN`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Binding {
    Char(char),
    Chord(Chord),
}

use crate::entity::keys::{VK_DOWN, VK_LEFT, VK_NEXT as VK_PGDN, VK_OEM_COMMA, VK_PRIOR as VK_PGUP, VK_RIGHT, VK_UP};

/// Nomi canonici (usati anche per mostrare i tasti).
const NAMED: &[(&str, u16)] = &[
    ("Left", VK_LEFT),
    ("Up", VK_UP),
    ("Right", VK_RIGHT),
    ("Down", VK_DOWN),
    ("PgUp", VK_PGUP),
    ("PgDn", VK_PGDN),
    ("Home", 0x24),
    ("End", 0x23),
    ("Enter", 0x0D),
    ("Esc", 0x1B),
    ("Tab", 0x09),
    ("Space", 0x20),
    ("Backspace", 0x08),
    ("Delete", 0x2E),
    ("Insert", 0x2D),
];
const ALIASES: &[(&str, u16)] = &[("pageup", VK_PGUP), ("pagedown", VK_PGDN), ("return", 0x0D), ("escape", 0x1B), ("del", 0x2E), ("ins", 0x2D)];
/// Punteggiatura -> virtual-key (layout US; sui altri layout i tasti OEM cambiano posto,
/// per i caratteri dopo il prefix si usa comunque `WM_CHAR`).
const PUNCT: &[(char, u16)] = &[
    ('=', 0xBB),
    ('+', 0xBB),
    ('-', 0xBD),
    (',', VK_OEM_COMMA),
    ('.', 0xBE),
    (';', 0xBA),
    ('/', 0xBF),
    ('`', 0xC0),
    ('[', 0xDB),
    ('\\', 0xDC),
    (']', 0xDD),
    ('\'', 0xDE),
];

/// Scorciatoia scritta come stringa: `"Ctrl+Shift+C"`, `"Alt+Left"`, `"%"`, `"Space"`.
pub fn parse_key(s: &str) -> Result<Binding, String> {
    let s = s.trim();
    if s.is_empty() {
        return Err(crate::entity::i18n::tr("tasto vuoto").into());
    }
    let (mods, key) = if s == "+" {
        ("", "+")
    } else if let Some(m) = s.strip_suffix("++") {
        (m, "+")
    } else if let Some((m, k)) = s.rsplit_once('+') {
        (m, k)
    } else {
        ("", s)
    };
    let key = key.trim();
    if key.is_empty() {
        return Err(crate::entity::i18n::fill("tasto mancante in \"{}\"", &[s]));
    }
    let mut c = Chord::new(false, false, false, 0);
    let mut any_mod = false;
    if !mods.is_empty() {
        for m in mods.split('+') {
            match m.trim().to_ascii_lowercase().as_str() {
                "ctrl" | "control" | "ctl" => c.ctrl = true,
                "alt" => c.alt = true,
                "shift" => c.shift = true,
                "win" | "super" | "meta" | "cmd" => c.win = true,
                other => return Err(crate::entity::i18n::fill("modificatore sconosciuto \"{}\" in \"{}\"", &[other, s])),
            }
            any_mod = true;
        }
    }
    let lower = key.to_ascii_lowercase();
    let named = NAMED.iter().find(|(n, _)| n.eq_ignore_ascii_case(&lower)).map(|(_, v)| *v).or_else(|| ALIASES.iter().find(|(n, _)| *n == lower).map(|(_, v)| *v));
    if let Some(vk) = named {
        if !any_mod && vk == 0x20 {
            return Ok(Binding::Char(' '));
        }
        c.vk = vk;
        return Ok(Binding::Chord(c));
    }
    if let Some(n) = lower.strip_prefix('f').and_then(|n| n.parse::<u16>().ok()) && (1..=12).contains(&n) {
        c.vk = 0x70 + n - 1;
        return Ok(Binding::Chord(c));
    }
    let mut chars = key.chars();
    let (Some(ch), None) = (chars.next(), chars.next()) else {
        return Err(crate::entity::i18n::fill("tasto sconosciuto \"{}\"", &[key]));
    };
    if !any_mod {
        return Ok(Binding::Char(ch));
    }
    c.vk = if ch.is_ascii_alphanumeric() {
        ch.to_ascii_uppercase() as u16
    } else if let Some((_, vk)) = PUNCT.iter().find(|(p, _)| *p == ch) {
        *vk
    } else {
        return Err(crate::entity::i18n::fill("tasto \"{}\" non usabile con modificatori", &[&ch.to_string()]));
    };
    Ok(Binding::Chord(c))
}

/// Testo leggibile di un tasto (per i suggerimenti).
pub fn label(b: &Binding) -> String {
    match b {
        Binding::Char(' ') => crate::entity::i18n::tr("Spazio").into(),
        Binding::Char(c) => c.to_string(),
        Binding::Chord(c) => {
            let mut s = String::new();
            for (on, n) in [(c.ctrl, "Ctrl+"), (c.alt, "Alt+"), (c.shift, "Shift+"), (c.win, "Win+")] {
                if on {
                    s.push_str(n);
                }
            }
            if let Some((n, _)) = NAMED.iter().find(|(_, v)| *v == c.vk) {
                s.push_str(n);
            } else if (0x70..=0x7B).contains(&c.vk) {
                s.push_str(&format!("F{}", c.vk - 0x70 + 1));
            } else if let Some((p, _)) = PUNCT.iter().find(|(_, v)| *v == c.vk) {
                s.push(*p);
            } else if let Some(ch) = char::from_u32(c.vk as u32) {
                s.push(ch);
            }
            s
        }
    }
}

type Table = Vec<(Binding, Action)>;

/// Chi già usa un tasto: l'app (un'altra scorciatoia globale), l'editor o il terminale.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyOwner {
    App,
    Editor,
    Terminal,
}

impl KeyOwner {
    pub fn label(self) -> String {
        let tr = crate::entity::i18n::tr;
        match self {
            KeyOwner::App => tr("un'altra scorciatoia dell'app").into(),
            KeyOwner::Editor => tr("l'editor").into(),
            KeyOwner::Terminal => tr("il terminale").into(),
        }
    }
}

/// Conflitto di una scorciatoia della finestra del prompt o della sua scorciatoia globale con
/// un tasto già preso da app, editor o terminale.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyConflict {
    pub action: Action,
    pub key: String,
    pub owner: KeyOwner,
    /// Per `KeyOwner::App`: nome dell'azione che già usa il tasto.
    pub detail: String,
}

impl KeyConflict {
    pub fn message(&self) -> String {
        let owner = match self.owner {
            KeyOwner::App => crate::entity::i18n::fill("un'altra scorciatoia dell'app ({})", &[&self.detail]),
            KeyOwner::Editor | KeyOwner::Terminal => self.owner.label(),
        };
        crate::entity::i18n::fill("{} in conflitto con {}", &[&self.key, &owner])
    }
}

/// Tasti che l'editor o il terminale usano di base (fuori dalla keymap dell'app): se una
/// scorciatoia della finestra del prompt ne prende uno, va segnalato. Le combinazioni sono
/// quelle classiche dell'editor e della shell (annulla, copia, incolla, navigazione).
pub fn reserved_owner(c: Chord) -> Option<KeyOwner> {
    use crate::entity::keys::{VK_DOWN, VK_UP};
    let is =
        |ctrl: bool, alt: bool, shift: bool, vk: u16| c.ctrl == ctrl && c.alt == alt && c.shift == shift && !c.win && c.vk == vk;
    let letter = |ch: char| ch.to_ascii_uppercase() as u16;
    // Terminale: Ctrl+C/Z/A/E/K/L/R/U/W/D e Ctrl+Shift+C/V.
    let terminal = [
        (true, false, false, letter('C')),
        (true, false, false, letter('Z')),
        (true, false, false, letter('A')),
        (true, false, false, letter('E')),
        (true, false, false, letter('K')),
        (true, false, false, letter('L')),
        (true, false, false, letter('R')),
        (true, false, false, letter('U')),
        (true, false, false, letter('W')),
        (true, false, false, letter('D')),
        (true, false, true, letter('C')),
        (true, false, true, letter('V')),
    ];
    if terminal.into_iter().any(|(ctrl, alt, shift, vk)| is(ctrl, alt, shift, vk)) {
        return Some(KeyOwner::Terminal);
    }
    // Editor: annulla/rifai, taglia/copia/incolla, salva, cerca, seleziona tutto, sposta riga.
    let editor = [
        (true, false, false, letter('Z')),
        (true, false, false, letter('Y')),
        (true, false, true, letter('Z')),
        (true, false, false, letter('C')),
        (true, false, false, letter('X')),
        (true, false, false, letter('V')),
        (true, false, false, letter('A')),
        (true, false, false, letter('S')),
        (true, false, false, letter('F')),
        (true, false, false, letter('H')),
        (false, true, false, VK_UP),
        (false, true, false, VK_DOWN),
    ];
    if editor.into_iter().any(|(ctrl, alt, shift, vk)| is(ctrl, alt, shift, vk)) {
        return Some(KeyOwner::Editor);
    }
    None
}

#[derive(Clone, Debug, PartialEq)]
pub struct Keymap {
    pub prefix: Chord,
    /// Tasti dopo il prefix (ordine = priorità per i suggerimenti).
    prefix_table: Table,
    /// Scorciatoie senza prefix (solo accordi).
    direct: Table,
    /// Scorciatoie locali della finestra del prompt (valgono solo con la finestra aperta).
    window_table: Table,
}

fn set(t: &mut Table, b: Binding, a: Option<Action>) {
    t.retain(|(k, _)| *k != b);
    if let Some(a) = a {
        t.push((b, a));
    }
}

impl Default for Keymap {
    fn default() -> Self {
        Self::with_prefix(Chord::new(true, false, false, b'B' as u16))
    }
}

impl Keymap {
    /// Default (identici ai tasti storici) attorno a un dato prefix.
    fn with_prefix(prefix: Chord) -> Keymap {
        use Action::*;
        let ch = |c: char, a: Action| (Binding::Char(c), a);
        let cd = |ctrl, alt, vk, a: Action| (Binding::Chord(Chord::new(ctrl, alt, false, vk)), a);
        let mut p: Table = vec![
            ch('%', SplitVertical),
            ch('|', SplitVertical),
            ch('"', SplitHorizontal),
            ch('-', SplitHorizontal),
            ch('z', Zoom),
            ch('x', ClosePane),
            ch('o', SwapPane),
            ch('c', NewTab),
            ch('[', CopyMode),
            ch('n', NextTab),
            ch('p', PrevTab),
            ch('&', CloseTab),
            ch('e', Explorer),
            ch(',', Settings),
            ch('u', Usage),
            ch(' ', Launcher),
            ch('g', NewChat),
            ch('s', SidebarCollapse),
            ch('S', SidebarHide),
            ch('w', Workspaces),
            ch('N', BrowserForwardNotes),
            ch('E', BrowserErrors),
            ch('b', BrowserOpenClipboard),
            ch('a', BrowserAnnotate),
            ch('?', ShowShortcuts),
        ];
        for i in 0..9u8 {
            p.push(ch((b'1' + i) as char, GotoTab(i)));
        }
        let dirs = [(VK_LEFT, FocusLeft, ResizeLeft), (VK_UP, FocusUp, ResizeUp), (VK_RIGHT, FocusRight, ResizeRight), (VK_DOWN, FocusDown, ResizeDown)];
        for (vk, f, r) in dirs {
            p.push(cd(false, false, vk, f));
            p.push(cd(false, true, vk, r));
            p.push(cd(true, false, vk, r));
            p.push((Binding::Chord(Chord::new(true, true, false, vk)), r));
        }
        p.push((Binding::Chord(prefix), SendPrefix));
        let d: Table = vec![
            cd(true, false, VK_OEM_COMMA, Settings),
            (Binding::Chord(Chord::new(true, false, true, b'C' as u16)), CopySelection),
            (Binding::Chord(Chord::new(true, false, true, b'V' as u16)), Paste),
            (Binding::Chord(Chord::new(true, false, false, b'C' as u16)), CopyOrInterrupt),
            (Binding::Chord(Chord::new(true, false, false, b'V' as u16)), Paste),
            (Binding::Chord(Chord::new(true, false, true, b'A' as u16)), SelectAll),
            (Binding::Chord(Chord::new(true, false, true, b'F' as u16)), Search),
            (Binding::Chord(Chord::new(true, false, true, b'L' as u16)), FormatDocument),
            (Binding::Chord(Chord::new(true, true, false, b'F' as u16)), FindInFiles),
            (Binding::Chord(Chord::new(true, false, false, b'W' as u16)), CloseFileTab),
            (Binding::Chord(Chord::new(true, false, false, 0x09)), NextFileTab),
            (Binding::Chord(Chord::new(true, false, true, 0x09)), PrevFileTab),
            (Binding::Chord(Chord::new(true, false, false, 0xDC)), OpenToSide),
            cd(true, false, 0xBB, FontBigger),
            cd(true, false, 0xBD, FontSmaller),
            cd(true, false, b'0' as u16, FontReset),
            (Binding::Chord(Chord::new(false, false, true, VK_PGUP)), ScrollPageUp),
            (Binding::Chord(Chord::new(false, false, true, VK_PGDN)), ScrollPageDown),
            (Binding::Chord(Chord::new(false, false, false, crate::entity::keys::VK_F1)), ShowShortcuts),
        ];
        // Scorciatoie locali della finestra del prompt: non stanno in `direct` perché valgono
        // solo con la finestra in primo piano (non rubano i tasti a editor e terminale).
        let w: Table = vec![
            (Binding::Chord(Chord::new(true, false, false, crate::entity::keys::VK_RETURN)), PromptSend),
            (Binding::Chord(Chord::new(true, false, true, crate::entity::keys::VK_RETURN)), PromptPasteAndSend),
            (Binding::Chord(Chord::new(true, false, true, b'C' as u16)), PromptCopy),
            (Binding::Chord(Chord::new(true, false, true, b'S' as u16)), PromptCapture),
            (Binding::Chord(Chord::new(true, false, false, b'Z' as u16)), PromptUndo),
            (Binding::Chord(Chord::new(false, true, false, VK_UP)), PromptPrevNote),
            (Binding::Chord(Chord::new(false, true, false, VK_DOWN)), PromptNextNote),
            (Binding::Chord(Chord::new(false, true, false, crate::entity::keys::VK_RETURN)), PromptApplyNote),
        ];
        Keymap { prefix, prefix_table: p, direct: d, window_table: w }
    }

    /// Default + override da `[keys]`. Le voci non valide sono ignorate e descritte nel secondo
    /// valore restituito.
    pub fn from_config(cfg: &KeysConfig) -> (Keymap, Vec<String>) {
        let mut errs = Vec::new();
        let mut prefix = Chord::new(true, false, false, b'B' as u16);
        if let Some(p) = cfg.prefix.as_deref() {
            match parse_key(p) {
                Ok(Binding::Chord(c)) => prefix = c,
                Ok(_) => errs.push(crate::entity::i18n::fill("keys.prefix \"{}\": serve un accordo (es. Ctrl+A)", &[p])),
                Err(e) => errs.push(crate::entity::i18n::fill("keys.prefix: {}", &[&e])),
            }
        }
        let mut km = Self::with_prefix(prefix);
        // Azioni della finestra del prompt già spostate da `config.toml`.
        let mut moved: Vec<Action> = Vec::new();
        for (k, v) in &cfg.prefix_bindings {
            match Self::entry(k, v) {
                Ok((b, a)) => set(&mut km.prefix_table, b, a),
                Err(e) => errs.push(crate::entity::i18n::fill("keys.prefix_bindings: {}", &[&e])),
            }
        }
        for (k, v) in &cfg.bindings {
            match Self::entry(k, v) {
                // Un tasto della finestra del prompt resta locale: sostituisce il suo default.
                Ok((Binding::Chord(c), Some(a))) if a.is_prompt_local() => {
                    if !moved.contains(&a) {
                        km.window_table.retain(|(_, x)| *x != a);
                        moved.push(a);
                    }
                    set(&mut km.window_table, Binding::Chord(c), Some(a));
                }
                Ok((Binding::Chord(c), a)) => {
                    if a == Some(Action::PromptWindow) {
                        km.warn_prompt_window_config(k, c, &mut errs);
                    }
                    set(&mut km.direct, Binding::Chord(c), a);
                }
                Ok(_) => errs.push(crate::entity::i18n::fill("keys.bindings \"{}\": serve un modificatore (es. Ctrl+{})", &[k, k])),
                Err(e) => errs.push(crate::entity::i18n::fill("keys.bindings: {}", &[&e])),
            }
        }
        (km, errs)
    }

    /// Segnala i conflitti della scorciatoia globale della finestra del prompt con i tasti già
    /// presi da app, editor o terminale (la scorciatoia resta attiva: è solo un avviso).
    fn warn_prompt_window_config(&self, key: &str, c: Chord, errs: &mut Vec<String>) {
        if let Some((_, other)) = self.direct.iter().find(|(b, _)| *b == Binding::Chord(c)) {
            errs.push(crate::entity::i18n::fill(
                "keys.bindings \"{}\": prompt-window usa un tasto già preso da \"{}\"",
                &[key, &action_label(*other)],
            ));
        }
        if c == self.prefix {
            errs.push(crate::entity::i18n::fill("keys.bindings \"{}\": prompt-window usa lo stesso tasto del prefix", &[key]));
        }
        if let Some(owner) = reserved_owner(c) {
            errs.push(crate::entity::i18n::fill(
                "keys.bindings \"{}\": prompt-window in conflitto con {}",
                &[key, &owner.label()],
            ));
        }
    }

    /// Azione locale della finestra del prompt per l'accordo premuto (solo con la finestra
    /// aperta e in primo piano).
    pub fn prompt_window(&self, c: Chord) -> Option<Action> {
        self.window_table.iter().find(|(b, _)| *b == Binding::Chord(c)).map(|(_, a)| *a)
    }

    /// Tasto locale (accordo) di un'azione della finestra del prompt.
    pub fn prompt_window_chord(&self, a: Action) -> Option<Chord> {
        self.window_table.iter().find(|(_, x)| *x == a).and_then(|(b, _)| match b {
            Binding::Chord(c) => Some(*c),
            _ => None,
        })
    }

    /// Conflitti delle scorciatoie del prompt: quelle locali della finestra e la scorciatoia
    /// globale che apre la finestra (`prompt-window`) con i tasti già presi da app, editor o
    /// terminale.
    pub fn prompt_conflicts(&self) -> Vec<KeyConflict> {
        fn check(out: &mut Vec<KeyConflict>, direct: &Table, action: Action, b: &Binding) {
            let Binding::Chord(c) = b else { return };
            let key = label(b);
            if let Some((_, other)) = direct.iter().find(|(d, x)| *d == Binding::Chord(*c) && *x != action) {
                out.push(KeyConflict { action, key: key.clone(), owner: KeyOwner::App, detail: action_label(*other) });
            }
            if let Some(owner) = reserved_owner(*c) {
                out.push(KeyConflict { action, key, owner, detail: String::new() });
            }
        }
        let mut out = Vec::new();
        for (b, a) in &self.window_table {
            check(&mut out, &self.direct, *a, b);
        }
        for (b, a) in &self.direct {
            if *a == Action::PromptWindow {
                check(&mut out, &self.direct, Action::PromptWindow, b);
                if let Binding::Chord(c) = b
                    && *c == self.prefix
                {
                    out.push(KeyConflict {
                        action: Action::PromptWindow,
                        key: label(b),
                        owner: KeyOwner::App,
                        detail: crate::entity::i18n::tr("prefix").into(),
                    });
                }
            }
        }
        out
    }

    fn entry(k: &str, v: &str) -> Result<(Binding, Option<Action>), String> {
        let b = parse_key(k).map_err(|e| format!("\"{k}\": {e}"))?;
        if v.trim().eq_ignore_ascii_case("none") {
            return Ok((b, None));
        }
        let a = Action::from_name(v).ok_or_else(|| format!("\"{k}\": azione sconosciuta \"{v}\""))?;
        Ok((b, Some(a)))
    }

    /// Scorciatoia diretta per l'accordo premuto.
    pub fn direct(&self, c: Chord) -> Option<Action> {
        self.direct.iter().find(|(b, _)| *b == Binding::Chord(c)).map(|(_, a)| *a)
    }

    /// Tasto dopo il prefix come carattere (`WM_CHAR`).
    pub fn prefix_char(&self, ch: char) -> Option<Action> {
        self.prefix_table.iter().find(|(b, _)| *b == Binding::Char(ch)).map(|(_, a)| *a)
    }

    /// Tasto dopo il prefix come accordo (`WM_KEYDOWN`); Shift è ignorato se non c'è
    /// un'associazione esatta (come le frecce, storicamente).
    pub fn prefix_chord(&self, c: Chord) -> Option<Action> {
        let find = |c: Chord| self.prefix_table.iter().find(|(b, _)| *b == Binding::Chord(c)).map(|(_, a)| *a);
        find(c).or_else(|| if c.shift { find(Chord { shift: false, ..c }) } else { None })
    }

    pub fn is_prefix(&self, c: Chord) -> bool {
        c == self.prefix
    }

    /// Byte da inviare al terminale per `send-prefix` (solo Ctrl+lettera).
    pub fn prefix_byte(&self) -> Option<u8> {
        let p = self.prefix;
        (p.ctrl && !p.alt && !p.win && (b'A' as u16..=b'Z' as u16).contains(&p.vk)).then_some((p.vk as u8) & 0x1f)
    }

    fn first_label(&self, a: Action) -> Option<String> {
        self.prefix_table.iter().find(|(_, x)| *x == a).map(|(b, _)| label(b))
    }

    /// Testo di aiuto mostrato dopo il prefix, derivato dalla mappa.
    pub fn hint(&self) -> String {
        use Action::*;
        let tr = crate::entity::i18n::tr;
        let mut parts: Vec<String> = Vec::new();
        let l = |a| self.first_label(a);
        let split: Vec<String> = [SplitVertical, SplitHorizontal].into_iter().filter_map(l).collect();
        if !split.is_empty() {
            parts.push(format!("{} split", split.join(" ")));
        }
        let focus = [FocusLeft, FocusUp, FocusRight, FocusDown];
        let arrows = [VK_LEFT, VK_UP, VK_RIGHT, VK_DOWN];
        let plain_arrows = focus.iter().zip(arrows).all(|(a, vk)| self.prefix_table.iter().any(|(b, x)| x == a && *b == Binding::Chord(Chord::new(false, false, false, vk))));
        if plain_arrows {
            parts.push(tr("frecce focus").into());
        } else {
            let f: Vec<String> = focus.into_iter().filter_map(l).collect();
            if !f.is_empty() {
                parts.push(format!("{} focus", f.join(" ")));
            }
        }
        for (a, t) in [
            (Workspaces, tr("workspace")),
            (Zoom, "zoom"),
            (ClosePane, tr("chiudi")),
            (SwapPane, "swap"),
            (CopyMode, "copy mode"),
            (Launcher, tr("avvia")),
            (Usage, tr("consumo")),
            (SidebarCollapse, tr("sidebar compr./espandi")),
            (SidebarHide, tr("nascondi")),
        ] {
            if let Some(k) = l(a) {
                parts.push(format!("{k} {t}"));
            }
        }
        format!("{} {}", tr("prefix:"), parts.join(" · "))
    }

    /// Scorciatoia leggibile di un'azione (per i tooltip): quella diretta se c'è (`Ctrl+,`),
    /// altrimenti prefix + tasto (`Ctrl+B e`), infine il tasto locale della finestra del prompt
    /// (`Ctrl+Invio`); `None` se l'azione non ha tasti.
    pub fn shortcut(&self, a: Action) -> Option<String> {
        if let Some((b, _)) = self.direct.iter().find(|(_, x)| *x == a) {
            return Some(label(b));
        }
        if let Some(k) = self.first_label(a) {
            return Some(format!("{} {k}", label(&Binding::Chord(self.prefix))));
        }
        self.window_table.iter().find(|(_, x)| *x == a).map(|(b, _)| label(b))
    }

    /// Tasti attivi di un'azione: `Ctrl+B e` per il prefix (con il prefix configurato),
    /// `Ctrl+,` per le scorciatoie dirette e `Ctrl+Invio` per quelle locali della finestra del
    /// prompt; vuoto se non ha tasti.
    pub fn bindings_for(&self, a: Action) -> Vec<String> {
        let mut v = Vec::new();
        let p = label(&Binding::Chord(self.prefix));
        for (b, x) in &self.prefix_table {
            if *x == a {
                v.push(format!("{p} {}", label(b)));
            }
        }
        for (b, x) in &self.direct {
            if *x == a {
                v.push(label(b));
            }
        }
        if self.window_table.iter().all(|(_, x)| *x != a) {
            return v;
        }
        for (b, x) in &self.window_table {
            if *x == a {
                v.push(label(b));
            }
        }
        v
    }

    /// Tutte le azioni con almeno un tasto attivo, con nome, area, descrizione, tasti e
    /// eventuale conflitto: è il contenuto del foglio delle scorciatoie (le azioni senza tasti o
    /// tolti da `config.toml` non compaiono).
    pub fn shortcut_rows(&self) -> Vec<ShortcutRow> {
        let conflicts = self.prompt_conflicts();
        action_catalog()
            .into_iter()
            .filter_map(|info| {
                let keys = self.bindings_for(info.action);
                if keys.is_empty() {
                    return None;
                }
                let msgs: Vec<String> = conflicts.iter().filter(|c| c.action == info.action).map(KeyConflict::message).collect();
                let conflict = (!msgs.is_empty()).then(|| msgs.join(" · "));
                Some(ShortcutRow {
                    action: info.action,
                    label: info.label,
                    area: info.area,
                    keys,
                    description: info.description,
                    conflict,
                })
            })
            .collect()
    }

    /// Suggerimento dopo `sidebar-collapse`/`sidebar-hide`.
    pub fn sidebar_hint(&self) -> String {
        let tr = crate::entity::i18n::tr;
        let p = label(&Binding::Chord(self.prefix));
        let a = self.first_label(Action::SidebarCollapse).unwrap_or_else(|| "?".into());
        let b = self.first_label(Action::SidebarHide).unwrap_or_else(|| "?".into());
        format!("{p} {a} {}, {p} {b} {}", tr("comprimi/espandi"), tr("nascondi/mostra"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn chord(s: &str) -> Chord {
        match parse_key(s).unwrap() {
            Binding::Chord(c) => c,
            b => panic!("atteso accordo, {b:?}"),
        }
    }

    #[test]
    fn parse_keys() {
        assert_eq!(parse_key("%"), Ok(Binding::Char('%')));
        assert_eq!(parse_key("S"), Ok(Binding::Char('S')));
        assert_eq!(parse_key("Space"), Ok(Binding::Char(' ')));
        assert_eq!(parse_key("+"), Ok(Binding::Char('+')));
        assert_eq!(chord("ctrl+shift+c"), Chord::new(true, false, true, b'C' as u16));
        assert_eq!(chord("CTRL+Alt+Left"), Chord::new(true, true, false, VK_LEFT));
        assert_eq!(chord("Shift+PageUp"), Chord::new(false, false, true, VK_PGUP));
        assert_eq!(chord("Ctrl+,"), Chord::new(true, false, false, VK_OEM_COMMA));
        assert_eq!(chord("Ctrl++"), Chord::new(true, false, false, 0xBB));
        assert_eq!(chord("Ctrl+-"), Chord::new(true, false, false, 0xBD));
        assert!(chord("Win+F5").win);
        assert_eq!(chord("F12").vk, 0x7B);
        assert_eq!(chord("Esc").vk, 0x1B);
        assert_eq!(chord("Ctrl+Space").vk, 0x20);
        for bad in ["", "Ctrl+", "Foo+A", "F13", "Ctrl+Shift+%", "abc"] {
            assert!(parse_key(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn action_names_roundtrip() {
        for (n, a) in NAMES {
            assert_eq!(Action::from_name(n), Some(*a));
            assert_eq!(a.name(), *n);
        }
        assert_eq!(Action::from_name("goto-tab-3"), Some(Action::GotoTab(2)));
        assert_eq!(Action::from_name("goto-tab-0"), None);
        assert_eq!(Action::from_name("Split-Vertical"), Some(Action::SplitVertical));
        assert_eq!(Action::from_name("new-chat"), Some(Action::NewChat));
    }

    #[test]
    fn defaults_match_historical_bindings() {
        let k = Keymap::default();
        assert_eq!(k.prefix, chord("Ctrl+B"));
        let pc = |c| k.prefix_char(c);
        assert_eq!(pc('%'), Some(Action::SplitVertical));
        assert_eq!(pc('|'), Some(Action::SplitVertical));
        assert_eq!(pc('"'), Some(Action::SplitHorizontal));
        assert_eq!(pc('-'), Some(Action::SplitHorizontal));
        assert_eq!(pc('z'), Some(Action::Zoom));
        assert_eq!(pc('x'), Some(Action::ClosePane));
        assert_eq!(pc('o'), Some(Action::SwapPane));
        assert_eq!(pc('c'), Some(Action::NewTab));
        assert_eq!(pc('n'), Some(Action::NextTab));
        assert_eq!(pc('p'), Some(Action::PrevTab));
        assert_eq!(pc('1'), Some(Action::GotoTab(0)));
        assert_eq!(pc('9'), Some(Action::GotoTab(8)));
        assert_eq!(pc('&'), Some(Action::CloseTab));
        assert_eq!(pc('e'), Some(Action::Explorer));
        assert_eq!(pc(','), Some(Action::Settings));
        assert_eq!(pc('u'), Some(Action::Usage));
        assert_eq!(pc(' '), Some(Action::Launcher));
        assert_eq!(pc('g'), Some(Action::NewChat));
        assert_eq!(pc('['), Some(Action::CopyMode));
        assert_eq!(pc('s'), Some(Action::SidebarCollapse));
        assert_eq!(pc('S'), Some(Action::SidebarHide));
        assert_eq!(pc('?'), Some(Action::ShowShortcuts));
        assert_eq!(pc('q'), None);
        let pk = |s| k.prefix_chord(chord(s));
        assert_eq!(pk("Left"), Some(Action::FocusLeft));
        assert_eq!(pk("Shift+Down"), Some(Action::FocusDown));
        assert_eq!(pk("Alt+Up"), Some(Action::ResizeUp));
        assert_eq!(pk("Ctrl+Right"), Some(Action::ResizeRight));
        assert_eq!(pk("Ctrl+B"), Some(Action::SendPrefix));
        assert_eq!(k.prefix_byte(), Some(2));
        let d = |s| k.direct(chord(s));
        assert_eq!(d("Ctrl+,"), Some(Action::Settings));
        assert_eq!(d("Ctrl+Shift+C"), Some(Action::CopySelection));
        assert_eq!(d("Ctrl+Shift+V"), Some(Action::Paste));
        assert_eq!(d("Ctrl+="), Some(Action::FontBigger));
        assert_eq!(d("Ctrl+-"), Some(Action::FontSmaller));
        assert_eq!(d("Ctrl+0"), Some(Action::FontReset));
        assert_eq!(d("Shift+PgUp"), Some(Action::ScrollPageUp));
        assert_eq!(d("Shift+PgDn"), Some(Action::ScrollPageDown));
        assert_eq!(d("Ctrl+C"), Some(Action::CopyOrInterrupt));
        assert_eq!(d("Ctrl+V"), Some(Action::Paste));
        assert_eq!(d("Ctrl+Shift+A"), Some(Action::SelectAll));
        assert_eq!(d("Ctrl+Shift+F"), Some(Action::Search));
        assert_eq!(d("Ctrl+Shift+L"), Some(Action::FormatDocument));
        assert_eq!(d("Ctrl+W"), Some(Action::CloseFileTab));
        assert_eq!(d("Ctrl+Tab"), Some(Action::NextFileTab));
        assert_eq!(d("Ctrl+Shift+Tab"), Some(Action::PrevFileTab));
        assert_eq!(d("Ctrl+\\"), Some(Action::OpenToSide));
        assert_eq!(d("F1"), Some(Action::ShowShortcuts));
        assert_eq!(Action::from_name("show-shortcuts"), Some(Action::ShowShortcuts));
        assert_eq!(Action::from_name("next-file-tab"), Some(Action::NextFileTab));
        assert_eq!(Action::CloseFileTab.name(), "close-file-tab");
        assert_eq!(k.hint(), "prefix: % \" split · frecce focus · w workspace · z zoom · x chiudi · o swap · [ copy mode · Spazio avvia · u consumo · s sidebar compr./espandi · S nascondi");
        let (k2, errs) = Keymap::from_config(&KeysConfig::default());
        assert!(errs.is_empty());
        assert_eq!(k2, k);
    }

    fn cfg(prefix: Option<&str>, pb: &[(&str, &str)], b: &[(&str, &str)]) -> KeysConfig {
        let m = |v: &[(&str, &str)]| v.iter().map(|(k, a)| (k.to_string(), a.to_string())).collect::<BTreeMap<_, _>>();
        KeysConfig { prefix: prefix.map(String::from), prefix_bindings: m(pb), bindings: m(b) }
    }

    #[test]
    fn overrides_and_unbinding() {
        let (k, errs) = Keymap::from_config(&cfg(
            Some("Ctrl+A"),
            &[("v", "split-vertical"), ("%", "none"), ("z", "close-pane"), ("Shift+Left", "resize-left")],
            &[("Ctrl+Shift+T", "new-tab"), ("Ctrl+Shift+V", "none")],
        ));
        assert!(errs.is_empty(), "{errs:?}");
        assert_eq!(k.prefix, chord("Ctrl+A"));
        assert!(k.is_prefix(chord("ctrl+a")));
        assert_eq!(k.prefix_byte(), Some(1));
        assert_eq!(k.prefix_char('v'), Some(Action::SplitVertical));
        assert_eq!(k.prefix_char('%'), None);
        assert_eq!(k.prefix_char('|'), Some(Action::SplitVertical));
        assert_eq!(k.prefix_char('z'), Some(Action::ClosePane));
        assert_eq!(k.prefix_chord(chord("Shift+Left")), Some(Action::ResizeLeft));
        assert_eq!(k.prefix_chord(chord("Left")), Some(Action::FocusLeft));
        assert_eq!(k.prefix_chord(chord("Ctrl+A")), Some(Action::SendPrefix));
        assert_eq!(k.prefix_chord(chord("Ctrl+B")), None);
        assert_eq!(k.direct(chord("Ctrl+Shift+T")), Some(Action::NewTab));
        assert_eq!(k.direct(chord("Ctrl+Shift+V")), None);
        assert_eq!(k.direct(chord("Ctrl+Shift+C")), Some(Action::CopySelection));
        assert!(k.hint().starts_with("prefix: v | split") || k.hint().starts_with("prefix: | v split") || k.hint().contains("split"));
    }

    #[test]
    fn shortcut_labels_for_tooltips() {
        let k = Keymap::default();
        assert_eq!(k.shortcut(Action::Settings).as_deref(), Some("Ctrl+,"));
        assert_eq!(k.shortcut(Action::Explorer).as_deref(), Some("Ctrl+B e"));
        assert_eq!(k.shortcut(Action::Launcher).as_deref(), Some("Ctrl+B Spazio"));
        assert_eq!(k.shortcut(Action::FormatDocument).as_deref(), Some("Ctrl+Shift+L"));
        let (k, _) = Keymap::from_config(&cfg(Some("Ctrl+A"), &[("u", "none")], &[]));
        assert_eq!(k.shortcut(Action::Workspaces).as_deref(), Some("Ctrl+A w"));
        assert_eq!(k.shortcut(Action::Usage), None);
    }

    #[test]
    fn invalid_entries_are_ignored_with_messages() {
        let (k, errs) = Keymap::from_config(&cfg(
            Some("x"),
            &[("Foo+Q", "zoom"), ("q", "nope"), ("w", "zoom")],
            &[("a", "paste"), ("Ctrl+Q", "bogus")],
        ));
        assert_eq!(errs.len(), 5, "{errs:?}");
        assert_eq!(k.prefix, Keymap::default().prefix);
        assert_eq!(k.prefix_char('w'), Some(Action::Zoom));
        assert_eq!(k.prefix_char('q'), None);
        assert_eq!(k.direct(chord("Ctrl+Q")), None);
    }

    /// Catalogo azioni: ognuna ha nome e una delle cinque aree; tutte le aree sono usate.
    #[test]
    fn action_catalog_labels_and_areas() {
        let cat = action_catalog();
        assert!(cat.iter().all(|i| !i.label.is_empty()));
        for area in Area::ALL {
            assert!(!area.label().is_empty());
            assert!(cat.iter().any(|i| i.area == area), "area {:?} vuota", area);
        }
        let find = |a: Action| cat.iter().find(|i| i.action == a).unwrap();
        assert_eq!(find(Action::SplitVertical).area, Area::Pane);
        assert_eq!(find(Action::NewTab).area, Area::Tabs);
        assert_eq!(find(Action::FindInFiles).area, Area::Search);
        assert_eq!(find(Action::FormatDocument).area, Area::Explorer);
        assert_eq!(find(Action::Usage).area, Area::Agents);
        assert_eq!(find(Action::ShowShortcuts).label, "Foglio delle scorciatoie");
        assert_eq!(find(Action::GotoTab(2)).label, "Vai al workspace 3");
        // Tutti i nomi di `NAMES` sono nel catalogo.
        for (_, a) in NAMES {
            assert!(cat.iter().any(|i| i.action == *a), "azione {a:?} mancante dal catalogo");
        }
    }

    /// Righe del foglio dai keybinding attivi: azioni senza tasti escluse, cambiamenti di
    /// `config.toml` (prefix, rimozioni, nuovi tasti) riflessi.
    #[test]
    fn shortcut_rows_follow_active_bindings() {
        let k = Keymap::default();
        let rows = k.shortcut_rows();
        let row = |a: Action| rows.iter().find(|r| r.action == a).cloned();
        let show = row(Action::ShowShortcuts).unwrap();
        assert_eq!(show.area, Area::Tabs);
        assert_eq!(show.keys, vec!["Ctrl+B ?".to_string(), "F1".to_string()]);
        let split = row(Action::SplitVertical).unwrap();
        assert_eq!(split.area, Area::Pane);
        assert_eq!(split.keys, vec!["Ctrl+B %".to_string(), "Ctrl+B |".to_string()]);
        assert!(rows.iter().all(|r| !r.keys.is_empty()));
        // Tutte le righe appartengono a un'area; ogni area ha almeno una riga di default.
        for area in Area::ALL {
            assert!(rows.iter().any(|r| r.area == area), "area {:?} vuota", area);
        }

        // Prefix diverso, F1 tolto, un tasto nuovo per ShowShortcuts.
        let (k2, errs) = Keymap::from_config(&cfg(
            Some("Ctrl+A"),
            &[("?", "none")],
            &[("F1", "none"), ("Ctrl+Shift+H", "show-shortcuts"), ("Ctrl+Shift+S", "split-vertical")],
        ));
        assert!(errs.is_empty(), "{errs:?}");
        let rows = k2.shortcut_rows();
        let show = rows.iter().find(|r| r.action == Action::ShowShortcuts).unwrap();
        assert_eq!(show.keys, vec!["Ctrl+Shift+H".to_string()]);
        let split = rows.iter().find(|r| r.action == Action::SplitVertical).unwrap();
        assert!(split.keys.contains(&"Ctrl+A %".to_string()), "{:?}", split.keys);
        assert!(split.keys.contains(&"Ctrl+A |".to_string()), "{:?}", split.keys);
        assert!(split.keys.contains(&"Ctrl+Shift+S".to_string()), "{:?}", split.keys);
        // Con `?` e F1 tolti l'azione senza tasti sparisce dal foglio.
        let (k3, _) = Keymap::from_config(&cfg(None, &[("?", "none")], &[("F1", "none")]));
        assert!(k3.shortcut_rows().iter().all(|r| r.action != Action::ShowShortcuts));
    }

    /// Scorciatoie locali della finestra del prompt: presenti nella tabella della finestra,
    /// assenti dalla tabella globale (editor e terminale restano padroni dei loro tasti) e
    /// elencate nel foglio con nome, descrizione e conflitti.
    #[test]
    fn prompt_window_shortcuts_and_sheet_entries() {
        let k = Keymap::default();
        assert_eq!(k.prompt_window(chord("Ctrl+Enter")), Some(Action::PromptSend));
        assert_eq!(k.prompt_window(chord("Ctrl+Shift+Enter")), Some(Action::PromptPasteAndSend));
        assert_eq!(k.prompt_window(chord("Ctrl+Shift+C")), Some(Action::PromptCopy));
        assert_eq!(k.prompt_window(chord("Ctrl+Shift+S")), Some(Action::PromptCapture));
        assert_eq!(k.prompt_window(chord("Ctrl+Z")), Some(Action::PromptUndo));
        assert_eq!(k.prompt_window(chord("Alt+Up")), Some(Action::PromptPrevNote));
        assert_eq!(k.prompt_window(chord("Alt+Down")), Some(Action::PromptNextNote));
        assert_eq!(k.prompt_window(chord("Alt+Enter")), Some(Action::PromptApplyNote));
        assert_eq!(k.prompt_window(chord("Ctrl+P")), None);
        // Le locali non sono scorciatoie globali: il globale resta com'era.
        assert_eq!(k.direct(chord("Ctrl+Enter")), None);
        assert_eq!(k.direct(chord("Ctrl+Shift+C")), Some(Action::CopySelection));
        assert_eq!(k.direct(chord("Alt+Up")), None);
        assert_eq!(k.direct(chord("Ctrl+Z")), None);
        // La scorciatoia globale della finestra non ha tasti di default.
        assert_eq!(k.bindings_for(Action::PromptWindow), Vec::<String>::new());
        assert_eq!(k.shortcut(Action::PromptWindow), None);
        assert!(k.shortcut_rows().iter().all(|r| r.action != Action::PromptWindow));

        let rows = k.shortcut_rows();
        let row = |a: Action| rows.iter().find(|r| r.action == a).cloned().unwrap();
        let send = row(Action::PromptSend);
        assert_eq!(send.area, Area::Prompt);
        assert_eq!(send.keys, vec!["Ctrl+Enter".to_string()]);
        assert_eq!(send.description, "Invia alla destinazione il testo «Dopo»");
        assert_eq!(send.conflict, None);
        let copy = row(Action::PromptCopy);
        assert_eq!(copy.keys, vec!["Ctrl+Shift+C".to_string()]);
        assert!(copy.conflict.as_deref().unwrap().contains("Ctrl+Shift+C"));
        assert!(copy.conflict.as_deref().unwrap().contains("conflitto"));
        let capture = row(Action::PromptCapture);
        assert_eq!(capture.keys, vec!["Ctrl+Shift+S".to_string()]);
        assert_eq!(capture.conflict, None);
        assert_eq!(Action::from_name("prompt-capture"), Some(Action::PromptCapture));
        let prev = row(Action::PromptPrevNote);
        assert!(prev.conflict.is_some(), "Alt+Su è già dell'editor");
        let apply = row(Action::PromptApplyNote);
        assert_eq!(apply.conflict, None);
        // Tooltip e foglio usano gli stessi tasti.
        assert_eq!(k.shortcut(Action::PromptCopy).as_deref(), Some("Ctrl+Shift+C"));
        assert_eq!(k.prompt_window_chord(Action::PromptSend), Some(chord("Ctrl+Enter")));

        assert_eq!(Action::from_name("prompt-window"), Some(Action::PromptWindow));
        assert!(Action::PromptWindow.is_prompt_window());
        assert!(!Action::PromptWindow.is_prompt_local());
        assert!(Action::PromptSend.is_prompt_local());
        assert!(!Action::PromptSend.is_prompt_window());
        assert_eq!(action_area(Action::PromptSend), Area::Prompt);
        assert_eq!(action_label(Action::PromptWindow), "Apri Prompt Cleaner");
    }

    /// Un tasto della finestra del prompt cambiato in `config.toml` sostituisce il default e resta
    /// locale: non diventa una scorciatoia globale.
    #[test]
    fn prompt_window_keys_can_be_rebound() {
        let (k, errs) = Keymap::from_config(&cfg(None, &[], &[("Ctrl+Alt+Enter", "prompt-send"), ("F9", "prompt-send")]));
        assert!(errs.is_empty(), "{errs:?}");
        assert_eq!(k.prompt_window(chord("Ctrl+Enter")), None);
        assert_eq!(k.prompt_window(chord("Ctrl+Alt+Enter")), Some(Action::PromptSend));
        assert_eq!(k.prompt_window(chord("F9")), Some(Action::PromptSend));
        assert_eq!(k.direct(chord("F9")), None);
        assert_eq!(k.prompt_window(chord("Alt+Up")), Some(Action::PromptPrevNote));
    }

    /// La scorciatoia globale `prompt-window` si configura in `config.toml` come le altre
    /// scorciatoie dirette; i conflitti con app, prefix, editor e terminale sono segnalati.
    #[test]
    fn prompt_window_global_shortcut_and_conflicts() {
        let (k, errs) = Keymap::from_config(&cfg(None, &[], &[("Ctrl+Alt+P", "prompt-window")]));
        assert!(errs.is_empty(), "{errs:?}");
        assert_eq!(k.direct(chord("Ctrl+Alt+P")), Some(Action::PromptWindow));
        assert_eq!(k.shortcut(Action::PromptWindow).as_deref(), Some("Ctrl+Alt+P"));
        let row = k.shortcut_rows().into_iter().find(|r| r.action == Action::PromptWindow).unwrap();
        assert_eq!(row.area, Area::Prompt);
        assert_eq!(row.keys, vec!["Ctrl+Alt+P".to_string()]);
        assert!(row.description.contains("Prompt Cleaner"));
        assert_eq!(row.conflict, None);

        // Ctrl+C: già nella keymap (Copia o interrompi) e nel terminale.
        let (k, errs) = Keymap::from_config(&cfg(None, &[], &[("Ctrl+C", "prompt-window")]));
        assert_eq!(errs.len(), 2, "{errs:?}");
        assert!(errs.iter().any(|e| e.contains("Copia o interrompi")), "{errs:?}");
        assert!(errs.iter().any(|e| e.contains("terminale")), "{errs:?}");
        assert_eq!(k.direct(chord("Ctrl+C")), Some(Action::PromptWindow));
        let conflicts = k.prompt_conflicts();
        let c = conflicts.iter().find(|c| c.action == Action::PromptWindow).unwrap();
        assert!(c.message().contains("Ctrl+C"));

        // Ctrl+Z: nessuna azione globale ma lo usa l'editor/il terminale.
        let (_, errs) = Keymap::from_config(&cfg(None, &[], &[("Ctrl+Z", "prompt-window")]));
        assert_eq!(errs.len(), 1, "{errs:?}");
        assert!(errs.iter().any(|e| e.contains("conflitto")), "{errs:?}");

        // Ctrl+B è il prefix.
        let (_, errs) = Keymap::from_config(&cfg(None, &[], &[("Ctrl+B", "prompt-window")]));
        assert_eq!(errs.len(), 1, "{errs:?}");
        assert!(errs.iter().any(|e| e.contains("prefix")), "{errs:?}");

        // Togliere la scorciatoia non lascia avvisi.
        let (_, errs) = Keymap::from_config(&cfg(None, &[], &[("Ctrl+C", "none")]));
        assert!(errs.is_empty(), "{errs:?}");
    }

    #[test]
    fn toml_roundtrip_with_templates_last() {
        use crate::entity::config::{Config, Template};
        assert!(!toml::to_string_pretty(&Config::default()).unwrap().contains("keys"));
        let c = Config {
            keys: cfg(Some("Ctrl+A"), &[("v", "split-vertical"), ("%", "none")], &[("Ctrl+Shift+T", "new-tab")]),
            templates: vec![Template { name: "A".into(), command: "codex".into(), cwd: String::new() }],
            ..Default::default()
        };
        let s = toml::to_string_pretty(&c).unwrap();
        assert!(s.find("[keys").unwrap() < s.find("[[templates]]").unwrap(), "{s}");
        assert_eq!(toml::from_str::<Config>(&s).unwrap(), c);
        let parsed: Config = toml::from_str("[keys]\nprefix = \"Ctrl+A\"\n[keys.prefix_bindings]\n\"%\" = \"none\"\n[keys.bindings]\n\"Alt+T\" = \"new-tab\"\n").unwrap();
        assert_eq!(parsed.keys.prefix.as_deref(), Some("Ctrl+A"));
        assert_eq!(parsed.keys.prefix_bindings.get("%").map(String::as_str), Some("none"));
        assert_eq!(parsed.keys.bindings.get("Alt+T").map(String::as_str), Some("new-tab"));
    }
}
