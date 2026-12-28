//! Immagini allegate a un messaggio: codifica in PNG di un'immagine incollata, con i suoi limiti,
//! e nome del file in `%LOCALAPPDATA%\spritzer\captures\` (la scrittura su disco sta in
//! `boundary::platform::capture`). PNG in Rust puro con `flate2`, già nel grafo.

use crate::entity::geom::Raster;
use crate::entity::i18n::{self, Lang};
use std::ffi::OsStr;
use std::io::Write;
use std::path::{Path, PathBuf};

/// Dimensione massima del PNG di uno screenshot (byte).
pub const MAX_SCREENSHOT_BYTES: usize = 10 * 1024 * 1024;

/// Pixel massimi di uno screenshot: stesso tetto della decodifica immagini, per non esaurire la
/// memoria con schermi enormi.
pub const MAX_SCREENSHOT_PIXELS: u64 = 40_000_000;

/// Perché uno screenshot non si può allegare; il messaggio è tradotto con `i18n`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ScreenshotError {
    /// Immagine senza pixel.
    Empty,
    /// Dimensioni oltre [`MAX_SCREENSHOT_PIXELS`].
    TooLarge { w: u32, h: u32 },
    /// Pixel mancanti o incoerenti con le dimensioni.
    InvalidRaster,
    /// PNG più grande di [`MAX_SCREENSHOT_BYTES`].
    PngTooLarge { bytes: usize },
}

impl ScreenshotError {
    /// Testo localizzato nella lingua dell'interfaccia.
    pub fn message(&self) -> String {
        self.message_lang(i18n::lang())
    }

    /// Testo localizzato in una lingua esplicita.
    pub fn message_lang(&self, lang: Lang) -> String {
        match self {
            Self::Empty => i18n::fill_lang(lang, "Lo screenshot è vuoto.", &[]),
            Self::TooLarge { w, h } => {
                let size = format!("{w}×{h}");
                i18n::fill_lang(lang, "Lo screenshot è troppo grande ({}): riduci la regione.", &[&size])
            }
            Self::InvalidRaster => i18n::fill_lang(lang, "Lo screenshot non è valido.", &[]),
            Self::PngTooLarge { bytes } => {
                let (bytes, max) = (bytes.to_string(), MAX_SCREENSHOT_BYTES.to_string());
                i18n::fill_lang(
                    lang,
                    "Lo screenshot è troppo grande ({} byte): il massimo è {} byte.",
                    &[&bytes, &max],
                )
            }
        }
    }
}

impl std::fmt::Display for ScreenshotError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message())
    }
}

impl std::error::Error for ScreenshotError {}

/// Controlla che `img` sia un raster non vuoto, con i pixel giusti e nei limiti di uno screenshot.
pub fn check_raster(img: &Raster) -> Result<(), ScreenshotError> {
    if img.w == 0 || img.h == 0 {
        return Err(ScreenshotError::Empty);
    }
    let pixels = img.w as u64 * img.h as u64;
    if pixels > MAX_SCREENSHOT_PIXELS {
        return Err(ScreenshotError::TooLarge { w: img.w, h: img.h });
    }
    if img.pixels.len() as u64 != pixels * 4 {
        return Err(ScreenshotError::InvalidRaster);
    }
    Ok(())
}

/// Cartella delle immagini incollate nelle conversazioni: `%LOCALAPPDATA%\spritzer\captures`.
pub fn captures_dir() -> PathBuf {
    captures_dir_in(std::env::var_os("LOCALAPPDATA").as_deref())
}

/// Cartella degli screenshot dalla variabile `LOCALAPPDATA` (per i test): senza la variabile (o
/// vuota) ripiega in `spritzer\captures` sotto la cartella temporanea.
pub fn captures_dir_in(local_appdata: Option<&OsStr>) -> PathBuf {
    let base = local_appdata
        .map(PathBuf::from)
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(std::env::temp_dir);
    base.join("spritzer").join("captures")
}

