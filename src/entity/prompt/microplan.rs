//! Piano a micro-prompt: riconosce un elenco numerato in un prompt, lo divide in passi
//! separati, permette di modificarli e riordinarli in anteprima e poi li invia uno alla volta
//! aspettando la fine del turno dell'agente.
//!
//! Tutto qui è puro dominio: niente timer, pane o file system. Il collegamento con la finestra
//! del prompt e i pane sta in `control::app::prompt_glue` (da implementare): scrive il testo di
//! [`Action::Send`] nel pane, arma il timer su [`MicroPlan::deadline`] e chiama [`MicroPlan::on_done`]
//! (hook `Signal::Done`) o [`MicroPlan::on_response`] (risposta rilevata dai fatti di sessione)
//! quando l'agente ha finito il passo. Se il tempo scade, [`MicroPlan::on_timer`] porta il piano
//! in [`Phase::TimedOut`] e la UI mostra «Continua»: il click chiama
//! [`MicroPlan::continue_after_timeout`]. [`MicroPlan::cancel`] e [`MicroPlan::fail`] chiudono il
//! piano da qualunque fase attiva.
//!
//! Ogni micro-prompt è autosufficiente: al testo del passo si antepone il contesto comune, cioè
//! il testo del prompt fuori dall'elenco numerato (prima e dopo l'elenco).
//!
//! Ciclo di vita:
//! `Preview` (modifica e riordino) -> `Confirm` (conferma prima del primo passo) -> `Waiting`
//! (passo inviato, attesa di `done` o risposta) -> `Waiting` del passo dopo oppure `Done`;
//! da `Waiting` si passa a `TimedOut` se scade il timeout, da cui si prosegue con «Continua»;
//! da qualsiasi fase attiva si passa a `Cancelled` o `Failed`.

use std::time::{Duration, Instant};

/// Attesa predefinita di un passo prima del timeout e di «Continua».
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(120);

/// Risultato della divisione di un prompt in contesto comune e passi.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Split {
    context: String,
    steps: Vec<String>,
}

impl Split {
    /// Contesto (spazi esterni tolti) e passi non vuoti; `None` se non c'è almeno un passo o
    /// uno è vuoto.
    pub fn new(context: impl Into<String>, steps: Vec<String>) -> Option<Self> {
        let context = context.into().trim().to_string();
        let steps: Vec<String> = steps.into_iter().map(|s| s.trim().to_string()).collect();
        if steps.is_empty() || steps.iter().any(String::is_empty) {
            return None;
        }
        Some(Self { context, steps })
    }

    pub fn context(&self) -> &str {
        &self.context
    }

    pub fn steps(&self) -> &[String] {
        &self.steps
    }
}

