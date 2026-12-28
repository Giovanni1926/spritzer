//! Ortografia nel campo della conversazione (#277): onde sulle parole sconosciute, doppie
//! maiuscole, spazio prima della punteggiatura e apostrofo errato, con gli stessi dizionari ed
//! esenzioni del «Prima» (`entity::prompt::spell`). I segni arrivano dopo una breve pausa; un
//! click su una parola con l'onda apre la scheda (`boundary/ui/chat/spell_card.rs`) con le forme
//! proposte, «Ignora» (nel workspace, `spell_ignored`) e «Aggiungi al dizionario» (in
//! `config.toml`, `spell_dictionary`).
//!
//! Il controllo usa la chiave `spell_check` di `config.toml`; il materiale incollato
//! ([`Composer::pasted`], #271) è esente.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use super::panes::PaneState;
use super::App;
use crate::boundary::system::spell::Speller;
use crate::boundary::ui::chat::composer::Composer;
use crate::boundary::ui::chat::spell_card::Hit;
use crate::control::input::Wake;
use crate::entity::chat::monk::{MarkStyle, TextMark};
use crate::entity::config::Config;
use crate::entity::i18n::{Lang, fill, lang};
use crate::entity::layout::PaneId;
use crate::entity::prompt::spell::{Lexicon, Note, Spell};

/// Timer della pausa prima del controllo ortografico.
pub(super) const SPELL_TIMER: usize = 0x4353;
/// Pausa breve dopo l'ultimo tasto: i segni non arrivano fra un tasto e l'altro.
const SPELL_DELAY_MS: u32 = 400;

/// Stato dell'ortografia dei campi delle conversazioni.
#[derive(Default)]
pub(super) struct ChatSpell {
    /// Dizionari in comune fra tutti i pane e con l'analisi della prosa (#275): un thread solo.
    pub(super) speller: Speller,
    /// Ciò che si è visto l'ultima volta in ogni pane.
    seen: HashMap<PaneId, Seen>,
    /// Pane con testo cambiato in attesa della pausa.
    dirty: HashSet<PaneId>,
    /// Segnalazioni dell'ultimo controllo, intervalli in byte nel testo del campo.
    notes: HashMap<PaneId, Vec<Note>>,
}

/// Tutto ciò da cui dipendono le segnalazioni di un campo: se cambia, si ricontrolla.
#[derive(PartialEq)]
struct Seen {
    text: String,
    pasted: Vec<Range<usize>>,
    epoch: u64,
    enabled: bool,
    dictionary: Vec<String>,
    ignored: Vec<String>,
}

fn seen(config: &Config, ignored: &[String], composer: &Composer) -> Seen {
    Seen {
        text: composer.text(),
        pasted: composer.pasted().to_vec(),
        epoch: composer.spell_epoch(),
        enabled: config.spell_check,
        dictionary: config.spell_dictionary.clone(),
        ignored: ignored.to_vec(),
    }
}

/// Segnalazioni del campo: i tratti incollati (#271) sono esenti.
fn field_notes(config: &Config, ignored: &[String], composer: &Composer, lexicon: &dyn Lexicon) -> Vec<Note> {
    notes_for(config, ignored, &composer.text(), composer.pasted(), lexicon)
}

/// Segnalazioni per `text` con la chiave `spell_check`, il dizionario personale e le parole
/// ignorate del workspace; `skip` sono gli intervalli da esentare (materiale incollato).
fn notes_for(config: &Config, ignored: &[String], text: &str, skip: &[Range<usize>], lexicon: &dyn Lexicon) -> Vec<Note> {
    if text.trim().is_empty() {
        return Vec::new();
    }
    let spell = Spell::new(
        Lang::from_id(&config.language),
        config.spell_check,
        config.spell_dictionary.iter().cloned(),
        ignored.iter().cloned(),
    );
    spell.check(text, skip, lexicon)
}

pub(super) fn utf16_at(text: &str, byte: usize) -> Option<u32> {
    (byte <= text.len() && text.is_char_boundary(byte)).then(|| text[..byte].encode_utf16().count() as u32)
}

/// Onde per le segnalazioni, dal tratto in byte del testo alle unità UTF-16 del campo.
fn marks_for(text: &str, notes: &[Note]) -> Vec<TextMark> {
    notes
        .iter()
        .filter_map(|n| {
            let start = utf16_at(text, n.start)?;
            let end = utf16_at(text, n.end)?;
            (start < end).then(|| TextMark::new(start, end, MarkStyle::Wave))
        })
        .collect()
}

