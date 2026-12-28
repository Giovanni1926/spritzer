//! «Pulisci» di SmallMonk nella conversazione (#272): il testo del campo si sostituisce con quello
//! ripulito, in un solo passo di annulla.
//!
//! Le regole sono pure e stanno in `entity::prompt::clean`; qui si portano file e simboli
//! dell'indice, segreti noti e soglia. Le definizioni e i file citati si leggono su altri thread
//! (`Wake::Search`): intanto il testo resta com'è, e se cambia la pulizia non si applica.
//!
//! Un nome con più candidati diventa una scelta nel riquadro (`entity::prompt::choice`). Un click su
//! un candidato scrive il suo riferimento, in un passo di annulla suo; anche qui il file si legge su
//! un altro thread.

use super::App;
use super::file_finder_glue::{disk_path, rel_label};
use super::panes::PaneState;
use crate::boundary::platform::secrets;
use crate::boundary::system::index::{self, SearchHandle, SymbolQuery, SymbolRequest};
use crate::boundary::system::sql::secret_key;
use crate::boundary::ui::chat::composer::Composer;
use crate::control::input::Wake;
use crate::entity::chat::monk::{ChoiceAct, Monk};
use crate::entity::i18n::{lang, tr};
use crate::entity::layout::PaneId;
use crate::entity::prompt::choice::{self, Choice, Place, Report};
use crate::entity::prompt::clean::{self, Cite, Cited, Cleaned, Find, Outcome, Why};
use crate::entity::prompt::file::is_prompt_path;
use crate::entity::prompt::known::Known;
use crate::entity::prompt::pipeline;
use crate::entity::prompt::resolve::Candidate;
use crate::entity::prompt::secret::KnownSecrets;
use crate::entity::text::encoding::{self, Encoding};
use std::collections::HashMap;
use std::io::Read;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// Simboli cercati al massimo in una pulizia.
const MAX_SYMBOLS: usize = 20;
/// Definizioni elencate per simbolo. Se ne chiede una in più, per sapere se ce ne sono altre.
const MAX_CANDIDATES: usize = 20;
/// Oltre questa dimensione un file citato non si legge.
const MAX_BYTES: u64 = 1024 * 1024;

/// Una pulizia che aspetta l'indice o la lettura dei file.
pub(super) struct Cleaning {
    /// Testo del campo quando è partita.
    text: String,
    cleaned: Cleaned,
    root: PathBuf,
    /// Cartella dell'agente: i percorsi si scrivono rispetto a lei.
    cwd: PathBuf,
    files: Vec<String>,
    looks: Vec<(Cite, Look)>,
    searches: HashMap<String, Search>,
    /// Esiti in arrivo dal thread che legge i file citati.
    reading: Option<Outcomes>,
}

type Outcomes = Arc<Mutex<Option<Vec<(Cite, Outcome)>>>>;

/// A che punto è una menzione.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Look {
    /// Il simbolo va cercato nell'indice.
    Search,
    Found(Candidate),
    /// Più candidati, e il tetto della ricerca se è stato superato.
    Many(Vec<Candidate>, Option<usize>),
    Done(Outcome),
}

impl From<Find> for Look {
    fn from(f: Find) -> Self {
        match f {
            Find::One(c) => Look::Found(c),
            Find::Many(all) => Look::Many(all, None),
            Find::Left(why) => Look::Done(Outcome::Left(why)),
        }
    }
}

enum Search {
    Running(SymbolQuery, SearchHandle, Vec<Candidate>),
    Done { exact: Vec<Candidate>, near: Vec<Candidate> },
    /// L'indice non ha risposto: il nome resta com'era.
    NotReady,
}

/// Un candidato scelto di cui si legge il file, per le righe del riferimento.
pub(super) struct Picking {
    pane: PaneId,
    /// Posizione della scelta fra quelle della pulizia.
    choice: usize,
    /// Il riferimento, quando arriva.
    slot: Arc<Mutex<Option<String>>>,
}

/// Cosa fare di una pulizia finita.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum End {
    Apply,
    /// Il testo non è più quello di partenza.
    Changed,
    /// Il riquadro è chiuso o si modifica un messaggio in coda.
    Drop,
}

fn end(open: bool, editing: bool, before: &str, now: &str) -> End {
    match (open && !editing, before == now) {
        (false, _) => End::Drop,
        (true, false) => End::Changed,
        (true, true) => End::Apply,
    }
}

/// Primo esito di una menzione. `files` è `None` se l'indice non è pronto, `shown` il file a vista
/// nell'editor, `base` la cartella dell'agente dentro il workspace (`sub/`, o vuota).
fn first_look(cite: &Cite, files: Option<&[String]>, shown: Option<&str>, base: &str) -> Look {
    let left = |why| Look::Done(Outcome::Left(why));
    match (&cite.what, files) {
        (Cited::Unclear, _) => left(Why::Unclear),
        (_, None) => left(Why::IndexNotReady),
        (Cited::ThisFile, _) => shown.map_or(left(Why::NoFileShown), |p| Look::Done(Outcome::Write(p.to_string()))),
        (Cited::Path(m), Some(files)) => clean::find_path(cite, m, files, base).into(),
        (Cited::Symbol(_), _) => Look::Search,
    }
}

/// Percorso come lo vede l'agente: relativo alla sua cartella se ci sta dentro.
fn shown_path(cwd: &Path, path: &Path) -> String {
    rel_label(cwd, path).unwrap_or_else(|| path.to_string_lossy().replace('\\', "/"))
}

