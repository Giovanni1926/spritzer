//! Che cosa legge «Analizza la prosa» (#275) di un campo della conversazione: le frasi scritte, senza
//! il materiale incollato, entro un limite di lunghezza. Le note sono in `chat_prose_notes.rs`.

use crate::entity::i18n::Lang;
use crate::entity::prompt::known::{Known, segment_known};
use crate::entity::prompt::prose::{Clause, Sentence, analyze};
use crate::entity::prompt::segment::{BlockKind, Origin};
use crate::entity::prompt::spell::{Lexicon, Spell};
use std::collections::HashSet;
use std::ops::Range;

/// Testo scritto (byte, senza il materiale) e proposizioni che si leggono al massimo: il confronto
/// cresce con il quadrato delle proposizioni e gira sul thread della finestra.
const MAX_WRITTEN: usize = 24_000;
const MAX_CLAUSES: usize = 200;
/// File del progetto di cui si ricordano i nomi.
const MAX_NAMED_FILES: usize = 20_000;

/// Le parole dei percorsi, in minuscolo: `prompt`, `glue`, `prompt_glue` da `src/prompt_glue.rs`.
pub(super) fn names_of(files: &[String]) -> HashSet<String> {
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
pub(super) fn read_prompt(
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

/// Prosa incollata (byte) che si legge come se fosse scritta a mano: oltre è un documento.
const MAX_PASTED_PROSE: usize = 4000;

/// Tratti di `text` che l'analisi della prosa salta. Un prompt preparato altrove e incollato va letto
/// come uno scritto qui: del materiale restano fuori codice, log, dati e i blocchi di provenienza nota.
pub(super) fn unread(text: &str, pasted: &[Range<usize>], known: &[Known], material: &[Range<usize>]) -> Vec<Range<usize>> {
    let prose: Vec<Range<usize>> = segment_known(text, pasted, known)
        .into_iter()
        .filter(|(b, k)| k.is_none() && b.origin == Origin::Pasted && b.kind == BlockKind::Prose)
        .map(|(b, _)| b.range)
        .collect();
    if prose.iter().map(Range::len).sum::<usize>() > MAX_PASTED_PROSE {
        return material.to_vec();
    }
    let mut out = Vec::new();
    for m in material {
        let mut at = m.start;
        for p in prose.iter().filter(|p| p.start < m.end && m.start < p.end) {
            if at < p.start {
                out.push(at..p.start);
            }
            at = at.max(p.end);
        }
        if at < m.end {
            out.push(at..m.end);
        }
    }
    // Le righe vuote fra due paragrafi incollati non sono materiale.
    out.retain(|r| !text[r.clone()].trim().is_empty());
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::prompt::spell::Verdict;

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

    #[test]
    fn names_of_the_project_are_words() {
        let files = ["src/control/app/prompt_glue.rs", "docs/kb/README.md", ".github/dependabot.yml", "a/b.c"].map(String::from);
        let set = names_of(&files);
        for word in ["src", "control", "prompt_glue", "prompt", "glue", "readme", "github", "dependabot"] {
            assert!(set.contains(word), "{word}");
        }
        assert!(!set.contains("a") && !set.contains("rs"));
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
        let spell = Spell::new(Lang::It, true, Vec::new(), Vec::new());
        let read = |text: &str, pasted: &[Range<usize>]| read_prompt(text, pasted, Lang::It, &spell, &EveryWord, &|_| false);
        let line = "Aggiungi il campo totale alla griglia.\n";
        let text = format!("Non aggiungere dipendenze.\nInstalla zod per la validazione.\n{}", line.repeat(2000));
        assert_eq!(read(&text, &[]).1.len(), MAX_CLAUSES);
        // Una richiesta dopo un incollato lungo si legge.
        let log = "riga del log\n".repeat(9000);
        let text = format!("Non aggiungere dipendenze.\n{log}Installa zod per la validazione.");
        let pasted = 27..27 + log.len();
        let (sentences, _) = read(&text, std::slice::from_ref(&pasted));
        assert_eq!(sentences.iter().map(|s| &text[s.range.clone()]).collect::<Vec<_>>(), ["Non aggiungere dipendenze", "Installa zod per la validazione"]);
    }

    #[test]
    fn a_pasted_prompt_is_read_and_pasted_code_is_not() {
        let prompt = "Prepara l'esportazione mensile degli ordini.\n\nIl report deve essere anonimo.\n\nMostra il nome del cliente in ogni riga del report.";
        let whole = std::slice::from_ref(&(0..prompt.len())).to_vec();
        assert!(unread(prompt, &whole, &[], &whole).is_empty());
        // Con una riga scritta sotto non cambia.
        let more = format!("{prompt}\n\nAggiungi i test.");
        assert!(unread(&more, &whole, &[], &whole).is_empty());
        let code = "fn main() {\n    let x = 1;\n    println!(\"{x}\");\n}\n";
        let text = format!("Correggi questo.\n\n{code}");
        let pasted = [text.len() - code.len()..text.len()];
        let kept: usize = unread(&text, &pasted, &[], &pasted).iter().map(Range::len).sum();
        assert!(kept + 2 >= code.len(), "{kept}");
        // Un documento lungo resta materiale.
        let long = "Il cliente racconta come usa il programma ogni giorno. ".repeat(100);
        let all = std::slice::from_ref(&(0..long.len())).to_vec();
        assert_eq!(unread(&long, &all, &[], &all), all);
    }
}
