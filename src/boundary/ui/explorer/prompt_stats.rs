//! Pannello «Statistiche» della finestra del prompt (#193): al posto del «Dopo» mostra i dati
//! aggregati dei prompt scritti a mano, con i filtri per periodo e per agente. I numeri vengono
//! da `entity::prompt::stats`, preparati dal control (`control/app/prompt_glue.rs`); qui si
//! disegna, si raccolgono click e rotella e si scrivono le righe con i soli dati aggregati.
//! Nessun testo di un prompt arriva qui né viene disegnato.

use super::prompt_view::layout::clip_areas;
use super::prompt_view::{PromptOut, format_count};
use crate::boundary::platform::gfx::{Draw, hex};
use crate::boundary::ui::widgets::{self, Style};
use crate::entity::i18n::{Lang, fill_lang, lang, tr};
use crate::entity::layout::Rect;
use crate::entity::prompt::lint::RuleId;
use crate::entity::prompt::stats::{Period, PromptStats};
use crate::entity::style::glyph::Zone;
use crate::entity::style::{self, tones};
use crate::entity::theme::Theme;

const PAD: f32 = 12.0;
const HEAD_H: f32 = 28.0;
const BTN_H: f32 = 24.0;
const GAP: f32 = 6.0;
const LINE_H: f32 = 20.0;

/// Azione chiesta dal pannello al control.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StatsAction {
    Open,
    Close,
    SetPeriod(Period),
    SetAgent(Option<String>),
}

/// Dati mostrati nella scheda: statistiche già filtrate, filtro corrente e agenti dello storico.
#[derive(Clone, Debug, PartialEq)]
pub struct StatsShown {
    pub stats: PromptStats,
    pub period: Period,
    pub agent: Option<String>,
    pub agents: Vec<String>,
    /// C'è almeno un prompt nello storico del workspace (anche se il filtro non ne lascia).
    pub has_history: bool,
}

/// Elemento cliccabile del pannello.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum StatsHit {
    /// Pulsante «Statistiche» nell'intestazione del «Prima».
    Toggle,
    Close,
    Period(Period),
    /// 0 = tutti gli agenti, n = agente n-1 di [`StatsShown::agents`].
    Agent(usize),
}

/// Riga del contenuto: titolo di sezione o dato.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct StatsRow {
    pub text: String,
    pub heading: bool,
}

/// Etichetta del filtro di periodo.
fn period_label(p: Period) -> &'static str {
    match p {
        Period::Days7 => tr("7 giorni"),
        Period::Days30 => tr("30 giorni"),
        Period::All => tr("Tutti"),
    }
}

/// Numero con al più `digits` decimali, senza zeri in coda, nel separatore della lingua.
pub(crate) fn decimal(v: f64, digits: usize, l: Lang) -> String {
    if !v.is_finite() {
        return "0".to_string();
    }
    let s = format!("{:.*}", digits, v);
    let s = s.trim_end_matches('0').trim_end_matches('.').to_string();
    if l == Lang::It { s.replace('.', ",") } else { s }
}

/// Etichetta leggibile di un errore di lint: titolo tradotto della regola, o l'identificatore.
fn lint_label(id: &str, l: Lang) -> String {
    RuleId::from_id(id).map_or_else(|| id.to_string(), |r| r.title(l).to_string())
}

