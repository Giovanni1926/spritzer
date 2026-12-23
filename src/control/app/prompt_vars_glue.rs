//! Finestra del prompt: variabili dinamiche (#179). La regola pura sta in
//! `entity::prompt::variables`; qui si raccolgono i valori (documento attivo e sua selezione,
//! cartella e branch del pane di destinazione, data) e si prepara il testo da dare alla pipeline
//! con le note: i valori risolti, sottolineati nel «Prima», e le variabili rimaste invariate.
//!
//! Il branch lo legge un thread: finché non risponde `{{branch}}` resta com'è, senza nota.

use super::App;
use super::prompt_glue::{ANALYSIS_TIMER, DEBOUNCE_MS};
use super::prompt_refs_glue::relative;
use crate::boundary::platform::os;
use crate::boundary::system::git;
use crate::boundary::ui::explorer::{NoteSeverity, PromptNote};
use crate::control::input::Wake;
use crate::entity::i18n::{Lang, tr};
use crate::entity::prompt::known::Known;
use crate::entity::prompt::resolve::yesterday_date;
use crate::entity::prompt::review::Family;
use crate::entity::prompt::secret::KnownSecrets;
use crate::entity::prompt::variables::{self, Context, NoteKind, Variable};
use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Il branch si rilegge se più vecchio di così (l'agente può cambiarlo).
const BRANCH_TTL: Duration = Duration::from_secs(2);
/// Caratteri al massimo di un valore nell'elenco.
const PREVIEW_CHARS: usize = 80;

/// Valori con cui espandere le variabili.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct PromptValues {
    pub context: Context,
    /// Il branch è ancora in lettura.
    pub branch_pending: bool,
}

#[derive(Default)]
struct BranchSlot {
    /// `None` finché git non ha risposto; `Some(None)` fuori da un branch.
    value: Option<Option<String>>,
    loading: bool,
    read_at: Option<Instant>,
}

#[derive(Default)]
pub(super) struct PromptVarsState {
    /// Branch letto per cartella: con più destinazioni (#181) ognuna ha la sua.
    branches: HashMap<String, Arc<Mutex<BranchSlot>>>,
    /// Valori dell'ultima analisi; `None` se il testo non aveva variabili.
    seen: Option<PromptValues>,
    /// Valori per cui è già armato il ricalcolo.
    armed: Option<PromptValues>,
    /// L'ultimo testo analizzato usa `{{branch}}` e il branch non è ancora arrivato.
    waiting_branch: bool,
}

/// Testo da dare alla pipeline e note delle variabili.
pub(super) struct Applied {
    pub text: String,
    pub pasted: Vec<Range<usize>>,
    pub known: Vec<Known>,
    /// Intervalli sul testo scritto («Prima»).
    pub notes: Vec<PromptNote>,
}

/// Espande le variabili fuori dal materiale incollato (`material`). Le note non riportano mai un
/// segreto noto: il valore si oscura intero prima di abbreviarlo.
pub(super) fn apply(
    text: &str,
    pasted: &[Range<usize>],
    known: &[Known],
    material: &[Range<usize>],
    values: &PromptValues,
    lang: Lang,
    secrets: &KnownSecrets,
) -> Applied {
    let items = variables::resolve_outside(text, &values.context, material);
    let notes = items
        .iter()
        .filter_map(|item| {
            let (message, severity) = match (item.kind, item.value.as_deref()) {
                (_, Some(value)) => (preview(&secrets.obscure(value).text, lang), NoteSeverity::Info),
                (Some(Variable::Branch), None) if values.branch_pending => return None,
                (Some(var), None) => (NoteKind::Missing(var).message(lang), NoteSeverity::Warning),
                (None, _) => (NoteKind::Unknown(item.name.clone()).message(lang), NoteSeverity::Suggestion),
            };
            Some(PromptNote {
                range: item.start..item.end,
                title: variables::token(&item.name),
                message,
                severity,
                family: Family::Variabile,
                action: None,
                secondary_action: None,
                choices: Vec::new(),
                files: Vec::new(),
            })
        })
        .collect();
    let fixed: Vec<Range<usize>> = known.iter().map(|k| k.range.clone()).collect();
    let sub = variables::substitute(text, &items, pasted, &fixed);
    let known = known.iter().zip(sub.fixed).map(|(k, range)| Known { range, ..k.clone() }).collect();
    Applied { text: sub.text, pasted: sub.pasted, known, notes }
}

