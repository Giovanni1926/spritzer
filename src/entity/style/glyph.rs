//! Icone dell'interfaccia (#102, docs/studi/STUDIO-ESTETICA.md sezione 6): codici di Segoe Fluent
//! Icons (gli stessi di Segoe MDL2 Assets, il ripiego su Windows 10), riquadro del glifo con la
//! scala delle icone e fondo comune dei pulsanti d'icona sotto il mouse e premuti.
//!
//! Le grandezze sono quelle di `style`: [`ICON_L`] 14 nei pulsanti della barra del titolo e dei
//! menu, [`ICON_M`] 12 nelle colonne, [`ICON_S`] 10 nelle intestazioni e nei controlli della
//! finestra, [`ICON_XS`] 8 nelle frecce dell'albero. I loghi colorati di agenti, programmi e tipi
//! di file restano disegnati a mano (`boundary/ui/icons.rs`).

use super::{ICON_L, ICON_M, ICON_S, ICON_XS, Tones};
use crate::entity::geom::Rect;
use crate::entity::theme::mix;

// ---------- Comandi della tabella dello studio ----------

/// Conversazione con un agente (tab di un pane).
pub const CHAT: char = '\u{E8BD}';
/// Impostazioni.
pub const SETTINGS: char = '\u{E713}';
/// Esplora file.
pub const FOLDER: char = '\u{E8B7}';
/// Strumenti (richieste API e fogli SQL).
pub const REPAIR: char = '\u{E90F}';
/// Consumo degli agenti.
pub const DIAGNOSTIC: char = '\u{E9D9}';
/// Nuovo terminale, nuovo workspace, aggiungi.
pub const ADD: char = '\u{E710}';
/// Menu dei terminali, elenchi a discesa.
pub const CHEVRON_DOWN: char = '\u{E70D}';
/// Freccia in su: il riquadro della frase fuori vista in cima al «Prima» (#240).
pub const CHEVRON_UP: char = '\u{E70E}';
/// Terminale (tab).
pub const COMMAND_PROMPT: char = '\u{E756}';
/// Chiudi (tab, pane, popup, modali).
pub const CANCEL: char = '\u{E711}';
/// Comprimi la colonna.
pub const CLOSE_PANE: char = '\u{E89F}';
/// Espandi la colonna.
pub const OPEN_PANE: char = '\u{E8A0}';
/// Freccia dell'albero e delle sezioni, chiusa.
pub const CHEVRON_RIGHT_SMALL: char = '\u{E970}';
/// Freccia dell'albero e delle sezioni, aperta.
pub const CHEVRON_DOWN_SMALL: char = '\u{E96E}';
/// Cerca.
pub const SEARCH: char = '\u{E721}';
/// Aggiorna (sessioni, git, schema).
pub const SYNC: char = '\u{E895}';
/// Nuova cartella.
pub const NEW_FOLDER: char = '\u{E8F4}';
/// Nuovo file.
pub const ADD_TO: char = '\u{ECC8}';
/// Fatto.
pub const CHECK_MARK: char = '\u{E73E}';
/// Allega un file.
pub const ATTACH: char = '\u{E723}';
/// Altro.
pub const MORE: char = '\u{E712}';
/// Controlli della finestra: riduci, ingrandisci, ripristina, chiudi.
pub const CHROME_MINIMIZE: char = '\u{E921}';
pub const CHROME_MAXIMIZE: char = '\u{E922}';
pub const CHROME_RESTORE: char = '\u{E923}';
pub const CHROME_CLOSE: char = '\u{E8BB}';
/// Manda in background.
pub const REMOVE: char = '\u{E738}';
/// Riavvia per le variabili (colore `warn`).
pub const REFRESH: char = '\u{E72C}';

// ---------- Menu contestuale del pane ----------

/// Affianca a destra.
pub const DOCK_LEFT: char = '\u{E90C}';
/// Affianca sotto.
pub const DOCK_BOTTOM: char = '\u{E90E}';
/// Dettaglio a destra (disposizione del pannello delle sessioni SQL).
pub const DOCK_RIGHT: char = '\u{E90D}';
/// Schermo intero.
pub const FULL_SCREEN: char = '\u{E740}';
/// Scambia.
pub const SWITCH: char = '\u{E8AB}';
/// Rinomina.
pub const RENAME: char = '\u{E8AC}';
/// Invia.
pub const SEND: char = '\u{E724}';
/// Mostra i terminali in background.
pub const VIEW_ALL: char = '\u{E8A9}';