/// Segnalazione il cui tratto contiene l'offset UTF-16 sotto il click.
fn note_at(text: &str, notes: &[Note], offset: u32) -> Option<Note> {
    notes.iter().find_map(|n| {
        let start = utf16_at(text, n.start)?;
        let end = utf16_at(text, n.end)?;
        (start <= offset && offset < end).then(|| n.clone())
    })
}

impl App {
    /// Da chiamare a ogni disposizione dei pane: riconosce i testi cambiati, chiude la scheda
    /// superata e arma la pausa prima del controllo. Il timer si resetta a ogni tasto.
    pub(super) fn chat_spell_sync(&mut self, shown: &[PaneId]) {
        let ignored: Vec<String> = self
            .tabs
            .get(self.active)
            .map(|t| t.settings.spell_ignored.iter().cloned().collect())
            .unwrap_or_default();
        let config = &self.config;
        let spell = &mut self.chat_spell;
        let panes = &mut self.panes;
        let mut arm = false;
        for &id in shown {
            let Some(chat) = panes.get_mut(&id).and_then(PaneState::chat_mut) else { continue };
            if chat.view.read_only {
                continue;
            }
            let now = seen(config, &ignored, &chat.view.composer);
            if spell.seen.get(&id) != Some(&now) {
                spell.seen.insert(id, now);
                spell.notes.remove(&id);
                chat.view.spell_card.close();
                spell.dirty.insert(id);
                arm = true;
            }
        }
        if arm && !self.chat_spell.dirty.is_empty() {
            self.win.set_timer(SPELL_TIMER, SPELL_DELAY_MS);
        }
    }

    /// Pausa finita: controlla i pane cambiati e posa i segni.
    pub(super) fn chat_spell_tick(&mut self) {
        self.win.kill_timer(SPELL_TIMER);
        let dirty: Vec<PaneId> = self.chat_spell.dirty.drain().collect();
        let mut changed = false;
        for id in dirty {
            if self.panes.get(&id).and_then(PaneState::chat).is_some() {
                self.chat_spell_refresh(id);
                changed = true;
            }
        }
        if changed {
            self.invalidate();
        }
    }

    /// Risposte dei dizionari arrivate: si rifà il controllo dei pane che non stanno aspettando
    /// la pausa; quelli in scrittura lo rifaranno al timer.
    pub(super) fn chat_spell_arrived(&mut self) {
        if !self.chat_spell.speller.take_news() {
            return;
        }
        self.chat_prose_words_arrived();
        let ids: Vec<PaneId> = self
            .chat_spell
            .seen
            .keys()
            .copied()
            .filter(|id| !self.chat_spell.dirty.contains(id))
            .collect();
        let mut changed = false;
        for id in ids {
            let has_text = self
                .panes
                .get(&id)
                .and_then(PaneState::chat)
                .is_some_and(|c| !c.view.read_only && !c.view.composer.text().trim().is_empty());
            if has_text {
                self.chat_spell_refresh(id);
                changed = true;
            }
        }
        if changed {
            self.invalidate();
        }
    }

    fn chat_spell_refresh(&mut self, id: PaneId) {
        let Some(chat) = self.panes.get(&id).and_then(PaneState::chat) else { return };
        if chat.view.read_only {
            return;
        }
        let ignored: Vec<String> = self
            .tabs
            .get(self.active)
            .map(|t| t.settings.spell_ignored.iter().cloned().collect())
            .unwrap_or_default();
        let composer = &chat.view.composer;
        let notes = field_notes(&self.config, &ignored, composer, &self.chat_spell.speller);
        let marks = marks_for(&composer.text(), &notes);
        let now = seen(&self.config, &ignored, composer);
        let waker = self.win.waker();
        self.chat_spell.speller.flush(move || waker.wake(Wake::Spelling));
        self.chat_spell.seen.insert(id, now);
        self.chat_spell.notes.insert(id, notes);
        if let Some(chat) = self.panes.get_mut(&id).and_then(PaneState::chat_mut) {
            chat.view.composer.set_spell_marks(marks);
        }
    }

    fn chat_spell_refresh_now(&mut self, id: PaneId) {
        self.chat_spell.dirty.remove(&id);
        self.chat_spell_refresh(id);
        self.invalidate();
    }

