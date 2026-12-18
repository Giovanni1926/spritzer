//! Cifratura per l'utente corrente con DPAPI (`CryptProtectData`/`CryptUnprotectData`): usata per
//! i segreti di `[agent_env]` in config.toml (src/entity/agent_env.rs). Il blob è leggibile solo
//! dallo stesso utente sulla stessa macchina.
//!
//! Facciata neutra: [`seal`] (testo → base64 del blob) e [`unseal`]. Un port userà Keychain o libsecret.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use windows::Win32::Foundation::{HLOCAL, LocalFree};
use windows::Win32::Security::Cryptography::{CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData};

fn transform(data: &[u8], protect: bool) -> Option<Vec<u8>> {
    let input = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 };
    let mut out = CRYPT_INTEGER_BLOB::default();
    unsafe {
        if protect {
            CryptProtectData(&input, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out).ok()?;
        } else {
            CryptUnprotectData(&input, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out).ok()?;
        }
        if out.pbData.is_null() {
            return None;
        }
        let v = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        let _ = LocalFree(Some(HLOCAL(out.pbData as *mut _)));
        Some(v)
    }
}

/// Cifra `plain` per l'utente corrente: base64 del blob DPAPI.
pub fn seal(plain: &str) -> Option<String> {
    transform(plain.as_bytes(), true).map(|b| B64.encode(b))
}

/// Inverso di [`seal`]; `None` se il blob non è di questo utente/macchina o è danneggiato.
pub fn unseal(sealed: &str) -> Option<String> {
    let blob = B64.decode(sealed).ok()?;
    String::from_utf8(transform(&blob, false)?).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        let s = seal("pà;s}s=1").unwrap();
        assert!(!s.contains("pà") && B64.decode(&s).is_ok());
        assert_eq!(unseal(&s).as_deref(), Some("pà;s}s=1"));
        assert_ne!(seal("x"), None);
        assert_eq!(unseal("AAAA"), None);
        assert_eq!(unseal("non base64!"), None);
    }

    #[test]
    fn empty_unicode_and_tamper() {
        let s = seal("").unwrap();
        assert_eq!(unseal(&s).as_deref(), Some(""));
        let u = "päss€wörd 🔑 日本語\n\t";
        let s = seal(u).unwrap();
        assert_eq!(unseal(&s).as_deref(), Some(u));
        // Blob alterato o troncato: None, mai panico.
        let mut raw = B64.decode(&s).unwrap();
        let last = raw.len() - 1;
        raw[last] ^= 0xff;
        assert_eq!(unseal(&B64.encode(&raw)), None);
        raw.truncate(10);
        assert_eq!(unseal(&B64.encode(&raw)), None);
        assert_eq!(unseal(""), None);
    }
}