// ---------- SQL ----------

/// Esegui (SQL), Tutto (SQL): stesso glifo del riproduci.
pub const RUN: char = PLAY;
/// Annulla l'operazione in corso (query SQL, richiesta REST/SOAP).
pub const STOP: char = '\u{E71A}';
/// Rollback (annulla la transazione).
pub const UNDO: char = '\u{E7A7}';
/// Schema e risorse del database.
pub const SCHEMA: char = '\u{E80A}';
/// Analisi delle sessioni SQL (stesso glifo del consumo, monitor con impulso).
pub const SESSIONS: char = DIAGNOSTIC;
/// Connessione SQL.
pub const CONNECTION: char = '\u{E71B}';
/// Esporta / salva le righe caricate.
pub const EXPORT: char = '\u{E896}';
/// Importa un WSDL.
pub const IMPORT: char = '\u{E8B5}';

// ---------- REST e SOAP ----------

/// Copia (risposta, errore, righe).
pub const COPY: char = '\u{E8C8}';
/// Salva la risposta.
pub const SAVE: char = '\u{E74E}';
/// Formatta il corpo della richiesta.
pub const FORMAT: char = '\u{E8E4}';
/// Vista «Modulo» (form della richiesta) e «Sorgente» (testo del file).
pub const MODULE: char = '\u{E8A1}';
pub const SOURCE: char = '\u{E943}';

// ---------- Altri comandi (stessa famiglia) ----------

/// Sottomenu e frecce orizzontali.
pub const CHEVRON_RIGHT: char = '\u{E76C}';
pub const CHEVRON_LEFT: char = '\u{E76B}';
/// Indietro.
pub const BACK: char = '\u{E72B}';
/// Occorrenza precedente / successiva, espandi / comprimi tutto.
pub const UP: char = '\u{E74A}';
pub const DOWN: char = '\u{E74B}';
/// Riprendi e metti in pausa (coda delle indicizzazioni).
pub const PLAY: char = '\u{E768}';
pub const PAUSE: char = '\u{E769}';
/// Stacca in una finestra / riattacca.
pub const OPEN_IN_WINDOW: char = '\u{E8A7}';
pub const BACK_TO_WINDOW: char = '\u{E73F}';
/// Errore (esito di una prova).
pub const ERROR: char = '\u{E783}';
/// Guida (?) e informazione.
pub const HELP: char = '\u{E897}';
pub const INFO: char = '\u{E946}';
/// Invio conferma (riga del popover `$env`).
pub const RETURN: char = '\u{E751}';
/// Timer (aggiornamento automatico spento).
pub const TIMER: char = '\u{E916}';
/// Mostra il file aperto nell'albero.
pub const REVEAL: char = '\u{E8B3}';
/// Categorie delle impostazioni e avvisi dell'anteprima Markdown.
pub const COLOR: char = '\u{E790}';
pub const FONT: char = '\u{E8D2}';
pub const EDIT: char = '\u{E70F}';
pub const VOLUME: char = '\u{E767}';
pub const LINK: char = '\u{E71B}';
pub const GLOBE: char = '\u{E774}';
pub const LOCK: char = '\u{E72E}';
pub const LIGHTBULB: char = '\u{E82F}';
pub const WARNING: char = '\u{E7BA}';
/// Passi di un agente in una conversazione: file letto, eliminazione, subagente, ragionamento.
pub const DOCUMENT: char = '\u{E8A5}';
pub const DELETE: char = '\u{E74D}';
pub const PEOPLE: char = '\u{E716}';
pub const THOUGHT: char = '\u{EA80}';

/// Freccia dell'albero e delle sezioni: `ChevronDownSmall` se aperta, `ChevronRightSmall` se no.
pub fn tree_arrow(open: bool) -> char {
    if open { CHEVRON_DOWN_SMALL } else { CHEVRON_RIGHT_SMALL }
}

/// Vero se `c` è un glifo d'icona (area privata di Unicode, dove stanno i codici di Segoe Fluent
/// Icons) e non un carattere da scrivere col font del testo.
pub fn is_icon(c: char) -> bool {
    ('\u{E000}'..='\u{F8FF}').contains(&c)
}

/// Grandezza di un'icona secondo dove sta.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Size {
    /// Barra del titolo e voci dei menu: 14.
    Title,
    /// Colonne: 12.
    Column,
    /// Intestazioni dei pane, chiusure, elenchi a discesa, controlli della finestra: 10.
    Header,
    /// Frecce dell'albero e delle sezioni: 8.
    Arrow,
}