    /// Un click sul testo del campo che cade su una segnalazione ortografica: apre la scheda e
    /// restituisce `true`.
    pub(super) fn chat_spell_click(&mut self, id: PaneId, x: f32, y: f32) -> bool {
        let Some(chat) = self.panes.get(&id).and_then(PaneState::chat) else { return false };
        if chat.view.read_only {
            return false;
        }
        let Some(offset) = chat.view.composer.offset_at(x, y) else { return false };
        let text = chat.view.composer.text();
        let notes = self.chat_spell.notes.get(&id).map(Vec::as_slice).unwrap_or(&[]);
        let Some(note) = note_at(&text, notes, offset) else { return false };
        let Some(chat) = self.panes.get_mut(&id).and_then(PaneState::chat_mut) else { return false };
        chat.view.spell_card.open(&note.text, note.range(), note.suggestions);
        true
    }

    /// Un click dentro la scheda dell'ortografia: sostituisce, ignora o aggiunge al dizionario.
    pub(super) fn chat_spell_card_hit(&mut self, id: PaneId, hit: Hit) {
        match hit {
            Hit::Panel => {}
            Hit::Suggestion(k) => {
                let Some((range, replacement)) = self.panes.get(&id).and_then(PaneState::chat).and_then(|c| {
                    let card = &c.view.spell_card;
                    Some((card.range()?, card.suggestion(k)?.to_string()))
                }) else {
                    return;
                };
                let changed = self.panes.get_mut(&id).and_then(PaneState::chat_mut).is_some_and(|c| {
                    let ok = c.view.composer.replace_bytes(range, &replacement);
                    if ok {
                        c.view.spell_card.close();
                    }
                    ok
                });
                if changed {
                    self.chat_spell_refresh_now(id);
                }
            }
            Hit::Ignore => {
                let Some(word) = self.panes.get(&id).and_then(PaneState::chat).and_then(|c| c.view.spell_card.word().map(str::to_string)) else {
                    return;
                };
                if let Some(chat) = self.panes.get_mut(&id).and_then(PaneState::chat_mut) {
                    chat.view.spell_card.close();
                }
                self.chat_spell_ignore(id, &word);
            }
            Hit::AddDictionary => {
                let Some(word) = self.panes.get(&id).and_then(PaneState::chat).and_then(|c| c.view.spell_card.word().map(str::to_string)) else {
                    return;
                };
                if let Some(chat) = self.panes.get_mut(&id).and_then(PaneState::chat_mut) {
                    chat.view.spell_card.close();
                }
                self.chat_spell_add(id, &word);
            }
        }
    }

    /// «Ignora» su una parola: vale solo in questo workspace (`spell_ignored` in `layout.json`).
    fn chat_spell_ignore(&mut self, id: PaneId, word: &str) {
        let Some(t) = self.tabs.get_mut(self.active) else { return };
        let mut spell = Spell::new(lang(), true, self.config.spell_dictionary.iter().cloned(), Vec::new());
        if !spell.ignore(word, &mut t.settings) {
            return;
        }
        self.save();
        self.status_msg = fill("Parola «{}» ignorata in questo workspace", &[word]);
        self.chat_spell_refresh_now(id);
    }

