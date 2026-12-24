//! Dove vivono gli indici e come si aprono: `%LOCALAPPDATA%\spritzer\index\<hash16>.spx`, con
//! `hash16` = primi 16 caratteri esadecimali dello SHA-256 del percorso canonico della cartella
//! del workspace (minuscolo su Windows). Scrittura atomica (`.spx.tmp` + `rename`), lettura a
//! pagine, pulizia dei file vecchi (`lifecycle::STALE_DAYS`). Accanto, durante la prima
//! costruzione, il checkpoint `<hash16>.spx.part` (`builder::build_resumable`).
//!
//! Ondata 2, agente 2a.

use crate::entity::index::spx::{MAGIC, SpxError, SpxReader};
use crate::entity::index::FORMAT_VERSION;
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// Cartella degli indici (creata se manca); `None` se `%LOCALAPPDATA%` non c'è.
pub fn index_dir() -> Option<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty())?;
    let dir = PathBuf::from(base).join("spritzer").join("index");
    fs::create_dir_all(&dir).ok()?;
    Some(dir)
}

/// Chiave normalizzata di una cartella: percorso canonico (senza prefisso `\\?\`; se la cartella
/// non esiste, il percorso com'è), minuscolo, separatori `\`, senza separatore finale. È la
/// stringa che si scrive nel `.spx` (`SpxReader::root`) e che identifica il workspace nel registro.
pub fn root_key(root: &Path) -> String {
    let canon = fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let s = canon.to_string_lossy().replace('/', "\\");
    let s = if let Some(rest) = s.strip_prefix("\\\\?\\UNC\\") {
        format!("\\\\{rest}")
    } else if let Some(rest) = s.strip_prefix("\\\\?\\") {
        rest.to_string()
    } else {
        s
    };
    let t = s.trim_end_matches('\\');
    // "C:\" diventerebbe "C:": si tiene il separatore delle radici di unità.
    let t = if t.len() == 2 && t.ends_with(':') { format!("{t}\\") } else { t.to_string() };
    t.to_lowercase()
}

/// File `.spx` di una cartella di workspace.
pub fn spx_path(dir: &Path, root: &Path) -> PathBuf {
    let digest = Sha256::digest(root_key(root).as_bytes());
    let mut name = String::with_capacity(20);
    for b in &digest[..8] {
        name.push_str(&format!("{b:02x}"));
    }
    name.push_str(".spx");
    dir.join(name)
}

/// Apre l'indice e controlla che sia della stessa cartella (anti-collisione dell'hash).
pub fn open(path: &Path, root: &Path) -> Result<SpxReader<BufReader<File>>, SpxError> {
    let reader = SpxReader::open(BufReader::new(File::open(path)?))?;
    if reader.root() != root_key(root) {
        return Err(SpxError::Corrupt("cartella diversa"));
    }
    Ok(reader)
}

/// Checkpoint della costruzione dell'indice `spx` (stesso formato).
pub fn part_path(spx: &Path) -> PathBuf {
    let mut s = spx.as_os_str().to_owned();
    s.push(".part");
    PathBuf::from(s)
}

fn tmp_path(path: &Path) -> PathBuf {
    let mut s = path.as_os_str().to_owned();
    s.push(".tmp");
    PathBuf::from(s)
}

/// Scrive con `write` in `<path>.tmp` e lo sostituisce atomicamente a `path`.
pub fn write_atomic(path: &Path, write: &mut dyn FnMut(&mut dyn io::Write) -> io::Result<()>) -> io::Result<()> {
    let tmp = tmp_path(path);
    let res = (|| {
        let mut w = BufWriter::new(File::create(&tmp)?);
        write(&mut w)?;
        w.flush()?;
        w.get_ref().sync_all()?;
        drop(w);
        // Su Windows `rename` sostituisce il file di destinazione.
        fs::rename(&tmp, path)
    })();
    if res.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    res
}

/// Versione del formato se `path` è un `.spx` (o checkpoint `.part`) con magic `SPX1` e una
/// versione diversa da [`FORMAT_VERSION`]; `None` se il file è compatibile o non è un indice.
fn incompatible_version(path: &Path) -> Option<u16> {
    let mut h = [0u8; 6];
    let mut f = File::open(path).ok()?;
    f.read_exact(&mut h).ok()?;
    if &h[0..4] != MAGIC {
        return None;
    }
    let v = u16::from_le_bytes([h[4], h[5]]);
    (v != FORMAT_VERSION).then_some(v)
}

/// Pulizia mirata per un cambio incompatibile del formato `.spx`: cancella solo gli indici e i
/// checkpoint `.spx`/`.spx.part` scritti con una versione del formato diversa da
/// [`FORMAT_VERSION`], che verranno ricostruiti. Gli indici compatibili e ogni altro file nella
/// cartella (dati dell'utente) restano intatti. Restituisce quanti file ha rimosso.
pub fn purge_incompatible(dir: &Path) -> usize {
    let Ok(rd) = fs::read_dir(dir) else { return 0 };
    let mut removed = 0;
    for e in rd.flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().to_lowercase();
        if !(name.ends_with(".spx") || name.ends_with(".spx.part")) {
            continue;
        }
        if incompatible_version(&p).is_some() && fs::remove_file(&p).is_ok() {
            removed += 1;
        }
    }
    removed
}

