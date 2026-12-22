//! Dal «Prima» al «Dopo»: segmentazione (#134), riduzioni del materiale incollato (#135) ed
//! emissione (#136), con il peso in token delle due versioni (#133).
//!
//! Si riduce solo ciò che è stato incollato; il testo scritto a mano, recinti di codice compresi,
//! resta parola per parola. Ogni riduzione ha un id che dipende dal tipo e dal testo del blocco:
//! un «Annulla» vale quindi per quel contenuto, anche se intorno il prompt cambia, e non passa
//! mai a un altro blocco (un segreto oscurato non riappare per un indice spostato).

use super::compress::{self, Compressed, ansi, drain, grid, json, secret, trace};
use super::emit;
use super::secret::KnownSecrets;
use super::segment::{BlockKind, Origin, segment};
use crate::entity::tokens::{TextKind, estimate};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;

/// Passo di riduzione applicato a un blocco.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Step {
    Ansi,
    Log,
    Trace,
    Json,
    Grid,
    Secret,
}

impl Step {
    /// Etichetta della voce (testo italiano del dizionario, vedi `i18n.rs`).
    pub fn label(self) -> &'static str {
        match self {
            Step::Ansi => "colori del terminale tolti",
            Step::Log => "log raggruppato",
            Step::Trace => "stack trace ridotto",
            Step::Json => "JSON ridotto alla forma",
            Step::Grid => "griglia ridotta",
            Step::Secret => "segreti oscurati",
        }
    }

    fn run(self, text: &str, files: &[String]) -> Compressed {
        match self {
            Step::Ansi => ansi::compress(text),
            Step::Log => drain::compress(text),
            // Senza l'elenco dei file del workspace ogni frame risulterebbe estraneo e
            // sparirebbero anche quelli utili: lo stack trace resta intero.
            Step::Trace if files.is_empty() => Compressed::unchanged(text),
            Step::Trace => trace::compress(text, files),
            Step::Json => json::compress(text),
            Step::Grid => grid::compress(text),
            Step::Secret => secret::compress(text),
        }
    }
}

/// Riduzione disponibile su un blocco, applicata o annullata dall'utente.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reduction {
    pub id: usize,
    pub step: Step,
    /// Variazione percentuale dei token del blocco (negativa); `None` se non fa risparmiare.
    pub saving_pct: Option<i32>,
    pub undone: bool,
}

/// Il «Dopo» con le riduzioni e i pesi.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Output {
    pub after: String,
    pub reductions: Vec<Reduction>,
    /// Nomi dei segreti noti oscurati per valore (mai i valori); non si annulla.
    pub obscured: Vec<String>,
    pub tokens_before: u64,
    pub tokens_after: u64,
}

struct Part {
    range: Range<usize>,
    pasted: bool,
    kind: BlockKind,
}

/// Calcola il «Dopo» di `text`. `pasted` sono gli intervalli (byte) incollati, `undone` gli id
/// delle riduzioni annullate, `files` i file del workspace relativi alla radice, `refs` i
/// riferimenti risolti da mettere in coda, `secrets` i segreti noti: si oscurano sull'intero
/// testo prima di segmentare e ridurre, così nessuna riduzione li spezza o li riporta.
pub fn run(
    text: &str,
    pasted: &[Range<usize>],
    undone: &[usize],
    files: &[String],
    refs: &[emit::Reference],
    secrets: &KnownSecrets,
) -> Output {
    let mut out = Output::default();
    // Il peso del «Prima» è quello del testo scritto, non di quello oscurato.
    for (range, parts) in groups(text, pasted) {
        out.tokens_before += estimate(&text[range], text_kind(parts[0].kind));
    }
    let (masked, moved) = secrets.mask_pasted(text, pasted);
    out.obscured = masked.names;
    let (text, pasted) = (masked.text.as_str(), moved.as_slice());
    let refs: Vec<emit::Reference> = refs
        .iter()
        .map(|r| emit::Reference { term: secrets.obscure(&r.term).text, target: secrets.obscure(&r.target).text, quoted: r.quoted })
        .collect();
    let mut blocks: Vec<emit::Block> = Vec::new();
    let mut weight = 0;
    let mut chars = 0;
    for (_, parts) in groups(text, pasted) {
        let kind = parts[0].kind;
        let mut body = String::new();
        for p in &parts {
            let source = &text[p.range.clone()];
            if p.pasted {
                body.push_str(&reduce(source, kind, undone, files, secrets, &mut out.reductions));
            } else {
                body.push_str(source);
            }
        }
        let body = body.trim_matches(['\n', '\r']);
        if body.is_empty() {
            continue;
        }
        weight += estimate(body, text_kind(kind));
        chars += body.chars().count();
        blocks.push(match emit_kind(kind) {
            emit::Kind::Prose => emit::Block::prose(body),
            k => emit::Block::material(k, body, None),
        });
    }
    out.after = emit::emit(&blocks, &[], &refs);
    // Tag e righe vuote aggiunti dall'emissione.
    let extra: String = out.after.chars().skip(chars).collect();
    out.tokens_after = weight + estimate(&extra, TextKind::Prose);
    out
}