/// Valore su una riga, abbreviato; per i testi su più righe dice quante sono.
fn preview(value: &str, lang: Lang) -> String {
    let lines = value.trim_end_matches(['\n', '\r']).lines().count();
    let flat = value.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" ⏎ ");
    let mut out: String = flat.chars().take(PREVIEW_CHARS).collect();
    if flat.chars().count() > PREVIEW_CHARS {
        out.push('…');
    }
    if lines > 1 {
        let unit = match lang {
            Lang::It => "righe",
            Lang::En => "lines",
        };
        out.push_str(&format!(" ({lines} {unit})"));
    }
    out
}

impl App {
    /// Valori per l'analisi di `text`; senza `{{` non si raccoglie niente.
    pub(super) fn prompt_vars_values(&mut self, text: &str) -> PromptValues {
        self.prompt.vars.armed = None;
        if !text.contains("{{") {
            self.prompt.vars.seen = None;
            self.prompt.vars.waiting_branch = false;
            return PromptValues::default();
        }
        let values = self.prompt_vars_collect();
        self.prompt.vars.waiting_branch = values.branch_pending && text.contains(&Variable::Branch.token());
        self.prompt.vars.seen = Some(values.clone());
        values
    }

    /// Selezione, file, destinazione o branch cambiati dall'ultima analisi: la si rifà dopo la
    /// solita pausa (trascinando una selezione non si ricalcola a ogni movimento).
    pub(super) fn prompt_vars_watch(&mut self) {
        if self.prompt.vars.seen.is_none() || self.explorer.prompt_snapshot().is_none() {
            return;
        }
        let now = self.prompt_vars_collect();
        if self.prompt.vars.seen.as_ref() != Some(&now) && self.prompt.vars.armed.as_ref() != Some(&now) {
            self.prompt.vars.armed = Some(now);
            self.win.set_timer(ANALYSIS_TIMER, DEBOUNCE_MS);
        }
    }

    /// Con il branch ancora in lettura il «Dopo» ha `{{branch}}` letterale: non si invia.
    pub(super) fn prompt_vars_block_send(&mut self) -> bool {
        if self.prompt.vars.waiting_branch {
            self.status_msg = tr("branch ancora in lettura: riprova").to_string();
            self.invalidate();
        }
        self.prompt.vars.waiting_branch
    }

    fn prompt_vars_collect(&mut self) -> PromptValues {
        let mut context = Context::new();
        let root = self.tabs.get(self.active).map(|t| PathBuf::from(&t.cwd)).unwrap_or_default();
        if let Some(path) = self.prompt.refs.last_file.as_deref()
            && let Some(selection) = self.explorer.document_selection(path)
        {
            context.set(Variable::File, relative(&root, path).unwrap_or_else(|| path.display().to_string()));
            context.set(Variable::Selection, selection);
        }
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
        // Oggi è «il giorno prima di domani».
        context.set(Variable::Date, yesterday_date(now + 86_400, os::local_offset()));
        let cwd = self.prompt.destination.and_then(|id| self.panes.get(&id)).map(|p| p.cwd.clone()).filter(|c| !c.is_empty());
        let mut branch_pending = false;
        if let Some(cwd) = cwd {
            match self.prompt_vars_branch(&cwd) {
                Some(Some(branch)) => context.set(Variable::Branch, branch),
                Some(None) => {}
                None => branch_pending = true,
            }
            context.set(Variable::Cwd, cwd);
        }
        PromptValues { context, branch_pending }
    }

