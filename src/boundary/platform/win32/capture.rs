//! Salvataggio in PNG di un'immagine incollata in una conversazione.

use crate::entity::geom::Raster;
use crate::entity::i18n::fill;
use crate::entity::prompt::attachments;
use std::path::Path;

/// Salva `img` come PNG in `path` (crea le cartelle mancanti). Restituisce i byte scritti; la
/// codifica è quella di entity (stessi limiti di uno screenshot). Scrittura atomica: file
/// temporaneo accanto e rinomina.
pub fn save_png(path: &Path, img: &Raster) -> Result<usize, String> {
    let bytes = attachments::encode_png(img).map_err(|e| e.message())?;
    if let Some(dir) = path.parent()
        && !dir.as_os_str().is_empty()
    {
        std::fs::create_dir_all(dir)
            .map_err(|e| fill("cartella degli screenshot non creabile: {}", &[&e.to_string()]))?;
    }
    let tmp = path.with_extension("png.tmp");
    let written = std::fs::write(&tmp, &bytes).and_then(|_| std::fs::rename(&tmp, path));
    if let Err(e) = written {
        let _ = std::fs::remove_file(&tmp);
        return Err(fill("salvataggio dello screenshot non riuscito: {}", &[&e.to_string()]));
    }
    Ok(bytes.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raster(w: u32, h: u32) -> Raster {
        Raster { w, h, pixels: vec![0x40; (w * h * 4) as usize], scale: 1.0 }
    }

    #[test]
    fn save_png_creates_the_folder_and_writes_a_valid_png() {
        let dir = std::env::temp_dir().join(format!("spritzer-capture-save-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("captures").join("screenshot-prova.png");
        let img = raster(3, 2);
        let bytes = save_png(&path, &img).expect("PNG salvato");
        assert_eq!(bytes, attachments::encode_png(&img).unwrap().len());
        let on_disk = std::fs::read(&path).unwrap();
        assert_eq!(on_disk, attachments::encode_png(&img).unwrap());
        assert_eq!(&on_disk[..8], &[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]);
        assert_eq!(u32::from_be_bytes([on_disk[16], on_disk[17], on_disk[18], on_disk[19]]), 3);
        assert_eq!(u32::from_be_bytes([on_disk[20], on_disk[21], on_disk[22], on_disk[23]]), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn save_png_reports_an_error_when_the_destination_is_not_writable() {
        // Una cartella al posto del file: la rinomina fallisce e l'errore è localizzato.
        let dir = std::env::temp_dir().join(format!("spritzer-capture-bad-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("x.png")).unwrap();
        let err = save_png(&dir.join("x.png"), &raster(2, 2)).expect_err("salvataggio rifiutato");
        assert!(err.contains("salvataggio") || err.contains("saving"), "{err}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn screenshot_too_large_is_refused_before_writing() {
        let dir = std::env::temp_dir().join(format!("spritzer-capture-big-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("big.png");
        let mut img = raster(1, 1);
        img.w = 10_000;
        img.h = 10_000;
        let err = save_png(&path, &img).expect_err("troppo grande");
        assert!(err.contains("troppo grande") || err.contains("too large"), "{err}");
        assert!(!path.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
