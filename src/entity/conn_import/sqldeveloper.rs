//! Parser di `connections.json` di Oracle SQL Developer (configurazione locale o file esportato).
//!
//! Struttura: `{"connections":[{"name":"...","info":{...}}]}`. In `info`: `RaptorConnectionType`
//! (motore), `hostname`, `port`, `serviceName` o `sid`, `user`, `role`, `OS_AUTHENTICATION`,
//! `SavePassword`, `password` (cifrata), `customUrl` (JDBC, usato come ripiego), e il colore
//! dell'etichetta in `Connection-Color-For-Editors`.

use super::{Imported, Secrets, decrypt, java_color};
use crate::entity::conn_transfer::SqlExport;
use crate::entity::sql::{Auth, Engine, SqlConnection};
use serde_json::Value;

/// Stringa di un campo di `info` (anche se salvato come numero o booleano).
fn field(info: &Value, key: &str) -> String {
    match info.get(key) {
        Some(Value::String(s)) => s.trim().to_string(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Bool(b)) => b.to_string(),
        _ => String::new(),
    }
}

/// Motore da `RaptorConnectionType` (o dal sottoprotocollo JDBC di `customUrl` come ripiego).
fn engine_of(info: &Value) -> Engine {
    let raw = field(info, "RaptorConnectionType");
    if let Some(e) = Engine::from_id(&raw) {
        return e;
    }
    match raw.to_ascii_lowercase().as_str() {
        "oracle" => Engine::Oracle,
        "sqlserver" | "microsoft sql server" => Engine::SqlServer,
        "postgresql" | "postgres" => Engine::Postgres,
        "mysql" | "mariadb" => Engine::MySql,
        _ => {
            // Ripiego: `jdbc:<sub>:...`.
            let url = field(info, "customUrl").to_ascii_lowercase();
            let sub = url.strip_prefix("jdbc:").and_then(|s| s.split(':').next()).unwrap_or("");
            Engine::from_id(sub).unwrap_or(Engine::Oracle)
        }
    }
}

/// `host`, `porta`, `servizio` da un URL JDBC Oracle `jdbc:oracle:thin:@//host:port/service`
/// (o `@host:port:SID` → il servizio resta vuoto, il SID lo mette chi chiama). Ripiego quando i
/// campi singoli mancano.
fn from_jdbc(url: &str) -> (String, u16, String) {
    let at = match url.find('@') {
        Some(i) => url[i + 1..].trim(),
        None => return (String::new(), 0, String::new()),
    };
    let rest = at.strip_prefix("//").unwrap_or(at);
    // host:port/service  oppure  host:port:sid
    let (hostport, tail) = match rest.split_once('/') {
        Some((hp, s)) => (hp, s.to_string()),
        None => (rest, String::new()),
    };
    let mut host = hostport;
    let mut port = 0;
    let mut service = tail;
    if let Some((h, pt)) = hostport.split_once(':') {
        host = h;
        // pt può essere "port" o "port:SID".
        match pt.split_once(':') {
            Some((p, sid)) => {
                port = p.parse().unwrap_or(0);
                if service.is_empty() {
                    service = sid.to_string();
                }
            }
            None => port = pt.parse().unwrap_or(0),
        }
    }
    (host.trim().to_string(), port, service.trim().to_string())
}

