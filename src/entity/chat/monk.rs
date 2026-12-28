//! SmallMonk nella conversazione (#270): stato puro del riquadro aperto dal monaco nel campo.
//!
//! Il riquadro si apre e si chiude dal monaco; tiene il riepilogo della pulizia con le sue scelte,
//! le note dell'analisi e la stima del costo, più lo scorrimento dell'area che li mostra. Chiuderlo o
//! inviare un messaggio svuota il contenuto; il testo del campo non sta qui.
//!
//! I segni sul testo del campo ([`TextMark`]) sono intervalli in unità UTF-16 del testo: seguono
//! le modifiche con [`remap_marks`], che li sposta quando il testo cambia prima o dopo e toglie
//! quelli che la modifica attraversa.

use crate::entity::i18n::lang;
use crate::entity::prompt::choice::Report;
use std::ops::Range;

/// Tasto della riga in cima al riquadro.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MonkAction {
    Clean,
    Analyze,
}

impl MonkAction {
    /// I tasti nell'ordine in cui compaiono.
    pub const ALL: [Self; 2] = [Self::Clean, Self::Analyze];
}

/// Che cosa si preme in una nota dell'analisi della prosa (#275).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoteAct {
    /// Porta il testo alla frase citata in questa posizione.
    Go(usize),
    /// Il pulsante della correzione.
    Fix,
    /// Apre il file di istruzioni alla riga della regola.
    Open,
    Ignore,
}

/// Che cosa si preme in una scelta di «Pulisci».
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChoiceAct {
    /// Il candidato in questa posizione.
    Pick(usize),
    /// «Lascia com'è».
    Leave,
}

/// Una scelta di «Pulisci» com'è scritta nel riquadro.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MonkChoice {
    /// Posizione fra le scelte della pulizia.
    pub id: usize,
    pub title: String,
    /// Percorsi dei candidati, con la riga per le definizioni.
    pub places: Vec<String>,
    /// Che cosa manca nell'elenco.
    pub more: Option<String>,
}

/// Peso di una nota: sceglie il colore del titolo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoteTone {
    Decide,
    Advice,
    Info,
}

/// Una nota dell'analisi della prosa com'è scritta nel riquadro.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MonkNote {
    pub title: String,
    pub tone: NoteTone,
    /// Frasi del campo di cui parla, nell'ordine del testo.
    pub quotes: Vec<String>,
    pub message: String,
    /// Scritta del pulsante che sistema il testo.
    pub fix: Option<String>,
    /// Riga di un file di istruzioni, `CLAUDE.md:12`.
    pub link: Option<String>,
}

/// Stile di un segno sul testo del campo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarkStyle {
    /// Onda sotto il tratto (ortografia).
    Wave,
    /// Riga piena sotto il tratto (richiesta da decidere, contrasto certo).
    Line,
    /// Puntini sotto il tratto (consiglio).
    Dots,
    /// Contorno attorno al tratto (nota aperta).
    Outline,
}

/// Un segno sul testo del campo, in unità UTF-16 (le stesse del layout DirectWrite), fine esclusa.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextMark {
    pub start: u32,
    pub end: u32,
    pub style: MarkStyle,
    /// Colore 0xRRGGBB; `None` = quello del tema per lo stile.
    pub color: Option<u32>,
}

impl TextMark {
    pub fn new(start: u32, end: u32, style: MarkStyle) -> Self {
        Self { start, end, style, color: None }
    }

    pub fn with_color(start: u32, end: u32, style: MarkStyle, color: u32) -> Self {
        Self { start, end, style, color: Some(color) }
    }
}

/// Stato del riquadro SmallMonk: aperto o chiuso, contenuto dell'area e scorrimento.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Monk {
    open: bool,
    summary: Vec<String>,
    /// Passo di annulla con cui «Pulisci» ha scritto il testo descritto dal riepilogo.
    clean_step: Option<u64>,
    /// La pulizia descritta dal riepilogo.
    report: Option<Report>,
    /// Le sue scelte aperte.
    choices: Vec<MonkChoice>,
    status: Option<String>,
    notes: Vec<MonkNote>,
    cost: Option<String>,
    scroll: f32,
}