/// Riconosce un elenco numerato nel prompt e lo divide in passi.
///
/// Un elenco valido ha almeno due voci, numerate in fila da 1 (`1.`, `2.`, ... oppure `1)`,
/// `2)`, ...), anche indentate e dentro un blocco di codice recintato non vengono scambiati per
/// voci. Le righe di continuazione appartengono alla voce precedente; un elenco annidato resta
/// dentro il passo che lo contiene. Dopo l'ultima voce, un paragrafo separato da una riga vuota e
/// non indentato diventa parte del contesto comune, insieme al testo prima dell'elenco.
pub fn split(prompt: &str) -> Option<Split> {
    let lines: Vec<&str> = prompt.lines().map(|l| l.strip_suffix('\r').unwrap_or(l)).collect();
    let mut markers: Vec<Marker> = Vec::new();
    let mut fence: Option<u8> = None;
    for (idx, line) in lines.iter().enumerate() {
        if let Some(f) = fence {
            if fence_marker(line) == Some(f) {
                fence = None;
            }
            continue;
        }
        if let Some(f) = fence_marker(line) {
            fence = Some(f);
            continue;
        }
        if let Some(m) = parse_marker(line, idx) {
            markers.push(m);
        }
    }
    let mut indents: Vec<usize> = markers.iter().map(|m| m.indent).collect();
    indents.sort_unstable();
    indents.dedup();
    let chosen: Vec<Marker> = indents.into_iter().find_map(|indent| {
        let group: Vec<Marker> = markers.iter().copied().filter(|m| m.indent == indent).collect();
        (group.len() >= 2 && group.iter().enumerate().all(|(i, m)| m.number == i + 1)).then_some(group)
    })?;

    let preamble = trimmed_block(&lines[..chosen[0].line]);
    let mut steps: Vec<String> = Vec::with_capacity(chosen.len());
    let mut outro = String::new();
    for (i, m) in chosen.iter().enumerate() {
        let raw_start = m.line + 1;
        let raw_end = chosen.get(i + 1).map_or(lines.len(), |n| n.line);
        let raw_rest = &lines[raw_start..raw_end];
        let mut outro_part: Option<&[&str]> = None;
        let item_rest: &[&str] = if i + 1 == chosen.len() {
            match outro_start(raw_rest, m.indent) {
                Some(k) => {
                    outro_part = Some(&raw_rest[k..]);
                    &raw_rest[..k]
                }
                None => raw_rest,
            }
        } else {
            raw_rest
        };
        if let Some(o) = outro_part {
            outro = trimmed_block(o);
        }

        let first = lines[m.line][m.content_start..].trim();
        let mut item: Vec<String> = Vec::new();
        if !first.is_empty() {
            item.push(first.to_string());
        }
        for l in item_rest {
            item.push(dedent(l, m.marker_width).trim_end().to_string());
        }
        while item.first().is_some_and(String::is_empty) {
            item.remove(0);
        }
        while item.last().is_some_and(String::is_empty) {
            item.pop();
        }
        let text = item.join("\n");
        if text.trim().is_empty() {
            return None;
        }
        steps.push(text);
    }
    let context = match (preamble.is_empty(), outro.is_empty()) {
        (true, true) => String::new(),
        (true, false) => outro,
        (false, true) => preamble,
        (false, false) => format!("{preamble}\n\n{outro}"),
    };
    Split::new(context, steps)
}

/// Compone il testo inviato per un passo: contesto comune, riga vuota, testo del passo.
pub fn compose(context: &str, step: &str) -> String {
    if context.is_empty() {
        step.to_string()
    } else if step.is_empty() {
        context.to_string()
    } else {
        format!("{context}\n\n{step}")
    }
}

#[derive(Clone, Copy)]
struct Marker {
    line: usize,
    number: usize,
    indent: usize,
    content_start: usize,
    marker_width: usize,
}

fn leading_indent(line: &str) -> usize {
    line.bytes().take_while(|b| *b == b' ' || *b == b'\t').count()
}

fn fence_marker(line: &str) -> Option<u8> {
    let t = line.trim_start();
    if t.starts_with("```") {
        Some(b'`')
    } else if t.starts_with("~~~") {
        Some(b'~')
    } else {
        None
    }
}

fn parse_marker(line: &str, line_idx: usize) -> Option<Marker> {
    let indent = leading_indent(line);
    let rest = &line[indent..];
    let digits = rest.bytes().take_while(|b| b.is_ascii_digit()).count();
    if digits == 0 || digits > 9 {
        return None;
    }
    let bytes = line.as_bytes();
    let delim_pos = indent + digits;
    let delim = *bytes.get(delim_pos)?;
    if delim != b'.' && delim != b')' {
        return None;
    }
    if let Some(&next) = bytes.get(delim_pos + 1) {
        if next != b' ' && next != b'\t' {
            return None;
        }
    }
    if rest.starts_with('0') {
        return None;
    }
    let number: usize = rest[..digits].parse().ok()?;
    if number == 0 {
        return None;
    }
    let content_start = delim_pos + 1;
    Some(Marker { line: line_idx, number, indent, content_start, marker_width: content_start + 1 })
}

/// Toglie fino a `max` spazi o tab dall'inizio di una riga (indentazione delle continuazioni).
fn dedent(line: &str, max: usize) -> &str {
    let mut removed = 0;
    let mut end = 0;
    for (i, ch) in line.char_indices() {
        if removed >= max || !(ch == ' ' || ch == '\t') {
            return &line[i..];
        }
        removed += 1;
        end = i + ch.len_utf8();
    }
    &line[end..]
}

