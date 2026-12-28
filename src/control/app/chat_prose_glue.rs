//! «Analizza la prosa» di SmallMonk nella conversazione (#275): legge le frasi scritte nel campo e
//! mette le note nel riquadro e i segni sul testo.
//!
//! Che cosa si legge è in `chat_prose_text.rs`, le note in `chat_prose_notes.rs`, i file di istruzioni
//! in `chat_prose_files.rs` e `chat_prose_rules.rs`; quello che le regole non sanno decidere lo giudica
//! l'analista (`smallmonk_glue.rs`). L'analisi parte solo dal tasto, quindi nessun testo va
//! all'analista prima; mentre si scrive le note seguono le loro frasi e spariscono se queste cambiano
//! ([`Place`]); a riquadro chiuso, anche dall'invio, tutto si dimentica.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use super::App;
use super::chat_prose_files::FilesState;
use super::chat_prose_notes::{self, Facts, Link, ProseNote, short};
use super::chat_prose_rules::{self, RuleFile, RulesState};
use super::chat_prose_text::{names_of, read_prompt, unread};
use super::chat_spell_glue::utf16_at;
use super::panes::PaneState;
use crate::boundary::system::index;
use crate::boundary::ui::chat::View;
use crate::control::input::Wake;
use crate::entity::chat::monk::{MarkStyle, MonkNote, NoteAct, TextMark};
use crate::entity::chat::{Conversation, EntryKind};
use crate::entity::i18n::{Lang, fill, lang, tr};
use crate::entity::layout::PaneId;
use crate::entity::prompt::pipeline;
use crate::entity::prompt::prose::ask::{CliJudge, Profile};
use crate::entity::prompt::prose::findings::Place;
use crate::entity::prompt::prose::{Clause, Finding, FindingKind, Sentence, analyze};
use crate::entity::prompt::secret::KnownSecrets;
use crate::entity::prompt::spell::{Lexicon, Spell};

/// Lunghezza delle frasi citate in una nota.
const QUOTE_CHARS: usize = 160;

/// Analisi dei campi con il riquadro aperto, per pane.
#[derive(Default)]
pub(super) struct ChatProse {
    panes: HashMap<PaneId, Analysis>,
}

/// Quello che si legge, com'era quando si è premuto il tasto.
struct Source {
    text: String,
    /// Materiale incollato, da saltare.
    skip: Vec<Range<usize>>,
    lang: Lang,
    /// Dizionario personale e parole ignorate nel workspace.
    dictionary: Vec<String>,
    ignored: Vec<String>,
    /// Nomi dei file e delle cartelle del progetto.
    names: HashSet<String>,
    /// C'è almeno un allegato.
    attached: bool,
    /// L'agente ha già risposto: un pronome può riferirsi a quello che ha detto.
    answered: bool,
}

/// Una nota è la stessa se dice la stessa cosa delle stesse parole.
#[derive(Clone, Debug, PartialEq, Eq)]
struct NoteKey {
    title: String,
    link: Option<String>,
    texts: [String; 2],
}

struct Note {
    shown: MonkNote,
    mark: Option<MarkStyle>,
    /// Frase segnata e, per una coppia, l'altra.
    main: Place,
    other: Option<Place>,
    /// Da qui si ricava la correzione; `None` per i confronti con i file di istruzioni.
    finding: Option<Finding>,
    link: Option<Link>,
    key: NoteKey,
}

/// Analisi di un campo.
#[derive(Default)]
struct Analysis {
    judge: CliJudge,
    files: FilesState,
    rules: RulesState,
    /// Cartella dei file di istruzioni.
    root: PathBuf,
    /// Testo letto. `None` appena il campo cambia: le note restano, ma non se ne aggiungono altre.
    source: Option<Source>,
    /// Frasi e proposizioni di `source`; `None` se vanno lette, o rilette.
    reading: Option<(Vec<Sentence>, Vec<Clause>)>,
    /// Testo del campo a cui si riferiscono le note.
    text: String,
    notes: Vec<Note>,
    /// Il testo, o l'analista, è cambiato prima della fine.
    interrupted: bool,
    /// Note ignorate, finché il riquadro è aperto.
    ignored: Vec<NoteKey>,
    /// Nota aperta con un click.
    open: Option<NoteKey>,
}

/// Quello che serve a un'analisi oltre al testo.
struct With<'a> {
    words: &'a dyn Lexicon,
    rules: &'a [Arc<RuleFile>],
    secrets: &'a KnownSecrets,
    home: Option<&'a Path>,
    now: Instant,
}

/// Testo da seguire: `None` se il riquadro è chiuso (anche dall'invio) o si riscrive un messaggio in
/// coda, cioè quando dell'analisi non serve più niente.
fn field_text(view: &View) -> Option<String> {
    (view.monk.is_open() && view.composer.editing().is_none()).then(|| view.composer.text())
}

/// L'agente ha già detto qualcosa nella conversazione.
fn has_answer(conv: &Conversation) -> bool {
    conv.entries().iter().any(|e| matches!(&e.kind, EntryKind::Text { text, done: true, .. } if !text.trim().is_empty()))
}

/// Cartella dei file di istruzioni attivi: il workspace, o la cartella dell'agente se è fuori.
fn instructions_root(workspace: &Path, agent: &Path) -> PathBuf {
    let plain = |p: &Path| p.to_string_lossy().replace('\\', "/").trim_end_matches('/').to_lowercase();
    let (root, cwd) = (plain(workspace), plain(agent));
    let inside = !root.is_empty() && (cwd == root || cwd.strip_prefix(&root).is_some_and(|rest| rest.starts_with('/')));
    if inside || cwd.is_empty() { workspace.to_path_buf() } else { agent.to_path_buf() }
}

