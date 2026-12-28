//! Schermata di primo avvio: quando non c'è nessun workspace, al centro della finestra un riquadro
//! con nome, una riga su cosa fa Spritzer, i pulsanti per aprire una cartella, avviare Claude Code,
//! Codex o Antigravity o aprire un terminale, e quattro scorciatoie essenziali. Disegno e hit-test sul modello
//! del launcher (`launcher.rs`): con la finestra stretta le scorciatoie si nascondono prima dei
//! pulsanti.

use super::widgets;
use crate::boundary::platform::gfx::{Draw, hex};
use crate::entity::geom::Rect;
use crate::entity::keymap::{Action, Keymap};
use crate::entity::style;
use crate::entity::theme::Theme;

const W: f32 = 580.0;
const PAD: f32 = 32.0;
const TITLE_H: f32 = 28.0;
const TAGLINE_H: f32 = 36.0;
const BTN_H: f32 = 32.0;
const BTN_GAP: f32 = 8.0;
const BTN_MIN_W: f32 = 118.0;
const SHORTCUT_H: f32 = 24.0;
/// Fra i pulsanti e le scorciatoie: 16 sopra e 16 sotto il filo.
const SHORTCUTS_GAP: f32 = 33.0;
/// Titolo delle scorciatoie.
const SHORTCUTS_HEAD_H: f32 = 24.0;
/// Sotto questa larghezza del riquadro le scorciatoie si nascondono (i pulsanti restano).
const SHORTCUTS_MIN_W: f32 = 440.0;

/// Esito di un tasto sulla schermata.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WelcomeEvent {
    /// Tasto gestito, nulla da eseguire.
    None,
    /// Il pulsante a fuoco è stato attivato.
    Run(WelcomeAction),
}

/// Agenti il cui comando si trova nel PATH (gli altri pulsanti non compaiono).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Agents {
    pub claude: bool,
    pub codex: bool,
    pub antigravity: bool,
}

/// Azione scelta nella schermata di primo avvio.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WelcomeAction {
    /// Sceglie una cartella e apre lì un workspace con la shell predefinita.
    OpenFolder,
    /// Avvia Claude Code nella cartella dell'utente.
    Claude,
    /// Avvia Codex nella cartella dell'utente.
    Codex,
    /// Avvia Antigravity nella cartella dell'utente.
    Antigravity,
    /// Avvia la shell predefinita nella cartella dell'utente.
    Terminal,
}

/// Pulsanti del riquadro, in ordine di disegno.
pub const BUTTONS: [(WelcomeAction, &str); 5] = [
    (WelcomeAction::OpenFolder, "Apri una cartella"),
    (WelcomeAction::Claude, "Avvia Claude Code"),
    (WelcomeAction::Codex, "Avvia Codex"),
    (WelcomeAction::Antigravity, "Avvia Antigravity"),
    (WelcomeAction::Terminal, "Apri un terminale"),
];

/// Riga delle scorciatoie essenziali: tasti letti dai keybinding attivi e descrizione.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShortcutLine {
    pub keys: String,
    pub text: &'static str,
    /// La riga è un link che apre il foglio di tutte le scorciatoie.
    pub opens_sheet: bool,
}

impl ShortcutLine {
    fn display(&self) -> String {
        format!("{} — {}", self.keys, crate::entity::i18n::tr(self.text))
    }
}

/// Le quattro righe essenziali dai keybinding attivi: quelle la cui azione non ha nessun tasto
/// non compaiono (per «dividi» bastano i tasti di una delle due azioni).
pub fn essential_lines(km: &Keymap) -> Vec<ShortcutLine> {
    let join = |actions: &[Action]| -> Option<String> {
        let keys: Vec<String> = actions.iter().filter_map(|a| km.shortcut(*a)).collect();
        (!keys.is_empty()).then(|| keys.join(" / "))
    };
    let rows: [(&[Action], &'static str, bool); 4] = [
        (&[Action::Launcher], "avvia un programma o un agente", false),
        (&[Action::SplitVertical, Action::SplitHorizontal], "dividi il pannello", false),
        (&[Action::Search], "cerca nel terminale", false),
        (&[Action::ShowShortcuts], "tutte le scorciatoie", true),
    ];
    rows.into_iter().filter_map(|(a, text, opens_sheet)| join(a).map(|keys| ShortcutLine { keys, text, opens_sheet })).collect()
}

/// Geometria del riquadro per l'area disponibile `bounds` (DIP).
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    pub rect: Rect,
    pub buttons: Vec<(Rect, WelcomeAction)>,
    pub show_shortcuts: bool,
    /// Y del titolo «Scorciatoie essenziali» e delle quattro righe.
    pub shortcuts_y: f32,
    /// Riga che apre il foglio delle scorciatoie, se è mostrata.
    pub link: Option<Rect>,
}