fn trimmed_block(lines: &[&str]) -> String {
    let Some(start) = lines.iter().position(|l| !l.trim().is_empty()) else {
        return String::new();
    };
    let end = lines.iter().rposition(|l| !l.trim().is_empty()).unwrap_or(start);
    let mut out = String::new();
    for (i, l) in lines[start..=end].iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        out.push_str(l.trim_end());
    }
    out
}

/// Inizio del testo dopo l'ultima voce: una riga vuota seguita da una riga non vuota non più
/// indentata della voce stessa.
fn outro_start(rest: &[&str], base_indent: usize) -> Option<usize> {
    let mut i = 0;
    while i < rest.len() {
        if rest[i].trim().is_empty() {
            let mut k = i + 1;
            while k < rest.len() && rest[k].trim().is_empty() {
                k += 1;
            }
            if k >= rest.len() {
                break;
            }
            if leading_indent(rest[k]) <= base_indent {
                return Some(k);
            }
            i = k;
            continue;
        }
        i += 1;
    }
    None
}

/// Errori delle operazioni sull'anteprima.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// Passo fuori dall'elenco.
    InvalidStep(usize),
    /// Testo del passo vuoto.
    EmptyStep(usize),
    /// Modifica o riordino richiesti fuori dall'anteprima (`Phase::Preview`).
    NotEditing,
}

/// Fase del piano.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Anteprima: si modificano e riordinano i passi, non è ancora stato inviato niente.
    Preview,
    /// In attesa della conferma prima di inviare il primo passo.
    Confirm,
    /// Passo `step` (0-based) inviato: si aspetta `done` o la risposta dell'agente.
    Waiting { step: usize },
    /// Timeout del passo `step`: la UI mostra «Continua».
    TimedOut { step: usize },
    /// Tutti i passi sono stati completati.
    Done,
    /// Annullato dall'utente (o dal chiamante).
    Cancelled,
    /// Errore: `step` è il passo in corso, se ce n'era uno.
    Failed { step: Option<usize>, message: String },
}

/// Cosa deve fare il chiamante dopo un evento del piano.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// Niente da fare (evento ignorato nella fase corrente).
    None,
    /// Scrivere `text` nel pane e armare il timer su `deadline` per il passo `index`.
    Send { index: usize, text: String, deadline: Instant },
    /// Ultimo passo completato: il piano è `Done`.
    Finished,
}

/// Piano a micro-prompt: anteprima modificabile e macchina a stati dell'invio sequenziale.
#[derive(Clone, Debug)]
pub struct MicroPlan {
    context: String,
    steps: Vec<String>,
    phase: Phase,
    deadline: Option<Instant>,
    timeout: Duration,
    completed: usize,
}

impl MicroPlan {
    /// Riconosce l'elenco numerato e crea il piano con il timeout predefinito.
    pub fn from_prompt(prompt: &str) -> Option<Self> {
        Self::from_prompt_with_timeout(prompt, DEFAULT_TIMEOUT)
    }

    /// Come [`Self::from_prompt`], con un timeout esplicito per ogni passo.
    pub fn from_prompt_with_timeout(prompt: &str, timeout: Duration) -> Option<Self> {
        split(prompt).map(|s| Self::from_split_with_timeout(s, timeout))
    }

    pub fn from_split(split: Split) -> Self {
        Self::from_split_with_timeout(split, DEFAULT_TIMEOUT)
    }

    pub fn from_split_with_timeout(split: Split, timeout: Duration) -> Self {
        Self {
            context: split.context,
            steps: split.steps,
            phase: Phase::Preview,
            deadline: None,
            timeout,
            completed: 0,
        }
    }

    pub fn context(&self) -> &str {
        &self.context
    }

    pub fn steps(&self) -> &[String] {
        &self.steps
    }

    pub fn len(&self) -> usize {
        self.steps.len()
    }

    pub fn is_empty(&self) -> bool {
        self.steps.is_empty()
    }

    pub fn phase(&self) -> &Phase {
        &self.phase
    }

    pub fn timeout(&self) -> Duration {
        self.timeout
    }

    /// Scadenza del passo in attesa (`None` fuori da `Waiting`).
    pub fn deadline(&self) -> Option<Instant> {
        self.deadline
    }

