//! Lessico del controllo ortografico: italiano dal correttore del sistema, inglese dal dizionario
//! SCOWL incluso nell'eseguibile (`assets/spell/`) letto con `spellbook` (Hunspell in Rust).
//!
//! I motori stanno in un thread loro e la finestra non aspetta mai: [`Speller`] risponde con
//! quello che ha già in memoria, segna quello che manca e [`Speller::flush`] lo chiede al thread,
//! che avvisa quando le risposte ci sono. I motori si caricano alla prima richiesta e si liberano
//! dopo [`IDLE`] senza lavoro; le risposte restano.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::boundary::platform::spelling::SpellChecker;
use crate::entity::i18n::Lang;
use crate::entity::prompt::spell::{Lexicon, Verdict};

const EN_AFF: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/spell/en.aff.gz"));
const EN_DIC: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/spell/en.dic.gz"));
/// Lingua chiesta al correttore del sistema.
const ITALIAN: &str = "it-IT";
/// Dopo questo tempo senza richieste i motori si liberano.
const IDLE: Duration = Duration::from_secs(60);
/// Ogni quanto si avvisa la finestra durante un lavoro lungo.
const REPORT: Duration = Duration::from_millis(250);
/// Parole tenute in memoria: oltre si ricomincia da capo.
const MAX_WORDS: usize = 20_000;

/// Cosa chiedere al thread.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Ask {
    /// Se la parola esiste, in tutte le lingue.
    Word(String),
    /// Le forme vicine in una lingua.
    Forms(String, Lang),
}

/// Risposte già avute.
#[derive(Default)]
struct Answers {
    /// Per parola: verdetto in italiano e in inglese.
    words: HashMap<String, (Verdict, Verdict)>,
    forms: HashMap<(String, Lang), Vec<String>>,
    /// Risposte nuove non ancora ritirate.
    news: bool,
}

/// Lessico con memoria e motori in sottofondo.
#[derive(Default)]
pub struct Speller {
    answers: Arc<Mutex<Answers>>,
    thread: Option<Sender<Vec<Ask>>>,
    missing: RefCell<Vec<Ask>>,
    asked: RefCell<HashSet<Ask>>,
}

fn lock(answers: &Mutex<Answers>) -> MutexGuard<'_, Answers> {
    answers.lock().unwrap_or_else(|e| e.into_inner())
}

impl Speller {
    fn miss(&self, ask: Ask) {
        if self.asked.borrow_mut().insert(ask.clone()) {
            self.missing.borrow_mut().push(ask);
        }
    }

    /// Manda al thread quello che mancava nell'ultimo controllo; `wake` si chiama dal thread
    /// quando arrivano risposte.
    pub fn flush(&mut self, wake: impl Fn() + Send + 'static) {
        let asks = std::mem::take(self.missing.get_mut());
        if asks.is_empty() {
            return;
        }
        let unsent = match &self.thread {
            Some(tx) => match tx.send(asks) {
                Ok(()) => return,
                Err(e) => e.0,
            },
            None => asks,
        };
        let (tx, rx) = channel();
        let answers = self.answers.clone();
        if std::thread::Builder::new().name("spell".into()).spawn(move || serve(&rx, &answers, &wake)).is_ok()
            && tx.send(unsent).is_ok()
        {
            self.thread = Some(tx);
        }
    }

    /// `true` se dall'ultima volta sono arrivate risposte: il controllo va rifatto.
    pub fn take_news(&mut self) -> bool {
        let mut answers = lock(&self.answers);
        let news = std::mem::take(&mut answers.news);
        if answers.words.len() + answers.forms.len() > MAX_WORDS {
            *answers = Answers::default();
            self.asked.get_mut().clear();
        }
        news
    }
}

impl Lexicon for Speller {
    fn verdict(&self, word: &str, lang: Lang) -> Verdict {
        if let Some((it, en)) = lock(&self.answers).words.get(word) {
            return if lang == Lang::It { *it } else { *en };
        }
        self.miss(Ask::Word(word.to_string()));
        Verdict::Pending
    }

    fn forms(&self, word: &str, lang: Lang) -> Option<Vec<String>> {
        if let Some(forms) = lock(&self.answers).forms.get(&(word.to_string(), lang)) {
            return Some(forms.clone());
        }
        self.miss(Ask::Forms(word.to_string(), lang));
        None
    }
}

