//! Finestra del prompt: tipo di compito e caselle mancanti (#164, I-29).
//!
//! La regola pura sta in `entity::prompt::task`; qui si legge senza bloccare la UI il branch
//! corrente della cartella di destinazione (tramite `prompt_vars_branch`, lo stesso meccanismo
//! di `prompt_risk_glue.rs`), si trasformano le note in `PromptNote` nella lingua dell'interfaccia
//! rispettando `prompt_lint_disabled` e si conserva il perimetro dichiarato per l'hook (#161).

use super::App;
use crate::boundary::ui::explorer::{NoteSeverity, PromptNote};
use crate::entity::i18n::{Lang, fill_lang, t};
use crate::entity::prompt::lint::{self, RuleId};
use crate::entity::prompt::review::Family;
use crate::entity::prompt::task::{self, Analysis, Note, TaskKind};

/// Stato del tipo di compito e del perimetro nella finestra del prompt.
#[derive(Default)]
pub(super) struct PromptTaskState {
    /// Cartella e branch letto (`None` in lettura) usati dall'ultima analisi.
    seen: Option<(String, Option<Option<String>>)>,
    /// Perimetro dichiarato nel prompt (`task::declared_scope`), conservato per l'hook (#161).
    pub(super) scope: Vec<String>,
    /// Ultima analisi del tipo di compito.
    pub(super) analysis: Option<Analysis>,
}

/// Esito dell'analisi pura del collegamento: modello del compito e note per la finestra.
pub(super) struct TaskOutput {
    pub analysis: Analysis,
    pub notes: Vec<PromptNote>,
}

fn is_disabled(note: &Note, disabled: &[String]) -> bool {
    let rule = note.rule();
    disabled.iter().any(|d| d == rule || (rule == "verification" && d == RuleId::VerificaAssente.id()))
}

fn note_severity(note: &Note) -> NoteSeverity {
    match note {
        Note::QuestionAnswer => NoteSeverity::Info,
        Note::Missing { .. } | Note::RefactorScope => NoteSeverity::Suggestion,
        Note::SharedBranchDelivery { .. } => NoteSeverity::Warning,
    }
}

fn note_title(kind: Option<TaskKind>, lang: Lang) -> String {
    match kind {
        Some(k) => fill_lang(lang, "Compito ({})", &[k.label(lang)]),
        None => t(lang, "Compito").to_string(),
    }
}

pub(super) fn filter_notes(
    analysis: &Analysis,
    lang: Lang,
    disabled: &[String],
    skip_verification: bool,
    template_used: bool,
) -> Vec<PromptNote> {
    let title = note_title(analysis.kind, lang);
    analysis
        .notes
        .iter()
        .filter(|n| !is_disabled(n, disabled) && !(skip_verification && n.rule() == "verification"))
        .filter(|n| !(template_used && matches!(n, Note::Missing { .. } | Note::RefactorScope)))
        .map(|n| PromptNote {
            range: 0..0,
            title: match n {
                Note::SharedBranchDelivery { .. } => t(lang, "Consegna su un branch condiviso").to_string(),
                _ => title.clone(),
            },
            message: n.text(lang),
            severity: note_severity(n),
            family: match n {
                Note::Missing { .. } | Note::RefactorScope => Family::CaselleMancanti,
                Note::QuestionAnswer => Family::RispostaDomanda,
                Note::SharedBranchDelivery { .. } => Family::ConsegnaBranchCondiviso,
            },
            action: None,
            secondary_action: None,
            choices: Vec::new(),
            files: Vec::new(),
        })
        .collect()
}

fn notes_from_analysis(analysis: &Analysis, lang: Lang, disabled: &[String], template_used: bool) -> Vec<PromptNote> {
    filter_notes(analysis, lang, disabled, false, template_used)
}

