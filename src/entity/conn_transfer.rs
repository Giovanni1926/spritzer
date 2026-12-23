//! File di esportazione delle connessioni (`.spritzer-connections`): connessioni SQL e SSH in
//! chiaro, password SQL cifrate una per una con una password scelta da chi esporta.
//!
//! Cifratura: chiave AES-256 derivata dalla password con PBKDF2-HMAC-SHA256 (sale casuale di 16
//! byte, iterazioni scritte nel file), AES-256-GCM con nonce casuale di 12 byte per ogni password
//! e il nome della connessione come dato associato (una password non si può spostare su un'altra
//! connessione senza che la decifratura fallisca). Un campo di controllo cifrato dice subito se
//! la password è giusta. Le crate (`aes-gcm`, `pbkdf2`, `sha2`) sono in Rust puro e già nel grafo
//! delle dipendenze del driver Oracle.
//!
//! Solo dati e calcolo: lettura e scrittura del file, Gestione credenziali e casualità le fa chi
//! chiama (src/control/app/conn_transfer.rs).

use crate::entity::sql::SqlConnection;
use crate::entity::ssh::SshConnection;
use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use serde::{Deserialize, Serialize};

/// Valore del campo `format`: riconosce il file.
pub const FORMAT: &str = "spritzer-connections";
/// Versione del formato scritta oggi; si leggono le versioni fino a questa.
pub const VERSION: u32 = 1;
/// Estensione proposta nella finestra di salvataggio.
pub const EXTENSION: &str = "spritzer-connections";
/// Iterazioni di PBKDF2 per i file nuovi (raccomandazione OWASP per HMAC-SHA256).
pub const KDF_ROUNDS: u32 = 600_000;
/// Iterazioni accettate in lettura: sotto è troppo debole, sopra un file ostile bloccherebbe l'app.
const MIN_ROUNDS: u32 = 10_000;
const MAX_ROUNDS: u32 = 10_000_000;
const KDF: &str = "pbkdf2-sha256";
const CIPHER: &str = "aes-256-gcm";
const SALT_LEN: usize = 16;
const NONCE_LEN: usize = 12;
/// Testo cifrato nel campo di controllo.
const CHECK_TEXT: &[u8] = b"spritzer";
const CHECK_AAD: &[u8] = b"spritzer:check";

/// Il file intero.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Bundle {
    pub format: String,
    pub version: u32,
    /// Parametri di cifratura: presenti solo se il file contiene password.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crypto: Option<Crypto>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sql: Vec<SqlEntry>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ssh: Vec<SshEntry>,
}

/// Parametri della cifratura delle password.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Crypto {
    pub kdf: String,
    pub rounds: u32,
    /// Sale in base64.
    pub salt: String,
    pub cipher: String,
    /// [`CHECK_TEXT`] cifrato: dice se la password è giusta prima di toccare le connessioni.
    pub check: Sealed,
}

/// Un testo cifrato con AES-256-GCM.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sealed {
    /// Nonce in base64.
    pub nonce: String,
    /// Testo cifrato con il tag, in base64.
    pub data: String,
}

/// Una connessione SQL con la sua password cifrata, se esportata.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SqlEntry {
    #[serde(flatten)]
    pub conn: SqlConnection,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password: Option<Sealed>,
}

/// Una connessione SSH con la sua password cifrata, se esportata.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SshEntry {
    #[serde(flatten)]
    pub conn: SshConnection,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password: Option<Sealed>,
}

/// Chiave derivata dalla password (resta solo in memoria).
pub struct Key([u8; 32]);

impl Key {
    /// Chiave da `password` e `salt` con `rounds` iterazioni di PBKDF2-HMAC-SHA256.
    pub fn derive(password: &str, salt: &[u8], rounds: u32) -> Key {
        Key(pbkdf2::pbkdf2_hmac_array::<sha2::Sha256, 32>(password.as_bytes(), salt, rounds))
    }

    fn cipher(&self) -> Aes256Gcm {
        Aes256Gcm::new_from_slice(&self.0).expect("chiave di 32 byte")
    }

    /// Cifra `plain` con il dato associato `aad` e il nonce `nonce` (casuale, mai riusato).
    pub fn seal(&self, aad: &[u8], plain: &[u8], nonce: [u8; NONCE_LEN]) -> Sealed {
        let data = self.cipher().encrypt(&Nonce::from(nonce), Payload { msg: plain, aad }).expect("AES-GCM non fallisce in cifratura");
        Sealed { nonce: B64.encode(nonce), data: B64.encode(data) }
    }

    /// Decifra; `Err` se la password è sbagliata o il testo è stato modificato.
    pub fn open(&self, aad: &[u8], s: &Sealed) -> Result<Vec<u8>, String> {
        let bad = || crate::entity::i18n::tr("password errata o file danneggiato").to_string();
        let nonce: [u8; NONCE_LEN] = B64.decode(&s.nonce).ok().and_then(|n| n.try_into().ok()).ok_or_else(bad)?;
        let data = B64.decode(&s.data).map_err(|_| bad())?;
        self.cipher().decrypt(&Nonce::from(nonce), Payload { msg: &data, aad }).map_err(|_| bad())
    }
}