impl Monk {
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Apre il riquadro. Chiuderlo svuota il contenuto, quindi di solito si riapre vuoto.
    pub fn open(&mut self) {
        self.open = true;
        self.scroll = 0.0;
    }

    /// Chiude il riquadro, togliendo riepilogo, note e stima del costo. `true` se era aperto.
    pub fn close(&mut self) -> bool {
        let was = self.open;
        self.open = false;
        self.clear();
        was
    }

    /// Apre o chiude; restituisce se adesso è aperto.
    pub fn toggle(&mut self) -> bool {
        if self.open {
            self.close();
            false
        } else {
            self.open();
            true
        }
    }

    /// Svuota il contenuto dell'area e riporta lo scorrimento in cima.
    pub fn clear(&mut self) {
        self.drop_cleaned();
        self.status = None;
        self.notes.clear();
        self.cost = None;
        self.scroll = 0.0;
    }

    /// Riepilogo della pulizia: una riga per voce.
    pub fn summary(&self) -> &[String] {
        &self.summary
    }

    /// Un avviso al posto del riepilogo: le scelte di prima spariscono.
    pub fn set_summary(&mut self, lines: Vec<String>) {
        self.summary = lines;
        self.report = None;
        self.choices.clear();
    }

    /// Il passo di annulla dell'ultima pulizia, finché il riepilogo vi si riferisce.
    pub fn clean_step(&self) -> Option<u64> {
        self.clean_step
    }

    /// Esito di una pulizia applicata; `step` è il passo di annulla che ha scritto il testo.
    pub fn set_cleaned(&mut self, report: Report, step: Option<u64>) {
        self.report = Some(report);
        self.clean_step = step;
        self.show_report();
        // Le scelte stanno in cima.
        self.scroll = 0.0;
    }

    pub fn report(&self) -> Option<&Report> {
        self.report.as_ref()
    }

    /// Scelte aperte della pulizia, sotto il riepilogo.
    pub fn choices(&self) -> &[MonkChoice] {
        &self.choices
    }

    /// Il campo contiene `text`: le scelte e il riepilogo lo seguono. Vedi [`Report::follow`].
    pub fn follow_text(&mut self, text: &str, loose: impl FnOnce() -> Vec<Range<usize>>, has_step: impl Fn(u64) -> bool) -> bool {
        let changed = self.report.as_mut().is_some_and(|r| r.follow(text, loose, has_step));
        if changed {
            self.show_report();
        }
        changed
    }

    /// Cambia l'esito della pulizia (una scelta fatta o lasciata) e ciò che se ne legge.
    pub fn edit_report(&mut self, edit: impl FnOnce(&mut Report)) {
        if let Some(r) = &mut self.report {
            edit(r);
            self.show_report();
        }
    }

    fn show_report(&mut self) {
        let Some(r) = &self.report else { return };
        let l = lang();
        self.summary = r.summary(l);
        let open = r.choices().iter().enumerate().filter(|(_, c)| c.is_open());
        self.choices = open
            .map(|(id, c)| MonkChoice { id, title: c.title(l), places: c.places().iter().map(|p| p.label()).collect(), more: c.more(l) })
            .collect();
    }

    /// La pulizia è stata annullata: il riepilogo non descrive più il testo e non c'è niente da
    /// scegliere.
    pub fn drop_cleaned(&mut self) {
        self.set_summary(Vec::new());
        self.clean_step = None;
    }

    /// A che punto è l'analisi della prosa («SmallMonk sta leggendo…»), sopra le sue note.
    pub fn status(&self) -> Option<&str> {
        self.status.as_deref()
    }

    pub fn set_status(&mut self, status: Option<String>) {
        self.status = status;
    }

    /// Note dell'analisi della prosa.
    pub fn notes(&self) -> &[MonkNote] {
        &self.notes
    }

    pub fn set_notes(&mut self, notes: Vec<MonkNote>) {
        self.notes = notes;
    }

    /// Stima del costo del messaggio, se c'è.
    pub fn cost(&self) -> Option<&str> {
        self.cost.as_deref()
    }

    pub fn set_cost(&mut self, cost: Option<String>) {
        self.cost = cost;
    }