    /// «Aggiungi al dizionario»: la parola va nel dizionario personale (`spell_dictionary` in
    /// `config.toml`) e vale per tutti i workspace.
    fn chat_spell_add(&mut self, id: PaneId, word: &str) {
        let dictionary = self.config.spell_dictionary.clone();
        let Some(t) = self.tabs.get_mut(self.active) else { return };
        let mut spell = Spell::new(lang(), true, dictionary, t.settings.spell_ignored.iter().cloned());
        if !spell.add_to_dictionary(word, &mut self.config, &mut t.settings) {
            return;
        }
        let saved = self.config.save();
        self.save();
        self.status_msg = match saved {
            Ok(()) => fill("Parola «{}» aggiunta al dizionario", &[word]),
            Err(e) => fill("salvataggio di config.toml: {}", &[&e.to_string()]),
        };
        self.chat_spell_refresh_now(id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::prompt::spell;
    use crate::entity::prompt::spell::fake::Words;

    fn words() -> Words {
        Words::new(&["carrello", "carrelli"], &["basket"])
    }

    fn ignored() -> Vec<String> {
        Vec::new()
    }

    #[test]
    fn spell_check_only_and_same_rules_as_the_prima() {
        let config = Config::default();
        let text = "Città: caza e perche' PARola l' acqua , help";
        let found = notes_for(&config, &ignored(), text, &[], &words());
        let kinds: Vec<_> = found.iter().map(|n| n.kind).collect();
        for kind in [
            spell::NoteKind::UnknownWord,
            spell::NoteKind::DoubleCapital,
            spell::NoteKind::SpaceBeforePunctuation,
            spell::NoteKind::Apostrophe,
        ] {
            assert!(kinds.contains(&kind), "manca {kind:?}: {found:?}");
        }
        // Chiave `spell_check`, non `prompt_spell_check`.
        let off = Config { spell_check: false, prompt_spell_check: true, ..Default::default() };
        assert!(notes_for(&off, &ignored(), "caza , perche'", &[], &words()).is_empty());
        let old_key_only = Config { spell_check: true, prompt_spell_check: false, ..Default::default() };
        assert!(!notes_for(&old_key_only, &ignored(), "caza", &[], &words()).is_empty());
    }

    #[test]
    fn english_sentence_workspace_ignored_dictionary_and_exemptions() {
        let config = Config { language: "en".into(), ..Default::default() };
        let found = notes_for(&config, &ignored(), "hello wrod", &[], &words());
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].text, "wrod");
        assert!(found[0].suggestions.iter().any(|s| s == "word"));
        let ws = vec!["qwzx".to_string()];
        assert!(notes_for(&Config::default(), &ws, "qwzx", &[], &words()).is_empty());
        let custom = Config { spell_dictionary: vec!["qwerty".into()], ..Default::default() };
        assert!(notes_for(&custom, &ignored(), "qwerty", &[], &words()).is_empty());
        let text = "vedi `qwzx , perche'` e src/entity/prompt/spell.rs e @qwerty.ts";
        assert!(notes_for(&Config::default(), &ignored(), text, &[], &words()).is_empty());
    }

    #[test]
    fn pasted_intervals_are_exempt() {
        let text = "Il carello non va\n{\"mesage\": 1}";
        let pasted = 18..text.len();
        let found = notes_for(&Config::default(), &ignored(), text, std::slice::from_ref(&pasted), &words());
        assert_eq!(found.iter().map(|n| n.text.as_str()).collect::<Vec<_>>(), ["carello"]);
    }

    #[test]
    fn text_pasted_in_the_field_is_exempt_until_rewritten_by_hand() {
        let config = Config::default();
        let found = |c: &Composer| field_notes(&config, &ignored(), c, &words()).iter().map(|n| n.text.clone()).collect::<Vec<_>>();
        let mut c = Composer::default();
        c.insert("è il carello\n");
        c.insert_pasted("mesage è caza , così");
        assert_eq!(found(&c), ["carello"], "le unità sono byte anche con gli accenti");
        let before = seen(&config, &ignored(), &c);
        // Riscritto a mano: il tratto non conta più e le segnalazioni tornano.
        c.backspace(false);
        assert!(c.pasted().is_empty());
        assert!(found(&c).iter().any(|w| w == "mesage"));
        assert!(before != seen(&config, &ignored(), &c));
        // Incollare sopra lo stesso testo non lo cambia, ma cambia i tratti: si ricontrolla.
        let mut c = Composer::default();
        c.insert("caza");
        let typed = seen(&config, &ignored(), &c);
        c.select_all();
        c.insert_pasted("caza");
        assert!(found(&c).is_empty());
        assert!(typed != seen(&config, &ignored(), &c));
    }

    #[test]
    fn marks_and_click_use_utf16_offsets() {
        let text = "è già caza";
        let notes = notes_for(&Config::default(), &ignored(), text, &[], &words());
        assert_eq!(notes.len(), 1);
        let marks = marks_for(text, &notes);
        assert_eq!(marks.len(), 1);
        let (start, end) = (marks[0].start, marks[0].end);
        let expected_start = text[..notes[0].start].encode_utf16().count() as u32;
        assert_eq!(start, expected_start);
        assert_eq!(end - start, "caza".encode_utf16().count() as u32);
        let hit = note_at(text, &notes, start + 1).expect("click sulla parola");
        assert_eq!(hit.text, "caza");
        assert!(note_at(text, &notes, end).is_none(), "dopo la parola niente");
    }
}
