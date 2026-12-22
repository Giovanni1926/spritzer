//! Formato `.spx` (*Spritzer Packed Index*, piano §3): header fisso da 32 byte, `FileTable`,
//! `SymbolTable`, `IdIndex` e `BucketTrigrams` in pagine DEFLATE indipendenti da ~64 KB, TOC con
//! indice sparso (prima chiave di ogni pagina) e SHA-256 finale dell'intero contenuto.
//!
//! Puro: lavora su `Write` e `Read + Seek` (il file vero lo apre `boundary::system::index`).
//! Il lettore tiene in RAM solo TOC, indici sparsi e `FileTable`; ogni ricerca legge e
//! decomprime una sola pagina.
//!
//! Ondata 1, agente 1a.

use super::codec::{
    decode_buckets, decode_postings, encode_buckets, encode_postings, front_decode, front_encode,
    get_varint, put_varint, unzigzag, zigzag,
};
use super::{lang_from_u8, lang_to_u8, DefLoc, FileEntry, FileId, FileList, SymbolKind, BUCKET_SHIFT, FORMAT_VERSION};
use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;
use flate2::Compression;
use sha2::{Digest, Sha256};
use std::io::{self, Read, Seek, SeekFrom, Write};

pub const MAGIC: &[u8; 4] = b"SPX1";
/// Dimensione non compressa a cui si taglia una pagina.
pub const PAGE_BYTES: usize = 64 * 1024;

/// Contenuto completo di un indice, pronto per la scrittura. Tutte le liste sono ordinate per
/// chiave (le definizioni per nome esatto, gli identificatori case-folded, i trigrammi per `u24`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SpxData {
    /// Cartella del workspace (verifica anti-collisione dell'hash del nome del file).
    pub root: String,
    /// Ordinati per `path`; l'indice nel vettore è il `FileId`.
    pub files: Vec<FileEntry>,
    pub defs: Vec<(String, Vec<DefLoc>)>,
    pub ids: Vec<(String, Vec<(FileId, u8)>)>,
    /// Trigramma → bucket (`file_id >> BUCKET_SHIFT`) crescenti.
    pub trigrams: Vec<(u32, Vec<u32>)>,
    /// Riga 0-based del primo `#[cfg(test)]` per file, ordinata per `FileId`.
    pub cfg_tests: Vec<(FileId, u32)>,
}

#[derive(Debug)]
pub enum SpxError {
    Io(io::Error),
    BadMagic,
    /// Versione del formato diversa da `FORMAT_VERSION`: si ricostruisce.
    Version(u16),
    /// Checksum o struttura non validi.
    Corrupt(&'static str),
}

impl From<io::Error> for SpxError {
    fn from(e: io::Error) -> Self {
        SpxError::Io(e)
    }
}

impl std::fmt::Display for SpxError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SpxError::Io(e) => write!(f, "{e}"),
            SpxError::BadMagic => f.write_str("non è un indice .spx"),
            SpxError::Version(v) => write!(f, "versione del formato {v} non supportata"),
            SpxError::Corrupt(what) => write!(f, "indice danneggiato: {what}"),
        }
    }
}

const HEADER_LEN: usize = 32;
const HASH_LEN: usize = 32;
/// Tetto alla dimensione di un blocco decompresso (difesa da file malevoli).
const MAX_INFLATED: u64 = 256 * 1024 * 1024;

/// Sezioni con pagine e indice sparso.
const SEC_DEFS: usize = 0;
const SEC_IDS: usize = 1;
const SEC_TRIGRAMS: usize = 2;
const SEC_CFG_TESTS: usize = 3;

/// Voce dell'indice sparso: prima chiave della pagina, posizione e lunghezza compressa.
#[derive(Clone, Debug)]
struct PageRef {
    key: Vec<u8>,
    off: u64,
    len: u32,
}

fn deflate(raw: &[u8]) -> Vec<u8> {
    let mut e = DeflateEncoder::new(Vec::new(), Compression::new(6));
    // Scrittura su Vec: non può fallire.
    let _ = e.write_all(raw);
    e.finish().unwrap_or_default()
}

fn inflate(comp: &[u8]) -> Result<Vec<u8>, SpxError> {
    let mut out = Vec::new();
    DeflateDecoder::new(comp)
        .take(MAX_INFLATED)
        .read_to_end(&mut out)
        .map_err(|_| SpxError::Corrupt("blocco compresso non valido"))?;
    if out.len() as u64 >= MAX_INFLATED {
        return Err(SpxError::Corrupt("blocco troppo grande"));
    }
    Ok(out)
}

fn tri_key(t: u32) -> [u8; 3] {
    [(t >> 16) as u8, (t >> 8) as u8, t as u8]
}

