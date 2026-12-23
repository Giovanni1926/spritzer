//! Decifratura delle password salvate dagli altri strumenti, quando è possibile farlo sulla
//! macchina dell'utente senza chiedergli nulla (o con la sola password che lui conosce).
//!
//! Solo calcolo puro: byte in ingresso, testo in uscita. Chi chiama (i parser in questo modulo e
//! il collante in `src/control/app/conn_transfer.rs`) procura i byte leggendo i file dell'utente.
//! Ogni schema è documentato pubblicamente ed è quello già usato dallo strumento d'origine per
//! rileggere le proprie password sulla stessa macchina: qui si fa la stessa lettura, per migrare le
//! connessioni in Spritzer. Se uno schema non si applica (versione diversa, password con chiave
//! locale assente, dato manomesso) la funzione torna `None` e la connessione si importa senza
//! password — mai un risultato inventato.
//!
//! Le crate (`aes`, `cbc`, `aes-gcm`, `pbkdf2`, `hmac`, `sha1`, `sha2`) sono già nel grafo.

use aes::cipher::block_padding::Pkcs7;
use aes::cipher::{BlockModeDecrypt, KeyIvInit};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;

type Aes128CbcDec = cbc::Decryptor<aes::Aes128>;
type Aes256CbcDec = cbc::Decryptor<aes::Aes256>;

/// AES-128-CBC con riempimento PKCS#7. `None` se chiave/IV/testo non combaciano (riempimento
/// non valido): serve anche da controllo «la chiave è giusta».
pub fn aes128_cbc(key: &[u8; 16], iv: &[u8; 16], ct: &[u8]) -> Option<Vec<u8>> {
    if ct.is_empty() || !ct.len().is_multiple_of(16) {
        return None;
    }
    Aes128CbcDec::new(key.into(), iv.into()).decrypt_padded_vec::<Pkcs7>(ct).ok()
}

/// AES-256-CBC con riempimento PKCS#7.
pub fn aes256_cbc(key: &[u8; 32], iv: &[u8; 16], ct: &[u8]) -> Option<Vec<u8>> {
    if ct.is_empty() || !ct.len().is_multiple_of(16) {
        return None;
    }
    Aes256CbcDec::new(key.into(), iv.into()).decrypt_padded_vec::<Pkcs7>(ct).ok()
}

/// PBKDF2-HMAC-SHA1, `len` byte di chiave derivata.
pub fn pbkdf2_sha1(password: &[u8], salt: &[u8], rounds: u32, len: usize) -> Vec<u8> {
    let mut out = vec![0u8; len];
    pbkdf2::pbkdf2_hmac::<sha1::Sha1>(password, salt, rounds, &mut out);
    out
}

/// PBKDF2-HMAC-SHA256, 32 byte di chiave derivata.
pub fn pbkdf2_sha256(password: &[u8], salt: &[u8], rounds: u32) -> [u8; 32] {
    pbkdf2::pbkdf2_hmac_array::<sha2::Sha256, 32>(password, salt, rounds)
}

/// Byte utili come testo: UTF-8 valido e senza caratteri di controllo (le password lo sono).
fn as_text(bytes: Vec<u8>) -> Option<String> {
    let s = String::from_utf8(bytes).ok()?;
    (!s.is_empty() && !s.chars().any(|c| c.is_control())).then_some(s)
}

// ------------------------------------------------------------------ DBeaver

/// Chiave AES-128 fissa con cui DBeaver cifra `credentials-config.json` (pubblica nel sorgente di
/// DBeaver: `DefaultSecureStorage.LOCAL_KEY_CACHE`). Serve solo a rileggere le proprie credenziali.
const DBEAVER_KEY: [u8; 16] = [0xba, 0xbb, 0x4a, 0x9f, 0x77, 0x4a, 0xb8, 0x53, 0xc9, 0x6c, 0x2d, 0x65, 0x3d, 0xfe, 0x54, 0x4a];

