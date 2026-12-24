//! Finestra del prompt: analisi della prosa (frasi in contrasto, ripetute o senza riferimento).
//!
//! Le regole stanno in `entity::prompt::prose` e il modello in `boundary::system::prose`; qui si
//! tiene quello che è già calcolato, si danno al modello e ai dizionari le domande dell'ultima
//! analisi e si gestisce il modello dalle impostazioni. Le note le scrive `prompt_prose_notes.rs`, i
//! confronti con i file di istruzioni `prompt_prose_rules.rs`.
//!
//! Niente fa aspettare la finestra: l'analisi usa le risposte che ci sono e si rifà quando ne
//! arrivano altre ([`App::prompt_prose_arrived`]). A funzione spenta non si calcola niente e non
//! resta niente in memoria.

use std::collections::HashSet;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::App;
use super::prompt_conflicts_glue;
use super::prompt_glue::NoteDo;
use super::prompt_prose_notes::{self, Against, Facts, ProseNote, shifted};
use super::prompt_prose_rules::{self, RuleFile, RulesState};
use crate::boundary::platform::window::PromptColors;
use crate::boundary::system::index::FilesMark;
use crate::boundary::system::prose::models::{FILES, megabytes, total};
use crate::boundary::system::prose::worker::ProseModel;
use crate::boundary::ui::explorer::{PromptAnalysis, PromptSetting};
use crate::control::input::Wake;
use crate::entity::i18n::{Lang, fill, tr};
use crate::entity::nli::ModelState;
use crate::entity::nli::profile::Profile;
use crate::entity::prompt::lint;
use crate::entity::prompt::prose::{Clause, Finding, Judge, Sentence, analyze};
use crate::entity::prompt::review;
use crate::entity::prompt::secret::KnownSecrets;
use crate::entity::prompt::spell::Spell;

const CONFIRM_TEXT: &str = "Per trovare le frasi in contrasto si scarica un modello di {} MB (MiniLMv2, licenza MIT, da GitHub).\n\nMentre lavora usa circa 125 MB di memoria e la libera dopo un minuto. I testi restano sul computer.\n\nSenza il modello funzionano le sole regole.";

/// Un'analisi più lenta di così non si rifà a ogni pausa nella scrittura, ma alla fine di quella
/// delle note trattenute.
const SLOW: Duration = Duration::from_millis(25);
/// File del progetto di cui si ricordano i nomi.
const MAX_NAMED_FILES: usize = 20_000;

/// Da cosa dipendono le frasi di un testo: se è uguale non si rileggono.
#[derive(Clone, Debug, PartialEq)]
struct TextKey {
    text: String,
    material: Vec<Range<usize>>,
    lang: Lang,
    /// Dizionario personale e parole ignorate.
    words: Vec<String>,
    /// Vedi [`Names::version`].
    names: u64,
}

/// Frasi e proposizioni di un testo.
struct Reading {
    key: TextKey,
    sentences: Vec<Sentence>,
    clauses: Vec<Clause>,
}

/// Risultati, con quello da cui dipendono oltre alle frasi.
struct Judged {
    text: String,
    profile: Profile,
    attached: bool,
    rules: Vec<Arc<RuleFile>>,
    /// Sono arrivate risposte nuove: i risultati restano a vista ma si rifanno.
    stale: bool,
    findings: Vec<Finding>,
    against: Vec<Against>,
}

/// Nomi dei file e delle cartelle del progetto, che non sono errori di scrittura.
#[derive(Default)]
struct Names {
    mark: Option<FilesMark>,
    set: HashSet<String>,
    /// Cambia quando cambia l'insieme, non a ogni file creato.
    version: u64,
}

impl Names {
    fn update(&mut self, mark: Option<FilesMark>, files: &[String]) {
        if self.mark == mark {
            return;
        }
        self.mark = mark;
        let set = names_of(files);
        if set != self.set {
            self.set = set;
            self.version += 1;
        }
    }
}

