//! Elenco a discesa da cui scegliere un valore: la voce in uso è spuntata, il dettaglio (il
//! fornitore di un modello) sta a destra e con più di [`SEARCH_FROM`] voci c'è la ricerca.
//!
//! È un [`Menu`], quindi tastiera, mouse, rotella e disegno sono quelli dei menu. Lo usano le
//! tendine sotto il campo (#249); serve anche a «Nuova conversazione» (#253) e al modulo degli
//! agenti del progetto (#260).

use crate::boundary::ui::menu::{Menu, MenuItem};
use crate::entity::style::glyph;

/// Con più voci di così l'elenco ha il campo di ricerca.
pub const SEARCH_FROM: usize = 10;

/// Voce dell'elenco.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Entry {
    pub label: String,
    /// Scritto a destra, in secondo piano.
    pub detail: String,
    pub current: bool,
}

/// Menu delle voci: la scelta restituisce l'indice più uno. `search` è il segnaposto della ricerca,
/// `empty` la riga (non sceglibile) che si vede senza voci.
pub fn menu(entries: &[Entry], search: &str, empty: &str) -> Menu {
    if entries.is_empty() {
        return Menu { items: vec![MenuItem::new(0, empty).disabled()] };
    }
    let mut items = Vec::with_capacity(entries.len() + 1);
    if entries.len() > SEARCH_FROM {
        items.push(MenuItem::search(search));
    }
    let checked = entries.iter().any(|e| e.current);
    items.extend(entries.iter().enumerate().map(|(i, e)| {
        // Nomi dichiarati dall'agente: non si traducono.
        let mut item = MenuItem::new(i as u32 + 1, "");
        item.label = e.label.clone();
        item.shortcut = e.detail.clone();
        if checked {
            item.glyph = Some(if e.current { glyph::CHECK_MARK } else { ' ' });
        }
        item
    }));
    Menu { items }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entries(n: usize, current: usize) -> Vec<Entry> {
        (0..n).map(|i| Entry { label: format!("m{i}"), detail: "forn".into(), current: i == current }).collect()
    }

    #[test]
    fn la_ricerca_solo_oltre_dieci_voci() {
        let m = menu(&entries(10, 0), "Cerca", "Vuoto");
        assert_eq!(m.items.len(), 10);
        let m = menu(&entries(11, 0), "Cerca", "Vuoto");
        assert_eq!((m.items.len(), m.items[0].label.as_str()), (12, "Cerca"));
    }

    #[test]
    fn id_spunta_e_dettaglio() {
        let m = menu(&entries(3, 1), "Cerca", "Vuoto");
        assert_eq!(m.items.iter().map(|i| i.id).collect::<Vec<_>>(), [1, 2, 3]);
        assert_eq!(m.items[1].glyph, Some(glyph::CHECK_MARK));
        assert_eq!(m.items[0].glyph, Some(' '));
        assert_eq!(m.items[0].shortcut, "forn");
        assert!(menu(&entries(2, 9), "", "").items.iter().all(|i| i.glyph.is_none()));
    }

    #[test]
    fn senza_voci_una_riga_spenta() {
        let m = menu(&[], "Cerca", "Vuoto");
        assert_eq!((m.items.len(), m.items[0].enabled, m.items[0].id), (1, false, 0));
    }
}