/// Righe della scheda per i dati mostrati: solo aggregati, mai il testo di un prompt.
pub(crate) fn stats_rows(shown: &StatsShown, l: Lang) -> Vec<StatsRow> {
    let s: &PromptStats = &shown.stats;
    if !shown.has_history || s.is_empty() {
        return Vec::new();
    }
    let mut rows: Vec<StatsRow> = Vec::new();
    let mut push = |text: String, heading: bool| rows.push(StatsRow { text, heading });

    push(tr("Riepilogo").to_string(), true);
    push(fill_lang(l, "Prompt scritti a mano: {}", &[&format_count(s.prompts as u64, l)]), false);
    push(fill_lang(l, "Lunghezza media: {} caratteri", &[&decimal(s.avg_chars, 1, l)]), false);
    push(fill_lang(l, "Token stimati: {}", &[&format_count(s.tokens, l)]), false);
    push(fill_lang(l, "Costo stimato: {} $", &[&decimal(s.cost_usd, 4, l)]), false);

    if !s.agents.is_empty() {
        push(tr("Token e costo per agente").to_string(), true);
        for a in &s.agents {
            let name = if a.agent.is_empty() { "?" } else { a.agent.as_str() };
            push(
                fill_lang(
                    l,
                    "{} — {} prompt · media {} caratteri · {} token medi ({} totali) · {} $ medi ({} $ totali)",
                    &[
                        name,
                        &format_count(a.prompts as u64, l),
                        &decimal(a.avg_chars, 1, l),
                        &format_count(a.avg_tokens.round() as u64, l),
                        &format_count(a.tokens, l),
                        &decimal(a.avg_cost_usd, 4, l),
                        &decimal(a.cost_usd, 4, l),
                    ],
                ),
                false,
            );
        }
    }

    if !s.models.is_empty() {
        push(tr("Rapporti caratteri/token per modello").to_string(), true);
        for m in &s.models {
            push(
                fill_lang(
                    l,
                    "{}: {} caratteri/token ({} prompt)",
                    &[&m.model, &decimal(m.chars_per_token, 2, l), &format_count(m.prompts as u64, l)],
                ),
                false,
            );
        }
    }

    push(tr("Passaggi ripetuti").to_string(), true);
    if s.repeated_steps.is_empty() {
        push(tr("Nessun passaggio ripetuto.").to_string(), false);
    } else {
        for r in &s.repeated_steps {
            push(
                fill_lang(
                    l,
                    "Passaggio #{}: in {} prompt ({} impronte)",
                    &[&r.key.to_string(), &format_count(r.prompts as u64, l), &r.fingerprints.to_string()],
                ),
                false,
            );
        }
    }

    push(tr("Errori di lint più comuni").to_string(), true);
    if s.lint_errors.is_empty() {
        push(tr("Nessun errore di lint.").to_string(), false);
    } else {
        for e in &s.lint_errors {
            push(
                fill_lang(l, "{}: {} prompt", &[&lint_label(&e.error, l), &format_count(e.prompts as u64, l)]),
                false,
            );
        }
    }

    push(tr("Co-occorrenze").to_string(), true);
    if s.cooccurrences.is_empty() {
        push(tr("Nessuna co-occorrenza.").to_string(), false);
    } else {
        for c in &s.cooccurrences {
            push(
                fill_lang(
                    l,
                    "«{}» → {}: {} prompt",
                    &[&c.word, &c.file, &format_count(c.prompts as u64, l)],
                ),
                false,
            );
        }
    }
    rows
}

/// Stato del pannello nella vista.
#[derive(Default)]
pub(super) struct StatsPanel {
    shown: Option<StatsShown>,
    rect: Rect,
    scroll: f32,
    max_scroll: f32,
}

impl StatsPanel {
    pub(super) fn is_open(&self) -> bool {
        self.shown.is_some()
    }

    /// Dati nuovi dalla control; `true` se qualcosa è cambiato.
    pub(super) fn set(&mut self, shown: Option<StatsShown>) -> bool {
        if self.shown == shown {
            return false;
        }
        let same_filter = self
            .shown
            .as_ref()
            .zip(shown.as_ref())
            .is_some_and(|(a, b)| a.period == b.period && a.agent == b.agent);
        if !same_filter {
            self.scroll = 0.0;
        }
        self.shown = shown;
        true
    }

    pub(super) fn contains(&self, x: f32, y: f32) -> bool {
        self.shown.is_some() && self.rect.contains(x, y)
    }

    /// Click su un controllo del pannello; `None` se il punto non è nel pannello.
    pub(super) fn hit(&mut self, h: StatsHit) -> Vec<PromptOut> {
        match h {
            StatsHit::Toggle => {
                if self.shown.is_some() {
                    self.shown = None;
                    vec![PromptOut::Stats(StatsAction::Close)]
                } else {
                    vec![PromptOut::Stats(StatsAction::Open)]
                }
            }
            StatsHit::Close => {
                self.shown = None;
                vec![PromptOut::Stats(StatsAction::Close)]
            }
            StatsHit::Period(p) => vec![PromptOut::Stats(StatsAction::SetPeriod(p))],
            StatsHit::Agent(i) => {
                let agent = if i == 0 {
                    None
                } else {
                    self.shown.as_ref().and_then(|s| s.agents.get(i - 1).cloned())
                };
                vec![PromptOut::Stats(StatsAction::SetAgent(agent))]
            }
        }
    }

    pub(super) fn wheel(&mut self, x: f32, y: f32, delta: i32) -> bool {
        if !self.contains(x, y) {
            return false;
        }
        self.scroll = (self.scroll - (delta as f32 / 120.0) * 3.0 * LINE_H).clamp(0.0, self.max_scroll.max(0.0));
        true
    }