/// Le parole dei percorsi, in minuscolo: `prompt`, `glue`, `prompt_glue` da `src/prompt_glue.rs`.
fn names_of(files: &[String]) -> HashSet<String> {
    let mut out = HashSet::new();
    for part in files.iter().take(MAX_NAMED_FILES).flat_map(|f| f.split('/')) {
        let stem = part.split('.').find(|s| !s.is_empty()).unwrap_or(part);
        for word in std::iter::once(stem).chain(stem.split(['_', '-', ' '])) {
            if word.chars().count() > 2 && !out.contains(word) {
                out.insert(word.to_lowercase());
            }
        }
    }
    out
}

/// Stato dell'analisi della prosa.
#[derive(Default)]
pub(super) struct ProseState {
    model: ProseModel,
    /// Cartella del modello in uso (vuota: quello scaricato); `None` a funzione spenta.
    source: Option<String>,
    names: Names,
    rules: RulesState,
    results: Results,
}

/// Una richiesta di analisi.
struct Request {
    key: TextKey,
    /// C'è almeno un allegato.
    attached: bool,
    rules: Vec<Arc<RuleFile>>,
    profile: Profile,
    /// Da fare comunque adesso.
    now: bool,
}

/// Risultati dell'ultima analisi e quello da cui vengono.
#[derive(Default)]
struct Results {
    reading: Option<Reading>,
    judged: Option<Judged>,
    /// Quanto è costata l'ultima analisi.
    cost: Duration,
    /// L'ultima analisi è rimandata alla fine della pausa.
    postponed: bool,
    /// Frase in cui si sta scrivendo mentre un'analisi aspetta.
    waiting: Option<Range<usize>>,
}

impl Results {
    /// Risultati per il testo della richiesta: quelli già pronti se non è cambiato niente, altrimenti
    /// da capo. `read` dà frasi e proposizioni, e si chiama solo se il testo è cambiato.
    fn get(
        &mut self,
        request: Request,
        judge: &dyn Judge,
        read: impl FnOnce() -> (Vec<Sentence>, Vec<Clause>),
    ) -> (Vec<Finding>, Vec<Against>) {
        self.postponed = false;
        let same_text = self.reading.as_ref().is_some_and(|r| r.key == request.key);
        if let Some(j) = &self.judged {
            let same_rules = j.rules.len() == request.rules.len() && j.rules.iter().zip(&request.rules).all(|(a, b)| Arc::ptr_eq(a, b));
            if same_text && !j.stale && j.attached == request.attached && same_rules && j.profile == request.profile {
                return (j.findings.clone(), j.against.clone());
            }
            if !same_text && !request.now && self.cost > SLOW {
                self.postponed = true;
                return shifted(&j.findings, &j.against, &j.text, &request.key.text);
            }
        }
        let start = Instant::now();
        if !same_text {
            let (sentences, clauses) = read();
            self.reading = Some(Reading { key: request.key, sentences, clauses });
        }
        let Some(reading) = &self.reading else { return Default::default() };
        let material = request.attached || !reading.key.material.is_empty();
        // Prima il prompt: le sue domande al modello passano davanti a quelle sulle regole.
        let found = analyze::from_clauses(reading.sentences.clone(), reading.clauses.clone(), material, judge, &request.profile);
        let (against, _) = prompt_prose_rules::against(&request.rules, &reading.sentences, &reading.clauses, judge, &request.profile);
        self.cost = start.elapsed();
        let results = (found.findings, against);
        self.judged = Some(Judged {
            text: reading.key.text.clone(),
            profile: request.profile,
            attached: request.attached,
            rules: request.rules,
            stale: false,
            findings: results.0.clone(),
            against: results.1.clone(),
        });
        results
    }

    /// Risposte nuove dai dizionari: le frasi che le aspettavano si rileggono.
    fn words_arrived(&mut self) {
        if self.reading.as_ref().is_some_and(|r| r.sentences.iter().any(|s| s.pending)) {
            // Il testo è lo stesso, ma va letto di nuovo.
            self.reading = None;
            self.cost = Duration::ZERO;
        }
    }