/// Riquadro disegnato, con il pulsante sotto il puntatore.
#[derive(Default)]
pub struct Welcome {
    hover: Option<WelcomeAction>,
    /// Pulsante a fuoco da tastiera.
    focus: Option<WelcomeAction>,
    agents: Agents,
    lines: Vec<ShortcutLine>,
}

impl Welcome {
    /// Imposta le righe delle scorciatoie. True se è cambiato qualcosa.
    pub fn set_shortcuts(&mut self, lines: Vec<ShortcutLine>) -> bool {
        if self.lines == lines {
            return false;
        }
        self.lines = lines;
        true
    }

    /// Il punto è sulla riga-link «tutte le scorciatoie».
    pub fn link_hit(&self, x: f32, y: f32, bounds: Rect) -> bool {
        self.layout(bounds).link.is_some_and(|r| r.contains(x, y))
    }

    /// Imposta quali agenti sono disponibili. True se è cambiato qualcosa.
    pub fn set_agents(&mut self, agents: Agents) -> bool {
        if self.agents == agents {
            return false;
        }
        self.agents = agents;
        if self.focus.is_some_and(|f| !self.visible().contains(&f)) {
            self.focus = None;
        }
        true
    }

    /// Pulsanti mostrati, in ordine: gli agenti solo se il comando c'è.
    pub fn visible(&self) -> Vec<WelcomeAction> {
        BUTTONS
            .iter()
            .map(|(a, _)| *a)
            .filter(|a| match a {
                WelcomeAction::Claude => self.agents.claude,
                WelcomeAction::Codex => self.agents.codex,
                WelcomeAction::Antigravity => self.agents.antigravity,
                _ => true,
            })
            .collect()
    }

    /// Pulsante a fuoco da tastiera.
    pub fn focused(&self) -> Option<WelcomeAction> {
        self.focus
    }

    /// Tastiera: frecce e Tab spostano il fuoco (Maiusc+Tab all'indietro), Invio e Spazio attivano
    /// il pulsante a fuoco, Esc toglie il fuoco. `None` se il tasto non è per questa schermata.
    pub fn key(&mut self, vk: u16, shift: bool) -> Option<WelcomeEvent> {
        use crate::entity::keys::{VK_DOWN, VK_ESCAPE, VK_LEFT, VK_RETURN, VK_RIGHT, VK_SPACE, VK_TAB, VK_UP};
        let vis = self.visible();
        let pos = self.focus.and_then(|f| vis.iter().position(|a| *a == f));
        let step = |forward: bool| -> Option<WelcomeAction> {
            let n = vis.len();
            let i = match (pos, forward) {
                (None, true) => 0,
                (None, false) => n.checked_sub(1)?,
                (Some(i), true) => (i + 1) % n,
                (Some(i), false) => (i + n - 1) % n,
            };
            vis.get(i).copied()
        };
        match vk {
            VK_RIGHT | VK_DOWN => self.focus = step(true),
            VK_LEFT | VK_UP => self.focus = step(false),
            VK_TAB => self.focus = step(!shift),
            VK_RETURN | VK_SPACE => return self.focus.map(WelcomeEvent::Run),
            VK_ESCAPE => {
                self.focus.take()?;
            }
            _ => return None,
        }
        Some(WelcomeEvent::None)
    }