/// Analizza il tipo di compito di `text` sul `branch` corrente e produce le note nella lingua
/// dell'interfaccia, rispettando le regole spente e le risposte brevi a domande dell'agente.
pub(super) fn analyze(text: &str, branch: Option<&str>, ctx: &lint::Context) -> TaskOutput {
    if text.trim().is_empty() || (ctx.answering_question && lint::is_short_answer(text)) {
        let scope = if text.trim().is_empty() { Vec::new() } else { task::declared_scope(text) };
        return TaskOutput {
            analysis: Analysis {
                kind: None,
                missing: Vec::new(),
                notes: Vec::new(),
                scope,
                delivery: task::Delivery::default(),
            },
            notes: Vec::new(),
        };
    }
    let analysis = task::analyze(text, branch);
    let notes = notes_from_analysis(&analysis, ctx.lang, &ctx.disabled, ctx.template_used);
    TaskOutput { analysis, notes }
}

impl App {
    /// Note del tipo di compito per `text`, aggiornando il perimetro dichiarato e avviando la
    /// lettura del branch della destinazione se serve. Con `skip_verification` evita il doppione
    /// quando c'e' gia' la nota «Verifica assente».
    pub(super) fn prompt_task_notes(&mut self, text: &str, ctx: &lint::Context, skip_verification: bool) -> Vec<PromptNote> {
        self.prompt.task.seen = None;
        if text.trim().is_empty() {
            self.prompt.task.scope.clear();
            self.prompt.task.analysis = None;
            return Vec::new();
        }
        let branch = self.prompt_task_branch(text);
        let out = analyze(text, branch.as_deref(), ctx);
        self.prompt.task.scope = out.analysis.scope.clone();
        let notes = if skip_verification {
            filter_notes(&out.analysis, ctx.lang, &ctx.disabled, true, ctx.template_used)
        } else {
            out.notes
        };
        self.prompt.task.analysis = Some(out.analysis);
        notes
    }

    /// Azzera lo stato del compito quando si analizza un file di istruzioni o un testo vuoto.
    pub(super) fn prompt_task_clear(&mut self) {
        self.prompt.task.seen = None;
        self.prompt.task.scope.clear();
        self.prompt.task.analysis = None;
    }

    /// Perimetro dichiarato nel prompt corrente, esposto per i controlli dell'hook (#161).
    pub(super) fn prompt_task_scope(&self) -> &[String] {
        &self.prompt.task.scope
    }

    fn prompt_task_branch(&mut self, text: &str) -> Option<String> {
        if task::classify(text) == Some(TaskKind::Question) || task::detect_delivery(text).stated() {
            return None;
        }
        let cwd = self
            .prompt
            .destination
            .and_then(|id| self.panes.get(&id))
            .map(|p| p.cwd.clone())
            .filter(|c| !c.is_empty())?;
        let read = self.prompt_vars_branch(&cwd);
        let branch = read.clone().flatten();
        self.prompt.task.seen = Some((cwd, read));
        branch
    }

    /// Il branch usato dalle note sul tipo di compito è arrivato o è cambiato: l'analisi si rifà.
    pub(super) fn prompt_task_arrived(&mut self) -> bool {
        let Some((cwd, seen)) = self.prompt.task.seen.clone() else { return false };
        if self.explorer.prompt_snapshot().is_none() {
            return false;
        }
        self.prompt_vars_branch(&cwd) != seen
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx(lang: Lang) -> lint::Context<'static> {
        lint::Context { lang, ..lint::Context::new() }
    }