/// Decifra l'intero `credentials-config.json` di DBeaver. Il file è: 16 byte di IV casuale, poi
/// AES-128-CBC del JSON delle credenziali. `None` se non è nel formato atteso.
pub fn dbeaver_credentials(file: &[u8]) -> Option<String> {
    if file.len() <= 16 {
        return None;
    }
    let iv: [u8; 16] = file[..16].try_into().ok()?;
    as_text(aes128_cbc(&DBEAVER_KEY, &iv, &file[16..])?)
}

// ------------------------------------------------------------- SQL Developer

/// Sale fisso di SQL Developer v4–19.1 (PBKDF2-HMAC-SHA1, 42 giri, AES-128-CBC).
const SQLDEV_SALT: [u8; 8] = [0x05, 0x13, 0x99, 0x42, 0x93, 0x72, 0xe8, 0xad];
const SQLDEV_ROUNDS: u32 = 42;

/// Sale fisso di SQL Developer 19.2+ (PBKDF2-HMAC-SHA256, 5000 giri, AES-256-CBC).
const SQLDEV_19_SALT: [u8; 8] = [0x06, 0xb6, 0x61, 0x23, 0x3d, 0x68, 0x32, 0xb8];
const SQLDEV_19_ROUNDS: u32 = 5000;

/// Prova entrambi gli schemi AES di SQL Developer (19.2+ AES-256-CBC/SHA256 e 4.x–19.1
/// AES-128-CBC/SHA1) con il seme `seed` (`db.system.id` locale o password di esportazione).
/// Il riempimento PKCS#7 e il controllo UTF-8 scartano la chiave o lo schema errati.
fn sqldev_with_seed(password_b64: &str, seed: &[u8]) -> Option<String> {
    let raw = B64.decode(password_b64.trim()).ok()?;
    if raw.len() <= 16 {
        return None;
    }
    let iv: [u8; 16] = raw[..16].try_into().ok()?;
    let ct = &raw[16..];
    // SQL Developer 19.2+ (PBKDF2-HMAC-SHA256, 5000 giri, 32 byte → AES-256-CBC).
    let key256 = pbkdf2_sha256(seed, &SQLDEV_19_SALT, SQLDEV_19_ROUNDS);
    if let Some(plain) = aes256_cbc(&key256, &iv, ct).and_then(as_text) {
        return Some(plain);
    }
    // SQL Developer 4.x–19.1 (PBKDF2-HMAC-SHA1, 42 giri, 16 byte → AES-128-CBC).
    let key128: [u8; 16] = pbkdf2_sha1(seed, &SQLDEV_SALT, SQLDEV_ROUNDS, 16).try_into().ok()?;
    aes128_cbc(&key128, &iv, ct).and_then(as_text)
}

/// Password locale di SQL Developer (`connections.json`), cifrata con chiave derivata da
/// `db.system.id` (letto da `product-preferences.xml`). Supporta sia 19.2+ sia 4.x–19.1.
pub fn sqldev_local(password_b64: &str, db_system_id: &str) -> Option<String> {
    sqldev_with_seed(password_b64, db_system_id.trim().as_bytes())
}

/// Password in un file **esportato** da SQL Developer con una password scelta dall'utente.
pub fn sqldev_exported(password_b64: &str, user_password: &str) -> Option<String> {
    sqldev_with_seed(password_b64, user_password.as_bytes())
}

// ------------------------------------------------------------------- WinSCP

const WINSCP_MAGIC: u8 = 0xA3;
const WINSCP_FLAG: u8 = 0xFF;