impl Note {
    fn new(n: ProseNote, finding: Option<Finding>, text: &str, secrets: &KnownSecrets) -> Option<Self> {
        let main = Place::new(text, n.range)?;
        let other = match n.other {
            Some(range) => Some(Place::new(text, range)?),
            None => None,
        };
        // Le note citano pezzi del testo: escono senza i valori dei segreti.
        let hide = |s: &str| secrets.obscure(s).text;
        let part = |place: &Place| text[place.range.clone()].to_string();
        // Di un pronome o di un verbo si cita la frase, che è quella da sistemare.
        let word = finding.as_ref().is_some_and(|f| matches!(f.kind, FindingKind::Orphan | FindingKind::Vague));
        let quote = |place: &Place| {
            let said = if word { place.sentence().trim_start_matches(['-', '*', '+', '•', ' ']) } else { &text[place.range.clone()] };
            short(&hide(said), QUOTE_CHARS)
        };
        let title = hide(&n.title);
        let key = NoteKey {
            title: title.clone(),
            link: n.link.as_ref().map(|l| l.label.clone()),
            texts: [part(&main), other.as_ref().map(part).unwrap_or_default()],
        };
        let mut places: Vec<&Place> = std::iter::once(&main).chain(&other).collect();
        places.sort_by_key(|p| p.range.start);
        let shown = MonkNote {
            title,
            tone: n.tone,
            quotes: places.into_iter().map(quote).collect(),
            message: hide(&n.message),
            fix: n.fix.map(|f| hide(&f.label)),
            link: n.link.as_ref().map(|l| hide(&l.label)),
        };
        Some(Self { shown, mark: n.mark, main, other, finding, link: n.link, key })
    }

    /// Le frasi della nota, nell'ordine del testo: lo stesso di [`MonkNote::quotes`].
    fn places(&self) -> Vec<&Place> {
        let mut places: Vec<&Place> = std::iter::once(&self.main).chain(&self.other).collect();
        places.sort_by_key(|p| p.range.start);
        places
    }

    /// La nota dopo una modifica del campo; `None` se una sua frase è cambiata.
    fn follow(mut self, old: &str, new: &str) -> Option<Self> {
        let main = self.main.follow(old, new)?;
        let other = match &self.other {
            Some(place) => Some(place.follow(old, new)?),
            None => None,
        };
        if let Some(f) = &mut self.finding {
            f.range = main.range.clone();
            f.other = other.as_ref().map(|o| o.range.clone());
            // La correzione si sposta con la frase in cui va scritta.
            f.rewrite = f.rewrite.take().and_then(|(at, text)| {
                let inside = |p: &&Place| p.range.start <= at.start && at.end <= p.range.end;
                let (was, is) = match (self.other.as_ref().filter(inside), &other) {
                    (Some(was), Some(is)) => (was, is),
                    _ => (&self.main, &main),
                };
                let by = is.range.start as isize - was.range.start as isize;
                Some((at.start.checked_add_signed(by)?..at.end.checked_add_signed(by)?, text))
            });
        }
        (self.main, self.other) = (main, other);
        Some(self)
    }
}

impl Analysis {
    /// Il tasto è stato premuto: si riparte da `source`. Dopo un errore l'analista si riprova;
    /// restituisce la richiesta da annullare, se ce n'era una.
    fn start(&mut self, source: Source, root: PathBuf) -> Option<u64> {
        self.text = source.text.clone();
        self.source = Some(source);
        self.reading = None;
        self.root = root;
        self.notes.clear();
        self.open = None;
        self.interrupted = false;
        self.files.invalidate();
        if self.judge.failure().is_some() { self.judge.reset() } else { None }
    }

    /// Rilegge il testo, se serve, e rifà le note con le risposte che ci sono. `false` se il campo è
    /// cambiato dopo la pressione: non c'è niente da rifare, né da chiedere all'analista.
    fn run(&mut self, with: &With) -> bool {
        let Some(source) = &self.source else { return false };
        self.judge.begin(with.now);
        let (sentences, clauses) = self.reading.get_or_insert_with(|| {
            let spell = Spell::new(source.lang, true, source.dictionary.clone(), source.ignored.clone());
            let known_name = |word: &str| source.names.contains(&word.to_lowercase());
            read_prompt(&source.text, &source.skip, source.lang, &spell, with.words, &known_name)
        });
        let (profile, material) = (Profile::default(), source.attached || !source.skip.is_empty());
        // Prima il prompt: le sue domande passano davanti a quelle sulle regole.
        let found = analyze::from_clauses(sentences.clone(), clauses.clone(), material, &self.judge, &profile);
        let (against, _) = chat_prose_rules::against(with.rules, sentences, clauses, &self.judge, &profile);
        let facts = Facts { text: &source.text, antecedent: source.attached || source.answered };
        let own = found.findings.into_iter().filter_map(|f| {
            let note = chat_prose_notes::note(&f, &facts)?;
            Note::new(note, Some(f), &source.text, with.secrets)
        });
        let rules = chat_prose_notes::against_notes(&against, with.home);
        let rules = rules.into_iter().filter_map(|n| Note::new(n, None, &source.text, with.secrets));
        self.notes = own.chain(rules).filter(|n| !self.ignored.contains(&n.key)).collect();
        true
    }

    /// I file di istruzioni si stanno ancora leggendo.
    fn reads_rules(&self) -> bool {
        self.files.is_loading() || self.rules.is_reading()
    }

    /// I dizionari non hanno ancora risposto su qualche parola.
    fn waits_words(&self) -> bool {
        self.reading.as_ref().is_some_and(|(sentences, _)| sentences.iter().any(|s| s.pending))
    }

    /// Possono arrivare altre note.
    fn is_reading(&self) -> bool {
        self.source.is_some() && (self.judge.waiting().is_some() || self.reads_rules() || self.waits_words())
    }

    /// Il campo ora contiene `text`: restano le note delle frasi uguali, e non ne arrivano altre.
    fn edited(&mut self, text: &str) {
        self.interrupted |= self.is_reading();
        self.interrupted &= !text.trim().is_empty();
        self.stop();
        let old = std::mem::replace(&mut self.text, text.to_string());
        self.notes = std::mem::take(&mut self.notes).into_iter().filter_map(|n| n.follow(&old, text)).collect();
    }

    /// Le note restano quelle che ci sono.
    fn stop(&mut self) {
        self.source = None;
        self.reading = None;
    }