/// Righe di prosa incollata che valgono ancora come una frase dell'utente.
const MAX_PASTED_SENTENCE_LINES: usize = 3;

/// Tratti incollati che sono materiale: note e riferimenti li saltano. Vale invece come scritto a
/// mano un nome incollato dentro una riga, o una frase breve incollata che è tutto il prompt; una
/// riga d'errore sotto la propria domanda resta materiale.
pub fn material(text: &str, pasted: &[Range<usize>]) -> Vec<Range<usize>> {
    let blank = |s: &str| s.trim().is_empty();
    let mut at = 0;
    let mut only_pasted = true;
    for r in pasted {
        only_pasted &= text.get(at..r.start).is_none_or(blank);
        at = r.end;
    }
    only_pasted &= text.get(at..).is_none_or(blank);
    let blocks = segment(text, pasted);
    let is_material = |r: &Range<usize>| {
        let lines = text.get(r.clone()).map_or(0, |s| s.trim().lines().count());
        let line_before = text.get(..r.start).and_then(|s| s.rsplit('\n').next()).unwrap_or_default();
        let line_after = text.get(r.end..).and_then(|s| s.split('\n').next()).unwrap_or_default();
        let inline = lines == 1 && !(blank(line_before) && blank(line_after));
        let prose = || blocks.iter().filter(|b| b.range.start < r.end && r.start < b.range.end).all(|b| b.kind == BlockKind::Prose);
        let sentence = only_pasted && lines <= MAX_PASTED_SENTENCE_LINES && (lines == 1 || prose());
        !(inline || sentence)
    };
    pasted.iter().filter(|r| is_material(r)).cloned().collect()
}

/// Blocchi da emettere: i tratti di prosa vicini si uniscono (una parola incollata a metà frase
/// non spezza la frase), il codice scritto a mano e il materiale incollato dentro una riga
/// valgono come prosa.
fn groups(text: &str, pasted: &[Range<usize>]) -> Vec<(Range<usize>, Vec<Part>)> {
    let mut out: Vec<(Range<usize>, Vec<Part>)> = Vec::new();
    for b in segment(text, pasted) {
        let pasted = b.origin == Origin::Pasted;
        let at_line_start = text[..b.range.start].is_empty() || text[..b.range.start].ends_with('\n');
        let at_line_end = b.text(text).ends_with('\n') || matches!(text[b.range.end..].chars().next(), None | Some('\n' | '\r'));
        let kind = if pasted && at_line_start && at_line_end { b.kind } else { BlockKind::Prose };
        let part = Part { range: b.range.clone(), pasted, kind };
        match out.last_mut() {
            Some((r, parts)) if kind == BlockKind::Prose && parts[0].kind == BlockKind::Prose => {
                r.end = b.range.end;
                parts.push(part);
            }
            _ => out.push((b.range, vec![part])),
        }
    }
    out
}