    /// Risposte nuove dal modello, o modello cambiato.
    fn answers_arrived(&mut self) {
        if let Some(j) = &mut self.judged {
            j.stale = true;
        }
    }

    /// Un'analisi rimandata aspetta: ricorda la frase in cui si sta scrivendo.
    fn wait(&mut self, text: &str, cursor: usize) -> bool {
        let waits = std::mem::take(&mut self.postponed);
        self.waiting = waits.then(|| review::current_sentence(text, cursor));
        waits
    }

    /// Il cursore è uscito dalla frase in cui si scriveva mentre un'analisi aspettava.
    fn left(&self, text: &str, cursor: usize) -> bool {
        self.waiting.as_ref().is_some_and(|s| review::current_sentence(text, cursor) != *s)
    }
}

impl ProseState {
    /// Vedi [`Results::words_arrived`].
    pub(super) fn words_arrived(&mut self) {
        self.results.words_arrived();
    }

    /// Vedi [`Results::wait`].
    pub(super) fn wait(&mut self, text: &str, cursor: usize) -> bool {
        self.results.wait(text, cursor)
    }

    /// Vedi [`Results::left`].
    pub(super) fn left(&self, text: &str, cursor: usize) -> bool {
        self.results.left(text, cursor)
    }

    /// Funzione spenta: via modello, thread e tutto quello che è in memoria.
    fn off(&mut self) {
        self.model.cancel_download();
        self.model.unload();
        self.source = None;
        self.names = Names::default();
        self.rules = RulesState::default();
        self.results = Results::default();
    }
}

/// Risposta alla conferma della prima accensione.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ProseChoice {
    Download,
    RulesOnly,
    Cancel,
}

/// Accendere l'analisi senza modello chiede conferma.
pub(super) fn needs_confirm(key: &PromptSetting, value: &str, model: &ModelState) -> bool {
    *key == PromptSetting::Prose && value == "1" && *model == ModelState::Absent
}

/// Pulsante scelto nella conferma (Esc o chiusura = Annulla).
fn confirm_choice(button: Option<usize>) -> ProseChoice {
    match button {
        Some(0) => ProseChoice::Download,
        Some(1) => ProseChoice::RulesOnly,
        _ => ProseChoice::Cancel,
    }
}

/// Peso del modello da scaricare, in MB.
fn model_megabytes() -> String {
    megabytes(total(FILES)).to_string()
}

/// La cartella di `prompt_nli_dir`, se c'è.
fn local_dir(setting: &str) -> Option<PathBuf> {
    let dir = setting.trim();
    (!dir.is_empty()).then(|| PathBuf::from(dir))
}

impl App {
    // ---- Analisi ----

    /// Note della prosa di `text` (il «Prima» senza sezioni vuote), fuori da `material`. Quello che
    /// dizionari e modello non sanno ancora si chiede in sottofondo. Con `now` falso un testo lungo
    /// si rilegge alla fine della pausa.
    pub(super) fn prompt_prose_found(
        &mut self,
        text: &str,
        material: &[Range<usize>],
        files: &[String],
        ctx: &lint::Context,
        now: bool,
    ) -> (Vec<ProseNote>, Vec<Against>) {
        self.prompt_prose_align();
        if !self.config.prompt_prose || text.trim().is_empty() || (ctx.answering_question && lint::is_short_answer(text)) {
            return Default::default();
        }
        let tab = self.tabs.get(self.active);
        let mark = tab.and_then(|t| self.idx.registry.snapshot(Path::new(&t.cwd))).map(|s| s.files_mark());
        self.prose.names.update(mark, files);
        let ignored = tab.map(|t| t.settings.spell_ignored.iter().cloned().collect::<Vec<_>>()).unwrap_or_default();
        let dictionary = self.config.spell_dictionary.clone();
        let lang = Lang::from_id(&self.config.language);
        let waker = self.win.waker();
        let rules = if prompt_conflicts_glue::is_disabled(&ctx.disabled) {
            Vec::new()
        } else {
            let waker = waker.clone();
            self.prose.rules.ready(self.prompt.conflicts.files(), lang, move || waker.wake(Wake::Prose))
        };
        let attached = !self.prompt.attach.list.is_empty();
        let key = TextKey {
            text: text.to_string(),
            material: material.to_vec(),
            lang,
            words: [dictionary.as_slice(), &ignored].concat(),
            names: self.prose.names.version,
        };
        let request = Request { key, attached, rules, profile: self.prose.model.profile(), now };
        let (names, speller) = (&self.prose.names.set, self.prompt.spelling.speller());
        let read = || {
            // Le correzioni servono anche a chi ha spento le note dell'ortografia.
            let spell = Spell::new(lang, true, dictionary, ignored);
            analyze::read(text, material, lang, &spell, speller, &|word| names.contains(&word.to_lowercase()))
        };
        let (findings, against) = self.prose.results.get(request, &self.prose.model, read);
        self.prompt_spell_flush();
        self.prose.model.flush(move || waker.wake(Wake::Prose));
        let antecedent = attached || ctx.last_reply.is_some_and(|r| !r.trim().is_empty());
        (prompt_prose_notes::notes(&findings, &Facts { text, lang: ctx.lang, disabled: &ctx.disabled, antecedent }), against)
    }