    /// Riga sopra le note.
    fn status(&self) -> Option<String> {
        if self.interrupted {
            Some(tr("Analisi interrotta: ripremi «Analizza la prosa» per le altre note").to_string())
        } else if self.is_reading() {
            Some(tr("SmallMonk sta leggendo…").to_string())
        } else if let Some(why) = self.judge.failure() {
            Some(fill("Solo regole: {}", &[why]))
        } else {
            (self.source.is_some() && self.notes.is_empty()).then(|| tr("Niente da segnalare").to_string())
        }
    }

    /// Segni sul testo del campo: le due frasi di un contrasto, il punto segnalato delle altre note, e
    /// il contorno della nota aperta.
    fn marks(&self) -> Vec<TextMark> {
        let mut out = Vec::new();
        for note in &self.notes {
            let open = self.open.as_ref() == Some(&note.key);
            let both = note.finding.as_ref().is_some_and(|f| f.kind == FindingKind::Contrast);
            for (i, place) in std::iter::once(&note.main).chain(&note.other).enumerate() {
                let (Some(start), Some(end)) = (utf16_at(&self.text, place.range.start), utf16_at(&self.text, place.range.end)) else {
                    continue;
                };
                let styles = [note.mark.filter(|_| i == 0 || both), open.then_some(MarkStyle::Outline)];
                out.extend(styles.into_iter().flatten().map(|style| TextMark::new(start, end, style)));
            }
        }
        out
    }

    /// Che cosa scrive il pulsante della nota `i`, e dove.
    fn edit(&self, i: usize) -> Option<(Range<usize>, String)> {
        let fix = chat_prose_notes::fix(self.notes.get(i)?.finding.as_ref()?, &self.text)?;
        Some((fix.range, fix.text))
    }

    /// Apre la nota `i` e restituisce dove comincia la sua frase `quote`.
    fn go(&mut self, i: usize, quote: usize) -> Option<usize> {
        let note = self.notes.get(i)?;
        let at = note.places().get(quote)?.range.start;
        self.open = Some(note.key.clone());
        Some(at)
    }

    fn ignore(&mut self, i: usize) {
        if i < self.notes.len() {
            self.ignored.push(self.notes.remove(i).key);
        }
    }
}

impl App {
    /// «Analizza la prosa»: mostra subito le note delle regole e chiede il resto all'analista.
    pub(super) fn chat_monk_analyze(&mut self, id: PaneId) {
        self.chat_prose_sync();
        let Some(pane) = self.panes.get(&id) else { return };
        let cwd = PathBuf::from(&pane.cwd);
        let Some(chat) = pane.chat() else { return };
        let Some(text) = field_text(&chat.view) else { return };
        if text.trim().is_empty() {
            self.chat_prose_forget(id);
            return;
        }
        let composer = &chat.view.composer;
        let known = composer.pasted_blocks(&cwd);
        let material = pipeline::material_known(&text, composer.pasted(), &known);
        let skip = unread(&text, composer.pasted(), &known, &material);
        let (attached, answered) = (!composer.attached.is_empty(), has_answer(&chat.conversation));
        let tab = self.tabs.get(self.active);
        let workspace = PathBuf::from(tab.map(|t| t.cwd.as_str()).unwrap_or_default());
        let files = self.idx.registry.snapshot(&workspace).map(|s| index::workspace_files(&s)).unwrap_or_default();
        let source = Source {
            text,
            skip,
            lang: lang(),
            dictionary: self.config.spell_dictionary.clone(),
            ignored: tab.map(|t| t.settings.spell_ignored.iter().cloned().collect()).unwrap_or_default(),
            names: names_of(&files),
            attached,
            answered,
        };
        let cancel = self.chat_prose.panes.entry(id).or_default().start(source, instructions_root(&workspace, &cwd));
        if let Some(request) = cancel {
            self.smallmonk_cancel(request);
        }
        if let Some(chat) = self.chat_mut(id) {
            chat.view.monk.reset_scroll();
        }
        self.chat_prose_run(id);
    }

    /// Rifà l'analisi del pane con le risposte che ci sono e chiede all'analista quello che manca.
    fn chat_prose_run(&mut self, id: PaneId) {
        let Some(mut a) = self.chat_prose.panes.remove(&id) else { return };
        if a.source.is_some() {
            let (waker, root) = (self.win.waker(), a.root.clone());
            a.files.refresh(Some(root).filter(|r| !r.as_os_str().is_empty()), move || waker.wake(Wake::Prose));
            let waker = self.win.waker();
            let rules = a.rules.ready(a.files.files(), lang(), move || waker.wake(Wake::Prose));
            // I valori dei segreti vivono solo per la durata di questa analisi.
            let secrets = self.chat_known_secrets();
            let home = PathBuf::from(crate::control::workspace::home());
            let words = &self.chat_spell.speller;
            a.run(&With { words, rules: &rules, secrets: &secrets, home: Some(&home), now: Instant::now() });
            let waker = self.win.waker();
            self.chat_spell.speller.flush(move || waker.wake(Wake::Spelling));
            // Ogni richiesta costa: le regole dei file arrivano fra poco e vanno nella stessa.
            if !a.reads_rules() {
                self.smallmonk_consult(&mut a.judge, &|sentence| secrets.obscure(sentence).text);
            }
        }
        self.chat_prose.panes.insert(id, a);
        self.chat_prose_show(id);
    }

    /// Scrive nel riquadro lo stato e le note, e sul testo i segni.
    fn chat_prose_show(&mut self, id: PaneId) {
        let Some(a) = self.chat_prose.panes.get(&id) else { return };
        let Some(chat) = self.panes.get_mut(&id).and_then(PaneState::chat_mut) else { return };
        chat.view.monk.set_notes(a.notes.iter().map(|n| n.shown.clone()).collect());
        chat.view.monk.set_status(a.status());
        chat.view.composer.set_marks(a.marks());
        self.invalidate();
    }

    /// Da chiamare a ogni disposizione dei pane: le note seguono il testo del campo, e l'analisi di un
    /// riquadro chiuso si dimentica.
    pub(super) fn chat_prose_sync(&mut self) {
        let ids: Vec<PaneId> = self.chat_prose.panes.keys().copied().collect();
        for id in ids {
            let now = self.panes.get(&id).and_then(PaneState::chat).and_then(|c| field_text(&c.view));
            let Some(now) = now else {
                self.chat_prose_forget(id);
                continue;
            };
            if self.chat_prose.panes.get(&id).is_none_or(|a| a.text == now) {
                continue;
            }
            let Some(mut a) = self.chat_prose.panes.remove(&id) else { continue };
            a.edited(&now);
            self.smallmonk_drop(&mut a.judge);
            self.chat_prose.panes.insert(id, a);
            self.chat_prose_show(id);
        }
    }

