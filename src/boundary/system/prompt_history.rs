//! Storico dei prompt di Claude Code: lettura dei transcript, archivio delle impronte in
//! `%LOCALAPPDATA%\spritzer\prompt-history.json` e ricostruzione del testo dai transcript.
//!
//! Su disco finiscono solo impronte di winnowing e metadati ([`PromptRecord`] con `text` saltato
//! in serializzazione): il testo di un prompt si rilegge dal transcript quando una nota lo deve
//! mostrare. Se il transcript è stato cancellato il record resta e la nota lo segnala fra le
//! sessioni senza testo.
//!
//! Il filtro dei prompt scritti a mano segue lo studio di I-36: record `user` del transcript
//! principale (non sidechain, non meta, non riassunto di compattazione), con testo non vuoto e
//! non iniettato (niente `<...>`, skill, riassunti); i brief dei subagent stanno in
//! `<sessione>/subagents/*.jsonl` e non vengono letti. Le regole pure (winnowing, passaggi
//! ripetuti, rapporti, co-occorrenze, correzioni) stanno in `src/entity/prompt/history.rs`.
//!
//! La lettura è incrementale ([`update`]): un transcript invariato (lunghezza e data) non si
//! rilegge, e le impronte di un transcript cancellato restano. Dai file citati nel prompt non si
//! scrive niente su disco (un percorso può contenere una credenziale): si ricavano dal testo.
//!
//! I lettori dei fatti di sessione per gli altri agenti (Codex, opencode, Copilot CLI) non
//! esistono ancora in questo ramo: qui si legge Claude Code con lo stesso formato di
//! `src/boundary/system/sessions.rs`.

use crate::boundary::system::usage;
use crate::entity::prompt::history::{
    file_mentions, is_correction, is_interruption, report, CorrectionLabel, HistoryReport,
    PromptRecord, TokenSample,
};
use crate::entity::prompt::lint;
use crate::entity::tokens::{self, ModelFamily, TextKind};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};

/// Versione del file delle impronte.
const STORE_VERSION: u32 = 1;

/// File delle impronte dei prompt.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Scan {
    #[serde(default)]
    pub records: Vec<PromptRecord>,
    #[serde(default)]
    pub samples: Vec<TokenSample>,
}

impl Scan {
    fn extend(&mut self, other: Scan) {
        self.records.extend(other.records);
        self.samples.extend(other.samples);
    }
}

/// Transcript già letto, con i suoi campioni caratteri/token.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct FileState {
    transcript: String,
    len: u64,
    /// Data di modifica in nanosecondi Unix.
    modified: u64,
    #[serde(default)]
    samples: Vec<TokenSample>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct Store {
    #[serde(default)]
    version: u32,
    #[serde(default)]
    records: Vec<PromptRecord>,
    #[serde(default)]
    samples: Vec<TokenSample>,
    #[serde(default)]
    files: Vec<FileState>,
}

/// File delle impronte in `%LOCALAPPDATA%\spritzer\prompt-history.json`.
pub fn store_path() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("spritzer").join("prompt-history.json"))
}

/// Cartella del progetto di Claude Code per `cwd` (anche con il nome troncato).
pub fn project_dir(projects: &Path, cwd: &str) -> Option<PathBuf> {
    let name = crate::boundary::system::usage::encode_project_dir(cwd);
    let dir = projects.join(&name);
    if dir.is_dir() {
        return Some(dir);
    }
    if name.len() <= 200 {
        return None;
    }
    let prefix: String = name.chars().take(200).collect();
    std::fs::read_dir(projects).ok()?.flatten().map(|e| e.path()).find(|p| {
        p.is_dir() && p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with(&prefix))
    })
}

