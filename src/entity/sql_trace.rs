//! Traccia delle connessioni SQL: cosa fa lo strato SQL (avvio dei thread, download del driver,
//! avvio dell'helper di Oracle, login, query, catalogo, annullamenti, chiusure, errori), con
//! l'ora locale e la durata. La scrive il boundary (src/boundary/system/sql_trace.rs) in un
//! anello in memoria e in un file di log; la mostra la scheda «Traccia» del pannello SQL.
//!
//! Qui solo la parte pura: voci, anello, formattazione di ore, durate, dimensioni e numeri, e il
//! riassunto **senza segreti** di una stringa di connessione (host, porta, SID, servizio, utente).

use crate::entity::sql::{ORACLE_NET_SCHEME, elapsed_label, parse_attrs};
use std::collections::VecDeque;

/// Voci tenute in memoria al massimo.
pub const CAPACITY: usize = 1000;

/// Una voce della traccia.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// Millisecondi dall'epoca Unix, già nell'ora locale (UTC + scarto del fuso).
    pub local_ms: i64,
    /// Nome della connessione (vuoto se non c'entra una connessione).
    pub conn: String,
    /// Cosa è successo, già ripulito delle password.
    pub text: String,
    /// Durata dell'operazione, se ne ha una.
    pub ms: Option<u128>,
    pub error: bool,
}

impl Entry {
    /// Riga per la scheda «Traccia»: `17:42:03.120  prod  login … · 2,30 s`.
    pub fn line(&self, decimal_comma: bool) -> String {
        self.format(clock(self.local_ms), decimal_comma)
    }

    /// Riga per il file di log, con la data: `2026-12-15 17:42:03.120  prod  …`.
    pub fn log_line(&self) -> String {
        let (y, m, d) = civil(self.local_ms.div_euclid(86_400_000));
        self.format(format!("{y:04}-{m:02}-{d:02} {}", clock(self.local_ms)), false)
    }

    fn format(&self, when: String, comma: bool) -> String {
        let mut s = when;
        s.push_str("  ");
        if !self.conn.is_empty() {
            s.push_str(&self.conn);
            s.push_str("  ");
        }
        if self.error {
            s.push_str("✕ ");
        }
        // Una riga sola: gli a capo dei messaggi del driver diventano « ⏎ ».
        s.push_str(&self.text.trim().replace("\r\n", "\n").replace('\n', " ⏎ "));
        if let Some(ms) = self.ms {
            s.push_str(" · ");
            s.push_str(&elapsed_label(ms, comma));
        }
        s
    }
}

/// Ora del giorno `HH:MM:SS.mmm` da millisecondi locali dall'epoca.
pub fn clock(local_ms: i64) -> String {
    let day = local_ms.rem_euclid(86_400_000);
    let (h, m, s, ms) = (day / 3_600_000, day / 60_000 % 60, day / 1000 % 60, day % 1000);
    format!("{h:02}:{m:02}:{s:02}.{ms:03}")
}

/// Data (anno, mese, giorno) dai giorni dall'epoca Unix (calendario gregoriano).
pub fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = (if mp < 10 { mp + 3 } else { mp - 9 }) as u32;
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d)
}

/// Anello delle ultime [`CAPACITY`] voci; `generation` cambia a ogni aggiunta (la UI rilegge
/// solo allora).
#[derive(Clone, Debug, Default)]
pub struct Log {
    entries: VecDeque<Entry>,
    generation: u64,
}

impl Log {
    pub fn push(&mut self, e: Entry) {
        if self.entries.len() >= CAPACITY {
            self.entries.pop_front();
        }
        self.entries.push_back(e);
        self.generation += 1;
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn entries(&self) -> impl Iterator<Item = &Entry> {
        self.entries.iter()
    }

}

/// Numero con le migliaia separate da uno spazio: `4 200`, `1 250 000`.
pub fn count(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(' ');
        }
        out.push(c);
    }
    out
}

