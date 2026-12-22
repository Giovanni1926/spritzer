//! Consumo della finestra di 5 ore dai transcript di Claude Code (#157) e storico del rapporto
//! in `%LOCALAPPDATA%\spritzer\quota-ratio.json`.
//!
//! Si leggono tutti i `.jsonl` sotto `projects` (anche quelli dei subagent: consumano lo stesso
//! limite), saltando i file non modificati dopo l'inizio della finestra. La lettura è lenta:
//! va chiamata da un thread.

use super::usage::{MsgUsage, claude_price, parse_rfc3339};
use crate::entity::prompt::estimate::{ApiRates, DEFAULT_CACHE_READ_RATIO};
use crate::entity::prompt::window_quota::{RatioStore, UsageEntry, window_weight};
use serde_json::Value;
use std::collections::HashMap;
use std::io::{self, BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Profondità massima sotto `projects` (progetto, sessione, subagents, e un livello di scorta).
const MAX_DEPTH: u32 = 4;

/// Rapporto di prezzo della rilettura dalla cache rispetto all'input.
pub fn cache_ratio(model: &str) -> f64 {
    claude_price(model).map_or(DEFAULT_CACHE_READ_RATIO, |p| ApiRates::new(p.input, p.cache_read).cache_read_ratio())
}

/// Token in equivalenti di input, con i rapporti di prezzo del listino.
pub fn weight(model: &str, input: u64, write_5m: u64, write_1h: u64, cache_read: u64, output: u64) -> f64 {
    let out = claude_price(model).filter(|p| p.input > 0.0).map_or(5.0, |p| p.output / p.input);
    input as f64 + write_5m as f64 * 1.25 + write_1h as f64 * 2.0 + cache_read as f64 * cache_ratio(model) + output as f64 * out
}

/// Il messaggio `assistant` con consumo di una riga di transcript.
fn entry(line: &str) -> Option<UsageEntry> {
    if !line.contains("\"usage\"") {
        return None;
    }
    let v: Value = serde_json::from_str(line).ok()?;
    let msg = &v["message"];
    let model = msg["model"].as_str().unwrap_or_default();
    if v["type"] != "assistant" || !msg["usage"].is_object() || model.starts_with('<') {
        return None;
    }
    let u = MsgUsage::from_json(&msg["usage"]);
    let key = msg["id"].as_str().or(v["requestId"].as_str()).or(v["uuid"].as_str())?.to_string();
    let at = parse_rfc3339(v["timestamp"].as_str()?)?;
    Some(UsageEntry { key, at, weight: weight(model, u.input, u.cache_5m, u.cache_1h, u.cache_read, u.output) })
}

struct FileUsage {
    len: u64,
    modified: SystemTime,
    /// Inizio della finestra con cui il file è stato letto.
    start: i64,
    entries: Vec<UsageEntry>,
}

/// File già letti: finché non cambiano non si rileggono.
#[derive(Default)]
pub struct Cache {
    files: HashMap<PathBuf, FileUsage>,
}

/// Token pesati di tutti i transcript sotto `projects` da `start` (secondi Unix) in poi.
pub fn scan_window(projects: &Path, start: i64, cache: &mut Cache) -> f64 {
    let mut seen = Vec::new();
    walk(projects, 0, start, cache, &mut seen);
    cache.files.retain(|p, _| seen.contains(p));
    window_weight(cache.files.values().flat_map(|f| &f.entries), start)
}

fn walk(dir: &Path, depth: u32, start: i64, cache: &mut Cache, seen: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let Ok(kind) = e.file_type() else { continue };
        let path = e.path();
        if kind.is_dir() {
            if depth < MAX_DEPTH {
                walk(&path, depth + 1, start, cache, seen);
            }
            continue;
        }
        if path.extension().is_none_or(|x| x != "jsonl") {
            continue;
        }
        let Ok(meta) = e.metadata() else { continue };
        let Ok(modified) = meta.modified() else { continue };
        if modified.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64) < start {
            continue;
        }
        let len = meta.len();
        let fresh = cache.files.get(&path).is_some_and(|f| f.len == len && f.modified == modified && f.start <= start);
        if !fresh {
            let Some(entries) = read(&path, start) else { continue };
            cache.files.insert(path.clone(), FileUsage { len, modified, start, entries });
        }
        seen.push(path);
    }
}