    /// Ultimo branch letto per `cwd`, avviando la lettura se manca o è vecchio.
    pub(super) fn prompt_vars_branch(&mut self, cwd: &str) -> Option<Option<String>> {
        let slot = self.prompt.vars.branches.entry(cwd.to_string()).or_default().clone();
        let mut s = slot.lock().unwrap_or_else(|e| e.into_inner());
        if !s.loading && s.read_at.is_none_or(|at| at.elapsed() >= BRANCH_TTL) {
            s.loading = true;
            let (dir, waker, shared) = (cwd.to_string(), self.win.waker(), slot.clone());
            let spawned = std::thread::Builder::new().name("prompt-branch".into()).spawn(move || {
                let found = git::branch(Path::new(&dir));
                let mut s = shared.lock().unwrap_or_else(|e| e.into_inner());
                let news = s.value.as_ref() != Some(&found);
                *s = BranchSlot { value: Some(found), loading: false, read_at: Some(Instant::now()) };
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
}

#[cfg(test)]
mod tests {
    use super::*;

    fn values(selection: &str) -> PromptValues {
        PromptValues {
            context: Context::new().with(Variable::Selection, selection).with(Variable::Date, "2026-12-22"),
            branch_pending: false,
        }
    }

    fn run(text: &str, pasted: &[Range<usize>], v: &PromptValues, secrets: &KnownSecrets) -> Applied {
        apply(text, pasted, &[], pasted, v, Lang::It, secrets)
    }

    #[test]
    fn expands_with_one_note_per_variable_on_the_written_text() {
        let text = "il {{date}}: {{selection}} {{pippo}} {{file}}";
        let a = run(text, &[], &values("a\n  b"), &KnownSecrets::new());
        assert_eq!(a.text, "il 2026-12-22: a\n  b {{pippo}} {{file}}");
        let notes: Vec<(&str, &str, NoteSeverity)> =
            a.notes.iter().map(|n| (&text[n.range.clone()], n.message.as_str(), n.severity)).collect();
        assert_eq!(
            notes,
            [
                ("{{date}}", "2026-12-22", NoteSeverity::Info),
                ("{{selection}}", "a ⏎ b (2 righe)", NoteSeverity::Info),
                ("{{pippo}}", "variabile sconosciuta {{pippo}}: resta invariata", NoteSeverity::Suggestion),
                ("{{file}}", "{{file}} senza valore: resta invariata", NoteSeverity::Warning),
            ]
        );
    }

    #[test]
    fn pasted_templates_are_left_alone() {
        let text = "{{date}}\n<p>{{selection}}</p>";
        let pasted = [9..text.len()];
        let a = run(text, &pasted, &values("x"), &KnownSecrets::new());
        assert_eq!(a.text, "2026-12-22\n<p>{{selection}}</p>");
        assert_eq!(&a.text[a.pasted[0].clone()], "<p>{{selection}}</p>");
        assert_eq!(a.notes.len(), 1);
    }

    #[test]
    fn known_secrets_never_appear_in_the_listed_values() {
        let mut secrets = KnownSecrets::new();
        secrets.push("DB_PASSWORD", "estate2024");
        // Il segreto sta a cavallo del taglio dell'anteprima.
        let selection = format!("{}estate2024", "a".repeat(PREVIEW_CHARS - 4));
        let a = run("{{selection}}", &[], &values(&selection), &secrets);
        assert!(!a.notes[0].message.contains("esta"), "{}", a.notes[0].message);
    }

    #[test]
    fn pending_branch_has_no_note() {
        let v = PromptValues { context: Context::new(), branch_pending: true };
        let a = run("{{branch}} {{cwd}}", &[], &v, &KnownSecrets::new());
        assert_eq!(a.text, "{{branch}} {{cwd}}");
        assert_eq!(a.notes.len(), 1);
        assert_eq!(a.notes[0].title, "{{cwd}}");
    }

    #[test]
    fn preview_of_a_long_line_is_cut() {
        let p = preview(&"é".repeat(200), Lang::En);
        assert_eq!(p.chars().count(), PREVIEW_CHARS + 1);
    }
}
