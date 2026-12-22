//! Finestra del prompt: rischio secondo i permessi veri (#155). La regola sta in
//! `entity::prompt::risk`; qui si raccolgono i fatti (connessione SQL che l'agente userebbe e
//! branch della cartella di destinazione) e la sua nota prende il posto di quelle di
//! «operazione rischiosa» del lint per la stessa operazione, così ne resta una sola con lo stesso
//! «Spegni regola».
//!
//! Finché connessione o branch non sono noti la gravità resta alta, come quella del lint. Il
//! permesso è quello di `spritzer-sql` e di MCP, che guardano solo `cli_writes`: una connessione
//! in sola lettura con le scritture dell'agente accese non è in sola lettura per l'agente. Le note
//! riportano solo il nome della connessione e del branch; nessuna connessione viene aperta.

use super::App;
use crate::entity::i18n::{Lang, fill_lang, t};
use crate::entity::prompt::lint::{self, RuleId};
use crate::entity::prompt::risk::{self, Rule, Severity, SqlAccess};
use crate::entity::sql::SqlConnection;
use std::ops::Range;

/// Fatti del workspace per la nota.
#[derive(Clone, Debug, Default)]
pub(super) struct RiskFacts {
    /// La connessione più rischiosa fra quelle possibili, con `read_only` vero solo se l'agente
    /// non può scrivere; `None` se non ce ne sono.
    pub connection: Option<SqlConnection>,
    /// Branch della cartella di destinazione; `None` finché non è noto.
    pub branch: Option<String>,
}

#[derive(Default)]
pub(super) struct PromptRiskState {
    /// Cartella e branch letto (`None` in lettura) usati dall'ultima analisi.
    seen: Option<(String, Option<Option<String>>)>,
}

/// `name` compare in `text` come parola, senza badare alle maiuscole.
fn cites(text: &str, name: &str) -> bool {
    let (text, name) = (text.to_lowercase(), name.trim().to_lowercase());
    let word = |c: char| c.is_alphanumeric() || c == '_';
    !name.is_empty()
        && text
            .match_indices(&name)
            .any(|(i, m)| !text[..i].ends_with(word) && !text[i + m.len()..].starts_with(word))
}

/// La connessione più rischiosa fra quelle nominate in `text`; senza nomi, fra quelle con le
/// tabelle citate (`holders`); altrimenti fra tutte.
fn worst_connection(text: &str, connections: &[SqlConnection], holders: &[String]) -> Option<SqlConnection> {
    let mut pool: Vec<&SqlConnection> = connections.iter().filter(|c| cites(text, &c.name)).collect();
    if pool.is_empty() {
        pool = connections.iter().filter(|c| holders.contains(&c.name)).collect();
    }
    if pool.is_empty() {
        pool = connections.iter().collect();
    }
    pool.into_iter()
        .map(|c| SqlConnection { read_only: c.read_only && !c.cli_writes, ..c.clone() })
        .min_by_key(|c| match risk::sql_access(c) {
            SqlAccess::AgentWrites => 0,
            SqlAccess::NoAgentWrites => 1,
            SqlAccess::ReadOnly => 2,
        })
}

/// L'operazione a cui si riferisce una parola segnata dal lint.
fn kind(word: &str) -> Option<Rule> {
    let word = word.to_ascii_lowercase();
    if ["rebase", "push", "reset"].iter().any(|w| word.contains(w)) {
        Some(Rule::GitRewrite)
    } else if ["delete", "drop", "truncate"].iter().any(|w| word.contains(w)) {
        Some(Rule::SqlWrite)
    } else {
        None
    }
}

fn blank(text: &str, ranges: &[Range<usize>]) -> String {
    text.char_indices()
        .flat_map(|(i, c)| {
            let gone = c != '\n' && ranges.iter().any(|r| r.contains(&i));
            std::iter::repeat_n(if gone { ' ' } else { c }, if gone { c.len_utf8() } else { 1 })
        })
        .collect()
}