/// Percorso di un nuovo screenshot al tempo `now_ms` (millisecondi Unix): `screenshot-<ms>.png`,
/// con `-2`, `-3`… se il nome è già occupato in `dir`.
pub fn capture_path(dir: &Path, now_ms: u128) -> PathBuf {
    let first = dir.join(format!("screenshot-{now_ms}.png"));
    if !first.exists() {
        return first;
    }
    for n in 2u32.. {
        let p = dir.join(format!("screenshot-{now_ms}-{n}.png"));
        if !p.exists() {
            return p;
        }
    }
    unreachable!()
}

/// Istante corrente in millisecondi Unix (per il nome del PNG).
pub fn now_ms() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

/// Codifica `img` in PNG (RGBA 8 bit, senza perdita): errore se il raster non è valido o se il
/// PNG supera [`MAX_SCREENSHOT_BYTES`].
pub fn encode_png(img: &Raster) -> Result<Vec<u8>, ScreenshotError> {
    encode_png_limit(img, MAX_SCREENSHOT_BYTES)
}

/// Come [`encode_png`], con un tetto sui byte del PNG (per i test).
pub fn encode_png_limit(img: &Raster, max_bytes: usize) -> Result<Vec<u8>, ScreenshotError> {
    check_raster(img)?;
    let mut out = Vec::new();
    out.extend_from_slice(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]);
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&img.w.to_be_bytes());
    ihdr.extend_from_slice(&img.h.to_be_bytes());
    // 8 bit per canale, RGBA, deflate, filtro standard, non interlacciato.
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    png_chunk(&mut out, b"IHDR", &ihdr);
    // Righe con filtro 0 (None): da BGRA premoltiplicato a RGBA non premoltiplicato.
    let row_len = img.w as usize * 4;
    let mut raw = Vec::with_capacity((row_len + 1) * img.h as usize);
    for row in img.pixels.chunks_exact(row_len) {
        raw.push(0);
        for px in row.chunks_exact(4) {
            let (b, g, r, a) = (px[0], px[1], px[2], px[3]);
            let (r, g, b) = if a == 255 {
                (r, g, b)
            } else if a == 0 {
                (0, 0, 0)
            } else {
                let un = |c: u8| ((c as u32 * 255 + a as u32 / 2) / a as u32).min(255) as u8;
                (un(r), un(g), un(b))
            };
            raw.extend_from_slice(&[r, g, b, a]);
        }
    }
    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    z.write_all(&raw).map_err(|_| ScreenshotError::InvalidRaster)?;
    let idat = z.finish().map_err(|_| ScreenshotError::InvalidRaster)?;
    png_chunk(&mut out, b"IDAT", &idat);
    png_chunk(&mut out, b"IEND", &[]);
    if out.len() > max_bytes {
        return Err(ScreenshotError::PngTooLarge { bytes: out.len() });
    }
    Ok(out)
}

