//! Finestra del prompt: tabelle SQL citate (#156). Il grafo delle chiavi esterne e la ricerca delle
//! citazioni stanno in `entity::sql_table_info`; qui si sceglie la connessione, si aggiungono al
//! «Dopo» colonne citate, collegamento fra le tabelle, dialetto e permesso, e si danno le note per
//! le tabelle che non esistono o non sono collegate.
//!
//! Si leggono solo metadati e solo dalle connessioni già aperte: nessuna connessione parte da qui,
//! quindi nessuna password viene chiesta. Le richieste vanno al thread della connessione
//! (`sql::catalog`) e il «Dopo» si rifà quando arrivano.

use super::App;
use super::prompt_refs_glue::{Found, RefAction};
use crate::boundary::system::sql as runner;
use crate::boundary::system::sql::catalog;
use crate::boundary::ui::explorer::{NoteSeverity, PromptNote};
use crate::entity::i18n::{Lang, fill_lang, lang, t};
use crate::entity::prompt::emit;
use crate::entity::prompt::review::Family;
use crate::entity::prompt::secret::KnownSecrets;
use crate::entity::sql_catalog::{Branch, Catalog, Load, More, Schema, object_kinds};
use crate::entity::sql_table_info::{self as ti, CitedTable, ConnectionHint, TableCatalog, TableId, TableInfo};
use std::ops::Range;
use std::sync::Arc;

/// Oltre questo numero di tabelle nello schema non se ne leggono tutte le chiavi esterne: si
/// guardano solo quelle citate e non si dice che un percorso non c'è.
const MAX_GRAPH_TABLES: usize = 80;
/// Strutture di tabelle chieste insieme: le query dell'utente si infilano fra un gruppo e l'altro.
const BATCH: usize = 4;

#[derive(Default)]
pub(super) struct PromptSqlState {
    /// Qualcosa è in lettura: al prossimo risultato SQL il «Dopo» si rifà.
    waiting: bool,
    /// Connessioni che hanno le tabelle citate, solo se si sono guardati i cataloghi interi di
    /// tutte (#155); vuoto se non si sa.
    pub(super) holders: Vec<String>,
}

/// Una connessione con il catalogo in memoria.
struct Source {
    name: String,
    hint: ConnectionHint,
    catalog: Arc<Catalog>,
}

/// Struttura già letta di una tabella (connessione, schema, tabella), o il suo errore.
type Info<'a> = dyn Fn(&str, &str, &str) -> Option<Result<Arc<TableInfo>, String>> + 'a;

#[derive(Default)]
struct Outcome {
    references: Vec<emit::Reference>,
    notes: Vec<PromptNote>,
    /// Parole del testo che nominano una tabella, trovata o no.
    terms: Vec<String>,
    resolved: Vec<Range<usize>>,
    missing: Vec<Range<usize>>,
    /// Rami del catalogo da leggere, per connessione.
    need: Vec<(String, Branch)>,
    /// Vedi [`PromptSqlState::holders`], limitato a `sources`.
    holders: Vec<String>,
}

/// Il testo senza il materiale incollato, gli indirizzi, i percorsi, i nomi di file e le variabili
/// (`{{…}}`), sostituiti da spazi: i byte restano quelli del testo scritto.
fn written_only(text: &str, material: &[Range<usize>]) -> String {
    let mut hidden: Vec<Range<usize>> = material.to_vec();
    let mut start = 0;
    for piece in text.split_inclusive(char::is_whitespace) {
        let word = piece.trim_end();
        let trimmed = word.trim_end_matches(['.', ',', ';', ':', '?', '!', ')']);
        let path = trimmed.contains(['/', '\\'])
            || trimmed.contains("{{")
            || (trimmed.contains('.')
                && crate::entity::prompt::resolve::extract(trimmed)
                    .mentions
                    .iter()
                    .any(|m| m.kind == crate::entity::prompt::resolve::MentionKind::Path));
        if path {
            hidden.push(start..start + word.len());
        }
        start += piece.len();
    }
    text.char_indices()
        .flat_map(|(i, c)| {
            let gone = hidden.iter().any(|r| r.contains(&i));
            std::iter::repeat_n(if gone { ' ' } else { c }, if gone { c.len_utf8() } else { 1 })
        })
        .collect()
}

/// Lo schema di cui servono i nomi delle tabelle: il predefinito, o l'unico.
pub(super) fn main_schema(c: &Catalog) -> Option<&Schema> {
    c.schemas
        .iter()
        .find(|s| !c.default_schema.is_empty() && s.name.eq_ignore_ascii_case(&c.default_schema))
        .or_else(|| (c.schemas.len() == 1).then(|| &c.schemas[0]))
        .map(|s| &**s)
}