/// Dimensione leggibile: `850 B`, `12 KB`, `2,5 MB`.
pub fn size(bytes: u64, decimal_comma: bool) -> String {
    let s = if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1 << 20 {
        format!("{} KB", bytes.div_ceil(1024))
    } else {
        format!("{:.1} MB", bytes as f64 / (1 << 20) as f64)
    };
    if decimal_comma { s.replace('.', ",") } else { s }
}

/// Riassunto di una stringa di connessione per la traccia, **senza segreti**: per Oracle (helper
/// .NET) host, porta, SID o servizio e utente; per SQLite il file; per ODBC driver o DSN,
/// server, porta, database e utente. Password, token e opzioni non compaiono mai.
pub fn endpoint(cs: &str) -> String {
    if let Some(path) = crate::entity::sql_catalog::sqlite_path(cs) {
        return format!("SQLite {path}");
    }
    let oracle = cs.strip_prefix(ORACLE_NET_SCHEME);
    let attrs = parse_attrs(oracle.unwrap_or(cs));
    let get = |k: &str| attrs.iter().find(|(a, _)| a.eq_ignore_ascii_case(k)).map(|(_, v)| v.trim()).filter(|v| !v.is_empty());
    let mut parts: Vec<String> = Vec::new();
    if oracle.is_some() || get("DBQ").is_some_and(|d| d.contains("DESCRIPTION")) {
        let ds = get("DS").or_else(|| get("DBQ")).unwrap_or("");
        parts.push(oracle_target(ds));
    } else {
        if let Some(d) = get("Driver") {
            parts.push(d.trim_start_matches('{').trim_end_matches('}').to_string());
        } else if let Some(d) = get("DSN") {
            parts.push(format!("DSN {d}"));
        }
        let server = ["Server", "Host", "Servername", "DBQ", "Data Source", "Address"].iter().find_map(|k| get(k));
        if let Some(s) = server {
            match get("Port") {
                Some(p) => parts.push(format!("{s}:{p}")),
                None => parts.push(s.to_string()),
            }
        }
        if let Some(db) = ["Database", "Initial Catalog", "Catalog"].iter().find_map(|k| get(k)) {
            parts.push(format!("db {db}"));
        }
    }
    if let Some(u) = ["UID", "User", "User ID", "Username"].iter().find_map(|k| get(k)) {
        parts.push(crate::entity::i18n::fill("utente {}", &[u]));
    }
    parts.retain(|p| !p.is_empty());
    crate::entity::sql::scrub_secrets(&parts.join(" "))
}