    #[test]
    fn i29_case_1_feature_on_develop() {
        let out = analyze("aggiungi alla griglia SQL un'esportazione in CSV", Some("develop"), &ctx(Lang::It));
        assert_eq!(out.analysis.kind, Some(TaskKind::Feature));
        assert_eq!(out.notes.len(), 3);
        let titles: Vec<&str> = out.notes.iter().map(|n| n.title.as_str()).collect();
        assert_eq!(titles, ["Compito (feature)", "Compito (feature)", "Consegna su un branch condiviso"]);
        assert!(out.notes.iter().all(|n| n.action.is_none()));
        assert!(out.notes.iter().any(|n| n.message.contains("punto di avvio") && n.severity == NoteSeverity::Suggestion));
        assert!(out.notes.iter().any(|n| n.message.contains("cosa fa e su quali dati") && n.severity == NoteSeverity::Suggestion));
        let delivery = out.notes.iter().find(|n| n.message.contains("develop")).expect("nota consegna");
        assert_eq!(delivery.severity, NoteSeverity::Warning);
        assert!(delivery.message.contains("commit") && delivery.message.contains("branch nuovo") && delivery.message.contains("PR"));
    }

    #[test]
    fn i29_case_2_question_on_shared_branch_has_no_false_positives() {
        for branch in [Some("develop"), Some("main"), None] {
            let out = analyze("perché il pannello del consumo mostra il 50%?", branch, &ctx(Lang::It));
            assert_eq!(out.analysis.kind, Some(TaskKind::Question));
            assert!(out.analysis.missing.is_empty());
            assert!(out.analysis.scope.is_empty());
            assert_eq!(out.notes.len(), 1);
            assert_eq!(out.notes[0].title, "Compito (domanda)");
            assert_eq!(out.notes[0].message, "Consegna: una risposta.");
            assert_eq!(out.notes[0].severity, NoteSeverity::Info);
        }
    }

    #[test]
    fn i29_case_3_refactor_without_and_with_scope() {
        let without = analyze("rinomina `parse_status` in `parse_porcelain`", Some("feature/164"), &ctx(Lang::It));
        assert_eq!(without.analysis.kind, Some(TaskKind::Refactor));
        assert!(without.analysis.scope.is_empty());
        assert!(without.notes.iter().any(|n| n.message.contains("Perimetro:") && n.message.contains("chi lo chiama")));
        assert!(without.notes.iter().any(|n| n.message.contains("comportamento invariato")));

        let with = analyze(
            "rinomina `parse_status` in `parse_porcelain`, modifica solo `src/boundary/system/git.rs`",
            Some("feature/164"),
            &ctx(Lang::It),
        );
        assert_eq!(with.analysis.scope, vec!["src/boundary/system/git.rs"]);
        assert!(!with.notes.iter().any(|n| n.message.contains("Perimetro:")));
    }

    #[test]
    fn i29_case_4_bug_with_log_needs_only_verification() {
        let text = "il test di split non passa più dopo le modifiche di ieri, sistemalo\n\nrunning 39 tests\ntest entity::sql::tests::split_plsql_units ... FAILED\nthread 'entity::sql::tests::split_plsql_units' panicked at src\\entity\\sql.rs:2014:9:\nstack backtrace:\n   0: std::panicking::begin_panic_handler\ntest result: FAILED. 38 passed; 1 failed";
        let out = analyze(text, Some("feature/x"), &ctx(Lang::It));
        assert_eq!(out.analysis.kind, Some(TaskKind::Bug));
        assert_eq!(out.notes.len(), 1);
        assert_eq!(out.notes[0].title, "Compito (bug)");
        assert_eq!(out.notes[0].message, "Manca: verifica.");
        assert_eq!(out.notes[0].severity, NoteSeverity::Suggestion);
    }

    #[test]
    fn shared_branch_delivery_only_on_main_and_develop_without_stated_delivery() {
        let prompt = "aggiungi un pulsante nella barra";
        for branch in ["main", "develop"] {
            let out = analyze(prompt, Some(branch), &ctx(Lang::It));
            assert!(
                out.notes.iter().any(|n| n.severity == NoteSeverity::Warning && n.message.contains(branch)),
                "nota consegna mancante su {branch}: {:?}",
                out.notes
            );
        }
        let stated = analyze("aggiungi un pulsante nella barra e fai il commit su un branch nuovo", Some("main"), &ctx(Lang::It));
        assert!(!stated.notes.iter().any(|n| n.severity == NoteSeverity::Warning));
        let feature_branch = analyze(prompt, Some("feature/164"), &ctx(Lang::It));
        assert!(!feature_branch.notes.iter().any(|n| n.severity == NoteSeverity::Warning));
    }