fn n_buckets(file_count: u32) -> u32 {
    ((file_count as u64 + (1u64 << BUCKET_SHIFT) - 1) >> BUCKET_SHIFT) as u32
}

fn flush_page(buf: &mut Vec<u8>, pages: &mut Vec<PageRef>, first: &[u8], body: &mut Vec<u8>, count: u64) {
    let mut raw = Vec::with_capacity(body.len() + 5);
    put_varint(&mut raw, count);
    raw.extend_from_slice(body);
    let comp = deflate(&raw);
    pages.push(PageRef { key: first.to_vec(), off: buf.len() as u64, len: comp.len() as u32 });
    buf.extend_from_slice(&comp);
    body.clear();
}

/// Scrive una sezione: voci ordinate tagliate in pagine da ~`PAGE_BYTES` non compressi, ognuna
/// con front-coding che riparte da zero e compressa a parte.
fn build_section<T>(
    buf: &mut Vec<u8>,
    items: &[T],
    key: impl Fn(&T) -> Vec<u8>,
    payload: impl Fn(&T, &mut Vec<u8>),
) -> Vec<PageRef> {
    let mut pages = Vec::new();
    let mut body = Vec::new();
    let (mut count, mut prev, mut first) = (0u64, Vec::<u8>::new(), Vec::<u8>::new());
    for it in items {
        let k = key(it);
        if count == 0 {
            first = k.clone();
            prev.clear();
        }
        front_encode(&mut body, &prev, &k);
        payload(it, &mut body);
        prev = k;
        count += 1;
        if body.len() >= PAGE_BYTES {
            flush_page(buf, &mut pages, &first, &mut body, count);
            count = 0;
        }
    }
    if count > 0 {
        flush_page(buf, &mut pages, &first, &mut body, count);
    }
    pages
}

fn put_pages(toc: &mut Vec<u8>, pages: &[PageRef]) {
    put_varint(toc, pages.len() as u64);
    for p in pages {
        put_varint(toc, p.key.len() as u64);
        toc.extend_from_slice(&p.key);
        put_varint(toc, p.off);
        put_varint(toc, p.len as u64);
    }
}

/// Scrive l'indice completo.
pub fn write(data: &SpxData, out: &mut impl Write) -> io::Result<()> {
    let mut buf = vec![0u8; HEADER_LEN];

    // FileTable.
    let mut ft = Vec::new();
    put_varint(&mut ft, data.root.len() as u64);
    ft.extend_from_slice(data.root.as_bytes());
    let (mut prev_path, mut prev_mtime) = (Vec::<u8>::new(), 0i64);
    for f in &data.files {
        front_encode(&mut ft, &prev_path, f.path.as_bytes());
        put_varint(&mut ft, zigzag(f.mtime.wrapping_sub(prev_mtime)));
        put_varint(&mut ft, f.size);
        ft.push(lang_to_u8(f.lang));
        prev_path = f.path.as_bytes().to_vec();
        prev_mtime = f.mtime;
    }
    let ft_off = buf.len() as u64;
    let comp = deflate(&ft);
    let ft_len = comp.len() as u64;
    buf.extend_from_slice(&comp);

    let file_count = data.files.len() as u32;
    let nb = n_buckets(file_count);

    let defs = build_section(
        &mut buf,
        &data.defs,
        |(name, _)| name.as_bytes().to_vec(),
        |(_, locs), out| {
            put_varint(out, locs.len() as u64);
            for l in locs {
                put_varint(out, l.file as u64);
                put_varint(out, l.line as u64);
                put_varint(out, l.col as u64);
                out.push(l.kind.to_u8());
            }
        },
    );
    let ids = build_section(
        &mut buf,
        &data.ids,
        |(name, _)| name.as_bytes().to_vec(),
        |(_, posts), out| encode_postings(out, posts),
    );
    let tris = build_section(
        &mut buf,
        &data.trigrams,
        |(t, _)| tri_key(*t).to_vec(),
        |(_, buckets), out| encode_buckets(out, buckets, nb),
    );
    let cfg_tests = build_section(
        &mut buf,
        &data.cfg_tests,
        |(file, _)| file.to_be_bytes().to_vec(),
        |(_, line), out| put_varint(out, *line as u64),
    );

    // TOC.
    let mut toc = Vec::new();
    put_varint(&mut toc, ft_off);
    put_varint(&mut toc, ft_len);
    put_pages(&mut toc, &defs);
    put_pages(&mut toc, &ids);
    put_pages(&mut toc, &tris);
    put_pages(&mut toc, &cfg_tests);
    let toc_off = buf.len() as u64;
    let toc_comp = deflate(&toc);
    buf.extend_from_slice(&toc_comp);

    // Header.
    buf[0..4].copy_from_slice(MAGIC);
    buf[4..6].copy_from_slice(&FORMAT_VERSION.to_le_bytes());
    buf[6] = BUCKET_SHIFT;
    buf[7] = 0;
    buf[8..12].copy_from_slice(&file_count.to_le_bytes());
    buf[12..16].copy_from_slice(&(data.defs.len() as u32).to_le_bytes());
    buf[16..24].copy_from_slice(&toc_off.to_le_bytes());
    buf[24..28].copy_from_slice(&(toc_comp.len() as u32).to_le_bytes());
    // 28..32 riservati (0).

    let hash = Sha256::digest(&buf);
    out.write_all(&buf)?;
    out.write_all(hash.as_slice())
}

