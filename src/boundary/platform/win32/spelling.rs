//! Correttore ortografico di Windows (Spell Checking API): i dizionari delle lingue installate
//! nel sistema, senza file da distribuire. Chiamate bloccanti, da un thread in background: un
//! suggerimento costa qualche millisecondo.
//! <https://learn.microsoft.com/en-us/windows/win32/api/spellcheck/nn-spellcheck-ispellchecker>

use windows::Win32::Globalization::{CORRECTIVE_ACTION_REPLACE, ISpellChecker, ISpellCheckerFactory, ISpellingError, SpellCheckerFactory};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree};
use windows::core::{HSTRING, PWSTR};

/// Forme lette al massimo per una parola.
const MAX_FORMS: usize = 12;

/// Correttore di una lingua. Resta nel thread che lo ha aperto.
pub struct SpellChecker(ISpellChecker);

impl SpellChecker {
    /// Apre il correttore della lingua `tag` (`it-IT`); `None` se Windows non ce l'ha.
    pub fn open(tag: &str) -> Option<Self> {
        let tag = HSTRING::from(tag);
        // SAFETY: COM è inizializzato in questo thread prima dell'uso; le interfacce si contano da sé.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let factory: ISpellCheckerFactory = CoCreateInstance(&SpellCheckerFactory, None, CLSCTX_INPROC_SERVER).ok()?;
            if !factory.IsSupported(&tag).ok()?.as_bool() {
                return None;
            }
            factory.CreateSpellChecker(&tag).ok().map(Self)
        }
    }

    fn first_error(&self, word: &HSTRING) -> Option<ISpellingError> {
        // SAFETY: `word` vive per tutta la chiamata.
        unsafe {
            let errors = self.0.Check(word).ok()?;
            let mut error = None;
            let _ = errors.Next(&mut error);
            error
        }
    }

    /// Vero se la parola è giusta (anche quando il correttore non risponde).
    pub fn knows(&self, word: &str) -> bool {
        self.first_error(&HSTRING::from(word)).is_none()
    }

    /// Forme proposte, dalla più probabile: prima la correzione automatica di Windows, se c'è.
    /// Windows tratta la parola come un inizio di frase e può mettere la maiuscola: per una parola
    /// minuscola si toglie, tranne ai nomi propri.
    pub fn forms(&self, word: &str) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for form in self.raw_forms(word) {
            let small = form.to_lowercase();
            let form = if form != small && word == word.to_lowercase() && self.knows(&small) { small } else { form };
            if !out.contains(&form) {
                out.push(form);
            }
        }
        out
    }

    fn raw_forms(&self, word: &str) -> Vec<String> {
        let word = HSTRING::from(word);
        let mut out = Vec::new();
        let mut take = |s: PWSTR| {
            // SAFETY: la stringa è allocata dal correttore e va liberata da chi la riceve.
            unsafe {
                if let Ok(text) = s.to_string()
                    && !text.is_empty()
                    && !out.contains(&text)
                {
                    out.push(text);
                }
                CoTaskMemFree(Some(s.0 as _));
            }
        };
        // SAFETY: i puntatori restituiti si leggono e si liberano una volta sola in `take`.
        unsafe {
            if let Some(error) = self.first_error(&word)
                && error.CorrectiveAction().is_ok_and(|a| a == CORRECTIVE_ACTION_REPLACE)
                && let Ok(text) = error.Replacement()
            {
                take(text);
            }
            if let Ok(list) = self.0.Suggest(&word) {
                for _ in 0..MAX_FORMS {
                    let (mut item, mut read) = ([PWSTR::null()], 0);
                    let _ = list.Next(&mut item, Some(&mut read));
                    if read == 0 || item[0].is_null() {
                        break;
                    }
                    take(item[0]);
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unknown_language_has_no_checker() {
        assert!(SpellChecker::open("xx-XX").is_none());
    }

    /// Solo dove Windows ha l'italiano: altrove non c'è niente da provare.
    #[test]
    fn italian_words_are_recognized_where_windows_has_italian() {
        let Some(it) = SpellChecker::open("it-IT") else { return };
        assert!(it.knows("carrello") && it.knows("aggiorniamo"));
        assert!(!it.knows("messagio"));
        assert!(it.forms("messagio").iter().any(|f| f == "messaggio"));
    }
}