    /// Butta l'analisi del pane, con la richiesta in corso e quello che si vede.
    fn chat_prose_forget(&mut self, id: PaneId) {
        let Some(mut a) = self.chat_prose.panes.remove(&id) else { return };
        self.smallmonk_drop(&mut a.judge);
        if let Some(chat) = self.panes.get_mut(&id).and_then(PaneState::chat_mut) {
            chat.view.monk.set_notes(Vec::new());
            chat.view.monk.set_status(None);
            chat.view.composer.clear_marks();
        }
        self.invalidate();
    }

    /// Risveglio `Wake::Prose`: risposte dell'analista e regole dei file di istruzioni.
    pub(super) fn chat_prose_arrived(&mut self) {
        // Prima il testo: una risposta per un testo cambiato non vale più.
        self.chat_prose_sync();
        let ids: Vec<PaneId> = self.chat_prose.panes.keys().copied().collect();
        for id in ids {
            let Some(mut a) = self.chat_prose.panes.remove(&id) else { continue };
            let waited = a.reads_rules();
            let news = a.files.poll() | a.rules.arrived() | self.smallmonk_collect(&mut a.judge);
            let redo = news || waited && !a.reads_rules();
            self.chat_prose.panes.insert(id, a);
            if redo {
                self.chat_prose_run(id);
            }
        }
    }

    /// Risposte nuove dei dizionari: i testi con parole in sospeso si rileggono.
    pub(super) fn chat_prose_words_arrived(&mut self) {
        let waiting = |(id, a): (&PaneId, &mut Analysis)| {
            let waits = a.waits_words();
            if waits {
                a.reading = None;
            }
            waits.then_some(*id)
        };
        let ids: Vec<PaneId> = self.chat_prose.panes.iter_mut().filter_map(waiting).collect();
        for id in ids {
            self.chat_prose_run(id);
        }
    }

    /// L'analista ha cambiato agente, modello o ragionamento: le sue risposte si dimenticano. Una
    /// richiesta in corso non si rimanda a quello nuovo finché l'utente non ripreme il tasto.
    pub(super) fn chat_prose_analyst_changed(&mut self) {
        let ids: Vec<PaneId> = self.chat_prose.panes.keys().copied().collect();
        for id in ids {
            let Some(a) = self.chat_prose.panes.get_mut(&id) else { continue };
            if let Some(request) = a.judge.reset() {
                a.interrupted = true;
                a.stop();
                self.smallmonk_cancel(request);
            }
            self.chat_prose_show(id);
        }
    }

    /// Click su una nota del riquadro.
    pub(super) fn chat_prose_press(&mut self, id: PaneId, i: usize, act: NoteAct) {
        // Se il testo è appena cambiato la nota sotto il mouse può essere un'altra.
        let same = |app: &Self| {
            let text = app.panes.get(&id).and_then(PaneState::chat).and_then(|c| field_text(&c.view));
            text.is_some_and(|text| app.chat_prose.panes.get(&id).is_some_and(|a| a.text == text))
        };
        if !same(self) {
            self.chat_prose_sync();
            return;
        }
        let Some(a) = self.chat_prose.panes.get_mut(&id) else { return };
        match act {
            NoteAct::Go(quote) => {
                let Some(at) = a.go(i, quote) else { return };
                if let Some(chat) = self.chat_mut(id) {
                    chat.view.composer.go_to_byte(at);
                }
                self.chat_prose_show(id);
            }
            NoteAct::Fix => {
                let Some((range, text)) = a.edit(i) else { return };
                if let Some(chat) = self.chat_mut(id) {
                    chat.view.composer.replace_bytes(range, &text);
                }
                self.chat_prose_sync();
            }
            NoteAct::Open => {
                let root = a.root.clone();
                let Some(link) = a.notes.get(i).and_then(|n| n.link.clone()) else { return };
                let path = root.join(link.path.replace('/', std::path::MAIN_SEPARATOR_STR));
                self.chat_log_open_file(Some(path).filter(|p| p.is_file()), Some(link.line + 1));
            }
            NoteAct::Ignore => {
                a.ignore(i);
                self.chat_prose_show(id);
            }
        }
        self.invalidate();
    }
}

#[cfg(test)]
mod tests {
    use super::super::chat_prose_rules::tests::read_file;
    use super::*;
    use crate::boundary::ui::chat::composer::Composer;
    use crate::entity::chat::monk::NoteTone;
    use crate::entity::chat::{ChatEvent, Engine, UserMessage};
    use crate::entity::prompt::prose::ask::{Next, Questions};
    use crate::entity::prompt::spell::Verdict;
    use crate::entity::smallmonk::no_engine_reason;

    const DEPS: &str = "Non aggiungere dipendenze. Rinomina il campo `total` in `amount`. Installa zod per la validazione.";
    const TWICE: &str = "Aggiungi i test del parser.\nRinomina `total` in `amount`.\nAggiungi i test del parser.";
    /// Le regole da sole non ci vedono niente: decide l'analista.
    const GROUP: &str = "Raggruppa la query per cliente. Correggi il titolo della pagina. Raggruppa la query per regione.";

    /// Dizionario che conosce tutte le parole.
    struct EveryWord;

    impl Lexicon for EveryWord {
        fn verdict(&self, _: &str, _: Lang) -> Verdict {
            Verdict::Known
        }

        fn forms(&self, _: &str, _: Lang) -> Option<Vec<String>> {
            Some(Vec::new())
        }
    }

    /// Dizionario che non ha ancora risposto.
    struct Waiting;

    impl Lexicon for Waiting {
        fn verdict(&self, _: &str, _: Lang) -> Verdict {
            Verdict::Pending
        }

        fn forms(&self, _: &str, _: Lang) -> Option<Vec<String>> {
            None
        }
    }