    /// Mette le note della prosa fra le altre, senza doppioni e senza valori segreti.
    pub(super) fn prompt_prose_add(
        &mut self,
        analysis: &mut PromptAnalysis,
        actions: &mut Vec<NoteDo>,
        (mut notes, against): (Vec<ProseNote>, Vec<Against>),
        secrets: &KnownSecrets,
    ) {
        let home = crate::control::workspace::home();
        notes.extend(prompt_prose_notes::against_notes(&against, &analysis.notes, Some(Path::new(&home))));
        prompt_prose_notes::merge(analysis, actions, notes, secrets);
    }

    /// Risposte del modello, regole dei file o avanzamento del download: si rifà l'analisi se può
    /// cambiare, e si aggiorna il pannello delle impostazioni.
    pub(super) fn prompt_prose_arrived(&mut self) {
        let rules = self.prose.rules.arrived();
        if self.prose.model.take_news() | rules {
            self.prose.results.answers_arrived();
            if self.config.prompt_prose {
                self.prompt_analyze_data();
            }
        }
        if self.prompt_settings_sync() {
            self.invalidate();
            self.dock_invalidate();
        }
    }

    // ---- Modello ----

    /// Allinea il modello alle impostazioni: lo sceglie all'accensione e quando cambia la cartella,
    /// libera tutto quando la funzione si spegne.
    pub(super) fn prompt_prose_align(&mut self) {
        let wanted = self.config.prompt_prose.then(|| self.config.prompt_nli_dir.trim());
        if self.prose.source.as_deref() == wanted {
            return;
        }
        match wanted {
            Some(dir) => {
                self.prose.source = Some(dir.to_string());
                self.prose.model.set_source(local_dir(dir));
            }
            None => {
                self.prose.off();
                // I dizionari restano solo se servono alle note dell'ortografia.
                if !(self.config.prompt_spell_check && self.config.spell_check) {
                    self.prompt.spelling.reset();
                }
            }
        }
    }

    /// Prima di chiedere se scaricare: il modello può esserci già.
    pub(super) fn prompt_prose_look(&mut self) {
        if !self.config.prompt_prose {
            self.prose.model.set_source(local_dir(&self.config.prompt_nli_dir));
        }
    }

    pub(super) fn prompt_prose_model_state(&self) -> ModelState {
        self.prose.model.state()
    }

    /// «Scarica» e «Riprova». Con una cartella scelta in `config.toml` si rilegge quella.
    pub(super) fn prompt_prose_download(&mut self) {
        match local_dir(&self.config.prompt_nli_dir) {
            Some(dir) => self.prose.model.set_source(Some(dir)),
            None => {
                let waker = self.win.waker();
                self.prose.model.download(move || waker.wake(Wake::Prose));
            }
        }
        self.prompt_prose_arrived();
    }

