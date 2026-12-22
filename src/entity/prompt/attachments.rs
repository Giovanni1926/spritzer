//! Allegati della finestra del prompt: screenshot di una regione dello schermo.
//!
//! Regole pure (niente Win32, niente thread): il ritaglio della cattura, la miniatura mostrata
//! nel «Prima», il nome e il percorso del PNG in `%LOCALAPPDATA%\spritzer\captures\`, la codifica
//! PNG (Rust puro con `flate2`, già nel grafo), i limiti di dimensione e il riferimento messo nel
//! «Dopo» all'invio. La cattura interattiva e la scrittura del file stanno in
//! `boundary::platform::capture`.

use crate::entity::geom::Raster;
use std::ffi::OsStr;
use std::io::Write;
use std::path::{Path, PathBuf};

/// Numero massimo di allegati in una finestra del prompt (riferimenti e screenshot).
pub const MAX_ATTACHMENTS: usize = 10;

/// Dimensione massima del PNG di uno screenshot (byte).
pub const MAX_SCREENSHOT_BYTES: usize = 10 * 1024 * 1024;

/// Pixel massimi di uno screenshot: stesso tetto della decodifica immagini, per non esaurire la
/// memoria con schermi enormi.
pub const MAX_SCREENSHOT_PIXELS: u64 = 40_000_000;

/// Dimensione massima della miniatura mostrata nel «Prima» (pixel).
pub const THUMB_MAX_W: u32 = 160;
pub const THUMB_MAX_H: u32 = 100;

/// Rettangolo di ritaglio in pixel dell'immagine (origine in alto a sinistra).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Crop {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

/// Perché uno screenshot non si può allegare. Il messaggio è in italiano: la UI lo tradurrà con
/// le voci di `i18n` quando la finestra del prompt lo mostrerà.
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
    /// Già [`MAX_ATTACHMENTS`] allegati nel prompt.
    TooManyAttachments,
}