/// Destinazione Oracle leggibile da un descrittore `(DESCRIPTION=…(HOST=h)(PORT=p)…(SID=s))` o
/// da `host:porta/servizio`: `h:p SID s`, `h:p servizio x`.
fn oracle_target(ds: &str) -> String {
    let ds = ds.trim();
    if ds.starts_with('(') {
        let up = ds.to_ascii_uppercase();
        let val = |k: &str| {
            let key = format!("({k}=");
            up.find(&key).map(|i| {
                let start = i + key.len();
                let end = ds[start..].find(')').map_or(ds.len(), |e| start + e);
                ds[start..end].trim().to_string()
            })
        };
        let mut s = val("HOST").unwrap_or_default();
        if let Some(p) = val("PORT") {
            s.push(':');
            s.push_str(&p);
        }
        if let Some(sid) = val("SID") {
            s.push_str(&format!(" SID {sid}"));
        } else if let Some(svc) = val("SERVICE_NAME") {
            s.push_str(&format!(" {}", crate::entity::i18n::fill("servizio {}", &[&svc])));
        }
        return s;
    }
    let ds = ds.trim_start_matches("//");
    match ds.split_once('/') {
        Some((hp, svc)) if !svc.is_empty() => format!("{hp} {}", crate::entity::i18n::fill("servizio {}", &[svc])),
        _ => ds.trim_end_matches('/').to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_and_dates() {
        assert_eq!(clock(0), "00:00:00.000");
        // 2025-12-15 17:42:03.120
        let days = 20_437i64;
        assert_eq!(civil(days), (2025, 12, 15));
        assert_eq!(civil(0), (1970, 1, 1));
        assert_eq!(civil(19_782), (2024, 2, 29));
        let ms = days * 86_400_000 + ((17 * 60 + 42) * 60 + 3) * 1000 + 120;
        assert_eq!(clock(ms), "17:42:03.120");
        let e = Entry { local_ms: ms, conn: "prod".into(), text: "login\n10.0.16.79".into(), ms: Some(2300), error: false };
        assert_eq!(e.line(true), "17:42:03.120  prod  login ⏎ 10.0.16.79 · 2,30 s");
        assert_eq!(e.log_line(), "2025-12-15 17:42:03.120  prod  login ⏎ 10.0.16.79 · 2.30 s");
        let err = Entry { conn: String::new(), error: true, ms: None, text: "rifiutata".into(), ..e };
        assert_eq!(err.line(true), "17:42:03.120  ✕ rifiutata");
    }

    #[test]
    fn ring_keeps_the_last_entries() {
        let mut log = Log::default();
        assert_eq!(log.entries().count(), 0);
        for i in 0..CAPACITY + 5 {
            log.push(Entry { local_ms: i as i64, conn: String::new(), text: i.to_string(), ms: None, error: false });
        }
        assert_eq!(log.entries().count(), CAPACITY);
        assert_eq!(log.entries().next().map(|e| e.text.as_str()), Some("5"));
        assert_eq!(log.generation(), (CAPACITY + 5) as u64);
    }

    #[test]
    fn numbers_and_sizes() {
        assert_eq!(count(0), "0");
        assert_eq!(count(350), "350");
        assert_eq!(count(4200), "4 200");
        assert_eq!(count(1_250_000), "1 250 000");
        assert_eq!(size(850, true), "850 B");
        assert_eq!(size(12 * 1024 - 5, true), "12 KB");
        assert_eq!(size(2_621_440, true), "2,5 MB");
        assert_eq!(size(2_621_440, false), "2.5 MB");
    }

    #[test]
    fn endpoints_never_show_secrets() {
        let o = "oracle-net:DS=(DESCRIPTION=(ADDRESS=(PROTOCOL=TCP)(HOST=10.0.16.79)(PORT=1521))(CONNECT_DATA=(SID=AMCHR)));UID=AREAS;PWD={Segreta;1}";
        assert_eq!(endpoint(o), "10.0.16.79:1521 SID AMCHR utente AREAS");
        assert_eq!(endpoint("oracle-net:DS=db.lan:1521/ORCLPDB;UID=u"), "db.lan:1521 servizio ORCLPDB utente u");
        assert_eq!(endpoint("oracle-net:DS=db.lan:1521"), "db.lan:1521");
        let odbc = "Driver={ODBC Driver 18 for SQL Server};Server=db.lan,1433;Database=Vendite;UID=sa;PWD=x;Encrypt=yes";
        assert_eq!(endpoint(odbc), "ODBC Driver 18 for SQL Server db.lan,1433 db Vendite utente sa");
        assert_eq!(endpoint("DSN=prod;Pwd=abc"), "DSN prod");
        assert_eq!(endpoint("Driver={PostgreSQL Unicode(x64)};Server=pg;Port=5432;Database=app"), "PostgreSQL Unicode(x64) pg:5432 db app");
        assert_eq!(endpoint("sqlite:C:\\dati\\app.db"), "SQLite C:\\dati\\app.db");
        let ora_odbc = "Driver={Oracle in OraClient19Home1};DBQ=(DESCRIPTION=(ADDRESS=(PROTOCOL=TCP)(HOST=h)(PORT=1)))(CONNECT_DATA=(SERVICE_NAME=s)));UID=u;PWD=p";
        assert_eq!(endpoint(ora_odbc), "h:1 servizio s utente u");
        assert!(!endpoint("Driver={x};Password=segreta;UID=u").contains("segreta"));
    }
}