    pub(super) fn prompt_prose_cancel(&mut self) {
        self.prose.model.cancel_download();
        self.prompt_settings_sync();
    }

    /// «Elimina modello», dopo conferma.
    pub(super) fn prompt_prose_delete(&mut self) {
        let text = fill("Libera {} MB su disco. Restano le sole regole; il modello si può scaricare di nuovo.", &[&model_megabytes()]);
        if !self.win.confirm(tr("Eliminare il modello scaricato?"), &text, tr("Elimina"), self.prompt_prose_colors()) {
            return;
        }
        if let Err(why) = self.prose.model.delete() {
            self.status_msg = why;
        }
        self.prompt_prose_arrived();
    }

    fn prompt_prose_colors(&self) -> PromptColors {
        let t = self.theme;
        PromptColors { bg: t.mantle, fg: t.fg, muted: t.muted, field: t.surface, accent: t.accent, warn: t.warn, err: t.err }
    }

    /// Conferma della prima accensione: «Scarica», «Solo regole» o «Annulla».
    pub(super) fn prompt_prose_ask(&mut self) -> ProseChoice {
        let text = fill(CONFIRM_TEXT, &[&model_megabytes()]);
        confirm_choice(self.win.choose(&text, &["Scarica", "Solo regole", "Annulla"], self.prompt_prose_colors()))
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use super::super::prompt_prose_rules::tests::{ban_push, rule_file};
    use super::*;
    use crate::entity::i18n::t_str;
    use crate::entity::nli::{Judgement, Scores};
    use crate::entity::prompt::prose::analyze::sample::*;
    use crate::entity::prompt::prose::{Answer, FindingKind};

    // ---- Risultati già pronti ----

    fn no_deps() -> B {
        c("Non aggiungere dipendenze").verb("aggiungere", Action::Add).ban().obj("dipendenze", "dipendenza", &[], F, P)
    }

    fn install_zod() -> B {
        c("Installa zod per la validazione").verb("installare", Action::Add).tech("zod")
    }

    fn rename() -> B {
        c("Rinomina il campo total").verb("rinominare", Action::Mutate).obj("il campo total", "campo", &["total"], M, S)
    }

    /// Analisi dello stesso testo più volte, contando le letture.
    struct Bench {
        results: Results,
        reads: Cell<usize>,
        judge: Asked,
    }

    /// Modello finto: `None` finché non ha risposto.
    #[derive(Default)]
    struct Asked(RefCell<Option<Judgement>>, Cell<usize>);

    impl Judge for Asked {
        fn compare(&self, _: &str, _: &str) -> Answer<Judgement> {
            self.1.set(self.1.get() + 1);
            self.0.borrow().map_or(Answer::Pending, Answer::Ready)
        }
    }

    fn request(parts: &[B]) -> Request {
        let key = TextKey { text: doc(parts).0, material: Vec::new(), lang: Lang::It, words: Vec::new(), names: 0 };
        Request { key, attached: false, rules: Vec::new(), profile: Profile::default(), now: false }
    }

    impl Bench {
        fn new() -> Self {
            Self { results: Results::default(), reads: Cell::new(0), judge: Asked::default() }
        }

        fn run(&mut self, parts: &[B], request: Request) -> (Vec<Finding>, Vec<Against>) {
            let reads = &self.reads;
            self.results.get(request, &self.judge, || {
                reads.set(reads.get() + 1);
                let (_, sentences, clauses) = doc(parts);
                (sentences, clauses)
            })
        }
    }

    #[test]
    fn the_same_text_is_read_and_judged_once() {
        let mut b = Bench::new();
        let parts = [no_deps(), rename(), install_zod()];
        let (first, _) = b.run(&parts, request(&parts));
        assert!(first.iter().any(|f| f.kind == FindingKind::Contrast && f.certain), "{first:?}");
        let asked = b.judge.1.get();
        for _ in 0..3 {
            assert_eq!(b.run(&parts, request(&parts)).0, first);
        }
        assert_eq!((b.reads.get(), b.judge.1.get()), (1, asked));
        // Un profilo o un allegato diverso rifanno i confronti, non la lettura.
        let profile = Profile { max_pairs: 7, ..Profile::default() };
        b.run(&parts, Request { profile, ..request(&parts) });
        b.run(&parts, Request { attached: true, ..request(&parts) });
        assert_eq!(b.reads.get(), 1);
        // Parole del dizionario, nomi del progetto e testo sì.
        for change in [
            |k: &mut TextKey| k.words.push("zod".into()),
            |k: &mut TextKey| k.names = 4,
            |k: &mut TextKey| k.text.push('!'),
            |k: &mut TextKey| k.material.push(0..3),
        ] {
            let (reads, mut changed) = (b.reads.get(), request(&parts));
            change(&mut changed.key);
            b.run(&parts, changed);
            assert_eq!(b.reads.get(), reads + 1);
        }
    }

    #[test]
    fn new_answers_of_the_model_redo_only_the_comparisons() {
        // Le regole da sole non vedono niente: decide il modello.
        let parts = ["Indenta la query con i tab", "Indenta la query con gli spazi"]
            .map(|t| c(t).verb("indentare", Action::Other).obj("la query", "query", &[], F, S));
        let mut b = Bench::new();
        b.run(&parts, request(&parts));
        let asked = b.judge.1.get();
        assert!(asked > 0, "la coppia non è arrivata al modello");
        *b.judge.0.borrow_mut() = Some(Judgement { forward: contradicts(), backward: contradicts() });
        b.run(&parts, request(&parts));
        assert_eq!(b.judge.1.get(), asked, "senza risposte nuove non si rifà niente");
        b.results.answers_arrived();
        let (found, _) = b.run(&parts, request(&parts));
        assert!(found.iter().any(|f| f.kind == FindingKind::Contrast), "{found:?}");
        assert_eq!(b.reads.get(), 1);
    }

    fn contradicts() -> Scores {
        Scores { entailment: 0.0, neutral: 0.01, contradiction: 0.99 }
    }

    #[test]
    fn answers_of_the_dictionaries_reread_only_waiting_sentences() {
        let mut b = Bench::new();
        let parts = [no_deps(), install_zod()];
        b.run(&parts, request(&parts));
        b.results.words_arrived();
        b.run(&parts, request(&parts));
        assert_eq!(b.reads.get(), 1);
        let waiting = [no_deps(), install_zod().waiting()];
        b.run(&waiting, Request { now: true, ..request(&[no_deps(), install_zod(), rename()]) });
        assert_eq!(b.reads.get(), 2);
        // Anche se l'ultima analisi era lenta: è lo stesso testo.
        b.results.cost = SLOW * 4;
        b.results.words_arrived();
        b.run(&waiting, request(&[no_deps(), install_zod(), rename()]));
        assert_eq!(b.reads.get(), 3);
    }

    #[test]
    fn a_slow_analysis_waits_for_the_pause() {
        let mut b = Bench::new();
        let (before, after) = ([no_deps(), install_zod()], [no_deps(), install_zod(), rename()]);
        let (first, _) = b.run(&before, request(&before));
        assert_eq!(first.len(), 1);
        b.results.cost = SLOW * 2;
        // I risultati di prima restano a vista.
        let (kept, _) = b.run(&after, request(&after));
        assert_eq!((b.reads.get(), &kept), (1, &first));
        let text = doc(&after).0;
        assert!(b.results.wait(&text, text.len()));
        assert!(!b.results.wait(&text, text.len()), "si consuma");
        b.run(&after, request(&after));
        assert!(b.results.wait(&text, text.len()));
        assert!(!b.results.left(&text, text.len()) && b.results.left(&text, 2), "uscire dalla frase la fa ripartire");
        // Alla fine della pausa si rifà.
        b.run(&after, Request { now: true, ..request(&after) });
        assert_eq!(b.reads.get(), 2);
        assert!(!b.results.wait(&text, text.len()) && !b.results.left(&text, 2));
        // Una veloce non aspetta.
        b.results.cost = Duration::from_millis(3);
        b.run(&before, request(&before));
        assert_eq!(b.reads.get(), 3);
    }

    #[test]
    fn rules_of_the_files_are_compared_and_followed() {
        let mut b = Bench::new();
        let parts = [c("Fai push").verb("fare", Action::Deliver).obj("push", "push", &[], M, S)];
        assert!(b.run(&parts, request(&parts)).1.is_empty());
        let rules = vec![rule_file("CLAUDE.md", &[ban_push()])];
        let (_, against) = b.run(&parts, Request { rules: rules.clone(), ..request(&parts) });
        assert_eq!(against.iter().map(|a| a.rule.as_str()).collect::<Vec<_>>(), ["Non fare push"]);
        // File riletto: stesso testo del prompt, confronto nuovo.
        let changed = vec![rule_file("CLAUDE.md", &[no_deps()])];
        assert!(b.run(&parts, Request { rules: changed, ..request(&parts) }).1.is_empty());
        assert_eq!(b.reads.get(), 1);
    }

    #[test]
    fn names_of_the_project_are_words() {
        let files = ["src/control/app/prompt_glue.rs", "docs/kb/README.md", ".github/dependabot.yml", "a/b.c"].map(String::from);
        let mut names = Names::default();
        names.update(None, &files);
        assert_eq!(names.version, 0, "senza indice nuovo non si ricalcola");
        let set = names_of(&files);
        for word in ["src", "control", "prompt_glue", "prompt", "glue", "readme", "github", "dependabot"] {
            assert!(set.contains(word), "{word}");
        }
        assert!(!set.contains("a") && !set.contains("rs"));
    }

    // ---- Accensione e modello ----

    #[test]
    fn turned_off_nothing_stays() {
        let mut s = ProseState { source: Some(String::new()), ..Default::default() };
        let parts = [no_deps(), install_zod()];
        s.results.get(request(&parts), &crate::entity::prompt::prose::NoJudge, || {
            let (_, sentences, clauses) = doc(&parts);
            (sentences, clauses)
        });
        s.off();
        assert!(s.source.is_none() && s.results.reading.is_none() && s.results.judged.is_none() && s.names.set.is_empty());
        assert!(!s.model.is_loaded());
    }

    #[test]
    fn confirm_only_when_turning_on_without_the_model() {
        assert!(needs_confirm(&PromptSetting::Prose, "1", &ModelState::Absent));
        assert!(!needs_confirm(&PromptSetting::Prose, "0", &ModelState::Absent));
        assert!(!needs_confirm(&PromptSetting::Templates, "1", &ModelState::Absent));
        for state in [
            ModelState::Downloading { done: 0, total: 1 },
            ModelState::Ready { bytes: 1 },
            ModelState::Local("x".into()),
            ModelState::Failed("x".into()),
        ] {
            assert!(!needs_confirm(&PromptSetting::Prose, "1", &state), "{state:?}");
        }
    }

    #[test]
    fn confirm_buttons_and_escape() {
        assert_eq!(confirm_choice(Some(0)), ProseChoice::Download);
        assert_eq!(confirm_choice(Some(1)), ProseChoice::RulesOnly);
        assert_eq!(confirm_choice(Some(2)), ProseChoice::Cancel);
        assert_eq!(confirm_choice(None), ProseChoice::Cancel);
    }

    #[test]
    fn confirm_text_has_the_real_size_and_a_translation() {
        assert_eq!(model_megabytes(), "90");
        let en = t_str(Lang::En, CONFIRM_TEXT);
        assert_ne!(en, CONFIRM_TEXT);
        for text in [CONFIRM_TEXT, en] {
            assert!(text.contains("{} MB") && text.contains("MIT") && text.contains("125 MB"), "{text}");
        }
    }

    #[test]
    fn the_folder_of_the_model_is_optional() {
        assert_eq!(local_dir("  "), None);
        assert_eq!(local_dir(" C:/m "), Some(PathBuf::from("C:/m")));
    }
}