    fn source(text: &str) -> Source {
        Source {
            text: text.into(),
            skip: Vec::new(),
            lang: Lang::It,
            dictionary: Vec::new(),
            ignored: Vec::new(),
            names: HashSet::new(),
            attached: false,
            answered: false,
        }
    }

    /// Un campo e la sua analisi, con l'analista al posto della CLI: tiene le domande partite.
    struct Bench {
        a: Analysis,
        field: Composer,
        rules: Vec<Arc<RuleFile>>,
        sent: Vec<Questions>,
        now: Instant,
    }

    impl Bench {
        fn new(text: &str) -> Self {
            let mut field = Composer::default();
            field.insert(text);
            Self { a: Analysis::default(), field, rules: Vec::new(), sent: Vec::new(), now: Instant::now() }
        }

        /// Il tasto «Analizza la prosa».
        fn press(&mut self) {
            self.press_with(source(&self.field.text()));
        }

        fn press_with(&mut self, source: Source) {
            assert_eq!(self.a.start(source, PathBuf::new()), None);
            self.run();
        }

        /// Come `App::chat_prose_run`.
        fn run(&mut self) {
            let secrets = KnownSecrets::new();
            let live = self.a.run(&With { words: &EveryWord, rules: &self.rules, secrets: &secrets, home: None, now: self.now });
            match self.a.judge.next() {
                Next::Ask { questions, .. } => {
                    assert!(live, "domande senza la pressione del tasto");
                    self.sent.push(questions.clone());
                    self.a.judge.sent(self.sent.len() as u64, questions);
                }
                Next::Wait | Next::Cancel(_) => {}
            }
        }

        /// Come `App::chat_prose_sync`: il testo del campo è cambiato.
        fn sync(&mut self) {
            let text = self.field.text();
            if self.a.text != text {
                self.a.edited(&text);
                self.a.judge.pause();
            }
        }

        fn write(&mut self, text: &str) {
            self.field.set_text(text);
            self.sync();
        }

        /// Esito dell'ultima richiesta; `true` se l'analisi si è rifatta.
        fn answer(&mut self, result: Result<String, String>) -> bool {
            let redo = self.a.judge.arrived(self.sent.len() as u64, result, self.now);
            if redo {
                self.run();
            }
            redo
        }

        /// Risposta che trova `outcome` nelle coppie con tutte e due le parole.
        fn reply(&self, words: (&str, &str), outcome: &str) -> Result<String, String> {
            let pairs = &self.sent.last().expect("richiesta").pairs;
            let one = |a: &str, b: &str| a.contains(words.0) && b.contains(words.1) || a.contains(words.1) && b.contains(words.0);
            let items = pairs.iter().enumerate().map(|(i, (a, b))| {
                serde_json::json!({"id": i + 1, "esito": if one(a, b) { outcome } else { "niente" }})
            });
            Ok(serde_json::json!({"coppie": items.collect::<Vec<_>>(), "vaghe": []}).to_string())
        }

        fn titles(&self) -> Vec<&str> {
            self.a.notes.iter().map(|n| n.shown.title.as_str()).collect()
        }

        /// Il pulsante della correzione della nota `i`, sul campo vero.
        fn fix(&mut self, i: usize) {
            let (range, text) = self.a.edit(i).expect("correzione");
            assert!(self.field.replace_bytes(range, &text));
            self.sync();
        }
    }

    /// Testo sotto i segni di uno stile.
    fn under(b: &Bench, style: MarkStyle) -> Vec<String> {
        let wide: Vec<u16> = b.a.text.encode_utf16().collect();
        let part = |m: &TextMark| String::from_utf16(&wide[m.start as usize..m.end as usize]).unwrap();
        b.a.marks().iter().filter(|m| m.style == style).map(part).collect()
    }

    // ---- Dal tasto alle note ----

    #[test]
    fn rules_answer_at_once_and_the_analyst_adds_its_notes() {
        let mut b = Bench::new(&format!("{GROUP} Non aggiungere dipendenze. Installa zod per la validazione."));
        b.press();
        assert_eq!(b.titles(), ["Richieste in contrasto"], "quella delle regole si vede subito");
        assert_eq!(b.a.status().as_deref(), Some("SmallMonk sta leggendo…"));
        assert_eq!(b.sent.len(), 1, "tutte le domande in una richiesta");
        assert!(b.answer(b.reply(("cliente", "regione"), "contrasto")));
        assert_eq!(b.titles(), ["Richieste in contrasto"; 2]);
        // Certo per le regole, un consiglio per l'analista.
        let tones: Vec<(NoteTone, &str)> = b.a.notes.iter().map(|n| (n.shown.tone, n.shown.quotes[0].as_str())).collect();
        assert!(tones.contains(&(NoteTone::Advice, "Raggruppa la query per cliente")), "{tones:?}");
        assert!(tones.contains(&(NoteTone::Decide, "Non aggiungere dipendenze")), "{tones:?}");
        assert_eq!(under(&b, MarkStyle::Dots), ["Raggruppa la query per regione", "Raggruppa la query per cliente"]);
        assert_eq!(under(&b, MarkStyle::Line), ["Installa zod per la validazione", "Non aggiungere dipendenze"]);
        assert_eq!((b.a.status(), b.sent.len()), (None, 1));
    }

    #[test]
    fn without_the_analyst_the_reason_is_shown_and_a_new_press_tries_again() {
        let mut b = Bench::new(GROUP);
        b.press();
        assert!(b.answer(Err("claude non trovato".into())));
        assert_eq!(b.a.status().as_deref(), Some("Solo regole: claude non trovato"));
        assert_eq!(b.sent.len(), 1, "non si insiste da soli");
        // Il motivo resta anche se poi si scrive.
        b.write(&format!("{GROUP} Scrivi i test del parser."));
        assert_eq!(b.a.status().as_deref(), Some("Solo regole: claude non trovato"));
        b.press();
        assert_eq!((b.sent.len(), b.a.status().as_deref()), (2, Some("SmallMonk sta leggendo…")));
        // Una risposta illeggibile vale come nessuna risposta.
        assert!(b.answer(Ok("Mi dispiace.".into())));
        assert_eq!(b.a.status().as_deref(), Some("Solo regole: La risposta di SmallMonk non si legge"));
    }

