//! Finestra del prompt: proposta di verifica dal terminale o dal progetto (#150, I-15).
//!
//! Le regole pure stanno in `entity::prompt::verify`; qui si raccolgono senza bloccare la UI i
//! comandi terminati con OSC 133 dei pane shell nella stessa cartella e i file del progetto
//! (`Cargo.toml`, `package.json`, `CLAUDE.md`, `AGENTS.md`), si arricchisce o aggiunge la nota
//! «Verifica assente» con «Applica» (mantenendo «Spegni regola» e senza duplicare la nota di
//! `prompt_task_glue.rs`) e si espone il comando di verifica dichiarato per l'hook `Stop` (#160).

use super::App;
use super::prompt_glue::NoteDo;
use super::prompt_instructions_glue::{MAX_BYTES, read_instruction_file};
use crate::boundary::ui::explorer::{LintRef, NoteSeverity, PromptNote};
use crate::control::input::Wake;
use crate::entity::i18n::{Lang, fill_lang};
use crate::entity::layout::PaneId;
use crate::entity::prompt::fix;
use crate::entity::prompt::lint::{self, RuleId};
use crate::entity::prompt::review::Family;
use crate::entity::prompt::task::{self, TaskKind};
use crate::entity::prompt::verify::{self, ProjectFacts, Proposal, ShellCommand, Source};
use crate::entity::term::pane::PaneCommand;
use std::collections::HashMap;
use std::io::Read;
use std::ops::Range;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// I file del progetto si rileggono al massimo dopo questo intervallo.
const FACTS_TTL: Duration = Duration::from_secs(5);

/// Fatti del progetto letti su disco in un thread separato.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct OwnedProjectFacts {
    pub cargo_toml: bool,
    pub package_json: Option<String>,
    pub claude_md: Option<String>,
    pub agents_md: Option<String>,
}

impl OwnedProjectFacts {
    pub(super) fn as_facts(&self) -> ProjectFacts<'_> {
        ProjectFacts {
            cargo_toml: self.cargo_toml,
            package_json: self.package_json.as_deref(),
            claude_md: self.claude_md.as_deref(),
            agents_md: self.agents_md.as_deref(),
        }
    }
}

#[derive(Default)]
struct FactsSlot {
    value: Option<OwnedProjectFacts>,
    loading: bool,
    read_at: Option<Instant>,
}

/// Stato delle proposte di verifica e dei comandi dichiarati nella finestra del prompt.
#[derive(Default)]
pub(super) struct PromptVerifyState {
    facts: HashMap<String, Arc<Mutex<FactsSlot>>>,
    /// Cartella e fatti usati nell'ultima analisi (per sapere quando arriva il thread).
    seen: Option<(String, Option<OwnedProjectFacts>)>,
    /// Ordine cronologico di fine comando fra pane diversi del workspace.
    pub(super) seq: u64,
    pub(super) pane_seq: HashMap<PaneId, u64>,
    /// Comando di verifica dichiarato nel prompt corrente, esposto per l'hook `Stop` (#160).
    pub(super) declared: Option<String>,
}

/// Comandi OSC 133 di un pane shell con la sua cartella e l'ordine di aggiornamento.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct PaneHistory {
    pub pane: PaneId,
    pub cwd: String,
    pub commands: Vec<PaneCommand>,
    pub seq: u64,
}

/// Testo scritto a mano: sostituisce gli intervalli `material` con spazi (conservando `\n`).
pub(super) fn written_text(text: &str, material: &[Range<usize>]) -> String {
    if material.is_empty() {
        return text.to_string();
    }
    text.char_indices()
        .flat_map(|(i, c)| {
            let gone = c != '\n' && material.iter().any(|r| r.contains(&i));
            std::iter::repeat_n(if gone { ' ' } else { c }, if gone { c.len_utf8() } else { 1 })
        })
        .collect()
}