pub fn parse(text: &str, secrets: Secrets) -> Result<Imported, String> {
    let root: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| crate::entity::i18n::fill("file di SQL Developer non valido: {}", &[&e.to_string()]))?;
    let list = root.get("connections").and_then(Value::as_array).ok_or_else(|| crate::entity::i18n::tr("file di SQL Developer senza «connections»").to_string())?;
    let mut out = Imported::default();
    for item in list {
        let info = item.get("info").unwrap_or(&Value::Null);
        let name = {
            let n = item.get("name").and_then(Value::as_str).unwrap_or("").trim();
            if n.is_empty() { field(info, "ConnName") } else { n.to_string() }
        };
        if name.is_empty() {
            continue;
        }
        let engine = engine_of(info);
        let (mut server, mut port, mut service) = (field(info, "hostname"), field(info, "port").parse().unwrap_or(0), field(info, "serviceName"));
        let mut sid = field(info, "sid");
        if server.is_empty() {
            let (h, p, s) = from_jdbc(&field(info, "customUrl"));
            server = h;
            if port == 0 {
                port = p;
            }
            if service.is_empty() && sid.is_empty() {
                service = s;
            }
        }
        // Per Oracle: serviceName -> database, sid -> sid. Per gli altri: solo database.
        let (database, sid) = if engine == Engine::Oracle {
            (service, std::mem::take(&mut sid))
        } else {
            (if service.is_empty() { field(info, "databaseName") } else { service }, String::new())
        };
        let user = field(info, "user");
        let auth = if field(info, "OS_AUTHENTICATION").eq_ignore_ascii_case("true") {
            Auth::Integrated
        } else if user.is_empty() {
            Auth::None
        } else {
            Auth::Password
        };
        let mut conn = SqlConnection {
            name,
            engine: engine.profile().id.to_string(),
            server,
            port,
            database,
            sid,
            user: user.clone(),
            auth,
            color: field(info, "Connection-Color-For-Editors").parse::<i64>().map(java_color).unwrap_or_default(),
            ..Default::default()
        };
        conn.options = engine.profile().suggested.iter().map(|s| s.to_string()).collect();
        // Password: locale (chiave da db.system.id) o da file esportato (password dell'utente).
        let stored = field(info, "password");
        let (password, failed) = if stored.is_empty() || auth != Auth::Password {
            (None, false)
        } else {
            let p = secrets.sqldev_id.and_then(|id| decrypt::sqldev_local(&stored, id)).or_else(|| secrets.user_password.and_then(|pw| decrypt::sqldev_exported(&stored, pw)));
            let failed = p.is_none();
            (p, failed)
        };
        if failed {
            out.undecrypted += 1;
        }
        out.sql.push(SqlExport { conn, password });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oracle_service_e_colore() {
        let json = r#"{"connections":[{"name":"PROD","info":{
            "RaptorConnectionType":"Oracle","hostname":"db.local","port":"1521",
            "serviceName":"ORCLPDB","user":"scott","OS_AUTHENTICATION":"false",
            "Connection-Color-For-Editors":"-65536"}}]}"#;
        let r = parse(json, Secrets::default()).unwrap();
        assert_eq!(r.sql.len(), 1);
        let c = &r.sql[0].conn;
        assert_eq!(c.name, "PROD");
        assert_eq!(c.engine, "oracle");
        assert_eq!(c.server, "db.local");
        assert_eq!(c.port, 1521);
        assert_eq!(c.database, "ORCLPDB");
        assert_eq!(c.user, "scott");
        assert_eq!(c.auth, Auth::Password);
        assert_eq!(c.color, "#ff0000");
        assert!(r.sql[0].password.is_none() && r.undecrypted == 0);
    }

    #[test]
    fn oracle_con_sid_e_os_auth() {
        let json = r#"{"connections":[{"name":"SID1","info":{
            "RaptorConnectionType":"Oracle","hostname":"h","port":"1522","sid":"AMCHR",
            "OS_AUTHENTICATION":"true"}}]}"#;
        let c = &parse(json, Secrets::default()).unwrap().sql[0].conn;
        assert_eq!(c.sid, "AMCHR");
        assert!(c.database.is_empty());
        assert_eq!(c.auth, Auth::Integrated);
    }

    #[test]
    fn ripiego_su_jdbc_url() {
        let json = r#"{"connections":[{"name":"URL","info":{
            "RaptorConnectionType":"Oracle","user":"u",
            "customUrl":"jdbc:oracle:thin:@//cres-db:1539/SRV1"}}]}"#;
        let c = &parse(json, Secrets::default()).unwrap().sql[0].conn;
        assert_eq!(c.server, "cres-db");
        assert_eq!(c.port, 1539);
        assert_eq!(c.database, "SRV1");
    }

    #[test]
    fn password_non_decifrabile_conta_ma_non_blocca() {
        let json = r#"{"connections":[{"name":"X","info":{
            "RaptorConnectionType":"Oracle","hostname":"h","user":"u",
            "SavePassword":"true","password":"bm9uLXZhbGlkbw=="}}]}"#;
        let r = parse(json, Secrets { sqldev_id: Some("id-qualsiasi"), ..Default::default() }).unwrap();
        assert_eq!(r.sql.len(), 1);
        assert!(r.sql[0].password.is_none());
        assert_eq!(r.undecrypted, 1);
    }
}