    /// Rettangolo e posizioni dei pulsanti nell'area `bounds`: al centro, più largo possibile;
    /// i pulsanti vanno su una riga, due o una colonna secondo la larghezza; le scorciatoie ci
    /// stanno solo se il riquadro è abbastanza largo e alto.
    pub fn layout(&self, bounds: Rect) -> Layout {
        let vis = self.visible();
        let n = vis.len();
        // Con tutti gli agenti il riquadro si allarga per tenere i pulsanti su una riga.
        let one_row = n as f32 * BTN_MIN_W + (n as f32 - 1.0) * BTN_GAP + 2.0 * PAD;
        let box_w = W.max(one_row).min((bounds.w - 32.0).max(220.0));
        let inner_w = (box_w - 2.0 * PAD).max(0.0);
        let cols = if inner_w >= n as f32 * BTN_MIN_W + (n as f32 - 1.0) * BTN_GAP {
            n
        } else if inner_w >= 2.0 * BTN_MIN_W + BTN_GAP {
            2
        } else {
            1
        };
        let rows = n.div_ceil(cols);
        let btn_w = (inner_w - (cols as f32 - 1.0) * BTN_GAP) / cols as f32;
        let buttons_h = rows as f32 * BTN_H + (rows as f32 - 1.0) * BTN_GAP;
        let base_h = PAD + TITLE_H + TAGLINE_H + buttons_h + PAD;
        let with_shortcuts = base_h + SHORTCUTS_GAP + SHORTCUTS_HEAD_H + self.lines.len() as f32 * SHORTCUT_H;
        let show_shortcuts = !self.lines.is_empty() && box_w >= SHORTCUTS_MIN_W && bounds.h >= with_shortcuts + 16.0;
        let box_h = if show_shortcuts { with_shortcuts } else { base_h };
        let x = bounds.x + (bounds.w - box_w) / 2.0;
        let y = bounds.y + ((bounds.h - box_h) / 2.0).max(8.0);
        let rect = Rect::new(x, y, box_w, box_h);
        let mut buttons = Vec::with_capacity(n);
        let btn_y0 = y + PAD + TITLE_H + TAGLINE_H;
        for (i, action) in vis.iter().enumerate() {
            let row = i / cols;
            let col = i % cols;
            let bx = x + PAD + col as f32 * (btn_w + BTN_GAP);
            let by = btn_y0 + row as f32 * (BTN_H + BTN_GAP);
            buttons.push((Rect::new(bx, by, btn_w, BTN_H), *action));
        }
        let shortcuts_y = btn_y0 + buttons_h + SHORTCUTS_GAP;
        let link = show_shortcuts
            .then(|| self.lines.iter().position(|l| l.opens_sheet))
            .flatten()
            .map(|i| Rect::new(x + PAD, shortcuts_y + SHORTCUTS_HEAD_H + i as f32 * SHORTCUT_H, box_w - 2.0 * PAD, SHORTCUT_H));
        Layout { rect, buttons, show_shortcuts, shortcuts_y, link }
    }

    /// Pulsante sotto il punto (x, y), se c'è.
    pub fn hit(&self, x: f32, y: f32, bounds: Rect) -> Option<WelcomeAction> {
        self.layout(bounds).buttons.into_iter().find(|(r, _)| r.contains(x, y)).map(|(_, a)| a)
    }

    /// Il punto è dentro il riquadro.
    pub fn inside(&self, x: f32, y: f32, bounds: Rect) -> bool {
        self.layout(bounds).rect.contains(x, y)
    }

    /// Movimento del mouse: aggiorna il pulsante evidenziato. True se è cambiato qualcosa.
    pub fn mouse_move(&mut self, x: f32, y: f32, bounds: Rect) -> bool {
        let h = self.hit(x, y, bounds);
        if h != self.hover {
            self.hover = h;
            true
        } else {
            false
        }
    }

    /// Click: il pulsante scelto, se il punto è su uno di essi.
    pub fn click(&self, x: f32, y: f32, bounds: Rect) -> Option<WelcomeAction> {
        self.hit(x, y, bounds)
    }

    /// Cancella l'evidenziazione (es. all'uscita del mouse).
    pub fn leave(&mut self) -> bool {
        self.hover.take().is_some()
    }

