//! Pannello della coda delle indicizzazioni, aperto con un click sull'indicatore della barra di
//! stato: il lavoro in corso (barra, file fatti, tempo stimato), quelli in coda nell'ordine in
//! cui partiranno, gli indici pronti e quelli non disponibili. Sta sopra la barra di stato,
//! allineato a destra all'indicatore; ⏸/▶ mette in pausa o riprende tutto, ✕, Esc o un click
//! fuori lo chiudono, un click su una riga attiva quel workspace.
//!
//! Qui solo layout, hit-test e disegno; i dati li prepara `control/app/index_queue_glue.rs`.

use crate::boundary::platform::gfx::{Draw, hex};
use crate::entity::i18n::tr;
use crate::entity::layout::Rect;
use crate::entity::theme::Theme;

const PANEL_W: f32 = 560.0;
const HEAD_H: f32 = 36.0;
const SEC_H: f32 = 24.0;
const LINE_H: f32 = 24.0;
const DETAIL_H: f32 = 18.0;
const FOOT_LINES: usize = 2;
const FOOT_H: f32 = 12.0 + FOOT_LINES as f32 * 18.0;
const PAD: f32 = 12.0;
const BTN_W: f32 = 26.0;
const BAR_W: f32 = 110.0;
const PCT_W: f32 = 42.0;
/// Spazio libero da lasciare sopra il pannello (barra delle tab).
const TOP_MIN: f32 = 36.0;

/// Sezione di una riga (le righe arrivano già ordinate per sezione).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Running,
    Queued,
    Ready,
    Failed,
}

impl Section {
    fn title(self) -> &'static str {
        match self {
            Section::Running => "IN CORSO",
            Section::Queued => "IN CODA",
            Section::Ready => "PRONTI",
            Section::Failed => "NON DISPONIBILI",
        }
    }
}

/// Una riga del pannello: un workspace.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub section: Section,
    /// A sinistra: «▶», il numero in coda, «✓», «✗».
    pub mark: String,
    pub name: String,
    /// È il workspace attivo («● attivo»).
    pub active: bool,
    /// Avanzamento della costruzione (barra), se si conosce.
    pub frac: Option<f32>,
    /// A destra sulla prima riga: percentuale, «242 file · 3 da aggiornare», motivo dell'errore.
    pub right: String,
    /// Seconda riga, più piccola (vuota = nessuna).
    pub detail: String,
}

/// Cosa mostrare.
#[derive(Clone, Debug, PartialEq)]
pub struct View {
    pub rows: Vec<Row>,
    pub paused: bool,
    /// Bordo destro del pannello (quello dell'indicatore, o della finestra).
    pub right: f32,
    /// Riga sotto il mouse.
    pub hover: Option<usize>,
}

/// Geometria del pannello: riquadro, pulsanti e righe (in coordinate della finestra).
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    pub rect: Rect,
    pub pause: Rect,
    pub close: Rect,
    /// Titoli delle sezioni: (sezione, y).
    pub heads: Vec<(Section, f32)>,
    /// Una per riga di `View::rows`; `None` se non ci sta (pannello più alto della finestra).
    pub rows: Vec<Option<Rect>>,
    /// Inizio del piede (riga di separazione).
    pub foot_y: f32,
}

/// Esito di un click.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Click {
    /// Dentro il pannello, niente da fare.
    None,
    /// Fuori o sulla ✕.
    Close,
    Pause,
    /// Click sulla riga `i`.
    Row(usize),
}

fn row_h(r: &Row) -> f32 {
    if r.detail.is_empty() { LINE_H } else { LINE_H + DETAIL_H }
}

