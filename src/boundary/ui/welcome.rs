//! Schermata di primo avvio: quando non c'è nessun workspace, al centro della finestra un riquadro
//! con nome, una riga su cosa fa Spritzer, i pulsanti per aprire una cartella, avviare Claude Code
//! o Codex o aprire un terminale, e quattro scorciatoie essenziali. Disegno e hit-test sul modello
//! del launcher (`launcher.rs`): con la finestra stretta le scorciatoie si nascondono prima dei
//! pulsanti.

use crate::boundary::platform::gfx::{Draw, hex};
use crate::entity::geom::Rect;
use crate::entity::theme::Theme;

const W: f32 = 580.0;
const PAD: f32 = 28.0;
const TITLE_H: f32 = 34.0;
const TAGLINE_H: f32 = 34.0;
const BTN_H: f32 = 34.0;
const BTN_GAP: f32 = 8.0;
const BTN_MIN_W: f32 = 118.0;
const SHORTCUT_H: f32 = 22.0;
const SHORTCUTS_GAP: f32 = 14.0;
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
    /// Avvia la shell predefinita nella cartella dell'utente.
    Terminal,
}

/// Pulsanti del riquadro, in ordine di disegno.
pub const BUTTONS: [(WelcomeAction, &str); 4] = [
    (WelcomeAction::OpenFolder, "Apri una cartella"),
    (WelcomeAction::Claude, "Avvia Claude Code"),
    (WelcomeAction::Codex, "Avvia Codex"),
    (WelcomeAction::Terminal, "Apri un terminale"),
];

/// Quattro scorciatoie essenziali (per ora testo statico; diventeranno lette dai keybinding).
pub const SHORTCUTS: [&str; 4] = [
    "Ctrl+B Spazio — avvia un programma o un agente",
    "Ctrl+B % / \" — dividi il pannello",
    "Ctrl+Shift+F — cerca nel terminale",
    "Ctrl+B ? — tutte le scorciatoie",
];

/// Geometria del riquadro per l'area disponibile `bounds` (DIP).
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    pub rect: Rect,
    pub buttons: Vec<(Rect, WelcomeAction)>,
    pub show_shortcuts: bool,
    /// Y del titolo «Scorciatoie essenziali» e delle quattro righe.
    pub shortcuts_y: f32,
}

/// Riquadro disegnato, con il pulsante sotto il puntatore.
#[derive(Default)]
pub struct Welcome {
    hover: Option<WelcomeAction>,
    /// Pulsante a fuoco da tastiera.
    focus: Option<WelcomeAction>,
    agents: Agents,
}

impl Welcome {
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
        let box_w = W.min((bounds.w - 32.0).max(220.0));
        let inner_w = (box_w - 2.0 * PAD).max(0.0);
        let vis = self.visible();
        let n = vis.len();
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
        let with_shortcuts = base_h + SHORTCUTS_GAP + 22.0 + SHORTCUTS.len() as f32 * SHORTCUT_H;
        let show_shortcuts = box_w >= SHORTCUTS_MIN_W && bounds.h >= with_shortcuts + 16.0;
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
        Layout { rect, buttons, show_shortcuts, shortcuts_y }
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
        super::drop_shadow(d, r, 4.0);
        d.fill(r.x, r.y, r.w, r.h, hex(t.mantle));
        d.outline(r.x, r.y, r.w, r.h, hex(t.surface), 1.0);

        d.ui_text("Spritzer", r.x + PAD, r.y + PAD, r.w - 2.0 * PAD, TITLE_H, hex(t.accent));
        d.ui_text(
            "Terminali e agenti per i tuoi progetti",
            r.x + PAD,
            r.y + PAD + TITLE_H,
            r.w - 2.0 * PAD,
            TAGLINE_H,
            hex(t.muted),
        );

