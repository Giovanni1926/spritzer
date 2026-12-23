//! Template del Prompt Cleaner richiamati per nome nel «Prima» (#221).
//!
//! Lo stato (template aperti e apertura annullabile) sta nella vista; qui ci sono anche le
//! regole pure per capire quando l'ultima riga contiene solo l'inizio di un nome, il testo
//! risultante dall'apertura (con l'eventuale riga fissa di `studio`) e il ritorno indietro di un
//! solo `Ctrl+Z`. Il disegno dell'elenco resta nel completamento (`sql_complete.rs`).

use super::super::editor::Editor;
use super::{byte_line_col, line_starts};
use crate::entity::i18n::Lang;
use crate::entity::prompt::draft::DraftTemplates;
use crate::entity::prompt::templates::{self, SearchHit, Template, TemplateState};
use crate::entity::text::buffer::Pos;

/// Testo grigio mostrato nel «Prima» vuoto.
pub(in crate::boundary::ui::explorer) const PLACEHOLDER: &str = "Scrivi la richiesta, oppure «template» per la lista";

/// Testo grigio del «Prima» vuoto: c'è solo con i template accesi (#225).
#[allow(dead_code)]
pub(in crate::boundary::ui::explorer) fn placeholder(e: &Editor) -> Option<&'static str> {
    e.prompt.as_deref().filter(|p| p.settings.templates_enabled()).map(|_| PLACEHOLDER)
}

/// Stato dei template di un prompt e delle aperture ancora annullabili con `Ctrl+Z`.
#[derive(Clone, Debug, Default)]
pub(in crate::boundary::ui::explorer) struct TemplateTip {
    state: TemplateState,
    /// Aperture in ordine: l'ultima è quella che un `Ctrl+Z` può togliere.
    undo: Vec<UndoOpen>,
    /// Sezione mancante evidenziata (indice fra quelle mancanti; 0 = la prima).
    selected: usize,
}

#[derive(Clone, Debug)]
struct UndoOpen {
    template_id: &'static str,
    was_used: bool,
    was_open: bool,
    before: String,
    after: String,
}

impl TemplateTip {
    /// Azzera lo stato (nuovo testo, finestra riaperta da bozza o file, invio, «Scarta bozza»,
    /// template spenti).
    pub(in crate::boundary::ui::explorer) fn clear(&mut self) {
        self.state.clear();
        self.undo.clear();
        self.selected = 0;
    }

    /// Template aperti, in ordine di apertura.
    #[allow(dead_code)]
    pub(in crate::boundary::ui::explorer) fn open_ids(&self) -> Vec<&'static str> {
        self.state.open_ids()
    }

    /// Template usati, in ordine di primo uso (usato dalla bozza in #222).
    #[allow(dead_code)]
    pub(in crate::boundary::ui::explorer) fn used_ids(&self) -> Vec<&'static str> {
        self.state.used_ids()
    }

    /// Template aperti, in ordine di apertura.
    pub(in crate::boundary::ui::explorer) fn open(&self) -> &[&'static Template] {
        self.state.open()
    }

    pub(in crate::boundary::ui::explorer) fn missing_sections(
        &self,
        text: &str,
    ) -> Vec<&'static crate::entity::prompt::templates::Section> {
        self.state.missing_sections(text)
    }

    /// Il prompt corrente ha usato almeno un template (aperto o chiuso con `Esc`).
    pub(in crate::boundary::ui::explorer) fn is_used(&self) -> bool {
        !self.state.is_empty()
    }

    /// Chiude i template aperti lasciandoli fra gli usati (`Esc`): il testo resta.
    pub(in crate::boundary::ui::explorer) fn close_all(&mut self) {
        self.state.close_all();
        self.selected = 0;
    }

    #[allow(dead_code)]
    pub(in crate::boundary::ui::explorer) fn selected(&self) -> usize {
        self.selected
    }

    pub(in crate::boundary::ui::explorer) fn set_selected(&mut self, selected: usize) {
        self.selected = selected;
    }

    pub(in crate::boundary::ui::explorer) fn selected_in(&self, len: usize) -> usize {
        if len == 0 { 0 } else { self.selected.min(len - 1) }
    }

    /// Template da salvare nella bozza: id usati in ordine e se sono ancora tutti aperti.
    pub(in crate::boundary::ui::explorer) fn draft(&self) -> DraftTemplates {
        let used = self.state.used_ids().into_iter().map(str::to_string).collect::<Vec<_>>();
        let open = !used.is_empty() && self.state.open().len() == self.state.used().len();
        DraftTemplates::new(used, open)
    }

    /// Ricostruisce lo stato dalla bozza: id sconosciuti ignorati, doppioni tolti.
    pub(super) fn restore(&mut self, used: &[String], open: bool) {
        let ids = used.iter().map(String::as_str).collect::<Vec<_>>();
        self.state = TemplateState::restore(&ids, open);
        self.undo.clear();
        self.selected = 0;
    }

    /// Registra l'apertura di `template` che ha portato il testo da `before` ad `after`.
    pub(super) fn record_open(&mut self, template: &'static Template, before: String, after: String) {
        self.selected = 0;
        let was_used = self.state.used().iter().any(|t| t.id == template.id);
        let was_open = self.state.open().iter().any(|t| t.id == template.id);
        self.state.open_template(template);
        if before != after {
            self.undo.push(UndoOpen {
                template_id: template.id,
                was_used,
                was_open,
                before,
                after,
            });
        }
    }

    /// Dopo un annulla/ripeti: se il testo torna a quello di prima di un'apertura, quella sola
    /// apertura si chiude (e il template, se non era già usato, esce anche dai usati).
    pub(super) fn on_history(&mut self, before_undo: &str, after_undo: &str) {
        let Some(top) = self.undo.last() else { return };
        if after_undo != top.before || before_undo != top.after {
            return;
        }
        let rec = self.undo.pop().expect("controllato sopra");
        if rec.was_open {
            return;
        }
        if let Some(t) = templates::by_id(rec.template_id) {
            self.state.undo_open(t, rec.was_used);
        }
    }
}