/// Controlla l'SHA-256 finale di un file `.spx` già letto per intero (usato dai test e dalla
/// verifica facoltativa in background, non all'apertura).
#[cfg(test)]
pub fn verify(bytes: &[u8]) -> Result<(), SpxError> {
    if bytes.len() < 4 || &bytes[0..4] != MAGIC {
        return Err(SpxError::BadMagic);
    }
    if bytes.len() < HEADER_LEN + HASH_LEN {
        return Err(SpxError::Corrupt("file troncato"));
    }
    let (content, tail) = bytes.split_at(bytes.len() - HASH_LEN);
    if Sha256::digest(content).as_slice() != tail {
        return Err(SpxError::Corrupt("checksum errato"));
    }
    Ok(())
}

/// Voce di una pagina: chiave e payload.
type Keyed<T> = (Vec<u8>, T);
type Postings = Vec<(FileId, u8)>;

/// Decodifica una pagina: `(chiave, payload)` per ogni voce.
fn decode_page<T>(
    raw: &[u8],
    mut payload: impl FnMut(&[u8], &mut usize) -> Option<T>,
) -> Result<Vec<(Vec<u8>, T)>, SpxError> {
    const BAD: SpxError = SpxError::Corrupt("pagina non valida");
    let mut pos = 0;
    let count = usize::try_from(get_varint(raw, &mut pos).ok_or(BAD)?).map_err(|_| BAD)?;
    if count > raw.len() {
        return Err(BAD);
    }
    let mut v = Vec::with_capacity(count);
    let mut key = Vec::new();
    for _ in 0..count {
        front_decode(raw, &mut pos, &mut key).ok_or(BAD)?;
        let p = payload(raw, &mut pos).ok_or(BAD)?;
        v.push((key.clone(), p));
    }
    if pos != raw.len() {
        return Err(BAD);
    }
    Ok(v)
}

fn defs_payload(n_files: u32) -> impl FnMut(&[u8], &mut usize) -> Option<Vec<DefLoc>> {
    move |raw, pos| {
        let n = usize::try_from(get_varint(raw, pos)?).ok()?;
        if n > raw.len().saturating_sub(*pos) {
            return None;
        }
        let mut v = Vec::with_capacity(n);
        for _ in 0..n {
            let file = u32::try_from(get_varint(raw, pos)?).ok()?;
            let line = u32::try_from(get_varint(raw, pos)?).ok()?;
            let col = u32::try_from(get_varint(raw, pos)?).ok()?;
            let kind = SymbolKind::from_u8(*raw.get(*pos)?);
            *pos += 1;
            if file >= n_files {
                return None;
            }
            v.push(DefLoc { file, line, col, kind });
        }
        Some(v)
    }
}

fn utf8(k: Vec<u8>) -> Result<String, SpxError> {
    String::from_utf8(k).map_err(|_| SpxError::Corrupt("testo non UTF-8"))
}

/// Lettore a pagine.
pub struct SpxReader<R: Read + Seek> {
    src: R,
    root: String,
    files: FileList,
    n_buckets: u32,
    sparse: [Vec<PageRef>; 4],
}

fn get_pages(toc: &[u8], pos: &mut usize, limit: u64) -> Result<Vec<PageRef>, SpxError> {
    const BAD: SpxError = SpxError::Corrupt("TOC non valida");
    let n = usize::try_from(get_varint(toc, pos).ok_or(BAD)?).map_err(|_| BAD)?;
    if n > toc.len() {
        return Err(BAD);
    }
    let mut v = Vec::with_capacity(n);
    for _ in 0..n {
        let kl = usize::try_from(get_varint(toc, pos).ok_or(BAD)?).map_err(|_| BAD)?;
        let key = toc.get(*pos..pos.checked_add(kl).ok_or(BAD)?).ok_or(BAD)?.to_vec();
        *pos += kl;
        let off = get_varint(toc, pos).ok_or(BAD)?;
        let len = u32::try_from(get_varint(toc, pos).ok_or(BAD)?).map_err(|_| BAD)?;
        if off < HEADER_LEN as u64 || off.checked_add(len as u64).ok_or(BAD)? > limit {
            return Err(BAD);
        }
        v.push(PageRef { key, off, len });
    }
    Ok(v)
}