        for (br, action) in &l.buttons {
            let label = BUTTONS.iter().find(|(a, _)| a == action).map(|(_, s)| *s).unwrap_or("");
            let over = self.hover == Some(*action);
            let focused = self.focus == Some(*action);
            d.fill(br.x, br.y, br.w, br.h, hex(if over { t.accent } else { t.surface }));
            d.outline(br.x, br.y, br.w, br.h, hex(if over { t.accent } else { t.surface }), 1.0);
            if focused {
                d.outline(br.x, br.y, br.w, br.h, hex(t.accent), 2.0);
            }
            let fg = hex(if over { t.base } else { t.fg });
            let tw = d.r.ui_text_width(label).min(br.w - 8.0);
            d.ui_text(label, br.x + (br.w - tw) / 2.0, br.y + 7.0, tw + 4.0, br.h, fg);
        }

        if l.show_shortcuts {
            let mut y = l.shortcuts_y;
            d.fill(r.x + PAD, y - 6.0, r.w - 2.0 * PAD, 1.0, hex(t.surface));
            d.ui_text("Scorciatoie essenziali", r.x + PAD, y + 2.0, r.w - 2.0 * PAD, SHORTCUT_H, hex(t.muted));
            y += 22.0;
            for line in SHORTCUTS {
                d.ui_text(line, r.x + PAD, y + 2.0, r.w - 2.0 * PAD, SHORTCUT_H, hex(t.fg));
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
        w.set_agents(Agents { claude: true, codex: true });
        w
    }

    fn labels() -> Vec<WelcomeAction> {
        BUTTONS.iter().map(|(a, _)| *a).collect()
    }

    /// Finestra larga: riquadro centrato, quattro pulsanti in una riga e scorciatoie visibili.
    #[test]
    fn wide_window_has_buttons_and_shortcuts() {
        let b = Rect::new(0.0, 0.0, 1200.0, 800.0);
        let w = both();
        let l = w.layout(b);
        assert!(l.show_shortcuts);
        assert_eq!(l.buttons.len(), 4);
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
        assert_eq!(l.buttons.len(), 4);
        assert_eq!(l.buttons.iter().map(|(_, a)| *a).collect::<Vec<_>>(), labels());
        assert!(l.buttons.iter().any(|(r, _)| r.y > l.buttons[0].0.y), "pulsanti a capo");
        assert!(l.buttons.iter().all(|(r, _)| r.w > 80.0 && l.rect.contains(r.x + 2.0, r.y + 2.0)));
        // Molto stretta: una colonna, sempre tutti e quattro.
        let l = w.layout(Rect::new(0.0, 0.0, 250.0, 800.0));
        assert!(!l.show_shortcuts);
        assert_eq!(l.buttons.len(), 4);
        assert!(l.buttons.windows(2).all(|w| w[1].0.y > w[0].0.y), "una colonna");
    }

    /// Bassa: le scorciatoie spariscono, i pulsanti restano.
    #[test]
    fn short_window_hides_shortcuts() {
        let l = both().layout(Rect::new(0.0, 0.0, 1200.0, 220.0));
        assert!(!l.show_shortcuts);
        assert_eq!(l.buttons.len(), 4);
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
        assert!(w.set_agents(Agents { claude: false, codex: true }));
        assert!(!w.set_agents(Agents { claude: false, codex: true }));
        assert_eq!(w.visible(), vec![WelcomeAction::OpenFolder, WelcomeAction::Codex, WelcomeAction::Terminal]);
        // Tre pulsanti, finestra stretta: nessuno si perde.
        let l = w.layout(Rect::new(0.0, 0.0, 430.0, 800.0));
        assert_eq!(l.buttons.len(), 3);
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
        assert_eq!(w.focused(), Some(WelcomeAction::Terminal));
        w.key(VK_TAB, false);
        assert_eq!(w.focused(), Some(WelcomeAction::OpenFolder), "giro completo");
        w.key(VK_LEFT, false);
        assert_eq!(w.focused(), Some(WelcomeAction::Terminal));
        w.key(VK_TAB, true);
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
}