fn message(note: &risk::RiskNote, severity: Severity, lang: Lang) -> String {
    let word = note.matched.to_ascii_lowercase();
    let delete = ["delete", "drop", "truncate", "cancella", "cancellare", "elimina", "eliminare", "rimuovi", "rimuovere", "svuota", "svuotare"]
        .contains(&word.as_str());
    match note.rule {
        Rule::GitRewrite => match (severity, note.branch.as_deref()) {
            (Severity::High, Some(branch)) => fill_lang(
                lang,
                "Rischio alto: «{}» sul branch condiviso «{}» riscrive la cronologia per tutti. Lavora su un branch nuovo o in un worktree e non riscrivere main, master o develop.",
                &[&note.matched, branch],
            ),
            (Severity::High, None) => fill_lang(
                lang,
                "Rischio alto: «{}» riscrive la cronologia e il branch non è noto. Salva il commit corrente e indica il branch di destinazione prima di procedere.",
                &[&note.matched],
            ),
            _ => fill_lang(
                lang,
                "Rischio medio: «{}» riscrive la cronologia. Salva il commit corrente e indica il branch di destinazione prima di procedere.",
                &[&note.matched],
            ),
        },
        Rule::SqlWrite => {
            let name = note.connection.as_deref();
            if severity == Severity::Info {
                let it = if delete {
                    "Operazione rischiosa, ma la connessione «{}» è in sola lettura: l'agente non potrà cancellare."
                } else {
                    "Operazione rischiosa, ma la connessione «{}» è in sola lettura: l'agente non potrà eseguire la scrittura."
                };
                return fill_lang(lang, it, &[name.unwrap_or_default()]);
            }
            let head = match (severity, name) {
                (Severity::High, Some(c)) => {
                    fill_lang(lang, "Rischio alto: la connessione «{}» permette le scritture all'agente.", &[c])
                }
                (Severity::Medium, Some(c)) => {
                    fill_lang(lang, "Rischio medio: operazione di scrittura senza vincoli sulla connessione «{}».", &[c])
                }
                _ => t(lang, "Rischio alto: operazione di scrittura senza vincoli.").to_string(),
            };
            let missing = if delete {
                t(lang, "Come si riconoscono i duplicati? Esegui una SELECT di controllo prima della DELETE.").to_string()
            } else if ["update", "aggiorna", "aggiornare", "modifica", "modificare"].contains(&word.as_str()) {
                t(lang, "Quali righe vuoi cambiare? Esegui una SELECT di controllo prima della UPDATE.").to_string()
            } else {
                fill_lang(
                    lang,
                    "Indica quali righe e con quale vincolo; esegui una SELECT di controllo prima di {}.",
                    &[&word.to_ascii_uppercase()],
                )
            };
            format!("{head} {missing}")
        }
    }
}

/// Sostituisce in `notes` le note «operazione rischiosa» con quelle dei permessi veri, una per
/// tipo di operazione; le operazioni che la regola del rischio non conosce (`rm -rf`, deploy…)
/// restano quelle del lint.
pub(super) fn refine(
    notes: &mut Vec<lint::Note>,
    text: &str,
    material: &[Range<usize>],
    facts: &RiskFacts,
    ctx: &lint::Context,
) {
    let rule = RuleId::OperazioneRischiosa;
    if ctx.disabled.iter().any(|d| d == rule.id()) || (ctx.answering_question && lint::is_short_answer(text)) {
        return;
    }
    let scope = blank(&lint::risk_scope(text), material);
    let connections = facts.connection.as_slice();
    for found in risk::assess(&scope, connections, facts.branch.as_deref()) {
        let known = match found.rule {
            Rule::SqlWrite => facts.connection.is_some(),
            Rule::GitRewrite => facts.branch.is_some(),
        };
        let severity = if known { found.severity } else { Severity::High };
        notes.retain(|n| n.rule != rule || kind(&text[n.range.clone()]) != Some(found.rule));
        notes.push(lint::Note {
            rule,
            title: rule.title(ctx.lang),
            message: message(&found, severity, ctx.lang),
            severity: match severity {
                Severity::Info => lint::Severity::Low,
                Severity::Medium => lint::Severity::Medium,
                Severity::High => lint::Severity::High,
            },
            range: found.range,
        });
    }
    notes.sort_by_key(|n| (n.range.start, n.range.end));
}

impl App {
    /// Fatti per la nota di rischio di `text`; il branch si legge solo se il testo tocca git.
    pub(super) fn prompt_risk_facts(&mut self, text: &str) -> RiskFacts {
        let connection = worst_connection(text, &self.config.sql.connections, &self.prompt.sql.holders);
        self.prompt.risk.seen = None;
        let mut branch = None;
        if risk::assess(text, &[], None).iter().any(|n| n.rule == Rule::GitRewrite) {
            let cwd = self.prompt.destination.and_then(|id| self.panes.get(&id)).map(|p| p.cwd.clone());
            if let Some(cwd) = cwd.filter(|c| !c.is_empty()) {
                let read = self.prompt_vars_branch(&cwd);
                branch = read.clone().flatten();
                self.prompt.risk.seen = Some((cwd, read));
            }
        }
        RiskFacts { connection, branch }
    }

