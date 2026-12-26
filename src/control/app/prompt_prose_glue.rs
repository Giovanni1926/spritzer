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
use crate::entity::prompt::spell::{Lexicon, Spell};

const CONFIRM_TEXT: &str = "Per trovare le frasi in contrasto si scarica da GitHub il modello SmallMonk, {} MB. Deriva da mDeBERTa di Microsoft ed è solo per uso non commerciale.\n\nMentre lavora usa circa 105 MB di memoria e la libera dopo un minuto. I testi restano sul computer.\n\nSenza il modello funzionano le sole regole.";

/// Un'analisi più lenta di così non si rifà a ogni pausa nella scrittura, ma alla fine di quella
/// delle note trattenute.
const SLOW: Duration = Duration::from_millis(25);
/// Lo stesso per il solo confronto con i file di istruzioni, che dà note informative.
const SLOW_RULES: Duration = Duration::from_millis(8);
/// Testo scritto (byte, senza il materiale) e proposizioni che si leggono al massimo: il confronto
/// cresce con il quadrato delle proposizioni e gira sul thread della finestra.
const MAX_WRITTEN: usize = 24_000;
const MAX_CLAUSES: usize = 200;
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
    /// `against` viene ancora dal testo di prima: il confronto si fa alla fine della pausa.
    rules_wait: bool,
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

/// Dove fermarsi per leggere al massimo `max` byte fuori da `material`, a fine riga (o parola).
fn reading_end(text: &str, material: &[Range<usize>], max: usize) -> usize {
    let mut skip = material.to_vec();
    skip.sort_by_key(|m| m.start);
    let (mut at, mut left) = (0, max);
    for m in skip {
        let written = m.start.saturating_sub(at);
        if written > left {
            break;
        }
        left -= written;
        at = at.max(m.end);
    }
    let end = at.saturating_add(left);
    if end >= text.len() {
        return text.len();
    }
    let last = |stop: u8| text.as_bytes()[..end].iter().rposition(|b| *b == stop);
    last(b'\n').or_else(|| last(b' ')).unwrap_or(0)
}