impl<R: Read + Seek> SpxReader<R> {
    /// Legge header, TOC e `FileTable` (pochi ms anche su progetti grandi).
    pub fn open(mut src: R) -> Result<Self, SpxError> {
        const BAD_TOC: SpxError = SpxError::Corrupt("TOC non valida");
        let total = src.seek(SeekFrom::End(0))?;
        src.seek(SeekFrom::Start(0))?;
        let mut h = [0u8; HEADER_LEN];
        let got = {
            let mut n = 0;
            while n < HEADER_LEN {
                match src.read(&mut h[n..])? {
                    0 => break,
                    k => n += k,
                }
            }
            n
        };
        if got < 4 || &h[0..4] != MAGIC {
            return Err(SpxError::BadMagic);
        }
        if got < HEADER_LEN {
            return Err(SpxError::Corrupt("header troncato"));
        }
        let version = u16::from_le_bytes([h[4], h[5]]);
        if version != FORMAT_VERSION {
            return Err(SpxError::Version(version));
        }
        if h[6] != BUCKET_SHIFT {
            return Err(SpxError::Corrupt("bucket_shift inatteso"));
        }
        let file_count = u32::from_le_bytes(h[8..12].try_into().unwrap());
        let toc_off = u64::from_le_bytes(h[16..24].try_into().unwrap());
        let toc_len = u32::from_le_bytes(h[24..28].try_into().unwrap()) as u64;
        if toc_off < HEADER_LEN as u64 || toc_off.checked_add(toc_len).and_then(|e| e.checked_add(HASH_LEN as u64)) != Some(total)
        {
            return Err(SpxError::Corrupt("struttura del file non valida"));
        }
        src.seek(SeekFrom::Start(toc_off))?;
        let mut toc_comp = vec![0u8; toc_len as usize];
        src.read_exact(&mut toc_comp)?;
        let toc = inflate(&toc_comp)?;

        let mut pos = 0;
        let ft_off = get_varint(&toc, &mut pos).ok_or(BAD_TOC)?;
        let ft_len = get_varint(&toc, &mut pos).ok_or(BAD_TOC)?;
        if ft_off < HEADER_LEN as u64 || ft_off.checked_add(ft_len).ok_or(BAD_TOC)? > toc_off {
            return Err(BAD_TOC);
        }
        let sparse = [
            get_pages(&toc, &mut pos, toc_off)?,
            get_pages(&toc, &mut pos, toc_off)?,
            get_pages(&toc, &mut pos, toc_off)?,
            get_pages(&toc, &mut pos, toc_off)?,
        ];

        src.seek(SeekFrom::Start(ft_off))?;
        let mut ft_comp = vec![0u8; ft_len as usize];
        src.read_exact(&mut ft_comp)?;
        let ft = inflate(&ft_comp)?;
        let (root, files) = parse_file_table(&ft, file_count)?;

        Ok(SpxReader { src, root, files, n_buckets: n_buckets(file_count), sparse })
    }

    pub fn root(&self) -> &str {
        &self.root
    }

    /// `FileTable` completa (la posizione è il `FileId`).
    pub fn files(&self) -> &FileList {
        &self.files
    }

    /// Prende la `FileTable` lasciando il lettore (per tenerla in RAM senza copiarla).
    pub fn into_files(self) -> FileList {
        self.files
    }

    fn read_page(&mut self, sec: usize, idx: usize) -> Result<Vec<u8>, SpxError> {
        let p = &self.sparse[sec][idx];
        let (off, len) = (p.off, p.len as usize);
        self.src.seek(SeekFrom::Start(off))?;
        let mut comp = vec![0u8; len];
        self.src.read_exact(&mut comp)?;
        inflate(&comp)
    }

    /// Pagina che può contenere `key` (ricerca binaria sull'indice sparso).
    fn page_for(&mut self, sec: usize, key: &[u8]) -> Result<Option<Vec<u8>>, SpxError> {
        let idx = self.sparse[sec].partition_point(|p| p.key.as_slice() <= key);
        if idx == 0 {
            return Ok(None);
        }
        self.read_page(sec, idx - 1).map(Some)
    }

    fn defs_page(&self, raw: &[u8]) -> Result<Vec<Keyed<Vec<DefLoc>>>, SpxError> {
        decode_page(raw, defs_payload(self.files.len() as u32))
    }

