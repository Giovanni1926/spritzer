//! Segreti dell'utente (password delle connessioni SQL) nella Gestione credenziali di Windows:
//! credenziali generiche `CRED_TYPE_GENERIC`, cifrate dal sistema per l'utente, visibili e
//! cancellabili da «Gestione credenziali» → «Credenziali di Windows».
//!
//! Facciata neutra: [`get`], [`set`], [`delete`] con una chiave testuale (es. `spritzer:sql:prod`).
//! Un port userà Keychain (macOS) o Secret Service (Linux) con la stessa API.

use windows::Win32::Foundation::FILETIME;
use windows::Win32::Security::Credentials::{
    CRED_FLAGS, CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredFree, CredReadW, CredWriteW,
};
use windows::core::{HSTRING, PWSTR};

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Segreto salvato con la chiave `key`, se c'è.
pub fn get(key: &str) -> Option<String> {
    unsafe {
        let mut cred: *mut CREDENTIALW = std::ptr::null_mut();
        CredReadW(&HSTRING::from(key), CRED_TYPE_GENERIC, None, &mut cred).ok()?;
        if cred.is_null() {
            return None;
        }
        let c = &*cred;
        let bytes = if c.CredentialBlob.is_null() {
            &[][..]
        } else {
            std::slice::from_raw_parts(c.CredentialBlob, c.CredentialBlobSize as usize)
        };
        // Il segreto è scritto in UTF-16LE (come fanno `cmdkey` e le altre app di Windows).
        let units: Vec<u16> = bytes.as_chunks::<2>().0.iter().map(|b| u16::from_le_bytes(*b)).collect();
        let s = String::from_utf16_lossy(&units);
        CredFree(cred as *const _);
        Some(s)
    }
}

/// Salva (o sostituisce) il segreto `value` con la chiave `key`; `user` è solo descrittivo.
pub fn set(key: &str, user: &str, value: &str) -> Result<(), String> {
    let mut target = wide(key);
    let mut user_w = wide(user);
    let blob: Vec<u8> = value.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let cred = CREDENTIALW {
        Flags: CRED_FLAGS(0),
        Type: CRED_TYPE_GENERIC,
        TargetName: PWSTR(target.as_mut_ptr()),
        Comment: PWSTR::null(),
        LastWritten: FILETIME::default(),
        CredentialBlobSize: blob.len() as u32,
        CredentialBlob: blob.as_ptr() as *mut u8,
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        AttributeCount: 0,
        Attributes: std::ptr::null_mut(),
        TargetAlias: PWSTR::null(),
        UserName: PWSTR(user_w.as_mut_ptr()),
    };
    unsafe { CredWriteW(&cred, 0) }.map_err(|e| e.message())
}

/// Toglie il segreto `key` (nessun errore se non c'era).
pub fn delete(key: &str) {
    unsafe {
        let _ = CredDeleteW(&HSTRING::from(key), CRED_TYPE_GENERIC, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_in_credential_manager() {
        let key = format!("spritzer:test:{}", std::process::id());
        delete(&key);
        assert_eq!(get(&key), None);
        set(&key, "utente", "pà;s}s").unwrap();
        assert_eq!(get(&key).as_deref(), Some("pà;s}s"));
        set(&key, "utente", "nuova").unwrap();
        assert_eq!(get(&key).as_deref(), Some("nuova"));
        delete(&key);
        assert_eq!(get(&key), None);
    }
}