fn reduce(
    source: &str,
    kind: BlockKind,
    undone: &[usize],
    files: &[String],
    secrets: &KnownSecrets,
    out: &mut Vec<Reduction>,
) -> String {
    let steps: &[Step] = match kind {
        BlockKind::Log => &[Step::Ansi, Step::Log, Step::Trace, Step::Secret],
        BlockKind::StackTrace => &[Step::Ansi, Step::Trace, Step::Secret],
        BlockKind::Json => &[Step::Ansi, Step::Secret, Step::Json],
        BlockKind::Grid => &[Step::Ansi, Step::Secret, Step::Grid],
        BlockKind::Prose | BlockKind::Code | BlockKind::Diff => &[Step::Ansi, Step::Secret],
    };
    let mut text = source.to_string();
    for &step in steps {
        let mut c: compress::Compressed = step.run(&text, files);
        // Una riduzione non deve ricomporre un valore noto.
        c.text = secrets.obscure(&c.text).text;
        if c.text == text {
            continue;
        }
        let id = reduction_id(step, source);
        let off = undone.contains(&id);
        let (before, after) = (estimate(&text, text_kind(kind)), estimate(&c.text, text_kind(kind)));
        let saving_pct = (after < before).then(|| -(((before - after) * 100 / before.max(1)) as i32)).filter(|p| *p != 0);
        // Lo stesso testo incollato due volte ha un solo id: una sola voce nell'elenco.
        if !out.iter().any(|r| r.id == id) {
            out.push(Reduction { id, step, saving_pct, undone: off });
        }
        if !off {
            text = c.text;
        }
    }
    text
}

fn reduction_id(step: Step, source: &str) -> usize {
    let mut h = DefaultHasher::new();
    (step, source).hash(&mut h);
    h.finish() as usize
}

fn text_kind(kind: BlockKind) -> TextKind {
    match kind {
        BlockKind::Prose => TextKind::Prose,
        BlockKind::Code | BlockKind::Diff => TextKind::Code,
        BlockKind::Log | BlockKind::StackTrace | BlockKind::Json | BlockKind::Grid => TextKind::Output,
    }
}