/// Cartella dell'agente dentro il workspace, con `/` in fondo; vuota se è la radice, `None` se è
/// fuori: l'indice parla di altri file.
fn base_of(root: &Path, cwd: &Path) -> Option<String> {
    let plain = |p: &Path| p.to_string_lossy().replace('\\', "/").trim_end_matches('/').to_lowercase();
    if plain(root) == plain(cwd) {
        return Some(String::new());
    }
    rel_label(root, cwd).map(|r| format!("{}/", r.trim_end_matches('/')))
}

/// Esito di ogni menzione trovata; `read` dà il testo dei file citati, per le righe della
/// definizione o della sezione.
fn conclude(
    text: &str,
    looks: &[(Cite, Look)],
    root: &Path,
    cwd: &Path,
    read: impl Fn(&Path) -> Option<String>,
) -> Vec<(Cite, Outcome)> {
    let outcome = |cite: &Cite, look: &Look| match look {
        Look::Done(o) => o.clone(),
        Look::Search => Outcome::Left(Why::IndexNotReady),
        Look::Found(c) => {
            let Some(file) = c.file.as_deref() else { return Outcome::Left(Why::Missing) };
            let path = disk_path(root, file);
            let source = clean::needs_file(text, cite, c).then(|| read(&path)).flatten();
            clean::target(text, cite, c, &shown_path(cwd, &path), source.as_deref())
        }
        Look::Many(all, limit) => {
            let place = |c: &Candidate| {
                let path = disk_path(root, c.file.as_deref()?);
                Some(Place { candidate: c.clone(), shown: shown_path(cwd, &path), path })
            };
            Outcome::Ask(Choice::new(cite.clone(), all.iter().filter_map(place).collect(), *limit))
        }
    };
    looks.iter().map(|(cite, look)| (cite.clone(), outcome(cite, look))).collect()
}

/// Un riferimento il cui percorso contiene un segreto noto non si scrive, e un candidato così non si
/// propone.
fn without_secrets(outcomes: &mut [(Cite, Outcome)], secrets: &KnownSecrets) {
    let secret = |s: &str| secrets.obscure(s).changed();
    for (_, o) in outcomes {
        match o {
            Outcome::Write(target) if secret(target) => *o = Outcome::Already,
            Outcome::Ask(choice) => {
                let why = choice.why();
                if !choice.hide(secret) {
                    *o = Outcome::Left(why);
                }
            }
            _ => {}
        }
    }
}

/// Il testo del campo di adesso per le scelte della pulizia: `true` se è cambiato qualcosa.
fn follow(composer: &Composer, monk: &mut Monk) -> bool {
    if monk.report().is_none_or(|r| r.choices().is_empty()) {
        return false;
    }
    let text = composer.text();
    let loose = || if composer.pasted().is_empty() { Vec::new() } else { pipeline::material(&text, composer.pasted()) };
    monk.follow_text(&text, loose, |step| composer.has_step(step))
}

/// Scrive il riferimento della scelta `i` accanto alla prima volta che il nome compare nel testo di
/// adesso; `false` se il nome non c'è più o ha già un riferimento.
fn write_choice(composer: &mut Composer, monk: &mut Monk, i: usize, target: &str) -> bool {
    follow(composer, monk);
    let open = monk.report().and_then(|r| r.choices().get(i)).filter(|c| c.is_open());
    let Some(at) = open.map(|c| c.cite().end()) else { return false };
    if !composer.insert_beside(at, &clean::note(target)) {
        return false;
    }
    let step = composer.step_id();
    monk.edit_report(|r| r.wrote(i, step));
    follow(composer, monk);
    true
}

/// Blocchi incollati di provenienza certa. Il codice dell'editor si sostituisce solo se il file sul
/// disco ha ancora quel testo in quelle righe, altrimenti l'agente leggerebbe altro; le copie da un
/// `.prompt.md` sono testo e si riconoscono dalla forma.
fn certain(text: &str, known: Vec<Known>, cwd: &Path, read: impl Fn(&Path) -> Option<String>) -> Vec<Known> {
    known
        .into_iter()
        .filter_map(|mut k| {
            let Some((path, first, last)) = k.reference.as_deref().and_then(split_pointer) else { return Some(k) };
            let path = cwd.join(path);
            if is_prompt_path(&path) {
                return None;
            }
            if !read(&path).is_some_and(|src| has_lines(&src, first, last, &text[k.range.clone()])) {
                k.reference = None;
            }
            Some(k)
        })
        .collect()
}

/// `a/b.rs:3-6` → percorso, prima e ultima riga (1-based).
fn split_pointer(pointer: &str) -> Option<(&str, usize, usize)> {
    let (path, lines) = pointer.rsplit_once(':')?;
    let (first, last) = lines.split_once('-')?;
    Some((path, first.parse().ok()?, last.parse().ok()?))
}

/// Le righe `first..=last` di `source` contengono ancora il testo copiato.
fn has_lines(source: &str, first: usize, last: usize, copy: &str) -> bool {
    let count = last.saturating_sub(first) + 1;
    let there: Vec<&str> = source.lines().skip(first.saturating_sub(1)).take(count).collect();
    let copy = copy.replace("\r\n", "\n");
    there.join("\n").contains(copy.trim_matches('\n'))
}