/// Esito della ricerca dei template per il testo corrente del «Prima».
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::boundary::ui::explorer) struct Match {
    pub line: usize,
    /// Colonna (byte) dove comincia il nome digitato.
    pub start: usize,
    pub prefix: String,
    pub hits: Vec<SearchHit>,
    pub at_end: bool,
}

/// I template da proporre se l'ultima riga del «Prima» contiene solo l'inizio di un nome e il
/// cursore è in fondo. Non vale dentro una frase, con una selezione, nel materiale incollato o
/// in un file di istruzioni aperto.
pub(in crate::boundary::ui::explorer) fn completion(e: &Editor) -> Option<Match> {
    if !e.editing() || e.buf.has_sel() {
        return None;
    }
    let prompt = e.prompt.as_deref()?;
    if !prompt.settings.templates_enabled() {
        return None;
    }
    if prompt.file.as_ref().is_some_and(|f| f.instructions) {
        return None;
    }
    let c = e.buf.cursor;
    if c.line + 1 != e.buf.lines.len() {
        return None;
    }
    let line = e.buf.lines.get(c.line)?;
    if c.col != line.len() {
        return None;
    }
    let trimmed = line.trim();
    if trimmed.chars().count() < 2 {
        return None;
    }
    let hits = templates::search(trimmed);
    if hits.is_empty() {
        return None;
    }
    let start = line.len() - line.trim_start().len();
    let end = start + trimmed.len();
    let before: usize = e.buf.lines[..c.line].iter().map(|l| l.len() + 1).sum();
    let range = (before + start)..(before + end);
    if prompt.pasted().iter().any(|r| r.start < range.end && range.start < r.end) {
        return None;
    }
    Some(Match {
        line: c.line,
        start,
        prefix: trimmed.to_string(),
        hits,
        at_end: true,
    })
}

/// Testo dopo l'apertura di `template` e posizione (byte) del cursore: toglie solo il nome
/// digitato sull'ultima riga, lasciando intatto il resto; `studio` aggiunge la sua riga fissa
/// (se non c'è già) e riporta il cursore sulla richiesta, sopra di lei.
pub(super) fn open_text(text: &str, template: &'static Template, lang: Lang) -> (String, usize) {
    let last_start = text.rfind('\n').map_or(0, |i| i + 1);
    let last = &text[last_start..];
    let lead = last.len() - last.trim_start().len();
    let mut base = String::with_capacity(last_start + lead);
    base.push_str(&text[..last_start]);
    base.push_str(&last[..lead]);
    let base = base.trim_end().to_string();
    if let Some(line) = template.fixed_line(lang) {
        let already = base.lines().any(|l| l == line) || text.lines().any(|l| l == line);
        if !already {
            if base.is_empty() {
                return (format!("\n{line}"), 0);
            }
            let cursor = base.len();
            return (format!("{base}\n\n{line}"), cursor);
        }
    }
    let cursor = base.len();
    (base, cursor)
}