    pub fn scroll(&self) -> f32 {
        self.scroll
    }

    /// Scorre di `delta` DIP dentro il massimo; `true` se lo scorrimento è cambiato.
    pub fn scroll_by(&mut self, delta: f32, max: f32) -> bool {
        let max = max.max(0.0);
        let next = (self.scroll + delta).clamp(0.0, max);
        let changed = (next - self.scroll).abs() > f32::EPSILON;
        self.scroll = next;
        changed
    }

    /// Riporta lo scorrimento dentro il massimo quando l'area cambia misura.
    pub fn clamp_scroll(&mut self, max: f32) {
        self.scroll = self.scroll.clamp(0.0, max.max(0.0));
    }

    pub fn reset_scroll(&mut self) {
        self.scroll = 0.0;
    }
}

/// Sposta i segni sulle modifiche da `old` a `new` (testo del campo, unità UTF-16).
///
/// I segni prima della modifica restano, quelli dopo si spostano della differenza di lunghezza,
/// quelli attraversati dalla modifica spariscono. Un'inserimento subito prima di un segno lo
/// sposta, subito dopo non lo tocca; un'inserimento dentro lo fa sparire.
pub fn remap_marks(marks: &mut Vec<TextMark>, old: &str, new: &str) {
    let old_len = old.encode_utf16().count() as u32;
    let new_len = new.encode_utf16().count() as u32;
    // Prefisso e suffisso comuni, misurati in caratteri per non spezzare le coppie surrogate.
    let mut pre = 0u32;
    let (mut ob, mut nb) = (0usize, 0usize);
    let mut oc = old.char_indices();
    let mut nc = new.char_indices();
    loop {
        match (oc.next(), nc.next()) {
            (Some((i, a)), Some((j, b))) if a == b => {
                pre += a.len_utf16() as u32;
                ob = i + a.len_utf8();
                nb = j + b.len_utf8();
            }
            _ => break,
        }
    }
    let mut suf = 0u32;
    let mut or = old[ob..].chars().rev();
    let mut nr = new[nb..].chars().rev();
    loop {
        match (or.next(), nr.next()) {
            (Some(a), Some(b)) if a == b => suf += a.len_utf16() as u32,
            _ => break,
        }
    }
    let old_end = old_len - suf;
    let new_end = new_len - suf;
    let delta = new_end as i64 - old_end as i64;
    let mut kept = Vec::with_capacity(marks.len());
    for m in marks.drain(..) {
        let (s, e) = (m.start, m.end);
        let moved: Option<(i64, i64)> = if e <= pre {
            Some((s as i64, e as i64))
        } else if s >= old_end {
            // Un'inserimento proprio all'inizio del segno lo sposta, senza allargarlo.
            Some((s as i64 + delta, e as i64 + delta))
        } else {
            // La modifica attraversa il segno: sparisce.
            None
        };
        let Some((s, e)) = moved else { continue };
        if s < 0 || e > new_len as i64 || s >= e {
            continue;
        }
        kept.push(TextMark { start: s as u32, end: e as u32, ..m });
    }
    *marks = kept;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Non c'è niente nell'area: né riepilogo, né stato, né note, né costo.
    fn empty(m: &Monk) -> bool {
        m.summary.is_empty() && m.status.is_none() && m.notes.is_empty() && m.cost.is_none()
    }

    fn note() -> MonkNote {
        MonkNote {
            title: "Richieste in contrasto".into(),
            tone: NoteTone::Decide,
            quotes: vec!["Non aggiungere dipendenze".into(), "Installa zod".into()],
            message: "il motivo".into(),
            fix: None,
            link: None,
        }
    }

    #[test]
    fn riquadro_si_apre_e_si_chiude_svuotando() {
        let mut m = Monk::default();
        assert!(!m.is_open() && empty(&m));
        assert!(m.toggle());
        assert!(m.is_open());
        m.set_summary(vec!["log compattato −1.200 token".into()]);
        m.set_notes(vec![note()]);
        m.set_status(Some("SmallMonk sta leggendo…".into()));
        m.set_cost(Some("1.200 token ≈ 0,01 $".into()));
        assert!(!empty(&m));
        assert_eq!((m.summary().len(), m.notes().len(), m.cost()), (1, 1, Some("1.200 token ≈ 0,01 $")));
        assert!(!m.toggle());
        assert!(!m.is_open());
        assert!(empty(&m));
        assert_eq!((m.summary(), m.notes(), m.cost(), m.scroll()), (&[][..], &[][..], None, 0.0));
        assert_eq!(m.status(), None);
        assert!(!m.close(), "già chiuso");
    }

    #[test]
    fn apertura_dopo_contenuto_riparte_vuoto() {
        let mut m = Monk::default();
        m.open();
        assert!(m.is_open() && empty(&m));
        m.set_summary(vec!["nota".into()]);
        assert!(m.close());
        m.open();
        assert!(empty(&m), "dopo la chiusura si riapre vuoto");
    }

    #[test]
    fn scorrimento_limitato_al_massimo() {
        let mut m = Monk::default();
        assert!(m.scroll_by(10.0, 50.0));
        assert_eq!(m.scroll(), 10.0);
        assert!(m.scroll_by(100.0, 30.0));
        assert_eq!(m.scroll(), 30.0);
        assert!(!m.scroll_by(10.0, 30.0), "già al fondo");
        assert!(m.scroll_by(-100.0, 30.0));
        assert_eq!(m.scroll(), 0.0);
        m.scroll_by(25.0, 50.0);
        m.clamp_scroll(10.0);
        assert_eq!(m.scroll(), 10.0);
        m.reset_scroll();
        assert_eq!(m.scroll(), 0.0);
    }

    fn marks() -> Vec<TextMark> {
        vec![
            TextMark::new(0, 4, MarkStyle::Wave),
            TextMark::new(6, 10, MarkStyle::Line),
            TextMark::new(12, 16, MarkStyle::Dots),
        ]
    }

    #[test]
    fn i_segni_seguono_le_modifiche_prima_e_dopo() {
        let old = "ciao bellezza fine";
        // Inserimento all'inizio: tutti si spostano.
        let mut m = marks();
        remap_marks(&mut m, old, &format!("X{old}"));
        assert_eq!(m.iter().map(|x| (x.start, x.end)).collect::<Vec<_>>(), [(1, 5), (7, 11), (13, 17)]);
        // Cancellazione prima di un segno: quello si sposta a sinistra; quello dentro sparisce.
        let mut m = marks();
        remap_marks(&mut m, old, &old.replacen("belle", "", 1));
        assert_eq!(m.iter().map(|x| (x.start, x.end)).collect::<Vec<_>>(), [(0, 4), (7, 11)]);
        // Testo cambiato dentro un segno: il segno sparisce, gli altri restano.
        let mut m = marks();
        remap_marks(&mut m, old, "ciao bELLEzza fine");
        assert_eq!(m.iter().map(|x| (x.start, x.end)).collect::<Vec<_>>(), [(0, 4), (12, 16)]);
        // Inserimento dentro un segno: sparisce; gli altri seguono.
        let mut m = marks();
        remap_marks(&mut m, old, &format!("{}x{}", &old[..8], &old[8..]));
        assert_eq!(m.iter().map(|x| (x.start, x.end)).collect::<Vec<_>>(), [(0, 4), (13, 17)]);
        // Inserimento esattamente all'inizio di un segno: lo sposta senza allargarlo.
        let mut m = vec![TextMark::new(12, 16, MarkStyle::Outline)];
        let mut with = old.to_string();
        with.insert(12, 'X');
        remap_marks(&mut m, old, &with);
        assert_eq!((m[0].start, m[0].end), (13, 17));
        // Inserimento alla fine del segno: resta com'era.
        let mut m = vec![TextMark::new(12, 16, MarkStyle::Outline)];
        let mut with = old.to_string();
        with.insert(16, 'X');
        remap_marks(&mut m, old, &with);
        assert_eq!((m[0].start, m[0].end), (12, 16));
        // Niente modifiche: stesse posizioni.
        let mut m = marks();
        remap_marks(&mut m, old, old);
        assert_eq!(m, marks());
    }
}