fn read(path: &Path, start: i64) -> Option<Vec<UsageEntry>> {
    let mut reader = BufReader::new(std::fs::File::open(path).ok()?);
    let (mut line, mut out) = (Vec::new(), Vec::new());
    loop {
        line.clear();
        if reader.read_until(b'\n', &mut line).ok()? == 0 {
            return Some(out);
        }
        out.extend(entry(&String::from_utf8_lossy(&line)).filter(|e| e.at >= start));
    }
}

/// File dello storico del rapporto.
pub fn store_path() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("spritzer").join("quota-ratio.json"))
}

/// Storico salvato; vuoto se il file manca o non si legge.
pub fn load_from(path: &Path) -> RatioStore {
    std::fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// Scrittura atomica: file temporaneo nella stessa cartella + rename.
pub fn save_to(path: &Path, store: &RatioStore) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec(store)?)?;
    std::fs::rename(tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::prompt::estimate::QuotaSample;
    use crate::entity::prompt::window_quota::{Plan, window_sample};

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("spritzer-quota-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn line(id: &str, time: &str, input: u64) -> String {
        format!(
            r#"{{"type":"assistant","timestamp":"{time}","requestId":"r-{id}","message":{{"id":"{id}","model":"claude-opus-5-5","usage":{{"input_tokens":{input},"output_tokens":0}}}}}}"#
        ) + "\n"
    }

    #[test]
    fn ratio_from_known_transcripts_and_percent() {
        let dir = temp("scan");
        let session = dir.join("proj").join("s1");
        std::fs::create_dir_all(session.join("subagents")).unwrap();
        let (old, new) = ("2026-01-01T09:59:59.000Z", "2026-01-01T10:00:01.000Z");
        let start = parse_rfc3339("2026-01-01T10:00:00Z").unwrap();
        // Messaggio ripetuto su due righe e in un altro file; uno prima della finestra.
        let main = line("m1", new, 1000) + &line("m1", new, 1000) + &line("m0", old, 9999);
        std::fs::write(dir.join("proj").join("s1.jsonl"), main).unwrap();
        std::fs::write(session.join("subagents").join("agent-a.jsonl"), line("m2", new, 3000) + &line("m1", new, 1000)).unwrap();
        std::fs::write(session.join("note.txt"), line("m3", new, 500)).unwrap();
        let mut cache = Cache::default();
        let weight = scan_window(&dir, start, &mut cache);
        assert_eq!(weight, 4000.0);
        assert_eq!(scan_window(&dir, start, &mut cache), 4000.0, "dalla cache");
        let mut store = RatioStore { claude_window: window_sample(weight, 8.0), ..Default::default() };
        assert!((store.estimate(Plan::Claude).unwrap().percent_per_token - 0.002).abs() < 1e-12);
        store.claude_window = window_sample(weight, 0.0);
        assert_eq!(store.estimate(Plan::Claude), None);
        // File fermi da prima dell'inizio della finestra: saltati.
        let later = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs() as i64 + 3600;
        assert_eq!(scan_window(&dir, later, &mut cache), 0.0);
        assert!(cache.files.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn weight_follows_price_list() {
        // Opus 5.5: uscita 5 volte l'input, cache letta 0,05, scrittura 1,25 o 2.
        assert!((weight("claude-opus-5-5", 100, 100, 100, 100, 100) - (100.0 + 125.0 + 200.0 + 5.0 + 500.0)).abs() < 1e-9);
    }

    #[test]
    fn store_is_read_back_from_disk() {
        let dir = temp("store");
        let path = dir.join("sub").join("quota-ratio.json");
        assert_eq!(load_from(&path), RatioStore::default());
        let mut store = RatioStore { claude_window: Some(QuotaSample::new(4000.0, 8.0)), ..Default::default() };
        store.push_live(Plan::Codex, QuotaSample::new(10.0, 1.0));
        save_to(&path, &store).unwrap();
        assert_eq!(load_from(&path), store);
        std::fs::write(&path, "rotto").unwrap();
        assert_eq!(load_from(&path), RatioStore::default());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