    /// Passi completati (`done`/risposta ricevuti), non solo inviati.
    pub fn completed(&self) -> usize {
        self.completed
    }

    /// Testo completo (contesto comune + passo) che verrebbe inviato per `index`.
    pub fn message(&self, index: usize) -> Option<String> {
        self.steps.get(index).map(|s| compose(&self.context, s))
    }

    fn editable(&self) -> Result<(), Error> {
        if matches!(self.phase, Phase::Preview) {
            Ok(())
        } else {
            Err(Error::NotEditing)
        }
    }

    /// Modifica il testo del passo `index` (solo in anteprima).
    pub fn edit_step(&mut self, index: usize, text: &str) -> Result<(), Error> {
        self.editable()?;
        if index >= self.steps.len() {
            return Err(Error::InvalidStep(index));
        }
        let text = text.trim();
        if text.is_empty() {
            return Err(Error::EmptyStep(index));
        }
        self.steps[index] = text.to_string();
        Ok(())
    }

    /// Modifica il contesto comune (solo in anteprima).
    pub fn edit_context(&mut self, text: &str) -> Result<(), Error> {
        self.editable()?;
        self.context = text.trim().to_string();
        Ok(())
    }

    /// Sposta il passo `from` nella posizione `to` (solo in anteprima).
    pub fn move_step(&mut self, from: usize, to: usize) -> Result<(), Error> {
        self.editable()?;
        if from >= self.steps.len() {
            return Err(Error::InvalidStep(from));
        }
        if to >= self.steps.len() {
            return Err(Error::InvalidStep(to));
        }
        if from != to {
            let step = self.steps.remove(from);
            self.steps.insert(to, step);
        }
        Ok(())
    }

    /// Sposta il passo `index` di una posizione in su (solo in anteprima).
    pub fn move_up(&mut self, index: usize) -> Result<(), Error> {
        self.editable()?;
        if index >= self.steps.len() {
            return Err(Error::InvalidStep(index));
        }
        if index > 0 {
            self.steps.swap(index - 1, index);
        }
        Ok(())
    }

    /// Sposta il passo `index` di una posizione in giù (solo in anteprima).
    pub fn move_down(&mut self, index: usize) -> Result<(), Error> {
        self.editable()?;
        if index >= self.steps.len() {
            return Err(Error::InvalidStep(index));
        }
        if index + 1 < self.steps.len() {
            self.steps.swap(index, index + 1);
        }
        Ok(())
    }

    /// Chiede conferma prima di inviare il primo passo: da `Preview` a `Confirm`.
    pub fn ask_confirm(&mut self) -> bool {
        if matches!(self.phase, Phase::Preview) && !self.steps.is_empty() {
            self.phase = Phase::Confirm;
            true
        } else {
            false
        }
    }

    /// Rinuncia alla conferma: da `Confirm` torna `Preview`.
    pub fn decline(&mut self) -> bool {
        if matches!(self.phase, Phase::Confirm) {
            self.phase = Phase::Preview;
            true
        } else {
            false
        }
    }

    /// Conferma l'invio del primo passo: restituisce il messaggio da scrivere nel pane e arma il
    /// timeout. Senza [`Self::ask_confirm`] non invia nulla.
    pub fn confirm(&mut self, now: Instant) -> Action {
        if !matches!(self.phase, Phase::Confirm) {
            return Action::None;
        }
        self.start_step(0, now)
    }

    fn start_step(&mut self, index: usize, now: Instant) -> Action {
        let Some(text) = self.message(index) else {
            self.phase = Phase::Failed { step: Some(index), message: "passo inesistente".into() };
            self.deadline = None;
            return Action::None;
        };
        let deadline = now.checked_add(self.timeout).unwrap_or(now);
        self.phase = Phase::Waiting { step: index };
        self.deadline = Some(deadline);
        Action::Send { index, text, deadline }
    }

    fn advance(&mut self, now: Instant) -> Action {
        let step = match &self.phase {
            Phase::Waiting { step } | Phase::TimedOut { step } => *step,
            _ => return Action::None,
        };
        self.completed = (step + 1).min(self.steps.len());
        if step + 1 >= self.steps.len() {
            self.phase = Phase::Done;
            self.deadline = None;
            return Action::Finished;
        }
        self.start_step(step + 1, now)
    }