/// Estrae il comando di verifica dichiarato dal testo scritto a mano (`None` se assente o se e'
/// presente solo nel materiale incollato). Esposto per il collegamento dell'hook `Stop` (#160).
pub(super) fn declared_verification(text: &str, material: &[Range<usize>]) -> Option<String> {
    let written = written_text(text, material);
    if written.trim().is_empty() {
        return None;
    }
    verify::declared_command(&written)
}

fn is_rule_disabled(ctx: &lint::Context) -> bool {
    ctx.disabled
        .iter()
        .any(|d| d == RuleId::VerificaAssente.id() || d == verify::RULE_ID)
}

fn is_simple_question(written: &str) -> bool {
    task::classify(written) == Some(TaskKind::Question)
}

fn collapse_command(cmd: &str) -> String {
    cmd.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Propone una verifica usando i comandi dei pane shell della stessa cartella e i fatti del
/// progetto; `None` se il prompt ha gia' una verifica, e' una domanda, una risposta breve, la
/// regola e' spenta o non ci sono candidati.
pub(super) fn propose_from_panes(
    text: &str,
    material: &[Range<usize>],
    folder: &str,
    panes: &[PaneHistory],
    facts: &OwnedProjectFacts,
    ctx: &lint::Context,
) -> Option<Proposal> {
    let written = written_text(text, material);
    if written.trim().is_empty()
        || (ctx.answering_question && lint::is_short_answer(text))
        || is_rule_disabled(ctx)
        || is_simple_question(&written)
    {
        return None;
    }
    let mut ordered: Vec<&PaneHistory> = panes.iter().collect();
    ordered.sort_by_key(|p| (p.seq, p.pane.0));
    let flattened: Vec<(&str, String, Option<i32>)> = ordered
        .into_iter()
        .flat_map(|p| {
            let folder = p.cwd.as_str();
            p.commands.iter().filter_map(move |c| {
                let cmd = collapse_command(&c.command);
                (!cmd.is_empty()).then_some((folder, cmd, c.exit_code))
            })
        })
        .collect();
    let history: Vec<ShellCommand<'_>> = flattened
        .iter()
        .map(|(f, cmd, exit)| ShellCommand { folder: f, command: cmd.as_str(), exit: *exit })
        .collect();
    verify::propose(&written, folder, &history, &facts.as_facts())
}

fn proposal_message(proposal: &Proposal, lang: Lang) -> String {
    let template = match proposal.source {
        Source::Terminal => "Proposta: `{}` (ultimo comando fallito nel terminale).",
        Source::CargoToml => "Proposta: `{}` (da Cargo.toml).",
        Source::PackageTest | Source::PackageScript => "Proposta: `{}` (da package.json).",
        Source::Instructions => "Proposta: `{}` (dalle istruzioni del progetto).",
    };
    fill_lang(lang, template, &[&proposal.command])
}

fn remove_verify_notes(notes: &mut Vec<PromptNote>, actions: &mut Vec<NoteDo>, rules: &mut Vec<LintRef>) {
    let mut to_remove = Vec::new();
    for r in rules.iter().filter(|r| r.rule == RuleId::VerificaAssente) {
        for (i, n) in notes.iter().enumerate() {
            if n.range == r.range && n.title == r.title && !to_remove.contains(&i) {
                to_remove.push(i);
            }
        }
    }
    to_remove.sort_unstable();
    for i in to_remove.into_iter().rev() {
        notes.remove(i);
        actions.remove(i);
    }
    rules.retain(|r| r.rule != RuleId::VerificaAssente);
}

/// Arricchisce o aggiunge la nota «Verifica assente» con «Applica» quando `proposal` e'
/// presente; la toglie se il prompt ha gia' una verifica, e' una domanda, una risposta breve o
/// la regola e' spenta.
pub(super) fn refine(
    notes: &mut Vec<PromptNote>,
    actions: &mut Vec<NoteDo>,
    rules: &mut Vec<LintRef>,
    text: &str,
    material: &[Range<usize>],
    proposal: Option<&Proposal>,
    ctx: &lint::Context,
) {
    let written = written_text(text, material);
    if written.trim().is_empty()
        || (ctx.answering_question && lint::is_short_answer(text))
        || is_rule_disabled(ctx)
        || is_simple_question(&written)
        || verify::has_verification(&written)
        || ctx.template_used
    {
        remove_verify_notes(notes, actions, rules);
        return;
    }
    let Some(proposal) = proposal else {
        return;
    };
    let title = verify::note_title(ctx.lang);
    let message = proposal_message(proposal, ctx.lang);
    let apply = Some(fix::apply_label(ctx.lang).to_string());
    let action = NoteDo::Verify(proposal.command.clone());

    if let Some(rule_idx) = rules.iter().position(|r| r.rule == RuleId::VerificaAssente) {
        let old_range = rules[rule_idx].range.clone();
        let old_title = rules[rule_idx].title;
        if let Some(note_idx) = notes.iter().position(|n| n.range == old_range && n.title == old_title) {
            notes[note_idx].title = title.to_string();
            notes[note_idx].message = message;
            notes[note_idx].action = apply;
            notes[note_idx].family = Family::VerificaAssente;
            actions[note_idx] = action;
            rules[rule_idx].title = title;
            return;
        }
    }

    let severity = if ctx.first_prompt { NoteSeverity::Warning } else { NoteSeverity::Suggestion };
    notes.push(PromptNote {
        range: 0..0,
        title: title.to_string(),
        message,
        severity,
        family: Family::VerificaAssente,
        action: apply,
        secondary_action: None,
        choices: Vec::new(),
        files: Vec::new(),
    });
    actions.push(action);
    rules.push(LintRef { range: 0..0, title, rule: RuleId::VerificaAssente });
}

fn read_small_text(path: &Path) -> Option<String> {
    let mut bytes = Vec::new();
    std::fs::File::open(path).ok()?.take(MAX_BYTES + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > MAX_BYTES {
        return None;
    }
    let text = String::from_utf8(bytes).ok()?;
    Some(text.strip_prefix('\u{feff}').unwrap_or(&text).to_string())
}

fn read_project_facts(dir: &Path) -> OwnedProjectFacts {
    OwnedProjectFacts {
        cargo_toml: dir.join("Cargo.toml").is_file(),
        package_json: read_small_text(&dir.join("package.json")),
        claude_md: read_instruction_file(&dir.join("CLAUDE.md"))
            .or_else(|| read_instruction_file(&dir.join(".claude").join("CLAUDE.md"))),
        agents_md: read_instruction_file(&dir.join("AGENTS.md")),
    }
}

impl App {
    /// Dimentica l'ordine dei comandi di un pane chiuso.
    pub(super) fn prompt_verify_forget_pane(&mut self, id: PaneId) {
        self.prompt.verify.pane_seq.remove(&id);
    }

    /// Azzera lo stato della verifica (es. file di istruzioni collegato).
    pub(super) fn prompt_verify_clear(&mut self) {
        self.prompt.verify.seen = None;
        self.prompt.verify.declared = None;
    }

    /// Comando di verifica dichiarato nel prompt corrente, esposto per i controlli dell'hook `Stop` (#160).
    #[allow(dead_code)]
    pub(super) fn prompt_verify_command(&self) -> Option<&str> {
        self.prompt.verify.declared.as_deref()
    }

    fn prompt_verify_folder(&self) -> Option<String> {
        self.prompt
            .destination
            .and_then(|id| self.panes.get(&id))
            .map(|p| p.cwd.clone())
            .filter(|c| !c.is_empty())
            .or_else(|| {
                self.tabs
                    .get(self.active)
                    .map(|t| t.cwd.clone())
                    .filter(|c| !c.is_empty())
            })
    }

    fn prompt_verify_shell_panes(&self) -> Vec<PaneHistory> {
        let Some(tab) = self.tabs.get(self.active) else { return Vec::new() };
        let mut out = Vec::new();
        for id in tab.all_panes() {
            let Some(p) = self.panes.get(&id) else { continue };
            if self.is_agent_pane(id) && !p.back_to_shell() {
                continue;
            }
            if p.cwd.trim().is_empty() {
                continue;
            }
            let commands = p.term().map(|t| t.vt.commands()).unwrap_or_default();
            if commands.is_empty() {
                continue;
            }
            let seq = self.prompt.verify.pane_seq.get(&id).copied().unwrap_or(0);
            out.push(PaneHistory { pane: id, cwd: p.cwd.clone(), commands, seq });
        }
        out
    }

    fn prompt_verify_facts_cached(&self, folder: &str) -> Option<OwnedProjectFacts> {
        let slot = self.prompt.verify.facts.get(folder)?;
        slot.lock().unwrap_or_else(|e| e.into_inner()).value.clone()
    }

    fn prompt_verify_facts(&mut self, folder: &str) -> Option<OwnedProjectFacts> {
        let slot = self.prompt.verify.facts.entry(folder.to_string()).or_default().clone();
        let mut s = slot.lock().unwrap_or_else(|e| e.into_inner());
        if !s.loading && s.read_at.is_none_or(|at| at.elapsed() >= FACTS_TTL) {
            s.loading = true;
            let (dir, waker, shared) = (folder.to_string(), self.win.waker(), slot.clone());
            let spawned = std::thread::Builder::new().name("prompt-verify".into()).spawn(move || {
                let found = read_project_facts(Path::new(&dir));
                let mut s = shared.lock().unwrap_or_else(|e| e.into_inner());
                let news = s.value.as_ref() != Some(&found);
                *s = FactsSlot {
                    value: Some(found),
                    loading: false,
                    read_at: Some(Instant::now()),
                };
                drop(s);
                if news {
                    waker.wake(Wake::Usage);
                }
            });
            if spawned.is_err() {
                s.loading = false;
            }
        }
        s.value.clone()
    }

    /// Calcola la proposta di verifica per `text`, aggiornando il comando dichiarato per #160
    /// e avviando in sottofondo la lettura dei file del progetto se serve.
    pub(super) fn prompt_verify_propose(
        &mut self,
        text: &str,
        material: &[Range<usize>],
        ctx: &lint::Context,
    ) -> Option<Proposal> {
        self.prompt.verify.declared = declared_verification(text, material);
        self.prompt.verify.seen = None;
        let written = written_text(text, material);
        if written.trim().is_empty()
            || (ctx.answering_question && lint::is_short_answer(text))
            || is_rule_disabled(ctx)
            || is_simple_question(&written)
            || verify::has_verification(&written)
        {
            return None;
        }
        let folder = self.prompt_verify_folder()?;
        let cached = self.prompt_verify_facts(&folder);
        self.prompt.verify.seen = Some((folder.clone(), cached.clone()));
        let panes = self.prompt_verify_shell_panes();
        propose_from_panes(
            text,
            material,
            &folder,
            &panes,
            &cached.unwrap_or_default(),
            ctx,
        )
    }

    /// I file del progetto usati dalla proposta di verifica sono arrivati o cambiati: l'analisi si
    /// rifa'.
    pub(super) fn prompt_verify_arrived(&mut self) -> bool {
        let Some((folder, seen)) = self.prompt.verify.seen.clone() else { return false };
        if self.explorer.prompt_snapshot().is_none() {
            return false;
        }
        self.prompt_verify_facts_cached(&folder) != seen
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::control::app::prompt_glue::{analyze_prompt, apply_verify_proposal};
    use crate::control::app::prompt_refs_glue::Found;
    use crate::control::app::prompt_task_glue;
    use crate::control::app::prompt_vars_glue::PromptValues;
    use crate::entity::prompt::secret::KnownSecrets;

    fn cmd(command: &str, exit_code: Option<i32>) -> PaneCommand {
        PaneCommand { command: command.to_string(), output: Vec::new(), exit_code }
    }

    fn pane(id: u32, cwd: &str, commands: Vec<PaneCommand>, seq: u64) -> PaneHistory {
        PaneHistory { pane: PaneId(id), cwd: cwd.to_string(), commands, seq }
    }

    fn run_full(
        text: &str,
        folder: &str,
        panes: &[PaneHistory],
        facts: &OwnedProjectFacts,
        ctx: &lint::Context,
    ) -> (crate::boundary::ui::explorer::PromptAnalysis, Vec<NoteDo>) {
        let mut found = Found::default();
        found.verify = propose_from_panes(text, &[], folder, panes, facts, ctx);
        analyze_prompt(
            text,
            &[],
            &[],
            &[],
            &[],
            ctx,
            found,
            &KnownSecrets::new(),
            &PromptValues::default(),
            0,
        )
    }

    #[test]
    fn i15_case_1_failed_osc133_in_same_folder_wins_and_applies() {
        let text = "correggi split, non gestisce i blocchi PL/SQL";
        let facts = OwnedProjectFacts {
            cargo_toml: true,
            package_json: Some(r#"{"scripts":{"test":"vitest"}}"#.into()),
            claude_md: Some("Esegui `cargo clippy`".to_string()),
            ..Default::default()
        };
        let panes = [
            pane(1, "C:\\altra", vec![cmd("npm test", Some(1))], 10),
            pane(2, "C:\\proj\\spritzer", vec![cmd("cargo test sql::", Some(101))], 5),
        ];
        let ctx = lint::Context { first_prompt: true, ..lint::Context::new() };
        let (analysis, actions) = run_full(text, "c:\\proj\\spritzer\\", &panes, &facts, &ctx);

        let idx = analysis
            .notes
            .iter()
            .position(|n| n.title == "Manca la verifica")
            .expect("nota Verifica assente");
        assert_eq!(analysis.notes[idx].action.as_deref(), Some("Applica"));
        assert!(analysis.notes[idx].message.contains("cargo test sql::"));
        assert!(matches!(actions[idx], NoteDo::Verify(ref c) if c == "cargo test sql::"));
        assert!(analysis.rules.iter().any(|r| r.rule == RuleId::VerificaAssente && r.range == analysis.notes[idx].range));
        // Una sola nota Verifica assente (nessun duplicato).
        assert_eq!(analysis.notes.iter().filter(|n| n.title == "Manca la verifica").count(), 1);

        // Applica: aggiunge la frase di verifica al Prima e la rianalisi non mostra piu' la nota.
        let applied = apply_verify_proposal(text, match &actions[idx] { NoteDo::Verify(c) => c, _ => unreachable!() }, Lang::It);
        assert_eq!(
            applied,
            "correggi split, non gestisce i blocchi PL/SQL\ncorreggi finché `cargo test sql::` passa"
        );
        assert_eq!(declared_verification(&applied, &[]).as_deref(), Some("cargo test sql::"));
        let (after_apply, _) = run_full(&applied, "C:\\proj\\spritzer", &panes, &facts, &ctx);
        assert!(!after_apply.notes.iter().any(|n| n.title == "Manca la verifica"));
    }

    #[test]
    fn i15_case_2_without_failed_commands_falls_back_to_cargo_toml() {
        let text = "correggi split, non gestisce i blocchi PL/SQL";
        let facts = OwnedProjectFacts {
            cargo_toml: true,
            package_json: Some(r#"{"scripts":{"test":"vitest"}}"#.into()),
            ..Default::default()
        };
        let panes = [
            pane(1, "C:\\proj\\spritzer", vec![cmd("cargo test", Some(0)), cmd("cargo check", None)], 1),
        ];
        let (analysis, actions) = run_full(text, "C:\\proj\\spritzer", &panes, &facts, &lint::Context::new());
        let idx = analysis.notes.iter().position(|n| n.title == "Manca la verifica").unwrap();
        assert_eq!(analysis.notes[idx].action.as_deref(), Some("Applica"));
        assert!(analysis.notes[idx].message.contains("cargo test"));
        assert!(matches!(actions[idx], NoteDo::Verify(ref c) if c == "cargo test"));
    }

    #[test]
    fn i15_case_3_package_json_and_script_and_instructions_fallbacks() {
        let text = "correggi il salvataggio della bozza";
        let web = OwnedProjectFacts {
            package_json: Some(r#"{"scripts":{"build":"vite build","test":"vitest","check":"tsc"}}"#.into()),
            ..Default::default()
        };
        let (a, actions) = run_full(text, "C:\\web", &[], &web, &lint::Context::new());
        let idx = a.notes.iter().position(|n| n.title == "Manca la verifica").unwrap();
        assert!(matches!(actions[idx], NoteDo::Verify(ref c) if c == "npm test"));

        // Senza `test` ripiega sullo script `check`.
        let check_only = OwnedProjectFacts {
            package_json: Some(r#"{"scripts":{"build":"vite build","check":"tsc --noEmit"}}"#.into()),
            ..Default::default()
        };
        let (_, actions) = run_full(text, "C:\\web", &[], &check_only, &lint::Context::new());
        assert!(actions.iter().any(|a| matches!(a, NoteDo::Verify(c) if c == "npm run check")));

        // Senza Cargo.toml ne' script in package.json ripiega su CLAUDE.md.
        let docs = OwnedProjectFacts {
            claude_md: Some("Prima di finire esegui `.\u{005c}scripts\u{005c}check-layers.ps1`.".to_string()),
            ..Default::default()
        };
        let (_, actions) = run_full(text, "C:\\docs", &[], &docs, &lint::Context::new());
        assert!(actions.iter().any(|a| matches!(a, NoteDo::Verify(c) if c == ".\\scripts\\check-layers.ps1")));
    }

    #[test]
    fn i15_case_4_existing_verification_question_and_disabled_rule_have_no_note() {
        let facts = OwnedProjectFacts { cargo_toml: true, ..Default::default() };
        let panes = [pane(1, "C:\\proj", vec![cmd("cargo test sql::", Some(101))], 1)];

        for prompt in [
            "verifica con cargo test",
            "correggi split finché `cargo test sql::` passa",
            "perché il pannello del consumo mostra il 50%?",
            "come funziona split?",
        ] {
            let (a, _) = run_full(prompt, "C:\\proj", &panes, &facts, &lint::Context::new());
            assert!(
                !a.notes.iter().any(|n| n.title == "Manca la verifica" || n.title == "Missing verification"),
                "nota inattesa per {prompt:?}: {:?}",
                a.notes
            );
        }

        // Regola spenta nel workspace: nessuna nota.
        let muted = lint::Context {
            disabled: vec![RuleId::VerificaAssente.id().to_string()],
            ..lint::Context::new()
        };
        let (a, _) = run_full("correggi split, non gestisce i blocchi PL/SQL", "C:\\proj", &panes, &facts, &muted);
        assert!(!a.notes.iter().any(|n| n.title == "Manca la verifica"));

        // Risposta breve a una domanda dell'agente: nessuna nota.
        let short = lint::Context { answering_question: true, ..lint::Context::new() };
        let (a, _) = run_full("correggi quello", "C:\\proj", &panes, &facts, &short);
        assert!(!a.notes.iter().any(|n| n.title == "Manca la verifica"));
    }

    #[test]
    fn latest_shell_pane_wins_and_multiline_commands_collapse() {
        let facts = OwnedProjectFacts { cargo_toml: true, ..Default::default() };
        let panes = [
            pane(1, "C:\\proj", vec![cmd("cargo test a", Some(1))], 5),
            pane(2, "C:\\proj", vec![cmd("cargo test\n  b::c", Some(101))], 9),
        ];
        let prop = propose_from_panes("correggi il parser", &[], "C:\\proj", &panes, &facts, &lint::Context::new()).unwrap();
        assert_eq!(prop.command, "cargo test b::c");
        assert_eq!(prop.source, Source::Terminal);
    }

    #[test]
    fn backtick_mention_without_verification_still_gets_note_and_english_works() {
        let text = "fix `split` in sql module";
        let facts = OwnedProjectFacts { cargo_toml: true, ..Default::default() };
        let ctx = lint::Context { lang: Lang::En, ..lint::Context::new() };
        let (a, actions) = run_full(text, "C:\\proj", &[], &facts, &ctx);
        let idx = a.notes.iter().position(|n| n.title == "Missing verification").unwrap();
        assert_eq!(a.notes[idx].action.as_deref(), Some("Apply"));
        assert!(matches!(actions[idx], NoteDo::Verify(ref c) if c == "cargo test"));
        assert_eq!(
            apply_verify_proposal(text, "cargo test", Lang::En),
            "fix `split` in sql module\nfix until `cargo test` passes"
        );
    }

    #[test]
    fn template_used_hides_verification_note_but_keeps_declared_command() {
        let text = "correggi split, non gestisce i blocchi PL/SQL";
        let facts = OwnedProjectFacts { cargo_toml: true, ..Default::default() };
        let panes = [pane(1, "C:\\proj", vec![cmd("cargo test sql::", Some(101))], 1)];

        // Template usato (aperto o chiuso): niente nota «Manca la verifica» né regola.
        let used_ctx = lint::Context { template_used: true, ..lint::Context::new() };
        let (used, _) = run_full(text, "C:\\proj", &panes, &facts, &used_ctx);
        assert!(!used.notes.iter().any(|n| n.title == "Manca la verifica" || n.title == "Verifica assente"));
        assert!(!used.rules.iter().any(|r| r.rule == RuleId::VerificaAssente));

        // Senza template resta il comportamento di oggi.
        let (plain, _) = run_full(text, "C:\\proj", &panes, &facts, &lint::Context::new());
        assert!(plain.notes.iter().any(|n| n.title == "Manca la verifica"));
        assert!(plain.rules.iter().any(|r| r.rule == RuleId::VerificaAssente));

        // La verifica scritta nella sezione vale per l'hook come oggi.
        let sectioned = "correggi split\n\nVerifica: cargo test";
        let (with_section, _) = run_full(sectioned, "C:\\proj", &panes, &facts, &used_ctx);
        assert!(!with_section.notes.iter().any(|n| n.title == "Manca la verifica"));
        assert_eq!(declared_verification(sectioned, &[]).as_deref(), Some("cargo test"));
    }

    #[test]
    fn avoids_duplicate_with_task_verification_note_and_reads_project_files() {
        let dir = std::env::temp_dir().join(format!("spritzer-verify-glue-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("Cargo.toml"), "[package]\nname=\"x\"\n").unwrap();
        std::fs::write(dir.join("package.json"), r#"{"scripts":{"test":"vitest"}}"#).unwrap();
        std::fs::write(dir.join("CLAUDE.md"), "Esegui `cargo clippy`").unwrap();
        std::fs::write(dir.join("AGENTS.md"), "Usa `cargo fmt --check`").unwrap();

        let facts = read_project_facts(&dir);
        assert!(facts.cargo_toml);
        assert!(facts.package_json.is_some());
        assert!(facts.claude_md.is_some());
        assert!(facts.agents_md.is_some());
        let _ = std::fs::remove_dir_all(&dir);

        // Quando c'e' la nota «Verifica assente», `prompt_task_glue` non aggiunge il doppione.
        let text = "correggi split, non gestisce i blocchi PL/SQL";
        let ctx = lint::Context::new();
        let (a, _) = run_full(text, "C:\\proj", &[], &facts, &ctx);
        assert!(a.rules.iter().any(|r| r.rule == RuleId::VerificaAssente));
        let task_out = prompt_task_glue::analyze(text, Some("feature/150"), &ctx);
        assert!(task_out.notes.iter().any(|n| n.message == "Manca: verifica."));
        let filtered = prompt_task_glue::filter_notes(&task_out.analysis, Lang::It, &ctx.disabled, true, false);
        assert!(!filtered.iter().any(|n| n.message == "Manca: verifica."));
    }
}