/// Frasi e proposizioni di un prompt, entro i limiti di lunghezza.
fn read_prompt(
    text: &str,
    material: &[Range<usize>],
    lang: Lang,
    spell: &Spell,
    words: &dyn Lexicon,
    known_name: &dyn Fn(&str) -> bool,
) -> (Vec<Sentence>, Vec<Clause>) {
    let end = reading_end(text, material, MAX_WRITTEN);
    let skip: Vec<Range<usize>> = material.iter().filter(|m| m.start < end).map(|m| m.start..m.end.min(end)).collect();
    let (sentences, mut clauses) = analyze::read(&text[..end], &skip, lang, spell, words, known_name);
    clauses.truncate(MAX_CLAUSES);
    (sentences, clauses)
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
    /// Quanto sono costati l'ultima analisi del prompt e l'ultimo confronto con le regole.
    cost: Duration,
    rules_cost: Duration,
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
        // Confronti con le regole del testo di prima, se quelli di questo devono aspettare.
        let mut old_against = None;
        if let Some(j) = &self.judged {
            let same_rules = j.rules.len() == request.rules.len() && j.rules.iter().zip(&request.rules).all(|(a, b)| Arc::ptr_eq(a, b));
            let same = same_text && !j.stale && j.attached == request.attached && same_rules && j.profile == request.profile;
            if same && !(j.rules_wait && request.now) {
                self.postponed = j.rules_wait;
                return (j.findings.clone(), j.against.clone());
            }
            if !same_text && !request.now && self.cost > SLOW {
                self.postponed = true;
                return shifted(&j.findings, &j.against, &j.text, &request.key.text);
            }
            if (!same_text || j.rules_wait) && !request.now && same_rules && self.rules_cost > SLOW_RULES {
                self.postponed = true;
                old_against = Some(shifted(&[], &j.against, &j.text, &request.key.text).1);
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
        self.cost = start.elapsed();
        let rules_wait = old_against.is_some();
        let against = old_against.unwrap_or_else(|| {
            let start = Instant::now();
            let (against, _) = prompt_prose_rules::against(&request.rules, &reading.sentences, &reading.clauses, judge, &request.profile);
            self.rules_cost = start.elapsed();
            against
        });
        let results = (found.findings, against);
        self.judged = Some(Judged {
            text: reading.key.text.clone(),
            profile: request.profile,
            attached: request.attached,
            rules: request.rules,
            stale: false,
            findings: results.0.clone(),
            against: results.1.clone(),
            rules_wait,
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

    /// Ferma il modello finché si scrive; `true` se aveva domande in sospeso, che l'analisi dopo la
    /// pausa rifà.
    pub(super) fn pause(&mut self) -> bool {
        let waiting = self.model.pause();
        if waiting {
            self.results.answers_arrived();
        }
        waiting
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
            read_prompt(text, material, lang, &spell, speller, &|word| names.contains(&word.to_lowercase()))
        };
        let (findings, against) = self.prose.results.get(request, &self.prose.model, read);
        self.prompt_spell_flush();
        if self.prompt.writing {
            // Il modello usa molta CPU: legge le frasi quando ci si ferma.
            self.prompt.postponed |= self.prose.pause();
        } else {
            self.prose.model.flush(move || waker.wake(Wake::Prose));
        }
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
    use crate::boundary::system::spell::Speller;
    use crate::boundary::ui::explorer::{NoteSeverity, marked_texts};
    use crate::entity::prompt::instruction_conflicts::InstructionFile;
    use crate::entity::prompt::prose::{Answer, FindingKind, NoJudge};
    use crate::entity::prompt::review::Family;
    use crate::entity::prompt::spell::Verdict;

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
        let parts = ["Raggruppa la query per cliente", "Raggruppa la query per regione"]
            .map(|t| c(t).verb("raggruppare", Action::Other).obj("la query", "query", &[], F, S));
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
    fn a_long_comparison_with_the_rules_waits_alone() {
        let mut b = Bench::new();
        let rules = vec![rule_file("CLAUDE.md", &[ban_push()])];
        let push = c("Fai push").verb("fare", Action::Deliver).obj("push", "push", &[], M, S);
        let ask = |parts: &[B]| Request { rules: rules.clone(), ..request(parts) };
        let (before, after) = ([push.clone(), no_deps()], [push, no_deps(), install_zod()]);
        assert_eq!(b.run(&before, ask(&before)).1.len(), 1);
        // La prima analisi prepara le tabelle: qui conta solo il confronto con le regole.
        b.results.cost = Duration::ZERO;
        b.results.rules_cost = SLOW_RULES * 3;
        let text = doc(&after).0;
        // Le note del prompt sono quelle nuove, quelle dei file di prima.
        for _ in 0..2 {
            let (found, against) = b.run(&after, ask(&after));
            assert_eq!((found.len(), against.len()), (1, 1));
            assert!(b.results.wait(&text, text.len()));
        }
        b.results.answers_arrived();
        b.run(&after, ask(&after));
        assert!(b.results.wait(&text, text.len()) && b.results.rules_cost == SLOW_RULES * 3, "aspetta ancora");
        b.run(&after, Request { now: true, ..ask(&after) });
        assert!(!b.results.wait(&text, text.len()) && b.results.rules_cost != SLOW_RULES * 3);
        assert_eq!(b.reads.get(), 2);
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

    // ---- Dal testo all'editor ----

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

    fn text_request(text: &str) -> Request {
        let key = TextKey { text: text.into(), material: Vec::new(), lang: Lang::It, words: Vec::new(), names: 0 };
        Request { key, ..request(&[]) }
    }

    /// Note della finestra per un testo scritto davvero, senza modello.
    fn window(text: &str, results: &mut Results, request: Request, words: &dyn Lexicon) -> (PromptAnalysis, Vec<NoteDo>) {
        let spell = Spell::new(Lang::It, true, Vec::new(), Vec::new());
        let (found, against) =
            results.get(request, &NoJudge, || read_prompt(text, &[], Lang::It, &spell, words, &|_| false));
        let (mut analysis, mut actions) = (PromptAnalysis::default(), Vec::new());
        let mut notes = prompt_prose_notes::notes(&found, &Facts { text, lang: Lang::It, disabled: &[], antecedent: false });
        notes.extend(prompt_prose_notes::against_notes(&against, &[], None));
        prompt_prose_notes::merge(&mut analysis, &mut actions, notes, &KnownSecrets::new());
        (analysis, actions)
    }

    fn look(text: &str) -> (PromptAnalysis, Vec<NoteDo>) {
        window(text, &mut Results::default(), text_request(text), &EveryWord)
    }

    /// Coppie di frasi in contrasto e testo evidenziato nell'editor.
    fn contrasts(text: &str, a: &PromptAnalysis) -> Vec<(String, String)> {
        (0..a.notes.len())
            .filter(|&i| a.notes[i].family == Family::ContrastoRichieste)
            .map(|i| (text[a.other_range(i).expect("coppia")].to_string(), text[a.notes[i].range.clone()].to_string()))
            .collect()
    }

    fn pair(a: &str, b: &str) -> Vec<(String, String)> {
        vec![(a.to_string(), b.to_string())]
    }

    #[test]
    fn written_contrasts_are_highlighted_in_the_editor() {
        let cases = [
            (
                "Non aggiungere dipendenze. Rinomina il campo `total` in `amount`. Installa zod per la validazione.",
                "Non aggiungere dipendenze",
                "Installa zod per la validazione",
            ),
            (
                "Non modificare le API pubbliche.\n\n- Rinomina `total`\n- Cambia le API pubbliche degli ordini",
                "Non modificare le API pubbliche",
                "Cambia le API pubbliche degli ordini",
            ),
            (
                "Do not add new dependencies. Rename the field. Install the zod library.",
                "Do not add new dependencies",
                "Install the zod library",
            ),
            // Con un refuso che cambia il senso.
            ("nn aggiungere dipendenze. Installa zod per la validazione.", "nn aggiungere dipendenze", "Installa zod per la validazione"),
        ];
        for (text, first, second) in cases {
            let (a, _) = look(text);
            assert_eq!(contrasts(text, &a), pair(first, second), "{text}: {:?}", a.notes);
            let marked = marked_texts(&a, text);
            for part in [first, second] {
                assert!(marked.iter().any(|f| f == part), "«{part}» non è segnata: {marked:?}");
            }
        }
        let (a, _) = look(cases[3].0);
        assert!(a.notes[0].message.ends_with("«nn» è letto come «non»."), "{}", a.notes[0].message);
    }

    #[test]
    fn a_plain_prompt_has_no_notes() {
        let text = "Aggiungi il campo `sconto` alla griglia degli ordini. Non modificare le API pubbliche. Scrivi i test del campo.";
        let (a, _) = look(text);
        assert!(a.notes.is_empty() && marked_texts(&a, text).is_empty(), "{:?}", a.notes);
    }

    #[test]
    fn the_buttons_solve_their_note() {
        for text in [
            "Non aggiungere dipendenze. Rinomina il campo `total` in `amount`. Installa zod per la validazione.",
            "Aggiungi i test del parser.\nRinomina `total` in `amount`.\nAggiungi i test del parser.",
        ] {
            let (a, actions) = look(text);
            assert_eq!(a.notes.len(), 1, "{:?}", a.notes);
            let NoteDo::Edit { range, replacement } = &actions[0] else { panic!("{text}: senza pulsante") };
            let mut after = text.to_string();
            after.replace_range(range.clone(), replacement);
            assert!(look(&after).0.notes.is_empty(), "{after}: {:?}", look(&after).0.notes);
        }
    }

    #[test]
    fn dictionary_answers_complete_the_notes() {
        let text = "Non aggiungere dipendnze. Installa zod per la validazione.";
        let (mut speller, mut results) = (Speller::default(), Results::default());
        let (tx, rx) = std::sync::mpsc::channel();
        let (a, _) = window(text, &mut results, text_request(text), &speller);
        assert!(contrasts(text, &a).is_empty(), "la parola sbagliata aspetta il dizionario");
        for _ in 0..4 {
            let tx = tx.clone();
            speller.flush(move || tx.send(()).unwrap_or(()));
            if rx.recv_timeout(Duration::from_secs(30)).is_err() || !speller.take_news() {
                break;
            }
            results.words_arrived();
            let (a, _) = window(text, &mut results, text_request(text), &speller);
            if !contrasts(text, &a).is_empty() {
                assert!(a.notes[0].message.contains("«dipendnze» è letto come «dipendenze»"), "{}", a.notes[0].message);
                return;
            }
        }
        panic!("nessuna nota dopo le risposte dei dizionari");
    }

    #[test]
    fn a_written_rule_of_the_file_becomes_a_note_with_its_line() {
        let mut state = RulesState::default();
        let files = [InstructionFile::new("CLAUDE.md", "# Regole\n\n- Usa cargo per la build.\n- Non aggiungere dipendenze esterne.\n")];
        let (tx, rx) = std::sync::mpsc::channel();
        state.ready(&files, Lang::It, move || tx.send(()).unwrap_or(()));
        rx.recv_timeout(Duration::from_secs(30)).expect("regole lette");
        assert!(state.arrived());
        let rules = state.ready(&files, Lang::It, || {});
        let text = "Rinomina il campo `total`. Installa zod per la validazione.";
        let (a, _) = window(text, &mut Results::default(), Request { rules, ..text_request(text) }, &EveryWord);
        assert_eq!(a.notes.len(), 1, "{:?}", a.notes);
        let n = &a.notes[0];
        assert_eq!((n.family, n.severity), (Family::ConflittoIstruzioni, NoteSeverity::Info));
        assert_eq!(&text[n.range.clone()], "Installa zod per la validazione");
        assert!(n.message.contains("CLAUDE.md:4") && n.message.contains("Non aggiungere dipendenze esterne"), "{}", n.message);
        assert!(a.contrasts.is_empty());
    }

    #[test]
    fn long_texts_are_read_up_to_a_limit() {
        // Il materiale incollato non conta, e ci si ferma a fine riga.
        assert_eq!(reading_end("uno\ndue\ntre", &[], 100), 11);
        assert_eq!(reading_end("uno\ndue\ntre", &[], 9), 7);
        assert_eq!(reading_end("uno\nINCOLLATO\ntre è", &[4..13], 11), 20);
        assert_eq!(reading_end("uno\nINCOLLATO\ntre è", &[4..13], 6), 13);
        assert_eq!(reading_end("una riga sola è lunga", &[], 15), 13);
        assert_eq!(reading_end("a", &[0..1], 0), 1);
        let line = "Aggiungi il campo totale alla griglia.\n";
        let text = format!("Non aggiungere dipendenze.\nInstalla zod per la validazione.\n{}", line.repeat(2000));
        let results = &mut Results::default();
        let (a, _) = window(&text, results, text_request(&text), &EveryWord);
        assert_eq!(contrasts(&text, &a), pair("Non aggiungere dipendenze", "Installa zod per la validazione"));
        assert_eq!(results.reading.as_ref().unwrap().clauses.len(), MAX_CLAUSES);
        // Una richiesta dopo un incollato lungo si legge.
        let log = "riga del log\n".repeat(9000);
        let text = format!("Non aggiungere dipendenze.\n{log}Installa zod per la validazione.");
        let pasted = 27..27 + log.len();
        let spell = Spell::new(Lang::It, true, Vec::new(), Vec::new());
        let (sentences, _) = read_prompt(&text, std::slice::from_ref(&pasted), Lang::It, &spell, &EveryWord, &|_| false);
        assert_eq!(sentences.iter().map(|s| &text[s.range.clone()]).collect::<Vec<_>>(), ["Non aggiungere dipendenze", "Installa zod per la validazione"]);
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
            ModelState::Outdated,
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
            assert!(text.contains("{} MB") && text.contains("mDeBERTa") && text.contains("105 MB") && !text.contains("MIT"), "{text}");
        }
    }

    #[test]
    fn the_folder_of_the_model_is_optional() {
        assert_eq!(local_dir("  "), None);
        assert_eq!(local_dir(" C:/m "), Some(PathBuf::from("C:/m")));
    }

    /// Tutto il giro con il modello vero, dalla cartella alla nota:
    /// `cargo test --release --lib -- prompt_prose --ignored --nocapture`
    #[test]
    #[ignore = "servono i pesi veri (SPRITZER_NLI_DIR)"]
    fn the_real_model_adds_its_notes_and_goes_away() {
        // Coppie che le sole regole non vedono.
        let text = "Indenta la query con i tab. Rispondi in italiano. Ordina la lista per nome. Mostra i totali in alto. \
            Indenta la query con quattro spazi. Rispondi in inglese. Ordina la lista per data. Mostra i totali in basso.";
        let mut s = ProseState { source: Some(String::new()), ..Default::default() };
        s.model.set_source(local_dir(&std::env::var("SPRITZER_NLI_DIR").expect("SPRITZER_NLI_DIR")));
        assert!(matches!(s.model.state(), ModelState::Local(_)), "{:?}", s.model.state());
        s.model.take_news();
        let (tx, rx) = std::sync::mpsc::channel();
        let run = |s: &mut ProseState| {
            let request = Request { profile: s.model.profile(), ..text_request(text) };
            let spell = Spell::new(Lang::It, true, Vec::new(), Vec::new());
            let (found, _) = s.results.get(request, &s.model, || read_prompt(text, &[], Lang::It, &spell, &EveryWord, &|_| false));
            let tx = tx.clone();
            s.model.flush(move || tx.send(()).unwrap_or(()));
            found.into_iter().filter(|f| f.kind == FindingKind::Contrast).collect::<Vec<_>>()
        };
        let before = run(&mut s);
        let start = Instant::now();
        let mut after = before.clone();
        while rx.recv_timeout(Duration::from_secs(20)).is_ok() {
            if s.model.take_news() {
                s.results.answers_arrived();
                after = run(&mut s);
                println!("risposte dopo {:?}: {} contrasti", start.elapsed(), after.len());
            }
        }
        for p in prompt_prose_notes::notes(&after, &Facts { text, lang: Lang::It, disabled: &[], antecedent: false }) {
            println!("{:?} «{}» — {}", p.note.severity, &text[p.note.range], p.note.message);
        }
        assert!(after.len() > before.len(), "{before:?}\n{after:?}");
        s.off();
        let gone = Instant::now();
        while s.model.is_loaded() && gone.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(!s.model.is_loaded(), "a funzione spenta il modello non resta in memoria");
    }
}