/// Calcola la geometria per una finestra `client_w`×`client_h` con la barra di stato alta
/// `status_h`.
pub fn layout(v: &View, client_w: f32, client_h: f32, status_h: f32) -> Layout {
    let mut body = 0.0;
    let mut last: Option<Section> = None;
    for r in &v.rows {
        if last != Some(r.section) {
            body += SEC_H;
            last = Some(r.section);
        }
        body += row_h(r);
    }
    let bottom = client_h - status_h - 4.0;
    let want = HEAD_H + body + 6.0 + FOOT_H;
    let h = want.min((bottom - TOP_MIN).max(HEAD_H + FOOT_H));
    let w = PANEL_W.min(client_w - 16.0).max(0.0);
    let x = (v.right.min(client_w - 8.0) - w).max(8.0);
    let rect = Rect::new(x, bottom - h, w, h);
    let close = Rect::new(rect.x + rect.w - BTN_W - 6.0, rect.y + 4.0, BTN_W, HEAD_H - 8.0);
    let pause = Rect::new(close.x - BTN_W - 2.0, close.y, BTN_W, close.h);
    let foot_y = rect.y + rect.h - FOOT_H;
    let mut heads = Vec::new();
    let mut rows = Vec::with_capacity(v.rows.len());
    let mut y = rect.y + HEAD_H;
    let mut last: Option<Section> = None;
    for r in &v.rows {
        if last != Some(r.section) {
            if y + SEC_H <= foot_y {
                heads.push((r.section, y));
            }
            y += SEC_H;
            last = Some(r.section);
        }
        let rh = row_h(r);
        rows.push((y + rh <= foot_y).then(|| Rect::new(rect.x + 4.0, y, rect.w - 8.0, rh)));
        y += rh;
    }
    Layout { rect, pause, close, heads, rows, foot_y }
}

/// Click nel punto (`x`, `y`).
pub fn click(l: &Layout, x: f32, y: f32) -> Click {
    if !l.rect.contains(x, y) || l.close.contains(x, y) {
        return Click::Close;
    }
    if l.pause.contains(x, y) {
        return Click::Pause;
    }
    match row_at(l, x, y) {
        Some(i) => Click::Row(i),
        None => Click::None,
    }
}

/// Riga sotto il punto.
pub fn row_at(l: &Layout, x: f32, y: f32) -> Option<usize> {
    l.rows.iter().position(|r| r.is_some_and(|r| r.contains(x, y)))
}

/// Il punto è su qualcosa di cliccabile (pulsanti o righe)?
pub fn clickable(l: &Layout, x: f32, y: f32) -> bool {
    l.close.contains(x, y) || l.pause.contains(x, y) || row_at(l, x, y).is_some()
}