/// Testo di un prompt scritto a mano in un record `user` di Claude Code.
///
/// Scarta messaggi iniettati (`<...>`), skill, riassunti di compattazione, interruzioni, record
/// laterali, meta e i messaggi con soli risultati di strumenti.
fn handwritten_text(v: &Value) -> Option<&str> {
    if v["type"].as_str() != Some("user") {
        return None;
    }
    if v["isSidechain"].as_bool() == Some(true)
        || v["isMeta"].as_bool() == Some(true)
        || v["isCompactSummary"].as_bool() == Some(true)
    {
        return None;
    }
    let s = match &v["message"]["content"] {
        Value::String(s) => s.as_str(),
        Value::Array(items) => items
            .iter()
            .find_map(|b| (b["type"].as_str() == Some("text")).then(|| b["text"].as_str()).flatten())?,
        _ => return None,
    };
    let t = s.trim();
    if t.is_empty()
        || t.starts_with('<')
        || t.starts_with("Base directory for this skill")
        || t.starts_with("This session is being continued")
        || is_interruption(t)
    {
        return None;
    }
    Some(t)
}

/// Testo di una interruzione dell'utente in un record `user`.
fn interrupted(v: &Value) -> bool {
    if v["type"].as_str() != Some("user") || v["isSidechain"].as_bool() == Some(true) {
        return false;
    }
    let s = match &v["message"]["content"] {
        Value::String(s) => s.as_str(),
        Value::Array(items) => items
            .iter()
            .find_map(|b| (b["type"].as_str() == Some("text")).then(|| b["text"].as_str()).flatten())
            .unwrap_or(""),
        _ => return false,
    };
    is_interruption(s)
}

/// Caratteri e modello di un messaggio `assistant` (solo testo, non sidechain).
fn assistant_sample(v: &Value) -> Option<(&str, u64, u64, Option<&str>)> {
    if v["type"].as_str() != Some("assistant") || v["isSidechain"].as_bool() == Some(true) {
        return None;
    }
    let model = v["message"]["model"].as_str().filter(|m| !m.is_empty())?;
    let tokens = v["message"]["usage"]["output_tokens"].as_u64().filter(|t| *t > 0)?;
    let chars: u64 = match &v["message"]["content"] {
        Value::String(s) => s.chars().count() as u64,
        Value::Array(items) => items
            .iter()
            .filter(|b| b["type"].as_str() == Some("text"))
            .filter_map(|b| b["text"].as_str())
            .map(|t| t.chars().count() as u64)
            .sum(),
        _ => 0,
    };
    if chars == 0 {
        return None;
    }
    let id = v["message"]["id"].as_str();
    Some((model, chars, tokens, id))
}

/// Legge un transcript di Claude Code (`.jsonl`): prompt scritti a mano con impronte e
/// etichette di correzione/interruzione, più i campioni caratteri/token per modello.
pub fn scan_file(path: &Path, workspace: &str) -> Scan {
    let Ok(bytes) = std::fs::read(path) else { return Scan::default() };
    let text = String::from_utf8_lossy(&bytes);
    let transcript = path.to_string_lossy().into_owned();
    let session = path.file_stem().and_then(|s| s.to_str()).unwrap_or_default().to_string();
    let mut records: Vec<PromptRecord> = Vec::new();
    let mut samples = Vec::new();
    let mut seen_messages: HashSet<String> = HashSet::new();
    // Indice del prompt in attesa del prompt successivo (o dell'interruzione) per l'etichetta.
    let mut pending: Option<usize> = None;
    for (n, line) in text.lines().enumerate() {
        let Ok(v) = serde_json::from_str::<Value>(line.trim_end_matches('\r')) else { continue };
        if let Some(t) = handwritten_text(&v) {
            if let Some(prev) = pending {
                if records[prev].label == CorrectionLabel::None && is_correction(t) {
                    records[prev].label = CorrectionLabel::Correction;
                }
            }
            let first = records.is_empty();
            let at_secs = v["timestamp"].as_str().and_then(usage::parse_rfc3339).map_or(0, |t| t.max(0) as u64);
            let rec = PromptRecord {
                workspace: workspace.to_string(),
                session: session.clone(),
                agent: "claude".to_string(),
                transcript: transcript.clone(),
                line: (n + 1) as u32,
                first,
                chars: t.chars().count() as u32,
                model: String::new(),
                files: file_mentions(t),
                fingerprints: crate::entity::prompt::history::fingerprints(t),
                label: CorrectionLabel::None,
                at_secs,
                tokens: 0,
                cost_usd: 0.0,
                lint_errors: Vec::new(),
                text: Some(t.to_string()),
            };
            records.push(rec);
            pending = Some(records.len() - 1);
            continue;
        }
        if interrupted(&v) {
            if let Some(prev) = pending {
                records[prev].label = CorrectionLabel::Interruption;
            }
            pending = None;
            continue;
        }
        if let Some((model, chars, tokens, id)) = assistant_sample(&v) {
            if let Some(idx) = pending {
                if records[idx].model.is_empty() {
                    records[idx].model = model.to_string();
                }
            }
            let fresh = id.is_none_or(|id| seen_messages.insert(id.to_string()));
            if fresh {
                samples.push(TokenSample { model: model.to_string(), chars, tokens });
            }
        }
    }
    for rec in &mut records {
        enrich_stats(rec);
    }
    Scan { records, samples }
}