    #[test]
    fn with_only_antigravity_installed_the_rules_say_why() {
        let mut b = Bench::new(&format!("{GROUP} Non aggiungere dipendenze. Installa zod per la validazione."));
        b.press();
        // Come l'analista che non può partire (`smallmonk::unavailable`).
        let why = no_engine_reason(&[Engine::Antigravity]).expect("motivo");
        assert!(b.answer(Err(tr(why).to_string())));
        let expected = "Solo regole: nessun motore adatto: Antigravity non permette di escludere MCP, plugin e hook";
        assert_eq!(b.a.status().as_deref(), Some(expected));
        assert_eq!(b.titles(), ["Richieste in contrasto"], "le note delle regole restano");
    }

    #[test]
    fn nothing_goes_to_the_analyst_before_the_press() {
        // Aprire il riquadro e scrivere non creano un'analisi.
        assert!(ChatProse::default().panes.is_empty());
        let mut b = Bench::new(GROUP);
        b.sync();
        b.run();
        b.write(&format!("{GROUP} Raggruppa la query per reparto."));
        b.run();
        assert!(b.sent.is_empty() && b.a.notes.is_empty() && b.a.status().is_none());
        b.press();
        assert_eq!(b.sent.len(), 1);
        // Nemmeno le frasi scritte dopo la pressione, qualunque cosa faccia rifare l'analisi.
        b.write(&format!("{GROUP} Raggruppa la query per negozio."));
        b.run();
        assert_eq!(b.sent.len(), 1);
        assert!(b.a.judge.waiting().is_none());
        b.press();
        assert_eq!(b.sent.len(), 2);
    }

    #[test]
    fn nothing_to_say_is_said() {
        let mut b = Bench::new("Rinomina il campo `total` in `amount`.");
        b.press();
        assert!(b.sent.is_empty() && b.a.notes.is_empty());
        assert_eq!(b.a.status().as_deref(), Some("Niente da segnalare"));
        b.write("Rinomina il campo `total` in `price`.");
        assert_eq!(b.a.status(), None, "non si sa ancora");
    }

    #[test]
    fn english_requests_are_read_too() {
        let mut b = Bench::new("Do not add new dependencies. Rename the field. Install the zod library.");
        b.press();
        assert_eq!(b.a.notes.len(), 1);
        assert_eq!(b.a.notes[0].shown.quotes, ["Do not add new dependencies", "Install the zod library"]);
    }

    #[test]
    fn contrasts_survive_lists_and_typos_and_a_plain_prompt_has_no_notes() {
        let cases = [
            (
                "Non modificare le API pubbliche.\n\n- Rinomina `total`\n- Cambia le API pubbliche degli ordini",
                ["Cambia le API pubbliche degli ordini", "Non modificare le API pubbliche"],
            ),
            // Un refuso che cambia il senso.
            ("nn aggiungere dipendenze. Installa zod per la validazione.", ["Installa zod per la validazione", "nn aggiungere dipendenze"]),
        ];
        for (text, marked) in cases {
            let mut b = Bench::new(text);
            b.press();
            assert_eq!(under(&b, MarkStyle::Line), marked, "{text}: {:?}", b.titles());
        }
        let mut b = Bench::new("nn aggiungere dipendenze. Installa zod per la validazione.");
        b.press();
        assert!(b.a.notes[0].shown.message.ends_with("«nn» è letto come «non»."), "{}", b.a.notes[0].shown.message);
        let mut b = Bench::new("Aggiungi il campo `sconto` alla griglia degli ordini. Non modificare le API pubbliche. Scrivi i test del campo.");
        b.press();
        assert!(b.a.notes.is_empty(), "{:?}", b.titles());
    }

    /// Testo da `SPRITZER_PROSE_TEXT` (un file) e agente da `SPRITZER_SMALLMONK` (`motore:modello:ragionamento`):
    /// `cargo test --lib -- the_real_analyst_adds_its_notes --ignored --nocapture`
    #[test]
    #[ignore = "usa una CLI vera"]
    fn the_real_analyst_adds_its_notes() {
        use crate::boundary::system::smallmonk::Analyst;
        use crate::entity::chat::Engine;
        use crate::entity::smallmonk::Settings;
        // Coppie che le sole regole non vedono, e un verbo vago.
        const TEXT: &str = "Indenta la query con i tab. Rispondi in italiano. Ordina la lista per nome. Mostra i totali in alto. \
            Indenta la query con quattro spazi. Rispondi in inglese. Ordina la lista per data. Mostra i totali in basso. Migliora il codice.";
        let text = std::env::var("SPRITZER_PROSE_TEXT").map_or_else(|_| TEXT.to_string(), |f| std::fs::read_to_string(f).expect("prompt"));
        let choice = std::env::var("SPRITZER_SMALLMONK").unwrap_or_else(|_| "claude:haiku".into());
        let mut parts = choice.splitn(3, ':').map(str::to_string);
        let engine = Engine::from_id(&parts.next().unwrap_or_default()).expect("motore");
        let (model, effort) = (parts.next().unwrap_or_default(), parts.next().unwrap_or_default());
        let (tx, rx) = std::sync::mpsc::channel();
        let waker = crate::control::input::Waker::new(move |_| tx.send(()).unwrap_or(()));
        let mut analyst = Analyst::new(waker, Settings { engine, model, effort, ..Settings::default() });
        let show = |b: &Bench| b.a.notes.iter().for_each(|n| println!("  {:?} {:?} {}", n.shown.tone, n.shown.quotes, n.shown.message));
        let mut b = Bench::new(&text);
        b.press();
        println!("Sole regole:");
        show(&b);
        let request = b.sent.last().expect("niente da chiedere").request(&|t| t.to_string());
        println!("\n{request}\n");
        let start = Instant::now();
        analyst.ask(request);
        rx.recv_timeout(std::time::Duration::from_secs(180)).expect("nessun esito");
        let (_, result) = analyst.take_results().pop().expect("esito");
        println!("dopo {:?}: {result:?}\n", start.elapsed());
        assert!(b.answer(result));
        assert_eq!(b.a.judge.failure(), None);
        println!("Con l'analista:");
        show(&b);
        assert_eq!(b.a.judge.next(), Next::Wait, "tutto ha avuto risposta");
    }