fn png_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut crc = flate2::Crc::new();
    crc.update(kind);
    crc.update(data);
    out.extend_from_slice(&crc.sum().to_be_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raster(w: u32, h: u32, px: &[[u8; 4]]) -> Raster {
        assert_eq!(px.len(), (w * h) as usize);
        let pixels = px.iter().flatten().copied().collect();
        Raster { w, h, pixels, scale: 1.0 }
    }

    #[test]
    fn limite_dimensioni_dell_immagine() {
        let ok = raster(1, 1, &[[1, 2, 3, 255]]);
        assert_eq!(check_raster(&ok), Ok(()));
        assert_eq!(check_raster(&Raster { w: 0, h: 1, pixels: Vec::new(), scale: 1.0 }), Err(ScreenshotError::Empty));
        assert_eq!(
            check_raster(&Raster { w: 10_000, h: 10_000, pixels: Vec::new(), scale: 1.0 }),
            Err(ScreenshotError::TooLarge { w: 10_000, h: 10_000 })
        );
        let bad = Raster { w: 2, h: 2, pixels: vec![0; 4], scale: 1.0 };
        assert_eq!(check_raster(&bad), Err(ScreenshotError::InvalidRaster));
        assert!(ScreenshotError::TooLarge { w: 10_000, h: 10_000 }.message().contains("10000×10000"));
        // Messaggi anche in inglese.
        assert!(ScreenshotError::Empty.message_lang(Lang::En).contains("empty"));
        assert!(ScreenshotError::TooLarge { w: 10_000, h: 10_000 }.message_lang(Lang::En).contains("too large"));
        assert!(ScreenshotError::InvalidRaster.message_lang(Lang::En).contains("not valid"));
        assert!(ScreenshotError::PngTooLarge { bytes: 1 }.message_lang(Lang::En).contains("maximum"));
    }

    #[test]
    fn cartella_e_nome_del_png() {
        let dir = captures_dir_in(Some(OsStr::new(r"C:\Users\prova\AppData\Local")));
        assert_eq!(dir, PathBuf::from(r"C:\Users\prova\AppData\Local\spritzer\captures"));
        assert_eq!(captures_dir_in(Some(OsStr::new(""))), std::env::temp_dir().join("spritzer").join("captures"));
        // Nome nuovo e univoco: se esiste già, aggiunge -2, -3…
        let tmp = std::env::temp_dir().join(format!("spritzer-captures-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        let first = capture_path(&tmp, 1234);
        assert_eq!(first, tmp.join("screenshot-1234.png"));
        std::fs::write(&first, b"x").unwrap();
        let second = capture_path(&tmp, 1234);
        assert_eq!(second, tmp.join("screenshot-1234-2.png"));
        std::fs::write(&second, b"x").unwrap();
        let third = capture_path(&tmp, 1234);
        assert_eq!(third, tmp.join("screenshot-1234-3.png"));
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn png_roundtrip_rgba() {
        // Pixel opaco: BGRA (b=10, g=20, r=30) → RGBA (30, 20, 10, 255).
        // Pixel semitrasparente premoltiplicato: BGRA (64, 32, 16, 128) → RGBA (32, 64, 128, 128).
        let img = raster(2, 1, &[[10, 20, 30, 255], [64, 32, 16, 128]]);
        let png = encode_png(&img).unwrap();
        assert_eq!(&png[..8], &[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]);
        // Primo blocco: IHDR di 13 byte subito dopo la firma.
        assert_eq!(&png[8..12], &13u32.to_be_bytes());
        assert_eq!(&png[12..16], b"IHDR");
        let ihdr = &png[16..29];
        assert_eq!(&ihdr[0..4], &2u32.to_be_bytes());
        assert_eq!(&ihdr[4..8], &1u32.to_be_bytes());
        assert_eq!(&ihdr[8..13], &[8, 6, 0, 0, 0]);
        // CRC dell'IHDR valido.
        let mut crc = flate2::Crc::new();
        crc.update(b"IHDR");
        crc.update(ihdr);
        assert_eq!(&png[29..33], &crc.sum().to_be_bytes());
        // Blocco IDAT: si decomprime nelle due righe (filtro 0 + RGBA).
        let idat_len = u32::from_be_bytes([png[33], png[34], png[35], png[36]]) as usize;
        assert_eq!(&png[37..41], b"IDAT");
        let idat = &png[41..41 + idat_len];
        let mut raw = Vec::new();
        std::io::Read::read_to_end(&mut flate2::read::ZlibDecoder::new(idat), &mut raw).unwrap();
        assert_eq!(raw, [0, 30, 20, 10, 255, 32, 64, 128, 128]);
        // Chiude con IEND (CRC 0xAE426082).
        assert_eq!(&png[png.len() - 8..png.len() - 4], b"IEND");
        assert_eq!(&png[png.len() - 4..], &0xae426082u32.to_be_bytes());
    }

    #[test]
    fn png_oltre_il_limite_e_raster_invalido() {
        let img = raster(2, 2, &[[1, 2, 3, 255]; 4]);
        let full = encode_png(&img).unwrap();
        assert_eq!(encode_png_limit(&img, full.len()), Ok(full.clone()));
        assert_eq!(
            encode_png_limit(&img, 16),
            Err(ScreenshotError::PngTooLarge { bytes: full.len() })
        );
        let bad = Raster { w: 2, h: 2, pixels: vec![0; 4], scale: 1.0 };
        assert_eq!(encode_png(&bad), Err(ScreenshotError::InvalidRaster));
    }
}