/// Calcola i campi derivati per le statistiche senza salvare il testo: token stimati per la
/// famiglia del modello, costo stimato (solo per i modelli con prezzo noto) ed etichette del lint.
fn enrich_stats(rec: &mut PromptRecord) {
    let Some(text) = rec.text.as_deref() else { return };
    let family = ModelFamily::from_model(&rec.model);
    rec.tokens = tokens::estimate_chars(u64::from(rec.chars), TextKind::Prose, family);
    rec.cost_usd = usage::claude_price(&rec.model)
        .map(|p| rec.tokens as f64 * p.input / 1_000_000.0)
        .filter(|v| v.is_finite() && *v >= 0.0)
        .unwrap_or(0.0);
    let mut labels: Vec<String> = lint::lint(text, &lint::Context::new())
        .into_iter()
        .map(|n| n.rule.id().to_string())
        .collect();
    labels.sort();
    labels.dedup();
    rec.lint_errors = labels;
}

/// Legge tutti i transcript principali (`*.jsonl`, non le sottocartelle dei subagent) di una
/// cartella di progetto di Claude Code.
pub fn scan_dir(dir: &Path, workspace: &str) -> Scan {
    let Ok(rd) = std::fs::read_dir(dir) else { return Scan::default() };
    let mut files: Vec<PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && p.extension().is_some_and(|x| x == "jsonl"))
        .collect();
    files.sort();
    let mut out = Scan::default();
    for p in files {
        out.extend(scan_file(&p, workspace));
    }
    out
}

/// Legge i transcript del workspace `cwd` sotto `projects` (cartella `projects` di Claude Code).
pub fn scan_projects(projects: &Path, cwd: &str) -> Scan {
    match project_dir(projects, cwd) {
        Some(dir) => scan_dir(&dir, cwd),
        None => Scan::default(),
    }
}

/// Scrittura atomica del file delle impronte. Il testo dei prompt non viene mai scritto (`text` è
/// saltato in serializzazione) e nemmeno i file citati.
fn write_store(path: &Path, store: &Store) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut out = store.clone();
    out.version = STORE_VERSION;
    for r in &mut out.records {
        r.files.clear();
    }
    let bytes = serde_json::to_vec(&out).map_err(io::Error::other)?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(tmp, path)
}

/// Archivio salvato; vuoto se manca, non si legge o è di un'altra versione (si ricostruisce).
fn read_store(path: &Path) -> Store {
    std::fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice::<Store>(&b).ok())
        .filter(|s| s.version == STORE_VERSION)
        .unwrap_or_default()
}

/// Legge il file delle impronte (senza testo: va ricostruito con [`hydrate`]).
pub fn load_store(path: &Path) -> io::Result<Scan> {
    let bytes = std::fs::read(path)?;
    let store: Store = serde_json::from_slice(&bytes).map_err(io::Error::other)?;
    let mut samples = store.samples;
    samples.extend(store.files.into_iter().flat_map(|f| f.samples));
    Ok(Scan { records: store.records, samples })
}