/// Decodifica la password offuscata di WinSCP (`PWALG_SIMPLE`, `source/core/Security.cpp`),
/// senza master password. `key` = `user + host`. `None` se il formato non è riconosciuto (es.
/// master password attiva) o non combacia con `user`/`host`.
pub fn winscp_password(encrypted: &str, user: &str, host: &str) -> Option<String> {
    let hex = encrypted.trim().as_bytes();
    if hex.len() < 4 || !hex.len().is_multiple_of(2) {
        return None;
    }
    let mut pos = 0usize;
    let mut next_byte = || -> Option<u8> {
        if pos + 2 > hex.len() {
            return None;
        }
        let hi = (hex[pos] as char).to_digit(16)? as u8;
        let lo = (hex[pos + 1] as char).to_digit(16)? as u8;
        pos += 2;
        Some(!(((hi << 4) | lo) ^ WINSCP_MAGIC))
    };
    let flag = next_byte()?;
    let len = if flag == WINSCP_FLAG {
        let ver = next_byte()?;
        if ver != 0 {
            return None;
        }
        next_byte()? as usize
    } else {
        flag as usize
    };
    let skip = next_byte()? as usize;
    for _ in 0..skip {
        next_byte()?;
    }
    let mut buf = Vec::with_capacity(len);
    for _ in 0..len {
        buf.push(next_byte()?);
    }
    let full = String::from_utf8(buf).ok()?;
    let prefix = format!("{user}{host}");
    let pwd = full.strip_prefix(&prefix)?;
    (!pwd.is_empty() && !pwd.chars().any(|c| c.is_control())).then(|| pwd.to_string())
}

// ---------------------------------------------------------------- MobaXterm

const MOBA_BASE_KEY: [u8; 16] = *b"0d5e9n1348/U2+67";
const MOBA_VALID: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz+/";

fn moba_repeat_20(s: &[u8]) -> Option<Vec<u8>> {
    if s.is_empty() {
        return None;
    }
    let mut out = Vec::with_capacity(20 + s.len());
    while out.len() < 20 {
        out.extend_from_slice(s);
    }
    out.truncate(20);
    Some(out)
}

fn moba_decrypt_with_space(ciphertext: &str, key_space: [&[u8]; 4]) -> Option<String> {
    let mut key = MOBA_BASE_KEY;
    for i in 0..key.len() {
        let b = key_space[(i + 1) % 4][i];
        if !key.contains(&b) && MOBA_VALID.contains(&b) {
            key[i] = b;
        }
    }
    let ct: Vec<u8> = ciphertext.as_bytes().iter().copied().filter(|b| key.contains(b)).collect();
    if ct.is_empty() || !ct.len().is_multiple_of(2) {
        return None;
    }
    let mut pt = Vec::with_capacity(ct.len() / 2);
    for pair in ct.chunks_exact(2) {
        let l = key.iter().position(|&b| b == pair[0])? as u8;
        key.rotate_right(1);
        let h = key.iter().position(|&b| b == pair[1])? as u8;
        key.rotate_right(1);
        pt.push(h * 16 + l);
    }
    as_text(pt)
}

/// Decifra una password salvata in `MobaXterm.ini` (`[Passwords]` / `[Credentials]`, senza master
/// password) usando `SessionP` della sezione `[Misc]`.
pub fn mobaxterm_password_ini(ciphertext: &str, session_p: &str) -> Option<String> {
    let s = moba_repeat_20(session_p.trim().as_bytes())?;
    let up = s.to_ascii_uppercase();
    let lo = s.to_ascii_lowercase();
    moba_decrypt_with_space(ciphertext.trim(), [&up, &up, &lo, &lo])
}

/// Decifra una password salvata da MobaXterm nel registro (`HKCU\Software\Mobatek\MobaXterm\P`,
/// senza master password) usando utente/computer Windows e utente/host della connessione.
pub fn mobaxterm_password_reg(ciphertext: &str, sys_user: &str, sys_host: &str, conn_user: &str, conn_host: &str) -> Option<String> {
    let s1 = moba_repeat_20(format!("{sys_user}{sys_host}").as_bytes())?;
    let s2 = moba_repeat_20(format!("{conn_user}{conn_host}").as_bytes())?;
    let s1_up = s1.to_ascii_uppercase();
    let s2_up = s2.to_ascii_uppercase();
    let s1_lo = s1.to_ascii_lowercase();
    let s2_lo = s2.to_ascii_lowercase();
    moba_decrypt_with_space(ciphertext.trim(), [&s1_up, &s2_up, &s1_lo, &s2_lo])
}