    #[test]
    fn respects_disabled_rules_short_answers_and_language() {
        let muted = lint::Context {
            disabled: vec!["delivery-shared-branch".into(), RuleId::VerificaAssente.id().into()],
            ..ctx(Lang::It)
        };
        let bug = analyze("correggi il bug", Some("main"), &muted);
        assert!(!bug.notes.iter().any(|n| n.message.contains("verifica") || n.message.contains("main")));

        let short = lint::Context { answering_question: true, ..ctx(Lang::It) };
        assert!(analyze("no, non funziona", Some("develop"), &short).notes.is_empty());

        let en = analyze("add a button to the toolbar", Some("develop"), &ctx(Lang::En));
        assert!(en.notes.iter().all(|n| n.title == "Task (feature)" || n.title == "Delivery on a shared branch"));
        assert!(en.notes.iter().any(|n| n.message.starts_with("Missing:")));
        assert!(en.notes.iter().any(|n| n.message.starts_with("Delivery: you are on develop")));
    }

    #[test]
    fn scope_does_not_include_verify_command_or_manifest() {
        let prompt = "Solo `target/e2e/proj/src/calc.rs`: correggi la somma finché `cargo test --manifest-path target/e2e/proj/Cargo.toml` passa";
        let out = analyze(prompt, Some("feature/161"), &ctx(Lang::It));
        assert_eq!(out.analysis.scope, vec!["target/e2e/proj/src/calc.rs"]);
    }

    #[test]
    fn template_used_hides_missing_boxes_but_keeps_delivery_and_scope() {
        let text = "aggiungi alla griglia SQL un'esportazione in CSV";
        let normal = analyze(text, Some("develop"), &ctx(Lang::It));
        assert!(normal.notes.iter().any(|n| n.family == Family::CaselleMancanti));
        assert!(normal.notes.iter().any(|n| n.family == Family::ConsegnaBranchCondiviso));

        let used_ctx = lint::Context { template_used: true, ..ctx(Lang::It) };
        let used = analyze(text, Some("develop"), &used_ctx);
        assert!(!used.notes.iter().any(|n| n.family == Family::CaselleMancanti));
        assert_eq!(used.notes.len(), 1);
        assert!(used.notes.iter().any(|n| n.family == Family::ConsegnaBranchCondiviso && n.message.contains("develop")));

        // Anche la nota sul perimetro resta fuori, ma il perimetro dichiarato vale per gli hook.
        let refactor = analyze("rinomina `parse_status` in `parse_porcelain`", Some("feature/164"), &used_ctx);
        assert_eq!(refactor.analysis.kind, Some(TaskKind::Refactor));
        assert!(!refactor.notes.iter().any(|n| n.family == Family::CaselleMancanti));

        let scoped = "rinomina `parse_status` in `parse_porcelain`, modifica solo `src/boundary/system/git.rs`";
        let with_scope = analyze(scoped, Some("feature/164"), &used_ctx);
        assert_eq!(with_scope.analysis.scope, vec!["src/boundary/system/git.rs"]);
        assert!(!with_scope.notes.iter().any(|n| n.family == Family::CaselleMancanti));

        // Senza template resta il comportamento di oggi.
        let plain = analyze("rinomina `parse_status` in `parse_porcelain`", Some("feature/164"), &ctx(Lang::It));
        assert!(plain.notes.iter().any(|n| n.family == Family::CaselleMancanti));
    }

    #[test]
    fn empty_prompt_produces_no_notes_or_scope() {
        let out = analyze("   \n ", Some("main"), &ctx(Lang::It));
        assert!(out.notes.is_empty());
        assert!(out.analysis.scope.is_empty());
        assert_eq!(out.analysis.kind, None);
    }
}