    /// Disegna il pannello in `r` e restituisce le zone cliccabili.
    pub(super) fn draw(&mut self, d: &mut Draw, t: &Theme, r: Rect, hover: Option<(f32, f32)>) -> Vec<(StatsHit, Rect)> {
        let mut hits = Vec::new();
        self.rect = r;
        if self.shown.is_none() || r.w <= 0.0 || r.h <= 0.0 {
            return hits;
        }
        let o = tones(t);
        d.push_clip(r.x, r.y, r.w, r.h);
        d.fill(r.x, r.y, r.w, r.h, hex(t.bg));
        d.fill(r.x, r.y, r.w, HEAD_H, hex(o.chrome));
        d.fill(r.x, r.y + HEAD_H - 1.0, r.w, 1.0, hex(o.border));
        let close = Rect::new(r.x + r.w - PAD - 22.0, r.y + 2.0, 22.0, HEAD_H - 4.0);
        d.push_clip(r.x, r.y, (close.x - r.x - 4.0).max(0.0), HEAD_H);
        d.ui_text_sized(
            tr("Statistiche"),
            r.x + PAD,
            style::center_y(r.y, HEAD_H, 18.0),
            r.w,
            20.0,
            hex(t.fg),
            style::FONT_SMALL,
            true,
        );
        d.pop_clip();
        widgets::close_glyph(d, t, close, Zone::Chrome, hover.is_some_and(|(x, y)| close.contains(x, y)));
        hits.push((StatsHit::Close, close));

        let x = r.x + PAD;
        let w = (r.w - 2.0 * PAD).max(0.0);
        let mut y = r.y + HEAD_H + GAP;
        let button = |d: &mut Draw, br: Rect, label: &str, active: bool, hover: Option<(f32, f32)>| {
            let hov = hover.is_some_and(|(x, y)| br.contains(x, y));
            widgets::draw_button(d, t, br, label, if active { Style::Primary } else { Style::Normal }, true, hov, false);
        };
        let (period, agent) = {
            let s = self.shown.as_ref().expect("pannello aperto");
            (s.period, s.agent.clone())
        };

        // Filtri di periodo.
        let mut cx = x;
        for p in [Period::Days7, Period::Days30, Period::All] {
            let label = period_label(p);
            let bw = (d.r.ui_text_width(label) + 20.0).max(48.0);
            if cx > x && cx + bw > x + w {
                cx = x;
                y += BTN_H + GAP;
            }
            let br = Rect::new(cx, y, bw.min(w), BTN_H);
            button(d, br, label, period == p, hover);
            hits.push((StatsHit::Period(p), br));
            cx += br.w + GAP;
        }
        y += BTN_H + GAP;

        // Filtro per agente: «Tutti gli agenti» e uno per agente dello storico.
        let agents = self.shown.as_ref().map(|s| s.agents.clone()).unwrap_or_default();
        let mut cx = x;
        let items = std::iter::once((None, tr("Tutti gli agenti").to_string()))
            .chain(agents.into_iter().map(|a| {
                let name = if a.is_empty() { "?".to_string() } else { a };
                (Some(name.clone()), name)
            }));
        for (value, label) in items {
            let bw = (d.r.ui_text_width(&label) + 20.0).max(48.0);
            if cx > x && cx + bw > x + w {
                cx = x;
                y += BTN_H + GAP;
            }
            let br = Rect::new(cx, y, bw.min(w), BTN_H);
            let active = match (&agent, &value) {
                (None, None) => true,
                (Some(a), Some(v)) => a.trim().eq_ignore_ascii_case(v.trim()),
                _ => false,
            };
            button(d, br, &label, active, hover);
            hits.push((value.map_or(StatsHit::Agent(0), |v| {
                let agents = &self.shown.as_ref().map(|s| s.agents.clone()).unwrap_or_default();
                let idx = agents.iter().position(|a| a.eq_ignore_ascii_case(&v)).map_or(0, |i| i + 1);
                StatsHit::Agent(idx)
            }), br));
            cx += br.w + GAP;
        }
        y += BTN_H + GAP;

        let content = Rect::new(r.x, y, r.w, (r.y + r.h - y).max(0.0));
        if content.h > 0.0 {
            let rows = self
                .shown
                .as_ref()
                .map(|s| stats_rows(s, lang()))
                .unwrap_or_default();
            self.max_scroll = (rows.len() as f32 * LINE_H - content.h).max(0.0);
            self.scroll = self.scroll.clamp(0.0, self.max_scroll);
            d.push_clip(content.x, content.y, content.w, content.h);
            for (i, line) in rows.iter().enumerate() {
                let ly = content.y + i as f32 * LINE_H - self.scroll;
                if ly + LINE_H <= content.y || ly >= content.y + content.h {
                    continue;
                }
                let ty = style::center_y(ly, LINE_H, 18.0);
                let (color, small, bold) = if line.heading {
                    (hex(t.accent), style::FONT_SMALL, true)
                } else {
                    (hex(t.fg), style::FONT_BODY, false)
                };
                d.push_clip(x, ly, w, LINE_H);
                d.ui_text_sized(&line.text, x, ty, w + 8.0, 20.0, color, small, bold);
                d.pop_clip();
            }
            d.pop_clip();
        }
        d.pop_clip();
        clip_areas(&mut hits, 0, r);
        hits
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::prompt::stats::{StatsFilter, aggregate};

    fn sample() -> StatsShown {
        let a = crate::entity::prompt::stats::PromptEntry {
            agent: "claude".into(),
            model: "claude-sonnet".into(),
            at_secs: 100,
            chars: 200,
            tokens: 100,
            cost_usd: 0.25,
            lint_errors: vec!["verifica_assente".into()],
            words: vec!["pannello".into()],
            files: vec!["src/a.rs".into()],
            fingerprints: vec![7, 9],
            ..Default::default()
        };
        let mut b = a.clone();
        b.at_secs = 200;
        let mut c = a.clone();
        c.at_secs = 300;
        c.words = vec!["pannello".into()];
        let entries = [a.clone(), b, c];
        let stats = aggregate(&entries, &StatsFilter::default(), 1000);
        StatsShown {
            stats,
            period: Period::All,
            agent: None,
            agents: vec!["claude".into()],
            has_history: true,
        }
    }

    #[test]
    fn empty_history_has_no_rows() {
        let shown = StatsShown {
            stats: aggregate(&[], &StatsFilter::default(), 1000),
            period: Period::All,
            agent: None,
            agents: Vec::new(),
            has_history: false,
        };
        assert!(stats_rows(&shown, Lang::It).is_empty());
    }

    #[test]
    fn rows_show_aggregates_for_every_section() {
        let shown = sample();
        let rows = stats_rows(&shown, Lang::It);
        let all: Vec<&str> = rows.iter().map(|r| r.text.as_str()).collect();
        let joined = all.join("\n");
        assert!(joined.contains("Prompt scritti a mano: 3"), "{joined}");
        assert!(joined.contains("token medi"), "{joined}");
        assert!(joined.contains("claude-sonnet"), "{joined}");
        assert!(joined.contains("Passaggio #7: in 3 prompt (2 impronte)"), "{joined}");
        assert!(joined.contains("Manca la verifica: 3 prompt"), "{joined}");
        assert!(joined.contains("«pannello» → src/a.rs: 3 prompt"), "{joined}");
        assert!(rows.iter().any(|r| r.heading && r.text == "Riepilogo"));
        assert!(rows.iter().any(|r| r.heading && r.text == "Co-occorrenze"));
    }

    #[test]
    fn decimal_uses_language_and_trims_zeros() {
        assert_eq!(decimal(2.5, 2, Lang::It), "2,5");
        assert_eq!(decimal(2.0, 2, Lang::En), "2");
        assert_eq!(decimal(0.0125, 4, Lang::It), "0,0125");
        assert_eq!(decimal(f64::NAN, 2, Lang::It), "0");
    }

    #[test]
    fn period_and_agent_hits_request_filters() {
        let mut p = StatsPanel::default();
        assert!(p.set(Some(sample())));
        assert_eq!(p.hit(StatsHit::Period(Period::Days7)), vec![PromptOut::Stats(StatsAction::SetPeriod(Period::Days7))]);
        assert_eq!(p.hit(StatsHit::Agent(0)), vec![PromptOut::Stats(StatsAction::SetAgent(None))]);
        assert_eq!(p.hit(StatsHit::Agent(1)), vec![PromptOut::Stats(StatsAction::SetAgent(Some("claude".into())))]);
        assert_eq!(p.hit(StatsHit::Close), vec![PromptOut::Stats(StatsAction::Close)]);
        assert!(!p.is_open());
    }

    #[test]
    fn toggle_opens_then_closes() {
        let mut p = StatsPanel::default();
        assert_eq!(p.hit(StatsHit::Toggle), vec![PromptOut::Stats(StatsAction::Open)]);
        p.set(Some(sample()));
        assert_eq!(p.hit(StatsHit::Toggle), vec![PromptOut::Stats(StatsAction::Close)]);
        assert!(!p.is_open());
    }
}