fn emit_kind(kind: BlockKind) -> emit::Kind {
    match kind {
        BlockKind::Prose => emit::Kind::Prose,
        BlockKind::Code => emit::Kind::Code,
        BlockKind::Log => emit::Kind::Log,
        BlockKind::StackTrace => emit::Kind::StackTrace,
        BlockKind::Json => emit::Kind::Json,
        BlockKind::Grid => emit::Kind::Grid,
        BlockKind::Diff => emit::Kind::Diff,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOG: &str = include_str!("compress/testdata/cargo_test_sql.log");

    fn files() -> Vec<String> {
        vec!["src/entity/sql.rs".to_string()]
    }

    #[test]
    fn written_text_is_untouched() {
        for text in ["il test di split non passa più", "prima\n\n```rust\nfn a() {}\n```\n\ndopo"] {
            let o = run(text, &[], &[], &files(), &[], &KnownSecrets::new());
            assert_eq!(o.after, text);
            assert!(o.reductions.is_empty());
            assert_eq!(o.tokens_after, o.tokens_before);
        }
        assert_eq!(run("", &[], &[], &[], &[], &KnownSecrets::new()), Output::default());
    }

    #[test]
    fn pasted_word_does_not_split_the_sentence() {
        let text = "guarda fn main() {} e sistemalo";
        let o = run(text, &[7..19], &[], &files(), &[], &KnownSecrets::new());
        assert_eq!(o.after, text);
    }

    #[test]
    fn pasted_log_is_reduced_and_goes_before_the_question() {
        let log = LOG.replace("\r\n", "\n");
        let question = "il test di split non passa più, sistemalo";
        let text = format!("{question}\n\n{log}");
        let o = run(&text, &[question.len() + 2..text.len()], &[], &files(), &[], &KnownSecrets::new());
        assert!(o.after.ends_with(question), "{}", o.after);
        assert!(o.after.starts_with('<'));
        assert!(o.after.contains("split_plsql_units ... FAILED"));
        assert!(o.tokens_after * 2 < o.tokens_before, "{} -> {}", o.tokens_before, o.tokens_after);
        assert!(o.reductions.iter().any(|r| r.saving_pct.is_some_and(|p| p < -50)));
    }

    #[test]
    fn undo_survives_edits_elsewhere() {
        let log = LOG.replace("\r\n", "\n");
        let first = run(&log, &[0..log.len()], &[], &files(), &[], &KnownSecrets::new());
        let undone: Vec<usize> = first.reductions.iter().map(|r| r.id).collect();
        let text = format!("altra frase\n\n{log}");
        let again = run(&text, &[13..text.len()], &undone, &files(), &[], &KnownSecrets::new());
        assert!(!again.reductions.is_empty());
        assert!(again.reductions.iter().all(|r| r.undone), "{:?}", again.reductions);
        assert_eq!(again.after.matches(" ... ok").count(), log.matches(" ... ok").count());
    }

    #[test]
    fn without_workspace_files_traces_stay_whole() {
        let log = LOG.replace("\r\n", "\n");
        let o = run(&log, &[0..log.len()], &[], &[], &[], &KnownSecrets::new());
        assert!(o.reductions.iter().all(|r| r.step != Step::Trace));
    }

    #[test]
    fn secret_is_masked_even_inside_a_sentence() {
        let key = "sk-ant-api03-Zx9Qw7Er5Ty3Ui1Op8As6Df4Gh2Jk0Lz";
        let text = format!("usa {key} per provare");
        let o = run(&text, &[4..4 + key.len()], &[], &[], &[], &KnownSecrets::new());
        assert!(!o.after.contains(key), "{}", o.after);
        let id = o.reductions[0].id;
        assert!(run(&text, &[4..4 + key.len()], &[id], &[], &[], &KnownSecrets::new()).after.contains(key));
    }

    /// Dalla recensione di #146: una frase incollata si controlla come se fosse scritta a mano.
    #[test]
    fn a_pasted_sentence_is_not_material() {
        for s in ["guarda split_plsql_units", "«guarda parse_staus", "guarda questo file"] {
            assert!(material(s, &[0..s.len()]).is_empty(), "{s}");
        }
        // Un nome incollato a metà frase.
        assert!(material("guarda split_plsql_units qui", &[7..24]).is_empty());
        // Una riga d'errore sotto la domanda.
        assert_eq!(material("perche?\nERRORE GRAVE", &[8..20]), [8..20]);
        let log = "running 2 tests\ntest a ... ok\ntest b ... FAILED\nerror: test failed\n";
        let text = format!("perché?\n\n{log}");
        assert_eq!(material(&text, &[9..text.len()]), [9..text.len()]);
        let long = "una frase\n".repeat(20);
        assert_eq!(material(&long, &[0..long.len()]).len(), 1);
    }

    fn known() -> KnownSecrets {
        let mut s = KnownSecrets::new();
        s.push("DB_PASSWORD", "estate2024");
        s.push("prova", "s3greto;finto");
        s
    }

    #[test]
    fn case_i19_known_secrets_are_masked_with_their_name() {
        let text = "Connection failed: password=estate2024\nServer=db;PWD={s3greto;finto}\n";
        let o = run(text, &[0..text.len()], &[], &[], &[], &known());
        assert!(o.after.contains("password=‹DB_PASSWORD›"), "{}", o.after);
        assert!(o.after.contains("PWD={‹prova›}"), "{}", o.after);
        assert_eq!(o.obscured, ["DB_PASSWORD", "prova"]);
        assert!(!format!("{o:?}").contains("estate2024"));
        assert!(!format!("{o:?}").contains("s3greto"));
    }

    #[test]
    fn known_secrets_survive_reductions_undo_and_references() {
        // Valore spezzato da colori, testo scritto a mano e riferimenti: nulla trapela, neanche
        // annullando tutte le riduzioni.
        let text = "errore con estate2024\n\x1b[31mERROR estate\x1b[0m2024 rifiutata\n";
        let pasted = [text.find('\x1b').unwrap()..text.len()];
        let refs = [emit::Reference::quote("estate2024", "src/a.rs estate2024")];
        let first = run(text, &pasted, &[], &[], &refs, &known());
        let undone: Vec<usize> = first.reductions.iter().map(|r| r.id).collect();
        let second = run(text, &pasted, &undone, &[], &refs, &known());
        for o in [first, second] {
            assert!(!o.after.contains("estate"), "{}", o.after);
            assert!(o.after.contains("‹DB_PASSWORD›"));
        }
    }
}