    fn ids_page(&self, raw: &[u8]) -> Result<Vec<Keyed<Postings>>, SpxError> {
        let n = self.files.len() as u32;
        decode_page(raw, |r, p| {
            let v = decode_postings(r, p)?;
            v.iter().all(|(f, _)| *f < n).then_some(v)
        })
    }

    fn tri_page(&self, raw: &[u8]) -> Result<Vec<Keyed<Vec<u32>>>, SpxError> {
        let nb = self.n_buckets;
        decode_page(raw, |r, p| decode_buckets(r, p, nb))
    }

    fn cfg_tests_page(&self, raw: &[u8]) -> Result<Vec<Keyed<u32>>, SpxError> {
        let v = decode_page(raw, |r, p| u32::try_from(get_varint(r, p)?).ok())?;
        let n = self.files.len() as u32;
        if v.iter().any(|(k, _)| k.len() != 4 || u32::from_be_bytes([k[0], k[1], k[2], k[3]]) >= n) {
            return Err(SpxError::Corrupt("riga cfg(test) fuori dai file"));
        }
        Ok(v)
    }

    /// Definizioni con questo nome esatto.
    pub fn defs(&mut self, name: &str) -> Result<Vec<DefLoc>, SpxError> {
        let Some(raw) = self.page_for(SEC_DEFS, name.as_bytes())? else { return Ok(Vec::new()) };
        Ok(self
            .defs_page(&raw)?
            .into_iter()
            .find(|(k, _)| k == name.as_bytes())
            .map(|(_, v)| v)
            .unwrap_or_default())
    }

    /// Nome definito con il punteggio più basso di `score` (`None` = non adatto); a parità il primo
    /// in ordine alfabetico. Legge tutte le definizioni: solo da un thread di ricerca.
    pub fn nearest_def(&mut self, score: &dyn Fn(&str) -> Option<usize>) -> Result<Option<String>, SpxError> {
        let mut best: Option<(usize, String)> = None;
        for i in 0..self.sparse[SEC_DEFS].len() {
            let raw = self.read_page(SEC_DEFS, i)?;
            for (k, _) in self.defs_page(&raw)? {
                let name = utf8(k)?;
                if let Some(d) = score(&name)
                    && best.as_ref().is_none_or(|(b, _)| d < *b)
                {
                    best = Some((d, name));
                }
            }
        }
        Ok(best.map(|(_, name)| name))
    }

    /// Posting list di un identificatore (già case-folded).
    pub fn ids(&mut self, folded: &str) -> Result<Vec<(FileId, u8)>, SpxError> {
        let Some(raw) = self.page_for(SEC_IDS, folded.as_bytes())? else { return Ok(Vec::new()) };
        Ok(self
            .ids_page(&raw)?
            .into_iter()
            .find(|(k, _)| k == folded.as_bytes())
            .map(|(_, v)| v)
            .unwrap_or_default())
    }

    /// Bucket di un trigramma; `None` se il trigramma non compare in nessun file.
    pub fn trigram(&mut self, tri: u32) -> Result<Option<Vec<u32>>, SpxError> {
        let key = tri_key(tri);
        let Some(raw) = self.page_for(SEC_TRIGRAMS, &key)? else { return Ok(None) };
        Ok(self.tri_page(&raw)?.into_iter().find(|(k, _)| k[..] == key).map(|(_, v)| v))
    }

    /// Riga 0-based del primo `#[cfg(test)]` del file `file`, se registrata.
    pub fn cfg_test_line(&mut self, file: FileId) -> Result<Option<u32>, SpxError> {
        let key = file.to_be_bytes();
        let Some(raw) = self.page_for(SEC_CFG_TESTS, &key)? else { return Ok(None) };
        Ok(self.cfg_tests_page(&raw)?.into_iter().find(|(k, _)| k.as_slice() == key).map(|(_, line)| line))
    }

    /// Tutte le righe di `#[cfg(test)]` registrate, ordinate per `FileId`.
    pub fn cfg_tests(&mut self) -> Result<Vec<(FileId, u32)>, SpxError> {
        let mut out = Vec::new();
        for i in 0..self.sparse[SEC_CFG_TESTS].len() {
            let raw = self.read_page(SEC_CFG_TESTS, i)?;
            for (k, line) in self.cfg_tests_page(&raw)? {
                out.push((u32::from_be_bytes([k[0], k[1], k[2], k[3]]), line));
            }
        }
        Ok(out)
    }