/// Helper di sola prova per i test degli altri parser (cifra come lo strumento d'origine).
#[cfg(test)]
pub(crate) mod tests_support {
    use super::*;
    use aes::cipher::{BlockModeEncrypt, KeyIvInit, block_padding::Pkcs7};
    type Enc = cbc::Encryptor<aes::Aes128>;

    /// Produce un `credentials-config.json` cifrato come DBeaver (IV fisso per riproducibilità).
    pub fn encrypt_dbeaver(json: &str) -> Vec<u8> {
        let iv = [4u8; 16];
        let mut file = iv.to_vec();
        file.extend(Enc::new(&DBEAVER_KEY.into(), &iv.into()).encrypt_padded_vec::<Pkcs7>(json.as_bytes()));
        file
    }

    /// Offusca una password come WinSCP (`PWALG_SIMPLE`).
    pub fn encrypt_winscp(user: &str, host: &str, password: &str) -> String {
        let enc_byte = |b: u8| -> String { format!("{:02X}", (!b) ^ WINSCP_MAGIC) };
        let payload = format!("{user}{host}{password}");
        let mut out = String::new();
        out.push_str(&enc_byte(WINSCP_FLAG));
        out.push_str(&enc_byte(0));
        out.push_str(&enc_byte(payload.len() as u8));
        out.push_str(&enc_byte(2)); // 2 byte di riempimento
        out.push_str(&enc_byte(0x11));
        out.push_str(&enc_byte(0x22));
        for b in payload.bytes() {
            out.push_str(&enc_byte(b));
        }
        out
    }