/// Rilegge il testo dei prompt dai transcript.
///
/// I record con `text` già presente restano come sono. Per gli altri si rilegge il transcript
/// indicato (`transcript`) e si abbinano i prompt scritti a mano per numero di riga. Se il file
/// non esiste più (o il prompt non c'è più) `text` resta `None`: lo storico lo segnala fra le
/// sessioni senza testo.
pub fn hydrate(records: &mut [PromptRecord]) {
    let mut texts: HashMap<PathBuf, HashMap<u32, String>> = HashMap::new();
    for r in records.iter() {
        if r.text.is_some() || r.transcript.is_empty() || texts.contains_key(Path::new(&r.transcript)) {
            continue;
        }
        let path = PathBuf::from(&r.transcript);
        let Some(scan) = file_texts(&path) else { continue };
        texts.insert(path, scan);
    }
    for r in records.iter_mut() {
        if r.text.is_some() {
            continue;
        }
        if let Some(map) = texts.get(Path::new(&r.transcript)) {
            r.text = map.get(&r.line).cloned();
            if let Some(t) = &r.text {
                r.files = file_mentions(t);
            }
        }
    }
    // Record di un archivio vecchio o riletti dal transcript: completa i campi delle statistiche.
    for r in records.iter_mut() {
        if r.text.is_some() && r.chars > 0 && r.tokens == 0 {
            enrich_stats(r);
        }
    }
}

/// Testi dei prompt scritti a mano di un transcript, indicizzati per riga (1-based).
fn file_texts(path: &Path) -> Option<HashMap<u32, String>> {
    let bytes = std::fs::read(path).ok()?;
    let text = String::from_utf8_lossy(&bytes);
    let mut map = HashMap::new();
    for (n, line) in text.lines().enumerate() {
        let Ok(v) = serde_json::from_str::<Value>(line.trim_end_matches('\r')) else { continue };
        if let Some(t) = handwritten_text(&v) {
            map.insert((n + 1) as u32, t.to_string());
        }
    }
    Some(map)
}

/// Riepilogo dallo storico già letto (testo ricostruito dove serve).
pub fn build_report(records: &[PromptRecord], samples: &[TokenSample]) -> HistoryReport {
    report(records, samples)
}

/// Archivio tenuto in memoria fra una lettura e l'altra, testo dei prompt compreso.
#[derive(Default)]
pub struct Cache {
    store: Option<Store>,
}

/// Lunghezza e data di modifica di un transcript.
fn stamp(path: &Path) -> Option<(u64, u64)> {
    let meta = std::fs::metadata(path).ok()?;
    let modified = meta.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?;
    Some((meta.len(), modified.as_nanos() as u64))
}

/// Percorsi confrontati senza maiuscole, come li vede Windows.
fn key(path: &str) -> String {
    path.to_lowercase()
}

/// Aggiorna l'archivio con i transcript del workspace `cwd` cambiati dall'ultima lettura e
/// restituisce prompt (con il testo, dove il transcript c'è ancora) e campioni del workspace.
/// Le impronte dei transcript cancellati restano, quelle degli altri workspace non si toccano.
pub fn update(cache: &mut Cache, projects: &Path, cwd: &str, path: &Path) -> (Scan, io::Result<()>) {
    let dir = project_dir(projects, cwd)
        .unwrap_or_else(|| projects.join(crate::boundary::system::usage::encode_project_dir(cwd)));
    let store = cache.store.get_or_insert_with(|| read_store(path));
    let mut present: HashSet<String> = HashSet::new();
    let mut dirty = false;
    let files = std::fs::read_dir(&dir).into_iter().flatten().flatten().map(|e| e.path());
    for file in files.filter(|p| p.extension().is_some_and(|x| x == "jsonl")) {
        let Some((len, modified)) = stamp(&file) else { continue };
        let name = file.to_string_lossy().into_owned();
        let id = key(&name);
        present.insert(id.clone());
        let fresh = store.files.iter().any(|f| key(&f.transcript) == id && f.len == len && f.modified == modified);
        // Un file che ora non si apre (bloccato) non deve svuotare quello che si sapeva.
        if fresh || std::fs::File::open(&file).is_err() {
            continue;
        }
        let scan = scan_file(&file, cwd);
        store.records.retain(|r| key(&r.transcript) != id);
        store.records.extend(scan.records);
        store.files.retain(|f| key(&f.transcript) != id);
        store.files.push(FileState { transcript: name, len, modified, samples: scan.samples });
        dirty = true;
    }
    let parent = key(&dir.to_string_lossy());
    let mine = |t: &str| Path::new(t).parent().is_some_and(|p| key(&p.to_string_lossy()) == parent);
    let (mut own, mut others): (Vec<_>, Vec<_>) = std::mem::take(&mut store.records).into_iter().partition(|r| mine(&r.transcript));
    for r in own.iter_mut().filter(|r| !present.contains(&key(&r.transcript))) {
        r.text = None;
        r.files.clear();
    }
    hydrate(&mut own);
    let samples = store.files.iter().filter(|f| mine(&f.transcript)).flat_map(|f| f.samples.iter().cloned()).collect();
    let scan = Scan { records: own.clone(), samples };
    others.append(&mut own);
    store.records = others;
    let written = if dirty { write_store(path, store) } else { Ok(()) };
    (scan, written)
}

