//! Parser di `data-sources.json` di DBeaver (in chiaro) con utente e password presi da
//! `credentials-config.json` (cifrato, decifrato in [`super::decrypt`]).
//!
//! `data-sources.json`: `{"folders":{...},"connections":{"<id>":{"provider","name",
//! "configuration":{"host","port","database","url","provider-properties":{...}}}}}`.
//! `credentials-config.json` (decifrato): `{"<id>":{"#connection":{"user":"...","password":"..."}}}`.

use super::{Imported, Secrets, decrypt};
use crate::entity::conn_transfer::SqlExport;
use crate::entity::sql::{Auth, Engine, SqlConnection};
use serde_json::Value;

/// Motore dal `provider` di DBeaver.
fn engine_of(provider: &str, driver: &str) -> Engine {
    match provider.to_ascii_lowercase().as_str() {
        "oracle" => Engine::Oracle,
        "postgresql" | "postgres" => Engine::Postgres,
        "mysql" | "mariadb" => Engine::MySql,
        "sqlite" => Engine::Sqlite,
        "sqlserver" | "mssql" => Engine::SqlServer,
        "snowflake" => Engine::Snowflake,
        "databricks" => Engine::Databricks,
        _ => Engine::from_id(provider).unwrap_or_else(|| Engine::from_driver(driver)),
    }
}

fn s(v: &Value, key: &str) -> String {
    match v.get(key) {
        Some(Value::String(x)) => x.trim().to_string(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

pub fn parse(text: &str, secrets: Secrets) -> Result<Imported, String> {
    let root: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| crate::entity::i18n::fill("file di DBeaver non valido: {}", &[&e.to_string()]))?;
    let conns = root.get("connections").and_then(Value::as_object).ok_or_else(|| crate::entity::i18n::tr("file di DBeaver senza «connections»").to_string())?;
    // Credenziali decifrate: id -> {"#connection": {user, password}}.
    let creds: Option<Value> = secrets.dbeaver_creds.and_then(decrypt::dbeaver_credentials).and_then(|j| serde_json::from_str(&j).ok());
    let cred_of = |id: &str, field: &str| creds.as_ref().and_then(|c| c.get(id)).and_then(|c| c.get("#connection")).map(|c| s(c, field)).filter(|v| !v.is_empty());

    let mut out = Imported::default();
    for (id, c) in conns {
        let name = s(c, "name");
        if name.is_empty() {
            continue;
        }
        let engine = engine_of(&s(c, "provider"), &s(c, "driver"));
        let cfg = c.get("configuration").unwrap_or(&Value::Null);
        let props = cfg.get("provider-properties").unwrap_or(&Value::Null);
        let server = s(cfg, "host");
        let port = s(cfg, "port").parse().unwrap_or(0);
        let db = s(cfg, "database");
        // Oracle: SID o servizio secondo `@dbeaver-sid-service@`.
        let (database, sid) = if engine == Engine::Oracle {
            if s(props, "@dbeaver-sid-service@").eq_ignore_ascii_case("SID") {
                (String::new(), db)
            } else {
                (db, String::new())
            }
        } else {
            (db, String::new())
        };
        let user = cred_of(id, "user").unwrap_or_else(|| s(cfg, "user"));
        let auth = if engine == Engine::Sqlite || (user.is_empty() && s(cfg, "auth-model").contains("native")) {
            Auth::None
        } else {
            Auth::Password
        };
        let mut conn = SqlConnection {
            name,
            group: s(c, "folder"),
            engine: engine.profile().id.to_string(),
            server: if engine == Engine::Sqlite { s(cfg, "database") } else { server },
            port,
            database: if engine == Engine::Sqlite { String::new() } else { database },
            sid,
            user,
            auth,
            ..Default::default()
        };
        conn.options = engine.profile().suggested.iter().map(|x| x.to_string()).collect();
        let password = if auth == Auth::Password { cred_of(id, "password") } else { None };
        // DBeaver dice `save-password`: se era salvata ma non l'abbiamo, contala come non decifrata.
        if conn.auth == Auth::Password && c.get("save-password").and_then(Value::as_bool).unwrap_or(false) && password.is_none() {
            out.undecrypted += 1;
        }
        out.sql.push(SqlExport { conn, password });
    }
    out.sql.sort_by_key(|e| e.conn.name.to_lowercase());
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::conn_import::decrypt::tests_support::encrypt_dbeaver;

    #[test]
    fn oracle_servizio_e_postgres() {
        let json = r#"{"folders":{},"connections":{
            "ora-1":{"provider":"oracle","name":"ORA","configuration":{"host":"h1","port":"1521","database":"SRV","provider-properties":{"@dbeaver-sid-service@":"SERVICE"}}},
            "pg-1":{"provider":"postgresql","name":"PG","configuration":{"host":"h2","port":"5432","database":"app"}}}}"#;
        let r = parse(json, Secrets::default()).unwrap();
        assert_eq!(r.sql.len(), 2);
        let ora = r.sql.iter().find(|e| e.conn.name == "ORA").unwrap();
        assert_eq!(ora.conn.engine, "oracle");
        assert_eq!(ora.conn.database, "SRV");
        assert!(ora.conn.sid.is_empty());
        let pg = r.sql.iter().find(|e| e.conn.name == "PG").unwrap();
        assert_eq!(pg.conn.engine, "postgres");
        assert_eq!(pg.conn.port, 5432);
    }

    #[test]
    fn oracle_sid() {
        let json = r#"{"connections":{"o":{"provider":"oracle","name":"O","configuration":{"host":"h","database":"XE","provider-properties":{"@dbeaver-sid-service@":"SID"}}}}}"#;
        let c = &parse(json, Secrets::default()).unwrap().sql[0].conn;
        assert_eq!(c.sid, "XE");
        assert!(c.database.is_empty());
    }

    #[test]
    fn utente_e_password_dalle_credenziali() {
        let json = r#"{"connections":{"c1":{"provider":"postgresql","name":"P","save-password":true,"configuration":{"host":"h","port":"5432"}}}}"#;
        let creds = encrypt_dbeaver(r##"{"c1":{"#connection":{"user":"scott","password":"tiger"}}}"##);
        let r = parse(json, Secrets { dbeaver_creds: Some(&creds), ..Default::default() }).unwrap();
        assert_eq!(r.sql[0].conn.user, "scott");
        assert_eq!(r.sql[0].password.as_deref(), Some("tiger"));
        assert_eq!(r.undecrypted, 0);
    }

    #[test]
    fn sqlite_senza_credenziali() {
        let json = r#"{"connections":{"s":{"provider":"sqlite","name":"S","configuration":{"database":"C:/data/app.db"}}}}"#;
        let c = &parse(json, Secrets::default()).unwrap().sql[0].conn;
        assert_eq!(c.engine, "sqlite");
        assert_eq!(c.server, "C:/data/app.db");
        assert_eq!(c.auth, Auth::None);
    }
}