    /// Tutto il contenuto (per la compattazione base + overlay, in background).
    pub fn read_all(&mut self) -> Result<SpxData, SpxError> {
        let mut data = SpxData { root: self.root.clone(), files: self.files.to_vec(), ..Default::default() };
        for i in 0..self.sparse[SEC_DEFS].len() {
            let raw = self.read_page(SEC_DEFS, i)?;
            for (k, v) in self.defs_page(&raw)? {
                data.defs.push((utf8(k)?, v));
            }
        }
        for i in 0..self.sparse[SEC_IDS].len() {
            let raw = self.read_page(SEC_IDS, i)?;
            for (k, v) in self.ids_page(&raw)? {
                data.ids.push((utf8(k)?, v));
            }
        }
        for i in 0..self.sparse[SEC_TRIGRAMS].len() {
            let raw = self.read_page(SEC_TRIGRAMS, i)?;
            for (k, v) in self.tri_page(&raw)? {
                let t = (k[0] as u32) << 16 | (k[1] as u32) << 8 | k[2] as u32;
                data.trigrams.push((t, v));
            }
        }
        for i in 0..self.sparse[SEC_CFG_TESTS].len() {
            let raw = self.read_page(SEC_CFG_TESTS, i)?;
            for (k, line) in self.cfg_tests_page(&raw)? {
                data.cfg_tests.push((u32::from_be_bytes([k[0], k[1], k[2], k[3]]), line));
            }
        }
        Ok(data)
    }
}

