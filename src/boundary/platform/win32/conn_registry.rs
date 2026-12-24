//! Lettura dal registro di Windows delle sessioni WinSCP e delle password MobaXterm, per
//! l'import delle connessioni (la mappatura e il parsing sono in `entity::conn_import`).

use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_READ, REG_SZ, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegCloseKey, RegEnumKeyExW,
    RegEnumValueW, RegGetValueW, RegOpenKeyExW,
};
use windows::core::{PCWSTR, PWSTR};

const WINSCP_KEY: PCWSTR = windows::core::w!("Software\\Martin Prikryl\\WinSCP 2\\Sessions");
const MOBA_KEY: PCWSTR = windows::core::w!("Software\\Mobatek\\MobaXterm");
const MOBA_PASSWORDS_KEY: PCWSTR = windows::core::w!("Software\\Mobatek\\MobaXterm\\P");

/// C'è la chiave delle sessioni di WinSCP in HKCU?
pub fn winscp_sessions_present() -> bool {
    let mut key = HKEY::default();
    let ok = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, WINSCP_KEY, None, KEY_READ, &mut key) }.is_ok();
    if ok {
        let _ = unsafe { RegCloseKey(key) };
    }
    ok
}

/// Sessioni di WinSCP dal registro HKCU, riscritte come INI `[Sessions\<nome>]` così che le legga
/// lo stesso parser dei file (`entity::conn_import::winscp`). `None` se non c'è la chiave.
pub fn winscp_ini() -> Option<String> {
    let read_sz = |key: HKEY, value: PCWSTR| -> Option<String> {
        let mut buf = [0u16; 1024];
        let mut len = (buf.len() * 2) as u32;
        let r = unsafe { RegGetValueW(key, PCWSTR::null(), value, RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr() as _), Some(&mut len)) };
        if r.is_err() {
            return None;
        }
        let n = (len as usize / 2).min(buf.len());
        Some(String::from_utf16_lossy(&buf[..n]).trim_end_matches('\0').to_string())
    };
    let read_dword = |key: HKEY, value: PCWSTR| -> Option<u32> {
        let mut v = 0u32;
        let mut len = 4u32;
        let r = unsafe { RegGetValueW(key, PCWSTR::null(), value, RRF_RT_REG_DWORD, None, Some(&mut v as *mut u32 as _), Some(&mut len)) };
        r.is_ok().then_some(v)
    };

    let mut root = HKEY::default();
    if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, WINSCP_KEY, None, KEY_READ, &mut root) }.is_err() {
        return None;
    }
    let mut ini = String::new();
    for i in 0.. {
        let mut name = [0u16; 512];
        let mut len = name.len() as u32;
        if unsafe { RegEnumKeyExW(root, i, Some(PWSTR(name.as_mut_ptr())), &mut len, None, None, None, None) }.is_err() {
            break;
        }
        let session = String::from_utf16_lossy(&name[..len as usize]);
        let sub: Vec<u16> = session.encode_utf16().chain(Some(0)).collect();
        let mut sk = HKEY::default();
        if unsafe { RegOpenKeyExW(root, PCWSTR(sub.as_ptr()), None, KEY_READ, &mut sk) }.is_err() {
            continue;
        }
        let host = read_sz(sk, windows::core::w!("HostName")).unwrap_or_default();
        if !host.trim().is_empty() {
            ini.push_str(&format!("[Sessions\\{session}]\n"));
            ini.push_str(&format!("HostName={host}\n"));
            if let Some(u) = read_sz(sk, windows::core::w!("UserName")) {
                ini.push_str(&format!("UserName={u}\n"));
            }
            if let Some(p) = read_dword(sk, windows::core::w!("PortNumber")) {
                ini.push_str(&format!("PortNumber={p}\n"));
            }
            if let Some(k) = read_sz(sk, windows::core::w!("PublicKeyFile")) {
                ini.push_str(&format!("PublicKeyFile={k}\n"));
            }
            if let Some(d) = read_sz(sk, windows::core::w!("RemoteDirectory")) {
                ini.push_str(&format!("RemoteDirectory={d}\n"));
            }
            if let Some(pw) = read_sz(sk, windows::core::w!("Password")) {
                ini.push_str(&format!("Password={pw}\n"));
            }
            ini.push('\n');
        }
        let _ = unsafe { RegCloseKey(sk) };
    }
    let _ = unsafe { RegCloseKey(root) };
    Some(ini)
}

/// Legge `SessionP` e le password salvate nel registro dall'edizione installer di MobaXterm.
pub fn mobaxterm_registry() -> (Option<String>, Vec<(String, String)>) {
    let mut session_p = None;
    let mut root = HKEY::default();
    if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, MOBA_KEY, None, KEY_READ, &mut root) }.is_ok() {
        let mut buf = [0u16; 512];
        let mut len = (buf.len() * 2) as u32;
        if unsafe { RegGetValueW(root, PCWSTR::null(), windows::core::w!("SessionP"), RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr() as _), Some(&mut len)) }.is_ok() {
            let n = (len as usize / 2).min(buf.len());
            let s = String::from_utf16_lossy(&buf[..n]).trim_end_matches('\0').to_string();
            if !s.is_empty() {
                session_p = Some(s);
            }
        }
        let _ = unsafe { RegCloseKey(root) };
    }

    let mut passwords = Vec::new();
    let mut pk = HKEY::default();
    if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, MOBA_PASSWORDS_KEY, None, KEY_READ, &mut pk) }.is_ok() {
        for i in 0.. {
            let mut name = [0u16; 512];
            let mut name_len = name.len() as u32;
            let mut ty = 0u32;
            let mut data = [0u8; 2048];
            let mut data_len = data.len() as u32;
            let r = unsafe { RegEnumValueW(pk, i, Some(PWSTR(name.as_mut_ptr())), &mut name_len, None, Some(&mut ty), Some(data.as_mut_ptr()), Some(&mut data_len)) };
            if r.is_err() {
                break;
            }
            if ty == REG_SZ.0 && data_len >= 2 {
                let k = String::from_utf16_lossy(&name[..name_len as usize]);
                let units: Vec<u16> = data[..data_len as usize].as_chunks::<2>().0.iter().map(|b| u16::from_le_bytes(*b)).collect();
                let v = String::from_utf16_lossy(&units).trim_end_matches('\0').to_string();
                if !k.is_empty() && !v.is_empty() {
                    passwords.push((k, v));
                }
            }
        }
        let _ = unsafe { RegCloseKey(pk) };
    }

    (session_p, passwords)
}