/// Disegna il pannello sopra il velo della finestra `client` (larghezza, altezza).
pub fn draw(d: &mut Draw, t: &Theme, v: &View, l: &Layout, client: (f32, f32)) {
    let r = l.rect;
    // Modale: velo, raggio 8, `raised` con bordo `borderStrong`, ombra delle modali (#101).
    super::widgets::modal(d, t, r, client);
    d.push_clip(r.x, r.y, r.w, r.h);
    let rr = d.r;
    let measure = |s: &str| rr.ui_text_width(s);
    // Intestazione: titolo, pausa/ripresa, chiudi.
    d.ui_text(tr("Indicizzazione"), r.x + PAD, r.y + 8.0, r.w - 2.0 * PAD - 2.0 * BTN_W, 22.0, hex(t.fg));
    let p = l.pause;
    {
        use crate::entity::style::glyph::{PAUSE, PLAY, Size};
        super::widgets::icon(d, if v.paused { PLAY } else { PAUSE }, p, Size::Header, hex(t.fg));
    }
    super::widgets::close_button(d, t, l.close, false);
    super::widgets::rule(d, t, r.x + PAD, r.y + HEAD_H - 4.0, r.w - 2.0 * PAD, 1.0);

    d.push_clip(r.x, r.y + HEAD_H - 3.0, r.w, (l.foot_y - r.y - HEAD_H + 3.0).max(0.0));
    for (s, y) in &l.heads {
        d.ui_text(tr(s.title()), r.x + PAD, *y + 3.0, r.w - 2.0 * PAD, SEC_H, hex(crate::entity::style::secondary(t)));
    }
    for (i, (row, rect)) in v.rows.iter().zip(&l.rows).enumerate() {
        let Some(b) = rect else { continue };
        if v.hover == Some(i) {
            d.fill_round(b.x, b.y, b.w, b.h, crate::entity::style::RADIUS_CONTROL, hex(super::widgets::tones(t).hover_raised));
        }
        let failed = row.section == Section::Failed;
        let mark_c = match row.section {
            Section::Running => t.accent,
            Section::Ready => t.ok,
            Section::Failed => t.err,
            Section::Queued => t.muted,
        };
        let x0 = r.x + PAD;
        use crate::entity::style::glyph;
        let mark_code = match row.mark.as_str() {
            "▶" => Some(glyph::PLAY),
            "✓" => Some(glyph::CHECK_MARK),
            "✗" => Some(glyph::ERROR),
            _ => None,
        };
        if let Some(code) = mark_code {
            super::widgets::icon(d, code, Rect::new(x0, b.y + 2.0, 16.0, LINE_H), glyph::Size::Header, hex(mark_c));
        } else {
            d.ui_text(&row.mark, x0, b.y + 2.0, 18.0, LINE_H, hex(mark_c));
        }
        // A destra: barra con percentuale, o testo.
        let mut end = b.x + b.w - PAD + 4.0;
        if let Some(frac) = row.frac {
            let pct_x = end - PCT_W;
            d.ui_text(&row.right, pct_x + 4.0, b.y + 2.0, PCT_W - 4.0, LINE_H, hex(crate::entity::style::secondary(t)));
            let (bx, by) = (pct_x - BAR_W, b.y + LINE_H / 2.0 - 3.0);
            d.fill(bx, by, BAR_W, 6.0, hex(t.surface));
            d.fill(bx, by, BAR_W * frac.clamp(0.0, 1.0), 6.0, hex(if v.paused { t.muted } else { t.accent }));
            end = bx - 10.0;
        } else if !row.right.is_empty() {
            let max = ((b.w - 2.0 * PAD) * 0.6).max(0.0);
            let txt = crate::control::workspace::fit_text(&row.right, max, measure);
            let tw = measure(&txt);
            d.ui_text(&txt, end - tw - 4.0, b.y + 2.0, tw + 4.0, LINE_H, hex(if failed { t.err } else { crate::entity::style::secondary(t) }));
            end -= tw + 14.0;
        }
        // Nome ed eventuale pallino «attivo».
        let name_x = x0 + 22.0;
        let tag = if row.active { tr("attivo") } else { "" };
        let tag_w = if tag.is_empty() { 0.0 } else { 10.0 + measure(tag) + 12.0 };
        let name_w = (end - name_x - tag_w).max(0.0);
        let name = crate::control::workspace::fit_text(&row.name, name_w, measure);
        d.ui_text(&name, name_x, b.y + 2.0, name_w, LINE_H, hex(t.fg));
        if !tag.is_empty() {
            let tx = name_x + measure(&name) + 12.0;
            d.ellipse(tx + 3.0, b.y + 2.0 + LINE_H / 2.0, 3.0, 3.0, hex(t.accent), None);
            d.ui_text(tag, tx + 10.0, b.y + 2.0, tag_w - 10.0, LINE_H, hex(t.accent));
        }
        if !row.detail.is_empty() {
            let dw = (b.x + b.w - PAD - name_x).max(0.0);
            let detail = crate::control::workspace::fit_text(&row.detail, dw, measure);
            d.ui_text(&detail, name_x + 8.0, b.y + LINE_H - 2.0, dw, DETAIL_H, hex(crate::entity::style::secondary(t)));
        }
    }
    d.pop_clip();

    // Piede: la frase sulle ricerche.
    super::widgets::rule(d, t, r.x + PAD, l.foot_y, r.w - 2.0 * PAD, 1.0);
    let note = tr("Le ricerche funzionano in tutti i workspace: dove l'indice non è pronto leggono i file uno per uno (complete, ma più lente).");
    let lines = super::subagent_panel::wrap(note, r.w - 2.0 * PAD, FOOT_LINES, measure);
    let mut y = l.foot_y + 6.0;
    for line in &lines {
        d.ui_text(line, r.x + PAD, y, r.w - 2.0 * PAD, 18.0, hex(crate::entity::style::secondary(t)));
        y += 18.0;
    }
    d.pop_clip();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(section: Section, detail: &str) -> Row {
        Row { section, mark: "1".into(), name: "w".into(), active: false, frac: None, right: String::new(), detail: detail.into() }
    }

    fn view(rows: Vec<Row>) -> View {
        View { rows, paused: false, right: 900.0, hover: None }
    }

    #[test]
    fn layout_sopra_la_barra_di_stato() {
        let v = view(vec![row(Section::Running, "3 / 9 file"), row(Section::Queued, ""), row(Section::Queued, "x"), row(Section::Ready, "")]);
        let l = layout(&v, 1000.0, 800.0, 22.0);
        // Allineato a destra all'indicatore, poggiato sulla barra di stato.
        assert_eq!(l.rect.x + l.rect.w, 900.0);
        assert_eq!(l.rect.y + l.rect.h, 800.0 - 22.0 - 4.0);
        // Tre sezioni, quattro righe tutte visibili, una sotto l'altra.
        assert_eq!(l.heads.iter().map(|h| h.0).collect::<Vec<_>>(), vec![Section::Running, Section::Queued, Section::Ready]);
        let rows: Vec<Rect> = l.rows.iter().map(|r| r.unwrap()).collect();
        assert_eq!(rows[0].h, LINE_H + DETAIL_H);
        assert_eq!(rows[1].h, LINE_H);
        assert_eq!(rows[2].y, rows[1].y + rows[1].h);
        assert!(rows[3].y > rows[2].y + rows[2].h, "titolo PRONTI in mezzo");
        assert!(rows[3].y + rows[3].h <= l.foot_y);
        // Pulsanti in alto a destra.
        assert!(l.close.x > l.pause.x && l.close.y < l.rect.y + HEAD_H);
    }

    #[test]
    fn hit_test() {
        let v = view(vec![row(Section::Running, "d"), row(Section::Ready, "")]);
        let l = layout(&v, 1000.0, 800.0, 22.0);
        let r1 = l.rows[1].unwrap();
        assert_eq!(click(&l, r1.x + 30.0, r1.y + 5.0), Click::Row(1));
        assert_eq!(click(&l, l.pause.x + 3.0, l.pause.y + 3.0), Click::Pause);
        assert_eq!(click(&l, l.close.x + 3.0, l.close.y + 3.0), Click::Close);
        assert_eq!(click(&l, 5.0, 5.0), Click::Close);
        // Nel piede: dentro, niente.
        assert_eq!(click(&l, l.rect.x + 30.0, l.foot_y + 10.0), Click::None);
        assert!(clickable(&l, r1.x + 30.0, r1.y + 5.0) && !clickable(&l, l.rect.x + 30.0, l.foot_y + 10.0));
    }

    #[test]
    fn finestra_bassa_nasconde_le_righe_in_piu() {
        let v = view((0..30).map(|_| row(Section::Queued, "x")).collect());
        let l = layout(&v, 400.0, 300.0, 22.0);
        assert!(l.rect.y >= TOP_MIN - 0.5 && l.rect.x >= 8.0 && l.rect.x + l.rect.w <= 392.0);
        assert!(l.rows[0].is_some() && l.rows[29].is_none());
        assert!(l.rows.iter().flatten().all(|r| r.y + r.h <= l.foot_y));
    }
}