/// Lettura da zero dell'archivio e riepilogo del workspace.
pub fn refresh(projects: &Path, cwd: &str, store: &Path) -> io::Result<HistoryReport> {
    let (scan, written) = update(&mut Cache::default(), projects, cwd, store);
    written?;
    Ok(build_report(&scan.records, &scan.samples))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::prompt::history::{fingerprints, repeated_passages};
    use serde_json::json;

    const PHRASE: &str = "rispondi in italiano e prima di finire esegui cargo test";

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("spritzer-prompt-history-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn user(text: &str) -> String {
        json!({
            "type": "user",
            "isSidechain": false,
            "message": { "role": "user", "content": text }
        })
        .to_string()
    }

    fn write_transcript(path: &Path, lines: &[String]) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(path, lines.join("\n") + "\n").unwrap();
    }

    fn assistant(id: &str, model: &str, text: &str, out_tokens: u64) -> String {
        json!({
            "type": "assistant",
            "isSidechain": false,
            "message": {
                "id": id,
                "model": model,
                "content": [{ "type": "text", "text": text }],
                "usage": { "output_tokens": out_tokens }
            }
        })
        .to_string()
    }

    #[test]
    fn repeated_passage_read_from_three_transcripts() {
        let root = temp_dir("repeated");
        let projects = root.join("projects");
        let dir = projects.join("C--work-proj");
        for s in ["s1", "s2", "s3"] {
            write_transcript(&dir.join(format!("{s}.jsonl")), &[user(&format!("uno {PHRASE}"))]);
        }
        let store = root.join("spritzer").join("prompt-history.json");
        let report = refresh(&projects, r"C:\work\proj", &store).unwrap();
        assert_eq!(report.total_prompts, 3);
        assert_eq!(report.first_prompts, 3);
        assert_eq!(report.repeated.len(), 1);
        assert_eq!(report.repeated[0].prompts, 3);
        assert_eq!(report.repeated[0].sessions, vec!["s1", "s2", "s3"]);
        assert!(report.repeated[0].text.as_deref().unwrap().contains("cargo test"));
        assert!(report.repeated[0].missing_sessions.is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn deleted_transcript_is_reported_without_text() {
        let root = temp_dir("deleted");
        let projects = root.join("projects");
        let dir = projects.join("C--work-proj");
        for s in ["s1", "s2", "s3"] {
            write_transcript(&dir.join(format!("{s}.jsonl")), &[user(&format!("uno {PHRASE}"))]);
        }
        let store = root.join("spritzer").join("prompt-history.json");
        let first = refresh(&projects, r"C:\work\proj", &store).unwrap();
        assert!(first.repeated[0].missing_sessions.is_empty());
        std::fs::remove_file(dir.join("s2.jsonl")).unwrap();
        let mut loaded = load_store(&store).unwrap();
        hydrate(&mut loaded.records);
        let report = build_report(&loaded.records, &loaded.samples);
        assert_eq!(report.total_prompts, 3, "il record resta anche senza transcript");
        assert_eq!(report.repeated[0].prompts, 3);
        assert_eq!(report.repeated[0].missing_sessions, vec!["s2"]);
        assert!(report.repeated[0].text.is_some(), "gli altri transcript hanno ancora il testo");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn subagent_briefs_and_injected_prompts_are_ignored() {
        let root = temp_dir("subagents");
        let projects = root.join("projects");
        let dir = projects.join("C--work-proj");
        // Lo stesso passaggio in tre brief di subagent: file sotto `<sessione>/subagents/`.
        for s in ["x1", "x2", "x3"] {
            write_transcript(
                &dir.join("main").join("subagents").join(format!("agent-{s}.jsonl")),
                &[user(&format!("brief {PHRASE}"))],
            );
        }
        // Transcript principale con un brief sidechain: non è un prompt scritto a mano.
        let side = json!({
            "type": "user",
            "isSidechain": true,
            "message": { "role": "user", "content": format!("brief {PHRASE}") }
        })
        .to_string();
        write_transcript(&dir.join("main.jsonl"), &[side]);
        let scan = scan_dir(&dir, r"C:\work\proj");
        assert!(scan.records.is_empty());
        assert!(repeated_passages(&scan.records).is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn filters_skill_summary_meta_and_tool_results() {
        let root = temp_dir("filters");
        let dir = root.join("proj");
        let meta = json!({
            "type": "user",
            "isMeta": true,
            "message": { "role": "user", "content": "testo meta" }
        })
        .to_string();
        let summary = json!({
            "type": "user",
            "isCompactSummary": true,
            "message": { "role": "user", "content": "riassunto" }
        })
        .to_string();
        let continued = user("This session is being continued from a previous conversation");
        let tool = json!({
            "type": "user",
            "message": {
                "role": "user",
                "content": [{ "type": "tool_result", "tool_use_id": "t1", "content": "ok" }]
            }
        })
        .to_string();
        let lines = vec![
            user("<command-name>/clear</command-name>"),
            user("Base directory for this skill: C:\\x\\skill"),
            meta,
            summary,
            continued,
            tool,
            user("primo prompt scritto a mano"),
        ];
        write_transcript(&dir.join("s1.jsonl"), &lines);
        let scan = scan_dir(&dir, "ws");
        assert_eq!(scan.records.len(), 1);
        assert_eq!(scan.records[0].text.as_deref(), Some("primo prompt scritto a mano"));
        assert_eq!(scan.records[0].line, 7);
        assert!(scan.records[0].first);
        assert!(scan.records[0].files.is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn only_fingerprints_are_written_to_disk() {
        let root = temp_dir("disk");
        let projects = root.join("projects");
        let dir = projects.join("C--work-proj");
        for s in ["s1", "s2", "s3"] {
            write_transcript(&dir.join(format!("{s}.jsonl")), &[user(&format!("uno {PHRASE}"))]);
        }
        let store_dir = root.join("localappdata").join("spritzer");
        let store = store_dir.join("prompt-history.json");
        refresh(&projects, r"C:\work\proj", &store).unwrap();
        for e in std::fs::read_dir(&store_dir).unwrap().flatten() {
            let text = String::from_utf8_lossy(&std::fs::read(e.path()).unwrap()).to_string();
            assert!(!text.contains("italiano"), "testo del prompt trovato su disco");
            assert!(!text.contains("cargo"), "testo del prompt trovato su disco");
        }
        let loaded = load_store(&store).unwrap();
        assert_eq!(loaded.records.len(), 3);
        assert!(loaded.records.iter().all(|r| r.text.is_none()));
        assert_eq!(loaded.records[0].fingerprints, fingerprints(&format!("uno {PHRASE}")));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn corrections_labeled_from_next_prompt_and_interruption() {
        let root = temp_dir("corrections");
        let dir = root.join("proj");
        write_transcript(
            &dir.join("s1.jsonl"),
            &[
                user("sistema il pannello del consumo"),
                user("no, correggi il test del pannello"),
                user("[Request interrupted by user]"),
                user("aggiungi un altro test"),
            ],
        );
        let scan = scan_dir(&dir, "ws");
        assert_eq!(scan.records.len(), 3);
        assert_eq!(scan.records[0].label, CorrectionLabel::Correction);
        assert_eq!(scan.records[1].label, CorrectionLabel::Interruption);
        assert_eq!(scan.records[2].label, CorrectionLabel::None);
        assert!(scan.records[0].first);
        assert!(!scan.records[1].first);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn scan_fills_stats_fields_for_each_prompt() {
        let root = temp_dir("stats-fields");
        let dir = root.join("proj");
        let stamped = json!({
            "type": "user",
            "isSidechain": false,
            "timestamp": "2026-01-02T03:04:05Z",
            "message": { "role": "user", "content": "sistemalo per favore" }
        })
        .to_string();
        write_transcript(
            &dir.join("s1.jsonl"),
            &[stamped, assistant("m1", "claude-sonnet", "fatto", 3)],
        );
        let scan = scan_dir(&dir, "ws");
        assert_eq!(scan.records.len(), 1);
        let r = &scan.records[0];
        assert_eq!(r.at_secs, usage::parse_rfc3339("2026-01-02T03:04:05Z").unwrap() as u64);
        assert_eq!(r.model, "claude-sonnet");
        assert!(r.tokens > 0 && r.cost_usd > 0.0);
        assert!(r.lint_errors.iter().all(|id| crate::entity::prompt::lint::RuleId::from_id(id).is_some()));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn model_ratios_from_assistant_usage() {
        let root = temp_dir("ratios");
        let dir = root.join("proj");
        write_transcript(
            &dir.join("s1.jsonl"),
            &[
                user("primo prompt"),
                assistant("m1", "claude-x", "dieci caraa", 5),
                assistant("m1", "claude-x", "duplicato", 5),
                assistant("m2", "claude-x", "altri dieci", 5),
                assistant("m3", "claude-y", "venti caratteri!!", 4),
                assistant("m4", "claude-x", "", 0),
            ],
        );
        let scan = scan_dir(&dir, "ws");
        let report = build_report(&scan.records, &scan.samples);
        assert_eq!(report.ratios.len(), 2);
        assert_eq!(report.ratios[0].model, "claude-x");
        assert_eq!(report.ratios[0].samples, 2);
        assert_eq!(report.ratios[1].model, "claude-y");
        assert_eq!(report.ratios[1].samples, 1);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn asks_for_files_and_words_in_prompts() {
        let root = temp_dir("cooccurrence");
        let dir = root.join("proj");
        write_transcript(
            &dir.join("s1.jsonl"),
            &[user("sistema il pannello in src/usage.rs")],
        );
        write_transcript(
            &dir.join("s2.jsonl"),
            &[user("il pannello non si aggiorna in src/usage.rs")],
        );
        let scan = scan_dir(&dir, "ws");
        assert_eq!(scan.records[0].files, vec!["src/usage.rs"]);
        let report = build_report(&scan.records, &scan.samples);
        assert!(report.cooccurrences.iter().any(|c| c.word == "pannello"
            && c.file == "src/usage.rs"
            && c.prompts == 2));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn prompt_model_is_attributed_from_the_answer() {
        let root = temp_dir("model");
        let dir = root.join("proj");
        write_transcript(
            &dir.join("s1.jsonl"),
            &[user("primo prompt"), assistant("m1", "claude-x", "risposta", 3)],
        );
        let scan = scan_dir(&dir, "ws");
        assert_eq!(scan.records[0].model, "claude-x");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn deleted_transcript_survives_a_later_update() {
        let root = temp_dir("survives");
        let projects = root.join("projects");
        let dir = projects.join("C--work-proj");
        for s in ["s1", "s2", "s3"] {
            write_transcript(&dir.join(format!("{s}.jsonl")), &[user(&format!("uno {PHRASE}"))]);
        }
        let store = root.join("spritzer").join("prompt-history.json");
        let mut cache = Cache::default();
        let (first, written) = update(&mut cache, &projects, r"C:\work\proj", &store);
        written.unwrap();
        assert_eq!(first.records.len(), 3);
        std::fs::remove_file(dir.join("s2.jsonl")).unwrap();
        // Stessa sessione dell'app e dopo un riavvio: il prompt resta, senza testo.
        for cache in [&mut cache, &mut Cache::default()] {
            let (scan, _) = update(cache, &projects, r"C:\work\proj", &store);
            let report = build_report(&scan.records, &scan.samples);
            assert_eq!(report.total_prompts, 3);
            assert_eq!(report.repeated[0].missing_sessions, vec!["s2"]);
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn unchanged_transcripts_are_not_read_again_and_changes_are_picked_up() {
        let root = temp_dir("incremental");
        let projects = root.join("projects");
        let file = projects.join("C--work-proj").join("s1.jsonl");
        write_transcript(&file, &[user("primo prompt"), assistant("m1", "claude-x", "risposta", 3)]);
        let store = root.join("spritzer").join("prompt-history.json");
        let mut cache = Cache::default();
        update(&mut cache, &projects, r"C:\work\proj", &store).1.unwrap();
        std::fs::remove_file(&store).unwrap();
        let (same, _) = update(&mut cache, &projects, r"C:\work\proj", &store);
        assert_eq!((same.records.len(), same.samples.len()), (1, 1));
        assert!(!store.exists(), "niente di cambiato, niente scritture");
        write_transcript(&file, &[user("primo prompt"), assistant("m1", "claude-x", "risposta", 3), user("secondo prompt")]);
        let (next, _) = update(&mut cache, &projects, r"C:\work\proj", &store);
        assert_eq!((next.records.len(), next.samples.len()), (2, 1));
        assert!(store.exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn other_workspaces_are_kept_and_cited_files_are_not_written() {
        let root = temp_dir("workspaces");
        let projects = root.join("projects");
        write_transcript(&projects.join("C--work-a").join("a.jsonl"), &[user("collegati a postgres://u:segretissimo@host/db")]);
        write_transcript(&projects.join("C--work-b").join("b.jsonl"), &[user("sistema src/usage.rs")]);
        let store = root.join("spritzer").join("prompt-history.json");
        let mut cache = Cache::default();
        update(&mut cache, &projects, r"C:\work\a", &store).1.unwrap();
        let (b, _) = update(&mut cache, &projects, r"C:\work\b", &store);
        assert_eq!(b.records.len(), 1);
        assert_eq!(load_store(&store).unwrap().records.len(), 2);
        let disk = std::fs::read_to_string(&store).unwrap();
        assert!(!disk.contains("segretissimo") && !disk.contains("usage.rs"), "{disk}");
        let (b, _) = update(&mut Cache::default(), &projects, r"C:\work\b", &store);
        assert_eq!(b.records[0].files, vec!["src/usage.rs"], "i file si ricavano dal testo riletto");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Caso 5 di I-36: sui transcript dello studio (fino al 19 dicembre 2026) devono risultare
    /// 188 prompt scritti a mano in 42 sessioni (42 primi prompt). Si esegue a mano, perché
    /// dipende dai transcript presenti sulla macchina:
    /// `cargo test --lib study_transcripts -- --ignored --nocapture`.
    #[test]
    #[ignore = "legge i transcript reali dell'utente"]
    fn study_transcripts_count_188_handwritten_prompts_in_42_sessions() {
        let cwd = r"C:\Users\giova\Desktop\giuan-repos\spritzer";
        let Some(projects) = crate::boundary::system::usage::claude_projects_dir() else { return };
        let Some(dir) = project_dir(&projects, cwd) else {
            eprintln!("cartella dei transcript dello studio non trovata");
            return;
        };
        // 2026-12-20T00:00:00Z: i transcript successivi sono di dopo lo studio.
        let cutoff = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_797_724_800);
        let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_file() && p.extension().is_some_and(|x| x == "jsonl"))
            .filter(|p| std::fs::metadata(p).and_then(|m| m.modified()).is_ok_and(|t| t < cutoff))
            .collect();
        files.sort();
        let mut total = 0;
        let mut sessions = 0;
        for p in files {
            let scan = scan_file(&p, cwd);
            total += scan.records.len();
            if scan.records.iter().any(|r| r.first) {
                sessions += 1;
            }
        }
        assert_eq!((total, sessions), (188, 42));
    }
}