/// Dato associato della password di una connessione SQL: il suo nome.
fn password_aad(name: &str) -> Vec<u8> {
    format!("spritzer:sql:{}", name.trim()).into_bytes()
}

/// Dato associato della password di una connessione SSH: il suo nome.
fn ssh_password_aad(name: &str) -> Vec<u8> {
    format!("spritzer:ssh:{}", name.trim()).into_bytes()
}

/// Una connessione SQL da esportare (o importata da un altro strumento) con la sua password in
/// chiaro, se presente.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SqlExport {
    pub conn: SqlConnection,
    pub password: Option<String>,
}

/// Una connessione SSH da esportare (o importata da un altro strumento) con la sua password in
/// chiaro, se presente.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SshExport {
    pub conn: SshConnection,
    pub password: Option<String>,
}

/// Costruisce il file. Con `password` (non vuota) le password delle connessioni vengono cifrate;
/// senza, si esportano solo le connessioni. `random` riempie un buffer di byte casuali.
pub fn build(sql: Vec<SqlExport>, ssh: Vec<SshExport>, password: Option<&str>, rounds: u32, random: &mut dyn FnMut(&mut [u8])) -> Bundle {
    let nonce = |random: &mut dyn FnMut(&mut [u8])| {
        let mut n = [0u8; NONCE_LEN];
        random(&mut n);
        n
    };
    let key_and_crypto = password.filter(|p| !p.is_empty()).map(|p| {
        let mut salt = [0u8; SALT_LEN];
        random(&mut salt);
        let key = Key::derive(p, &salt, rounds);
        let check = key.seal(CHECK_AAD, CHECK_TEXT, nonce(random));
        (key, Crypto { kdf: KDF.into(), rounds, salt: B64.encode(salt), cipher: CIPHER.into(), check })
    });
    let sql = sql
        .into_iter()
        .map(|e| {
            let password = match (&key_and_crypto, e.password) {
                (Some((key, _)), Some(p)) => Some(key.seal(&password_aad(&e.conn.name), p.as_bytes(), nonce(random))),
                _ => None,
            };
            SqlEntry { conn: e.conn, password }
        })
        .collect();
    let ssh = ssh
        .into_iter()
        .map(|e| {
            let password = match (&key_and_crypto, e.password) {
                (Some((key, _)), Some(p)) => Some(key.seal(&ssh_password_aad(&e.conn.name), p.as_bytes(), nonce(random))),
                _ => None,
            };
            SshEntry { conn: e.conn, password }
        })
        .collect();
    Bundle { format: FORMAT.into(), version: VERSION, crypto: key_and_crypto.map(|(_, c)| c), sql, ssh }
}

impl Bundle {
    /// Testo JSON del file.
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("serializzazione di dati semplici")
    }

    /// Legge e controlla un file.
    pub fn parse(text: &str) -> Result<Bundle, String> {
        use crate::entity::i18n::{fill, tr};
        let b: Bundle = serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| fill("file non valido: {}", &[&e.to_string()]))?;
        if b.format != FORMAT {
            return Err(tr("non è un file di connessioni di spritzer").into());
        }
        if b.version == 0 || b.version > VERSION {
            return Err(fill("versione del file non supportata ({}): aggiorna spritzer", &[&b.version.to_string()]));
        }
        if let Some(c) = &b.crypto {
            if c.kdf != KDF || c.cipher != CIPHER {
                return Err(fill("cifratura non supportata ({} / {})", &[&c.kdf, &c.cipher]));
            }
            if !(MIN_ROUNDS..=MAX_ROUNDS).contains(&c.rounds) {
                return Err(fill("numero di iterazioni non valido ({})", &[&c.rounds.to_string()]));
            }
        } else if b.sql.iter().any(|e| e.password.is_some()) || b.ssh.iter().any(|e| e.password.is_some()) {
            return Err(tr("il file contiene password ma non i parametri di cifratura").into());
        }
        Ok(b)
    }

    /// Il file contiene password cifrate (serve la password per importarle).
    pub fn has_passwords(&self) -> bool {
        self.crypto.is_some() && (self.sql.iter().any(|e| e.password.is_some()) || self.ssh.iter().any(|e| e.password.is_some()))
    }

    /// Chiave per `password`, controllata con il campo di controllo.
    pub fn unlock(&self, password: &str) -> Result<Key, String> {
        let Some(c) = &self.crypto else { return Err(crate::entity::i18n::tr("il file non contiene password").into()) };
        let salt = B64.decode(&c.salt).map_err(|_| crate::entity::i18n::tr("file danneggiato").to_string())?;
        let key = Key::derive(password, &salt, c.rounds);
        match key.open(CHECK_AAD, &c.check) {
            Ok(t) if t == CHECK_TEXT => Ok(key),
            _ => Err(crate::entity::i18n::tr("password errata").into()),
        }
    }
}

impl SqlEntry {
    /// Password in chiaro con la chiave del file (`None` se non esportata).
    pub fn password(&self, key: &Key) -> Option<Result<String, String>> {
        let s = self.password.as_ref()?;
        Some(key.open(&password_aad(&self.conn.name), s).map(|b| String::from_utf8_lossy(&b).into_owned()))
    }
}