    #[test]
    fn pasted_material_and_code_stay_out() {
        let log = "Installa zod per la validazione.";
        let text = format!("Non aggiungere dipendenze.\n{log}\nRinomina `total` in `amount`.");
        let at = text.find(log).unwrap();
        let mut b = Bench::new(&text);
        b.press_with(Source { skip: std::iter::once(at..at + log.len()).collect(), ..source(&text) });
        assert!(b.a.notes.is_empty(), "{:?}", b.titles());
        // Senza il materiale la stessa frase conta.
        b.press();
        assert_eq!(b.a.notes.len(), 1);
        let mut b = Bench::new("Non aggiungere dipendenze.\n\n```\nInstalla zod per la validazione.\n```\n");
        b.press();
        assert!(b.a.notes.is_empty(), "{:?}", b.titles());
    }

    #[test]
    fn a_request_against_a_rule_of_the_file_links_its_line() {
        let mut b = Bench::new("Rinomina il campo `total`. Installa zod per la validazione.");
        b.rules = vec![read_file("CLAUDE.md", "# Regole\n\n- Usa cargo per la build.\n- Non aggiungere dipendenze esterne.\n")];
        b.press();
        assert_eq!(b.a.notes.len(), 1, "{:?}", b.titles());
        let n = &b.a.notes[0];
        assert_eq!((n.shown.tone, n.shown.link.as_deref(), n.shown.fix.as_deref()), (NoteTone::Info, Some("CLAUDE.md:4"), None));
        assert_eq!(n.shown.quotes, ["Installa zod per la validazione"]);
        assert!(n.shown.message.contains("Non aggiungere dipendenze esterne"), "{}", n.shown.message);
        let link = n.link.as_ref().expect("collegamento");
        assert_eq!((link.path.as_str(), link.line), ("CLAUDE.md", 3));
        assert!(b.a.marks().is_empty(), "è un'informazione: niente segno");
        assert_eq!(b.a.edit(0), None);
    }

    #[test]
    fn instructions_come_from_the_workspace_or_from_the_folder_of_the_agent() {
        let root = |ws: &str, cwd: &str| instructions_root(Path::new(ws), Path::new(cwd)).to_string_lossy().into_owned();
        assert_eq!(root("C:/dev/app", "C:/dev/app"), "C:/dev/app");
        assert_eq!(root("C:/dev/app", "c:\\Dev\\app\\web\\"), "C:/dev/app");
        assert_eq!(root("C:/dev/app", "C:/dev/app-worktree"), "C:/dev/app-worktree");
        assert_eq!(root("C:/dev/app", ""), "C:/dev/app");
        assert_eq!(root("", "C:/dev/app"), "C:/dev/app");
    }

    #[test]
    fn an_answer_of_the_agent_or_an_attachment_gives_pronouns_a_meaning() {
        let mut conv = Conversation::default();
        conv.send(UserMessage::text("ciao"), 1);
        assert!(!has_answer(&conv));
        conv.apply(ChatEvent::TextDone { item: "m".into(), text: Some("Ecco il parser.".into()) }, 2);
        assert!(has_answer(&conv));
    }

    #[test]
    fn a_secret_is_covered_in_the_notes() {
        let mut secrets = KnownSecrets::new();
        secrets.push("DB_PASSWORD", "estate2024");
        let text = "Usa la password estate2024. Usa la password estate2024.";
        let second = 28..54;
        let f = Finding {
            kind: FindingKind::Repetition,
            range: second,
            other: Some(0..26),
            certain: false,
            reason: "Dice la stessa cosa di «Usa la password estate2024».".into(),
            rewrite: None,
            fixes: Vec::new(),
        };
        let p = chat_prose_notes::note(&f, &Facts { text, antecedent: false }).expect("nota");
        let n = Note::new(p, Some(f), text, &secrets).expect("nota");
        assert_eq!(n.shown.quotes.len(), 2);
        assert!(!format!("{:?}", n.shown).contains("estate2024"), "{:?}", n.shown);
    }

    // ---- Il campo cambia ----

    #[test]
    fn a_note_goes_away_when_its_sentence_changes_and_the_others_stay() {
        let tests = "Aggiungi i test del parser.\nCorreggi il titolo della pagina.\nAggiungi i test del parser.";
        let mut b = Bench::new(&format!("{DEPS}\n{tests}"));
        b.press();
        assert_eq!(b.titles(), ["Richieste in contrasto", "Richiesta ripetuta"]);
        // Una frase in cima, con lettere accentate: le note e i segni si spostano.
        b.write(&format!("È urgente.\n{DEPS}\n{tests}"));
        assert_eq!(b.a.notes.len(), 2);
        assert_eq!(under(&b, MarkStyle::Line), ["Installa zod per la validazione", "Non aggiungere dipendenze"]);
        // Cambia una delle due frasi del contrasto.
        b.write(&format!("È urgente.\n{}\n{tests}", DEPS.replace("Installa zod", "Installa subito zod")));
        assert_eq!(b.titles(), ["Richiesta ripetuta"]);
        assert!(under(&b, MarkStyle::Line).is_empty());
        // Rimetterla com'era non basta: serve il tasto.
        b.write(&format!("{DEPS}\n{tests}"));
        assert_eq!(b.a.notes.len(), 1);
        b.press();
        assert_eq!(b.a.notes.len(), 2);
    }

    #[test]
    fn writing_while_the_analyst_reads_drops_its_answer() {
        let mut b = Bench::new(GROUP);
        b.press();
        let late = b.reply(("cliente", "regione"), "contrasto");
        b.write(&format!("{GROUP} Scrivi i test del parser."));
        assert_eq!(b.a.status().as_deref(), Some("Analisi interrotta: ripremi «Analizza la prosa» per le altre note"));
        assert!(!b.answer(late), "risposta per un testo cambiato");
        assert!(b.a.notes.is_empty());
        // Svuotare il campo non lascia scritte.
        b.write("");
        assert_eq!(b.a.status(), None);
    }

