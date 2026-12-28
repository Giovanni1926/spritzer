//! «Pulisci» di SmallMonk nella conversazione (#272): il testo del campo si sostituisce con quello
//! ripulito, in un solo passo di annulla.
//!
//! Le regole sono pure e stanno in `entity::prompt::clean`; qui si portano file e simboli
//! dell'indice, segreti noti e soglia. Le definizioni e i file citati si leggono su altri thread
//! (`Wake::Search`): intanto il testo resta com'è, e se cambia la pulizia non si applica.

use super::App;
use super::file_finder_glue::{disk_path, rel_label};
use crate::boundary::platform::secrets;
use crate::boundary::system::index::{self, SearchHandle, SymbolQuery, SymbolRequest};
use crate::boundary::system::sql::secret_key;
use crate::boundary::ui::chat::composer::Composer;
use crate::control::input::Wake;
use crate::entity::chat::monk::Monk;
use crate::entity::i18n::{lang, tr};
use crate::entity::layout::PaneId;
use crate::entity::prompt::clean::{self, Cite, Cited, Cleaned, Find, Outcome, Why};
use crate::entity::prompt::file::is_prompt_path;
use crate::entity::prompt::known::Known;
use crate::entity::prompt::resolve::Candidate;
use crate::entity::prompt::secret::KnownSecrets;
use crate::entity::text::encoding::{self, Encoding};
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// Simboli cercati al massimo in una pulizia.
const MAX_SYMBOLS: usize = 20;
/// Definizioni lette per simbolo: ne bastano due per lasciarlo com'era.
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
    Done(Outcome),
}

impl From<Find> for Look {
    fn from(f: Find) -> Self {
        match f {
            Find::One(c) => Look::Found(c),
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
        (Cited::Path(m), Some(files)) => clean::find_path(m, files, base).into(),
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
    };
    looks.iter().map(|(cite, look)| (cite.clone(), outcome(cite, look))).collect()
}

/// Un riferimento il cui percorso contiene un segreto noto non si scrive.
fn without_secrets(outcomes: &mut [(Cite, Outcome)], secrets: &KnownSecrets) {
    for (_, o) in outcomes {
        if matches!(o, Outcome::Write(target) if secrets.obscure(target).changed()) {
            *o = Outcome::Already;
        }
    }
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

/// Sostituisce il testo del campo, se è cambiato: un solo `Ctrl+Z` riporta quello di prima.
fn put_text(composer: &mut Composer, text: &str) -> bool {
    let changed = composer.text() != text;
    if changed {
        composer.set_text(text);
    }
    changed
}

/// `Ctrl+Z` nel campo: se annulla la pulizia, il riepilogo sparisce. Mentre si riscrive un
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
            chat.view.monk.set_summary(vec![tr("Cerco i riferimenti…").to_string()]);
        }
        self.invalidate();
    }

    /// Dimentica la pulizia in corso: il testo resta com'è.
    pub(super) fn chat_clean_cancel(&mut self, id: PaneId) {
        self.chat_input.cleaning.remove(&id);
    }

    /// `Wake::Search`: qualche ricerca o lettura è andata avanti.
    pub(super) fn chat_clean_wake(&mut self) {
        for (id, job) in std::mem::take(&mut self.chat_input.cleaning) {
            self.chat_clean_step(id, job);
        }
    }

    fn chat_clean_search(&self, root: &Path, name: &str, what: SymbolQuery) -> Search {
        let handle = self.idx.registry.symbols(SymbolRequest {
            root: root.to_path_buf(),
            name: name.to_string(),
            what,
            unsaved: Vec::new(),
            max_hits: MAX_CANDIDATES,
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
                let changed = put_text(composer, &cleaned.text);
                let lines = clean::summary(lang(), &cleaned.changes, &outcomes);
                // Senza modifiche il riepilogo resta legato alla pulizia precedente, se c'è ancora.
                let step = match changed {
                    true => Some(composer.step_id()),
                    false => chat.view.monk.clean_step().filter(|s| composer.has_step(*s)),
                };
                chat.view.monk.set_cleaned(lines.iter().map(|l| secrets.obscure(l).text).collect(), step);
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
        assert!(put_text(&mut c, &after));
        assert_eq!(c.text(), "guarda\n\n<log>\nINFO avvio\nINFO pronto\n</log>");
        // Niente da cambiare: nessun passo in più da annullare.
        assert!(!put_text(&mut c, &after));
        c.undo();
        assert_eq!((c.text(), c.pasted().to_vec()), (before, pasted));
    }

    #[test]
    fn annullare_la_pulizia_toglie_il_riepilogo_una_modifica_no() {
        let (mut c, mut monk) = (Composer::default(), Monk::default());
        c.insert("prima");
        assert!(put_text(&mut c, "dopo"));
        monk.set_cleaned(vec!["JSON compattato −422 token".into()], Some(c.step_id()));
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