/// Tutte le tabelle e viste dello schema sono in memoria.
pub(super) fn list_complete(s: &Schema) -> bool {
    s.folders
        .iter()
        .filter(|f| f.kind.has_columns())
        .all(|f| matches!(f.items, Load::Ready(_)) && f.more == More::No && f.filter.is_empty())
}

fn unread_lists(source: &Source, need: &mut Vec<(String, Branch)>) {
    let Some(schema) = main_schema(&source.catalog) else { return };
    for kind in object_kinds(source.catalog.engine).into_iter().filter(|k| k.has_columns()) {
        if schema.folders.iter().any(|f| f.kind == kind && matches!(f.items, Load::Unread)) {
            let branch = Branch::Objects { schema: schema.name.clone(), kind, filter: String::new(), offset: 0 };
            need.push((source.name.clone(), branch));
        }
    }
}

fn known<'a>(tables: &TableCatalog, cited: &'a [CitedTable]) -> (Vec<(TableId, &'a CitedTable)>, Vec<&'a CitedTable>) {
    let mut found: Vec<(TableId, &CitedTable)> = Vec::new();
    let mut missing = Vec::new();
    for c in cited {
        let (schema, name) = match c.mention.table.rsplit_once('.') {
            Some((s, n)) => (Some(s), n),
            None => (None, c.mention.table.as_str()),
        };
        match tables.find(schema, name) {
            Some(t) if found.iter().any(|(id, _)| *id == t.id) => {}
            Some(t) => found.push((t.id.clone(), c)),
            None => missing.push(c),
        }
    }
    (found, missing)
}

/// `a, b e c` nella lingua dell'interfaccia.
fn join_names(names: &[String], lang: Lang) -> String {
    match names.split_last() {
        Some((last, rest)) if !rest.is_empty() => fill_lang(lang, "{} e {}", &[&rest.join(", "), last]),
        _ => names.join(", "),
    }
}

fn note(range: Range<usize>, title: &str, message: String, severity: NoteSeverity, family: Family) -> PromptNote {
    PromptNote {
        range,
        title: title.to_string(),
        message,
        severity,
        family,
        action: None,
        secondary_action: None,
        choices: Vec::new(),
        files: Vec::new(),
    }
}

/// Riferimenti e note per `written` ([`written_only`]); `sources` in ordine di preferenza.
fn apply(written: &str, sources: &[Source], info: &Info, lang: Lang, secrets: &KnownSecrets) -> Outcome {
    let mut out = Outcome::default();
    if !written.chars().any(char::is_alphabetic) {
        return out;
    }
    let names: Vec<TableCatalog> = sources.iter().map(|s| TableCatalog::from_catalog(&s.catalog, &[])).collect();
    let cited: Vec<Vec<CitedTable>> = names.iter().map(|c| c.cited(written)).collect();
    for s in sources {
        unread_lists(s, &mut out.need);
    }
    // La connessione con più tabelle citate (a parità, la prima); senza nessuna, la prima di cui si
    // conoscono tutte le tabelle, per dire quale non c'è.
    let score = |i: usize| known(&names[i], &cited[i]).0.len();
    let complete = |i: usize| main_schema(&sources[i].catalog).is_some_and(list_complete);
    if (0..sources.len()).all(|i| complete(i) && sources[i].catalog.schemas.len() == 1) {
        out.holders = (0..sources.len()).filter(|&i| score(i) > 0).map(|i| sources[i].name.clone()).collect();
    }
    let best = (0..sources.len()).filter(|&i| score(i) > 0).max_by_key(|&i| (score(i), std::cmp::Reverse(i)));
    let Some(chosen) = best.or_else(|| (0..sources.len()).find(|&i| complete(i) && !cited[i].is_empty())) else { return out };
    let source = &sources[chosen];
    let (found, missing) = known(&names[chosen], &cited[chosen]);

    if complete(chosen) {
        for c in missing {
            let (schema, name) = match c.mention.table.rsplit_once('.') {
                Some((s, n)) => (Some(s), n),
                None => (None, c.mention.table.as_str()),
            };
            if names.iter().any(|n| n.find(schema, name).is_some()) {
                continue;
            }
            let mut message = fill_lang(lang, "«{}» non esiste nella connessione «{}»", &[name, &source.name]);
            let nearest: Vec<String> =
                names[chosen].nearest(name, 3).iter().map(|id| id.label(&names[chosen].default_schema)).collect();
            if !nearest.is_empty() {
                message.push_str(&fill_lang(lang, "; tabelle dal nome più vicino: {}", &[&nearest.join(", ")]));
            }
            out.notes.push(note(
                c.span.clone(),
                t(lang, "Tabella non trovata"),
                message,
                NoteSeverity::Warning,
                Family::TabellaInesistente,
            ));
            out.terms.push(written[c.span.clone()].to_string());
            out.missing.push(c.span.clone());
        }
    }
    if found.is_empty() {
        return out;
    }

    // Strutture da leggere: per un percorso servono tutte le tabelle degli schemi citati.
    let tables = &names[chosen];
    let in_schemas: Vec<&TableId> =
        tables.tables.iter().map(|t| &t.id).filter(|id| found.iter().any(|(f, _)| f.schema == id.schema)).collect();
    let whole_graph = found.len() >= 2 && in_schemas.len() <= MAX_GRAPH_TABLES;
    let wanted: Vec<&TableId> = if whole_graph { in_schemas } else { found.iter().map(|(id, _)| id).collect() };
    let mut infos: Vec<TableInfo> = Vec::new();
    let (mut pending, mut failed) = (0, false);
    for id in wanted {
        match info(&source.name, &id.schema, &id.table) {
            Some(Ok(i)) => {
                failed |= i.constraints.is_err();
                infos.push((*i).clone());
            }
            Some(Err(_)) => failed = true,
            None => {
                pending += 1;
                if pending <= BATCH {
                    let branch = Branch::TableInfo { schema: id.schema.clone(), table: id.table.clone() };
                    out.need.push((source.name.clone(), branch));
                }
            }
        }
    }

    let full = TableCatalog::from_catalog(&source.catalog, &infos);
    let again = full.cited(written);
    let (found, _) = known(&full, &again);
    let mentions: Vec<ti::SqlMention> = again.iter().filter(|c| found.iter().any(|(_, f)| f.mention.table == c.mention.table)).map(|c| c.mention.clone()).collect();
    let refs = full.prompt_refs(&mentions, &source.hint);
    let label = |id: &TableId| id.label(&refs.default_schema);
    for (id, c) in &found {
        let word = &written[c.span.clone()];
        let columns = refs.tables.iter().find(|t| t.id == *id).map(|t| t.columns.join(", ")).unwrap_or_default();
        let target = if columns.is_empty() {
            fill_lang(lang, "tabella {}", &[&label(id)])
        } else {
            fill_lang(lang, "tabella {}, colonne citate: {}", &[&label(id), &columns])
        };
        out.references.push(emit::Reference::code(word, target));
        out.terms.push(word.to_string());
        out.resolved.push(c.span.clone());
    }

    // Con letture in corso il percorso trovato potrebbe non essere il più breve: si aspetta.
    let list_known = main_schema(&source.catalog).is_some_and(list_complete);
    if pending == 0 && !refs.joins.is_empty() {
        out.references.push(emit::Reference::quote(t(lang, "collegamento"), refs.conditions().join(", ")));
    }
    if pending == 0 && !failed && whole_graph && list_known {
        let pairs: Vec<(String, String)> = refs
            .notes
            .iter()
            .filter_map(|n| match n {
                ti::PromptNote::NoPath { from, to } => Some((label(from), label(to))),
                ti::PromptNote::TableNotFound { .. } => None,
            })
            .collect();
        if !pairs.is_empty() {
            let list: Vec<String> = pairs.iter().map(|(a, b)| join_names(&[a.clone(), b.clone()], lang)).collect();
            let at = found.first().map(|(_, c)| c.span.clone()).unwrap_or_default();
            let message = fill_lang(lang, "non c'è un percorso di chiavi esterne fra {}", &[&list.join("; ")]);
            out.references.push(emit::Reference::quote(t(lang, "collegamento"), message.clone()));
            out.notes.push(note(
                at,
                t(lang, "Tabelle non collegate"),
                message,
                NoteSeverity::Suggestion,
                Family::TabelleNonCollegate,
            ));
        }
    }
    let permission = t(lang, source.hint.permission());
    let database = fill_lang(lang, "{}, {} (connessione «{}»)", &[source.hint.dialect(), permission, &source.name]);
    out.references.push(emit::Reference::quote("database", database));

    let others: Vec<String> = (0..sources.len())
        .filter(|&i| i != chosen && score(i) > 0)
        .map(|i| format!("«{}»", sources[i].name))
        .collect();
    if !others.is_empty()
        && let Some((_, c)) = found.first()
    {
        let message = fill_lang(lang, "tabelle prese da «{}»; anche {} ne ha con gli stessi nomi", &[&source.name, &join_names(&others, lang)]);
        out.notes.push(note(
            c.span.clone(),
            t(lang, "Connessione usata"),
            message,
            NoteSeverity::Info,
            Family::ConnessioneUsata,
        ));
    }
    for r in &mut out.references {
        r.term = secrets.obscure(&r.term).text;
        r.target = secrets.obscure(&r.target).text;
    }
    out
}

impl App {
    /// Aggiunge a `found` le tabelle SQL citate nel testo scritto a mano, al posto dei riferimenti
    /// generici alle stesse parole.
    pub(super) fn prompt_sql_references(&mut self, text: &str, material: &[Range<usize>], secrets: &KnownSecrets, found: &mut Found) {
        self.prompt.sql.waiting = false;
        self.prompt.sql.holders.clear();
        let written = written_only(text, material);
        if !written.chars().any(char::is_alphabetic) {
            return;
        }
        let mut waiting = false;
        let mut sources: Vec<(bool, Source)> = Vec::new();
        for c in &self.config.sql.connections {
            let open = runner::is_open(&c.name);
            match catalog::state(&c.name) {
                Some(catalog::State::Ready(cat)) => {
                    let source = Source { name: c.name.clone(), hint: ConnectionHint::from_connection(c), catalog: cat };
                    sources.push((open, source));
                }
                Some(catalog::State::Loading) => waiting = true,
                // Senza stringa di connessione: vale solo per una connessione già aperta.
                None if open => waiting |= catalog::request(&c.name, None).is_ok(),
                _ => {}
            }
        }
        sources.sort_by_key(|(open, _)| !*open);
        let sources: Vec<Source> = sources.into_iter().map(|(_, s)| s).collect();
        let out = apply(&written, &sources, &catalog::table_info, lang(), secrets);
        if sources.len() == self.config.sql.connections.len() {
            self.prompt.sql.holders = out.holders;
        }
        for (name, branch) in out.need {
            if runner::is_open(&name) {
                catalog::request_branch(&name, None, branch);
                waiting = true;
            }
        }
        self.prompt.sql.waiting = waiting;
        found.references.retain(|r| !out.terms.contains(&r.term));
        found.notes.retain(|(n, _)| !out.missing.iter().any(|m| m.start < n.range.end && n.range.start < m.end));
        found.references.extend(out.references);
        found.notes.extend(out.notes.into_iter().map(|n| (n, RefAction::Nothing)));
        found.resolved.extend(out.resolved);
    }

    /// Un risultato SQL è arrivato: se la finestra del prompt lo aspettava, si ricalcola.
    pub(super) fn prompt_sql_arrived(&mut self) {
        let claims = self.prompt.claims.take_sql_waiting();
        if (self.prompt.sql.waiting || claims) && self.explorer.prompt_snapshot().is_some() {
            self.prompt_analyze_data();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::sql::Engine;
    use crate::entity::sql_catalog::{Answer, Obj, ObjKind, Page, Schemas};
    use crate::entity::sql_table_info::{ColumnInfo, ConsKind, Constraint};
    use std::collections::HashMap;

    const SHOP: &[(&str, &[&str], &[(&str, &str)])] = &[
        ("clienti", &["id", "nome"], &[]),
        ("ordini", &["id", "cliente_id"], &[("cliente_id", "clienti")]),
        ("righe_ordine", &["id", "ordine_id", "prodotto_id"], &[("ordine_id", "ordini"), ("prodotto_id", "prodotti")]),
        ("prodotti", &["id", "nome"], &[]),
        ("note", &["id", "testo"], &[]),
    ];

    fn source(name: &str, tables: &[&str], more: bool) -> Source {
        let mut c = Catalog::new(Schemas { names: vec!["main".into()], default: "main".into(), engine: Engine::Sqlite });
        for kind in [ObjKind::Table, ObjKind::View] {
            let branch = Branch::Objects { schema: "main".into(), kind, filter: String::new(), offset: 0 };
            let rows = if kind == ObjKind::Table {
                tables.iter().map(|t| Obj { name: (*t).into(), kind, parent: String::new() }).collect()
            } else {
                Vec::new()
            };
            c.apply(&branch, Answer::Page(Page { rows, more: more && kind == ObjKind::Table }));
        }
        let hint = ConnectionHint { engine: Engine::Sqlite, read_only: true, cli_writes: false };
        Source { name: name.into(), hint, catalog: Arc::new(c) }
    }

    fn shop() -> Source {
        source("prova", &SHOP.iter().map(|t| t.0).collect::<Vec<_>>(), false)
    }

    fn infos() -> HashMap<String, Arc<TableInfo>> {
        SHOP.iter()
            .map(|(name, columns, keys)| {
                let info = TableInfo {
                    schema: "main".into(),
                    table: (*name).into(),
                    columns: Ok(columns.iter().map(|c| ColumnInfo { name: (*c).into(), ..Default::default() }).collect()),
                    constraints: Ok(keys
                        .iter()
                        .map(|(column, table)| Constraint {
                            name: String::new(),
                            kind: ConsKind::Foreign,
                            columns: vec![(*column).into()],
                            ref_schema: String::new(),
                            ref_table: (*table).into(),
                            ref_columns: vec!["id".into()],
                            condition: String::new(),
                        })
                        .collect()),
                    indexes: Ok(Vec::new()),
                    triggers: None,
                };
                (name.to_string(), Arc::new(info))
            })
            .collect()
    }

    fn run(text: &str, sources: &[Source], loaded: bool) -> Outcome {
        let all = infos();
        let info = move |_: &str, _: &str, table: &str| all.get(table).filter(|_| loaded).cloned().map(Ok);
        apply(&written_only(text, &[]), sources, &info, Lang::It, &KnownSecrets::new())
    }

    fn targets(o: &Outcome) -> Vec<(&str, &str)> {
        o.references.iter().map(|r| (r.term.as_str(), r.target.as_str())).collect()
    }

    #[test]
    fn i21_case_1_path_dialect_and_read_only() {
        let o = run("quanti clienti hanno comprato il prodotto Caffè nel 2026?", &[shop()], true);
        assert_eq!(
            targets(&o),
            [
                ("clienti", "tabella clienti"),
                ("prodotto", "tabella prodotti"),
                ("collegamento", "clienti.id = ordini.cliente_id, ordini.id = righe_ordine.ordine_id, righe_ordine.prodotto_id = prodotti.id"),
                ("database", "SQLite, sola lettura (connessione «prova»)"),
            ]
        );
        assert!(o.notes.is_empty(), "{:?}", o.notes);
        assert!(o.need.is_empty());
    }

    #[test]
    fn i21_case_2_unlinked_tables() {
        let o = run("unisci clienti e note", &[shop()], true);
        assert_eq!(o.notes.len(), 1);
        assert_eq!(o.notes[0].message, "non c'è un percorso di chiavi esterne fra clienti e note");
    }

    #[test]
    fn i21_case_3_missing_table_lists_the_nearest() {
        let o = run("la tabella prodottti", &[shop()], true);
        assert_eq!(o.notes.len(), 1);
        assert_eq!(o.notes[0].title, "Tabella non trovata");
        assert!(o.notes[0].message.ends_with("tabelle dal nome più vicino: prodotti"), "{}", o.notes[0].message);
        assert!(o.references.is_empty());
        let o = run("la tabella fatture", &[shop()], true);
        assert!(o.notes[0].message.starts_with("«fatture» non esiste"), "{}", o.notes[0].message);
    }

    #[test]
    fn no_path_or_missing_claims_while_the_catalog_is_partial() {
        let o = run("clienti e note", &[shop()], false);
        assert!(o.notes.is_empty());
        assert_eq!(o.need.len(), BATCH);
        assert!(o.references.iter().all(|r| r.term != "collegamento"));
        let partial = source("prova", &["clienti"], true);
        assert!(run("la tabella fatture", &[partial], true).notes.is_empty());
    }

    #[test]
    fn common_words_paths_and_pasted_text_are_ignored() {
        let o = run("leggi src/clienti/a.rs, clienti.rs e il file", &[source("p", &["clienti", "file"], false)], true);
        assert!(o.references.is_empty() && o.notes.is_empty(), "{:?}", targets(&o));
        let text = "vedi {{clienti}} clienti";
        let hidden = written_only(text, &[18..text.len()]);
        assert_eq!(hidden.len(), text.len());
        assert!(!hidden.contains("clienti"));
    }

    #[test]
    fn the_connection_with_more_cited_tables_is_used_and_named() {
        let other = source("altra", &["clienti"], false);
        let o = run("clienti e prodotti", &[other, shop()], true);
        assert!(targets(&o).last().unwrap().1.ends_with("(connessione «prova»)"));
        assert_eq!(o.notes[0].title, "Connessione usata");
    }

    #[test]
    fn known_secrets_never_reach_the_references() {
        let mut secrets = KnownSecrets::new();
        secrets.push("DB_PASSWORD", "clienti");
        let all = infos();
        let info = move |_: &str, _: &str, table: &str| all.get(table).cloned().map(Ok);
        let o = apply("clienti", &[shop()], &info, Lang::It, &secrets);
        assert!(o.references.iter().all(|r| !r.term.contains("clienti") && !r.target.contains("clienti")));
    }
}