/// Testo di un file entro [`MAX_BYTES`]; `None` se manca, è binario o più grande.
fn read_text(path: &Path) -> Option<String> {
    let mut bytes = Vec::new();
    let file = std::fs::File::open(path).ok()?;
    file.take(MAX_BYTES + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > MAX_BYTES {
        return None;
    }
    encoding::decode_with(&bytes, Encoding::Utf8, None).ok().map(|(text, _)| text)
}

/// Sostituisce il testo del campo, se è cambiato: un solo `Ctrl+Z` riporta quello di prima. Il
/// materiale rimasto senza tag (`loose`) conta ancora come incollato: i suoi nomi non si cercano.
fn put_text(composer: &mut Composer, text: &str, loose: &[Range<usize>]) -> bool {
    let changed = composer.text() != text;
    if changed {
        composer.set_text_pasted(text, loose);
    }
    changed
}

/// `Ctrl+Z` nel campo: se annulla la pulizia, riepilogo e scelte spariscono. Se annulla una scelta,
/// la scelta torna (la ritrova [`follow`]). Mentre si riscrive un
/// messaggio in coda il campo ha uno storico suo, che non dice niente della pulizia.
pub(super) fn undo_in_field(composer: &mut Composer, monk: &mut Monk) {
    composer.undo();
    if composer.editing().is_none() && monk.clean_step().is_some_and(|s| !composer.has_step(s)) {
        monk.drop_cleaned();
    }
}

impl App {
    /// Variabili `$env` segrete degli agenti e password salvate delle connessioni SQL. La lettura
    /// dalla Gestione credenziali costa meno di un millisecondo per connessione: resta sul thread
    /// dell'interfaccia. Non si tengono da parte: si rileggono ogni volta.
    pub(super) fn chat_known_secrets(&self) -> KnownSecrets {
        KnownSecrets::collect(&self.config.agent_env, &self.config.sql.connections, &|name| secrets::get(&secret_key(name)))
    }

    /// «Pulisci»: ripulisce il materiale incollato, poi cerca i riferimenti delle menzioni. Il campo
    /// cambia una volta sola, alla fine.
    pub(super) fn chat_monk_clean(&mut self, id: PaneId) {
        self.chat_clean_cancel(id);
        let (root, cwd) = self.chat_dirs(id);
        let base = base_of(&root, &cwd);
        let ready = base.as_ref().and_then(|_| self.idx.registry.snapshot(&root)).filter(|s| !s.state.is_dumb() && !s.loading);
        let files = ready.map(|s| index::workspace_files(&s));
        let secrets = self.chat_known_secrets();
        let min_tokens = self.config.prompt_reduce_min_tokens;
        let shown = if self.explorer.visible { self.explorer.shown_file().map(|p| shown_path(&cwd, p)) } else { None };

        let Some(chat) = self.chat_mut(id) else { return };
        let composer = &chat.view.composer;
        if !chat.view.monk.is_open() || composer.editing().is_some() {
            return;
        }
        let text = composer.text();
        let known = certain(&text, composer.pasted_blocks(&cwd), &cwd, read_text);
        let cleaned = clean::clean(&clean::Input {
            text: &text,
            pasted: composer.pasted(),
            known: &known,
            files: files.as_deref().unwrap_or_default(),
            secrets: &secrets,
            min_tokens,
        });
        let base = base.unwrap_or_default();
        let mut looks: Vec<(Cite, Look)> = clean::cites(&cleaned.text, &cleaned.loose)
            .into_iter()
            .map(|c| {
                let look = first_look(&c, files.as_deref(), shown.as_deref(), &base);
                (c, look)
            })
            .collect();

        let mut searches = HashMap::new();
        for (cite, look) in looks.iter_mut().filter(|(_, l)| *l == Look::Search) {
            let Cited::Symbol(m) = &cite.what else { continue };
            if searches.contains_key(&m.text) {
                continue;
            }
            if searches.len() < MAX_SYMBOLS {
                searches.insert(m.text.clone(), self.chat_clean_search(&root, &m.text, SymbolQuery::Definitions));
            } else {
                *look = Look::Done(Outcome::Left(Why::NotSearched));
            }
        }
        let files = files.unwrap_or_default();
        self.chat_clean_step(id, Cleaning { text, cleaned, root, cwd, files, looks, searches, reading: None });
        if self.chat_input.cleaning.contains_key(&id)
            && let Some(chat) = self.chat_mut(id)
        {
            // Anche le scelte della pulizia di prima spariscono.
            chat.view.monk.set_summary(vec![tr("Cerco i riferimenti…").to_string()]);
        }
        self.invalidate();
    }

    /// Dimentica la pulizia e le scelte in corso: il testo resta com'è.
    pub(super) fn chat_clean_cancel(&mut self, id: PaneId) {
        self.chat_input.cleaning.remove(&id);
        self.chat_input.picking.retain(|p| p.pane != id);
    }

    /// `Wake::Search`: qualche ricerca o lettura è andata avanti.
    pub(super) fn chat_clean_wake(&mut self) {
        for (id, job) in std::mem::take(&mut self.chat_input.cleaning) {
            self.chat_clean_step(id, job);
        }
        for p in std::mem::take(&mut self.chat_input.picking) {
            let target = p.slot.lock().unwrap_or_else(|e| e.into_inner()).take();
            match target {
                Some(target) => self.chat_clean_write(p.pane, p.choice, &target),
                None => self.chat_input.picking.push(p),
            }
        }
    }

    /// Da chiamare a ogni disposizione dei pane: le scelte seguono il testo del campo.
    pub(super) fn chat_clean_sync(&mut self) {
        for chat in self.panes.values_mut().filter_map(PaneState::chat_mut) {
            follow(&chat.view.composer, &mut chat.view.monk);
        }
    }

    /// Click su una scelta del riquadro.
    pub(super) fn chat_clean_press(&mut self, id: PaneId, i: usize, act: ChoiceAct) {
        // Un altro candidato premuto mentre si legge il primo: vale l'ultimo.
        self.chat_input.picking.retain(|p| p.pane != id || p.choice != i);
        let secrets = self.chat_known_secrets();
        let Some(chat) = self.chat_mut(id) else { return };
        let (composer, monk) = (&chat.view.composer, &mut chat.view.monk);
        follow(composer, monk);
        let Some(choice) = monk.report().and_then(|r| r.choices().get(i)).filter(|c| c.is_open()) else { return };
        let place = match act {
            ChoiceAct::Leave => None,
            ChoiceAct::Pick(at) => choice.places().get(at).cloned(),
        };
        let Some(place) = place else {
            if act == ChoiceAct::Leave {
                monk.edit_report(|r| r.leave(i));
            }
            return self.invalidate();
        };
        // Un segreto aggiunto dopo la pulizia.
        if secrets.obscure(&place.label()).changed() {
            return;
        }
        let (text, cite) = (composer.text(), choice.cite().clone());
        if clean::needs_file(&text, &cite, &place.candidate) {
            let slot = Arc::new(Mutex::new(None));
            let (out, waker) = (slot.clone(), self.win.waker());
            let (text, cite, place) = (text.clone(), cite.clone(), place.clone());
            let started = std::thread::Builder::new().name("chat-scelta".into()).spawn(move || {
                let target = choice::reference(&text, &cite, &place, read_text(&place.path).as_deref());
                *out.lock().unwrap_or_else(|e| e.into_inner()) = Some(target);
                waker.wake(Wake::Search);
            });
            if started.is_ok() {
                self.chat_input.picking.push(Picking { pane: id, choice: i, slot });
                return;
            }
        }
        let target = choice::reference(&text, &cite, &place, None);
        self.chat_clean_write(id, i, &target);
    }

    /// Scrive il riferimento scelto. Intanto il testo può essere cambiato: vale quello di adesso.
    fn chat_clean_write(&mut self, id: PaneId, i: usize, target: &str) {
        let Some(chat) = self.chat_mut(id) else { return };
        let (composer, monk) = (&mut chat.view.composer, &mut chat.view.monk);
        if composer.editing().is_none() && write_choice(composer, monk, i, target) {
            self.chat_menu_sync(id);
            self.chat_draft_later();
        }
        self.invalidate();
    }

    fn chat_clean_search(&self, root: &Path, name: &str, what: SymbolQuery) -> Search {
        let handle = self.idx.registry.symbols(SymbolRequest {
            root: root.to_path_buf(),
            name: name.to_string(),
            what,
            unsaved: Vec::new(),
            max_hits: MAX_CANDIDATES + 1,
        });
        Search::Running(what, handle, Vec::new())
    }

    /// Porta avanti una pulizia fin dove si può; se manca ancora qualcosa resta in attesa.
    fn chat_clean_step(&mut self, id: PaneId, mut job: Cleaning) {
        if let Some(reading) = &job.reading {
            let outcomes = reading.lock().unwrap_or_else(|e| e.into_inner()).take();
            match outcomes {
                Some(outcomes) => self.chat_clean_finish(id, job, outcomes),
                None => {
                    self.chat_input.cleaning.insert(id, job);
                }
            }
            return;
        }
        for (name, search) in &mut job.searches {
            let Search::Running(what, handle, found) = search else { continue };
            let batch = handle.take();
            found.extend(batch.candidates());
            if batch.dumb || batch.error.is_some() {
                *search = Search::NotReady;
            } else if batch.done {
                let found = std::mem::take(found);
                *search = match what {
                    SymbolQuery::Nearest => Search::Done { exact: Vec::new(), near: found },
                    // Nome inesistente: forse un refuso.
                    _ if found.is_empty() => self.chat_clean_search(&job.root, name, SymbolQuery::Nearest),
                    _ => Search::Done { exact: found, near: Vec::new() },
                };
            }
        }
        if job.searches.values().any(|s| matches!(s, Search::Running(..))) {
            self.chat_input.cleaning.insert(id, job);
            return;
        }
        for (cite, look) in job.looks.iter_mut().filter(|(_, l)| *l == Look::Search) {
            let Cited::Symbol(m) = &cite.what else { continue };
            if let Some(Search::Done { exact, near }) = job.searches.get(&m.text) {
                *look = clean::find_symbol(m, exact, near, &job.files).into();
                if let Look::Many(_, limit) = look {
                    *limit = (exact.len() > MAX_CANDIDATES).then_some(MAX_CANDIDATES);
                }
            }
        }

        let text = job.cleaned.text.clone();
        let (looks, root, cwd) = (job.looks.clone(), job.root.clone(), job.cwd.clone());
        let to_read = looks.iter().any(|(cite, l)| matches!(l, Look::Found(c) if clean::needs_file(&text, cite, c)));
        if to_read {
            let slot = Outcomes::default();
            let (out, waker) = (slot.clone(), self.win.waker());
            let started = std::thread::Builder::new().name("chat-pulisci".into()).spawn(move || {
                let outcomes = conclude(&text, &looks, &root, &cwd, read_text);
                *out.lock().unwrap_or_else(|e| e.into_inner()) = Some(outcomes);
                waker.wake(Wake::Search);
            });
            if started.is_ok() {
                job.reading = Some(slot);
                self.chat_input.cleaning.insert(id, job);
                return;
            }
        }
        // Niente da leggere (o nessun thread): il riferimento porta alla riga della definizione.
        let outcomes = conclude(&job.cleaned.text, &job.looks, &job.root, &job.cwd, |_| None);
        self.chat_clean_finish(id, job, outcomes);
    }

    /// Scrive il testo pulito e il riepilogo, se il campo è ancora quello di partenza.
    fn chat_clean_finish(&mut self, id: PaneId, job: Cleaning, mut outcomes: Vec<(Cite, Outcome)>) {
        let secrets = self.chat_known_secrets();
        without_secrets(&mut outcomes, &secrets);
        let cleaned = clean::annotate(job.cleaned, &outcomes);
        let Some(chat) = self.chat_mut(id) else { return };
        let composer = &mut chat.view.composer;
        match end(chat.view.monk.is_open(), composer.editing().is_some(), &job.text, &composer.text()) {
            End::Drop => return,
            End::Changed => {
                chat.view.monk.set_summary(vec![tr("Il testo è cambiato durante la ricerca: pulizia non applicata").to_string()]);
            }
            End::Apply => {
                let changed = put_text(composer, &cleaned.text, &cleaned.loose);
                let obscure = |line: &str| secrets.obscure(line).text;
                let report = Report::new(lang(), cleaned.changes, outcomes, obscure);
                // Senza modifiche il riepilogo resta legato alla pulizia precedente, se c'è ancora.
                let step = match changed {
                    true => Some(composer.step_id()),
                    false => chat.view.monk.clean_step().filter(|s| composer.has_step(*s)),
                };
                chat.view.monk.set_cleaned(report, step);
                follow(&chat.view.composer, &mut chat.view.monk);
                if changed {
                    self.chat_menu_sync(id);
                    self.chat_draft_later();
                }
            }
        }
        self.invalidate();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::i18n::Lang;
    use crate::entity::index::SymbolKind;
    use crate::entity::prompt::emit::Provenance;
    use crate::entity::prompt::known::KnownKind;

    fn cites(text: &str) -> Vec<Cite> {
        clean::cites(text, &[])
    }

    #[test]
    fn si_applica_solo_al_testo_di_partenza() {
        assert_eq!(end(true, false, "a", "a"), End::Apply);
        assert_eq!(end(true, false, "a", "ab"), End::Changed);
        assert_eq!(end(false, false, "a", "a"), End::Drop);
        assert_eq!(end(true, true, "a", "a"), End::Drop);
    }

    #[test]
    fn un_solo_annulla_riporta_testo_e_tratti_incollati() {
        let log = "INFO avvio   \nINFO pronto";
        let mut c = Composer::default();
        c.insert("guarda\n\n");
        c.insert_pasted(log);
        let (before, pasted) = (c.text(), c.pasted().to_vec());
        let secrets = KnownSecrets::new();
        let input = clean::Input { text: &before, pasted: &pasted, known: &[], files: &[], secrets: &secrets, min_tokens: 1_000 };
        let after = clean::clean(&input).text;
        assert!(put_text(&mut c, &after, &[]));
        assert_eq!(c.text(), "guarda\n\n<log>\nINFO avvio\nINFO pronto\n</log>");
        // Niente da cambiare: nessun passo in più da annullare.
        assert!(!put_text(&mut c, &after, &[]));
        c.undo();
        assert_eq!((c.text(), c.pasted().to_vec()), (before, pasted));
    }

    #[test]
    fn annullare_la_pulizia_toglie_il_riepilogo_una_modifica_no() {
        let (mut c, mut monk) = (Composer::default(), Monk::default());
        c.insert("prima");
        assert!(put_text(&mut c, "dopo", &[]));
        monk.set_cleaned(Report::default(), Some(c.step_id()));
        // Una modifica normale, e il suo annulla, lasciano il riepilogo.
        c.insert(" ancora");
        assert_eq!(monk.summary().len(), 1);
        undo_in_field(&mut c, &mut monk);
        assert_eq!((c.text().as_str(), monk.summary().len()), ("dopo", 1));
        // Annullata la pulizia, sparisce; ripetendola resta vuoto.
        undo_in_field(&mut c, &mut monk);
        assert_eq!((c.text().as_str(), monk.summary().len()), ("prima", 0));
        c.redo();
        assert_eq!((c.text().as_str(), monk.summary().len()), ("dopo", 0));
    }

    #[test]
    fn senza_indice_le_menzioni_restano_com_erano() {
        let all = cites("guarda keys.rs, `paste_text` e questo file: l'errore");
        assert_eq!(all.len(), 4);
        let looks: Vec<Look> = all.iter().map(|c| first_look(c, None, Some("a.rs"), "")).collect();
        let left = |why| Look::Done(Outcome::Left(why));
        assert_eq!(looks[..3], [left(Why::IndexNotReady), left(Why::IndexNotReady), left(Why::IndexNotReady)]);
        assert_eq!(looks[3], left(Why::Unclear));

        let files = ["src/keys.rs".to_string()];
        let look = |i: usize, shown| first_look(&all[i], Some(files.as_slice()), shown, "");
        assert_eq!(look(0, None), Look::Found(Candidate::file("src/keys.rs")));
        assert_eq!(look(1, None), Look::Search);
        assert_eq!(look(2, None), left(Why::NoFileShown));
        assert_eq!(look(2, Some("src/a.rs")), Look::Done(Outcome::Write("src/a.rs".into())));
    }

    #[test]
    fn i_percorsi_si_scrivono_dalla_cartella_dell_agente() {
        let (root, sub) = (Path::new(r"C:\w"), Path::new(r"c:\w\sub"));
        assert_eq!(base_of(root, Path::new("C:/W/")).as_deref(), Some(""));
        assert_eq!(base_of(root, sub).as_deref(), Some("sub/"));
        assert_eq!(base_of(root, Path::new(r"C:\altro")), None);

        let text = "sistema `paste_text` ora";
        let c = Candidate::symbol("paste_text", "sub/src/keys.rs", 0, 3, SymbolKind::Fn);
        let looks: Vec<_> = cites(text).into_iter().map(|cite| (cite, Look::Found(c.clone()))).collect();
        let write = |cwd: &Path| match conclude(text, &looks, root, cwd, |_| Some("fn paste_text() {\n}\n".into())).remove(0).1 {
            Outcome::Write(t) => t,
            other => panic!("{other:?}"),
        };
        assert_eq!(write(root), "sub/src/keys.rs:1-2");
        assert_eq!(write(sub), "src/keys.rs:1-2");
        assert_eq!(write(Path::new(r"C:\w\altra")), "C:/w/sub/src/keys.rs:1-2");
    }

    #[test]
    fn un_percorso_con_un_segreto_non_si_scrive() {
        let mut secrets = KnownSecrets::new();
        secrets.push("DB_PASSWORD", "estate2024");
        let cite = cites("apri keys.rs").remove(0);
        let mut outcomes =
            vec![(cite.clone(), Outcome::Write("estate2024/keys.rs".into())), (cite, Outcome::Write("src/keys.rs".into()))];
        without_secrets(&mut outcomes, &secrets);
        assert_eq!(outcomes[0].1, Outcome::Already);
        assert_eq!(outcomes[1].1, Outcome::Write("src/keys.rs".into()));
    }

    /// Un riquadro con «Pulisci» premuto su `text`, senza thread: `files` è il workspace in
    /// `C:\w`, `defs` le definizioni che l'indice darebbe per ogni simbolo.
    struct Bench {
        field: Composer,
        monk: Monk,
        files: Vec<String>,
        defs: Vec<Candidate>,
        secrets: KnownSecrets,
    }

    impl Bench {
        fn new(text: &str, files: &[&str], defs: &[Candidate]) -> Self {
            let mut field = Composer::default();
            field.insert(text);
            let mut b = Self {
                field,
                monk: Monk::default(),
                files: files.iter().map(|f| f.to_string()).collect(),
                defs: defs.to_vec(),
                secrets: KnownSecrets::new(),
            };
            b.monk.open();
            b.clean();
            b
        }

        /// Il tasto «Pulisci», come `App::chat_monk_clean` fino a `App::chat_clean_finish`.
        fn clean(&mut self) {
            let text = self.field.text();
            let input = clean::Input {
                text: &text,
                pasted: self.field.pasted(),
                known: &[],
                files: &self.files,
                secrets: &self.secrets,
                min_tokens: 1_000,
            };
            let cleaned = clean::clean(&input);
            let look = |c: Cite| {
                let look = match (&c.what, first_look(&c, Some(self.files.as_slice()), None, "")) {
                    (Cited::Symbol(m), Look::Search) => clean::find_symbol(m, &self.defs, &[], &self.files).into(),
                    (_, look) => look,
                };
                (c, look)
            };
            let looks: Vec<_> = clean::cites(&cleaned.text, &cleaned.loose).into_iter().map(look).collect();
            let mut outcomes = conclude(&cleaned.text, &looks, Path::new(r"C:\w"), Path::new(r"C:\w"), |_| None);
            without_secrets(&mut outcomes, &self.secrets);
            let cleaned = clean::annotate(cleaned, &outcomes);
            let changed = put_text(&mut self.field, &cleaned.text, &cleaned.loose);
            let report = Report::new(Lang::It, cleaned.changes, outcomes, |s| s.to_string());
            self.monk.set_cleaned(report, changed.then(|| self.field.step_id()));
            self.sync();
        }

        fn sync(&mut self) {
            follow(&self.field, &mut self.monk);
        }

        /// Click sul candidato `place` della scelta `id`, con il testo del suo file.
        fn pick(&mut self, id: usize, place: usize, source: Option<&str>) -> bool {
            let c = &self.monk.report().unwrap().choices()[id];
            let target = choice::reference(&self.field.text(), c.cite(), &c.places()[place], source);
            write_choice(&mut self.field, &mut self.monk, id, &target)
        }

        fn undo(&mut self) {
            undo_in_field(&mut self.field, &mut self.monk);
            self.sync();
        }

        /// Titoli delle scelte aperte.
        fn asks(&self) -> Vec<&str> {
            self.monk.choices().iter().map(|c| c.title.as_str()).collect()
        }

        /// Riscrive il campo a mano da capo.
        fn write(&mut self, text: &str) {
            self.field.set_text(text);
            self.sync();
        }
    }

    const KEYS: [&str; 3] = ["tests/keys.rs", "src/keys.rs", "src/a.rs"];

    #[test]
    fn fra_due_file_sceglie_l_utente_e_annulla_riporta_la_scelta() {
        let mut b = Bench::new("sistema keys.rs e a.rs, poi keys.rs", &KEYS, &[]);
        // Il nome certo ha il suo riferimento; per l'altro si chiede, in ordine di percorso.
        assert_eq!(b.field.text(), "sistema keys.rs e a.rs (`src/a.rs`), poi keys.rs");
        assert_eq!(b.monk.summary(), ["1 riferimento"]);
        assert_eq!(b.asks(), ["`keys.rs`: quale file?"]);
        assert_eq!(b.monk.choices()[0].places, ["src/keys.rs", "tests/keys.rs"]);

        assert!(b.pick(0, 1, None));
        let chosen = "sistema keys.rs (`tests/keys.rs`) e a.rs (`src/a.rs`), poi keys.rs";
        assert_eq!(b.field.text(), chosen);
        assert_eq!((b.asks().len(), b.monk.summary()), (0, &["2 riferimenti".to_string()][..]));
        assert!(!b.pick(0, 0, None), "già scelto");
        // Si continua a scrivere da dove si era.
        b.field.insert("!");
        assert_eq!(b.field.text(), format!("{chosen}!"));
        b.undo();

        // Annullata la scelta torna da fare; ripetuta è di nuovo fatta.
        b.undo();
        assert_eq!(b.field.text(), "sistema keys.rs e a.rs (`src/a.rs`), poi keys.rs");
        assert_eq!((b.asks().len(), b.monk.summary()), (1, &["1 riferimento".to_string()][..]));
        b.field.redo();
        b.sync();
        assert_eq!((b.asks().len(), b.monk.summary()), (0, &["2 riferimenti".to_string()][..]));

        // Ripulire non chiede più niente e non cambia il testo.
        b.clean();
        assert_eq!((b.field.text().as_str(), b.asks().len()), (chosen, 0));
    }

    #[test]
    fn annullare_la_pulizia_o_chiudere_toglie_le_scelte() {
        let mut b = Bench::new("sistema keys.rs e a.rs", &KEYS, &[]);
        assert_eq!(b.asks().len(), 1);
        b.undo();
        assert_eq!((b.field.text().as_str(), b.asks().len(), b.monk.summary().len()), ("sistema keys.rs e a.rs", 0, 0));
        b.field.redo();
        b.sync();
        assert_eq!(b.asks().len(), 0);
        b.clean();
        assert_eq!(b.asks().len(), 1);
        b.monk.close();
        b.monk.open();
        assert!(b.monk.choices().is_empty() && b.monk.report().is_none());
        b.clean();
        b.monk.set_summary(vec!["Cerco i riferimenti…".into()]);
        assert!(b.monk.choices().is_empty(), "una pulizia nuova le toglie");
        assert!(!write_choice(&mut b.field, &mut b.monk, 0, "src/keys.rs"));
    }

    #[test]
    fn la_scelta_segue_il_testo_finche_il_nome_c_e() {
        let mut b = Bench::new("sistema keys.rs ora", &KEYS, &[]);
        assert_eq!(b.monk.summary(), &[] as &[String], "niente «Niente da pulire» con una scelta sotto");
        b.write("prima riga\nè da rifare `keys.rs`, subito");
        assert_eq!(b.asks(), ["`keys.rs`: quale file?"]);
        assert!(b.pick(0, 0, None));
        assert_eq!(b.field.text(), "prima riga\nè da rifare `keys.rs` (`src/keys.rs`), subito");
        b.undo();
        // Il nome sparisce, o dice già dove sta.
        for gone in ["sistema altro", "sistema src/keys.rs", "sistema keys.rs:12", "sistema keys.rs (`tests/keys.rs`)", ""] {
            b.write(gone);
            assert!(b.asks().is_empty(), "{gone}");
            assert!(!write_choice(&mut b.field, &mut b.monk, 0, "src/keys.rs"), "{gone}");
            assert_eq!(b.field.text(), gone);
        }
        assert_eq!(b.monk.summary(), ["Niente da pulire"]);
        b.write("di nuovo keys.rs");
        assert_eq!(b.asks().len(), 1);
    }

    #[test]
    fn lascia_com_e_toglie_la_scelta_e_lo_dice() {
        let mut b = Bench::new("sistema keys.rs", &KEYS, &[]);
        b.monk.edit_report(|r| r.leave(0));
        assert_eq!((b.field.text().as_str(), b.asks().len()), ("sistema keys.rs", 0));
        assert_eq!(b.monk.summary(), ["Niente da pulire", "`keys.rs`: più file possibili"]);
        b.field.insert(" ora");
        b.sync();
        assert!(b.asks().is_empty());
        // Non è scritto da nessuna parte: una pulizia nuova lo chiede ancora.
        b.clean();
        assert_eq!(b.asks().len(), 1);
    }

    #[test]
    fn fra_due_definizioni_si_vede_la_riga() {
        let def = |file: &str, line| Candidate::symbol("paste_text", file, line, 3, SymbolKind::Fn);
        let mut b = Bench::new("sistema `paste_text`", &[], &[def("src/keys.rs", 100), def("src/keys.rs", 8)]);
        assert_eq!(b.asks(), ["`paste_text`: quale definizione?"]);
        assert_eq!(b.monk.choices()[0].places, ["src/keys.rs:9", "src/keys.rs:101"]);
        let source = format!("{}fn paste_text() {{\n}}\n", "\n".repeat(8));
        assert!(b.pick(0, 0, Some(&source)));
        assert_eq!(b.field.text(), "sistema `paste_text` (`src/keys.rs:9-10`)");
        b.monk.edit_report(|r| r.leave(0));
        b.undo();
        assert_eq!(b.monk.summary(), ["Niente da pulire", "`paste_text`: più definizioni possibili"]);
    }

    #[test]
    fn il_file_nella_cartella_dell_agente_si_sceglie_e_non_si_richiede() {
        let mut b = Bench::new("aggiorna README.md", &["README.md", "docs/README.md"], &[]);
        assert_eq!(b.monk.choices()[0].places, ["docs/README.md", "README.md"]);
        assert!(b.pick(0, 1, None));
        assert_eq!(b.field.text(), "aggiorna README.md (`./README.md`)");
        b.clean();
        assert_eq!((b.field.text().as_str(), b.asks().len()), ("aggiorna README.md (`./README.md`)", 0));
        // Un percorso scritto per intero non si chiede.
        let b = Bench::new("aggiorna ./README.md e docs/README.md", &["README.md", "docs/README.md"], &[]);
        assert_eq!((b.asks().len(), b.field.text().as_str()), (0, "aggiorna ./README.md e docs/README.md"));
    }

    #[test]
    fn un_testo_incollato_non_genera_scelte() {
        let page = "Una pagina che parla di keys.rs.\n\nE ancora di keys.rs, a lungo.\nCon un'altra riga.\nE un'altra.";
        let mut b = Bench::new("", &KEYS, &[]);
        b.field.insert("riassumi\n\n");
        b.field.insert_pasted(page);
        b.clean();
        assert!(b.asks().is_empty(), "{:?}", b.monk.choices());
        // Resta incollato anche dopo una pulizia che cambia il testo: la scelta è della prosa.
        b.field.insert("\n\nguarda a.rs e keys.rs");
        b.clean();
        assert!(b.field.text().ends_with("guarda a.rs (`src/a.rs`) e keys.rs"));
        assert_eq!(b.field.pasted().len(), 1);
        assert!(b.pick(0, 0, None));
        assert!(b.field.text().ends_with("e keys.rs (`src/keys.rs`)"), "{}", b.field.text());
        assert!(b.field.text().contains(page));
    }

    #[test]
    fn un_candidato_con_un_segreto_non_si_propone() {
        let mut b = Bench::new("", &["estate2024/keys.rs", "src/keys.rs", "tests/keys.rs"], &[]);
        b.secrets.push("DB_PASSWORD", "estate2024");
        b.field.insert("sistema keys.rs");
        b.clean();
        let c = &b.monk.choices()[0];
        assert_eq!(c.places, ["src/keys.rs", "tests/keys.rs"]);
        assert_eq!(c.more.as_deref(), Some("Un altro non si mostra: nel percorso c'è un segreto."));
        assert!(!format!("{:?}", b.monk).contains("estate2024"));
        // Con tutti i percorsi da nascondere non c'è niente da scegliere.
        b.files = vec!["estate2024/keys.rs".into(), "x/estate2024/keys.rs".into()];
        b.clean();
        assert!(b.asks().is_empty());
        assert_eq!(b.monk.summary(), ["Niente da pulire", "`keys.rs`: più file possibili"]);
    }

    #[test]
    fn il_codice_si_sostituisce_solo_se_il_file_ha_ancora_quelle_righe() {
        let code = "fn a() {\n    b();\n}";
        let known = |reference: &str| Known::new(0..code.len(), KnownKind::Code, Some(reference.into()), Provenance::default());
        let run = |reference: &str, source: Option<&str>| {
            certain(code, vec![known(reference)], Path::new("C:/w"), |_| source.map(str::to_string))
        };
        let reference = |k: Vec<Known>| k[0].reference.clone();
        let source = "use x;\r\nfn a() {\r\n    b();\r\n}\r\n";
        assert_eq!(reference(run("src/a.rs:2-4", Some(source))).as_deref(), Some("src/a.rs:2-4"));
        assert_eq!(reference(run("src/a.rs:1-3", Some(source))), None, "righe spostate");
        assert_eq!(reference(run("src/a.rs:2-4", None)), None, "file non leggibile");
        assert!(run("note.prompt.md:2-4", Some(source)).is_empty());
    }

    #[test]
    fn missing_binary_and_huge_files_are_not_read() {
        assert_eq!(read_text(Path::new("non-esiste.rs")), None);
        for (name, bytes, text) in [
            ("bin", vec![1u8, 0, 2], None),
            ("vuoto", Vec::new(), Some("")),
            ("bom", b"\xEF\xBB\xBFciao".to_vec(), Some("ciao")),
            ("grande", vec![b'a'; MAX_BYTES as usize + 1], None),
        ] {
            let path = std::env::temp_dir().join(format!("spritzer-pulisci-{}-{name}", std::process::id()));
            std::fs::write(&path, bytes).unwrap();
            assert_eq!(read_text(&path).as_deref(), text, "{name}");
            let _ = std::fs::remove_file(path);
        }
    }
}