    /// Segnale `done` dell'agente: completa il passo in attesa e invia il successivo (o chiude).
    pub fn on_done(&mut self, now: Instant) -> Action {
        self.advance(now)
    }

    /// Risposta dell'agente rilevata: come [`Self::on_done`].
    pub fn on_response(&mut self, now: Instant) -> Action {
        self.advance(now)
    }

    /// Timer scaduto: se il passo in attesa ha superato `deadline`, passa a `TimedOut`.
    pub fn on_timer(&mut self, now: Instant) -> bool {
        let step = match &self.phase {
            Phase::Waiting { step } => *step,
            _ => return false,
        };
        let Some(deadline) = self.deadline else {
            return false;
        };
        if now < deadline {
            return false;
        }
        self.phase = Phase::TimedOut { step };
        self.deadline = None;
        true
    }

    /// «Continua» dopo il timeout: considera finito il passo scaduto e invia il successivo (o
    /// chiude se era l'ultimo).
    pub fn continue_after_timeout(&mut self, now: Instant) -> Action {
        if !matches!(self.phase, Phase::TimedOut { .. }) {
            return Action::None;
        }
        self.advance(now)
    }

    /// Errore durante il piano: chiude in `Failed`. `false` se è già concluso.
    pub fn fail(&mut self, message: impl Into<String>) -> bool {
        if matches!(self.phase, Phase::Done | Phase::Cancelled | Phase::Failed { .. }) {
            return false;
        }
        let step = match &self.phase {
            Phase::Waiting { step } | Phase::TimedOut { step } => Some(*step),
            Phase::Confirm => Some(0),
            _ => None,
        };
        self.phase = Phase::Failed { step, message: message.into() };
        self.deadline = None;
        true
    }

