//! Tag del materiale incollato: ogni blocco sta nel tag del suo tipo, con gli attributi della
//! provenienza quando è nota.

/// Tipo di blocco, per scegliere il tag del materiale e per distinguere la prosa.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Prose,
    Code,
    Log,
    StackTrace,
    Json,
    Grid,
    Diff,
    /// Errore del browser di debug (provenienza nota).
    Error,
}

impl Kind {
    /// I tipi di materiale, quelli con un tag.
    pub const MATERIAL: [Kind; 7] =
        [Kind::Code, Kind::Log, Kind::StackTrace, Kind::Json, Kind::Grid, Kind::Diff, Kind::Error];

    /// Nome del tag del materiale; `None` per la prosa, che non va racchiusa.
    pub fn tag(self) -> Option<&'static str> {
        match self {
            Kind::Prose => None,
            Kind::Code => Some("codice"),
            Kind::Log => Some("log"),
            Kind::StackTrace => Some("stack"),
            Kind::Json => Some("json"),
            Kind::Grid => Some("griglia"),
            Kind::Diff => Some("diff"),
            Kind::Error => Some("errore"),
        }
    }
}

/// Provenienza del materiale, se nota: comando e codice di uscita del pane, oppure l'origine
/// della copia (pane, editor, griglia SQL, risposta `.http`, browser).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Provenance {
    pub command: Option<String>,
    pub exit_code: Option<i32>,
    pub origin: Option<String>,
    /// Altri attributi della copia (connessione, query, richiesta, stato, pagina).
    pub extra: Vec<(&'static str, String)>,
}

impl Provenance {
    /// Una provenienza senza attributi noti si comporta come assente: il tag resta senza
    /// attributi.
    pub fn is_empty(&self) -> bool {
        self.command.is_none() && self.exit_code.is_none() && self.origin.is_none() && self.extra.is_empty()
    }
}

/// Il materiale nel suo tag, con gli attributi della provenienza.
pub fn tagged(kind: Kind, text: &str, provenance: Option<&Provenance>) -> String {
    let content = trim_newlines(text);
    let tag = kind.tag().unwrap_or("log");
    let attrs = render_attributes(provenance);
    format!("<{tag}{attrs}>\n{content}\n</{tag}>")
}

fn trim_newlines(text: &str) -> &str {
    text.trim_matches(|c| c == '\n' || c == '\r')
}

fn render_attributes(provenance: Option<&Provenance>) -> String {
    let Some(prov) = provenance else {
        return String::new();
    };
    if prov.is_empty() {
        return String::new();
    }
    let mut out = String::new();
    if let Some(command) = &prov.command {
        out.push_str(" comando=\"");
        out.push_str(&escape_attribute(command));
        out.push('"');
    }
    if let Some(exit_code) = prov.exit_code {
        out.push_str(" uscita=\"");
        out.push_str(&exit_code.to_string());
        out.push('"');
    }
    if let Some(origin) = &prov.origin {
        out.push_str(" origine=\"");
        out.push_str(&escape_attribute(origin));
        out.push('"');
    }
    for (name, value) in &prov.extra {
        out.push_str(&format!(" {name}=\"{}\"", escape_attribute(value)));
    }
    out
}

fn escape_attribute(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\n' => out.push(' '),
            '\r' => {}
            _ => out.push(ch),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_or_empty_provenance_gives_a_plain_tag() {
        assert_eq!(tagged(Kind::Log, "test result: FAILED\n", None), "<log>\ntest result: FAILED\n</log>");
        assert_eq!(tagged(Kind::Log, "riga", Some(&Provenance::default())), "<log>\nriga\n</log>");
    }

    #[test]
    fn every_kind_has_its_tag_and_the_attributes_are_escaped() {
        let from = Provenance {
            command: Some("echo \"ciao\" & <x>".into()),
            exit_code: Some(0),
            origin: Some("pane".into()),
            extra: vec![("pagina", "a\nb".into())],
        };
        assert_eq!(
            tagged(Kind::Code, "fn main() {}", Some(&from)),
            "<codice comando=\"echo &quot;ciao&quot; &amp; &lt;x&gt;\" uscita=\"0\" origine=\"pane\" pagina=\"a b\">\nfn main() {}\n</codice>"
        );
        for (kind, tag) in Kind::MATERIAL.into_iter().zip(["codice", "log", "stack", "json", "griglia", "diff", "errore"]) {
            assert_eq!(tagged(kind, "x", None), format!("<{tag}>\nx\n</{tag}>"));
        }
    }
}