    pub fn draw(&self, d: &mut Draw, t: &Theme, bounds: Rect) {
        if bounds.w <= 0.0 || bounds.h <= 0.0 {
            return;
        }
        let l = self.layout(bounds);
        let r = l.rect;
        // Scheda sopraelevata come le modali (raggio 8, ombra), ma senza velo: sta nell'area vuota.
        widgets::surface(d, t, r, style::Surface::Modal);

        // Titolo 14 DIP Semibold, pulsanti ed etichette dello stile dei pannelli (widgets.rs).
        d.ui_text_as("Spritzer", r.x + PAD, r.y + PAD, r.w - 2.0 * PAD, TITLE_H, hex(t.accent), style::FONT_TITLE, true);
        d.ui_text(
            "Terminali e agenti per i tuoi progetti",
            r.x + PAD,
            r.y + PAD + TITLE_H,
            r.w - 2.0 * PAD,
            TAGLINE_H,
            hex(crate::entity::style::secondary(t)),
        );

        for (br, action) in &l.buttons {
            let label = BUTTONS.iter().find(|(a, _)| a == action).map(|(_, s)| crate::entity::i18n::tr(s)).unwrap_or("");
            let over = self.hover == Some(*action);
            let focused = self.focus == Some(*action);
            widgets::draw_button(d, t, *br, label, widgets::Style::Normal, true, over, focused);
        }

        if l.show_shortcuts {
            let mut y = l.shortcuts_y;
            widgets::rule(d, t, r.x + PAD, y - 17.0, r.w - 2.0 * PAD, 1.0);
            widgets::section_label(d, "Scorciatoie essenziali", r.x + PAD, y, r.w - 2.0 * PAD, SHORTCUT_H, hex(crate::entity::style::secondary(t)));
            y += SHORTCUTS_HEAD_H;
            for line in &self.lines {
                let col = if line.opens_sheet { t.accent } else { t.fg };
                d.ui_text(&line.display(), r.x + PAD, y + 3.0, r.w - 2.0 * PAD, SHORTCUT_H, hex(col));
                y += SHORTCUT_H;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn both() -> Welcome {
        let mut w = Welcome::default();
        w.set_agents(Agents { claude: true, codex: true, antigravity: true });
        w.set_shortcuts(essential_lines(&Keymap::default()));
        w
    }

    fn labels() -> Vec<WelcomeAction> {
        BUTTONS.iter().map(|(a, _)| *a).collect()
    }

    /// Con l'inglese tutti i testi del riquadro hanno la traduzione (nessuna resta in italiano).
    #[test]
    fn all_texts_have_english() {
        use crate::entity::i18n::{Lang, t};
        let mut texts: Vec<&'static str> = BUTTONS.iter().map(|(_, s)| *s).collect();
        texts.extend(["Terminali e agenti per i tuoi progetti", "Scorciatoie essenziali"]);
        texts.extend(essential_lines(&Keymap::default()).iter().map(|l| l.text));
        for it in texts {
            assert_ne!(t(Lang::En, it), it, "manca la traduzione inglese di «{it}»");
        }
    }

    /// Finestra larga: riquadro centrato, cinque pulsanti in una riga e scorciatoie visibili.
    #[test]
    fn wide_window_has_buttons_and_shortcuts() {
        let b = Rect::new(0.0, 0.0, 1200.0, 800.0);
        let w = both();
        let l = w.layout(b);
        assert!(l.show_shortcuts);
        assert_eq!(l.buttons.len(), 5);
        assert_eq!(l.buttons.iter().map(|(_, a)| *a).collect::<Vec<_>>(), labels());
        assert!(l.buttons.iter().all(|(r, _)| r.y == l.buttons[0].0.y), "una riga");
        assert!(l.buttons.iter().all(|(r, _)| l.rect.contains(r.x + 2.0, r.y + 2.0)));
        assert!((l.rect.cx() - b.cx()).abs() < 0.01);
        assert!((l.rect.cy() - b.cy()).abs() < 0.01);
    }

    /// Finestra stretta: prima spariscono le scorciatoie; i pulsanti restano tutti e vanno a capo.
    #[test]
    fn narrow_window_hides_shortcuts_before_buttons() {
        let b = Rect::new(0.0, 0.0, 430.0, 800.0);
        let w = both();
        let l = w.layout(b);
        assert!(!l.show_shortcuts);
        assert_eq!(l.buttons.len(), 5);
        assert_eq!(l.buttons.iter().map(|(_, a)| *a).collect::<Vec<_>>(), labels());
        assert!(l.buttons.iter().any(|(r, _)| r.y > l.buttons[0].0.y), "pulsanti a capo");
        assert!(l.buttons.iter().all(|(r, _)| r.w > 80.0 && l.rect.contains(r.x + 2.0, r.y + 2.0)));
        // Molto stretta: una colonna, sempre tutti e cinque.
        let l = w.layout(Rect::new(0.0, 0.0, 250.0, 800.0));
        assert!(!l.show_shortcuts);
        assert_eq!(l.buttons.len(), 5);
        assert!(l.buttons.windows(2).all(|w| w[1].0.y > w[0].0.y), "una colonna");
    }

    /// Bassa: le scorciatoie spariscono, i pulsanti restano.
    #[test]
    fn short_window_hides_shortcuts() {
        let l = both().layout(Rect::new(0.0, 0.0, 1200.0, 220.0));
        assert!(!l.show_shortcuts);
        assert_eq!(l.buttons.len(), 5);
    }

    /// Hit-test: i clic fuori dal riquadro non fanno nulla; sui pulsanti restituiscono l'azione.
    #[test]
    fn hit_test_and_hover() {
        let b = Rect::new(0.0, 0.0, 1200.0, 800.0);
        let mut w = Welcome::default();
        let l = w.layout(b);
        assert_eq!(w.click(5.0, 5.0, b), None);
        assert!(!w.inside(5.0, 5.0, b));
        assert!(w.inside(l.rect.x + 2.0, l.rect.y + 2.0, b));
        for (r, a) in &l.buttons {
            assert_eq!(w.click(r.x + 2.0, r.y + 2.0, b), Some(*a));
        }
        let (r, a) = &l.buttons[1];
        assert!(w.mouse_move(r.x + 2.0, r.y + 2.0, b));
        assert_eq!(w.hover, Some(*a));
        assert!(!w.mouse_move(r.x + 2.0, r.y + 2.0, b));
        assert!(w.mouse_move(5.0, 5.0, b));
        assert_eq!(w.hover, None);
    }

    /// Senza agenti nel PATH restano «Apri una cartella» e «Apri un terminale».
    #[test]
    fn agent_buttons_only_when_available() {
        let mut w = Welcome::default();
        assert_eq!(w.visible(), vec![WelcomeAction::OpenFolder, WelcomeAction::Terminal]);
        assert_eq!(w.layout(Rect::new(0.0, 0.0, 1200.0, 800.0)).buttons.len(), 2);
        assert!(w.set_agents(Agents { claude: false, codex: true, antigravity: false }));
        assert!(!w.set_agents(Agents { claude: false, codex: true, antigravity: false }));
        assert_eq!(w.visible(), vec![WelcomeAction::OpenFolder, WelcomeAction::Codex, WelcomeAction::Terminal]);
        // Tre pulsanti, finestra stretta: nessuno si perde.
        let l = w.layout(Rect::new(0.0, 0.0, 430.0, 800.0));
        assert_eq!(l.buttons.len(), 3);
    }

    /// «Avvia Antigravity» compare solo se `agy` è stato trovato, fra Codex e il terminale.
    #[test]
    fn antigravity_button_only_when_found() {
        let mut w = Welcome::default();
        assert!(!w.visible().contains(&WelcomeAction::Antigravity));
        assert!(w.set_agents(Agents { claude: false, codex: false, antigravity: true }));
        assert_eq!(w.visible(), vec![WelcomeAction::OpenFolder, WelcomeAction::Antigravity, WelcomeAction::Terminal]);
        // Con quattro pulsanti la larghezza resta quella di sempre.
        w.set_agents(Agents { claude: true, codex: true, antigravity: false });
        let b = Rect::new(0.0, 0.0, 1200.0, 800.0);
        assert_eq!(w.layout(b).rect.w, W);
        assert!(both().layout(b).rect.w > W);
    }

    /// Frecce e Tab spostano il fuoco con giro completo; Invio attiva; Esc toglie il fuoco.
    #[test]
    fn keyboard_navigation() {
        use crate::entity::keys::{VK_DOWN, VK_ESCAPE, VK_LEFT, VK_RETURN, VK_RIGHT, VK_SPACE, VK_TAB, VK_UP};
        let mut w = both();
        assert_eq!(w.key(VK_RETURN, false), None, "senza fuoco Invio non e' gestito");
        assert_eq!(w.key(0x41, false), None);
        assert_eq!(w.key(VK_TAB, false), Some(WelcomeEvent::None));
        assert_eq!(w.focused(), Some(WelcomeAction::OpenFolder));
        w.key(VK_RIGHT, false);
        assert_eq!(w.focused(), Some(WelcomeAction::Claude));
        w.key(VK_DOWN, false);
        w.key(VK_TAB, false);
        w.key(VK_TAB, false);
        assert_eq!(w.focused(), Some(WelcomeAction::Terminal));
        w.key(VK_TAB, false);
        assert_eq!(w.focused(), Some(WelcomeAction::OpenFolder), "giro completo");
        w.key(VK_LEFT, false);
        assert_eq!(w.focused(), Some(WelcomeAction::Terminal));
        w.key(VK_TAB, true);
        w.key(VK_UP, false);
        w.key(VK_UP, false);
        assert_eq!(w.focused(), Some(WelcomeAction::Claude));
        assert_eq!(w.key(VK_RETURN, false), Some(WelcomeEvent::Run(WelcomeAction::Claude)));
        assert_eq!(w.key(VK_SPACE, false), Some(WelcomeEvent::Run(WelcomeAction::Claude)));
        assert_eq!(w.key(VK_ESCAPE, false), Some(WelcomeEvent::None));
        assert_eq!(w.focused(), None);
        assert_eq!(w.key(VK_ESCAPE, false), None);
        // Maiusc+Tab senza fuoco parte dall'ultimo.
        w.key(VK_TAB, true);
        assert_eq!(w.focused(), Some(WelcomeAction::Terminal));
    }

    /// Se l'agente a fuoco sparisce dall'elenco il fuoco si toglie.
    #[test]
    fn focus_dropped_when_agent_disappears() {
        let mut w = both();
        w.key(crate::entity::keys::VK_RIGHT, false);
        w.key(crate::entity::keys::VK_RIGHT, false);
        assert_eq!(w.focused(), Some(WelcomeAction::Claude));
        w.set_agents(Agents::default());
        assert_eq!(w.focused(), None);
    }

    fn keymap(prefix_bindings: &[(&str, &str)], bindings: &[(&str, &str)]) -> Keymap {
        let m = |v: &[(&str, &str)]| v.iter().map(|(k, a)| (k.to_string(), a.to_string())).collect::<std::collections::BTreeMap<_, _>>();
        let cfg = crate::entity::config::KeysConfig { prefix: None, prefix_bindings: m(prefix_bindings), bindings: m(bindings) };
        Keymap::from_config(&cfg).0
    }

    /// Con i tasti predefiniti le quattro righe ci sono, con i tasti attivi, e solo l'ultima apre il foglio.
    #[test]
    fn essential_lines_follow_default_keys() {
        let lines = essential_lines(&Keymap::default());
        assert_eq!(lines.len(), 4);
        assert_eq!(lines[0].keys, "Ctrl+B Spazio");
        assert!(lines[1].keys.contains("Ctrl+B %") && lines[1].keys.contains(" / "), "{}", lines[1].keys);
        assert_eq!(lines[2].keys, "Ctrl+Shift+F");
        assert_eq!(lines[3].keys, "F1", "il tasto diretto ha la precedenza sul prefisso");
        assert_eq!(lines.iter().filter(|l| l.opens_sheet).count(), 1);
        assert!(lines[3].opens_sheet);
    }

    /// Tasti cambiati: la riga mostra quelli nuovi; tasti tolti: la riga sparisce.
    #[test]
    fn essential_lines_follow_config() {
        let km = keymap(&[], &[("Ctrl+Shift+F", "none")]);
        let lines = essential_lines(&km);
        assert!(lines.iter().all(|l| l.text != "cerca nel terminale"), "{lines:?}");
        assert_eq!(lines.len(), 3);
        let km = keymap(&[("Space", "none"), ("g", "launcher")], &[("F1", "none"), ("Ctrl+Alt+K", "show-shortcuts")]);
        let lines = essential_lines(&km);
        assert!(lines[0].keys.contains("Ctrl+B g"), "{}", lines[0].keys);
        assert!(lines.iter().find(|l| l.opens_sheet).unwrap().keys.contains("Ctrl+Alt+K"));
        // Tolte tutte le azioni dividi: la riga sparisce.
        let km = keymap(&[("%", "none"), ("|", "none"), ("v", "none"), ("\"", "none"), ("-", "none"), ("h", "none")], &[]);
        assert!(essential_lines(&km).iter().all(|l| l.text != "dividi il pannello"));
    }

    /// Il link «tutte le scorciatoie» ha un rettangolo cliccabile solo se la riga c'è ed è mostrata.
    #[test]
    fn link_row_hit_test() {
        let b = Rect::new(0.0, 0.0, 1200.0, 800.0);
        let w = both();
        let r = w.layout(b).link.expect("link");
        assert!(w.link_hit(r.x + 3.0, r.y + 3.0, b));
        assert!(!w.link_hit(r.x + 3.0, r.y - 40.0, b));
        let mut none = both();
        none.set_shortcuts(vec![]);
        assert!(none.layout(b).link.is_none());
        assert!(!none.layout(b).show_shortcuts);
        // Finestra stretta: righe nascoste, nessun link.
        assert!(w.layout(Rect::new(0.0, 0.0, 430.0, 800.0)).link.is_none());
    }
}