impl ScreenshotError {
    pub fn message(&self) -> String {
        match self {
            Self::Empty => "Lo screenshot è vuoto.".to_string(),
            Self::TooLarge { w, h } => format!("Lo screenshot è troppo grande ({w}×{h}): riduci la regione."),
            Self::InvalidRaster => "Lo screenshot non è valido.".to_string(),
            Self::PngTooLarge { bytes } => {
                format!("Lo screenshot è troppo grande ({bytes} byte): il massimo è {} byte.", MAX_SCREENSHOT_BYTES)
            }
            Self::TooManyAttachments => {
                format!("Hai già {MAX_ATTACHMENTS} allegati: togli qualcosa prima di aggiungere lo screenshot.")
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

/// Ritaglia `src` al rettangolo (`x`, `y`, `w`, `h`) in pixel. `None` se il rettangolo è vuoto,
/// esce dall'immagine o il raster non è valido.
pub fn crop(src: &Raster, x: u32, y: u32, w: u32, h: u32) -> Option<Raster> {
    check_raster(src).ok()?;
    if w == 0 || h == 0 {
        return None;
    }
    let x1 = x.checked_add(w)?;
    let y1 = y.checked_add(h)?;
    if x1 > src.w || y1 > src.h {
        return None;
    }
    let row = src.w as usize * 4;
    let crop_row = w as usize * 4;
    let mut pixels = Vec::with_capacity(crop_row * h as usize);
    for yy in y..y1 {
        let start = yy as usize * row + x as usize * 4;
        pixels.extend_from_slice(&src.pixels[start..start + crop_row]);
    }
    Some(Raster { w, h, pixels, scale: src.scale })
}

/// Trasforma un trascinamento da `start` a `end` (pixel della cattura, anche fuori dai bordi o
/// negativi) nel rettangolo normalizzato dentro `w`×`h`: `None` se l'intersezione è vuota.
pub fn drag_crop(start: (i32, i32), end: (i32, i32), w: u32, h: u32) -> Option<Crop> {
    if w == 0 || h == 0 {
        return None;
    }
    let (max_x, max_y) = (w as i64, h as i64);
    let x0 = (start.0 as i64).min(end.0 as i64).clamp(0, max_x);
    let x1 = (start.0 as i64).max(end.0 as i64).clamp(0, max_x);
    let y0 = (start.1 as i64).min(end.1 as i64).clamp(0, max_y);
    let y1 = (start.1 as i64).max(end.1 as i64).clamp(0, max_y);
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    Some(Crop { x: x0 as u32, y: y0 as u32, w: (x1 - x0) as u32, h: (y1 - y0) as u32 })
}

/// Dimensione della miniatura di `w`×`h` dentro `max_w`×`max_h`: proporzioni conservate, mai
/// ingrandita. `None` se immagine o massimo sono vuoti.
pub fn thumbnail_size(w: u32, h: u32, max_w: u32, max_h: u32) -> Option<(u32, u32)> {
    if w == 0 || h == 0 || max_w == 0 || max_h == 0 {
        return None;
    }
    if w <= max_w && h <= max_h {
        return Some((w, h));
    }
    // La scala limitante si confronta con gli interi (niente float): max_w/w contro max_h/h.
    if max_w as u64 * h as u64 <= max_h as u64 * w as u64 {
        let tw = max_w.max(1);
        let th = ((h as u64 * max_w as u64 + w as u64 / 2) / w as u64).max(1).min(max_h as u64) as u32;
        Some((tw, th))
    } else {
        let th = max_h.max(1);
        let tw = ((w as u64 * max_h as u64 + h as u64 / 2) / h as u64).max(1).min(max_w as u64) as u32;
        Some((tw, th))
    }
}

/// Miniatura di `src` dentro `max_w`×`max_h` pixel: riduce con la media dei pixel coperti (BGRA
/// premoltiplicato), mai ingrandisce. Raster non valido → raster vuoto.
pub fn thumbnail(src: &Raster, max_w: u32, max_h: u32) -> Raster {
    if check_raster(src).is_err() {
        return Raster { w: 0, h: 0, pixels: Vec::new(), scale: 1.0 };
    }
    let Some((tw, th)) = thumbnail_size(src.w, src.h, max_w, max_h) else {
        return Raster { w: 0, h: 0, pixels: Vec::new(), scale: 1.0 };
    };
    if (tw, th) == (src.w, src.h) {
        return src.clone();
    }
    let (sw, sh) = (src.w as u64, src.h as u64);
    let mut pixels = vec![0u8; tw as usize * th as usize * 4];
    for ty in 0..th as u64 {
        let y0 = ty * sh / th as u64;
        let y1 = (((ty + 1) * sh / th as u64).max(y0 + 1)).min(sh);
        for tx in 0..tw as u64 {
            let x0 = tx * sw / tw as u64;
            let x1 = (((tx + 1) * sw / tw as u64).max(x0 + 1)).min(sw);
            let mut sum = [0u64; 4];
            let mut n = 0u64;
            for sy in y0..y1 {
                for sx in x0..x1 {
                    let i = ((sy * sw + sx) * 4) as usize;
                    for c in 0..4 {
                        sum[c] += src.pixels[i + c] as u64;
                    }
                    n += 1;
                }
            }
            let o = ((ty * tw as u64 + tx) * 4) as usize;
            for c in 0..4 {
                pixels[o + c] = ((sum[c] + n / 2) / n.max(1)) as u8;
            }
        }
    }
    Raster { w: tw, h: th, pixels, scale: 1.0 }
}

/// Miniatura di uno screenshot per l'anteprima nel «Prima» (`THUMB_MAX_W`×`THUMB_MAX_H`).
pub fn screenshot_thumbnail(src: &Raster) -> Raster {
    thumbnail(src, THUMB_MAX_W, THUMB_MAX_H)
}

/// Cartella degli screenshot catturati: `%LOCALAPPDATA%\spritzer\captures`.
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

/// Riga di riferimento a uno screenshot per il «Dopo», messa in coda all'invio: il percorso del
/// PNG fra backtick, con il marcatore `Screenshot:`.
pub fn screenshot_reference(path: &Path) -> String {
    format!("Screenshot: `{}`", path.display())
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

/// Screenshot allegato al prompt: il PNG su disco e la miniatura per il «Prima». L'immagine
/// intera non resta in memoria dopo il salvataggio.
#[derive(Clone, Debug, PartialEq)]
pub struct Screenshot {
    /// Percorso del PNG salvato (in `%LOCALAPPDATA%\spritzer\captures\`).
    pub path: PathBuf,
    pub width: u32,
    pub height: u32,
    /// Dimensione del PNG in byte.
    pub bytes: usize,
    /// Miniatura per l'anteprima nel «Prima» (al più `THUMB_MAX_W`×`THUMB_MAX_H`).
    pub thumb: Raster,
}

impl Screenshot {
    /// Costruisce l'allegato da una cattura già salvata in `path` come PNG di `bytes` byte.
    pub fn new(path: PathBuf, image: &Raster, bytes: usize) -> Result<Self, ScreenshotError> {
        check_raster(image)?;
        if bytes > MAX_SCREENSHOT_BYTES {
            return Err(ScreenshotError::PngTooLarge { bytes });
        }
        Ok(Self {
            path,
            width: image.w,
            height: image.h,
            bytes,
            thumb: screenshot_thumbnail(image),
        })
    }

    /// Riga di riferimento per il «Dopo»: [`screenshot_reference`] sul percorso del PNG.
    pub fn reference(&self) -> String {
        screenshot_reference(&self.path)
    }
}

/// Controlla il limite di allegati: `existing` è quanti ce ne sono già nel prompt.
pub fn ensure_can_add(existing: usize) -> Result<(), ScreenshotError> {
    if existing >= MAX_ATTACHMENTS {
        Err(ScreenshotError::TooManyAttachments)
    } else {
        Ok(())
    }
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
    fn ritaglio_di_una_regione() {
        // 3×2: ogni pixel ha un valore distinto.
        let src = raster(
            3,
            2,
            &[[1, 0, 0, 255], [2, 0, 0, 255], [3, 0, 0, 255], [4, 0, 0, 255], [5, 0, 0, 255], [6, 0, 0, 255]],
        );
        let c = crop(&src, 1, 0, 2, 1).unwrap();
        assert_eq!((c.w, c.h), (2, 1));
        assert_eq!(c.pixels, [2, 0, 0, 255, 3, 0, 0, 255]);
        let c = crop(&src, 0, 1, 3, 1).unwrap();
        assert_eq!(c.pixels, [4, 0, 0, 255, 5, 0, 0, 255, 6, 0, 0, 255]);
        // Un solo pixel e l'immagine intera.
        let c = crop(&src, 2, 1, 1, 1).unwrap();
        assert_eq!(c.pixels, [6, 0, 0, 255]);
        assert_eq!(crop(&src, 0, 0, 3, 2).unwrap(), src);
    }

    #[test]
    fn ritaglio_fuori_dai_bordi_o_vuoto() {
        let src = raster(2, 2, &[[1, 2, 3, 255]; 4]);
        assert!(crop(&src, 0, 0, 0, 1).is_none());
        assert!(crop(&src, 0, 0, 1, 0).is_none());
        assert!(crop(&src, 2, 0, 1, 1).is_none());
        assert!(crop(&src, 1, 1, 2, 1).is_none());
        assert!(crop(&src, u32::MAX, 0, 2, 1).is_none());
        // Raster incoerente.
        let bad = Raster { w: 2, h: 2, pixels: vec![0; 4], scale: 1.0 };
        assert!(crop(&bad, 0, 0, 1, 1).is_none());
    }

    #[test]
    fn trascinamento_normalizzato_e_limitato() {
        // Da in basso a destra verso l'alto a sinistra.
        assert_eq!(drag_crop((30, 40), (10, 15), 100, 50), Some(Crop { x: 10, y: 15, w: 20, h: 25 }));
        // Trascinato oltre i bordi: tagliato all'immagine.
        assert_eq!(drag_crop((-20, -5), (150, 80), 100, 50), Some(Crop { x: 0, y: 0, w: 100, h: 50 }));
        assert_eq!(drag_crop((90, 45), (200, 90), 100, 50), Some(Crop { x: 90, y: 45, w: 10, h: 5 }));
        // Click senza trascinamento o interamente fuori: nessuna regione.
        assert_eq!(drag_crop((10, 10), (10, 10), 100, 50), None);
        assert_eq!(drag_crop((-10, -10), (-2, -2), 100, 50), None);
        assert_eq!(drag_crop((0, 0), (1, 1), 0, 50), None);
    }

    #[test]
    fn dimensioni_della_miniatura() {
        assert_eq!(thumbnail_size(800, 600, 160, 100), Some((133, 100)));
        assert_eq!(thumbnail_size(1000, 500, 160, 100), Some((160, 80)));
        assert_eq!(thumbnail_size(500, 1000, 160, 100), Some((50, 100)));
        // Mai ingrandita.
        assert_eq!(thumbnail_size(100, 50, 160, 100), Some((100, 50)));
        assert_eq!(thumbnail_size(1, 1, 1, 1), Some((1, 1)));
        assert_eq!(thumbnail_size(0, 10, 160, 100), None);
        assert_eq!(thumbnail_size(10, 10, 0, 100), None);
    }

    #[test]
    fn miniatura_media_a_riquadri() {
        // 4×2: ogni pixel un colore distinto; miniatura 2×1 media i blocchi 2×2.
        let mut px = Vec::new();
        for y in 0..2u8 {
            for x in 0..4u8 {
                let v = y * 40 + x * 10;
                px.push([v, v + 1, v + 2, 255]);
            }
        }
        let src = raster(4, 2, &px);
        let t = thumbnail(&src, 2, 1);
        assert_eq!((t.w, t.h), (2, 1));
        // Primo blocco: (0,1,2), (10,11,12), (40,41,42), (50,51,52) → medie 25,26,27.
        assert_eq!(t.pixels[..4], [25, 26, 27, 255]);
        // Secondo blocco: (20,21,22), (30,31,32), (60,61,62), (70,71,72) → medie 45,46,47.
        assert_eq!(t.pixels[4..8], [45, 46, 47, 255]);
        // Già dentro il massimo: è la stessa immagine.
        assert_eq!(thumbnail(&src, 160, 100), src);
        // Raster non valido: miniatura vuota.
        let bad = Raster { w: 2, h: 2, pixels: Vec::new(), scale: 1.0 };
        let empty = thumbnail(&bad, 160, 100);
        assert_eq!((empty.w, empty.h, empty.pixels.len()), (0, 0, 0));
    }

    #[test]
    fn miniatura_di_screenshot() {
        let src = raster(800, 600, &vec![[10, 20, 30, 255]; 800 * 600]);
        let t = screenshot_thumbnail(&src);
        assert_eq!((t.w, t.h), (133, 100));
        assert_eq!(t.pixels.len(), 133 * 100 * 4);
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
    fn riferimento_del_png() {
        let path = Path::new(r"C:\Users\giova\AppData\Local\spritzer\captures\screenshot-1234.png");
        assert_eq!(screenshot_reference(path), r"Screenshot: `C:\Users\giova\AppData\Local\spritzer\captures\screenshot-1234.png`");
        let shot = Screenshot::new(path.to_path_buf(), &raster(2, 2, &[[1, 2, 3, 255]; 4]), 100).unwrap();
        assert_eq!(shot.reference(), screenshot_reference(path));
        assert_eq!((shot.width, shot.height, shot.bytes), (2, 2, 100));
        assert_eq!((shot.thumb.w, shot.thumb.h), (2, 2));
    }

    #[test]
    fn limiti_dei_allegati_e_dello_screenshot() {
        assert_eq!(ensure_can_add(0), Ok(()));
        assert_eq!(ensure_can_add(MAX_ATTACHMENTS - 1), Ok(()));
        assert_eq!(ensure_can_add(MAX_ATTACHMENTS), Err(ScreenshotError::TooManyAttachments));
        let img = raster(2, 1, &[[1, 2, 3, 255], [4, 5, 6, 255]]);
        assert_eq!(
            Screenshot::new(PathBuf::from("x.png"), &img, MAX_SCREENSHOT_BYTES + 1),
            Err(ScreenshotError::PngTooLarge { bytes: MAX_SCREENSHOT_BYTES + 1 })
        );
        assert_eq!(Screenshot::new(PathBuf::from("x.png"), &Raster { w: 0, h: 0, pixels: vec![], scale: 1.0 }, 10), Err(ScreenshotError::Empty));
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