    /// Annulla il piano. `false` se è già concluso.
    pub fn cancel(&mut self) -> bool {
        if matches!(self.phase, Phase::Done | Phase::Cancelled | Phase::Failed { .. }) {
            return false;
        }
        self.phase = Phase::Cancelled;
        self.deadline = None;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PROMPT: &str = "Contesto del piano.\n1. Primo passo\n2. Secondo passo\n3. Terzo passo";
    const TIMEOUT: Duration = Duration::from_secs(10);

    fn plan() -> MicroPlan {
        MicroPlan::from_prompt_with_timeout(PROMPT, TIMEOUT).unwrap()
    }

    fn step_texts(p: &MicroPlan) -> Vec<&str> {
        p.steps().iter().map(String::as_str).collect()
    }

    fn split_texts(s: &Split) -> Vec<&str> {
        s.steps().iter().map(String::as_str).collect()
    }

    fn send(index: usize, text: &str, at: Instant) -> Action {
        Action::Send { index, text: text.to_string(), deadline: at + TIMEOUT }
    }

    #[test]
    fn splits_intro_list_and_outro() {
        let prompt = "Fai queste modifiche:\r\n\r\n1. Apri a.rs\r\n2. Chiudi b.rs\r\n\r\nAlla fine esegui i test.";
        let s = split(prompt).unwrap();
        assert_eq!(s.context(), "Fai queste modifiche:\n\nAlla fine esegui i test.");
        assert_eq!(split_texts(&s), ["Apri a.rs", "Chiudi b.rs"]);
    }

    #[test]
    fn splits_parenthesis_markers_and_multiline_items() {
        let prompt = "1) Primo\n   con dettaglio\n   - nota\n2) Secondo\n   ancora";
        let s = split(prompt).unwrap();
        assert_eq!(s.context(), "");
        assert_eq!(split_texts(&s), ["Primo\ncon dettaglio\n- nota", "Secondo\nancora"]);

        let anchored = "Introduzione\n   1. Uno\n   2. Due";
        let s = split(anchored).unwrap();
        assert_eq!(s.context(), "Introduzione");
        assert_eq!(split_texts(&s), ["Uno", "Due"]);
    }

    #[test]
    fn keeps_nested_list_and_blank_lines_inside_the_step() {
        let prompt = "1. Fuori\n   1. Dentro uno\n   2. Dentro due\n2. Ultimo";
        let s = split(prompt).unwrap();
        assert_eq!(s.context(), "");
        assert_eq!(split_texts(&s), ["Fuori\n1. Dentro uno\n2. Dentro due", "Ultimo"]);

        let spaced = "1. Uno\n\n   continuazione dopo riga vuota\n2. Due";
        let s = split(spaced).unwrap();
        assert_eq!(split_texts(&s), ["Uno\n\ncontinuazione dopo riga vuota", "Due"]);

        let outro = "1. Uno\n2. Due\n\n   ancora parte di due\n\nDopo l'elenco";
        let s = split(outro).unwrap();
        assert_eq!(s.context(), "Dopo l'elenco");
        assert_eq!(split_texts(&s), ["Uno", "Due\n\nancora parte di due"]);
    }

    #[test]
    fn ignores_markers_inside_fences_and_rejects_non_lists() {
        let fenced = "Istruzioni:\n```\n1. non è un passo\n2. nemmeno\n```\n1. Vero uno\n2. Vero due";
        let s = split(fenced).unwrap();
        assert_eq!(s.context(), "Istruzioni:\n```\n1. non è un passo\n2. nemmeno\n```");
        assert_eq!(split_texts(&s), ["Vero uno", "Vero due"]);

        let code_item = "1. Esegui:\n   ```\n   code\n   ```\n2. Fine";
        let s = split(code_item).unwrap();
        assert_eq!(split_texts(&s), ["Esegui:\n```\ncode\n```", "Fine"]);

        assert!(split("").is_none());
        assert!(split("Solo prosa, la versione 1.5 è pronta.").is_none());
        assert!(split("1. Uno solo").is_none());
        assert!(split("2. Due\n3. Tre").is_none());
        assert!(split("1. Uno\n3. Tre").is_none());
        assert!(split("1. \n2. Due").is_none());
        assert!(split("1. Uno\n2. Due\n1. Altra lista").is_none());
    }

    #[test]
    fn split_validation_trims_parts() {
        let s = Split::new("  contesto  ", vec!["  uno  ".into(), "due".into()]).unwrap();
        assert_eq!(s.context(), "contesto");
        assert_eq!(split_texts(&s), ["uno", "due"]);
        assert!(Split::new("", Vec::new()).is_none());
        assert!(Split::new("", vec!["uno".into(), "   ".into()]).is_none());
    }

    #[test]
    fn preview_edit_and_reorder() {
        let mut p = plan();
        assert_eq!(p.phase(), &Phase::Preview);
        assert_eq!(p.len(), 3);
        assert_eq!(p.timeout(), TIMEOUT);
        assert_eq!(p.completed(), 0);
        assert_eq!(p.message(0).unwrap(), "Contesto del piano.\n\nPrimo passo");
        assert_eq!(p.message(3), None);

        assert_eq!(p.edit_step(1, "  Secondo modificato  "), Ok(()));
        assert_eq!(step_texts(&p), ["Primo passo", "Secondo modificato", "Terzo passo"]);
        assert_eq!(p.message(1).unwrap(), "Contesto del piano.\n\nSecondo modificato");
        assert_eq!(p.edit_step(1, "   "), Err(Error::EmptyStep(1)));
        assert_eq!(step_texts(&p)[1], "Secondo modificato");
        assert_eq!(p.edit_step(9, "x"), Err(Error::InvalidStep(9)));

        assert_eq!(p.edit_context("  Nuovo contesto  "), Ok(()));
        assert_eq!(p.context(), "Nuovo contesto");
        assert_eq!(p.edit_context(""), Ok(()));
        assert_eq!(p.message(0).unwrap(), "Primo passo");

        p.move_step(2, 0).unwrap();
        assert_eq!(step_texts(&p), ["Terzo passo", "Primo passo", "Secondo modificato"]);
        p.move_up(0).unwrap();
        assert_eq!(step_texts(&p)[0], "Terzo passo");
        p.move_down(2).unwrap();
        assert_eq!(step_texts(&p)[2], "Secondo modificato");
        p.move_down(0).unwrap();
        assert_eq!(step_texts(&p), ["Primo passo", "Terzo passo", "Secondo modificato"]);
        assert_eq!(p.move_step(0, 5), Err(Error::InvalidStep(5)));
        assert_eq!(p.move_step(5, 0), Err(Error::InvalidStep(5)));
        assert_eq!(p.move_up(5), Err(Error::InvalidStep(5)));
        assert_eq!(p.move_down(5), Err(Error::InvalidStep(5)));
    }

    #[test]
    fn sequential_send_waits_for_done_or_response() {
        let t0 = Instant::now();
        let mut p = plan();
        assert!(!p.on_timer(t0));
        assert_eq!(p.confirm(t0), Action::None);
        assert_eq!(p.phase(), &Phase::Preview);

        assert!(p.ask_confirm());
        assert_eq!(p.phase(), &Phase::Confirm);
        assert!(!p.ask_confirm());
        assert_eq!(p.edit_step(0, "x"), Err(Error::NotEditing));
        assert_eq!(p.edit_context("x"), Err(Error::NotEditing));
        assert_eq!(p.move_up(1), Err(Error::NotEditing));
        assert_eq!(p.move_down(1), Err(Error::NotEditing));
        assert_eq!(p.move_step(0, 1), Err(Error::NotEditing));

        assert_eq!(p.confirm(t0), send(0, "Contesto del piano.\n\nPrimo passo", t0));
        assert_eq!(p.phase(), &Phase::Waiting { step: 0 });
        assert_eq!(p.deadline(), Some(t0 + TIMEOUT));
        assert_eq!(p.completed(), 0);

        let t1 = t0 + Duration::from_secs(1);
        assert_eq!(p.on_done(t1), send(1, "Contesto del piano.\n\nSecondo passo", t1));
        assert_eq!(p.completed(), 1);
        assert_eq!(p.phase(), &Phase::Waiting { step: 1 });

        let t2 = t1 + Duration::from_secs(1);
        assert_eq!(p.on_response(t2), send(2, "Contesto del piano.\n\nTerzo passo", t2));
        assert_eq!(p.completed(), 2);
        assert_eq!(p.phase(), &Phase::Waiting { step: 2 });

        let t3 = t2 + Duration::from_secs(1);
        assert_eq!(p.on_done(t3), Action::Finished);
        assert_eq!(p.phase(), &Phase::Done);
        assert_eq!(p.deadline(), None);
        assert_eq!(p.completed(), 3);
        assert_eq!(p.on_done(t3), Action::None);
        assert_eq!(p.on_response(t3), Action::None);
        assert!(!p.cancel());
        assert!(!p.fail("tardi"));
        assert!(!p.on_timer(t3 + Duration::from_secs(100)));
    }

    #[test]
    fn confirm_can_be_declined() {
        let t0 = Instant::now();
        let mut p = plan();
        assert!(p.ask_confirm());
        assert!(p.decline());
        assert_eq!(p.phase(), &Phase::Preview);
        assert!(!p.decline());
        assert_eq!(p.confirm(t0), Action::None);
        assert_eq!(p.phase(), &Phase::Preview);
    }

    #[test]
    fn timeout_pauses_until_continue_and_late_response_advances() {
        let t0 = Instant::now();
        let mut p = plan();
        assert!(p.ask_confirm());
        let _ = p.confirm(t0);

        let early = t0 + TIMEOUT - Duration::from_millis(1);
        assert!(!p.on_timer(early));
        assert_eq!(p.phase(), &Phase::Waiting { step: 0 });

        let due = t0 + TIMEOUT;
        assert!(p.on_timer(due));
        assert_eq!(p.phase(), &Phase::TimedOut { step: 0 });
        assert_eq!(p.deadline(), None);
        assert!(!p.on_timer(due + Duration::from_secs(1)));

        let t1 = due + Duration::from_secs(2);
        assert_eq!(p.continue_after_timeout(t1), send(1, "Contesto del piano.\n\nSecondo passo", t1));
        assert_eq!(p.phase(), &Phase::Waiting { step: 1 });
        assert_eq!(p.completed(), 1);
        assert_eq!(p.continue_after_timeout(t1), Action::None);

        let due1 = t1 + TIMEOUT;
        assert!(p.on_timer(due1));
        let t2 = due1 + Duration::from_secs(1);
        assert_eq!(p.on_response(t2), send(2, "Contesto del piano.\n\nTerzo passo", t2));
        assert_eq!(p.phase(), &Phase::Waiting { step: 2 });

        let due2 = t2 + TIMEOUT;
        assert!(p.on_timer(due2));
        let t3 = due2 + Duration::from_secs(1);
        assert_eq!(p.continue_after_timeout(t3), Action::Finished);
        assert_eq!(p.phase(), &Phase::Done);
        assert_eq!(p.completed(), 3);
    }

    #[test]
    fn cancel_stops_from_every_active_phase() {
        let t0 = Instant::now();
        let mut p = plan();
        assert!(p.cancel());
        assert_eq!(p.phase(), &Phase::Cancelled);
        assert!(!p.cancel());
        assert!(!p.ask_confirm());
        assert_eq!(p.confirm(t0), Action::None);
        assert_eq!(p.on_done(t0), Action::None);
        assert_eq!(p.on_response(t0), Action::None);
        assert_eq!(p.continue_after_timeout(t0), Action::None);
        assert!(!p.on_timer(t0 + Duration::from_secs(100)));
        assert!(!p.fail("errore tardivo"));
        assert_eq!(p.edit_step(0, "x"), Err(Error::NotEditing));

        let mut p = plan();
        assert!(p.ask_confirm());
        assert!(p.cancel());
        assert_eq!(p.phase(), &Phase::Cancelled);
        assert_eq!(p.confirm(t0), Action::None);

        let mut p = plan();
        assert!(p.ask_confirm());
        let _ = p.confirm(t0);
        assert!(p.cancel());
        assert_eq!(p.phase(), &Phase::Cancelled);
        assert_eq!(p.deadline(), None);
        assert_eq!(p.on_done(t0), Action::None);

        let mut p = plan();
        assert!(p.ask_confirm());
        let _ = p.confirm(t0);
        assert!(p.on_timer(t0 + TIMEOUT));
        assert!(p.cancel());
        assert_eq!(p.phase(), &Phase::Cancelled);
        assert_eq!(p.continue_after_timeout(t0 + TIMEOUT + Duration::from_secs(1)), Action::None);
    }

    #[test]
    fn error_stops_the_plan_and_keeps_the_failed_step() {
        let t0 = Instant::now();
        let mut p = plan();
        assert!(p.fail("errore di invio"));
        assert_eq!(p.phase(), &Phase::Failed { step: None, message: "errore di invio".into() });
        assert!(!p.cancel());
        assert!(!p.fail("altro"));
        assert_eq!(p.edit_step(0, "x"), Err(Error::NotEditing));

        let mut p = plan();
        assert!(p.ask_confirm());
        assert!(p.fail("prima dell'invio"));
        assert_eq!(p.phase(), &Phase::Failed { step: Some(0), message: "prima dell'invio".into() });

        let mut p = plan();
        assert!(p.ask_confirm());
        let _ = p.confirm(t0);
        let t1 = t0 + Duration::from_secs(1);
        let _ = p.on_done(t1);
        assert!(p.fail("agente non disponibile"));
        assert_eq!(
            p.phase(),
            &Phase::Failed { step: Some(1), message: "agente non disponibile".into() }
        );
        assert_eq!(p.deadline(), None);
        assert_eq!(p.completed(), 1);
        assert_eq!(p.on_done(t1), Action::None);
        assert_eq!(p.continue_after_timeout(t1), Action::None);
        assert!(!p.on_timer(t1 + Duration::from_secs(100)));
    }

    #[test]
    fn constructor_defaults_and_missing_prompt() {
        let s = split("1. a\n2. b").unwrap();
        let p = MicroPlan::from_split(s);
        assert_eq!(p.timeout(), DEFAULT_TIMEOUT);
        assert_eq!(p.context(), "");
        assert_eq!(p.message(0).unwrap(), "a");
        assert_eq!(p.message(2), None);
        assert!(!p.is_empty());
        assert!(MicroPlan::from_prompt("Nessun elenco").is_none());
        assert_eq!(compose("", "passo"), "passo");
        assert_eq!(compose("ctx", "passo"), "ctx\n\npasso");
    }
}