    #[test]
    fn sending_does_not_wait_for_the_analysis() {
        let mut view = View::default();
        view.composer.insert(GROUP);
        assert_eq!(field_text(&view), None, "riquadro chiuso");
        view.monk.open();
        assert_eq!(field_text(&view).as_deref(), Some(GROUP));
        let mut b = Bench::new(GROUP);
        b.press();
        assert!(b.a.judge.waiting().is_some());
        // L'invio prende il testo e chiude il riquadro: l'analisi si dimentica con la sua richiesta.
        assert_eq!(view.composer.take().as_deref(), Some(GROUP));
        view.monk.close();
        assert_eq!(field_text(&view), None);
        let late = b.reply(("cliente", "regione"), "contrasto");
        assert_eq!(b.a.judge.pause(), (Some(1), true));
        assert!(!b.answer(late));
        // Lo stesso mentre si riscrive un messaggio in coda.
        view.monk.open();
        view.composer.start_edit("u1", "in coda");
        assert_eq!(field_text(&view), None);
    }

    #[test]
    fn another_analyst_is_asked_only_by_a_new_press() {
        let mut b = Bench::new(GROUP);
        b.press();
        // Come `App::chat_prose_analyst_changed`.
        assert_eq!(b.a.judge.reset(), Some(1));
        b.a.interrupted = true;
        b.a.stop();
        b.run();
        assert_eq!(b.sent.len(), 1);
        assert!(b.a.status().is_some_and(|s| s.starts_with("Analisi interrotta")));
        b.press();
        assert_eq!(b.sent.len(), 2);
    }

    #[test]
    fn words_still_unknown_are_waited_for() {
        let mut b = Bench::new("Non aggiungere dipendnze. Installa zod per la validazione.");
        let secrets = KnownSecrets::new();
        assert_eq!(b.a.start(source(&b.field.text()), PathBuf::new()), None);
        assert!(b.a.run(&With { words: &Waiting, rules: &[], secrets: &secrets, home: None, now: b.now }));
        assert!(b.a.waits_words() && b.a.notes.is_empty());
        assert_eq!(b.a.status().as_deref(), Some("SmallMonk sta leggendo…"));
        b.a.reading = None;
        b.run();
        assert!(!b.a.waits_words());
    }

    // ---- Pulsanti ----

    #[test]
    fn the_exception_is_written_in_the_ban_and_solves_the_contrast() {
        let mut b = Bench::new(DEPS);
        b.press();
        let label = b.a.notes[0].shown.fix.clone().expect("pulsante");
        assert!(label.starts_with("Aggiungi «tranne"), "{label}");
        // Anche se intanto si è scritto altro sopra.
        b.field.go_to_byte(0);
        b.field.insert("Aggiorna la modalità scura. ");
        b.sync();
        b.fix(0);
        let text = b.field.text();
        assert!(text.starts_with("Aggiorna la modalità scura. Non aggiungere dipendenze, tranne "), "{text}");
        assert!(b.a.notes.is_empty(), "la frase del divieto è cambiata");
        b.press();
        assert!(b.a.notes.is_empty(), "{:?}", b.titles());
        b.field.undo();
        assert_eq!(b.field.text(), format!("Aggiorna la modalità scura. {DEPS}"), "un solo annulla");
    }

    #[test]
    fn a_repeated_sentence_can_be_removed() {
        let mut b = Bench::new(TWICE);
        b.press();
        assert_eq!((b.titles(), b.a.notes[0].shown.fix.as_deref()), (vec!["Richiesta ripetuta"], Some("Togli questa frase")));
        b.fix(0);
        assert_eq!(b.field.text(), "Aggiungi i test del parser.\nRinomina `total` in `amount`.");
        assert!(b.a.notes.is_empty() && b.a.marks().is_empty());
    }

    #[test]
    fn a_vague_verb_can_be_replaced() {
        let mut b = Bench::new("Ottimizza la query.");
        b.press();
        assert_eq!(b.titles(), ["Verbi vaghi"]);
        assert_eq!((b.a.notes[0].shown.fix.as_deref(), b.a.notes[0].shown.quotes.as_slice()), (Some("Applica"), &["Ottimizza la query".to_string()][..]));
        // I consigli di stile non segnano il testo (`MarkKind::for_note`): il punto si vede aprendo la nota.
        assert!(b.a.marks().is_empty());
        assert_eq!(b.a.go(0, 0), Some(0));
        assert_eq!(under(&b, MarkStyle::Outline), ["Ottimizza"]);
        b.fix(0);
        assert_eq!(b.field.text(), "Rendi più efficiente la query.");
        assert!(b.a.notes.is_empty());
    }

    #[test]
    fn an_ignored_note_does_not_come_back_with_the_answers() {
        let mut b = Bench::new(&format!("{GROUP}\n{DEPS}"));
        b.press();
        assert_eq!(b.a.notes.len(), 1);
        b.a.ignore(0);
        b.a.ignore(7);
        assert!(b.a.notes.is_empty() && b.a.marks().is_empty());
        assert!(b.answer(b.reply(("cliente", "regione"), "contrasto")));
        assert_eq!(b.a.notes.len(), 1, "solo quella dell'analista: {:?}", b.titles());
        assert_eq!(b.a.notes[0].shown.quotes[0], "Raggruppa la query per cliente");
        // Finché il riquadro è aperto vale anche per la prossima pressione.
        b.press();
        assert_eq!(b.a.notes.len(), 1);
    }

    #[test]
    fn a_click_brings_the_field_to_the_sentence() {
        let mut b = Bench::new(DEPS);
        b.press();
        assert_eq!(b.a.go(0, 0), Some(0), "la prima frase citata è la prima del testo");
        assert_eq!(under(&b, MarkStyle::Outline), ["Installa zod per la validazione", "Non aggiungere dipendenze"]);
        assert_eq!(b.a.go(0, 1), DEPS.find("Installa"));
        assert_eq!((b.a.go(0, 2), b.a.go(4, 0)), (None, None));
        // Una nota che se ne va porta via il suo contorno.
        b.write(&DEPS.replace("zod", "yup"));
        assert!(b.a.marks().is_empty());
    }
}