/// Thread dei motori: finisce quando il [`Speller`] non c'è più.
fn serve(rx: &Receiver<Vec<Ask>>, answers: &Mutex<Answers>, wake: &dyn Fn()) {
    let mut engines: Option<Engines> = None;
    loop {
        let asks = match rx.recv_timeout(IDLE) {
            Ok(asks) => asks,
            Err(RecvTimeoutError::Timeout) => {
                engines = None;
                match rx.recv() {
                    Ok(asks) => asks,
                    Err(_) => return,
                }
            }
            Err(RecvTimeoutError::Disconnected) => return,
        };
        let engines = engines.get_or_insert_with(Engines::load);
        let mut reported = Instant::now();
        for ask in asks {
            match ask {
                Ask::Word(word) => {
                    let found = engines.verdicts(&word);
                    lock(answers).words.insert(word, found);
                }
                Ask::Forms(word, lang) => {
                    let forms = engines.forms(&word, lang);
                    lock(answers).forms.insert((word, lang), forms);
                }
            }
            if reported.elapsed() >= REPORT {
                lock(answers).news = true;
                wake();
                reported = Instant::now();
            }
        }
        lock(answers).news = true;
        wake();
    }
}

/// I due motori; uno che manca non dà errori.
struct Engines {
    italian: Option<SpellChecker>,
    english: Option<spellbook::Dictionary>,
}

/// La parola con l'iniziale maiuscola: i nomi propri scritti in minuscolo non sono errori.
fn capitalized(word: &str) -> String {
    let mut chars = word.chars();
    chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

fn unpack(gz: &[u8]) -> Option<String> {
    let mut text = String::new();
    flate2::read::GzDecoder::new(gz).read_to_string(&mut text).ok()?;
    Some(text)
}

impl Engines {
    fn load() -> Self {
        let english = unpack(EN_AFF).zip(unpack(EN_DIC)).and_then(|(aff, dic)| spellbook::Dictionary::new(&aff, &dic).ok());
        Self { italian: SpellChecker::open(ITALIAN), english }
    }

    fn verdicts(&self, word: &str) -> (Verdict, Verdict) {
        let name = capitalized(word);
        let judge = |known: Option<bool>| match known {
            Some(true) => Verdict::Known,
            Some(false) => Verdict::Unknown,
            None => Verdict::Missing,
        };
        (
            judge(self.italian.as_ref().map(|e| e.knows(word))),
            judge(self.english.as_ref().map(|e| e.check(word) || e.check(&name))),
        )
    }

    fn forms(&self, word: &str, lang: Lang) -> Vec<String> {
        match lang {
            Lang::It => self.italian.as_ref().map(|e| e.forms(word)).unwrap_or_default(),
            Lang::En => {
                let mut out = Vec::new();
                if let Some(e) = &self.english {
                    e.suggest(word, &mut out);
                }
                out
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::prompt::spell::Spell;
    use std::sync::mpsc;

    /// Controlla finché non c'è più niente da chiedere, come fa la finestra a ogni avviso.
    fn settle(speller: &mut Speller, lang: Lang, text: &str) -> Vec<(String, Option<String>)> {
        let spell = Spell::new(lang, true, Vec::new(), Vec::new());
        let (tx, rx) = mpsc::channel();
        loop {
            let notes = spell.check(text, &[], speller);
            if speller.missing.borrow().is_empty() {
                return notes.into_iter().map(|n| (n.text, n.suggestions.into_iter().next())).collect();
            }
            let tx = tx.clone();
            speller.flush(move || {
                let _ = tx.send(());
            });
            rx.recv_timeout(Duration::from_secs(20)).expect("risposta dei motori");
            while rx.recv_timeout(Duration::from_millis(50)).is_ok() {}
            assert!(speller.take_news());
        }
    }

    #[test]
    fn english_errors_are_found_in_background_and_remembered() {
        let mut speller = Speller::default();
        let text = "Refactoring the parser is nearly done, but the recieved mesage is wrong.";
        let spell = Spell::new(Lang::It, true, Vec::new(), Vec::new());
        assert!(spell.check(text, &[], &speller).is_empty(), "niente note prima delle risposte");
        let found = settle(&mut speller, Lang::It, text);
        assert_eq!(found, [("recieved".into(), Some("received".into())), ("mesage".into(), Some("message".into()))]);
        // Una modifica altrove non richiede niente di nuovo: le note restano ferme.
        assert_eq!(spell.check("the recieved mesage", &[], &speller).len(), 2);
        assert!(speller.missing.borrow().is_empty());
    }

    #[test]
    fn british_and_american_spellings_are_both_words() {
        let mut speller = Speller::default();
        assert!(settle(&mut speller, Lang::En, "The colour and the color were recognised and recognized.").is_empty());
    }

    #[test]
    fn italian_errors_are_found_where_windows_has_italian() {
        let mut speller = Speller::default();
        let found = settle(&mut speller, Lang::En, "Correggi il carello: mostra un messagio e aggiorna la risposta del server.");
        if speller.verdict("carrello", Lang::It) == Verdict::Missing {
            assert!(found.is_empty(), "senza il dizionario italiano non si segnala niente: {found:?}");
        } else {
            assert_eq!(found, [("carello".into(), Some("carrello".into())), ("messagio".into(), Some("messaggio".into()))]);
        }
    }
}
