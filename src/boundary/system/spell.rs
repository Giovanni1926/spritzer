//! Lessico del controllo ortografico: i dizionari Hunspell italiano (LibreOffice) e inglese (SCOWL)
//! inclusi nell'eseguibile (`assets/spell/`), letti con `spellbook` (Hunspell in Rust). Non dipende
//! dalle lingue installate in Windows.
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

use crate::entity::i18n::Lang;
use crate::entity::prompt::spell::{Lexicon, Verdict};

const IT_AFF: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/spell/it.aff.gz"));
const IT_DIC: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/spell/it.dic.gz"));
const EN_AFF: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/spell/en.aff.gz"));
const EN_DIC: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/spell/en.dic.gz"));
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
    italian: Option<spellbook::Dictionary>,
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
        let open = |aff, dic| unpack(aff).zip(unpack(dic)).and_then(|(aff, dic)| spellbook::Dictionary::new(&aff, &dic).ok());
        Self { italian: open(IT_AFF, IT_DIC), english: open(EN_AFF, EN_DIC) }
    }

    fn verdicts(&self, word: &str) -> (Verdict, Verdict) {
        let name = capitalized(word);
        let judge = |engine: &Option<spellbook::Dictionary>| match engine {
            Some(e) if e.check(word) || e.check(&name) => Verdict::Known,
            Some(_) => Verdict::Unknown,
            None => Verdict::Missing,
        };
        (judge(&self.italian), judge(&self.english))
    }

    fn forms(&self, word: &str, lang: Lang) -> Vec<String> {
        let engine = match lang {
            Lang::It => &self.italian,
            Lang::En => &self.english,
        };
        let mut out = Vec::new();
        if let Some(e) = engine {
            e.suggest(word, &mut out);
        }
        out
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
    fn italian_errors_are_found_with_the_bundled_dictionary() {
        let mut speller = Speller::default();
        let found = settle(&mut speller, Lang::En, "Correggi il carello: mostra un messagio e aggiorna la risposta del server.");
        assert_eq!(found, [("carello".into(), Some("carrello".into())), ("messagio".into(), Some("messaggio".into()))]);
        let found = settle(&mut Speller::default(), Lang::It, "Non so perchè la finestar resta aperta, sopratutto all'avvio.");
        assert_eq!(
            found,
            [
                ("perchè".into(), Some("perché".into())),
                ("finestar".into(), Some("finestra".into())),
                ("sopratutto".into(), Some("soprattutto".into())),
            ]
        );
    }

    #[test]
    fn correct_italian_and_mixed_sentences_have_no_notes() {
        for text in [
            "Vorrei che aggiornassimo le schede: mostrami l'elenco, spiegamelo e poi chiudila.",
            "Dovresti aggiornarlo, riavviarlo e controllarne l'uscita; se fallisce, rimuovilo.",
            "Se la città è più grande, però, ci sarà un'altra priorità: verificane la qualità.",
            "Nell'interfaccia dell'applicazione c'è quell'errore sull'icona, anch'io l'ho visto quest'anno.",
            "Fai il commit sul branch corrente, poi the build must pass before the merge.",
            "Il browser mostra un warning: please check the console and dimmi cosa dice.",
        ] {
            // Un `Speller` per testo: il thread avvisa il canale di chi lo ha avviato.
            let found = settle(&mut Speller::default(), Lang::It, text);
            assert!(found.is_empty(), "{text}: {found:?}");
        }
    }
}
