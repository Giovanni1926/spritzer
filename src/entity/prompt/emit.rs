//! Emissione del testo «Dopo» della finestra del prompt.
//!
//! L'emissione è una funzione pura e deterministica: riceve i blocchi del testo, le
//! trasformazioni applicate al materiale e i riferimenti risolti, e restituisce il testo che
//! partirà. Il materiale (tutto ciò che non è prosa) va in cima, racchiuso in un tag con gli
//! attributi della provenienza quando è nota; la prosa resta la tua parola per parola e viene
//! spostata dopo il materiale; i riferimenti vanno in coda. La prosa non viene mai riscritta:
//! eventuali correzioni restano note nel «Prima» e una trasformazione che punta a un blocco di
//! prosa viene ignorata.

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

/// Un blocco del testo di partenza: la sua prosa, oppure il materiale con il tipo e la
/// provenienza.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    pub kind: Kind,
    pub text: String,
    pub provenance: Option<Provenance>,
}

impl Block {
    pub fn prose(text: impl Into<String>) -> Self {
        Block {
            kind: Kind::Prose,
            text: text.into(),
            provenance: None,
        }
    }

    pub fn material(kind: Kind, text: impl Into<String>, provenance: Option<Provenance>) -> Self {
        Block {
            kind,
            text: text.into(),
            provenance,
        }
    }
}

/// Una trasformazione applicata a un blocco: `block` è l'indice del blocco in [`Block`] e
/// `text` è il suo testo dopo la trasformazione. Se più trasformazioni puntano allo stesso
/// blocco vince l'ultima nell'ordine dato. Le trasformazioni che puntano a un blocco di prosa o
/// a un indice inesistente vengono ignorate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Transformation {
    pub block: usize,
    pub text: String,
}

/// Un riferimento risolto da mettere in coda al «Dopo». Con `quoted` falso il termine va fra
/// backtick (un simbolo, un file); con `quoted` vero va fra virgolette (un'espressione della
/// prosa).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reference {
    pub term: String,
    pub target: String,
    pub quoted: bool,
}

impl Reference {
    pub fn code(term: impl Into<String>, target: impl Into<String>) -> Self {
        Reference {
            term: term.into(),
            target: target.into(),
            quoted: false,
        }
    }

    pub fn quote(term: impl Into<String>, target: impl Into<String>) -> Self {
        Reference {
            term: term.into(),
            target: target.into(),
            quoted: true,
        }
    }
}

/// Costruisce il testo «Dopo»: materiale fra tag con attributi di provenienza, prosa parola per
/// parola dopo il materiale, riferimenti in coda.
pub fn emit(
    blocks: &[Block],
    transformations: &[Transformation],
    references: &[Reference],
) -> String {
    emit_with_ranges(blocks, transformations, references).0
}