impl Size {
    /// Lato del glifo in DIP a scala 100%.
    pub fn dip(self) -> f32 {
        match self {
            Self::Title => ICON_L,
            Self::Column => ICON_M,
            Self::Header => ICON_S,
            Self::Arrow => ICON_XS,
        }
    }
}

/// Riquadro quadrato del glifo grande `size` DIP alla scala delle icone `scale`, centrato nella
/// zona `r`. Lo spigolo cade su un DIP intero, così i tratti verticali e orizzontali dei glifi
/// restano netti; il centro resta quello di `r` entro mezzo DIP, a ogni scala. Le zone cliccabili
/// non cambiano: si sposta solo il disegno.
pub fn glyph_box(r: Rect, size: f32, scale: f32) -> Rect {
    let s = (size * scale).max(1.0);
    let x = (r.x + (r.w - s) / 2.0).round();
    let y = (r.y + (r.h - s) / 2.0).round();
    Rect::new(x, y, s, s)
}

/// Zona dove sta un pulsante d'icona: decide il tono del fondo sotto il mouse.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Zone {
    /// Barra del titolo, colonne, barre degli strumenti e di stato (`hoverChrome`).
    Chrome,
    /// Intestazioni dei pane, editor (`hoverPane`).
    Pane,
    /// Menu, popup, modali (`hoverRaised`).
    Raised,
}

/// Quota di `fg` aggiunta al tono hover quando il pulsante è premuto.
pub const PRESS_K: f32 = 0.07;