fn parse_file_table(ft: &[u8], file_count: u32) -> Result<(String, FileList), SpxError> {
    const BAD: SpxError = SpxError::Corrupt("FileTable non valida");
    let mut pos = 0;
    let rl = usize::try_from(get_varint(ft, &mut pos).ok_or(BAD)?).map_err(|_| BAD)?;
    let root = ft.get(pos..pos.checked_add(rl).ok_or(BAD)?).ok_or(BAD)?;
    let root = String::from_utf8(root.to_vec()).map_err(|_| BAD)?;
    pos += rl;
    // Ogni voce occupa almeno 4 byte.
    if (file_count as usize) > ft.len() / 4 {
        return Err(BAD);
    }
    // Il front-coding dimezza circa i percorsi: si parte dal doppio della tabella e alla fine si
    // stringe alla misura giusta.
    let mut files = FileList::with_capacity(file_count as usize, ft.len().saturating_mul(2));
    let (mut key, mut mtime) = (Vec::<u8>::new(), 0i64);
    for _ in 0..file_count {
        front_decode(ft, &mut pos, &mut key).ok_or(BAD)?;
        mtime = mtime.wrapping_add(unzigzag(get_varint(ft, &mut pos).ok_or(BAD)?));
        let size = get_varint(ft, &mut pos).ok_or(BAD)?;
        let lang = lang_from_u8(*ft.get(pos).ok_or(BAD)?);
        pos += 1;
        let path = std::str::from_utf8(&key).map_err(|_| BAD)?;
        files.push(path, mtime, size, lang);
    }
    if pos != ft.len() {
        return Err(BAD);
    }
    files.shrink_to_fit();
    Ok((root, files))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::index::{CTX_CODE, CTX_DEF};
    use crate::entity::text::syntax::Lang;
    use std::io::Cursor;

    struct Lcg(u64);
    impl Lcg {
        fn next(&mut self) -> u64 {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            self.0 >> 33
        }
    }

    fn sample(n_files: usize) -> SpxData {
        let mut rng = Lcg(42);
        let mut files = Vec::new();
        for i in 0..n_files {
            files.push(FileEntry {
                path: format!("src/mod{:03}/sub{:02}/file{:05}.rs", i / 100, (i / 10) % 10, i),
                mtime: 1_700_000_000 + (rng.next() % 100_000) as i64 - 50_000,
                size: rng.next() % 200_000,
                lang: if i % 7 == 0 { Lang::Sql } else { Lang::Rust },
            });
        }
        files.sort_by(|a, b| a.path.cmp(&b.path));
        let nf = n_files as u32;
        let defs = (0..8000)
            .map(|i| {
                let locs = (0..1 + i % 3)
                    .map(|j| DefLoc {
                        file: (rng.next() % nf as u64) as u32,
                        line: (rng.next() % 3000) as u32,
                        col: (rng.next() % 40) as u32,
                        kind: SymbolKind::from_u8((i + j) as u8 % 15),
                    })
                    .collect();
                (format!("def_{i:06}"), locs)
            })
            .collect();
        let ids = (0..30_000)
            .map(|i| {
                let mut f = (rng.next() % 50) as u32;
                let mut posts = Vec::new();
                while f < nf && posts.len() < 1 + i % 40 {
                    posts.push((f, 1 + (rng.next() % 3) as u8));
                    f += 1 + (rng.next() % 300) as u32;
                }
                (format!("ident{i:06}"), posts)
            })
            .collect();
        let nb = n_buckets(nf);
        let trigrams = (0..40_000u32)
            .map(|i| {
                let t = i * 400 + (rng.next() % 300) as u32;
                let dense = i % 50 == 0;
                let mut b: Vec<u32> = (0..nb).filter(|_| dense && !rng.next().is_multiple_of(3) || rng.next().is_multiple_of(200)).collect();
                if b.is_empty() {
                    b.push((rng.next() % nb as u64) as u32);
                }
                (t, b)
            })
            .collect();
        let mut cfg_tests: Vec<(FileId, u32)> = (0..nf)
            .filter(|i| i % 11 == 0)
            .map(|i| (i, (i * 7) % 4000))
            .collect();
        cfg_tests.sort_unstable();
        SpxData { root: "C:/work/progetto".into(), files, defs, ids, trigrams, cfg_tests }
    }

    fn to_bytes(d: &SpxData) -> Vec<u8> {
        let mut v = Vec::new();
        write(d, &mut v).unwrap();
        v
    }

    #[test]
    fn roundtrip_and_queries() {
        let d = sample(5000);
        let bytes = to_bytes(&d);
        verify(&bytes).unwrap();
        let mut r = SpxReader::open(Cursor::new(bytes)).unwrap();
        assert_eq!(r.root(), d.root);
        assert!(r.files().same_as(&d.files));
        for (s, pages) in r.sparse.iter().enumerate() {
            assert!(!pages.is_empty(), "sezione {s} non vuota");
            if s != SEC_CFG_TESTS {
                assert!(pages.len() > 1, "sezione {s} con più pagine");
            }
        }
        assert_eq!(r.read_all().unwrap(), d);

        // Query su chiavi presenti (a campione e ai bordi delle pagine).
        for (name, locs) in d.defs.iter().step_by(97) {
            assert_eq!(&r.defs(name).unwrap(), locs);
        }
        for (name, posts) in d.ids.iter().step_by(131) {
            assert_eq!(&r.ids(name).unwrap(), posts);
        }
        for (t, b) in d.trigrams.iter().step_by(211) {
            assert_eq!(r.trigram(*t).unwrap().as_ref(), Some(b));
        }
        let n = d.files.len() as u32;
        for (file, line) in &d.cfg_tests {
            assert_eq!(r.cfg_test_line(*file).unwrap(), Some(*line));
        }
        let missing = (0..n).find(|f| !d.cfg_tests.iter().any(|(x, _)| x == f)).unwrap();
        assert_eq!(r.cfg_test_line(missing).unwrap(), None);
        assert_eq!(r.cfg_test_line(n).unwrap(), None);
        assert_eq!(r.cfg_tests().unwrap(), d.cfg_tests);
        for i in 0..r.sparse[SEC_IDS].len() {
            let key = String::from_utf8(r.sparse[SEC_IDS][i].key.clone()).unwrap();
            let expected = &d.ids.iter().find(|(k, _)| *k == key).unwrap().1;
            assert_eq!(&r.ids(&key).unwrap(), expected, "prima chiave della pagina {i}");
            if i > 0 {
                // Ultima chiave della pagina precedente.
                let pos = d.ids.iter().position(|(k, _)| *k == key).unwrap();
                let (pk, pv) = &d.ids[pos - 1];
                assert_eq!(&r.ids(pk).unwrap(), pv, "ultima chiave prima della pagina {i}");
            }
        }
        let (last_t, last_b) = d.trigrams.last().unwrap();
        assert_eq!(r.trigram(*last_t).unwrap().as_ref(), Some(last_b));
        let (first_t, first_b) = &d.trigrams[0];
        assert_eq!(r.trigram(*first_t).unwrap().as_ref(), Some(first_b));

        // Chiavi assenti: prima della prima, in mezzo, dopo l'ultima.
        assert!(r.defs("").unwrap().is_empty());
        assert!(r.defs("aaa").unwrap().is_empty());
        assert!(r.defs("def_000001x").unwrap().is_empty());
        assert!(r.defs("zzz").unwrap().is_empty());
        assert!(r.ids("ident").unwrap().is_empty());
        assert!(r.ids("ident000001 ").unwrap().is_empty());
        assert!(r.ids("zzz").unwrap().is_empty());
        assert_eq!(r.trigram(0).unwrap(), if first_t == &0 { Some(first_b.clone()) } else { None });
        assert_eq!(r.trigram(first_t + 1000).unwrap().is_some(), d.trigrams.iter().any(|(t, _)| *t == first_t + 1000));
        assert_eq!(r.trigram(0xff_ffff).unwrap(), None);
    }

    #[test]
    fn empty_index_roundtrip() {
        let d = SpxData { root: String::new(), ..Default::default() };
        let bytes = to_bytes(&d);
        verify(&bytes).unwrap();
        let mut r = SpxReader::open(Cursor::new(bytes)).unwrap();
        assert!(r.files().is_empty());
        assert!(r.defs("x").unwrap().is_empty());
        assert!(r.ids("x").unwrap().is_empty());
        assert_eq!(r.trigram(0x616263).unwrap(), None);
        assert_eq!(r.read_all().unwrap(), d);
    }

    #[test]
    fn small_roundtrip_with_ctx_bits() {
        let d = SpxData {
            root: "r".into(),
            files: vec![
                FileEntry { path: "a.rs".into(), mtime: -5, size: 0, lang: Lang::Rust },
                FileEntry { path: "b/c.sql".into(), mtime: i64::MAX / 2, size: u64::MAX, lang: Lang::Sql },
            ],
            defs: vec![("foo".into(), vec![DefLoc { file: 1, line: 0, col: 0, kind: SymbolKind::Sql }])],
            ids: vec![("foo".into(), vec![(0, CTX_CODE), (1, CTX_DEF | CTX_CODE)])],
            trigrams: vec![(0x666f6f, vec![0])],
            cfg_tests: vec![(0, 12)],
        };
        let mut r = SpxReader::open(Cursor::new(to_bytes(&d))).unwrap();
        assert_eq!(r.read_all().unwrap(), d);
        assert_eq!(r.ids("foo").unwrap(), vec![(0, CTX_CODE), (1, 3)]);
        assert_eq!(r.cfg_test_line(0).unwrap(), Some(12));
        assert_eq!(r.cfg_test_line(1).unwrap(), None);
    }

    #[test]
    fn corruption_is_detected() {
        let d = sample(600);
        let bytes = to_bytes(&d);
        verify(&bytes).unwrap();
        for at in [40, bytes.len() / 2, bytes.len() - 40, bytes.len() - 1, 9] {
            let mut bad = bytes.clone();
            bad[at] ^= 0x55;
            assert!(matches!(verify(&bad), Err(SpxError::Corrupt(_))), "byte {at}");
        }
        assert!(matches!(verify(&bytes[..10]), Err(SpxError::Corrupt(_))));

        let mut bad = bytes.clone();
        bad[0] = b'X';
        assert!(matches!(verify(&bad), Err(SpxError::BadMagic)));
        assert!(matches!(SpxReader::open(Cursor::new(bad)), Err(SpxError::BadMagic)));

        let mut bad = bytes.clone();
        bad[4..6].copy_from_slice(&(FORMAT_VERSION + 1).to_le_bytes());
        match SpxReader::open(Cursor::new(bad)) {
            Err(SpxError::Version(v)) => assert_eq!(v, FORMAT_VERSION + 1),
            other => panic!("atteso Version, trovato {:?}", other.err()),
        }
        // File troncato: mai panic.
        for cut in [0, 3, 20, 100, bytes.len() / 2, bytes.len() - 1] {
            assert!(SpxReader::open(Cursor::new(bytes[..cut].to_vec())).is_err(), "taglio a {cut}");
        }
    }

    #[test]
    fn garbage_never_panics() {
        let d = sample(300);
        let bytes = to_bytes(&d);
        let mut rng = Lcg(7);
        for _ in 0..300 {
            let mut bad = bytes.clone();
            for _ in 0..3 {
                let at = (rng.next() as usize) % bad.len();
                bad[at] = rng.next() as u8;
            }
            if let Ok(mut r) = SpxReader::open(Cursor::new(bad)) {
                let _ = r.read_all();
                let _ = r.defs("def_000010");
                let _ = r.ids("ident000010");
                let _ = r.trigram(400);
            }
        }
    }

    #[test]
    fn compression_ratio() {
        let d = sample(5000);
        let bytes = to_bytes(&d);
        let naive: usize = d.files.iter().map(|f| f.path.len() + 17).sum::<usize>()
            + d.defs.iter().map(|(n, l)| n.len() + l.len() * 13).sum::<usize>()
            + d.ids.iter().map(|(n, p)| n.len() + p.len() * 5).sum::<usize>()
            + d.trigrams.iter().map(|(_, b)| 3 + b.len() * 4).sum::<usize>();
        println!(
            "spx: {} byte su disco contro ~{} byte in forma ingenua ({:.1}x), pagine: defs {}, ids {}, trigrammi {}",
            bytes.len(),
            naive,
            naive as f64 / bytes.len() as f64,
            SpxReader::open(Cursor::new(bytes.clone())).unwrap().sparse[0].len(),
            SpxReader::open(Cursor::new(bytes.clone())).unwrap().sparse[1].len(),
            SpxReader::open(Cursor::new(bytes.clone())).unwrap().sparse[2].len(),
        );
        assert!(bytes.len() < naive);
    }
}