/// Apre `template` nel «Prima» dell'editor `e`: modifica in un solo passo di annulla, sposta il
/// cursore sulla richiesta e aggiorna lo stato dei template aperti.
pub(in crate::boundary::ui::explorer) fn open_in_editor(e: &mut Editor, template: &'static Template) -> bool {
    if e.prompt.is_none() {
        return false;
    }
    let lang = crate::entity::i18n::lang();
    let old = e.buf.text();
    let (new, cursor) = open_text(&old, template, lang);
    if new != old {
        e.buf.set_text(&new);
    }
    let (line, col) = byte_line_col(&line_starts(&new), &new, cursor.min(new.len()));
    e.buf.move_to(Pos::new(line, col), false);
    e.buf.goal = None;
    e.ensure_visible();
    if let Some(p) = e.prompt.as_deref_mut() {
        p.sync_after_template_open(&new);
        p.mark_writing();
        p.templates.record_open(template, old, new);
    }
    true
}

impl Editor {
    /// Da chiamare dopo un annulla/ripeti nella scrittura del «Prima»: se il testo è tornato
    /// indietro dall'ultima apertura di un template, chiude solo quel template.
    pub(in crate::boundary::ui::explorer) fn prompt_history_changed(&mut self, before: &str) {
        let after = self.buf.text();
        if let Some(p) = self.prompt.as_deref_mut() {
            p.templates.on_history(before, &after);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::console::{Console, ConsoleKind};
    use crate::entity::prompt::templates::by_id;
    use std::path::Path;

    fn editor(text: &str) -> Editor {
        let c = Console { kind: ConsoleKind::Prompt, n: 1 };
        let mut e = Editor::console(c, Path::new(r"C:\ws"), text);
        // Come nell'apertura vera della finestra: la vista conosce il testo corrente.
        let initial = e.buf.text();
        if let Some(p) = e.prompt.as_deref_mut() {
            p.sync_text(&initial);
        }
        let last = e.buf.lines.len() - 1;
        let len = e.buf.lines[last].len();
        e.buf.cursor = Pos::new(last, len);
        e.buf.anchor = e.buf.cursor;
        e
    }

    fn t(id: &str) -> &'static Template {
        by_id(id).unwrap()
    }

    #[test]
    fn exact_prefix_synonym_and_english_names_match() {
        let hits = |text: &str| completion(&editor(text)).map(|m| m.hits);
        let ids = |text: &str| {
            hits(text)
                .unwrap_or_default()
                .into_iter()
                .filter_map(|h| h.candidate.template().map(|t| t.id))
                .collect::<Vec<_>>()
        };
        assert_eq!(ids("bug"), vec!["bug"]);
        assert_eq!(ids("bu"), vec!["bug"]);
        assert_eq!(ids("err"), vec!["bug"]);
        assert_eq!(ids("errore"), vec!["bug"]);
        assert_eq!(ids("study"), vec!["studio"]);
        assert_eq!(ids("investigation"), vec!["indagine"]);
        assert_eq!(ids("causà"), vec!["indagine"]);
        // «template» mostra tutti i template; il suo inizio completa la parola.
        assert_eq!(ids("template").len(), 10);
        let m = completion(&editor("templ")).expect("voce lista");
        assert_eq!(m.prefix, "templ");
        assert_eq!(m.hits.len(), 1);
        assert_eq!(m.hits[0].candidate, templates::Candidate::List);
        assert_eq!(m.hits[0].completion("templ"), "ate");
    }

    #[test]
    fn phrase_with_bug_is_not_a_template_name() {
        assert!(completion(&editor("Nel login c'è un bug")).is_none());
        assert!(completion(&editor("sistema il bug")).is_none());
        // Nemmeno con il cursore non in fondo.
        let mut e = editor("bug");
        e.buf.cursor = Pos::new(0, 2);
        e.buf.anchor = e.buf.cursor;
        assert!(completion(&e).is_none());
    }

    #[test]
    fn opening_keeps_text_above_and_removes_only_the_name() {
        let (text, cursor) = open_text("Richiesta\nbug", t("bug"), Lang::It);
        assert_eq!(text, "Richiesta");
        assert_eq!(cursor, "Richiesta".len());

        let (text, cursor) = open_text("Prima riga\nSeconda riga\n\nerrore", t("bug"), Lang::It);
        assert_eq!(text, "Prima riga\nSeconda riga");
        assert_eq!(cursor, text.len());

        // Studio aggiunge la sua riga fissa e lascia il cursore sulla richiesta, sopra di lei.
        let (text, cursor) = open_text("Voglio capire gli indici\nstudio", t("studio"), Lang::It);
        assert_eq!(text, "Voglio capire gli indici\n\nÈ uno studio: non modificare i file del progetto.");
        assert_eq!(cursor, "Voglio capire gli indici".len());

        let (text, cursor) = open_text("studio", t("studio"), Lang::It);
        assert_eq!(text, "\nÈ uno studio: non modificare i file del progetto.");
        assert_eq!(cursor, 0);
        // Aprire di nuovo studio non ripete la riga fissa.
        let again = open_text(&format!("{text}\nstudio"), t("studio"), Lang::It);
        assert_eq!(again.0.matches("È uno studio").count(), 1);
    }

    #[test]
    fn second_template_keeps_the_first_open_and_undo_closes_only_the_last() {
        let mut e = editor("Richiesta\nbug");
        assert!(open_in_editor(&mut e, t("bug")));
        assert_eq!(e.buf.text(), "Richiesta");
        assert_eq!(e.prompt.as_ref().unwrap().templates.open_ids(), vec!["bug"]);

        e.buf.set_text("Richiesta\n\nVerifica: cargo test\nfeature");
        let last = e.buf.lines.len() - 1;
        e.buf.cursor = Pos::new(last, e.buf.lines[last].len());
        e.buf.anchor = e.buf.cursor;
        assert!(open_in_editor(&mut e, t("feature")));
        assert_eq!(e.buf.text(), "Richiesta\n\nVerifica: cargo test");
        assert_eq!(e.prompt.as_ref().unwrap().templates.open_ids(), vec!["bug", "feature"]);

        // Un solo Ctrl+Z rimette il nome e chiude solo «feature»; «bug» resta aperto.
        e.key(0x5A, true, false, false);
        assert!(e.buf.text().ends_with("feature"));
        assert_eq!(e.prompt.as_ref().unwrap().templates.open_ids(), vec!["bug"]);
    }

    #[test]
    fn single_undo_restores_the_name_and_closes_the_template() {
        let mut e = editor("Richiesta\nerrore");
        assert!(open_in_editor(&mut e, t("bug")));
        assert_eq!(e.buf.text(), "Richiesta");
        assert_eq!(e.prompt.as_ref().unwrap().templates.open_ids(), vec!["bug"]);
        assert_eq!(e.prompt.as_ref().unwrap().templates.used_ids(), vec!["bug"]);

        let before = e.buf.text();
        e.key(0x5A, true, false, false);
        assert_eq!(e.buf.text(), "Richiesta\nerrore");
        assert_ne!(before, e.buf.text());
        assert!(e.prompt.as_ref().unwrap().templates.open_ids().is_empty());
        assert!(e.prompt.as_ref().unwrap().templates.used_ids().is_empty());
    }

    #[test]
    fn disabling_templates_turns_off_completion_and_placeholder() {
        use crate::entity::config::Config;
        use crate::entity::workspace_settings::{PromptWindowSettings, WorkspaceSettings};

        let mut e = editor("bug");
        assert!(completion(&e).is_some());
        assert_eq!(placeholder(&e), Some(PLACEHOLDER));
        assert!(open_in_editor(&mut e, t("bug")));
        assert_eq!(e.buf.text(), "");

        let mut config = Config::default();
        assert!(config.set_prompt_templates(false));
        let snapshot = PromptWindowSettings::from_parts(&config, &WorkspaceSettings::default());
        assert!(e.prompt.as_deref_mut().unwrap().settings.sync(snapshot));
        assert!(!e.prompt.as_deref().unwrap().settings.templates_enabled());
        assert!(completion(&e).is_none());
        assert_eq!(placeholder(&e), None);
    }

    #[test]
    fn used_template_stays_after_close_and_clears_with_new_prompt_or_emptied_text() {
        let mut e = editor("bug");
        assert!(!e.prompt.as_ref().unwrap().has_used_template(), "nessun template");
        assert!(open_in_editor(&mut e, t("bug")));
        assert_eq!(e.buf.text(), "");
        {
            let text = e.buf.text();
            let p = e.prompt.as_deref_mut().unwrap();
            // L'apertura da sola lascia il testo vuoto ma non azzera lo stato.
            p.sync_text(&text);
            assert!(p.has_used_template(), "template aperto");
            assert_eq!(p.templates.open_ids(), vec!["bug"]);
            // Chiuso con Esc: resta fra i usati.
            p.templates.close_all();
            assert!(p.templates.open_ids().is_empty());
            assert!(p.has_used_template(), "template chiuso");
            assert_eq!(p.templates.used_ids(), vec!["bug"]);
        }
        // Testo nuovo (invio, «Scarta bozza», `clear_prompt_templates`): si riparte da zero.
        e.prompt.as_deref_mut().unwrap().clear_templates();
        assert!(!e.prompt.as_ref().unwrap().has_used_template());

        // Testo svuotato a mano: anche i template si azzerano.
        let mut e = editor("Richiesta\nbug");
        assert!(open_in_editor(&mut e, t("bug")));
        assert_eq!(e.buf.text(), "Richiesta");
        {
            let p = e.prompt.as_deref_mut().unwrap();
            assert!(p.has_used_template());
            p.sync_text("");
            assert!(!p.has_used_template(), "testo svuotato");
        }
    }

    #[test]
    fn draft_restore_roundtrip_keeps_order_open_flag_and_ignores_unknown() {
        let mut e = editor("Richiesta\nbug");
        assert!(open_in_editor(&mut e, t("bug")));
        e.buf.set_text("Richiesta\n\nVerifica: cargo test\nfeature");
        let last = e.buf.lines.len() - 1;
        e.buf.cursor = Pos::new(last, e.buf.lines[last].len());
        e.buf.anchor = e.buf.cursor;
        assert!(open_in_editor(&mut e, t("feature")));

        let p = e.prompt.as_mut().unwrap();
        let draft = p.templates.draft();
        assert_eq!(draft.used, vec!["bug", "feature"]);
        assert!(draft.open);

        // Nuova finestra (come dopo il riavvio): dalla bozza tornano ordine e template aperti.
        let mut fresh = editor("Richiesta\n\nVerifica: cargo test");
        let p = fresh.prompt.as_mut().unwrap();
        p.templates.restore(&draft.used, draft.open);
        assert_eq!(p.templates.used_ids(), vec!["bug", "feature"]);
        assert_eq!(p.templates.open_ids(), vec!["bug", "feature"]);
        assert_eq!(
            p.templates.draft(),
            DraftTemplates::new(vec!["bug".into(), "feature".into()], true)
        );
        let missing: Vec<&str> = p.templates.state.missing_sections(&fresh.buf.text()).iter().map(|s| s.title_it).collect();
        assert_eq!(
            missing,
            vec!["Cosa succede", "Come riprodurlo", "Da imitare", "Accettazione"]
        );

        // Un id sconosciuto (o doppio) si ignora; chiuso vale `open = false`.
        let p = fresh.prompt.as_mut().unwrap();
        p.templates.restore(&["sconosciuto".into(), "feature".into(), "feature".into()], false);
        assert_eq!(p.templates.used_ids(), vec!["feature"]);
        assert!(p.templates.open_ids().is_empty());
        assert!(!p.templates.draft().open);
    }

    #[test]
    fn completion_is_off_for_selection_pasted_material_and_instruction_files() {
        let mut e = editor("bug");
        e.buf.anchor = Pos::new(0, 0);
        assert!(completion(&e).is_none());

        let mut e = editor("un testo incollato\nbug");
        e.prompt.as_deref_mut().unwrap().add_pasted(0.."un testo incollato\nbug".len());
        assert!(completion(&e).is_none());

        let mut e = editor("bug");
        e.prompt.as_deref_mut().unwrap().set_file(Some(super::super::FileTag {
            name: "CLAUDE.md".into(),
            dirty: false,
            conflict: false,
            instructions: true,
        }));
        assert!(completion(&e).is_none());
    }
}