    /// Cifra una password come `MobaXterm.ini` con `SessionP`.
    pub fn encrypt_mobaxterm_ini(plain: &str, session_p: &str) -> String {
        let s = moba_repeat_20(session_p.trim().as_bytes()).unwrap();
        let up = s.to_ascii_uppercase();
        let lo = s.to_ascii_lowercase();
        let key_space: [&[u8]; 4] = [&up, &up, &lo, &lo];
        let mut key = MOBA_BASE_KEY;
        for i in 0..key.len() {
            let b = key_space[(i + 1) % 4][i];
            if !key.contains(&b) && MOBA_VALID.contains(&b) {
                key[i] = b;
            }
        }
        let mut out = String::new();
        for b in plain.bytes() {
            let l = (b & 0x0f) as usize;
            let h = (b >> 4) as usize;
            out.push(key[l] as char);
            key.rotate_right(1);
            out.push(key[h] as char);
            key.rotate_right(1);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aes::cipher::{BlockModeEncrypt, KeyIvInit, block_padding::Pkcs7};

    type Enc128 = cbc::Encryptor<aes::Aes128>;
    type Enc256 = cbc::Encryptor<aes::Aes256>;

    fn cbc_encrypt(key: &[u8; 16], iv: &[u8; 16], plain: &[u8]) -> Vec<u8> {
        Enc128::new(key.into(), iv.into()).encrypt_padded_vec::<Pkcs7>(plain)
    }

    fn cbc256_encrypt(key: &[u8; 32], iv: &[u8; 16], plain: &[u8]) -> Vec<u8> {
        Enc256::new(key.into(), iv.into()).encrypt_padded_vec::<Pkcs7>(plain)
    }

    #[test]
    fn cbc_andata_e_ritorno() {
        let key = [7u8; 16];
        let iv = [9u8; 16];
        let ct = cbc_encrypt(&key, &iv, b"s3gr\xe2\x82\xacto");
        assert_eq!(aes128_cbc(&key, &iv, &ct).unwrap(), "s3gr€to".as_bytes());
        // Chiave sbagliata: riempimento quasi sempre non valido -> None, mai testo a caso.
        assert!(aes128_cbc(&[1u8; 16], &iv, &ct).is_none() || aes128_cbc(&[1u8; 16], &iv, &ct) != aes128_cbc(&key, &iv, &ct));
    }

    #[test]
    fn dbeaver_formato() {
        // File = IV (16) + AES-128-CBC(JSON) con la chiave fissa di DBeaver.
        let iv = [3u8; 16];
        let json = br##"{"id":{"#connection":{"user":"scott","password":"tiger"}}}"##;
        let mut file = iv.to_vec();
        file.extend(cbc_encrypt(&DBEAVER_KEY, &iv, json));
        let out = dbeaver_credentials(&file).unwrap();
        assert!(out.contains("scott") && out.contains("tiger"));
        assert!(dbeaver_credentials(b"corto").is_none());
    }

    #[test]
    fn sqldev_export_con_password_nota() {
        // Schema v4 (PBKDF2-SHA1, 42 giri, AES-128-CBC).
        let key: [u8; 16] = pbkdf2_sha1(b"chiave-utente", &SQLDEV_SALT, SQLDEV_ROUNDS, 16).try_into().unwrap();
        let iv = [5u8; 16];
        let mut stored = iv.to_vec();
        stored.extend(cbc_encrypt(&key, &iv, b"PaSSw0rd!"));
        let b64 = B64.encode(&stored);
        assert_eq!(sqldev_exported(&b64, "chiave-utente").unwrap(), "PaSSw0rd!");
        assert!(sqldev_exported(&b64, "sbagliata").is_none());
    }

    #[test]
    fn sqldev_19_plus_sha256_aes256() {
        // Schema 19.2+ (PBKDF2-SHA256, 5000 giri, AES-256-CBC).
        let id = "f47ac10b-58cc-4372-a567-0e02b2c3d479";
        let key = pbkdf2_sha256(id.as_bytes(), &SQLDEV_19_SALT, SQLDEV_19_ROUNDS);
        let iv = [8u8; 16];
        let mut stored = iv.to_vec();
        stored.extend(cbc256_encrypt(&key, &iv, b"OrAcl3_2025!"));
        let b64 = B64.encode(&stored);
        assert_eq!(sqldev_local(&b64, id).unwrap(), "OrAcl3_2025!");
        assert!(sqldev_local(&b64, "altro-id").is_none());
    }

    #[test]
    fn sqldev_local_con_id_noto() {
        let id = "a1b2c3d4-0000-0000-0000-000000000000";
        let key: [u8; 16] = pbkdf2_sha1(id.as_bytes(), &SQLDEV_SALT, SQLDEV_ROUNDS, 16).try_into().unwrap();
        let iv = [2u8; 16];
        let mut stored = iv.to_vec();
        stored.extend(cbc_encrypt(&key, &iv, b"oracle99"));
        let b64 = B64.encode(&stored);
        assert_eq!(sqldev_local(&b64, id).unwrap(), "oracle99");
        assert!(sqldev_local(&b64, "altro-id").is_none());
    }

    #[test]
    fn winscp_andata_e_ritorno() {
        let enc = tests_support::encrypt_winscp("deploy", "10.0.0.1", "s3cr3t!");
        assert_eq!(winscp_password(&enc, "deploy", "10.0.0.1").as_deref(), Some("s3cr3t!"));
        assert_eq!(winscp_password(&enc, "altro", "10.0.0.1"), None);
        assert_eq!(winscp_password("ZZ", "deploy", "10.0.0.1"), None);
    }

    #[test]
    fn mobaxterm_andata_e_ritorno() {
        let enc = tests_support::encrypt_mobaxterm_ini("myPass#99", "aliceWORKSTATION");
        assert_eq!(mobaxterm_password_ini(&enc, "aliceWORKSTATION").as_deref(), Some("myPass#99"));
        assert_ne!(mobaxterm_password_ini(&enc, "bobOTHERHOST").as_deref(), Some("myPass#99"));
    }

    #[test]
    fn testo_rifiuta_byte_strani() {
        assert!(as_text(vec![0xff, 0xfe]).is_none()); // non UTF-8
        assert!(as_text(vec![b'a', 0x00, b'b']).is_none()); // controllo
        assert_eq!(as_text(b"ok".to_vec()).unwrap(), "ok");
    }
}