    /// Il branch usato dalla nota è arrivato o è cambiato: il «Dopo» si rifà.
    pub(super) fn prompt_risk_arrived(&mut self) -> bool {
        let Some((cwd, seen)) = self.prompt.risk.seen.clone() else { return false };
        if self.explorer.prompt_snapshot().is_none() {
            return false;
        }
        self.prompt_vars_branch(&cwd) != seen
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DELETE: &str = "cancella dalla tabella ordini le righe duplicate";
    const REBASE: &str = "fai un rebase e poi push";

    fn conn(name: &str, read_only: bool, cli_writes: bool) -> SqlConnection {
        SqlConnection { name: name.into(), read_only, cli_writes, ..Default::default() }
    }

    fn run(text: &str, connections: &[SqlConnection], branch: Option<&str>, ctx: &lint::Context) -> Vec<lint::Note> {
        let facts = RiskFacts {
            connection: worst_connection(text, connections, &[]),
            branch: branch.map(str::to_string),
        };
        let mut notes = lint::lint(text, ctx);
        refine(&mut notes, text, &[], &facts, ctx);
        notes.retain(|n| n.rule == RuleId::OperazioneRischiosa);
        notes
    }

    fn one(text: &str, connections: &[SqlConnection], branch: Option<&str>) -> lint::Note {
        let mut notes = run(text, connections, branch, &lint::Context::new());
        assert_eq!(notes.len(), 1, "{notes:?}");
        notes.remove(0)
    }

    #[test]
    fn i20_sql_cases() {
        let n = one(DELETE, &[conn("prova", false, true)], None);
        assert_eq!(n.severity, lint::Severity::High);
        assert!(n.message.contains("duplicati") && n.message.contains("SELECT"), "{}", n.message);
        let n = one(DELETE, &[conn("prova", true, false)], None);
        assert_eq!(n.severity, lint::Severity::Low);
        assert!(n.message.contains("sola lettura") && n.message.contains("non potrà cancellare"), "{}", n.message);
    }

    #[test]
    fn i20_git_cases_give_one_note() {
        let n = one(REBASE, &[], Some("main"));
        assert_eq!((n.severity, &REBASE[n.range.clone()]), (lint::Severity::High, "rebase"));
        assert_eq!(one(REBASE, &[], Some("feature/x")).severity, lint::Severity::Medium);
    }

    #[test]
    fn unknown_branch_or_connection_stays_high() {
        assert_eq!(one(REBASE, &[], None).severity, lint::Severity::High);
        let n = one("delete from ordini", &[], Some("feature/x"));
        assert_eq!(n.severity, lint::Severity::High);
        assert!(!n.message.contains('«'), "{}", n.message);
    }

    #[test]
    fn read_only_with_agent_writes_is_not_read_only() {
        assert_eq!(one(DELETE, &[conn("prova", true, true)], None).severity, lint::Severity::High);
    }

    #[test]
    fn the_riskiest_possible_connection_counts() {
        let both = [conn("prova", true, false), conn("produzione", false, true)];
        assert_eq!(worst_connection(DELETE, &both, &[]).unwrap().name, "produzione");
        assert_eq!(worst_connection("su Prova cancella le righe", &both, &[]).unwrap().name, "prova");
        assert_eq!(worst_connection("approva", &both, &[]).unwrap().name, "produzione");
        assert_eq!(worst_connection(DELETE, &both, &["prova".to_string()]).unwrap().name, "prova");
    }

    #[test]
    fn constraints_code_pasted_text_and_muting_silence_it() {
        let ctx = lint::Context::new();
        let writable = [conn("prova", false, true)];
        assert!(run("cancella solo le righe della tabella ordini di ieri", &writable, None, &ctx).is_empty());
        assert!(run("spiega `git rebase`", &[], Some("main"), &ctx).is_empty());
        let mut notes = Vec::new();
        refine(&mut notes, REBASE, &[0..REBASE.len()], &RiskFacts::default(), &ctx);
        assert!(notes.is_empty());
        let muted = lint::Context { disabled: vec![RuleId::OperazioneRischiosa.id().into()], ..lint::Context::new() };
        assert!(run(DELETE, &writable, None, &muted).is_empty());
    }

    #[test]
    fn other_risky_operations_keep_the_lint_note() {
        let text = "fai push e poi il deploy";
        let notes = run(text, &[], Some("feature/x"), &lint::Context::new());
        let got: Vec<(&str, lint::Severity)> = notes.iter().map(|n| (&text[n.range.clone()], n.severity)).collect();
        assert_eq!(got, [("push", lint::Severity::Medium), ("deploy", lint::Severity::High)]);
    }

    #[test]
    fn messages_are_translated() {
        let ctx = lint::Context { lang: Lang::En, ..lint::Context::new() };
        let notes = run(REBASE, &[], Some("develop"), &ctx);
        assert!(notes[0].message.starts_with("High risk"), "{}", notes[0].message);
    }
}