/// Cancella i `.spx` e i checkpoint `.part` non usati da `stale_days` (e i `.tmp` rimasti).
///
/// "Ultimo uso" = il più recente fra data di accesso e di modifica (l'accesso può essere
/// disattivato dal sistema, la modifica no). Non si cancellano gli indici di cartelle che
/// "sembrano sparite": un'unità di rete scollegata non deve far perdere l'indice.
pub fn cleanup(dir: &Path, stale_days: u64) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    let limit = Duration::from_secs(stale_days.saturating_mul(86_400));
    let now = SystemTime::now();
    for e in rd.flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().to_lowercase();
        if name.ends_with(".tmp") {
            let _ = fs::remove_file(&p);
        } else if name.ends_with(".spx") || name.ends_with(".spx.part") {
            let Ok(md) = e.metadata() else { continue };
            let used = [md.modified().ok(), md.accessed().ok()].into_iter().flatten().max();
            if used.is_some_and(|u| now.duration_since(u).is_ok_and(|age| age > limit)) {
                let _ = fs::remove_file(&p);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("spritzer-store-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn key_and_path_are_normalized() {
        let d = temp_dir("key");
        let k = root_key(&d);
        assert!(!k.starts_with("\\\\?\\") && !k.ends_with('\\') && k == k.to_lowercase());
        let with_slash = PathBuf::from(format!("{}\\", d.display()));
        assert_eq!(root_key(&with_slash), k);
        let p = spx_path(&d, &d);
        assert_eq!(p, spx_path(&d, &with_slash));
        let name = p.file_name().unwrap().to_string_lossy().to_string();
        assert_eq!(name.len(), 20);
        assert!(name.ends_with(".spx") && name[..16].chars().all(|c| c.is_ascii_hexdigit()));
        // Cartella inesistente: percorso com'è, minuscolo.
        assert_eq!(root_key(Path::new("C:/Nope/Xx/")), "c:\\nope\\xx");
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn atomic_write_replaces_and_cleans_on_error() {
        let d = temp_dir("atomic");
        let p = d.join("a.spx");
        write_atomic(&p, &mut |w| w.write_all(b"uno")).unwrap();
        write_atomic(&p, &mut |w| w.write_all(b"due")).unwrap();
        assert_eq!(fs::read(&p).unwrap(), b"due");
        let err = write_atomic(&p, &mut |w| {
            w.write_all(b"x")?;
            Err(io::Error::other("boom"))
        });
        assert!(err.is_err());
        assert_eq!(fs::read(&p).unwrap(), b"due");
        assert!(!tmp_path(&p).exists());
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn open_rejects_garbage_and_missing() {
        let d = temp_dir("open");
        assert!(open(&d.join("manca.spx"), &d).is_err());
        let p = d.join("x.spx");
        fs::write(&p, b"non e un indice").unwrap();
        assert!(open(&p, &d).is_err());
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn purge_incompatible_keeps_compatible_and_other_files() {
        use crate::entity::index::spx::{self, SpxData};
        let d = temp_dir("purge-compat");
        let make = |version: u16| {
            let mut b = Vec::new();
            spx::write(&SpxData { root: "r".into(), ..SpxData::default() }, &mut b).unwrap();
            b[4..6].copy_from_slice(&version.to_le_bytes());
            b
        };
        let compatible = make(FORMAT_VERSION);
        fs::write(d.join("ok.spx"), &compatible).unwrap();
        fs::write(d.join("ok.spx.part"), &compatible).unwrap();
        fs::write(d.join("vecchio.spx"), make(FORMAT_VERSION.wrapping_sub(1))).unwrap();
        fs::write(d.join("vecchio.spx.part"), make(FORMAT_VERSION + 1)).unwrap();
        fs::write(d.join("dato.txt"), b"dati dell'utente").unwrap();
        fs::write(d.join("rotto.spx"), b"non un indice").unwrap();

        assert_eq!(purge_incompatible(&d), 2);
        assert_eq!(fs::read(d.join("ok.spx")).unwrap(), compatible);
        assert!(d.join("ok.spx.part").exists(), "checkpoint compatibile resta");
        assert!(!d.join("vecchio.spx").exists());
        assert!(!d.join("vecchio.spx.part").exists());
        assert_eq!(fs::read(d.join("dato.txt")).unwrap(), b"dati dell'utente");
        assert!(d.join("rotto.spx").exists(), "un file non .spx non si tocca qui");
        // Secondo giro: non resta nulla di incompatibile da togliere.
        assert_eq!(purge_incompatible(&d), 0);
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn cleanup_removes_tmp_and_stale_only() {
        let d = temp_dir("cleanup");
        fs::write(d.join("a.spx.tmp"), b"t").unwrap();
        fs::write(d.join("b.spx"), b"x").unwrap();
        cleanup(&d, 30);
        assert!(!d.join("a.spx.tmp").exists());
        assert!(d.join("b.spx").exists(), "un indice recente resta");
        std::thread::sleep(Duration::from_millis(20));
        cleanup(&d, 0);
        assert!(!d.join("b.spx").exists(), "con soglia 0 anche il recente e' vecchio");
        let _ = fs::remove_dir_all(&d);
    }
}