/// Fondo arrotondato (raggio `RADIUS_CONTROL`) di un pulsante d'icona nella zona `z`: il tono
/// hover della zona sotto il mouse, un po' più verso `fg` se il pulsante è premuto, nessun fondo
/// altrimenti. `fg` è il testo del tema.
pub fn button_fill(o: &Tones, fg: u32, z: Zone, hover: bool, pressed: bool) -> Option<u32> {
    if !hover {
        return None;
    }
    let base = match z {
        Zone::Chrome => o.hover_chrome,
        Zone::Pane => o.hover_pane,
        Zone::Raised => o.hover_raised,
    };
    Some(if pressed { mix(base, fg, PRESS_K) } else { base })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::style::tones;
    use crate::entity::theme::{THEMES, contrast};

    #[test]
    fn codes_of_the_study() {
        // Tabella della sezione 6 dello studio.
        let table = [
            (CHAT, 0xE8BD),
            (SETTINGS, 0xE713),
            (FOLDER, 0xE8B7),
            (REPAIR, 0xE90F),
            (DIAGNOSTIC, 0xE9D9),
            (ADD, 0xE710),
            (CHEVRON_DOWN, 0xE70D),
            (CHEVRON_UP, 0xE70E),
            (COMMAND_PROMPT, 0xE756),
            (CANCEL, 0xE711),
            (CLOSE_PANE, 0xE89F),
            (OPEN_PANE, 0xE8A0),
            (CHEVRON_RIGHT_SMALL, 0xE970),
            (CHEVRON_DOWN_SMALL, 0xE96E),
            (SEARCH, 0xE721),
            (SYNC, 0xE895),
            (NEW_FOLDER, 0xE8F4),
            (ADD_TO, 0xECC8),
            (CHECK_MARK, 0xE73E),
            (MORE, 0xE712),
            (CHROME_MINIMIZE, 0xE921),
            (CHROME_MAXIMIZE, 0xE922),
            (CHROME_RESTORE, 0xE923),
            (CHROME_CLOSE, 0xE8BB),
            (REMOVE, 0xE738),
            (REFRESH, 0xE72C),
            (DOCK_LEFT, 0xE90C),
            (DOCK_BOTTOM, 0xE90E),
            (FULL_SCREEN, 0xE740),
            (SWITCH, 0xE8AB),
            (RENAME, 0xE8AC),
            (SEND, 0xE724),
            // Estensione dello studio: comandi SQL.
            (RUN, 0xE768),
            (STOP, 0xE71A),
            (UNDO, 0xE7A7),
            (SCHEMA, 0xE80A),
            (SESSIONS, 0xE9D9),
            (CONNECTION, 0xE71B),
            (EXPORT, 0xE896),
            (IMPORT, 0xE8B5),
            // Estensione dello studio: Modulo REST/SOAP e viste.
            (COPY, 0xE8C8),
            (SAVE, 0xE74E),
            (FORMAT, 0xE8E4),
            (MODULE, 0xE8A1),
            (SOURCE, 0xE943),
            // Altri comandi e stati.
            (HELP, 0xE897),
            (INFO, 0xE946),
            (RETURN, 0xE751),
            (TIMER, 0xE916),
            (REVEAL, 0xE8B3),
            (CHEVRON_LEFT, 0xE76B),
            (UP, 0xE74A),
            (DOWN, 0xE74B),
            (PLAY, 0xE768),
            (PAUSE, 0xE769),
            (OPEN_IN_WINDOW, 0xE8A7),
            (BACK_TO_WINDOW, 0xE73F),
            (ERROR, 0xE783),
            (COLOR, 0xE790),
            (FONT, 0xE8D2),
            (EDIT, 0xE70F),
            (VOLUME, 0xE767),
            (LINK, 0xE71B),
            (GLOBE, 0xE774),
            (LOCK, 0xE72E),
            (LIGHTBULB, 0xE82F),
            (WARNING, 0xE7BA),
        ];
        for (c, code) in table {
            assert_eq!(c as u32, code);
            assert!(is_icon(c));
        }
        assert!(!is_icon('✕') && !is_icon('A'));
    }

    #[test]
    fn sizes_of_the_study() {
        assert_eq!([Size::Title, Size::Column, Size::Header, Size::Arrow].map(Size::dip), [14.0, 12.0, 10.0, 8.0]);
    }

    #[test]
    fn tree_arrows() {
        assert_eq!(tree_arrow(true), CHEVRON_DOWN_SMALL);
        assert_eq!(tree_arrow(false), CHEVRON_RIGHT_SMALL);
    }

    #[test]
    fn glyph_box_is_centred_in_the_zone() {
        // Pulsante dell'intestazione 20×18 con il glifo da 10: centrato, spigolo intero.
        let r = Rect::new(100.0, 40.0, 20.0, 18.0);
        assert_eq!(glyph_box(r, 10.0, 1.0), Rect::new(105.0, 44.0, 10.0, 10.0));
        // A ogni scala dell'impostazione (80-150%) il centro resta quello della zona entro
        // mezzo DIP e il lato cresce con la scala.
        for k in [0.8, 0.9, 1.0, 1.1, 1.2, 1.3, 1.4, 1.5] {
            for size in [8.0, 10.0, 12.0, 14.0] {
                for r in [r, Rect::new(3.5, 7.25, 24.0, 28.0), Rect::new(0.0, 0.0, 46.0, 36.0)] {
                    let b = glyph_box(r, size, k);
                    assert!((b.w - size * k).abs() < 1e-4 && b.w == b.h);
                    assert!((b.x + b.w / 2.0 - (r.x + r.w / 2.0)).abs() <= 0.5 + 1e-4, "{r:?} {size} {k}");
                    assert!((b.y + b.h / 2.0 - (r.y + r.h / 2.0)).abs() <= 0.5 + 1e-4, "{r:?} {size} {k}");
                    assert_eq!(b.x, b.x.round());
                    assert_eq!(b.y, b.y.round());
                }
            }
        }
        // Zona più piccola del glifo: il glifo resta centrato e sborda in modo simmetrico.
        let b = glyph_box(Rect::new(0.0, 0.0, 6.0, 6.0), 10.0, 1.0);
        assert_eq!(b, Rect::new(-2.0, -2.0, 10.0, 10.0));
    }

    #[test]
    fn button_fill_follows_zone_and_state() {
        for t in THEMES.iter() {
            let o = tones(t);
            assert_eq!(button_fill(&o, t.fg, Zone::Chrome, false, true), None);
            assert_eq!(button_fill(&o, t.fg, Zone::Chrome, true, false), Some(o.hover_chrome));
            assert_eq!(button_fill(&o, t.fg, Zone::Pane, true, false), Some(o.hover_pane));
            assert_eq!(button_fill(&o, t.fg, Zone::Raised, true, false), Some(o.hover_raised));
            // Premuto: più vicino a `fg` del solo hover, quindi distinguibile.
            for (z, under) in [(Zone::Chrome, o.hover_chrome), (Zone::Pane, o.hover_pane), (Zone::Raised, o.hover_raised)] {
                let p = button_fill(&o, t.fg, z, true, true).unwrap();
                assert!(contrast(p, t.fg) < contrast(under, t.fg), "{}: {z:?}", t.name);
            }
        }
    }
}