impl SshEntry {
    /// Password in chiaro con la chiave del file (`None` se non esportata).
    pub fn password(&self, key: &Key) -> Option<Result<String, String>> {
        let s = self.password.as_ref()?;
        Some(key.open(&ssh_password_aad(&self.conn.name), s).map(|b| String::from_utf8_lossy(&b).into_owned()))
    }
}

/// Cosa fare di una connessione importata con lo stesso nome di una esistente.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OnConflict {
    /// Si importa con un nome libero (`nome 2`, …).
    Rename,
    /// Prende il posto di quella esistente.
    Replace,
    /// Non si importa.
    Skip,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Byte "casuali" deterministici per i test.
    fn counter() -> impl FnMut(&mut [u8]) {
        let mut n = 0u8;
        move |b: &mut [u8]| {
            for x in b {
                n = n.wrapping_add(1);
                *x = n;
            }
        }
    }

    fn sql(name: &str) -> SqlConnection {
        SqlConnection { name: name.into(), engine: "postgres".into(), server: "h".into(), user: "u".into(), ..Default::default() }
    }

    fn sample(password: Option<&str>) -> Bundle {
        let exports = vec![SqlExport { conn: sql("prod"), password: Some("s3gr€to".into()) }, SqlExport { conn: sql("dev"), password: None }];
        let ssh = vec![SshExport { conn: SshConnection { name: "srv".into(), host: "10.0.0.1".into(), ..Default::default() }, password: Some("ssh-pwd".into()) }];
        build(exports, ssh, password, MIN_ROUNDS, &mut counter())
    }

    #[test]
    fn andata_e_ritorno_con_password() {
        let b = sample(Some("chiave"));
        let text = b.to_json();
        assert!(!text.contains("s3gr") && !text.contains("ssh-pwd"), "la password non deve comparire in chiaro");
        let back = Bundle::parse(&text).unwrap();
        assert_eq!(back, b);
        assert!(back.has_passwords());
        let key = back.unlock("chiave").unwrap();
        assert_eq!(back.sql[0].password(&key).unwrap().unwrap(), "s3gr€to");
        assert!(back.sql[1].password(&key).is_none());
        assert_eq!(back.sql[0].conn, sql("prod"));
        assert_eq!(back.ssh[0].conn.host, "10.0.0.1");
        assert_eq!(back.ssh[0].password(&key).unwrap().unwrap(), "ssh-pwd");
    }

    #[test]
    fn password_sbagliata_e_manomissioni() {
        let b = sample(Some("chiave"));
        assert!(b.unlock("altra").is_err());
        let key = b.unlock("chiave").unwrap();
        // La password cifrata spostata su un'altra connessione non si decifra.
        let mut moved = b.clone();
        moved.sql[1].password = moved.sql[0].password.clone();
        assert!(moved.sql[1].password(&key).unwrap().is_err());
        // Un byte cambiato nel testo cifrato.
        let mut t = b.clone();
        let s = t.sql[0].password.as_mut().unwrap();
        let mut raw = B64.decode(&s.data).unwrap();
        raw[0] ^= 1;
        s.data = B64.encode(raw);
        assert!(t.sql[0].password(&key).unwrap().is_err());
    }

    #[test]
    fn senza_password() {
        let b = sample(None);
        assert!(b.crypto.is_none() && !b.has_passwords());
        assert!(b.sql.iter().all(|e| e.password.is_none()));
        let text = b.to_json();
        // `auth = "password"` della connessione può esserci: si controlla la sola chiave.
        assert!(!text.contains("\"crypto\"") && !text.contains("\"password\":"));
        assert_eq!(Bundle::parse(&text).unwrap(), b);
        assert!(b.unlock("x").is_err());
        // Password vuota = nessuna cifratura.
        assert!(sample(Some("")).crypto.is_none());
    }

    #[test]
    fn file_non_validi() {
        assert!(Bundle::parse("{}").is_err());
        assert!(Bundle::parse("non json").is_err());
        assert!(Bundle::parse(r#"{"format":"altro","version":1}"#).is_err());
        assert!(Bundle::parse(r#"{"format":"spritzer-connections","version":99}"#).is_err());
        assert!(Bundle::parse(r#"{"format":"spritzer-connections","version":1}"#).is_ok());
        let mut b = sample(Some("k"));
        b.crypto.as_mut().unwrap().rounds = 1;
        assert!(Bundle::parse(&b.to_json()).is_err());
        let mut b = sample(Some("k"));
        b.crypto = None;
        assert!(Bundle::parse(&b.to_json()).is_err());
        // BOM iniziale (file salvato dal Blocco note) accettato.
        assert!(Bundle::parse("\u{feff}{\"format\":\"spritzer-connections\",\"version\":1}").is_ok());
    }

    #[test]
    fn nonce_diversi_per_ogni_password() {
        let b = sample(Some("k"));
        let c = b.crypto.as_ref().unwrap();
        assert_ne!(c.check.nonce, b.sql[0].password.as_ref().unwrap().nonce);
    }
}