/// Come [`emit`], ma restituisce anche l'intervallo (byte) di ogni blocco nel testo emesso:
/// `ranges[i]` è il tratto del blocco `i`, `None` se il blocco non è stato emesso (prosa
/// vuota). Serve alla scheda «Dopo» per portare una riduzione al suo blocco (#207).
pub fn emit_with_ranges(
    blocks: &[Block],
    transformations: &[Transformation],
    references: &[Reference],
) -> (String, Vec<Option<std::ops::Range<usize>>>) {
    let mut material: Vec<(usize, String)> = Vec::new();
    let mut prose: Vec<(usize, String)> = Vec::new();
    let mut ranges: Vec<Option<std::ops::Range<usize>>> = vec![None; blocks.len()];

    for (index, block) in blocks.iter().enumerate() {
        if block.kind == Kind::Prose {
            let trimmed = trim_newlines(&block.text);
            if !trimmed.is_empty() {
                prose.push((index, trimmed.to_string()));
            }
            continue;
        }
        let text = transformations
            .iter()
            .rev()
            .find(|t| t.block == index)
            .map(|t| t.text.as_str())
            .unwrap_or(block.text.as_str());
        material.push((index, tagged(block.kind, text, block.provenance.as_ref())));
    }

    let mut out = String::new();
    let mut add_section = |items: Vec<(usize, String)>, out: &mut String| {
        for (k, (index, text)) in items.into_iter().enumerate() {
            if k > 0 {
                out.push_str("\n\n");
            }
            let start = out.len();
            out.push_str(&text);
            ranges[index] = Some(start..out.len());
        }
    };
    if !material.is_empty() {
        add_section(material, &mut out);
    }
    if !prose.is_empty() {
        if !out.is_empty() {
            out.push_str("\n\n");
        }
        add_section(prose, &mut out);
    }
    let references_line = render_references(references);
    if !references_line.is_empty() {
        if !out.is_empty() {
            out.push_str("\n\n");
        }
        out.push_str(&references_line);
    }
    (out, ranges)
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

fn render_references(references: &[Reference]) -> String {
    if references.is_empty() {
        return String::new();
    }
    let entries: Vec<String> = references
        .iter()
        .map(|reference| {
            let term = if reference.quoted {
                format!("\"{}\"", reference.term)
            } else {
                format!("`{}`", reference.term)
            };
            format!("{term} → {}", reference.target)
        })
        .collect();
    format!("Riferimenti: {}.", entries.join("; "))
}

#[cfg(test)]
mod tests {
    use super::*;

    const I04_DOPO: &str = include_str!("testdata/i04_dopo.txt");

    const REDUCED_LOG: &str = "[x38] test <NOME> ... ok\n\
test entity::sql::tests::split_plsql_units ... FAILED\n\
thread 'entity::sql::tests::split_plsql_units' panicked at src\\entity\\sql.rs:2014:9:\n\
assertion `left == right` failed\n  left: 3\n right: 2\n\
frame del workspace: 4 spritzer::entity::sql::tests::split_plsql_units (.\\src\\entity\\sql.rs:2014),\n\
5 la sua closure (.\\src\\entity\\sql.rs:1985); 6 frame di std e core omessi\n\
test result: FAILED. 38 passed; 1 failed; 0 ignored; 0 measured; 1202 filtered out";

    #[test]
    fn i04_emissione_dal_esempio() {
        let blocks = vec![
            Block::prose("il test di split non passa più dopo le modifiche di ieri, sistemalo"),
            Block::material(
                Kind::Log,
                "log originale",
                Some(Provenance {
                    command: Some("cargo test sql::".into()),
                    exit_code: Some(101),
                    origin: None,
                    extra: Vec::new(),
                }),
            ),
        ];
        let transformations = [Transformation {
            block: 1,
            text: REDUCED_LOG.into(),
        }];
        let references = [
            Reference::code("split", "src/entity/sql.rs:1446"),
            Reference::code("split_plsql_units", "src/entity/sql.rs:1985"),
            Reference::quote(
                "le modifiche di ieri",
                "i commit del giorno prima che toccano src/entity/sql.rs",
            ),
        ];
        let out = emit(&blocks, &transformations, &references);
        let expected = I04_DOPO.replace("\r\n", "\n");
        assert_eq!(out, expected);
        assert_eq!(out, emit(&blocks, &transformations, &references));
    }

    #[test]
    fn i04_log_da_fuori_senza_attributi() {
        let blocks = vec![
            Block::prose("sistemalo"),
            Block::material(Kind::Log, "test result: FAILED\n", None),
        ];
        let out = emit(&blocks, &[], &[]);
        assert_eq!(out, "<log>\ntest result: FAILED\n</log>\n\nsistemalo");
    }

    #[test]
    fn i04_provenienza_vuota_senza_attributi() {
        let blocks = vec![Block::material(
            Kind::Log,
            "riga",
            Some(Provenance::default()),
        )];
        assert_eq!(emit(&blocks, &[], &[]), "<log>\nriga\n</log>");
    }

    #[test]
    fn i04_due_log_e_una_frase_in_mezzo() {
        let blocks = vec![
            Block::material(Kind::Log, "primo", None),
            Block::prose("la frase in mezzo"),
            Block::material(Kind::Log, "secondo", None),
        ];
        let out = emit(&blocks, &[], &[]);
        assert_eq!(
            out,
            "<log>\nprimo\n</log>\n\n<log>\nsecondo\n</log>\n\nla frase in mezzo"
        );
    }

    #[test]
    fn i04_prosa_non_riscritta() {
        let blocks = vec![
            Block::prose("il tets di split"),
            Block::material(Kind::Log, "log", None),
        ];
        let transformations = [Transformation {
            block: 0,
            text: "il test di split".into(),
        }];
        let out = emit(&blocks, &transformations, &[]);
        assert!(out.contains("il tets di split"));
        assert!(!out.contains("il test di split"));
    }

    #[test]
    fn i04_trasformazioni_ultima_vince_e_fuori_indice_ignorate() {
        let blocks = vec![Block::material(Kind::Code, "originale", None)];
        let transformations = [
            Transformation {
                block: 0,
                text: "prima".into(),
            },
            Transformation {
                block: 0,
                text: "ultima".into(),
            },
            Transformation {
                block: 9,
                text: "fantasma".into(),
            },
        ];
        assert_eq!(
            emit(&blocks, &transformations, &[]),
            "<codice>\nultima\n</codice>"
        );
    }

    #[test]
    fn i04_attributi_e_tag_per_tipo() {
        let prov = Provenance {
            command: Some("echo \"ciao\" & <x>".into()),
            exit_code: Some(0),
            origin: Some("pane".into()),
            extra: Vec::new(),
        };
        let blocks = vec![
            Block::material(Kind::Code, "fn main() {}", Some(prov)),
            Block::material(Kind::StackTrace, "frame", None),
            Block::material(Kind::Json, "{}", None),
            Block::material(Kind::Grid, "a\tb", None),
            Block::material(Kind::Diff, "+a", None),
        ];
        let out = emit(&blocks, &[], &[]);
        assert!(out.starts_with(
            "<codice comando=\"echo &quot;ciao&quot; &amp; &lt;x&gt;\" uscita=\"0\" origine=\"pane\">\nfn main() {}\n</codice>"
        ));
        assert!(out.contains("<stack>\nframe\n</stack>"));
        assert!(out.contains("<json>\n{}\n</json>"));
        assert!(out.contains("<griglia>\na\tb\n</griglia>"));
        assert!(out.contains("<diff>\n+a\n</diff>"));
    }

    #[test]
    fn i04_vuoto() {
        assert_eq!(emit(&[], &[], &[]), "");
    }

    #[test]
    fn i04_riferimenti_senza_materiale_ne_prosa() {
        let references = [Reference::code("split", "src/entity/sql.rs:1446")];
        assert_eq!(
            emit(&[], &[], &references),
            "Riferimenti: `split` → src/entity/sql.rs:1446."
        );
    }
}
