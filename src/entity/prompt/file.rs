//! File `.prompt.md` del workspace: un prompt lungo salvato come Markdown, con il solo testo
//! «Prima» (il «Dopo» e le note si rigenerano all'apertura e non finiscono mai sul disco).
//!
//! Il formato è Markdown con il nome che finisce in `.prompt.md` (maiuscole indifferenti). Il
//! contenuto è il testo del prompt senza intestazioni né metadati di Spritzer: quello che si
//! legge nel file è quello che si modifica nel «Prima».
//!
//! Roundtrip esatto: [`PromptFile::parse`] e [`PromptFile::serialize`] conservano alla lettera il
//! testo letto, compresi fine riga (LF, CRLF, CR e anche misti), BOM UTF-8 e ogni carattere
//! Unicode. Se il testo viene modificato con [`PromptFile::set_text`], il salvataggio usa lo stile
//! di fine riga e il BOM del file originale (LF per un file nuovo).

use std::path::{Path, PathBuf};

/// Suffisso che riconosce un prompt come file del workspace.
pub const SUFFIX: &str = ".prompt.md";
/// Nome proposto per un prompt nuovo senza file.
pub const DEFAULT_NAME: &str = "prompt.prompt.md";

/// Stile di fine riga prevalente di un file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Eol {
    Lf,
    Crlf,
    Cr,
}

impl Eol {
    pub fn as_str(self) -> &'static str {
        match self {
            Eol::Lf => "\n",
            Eol::Crlf => "\r\n",
            Eol::Cr => "\r",
        }
    }
}

/// Un file `.prompt.md`: il testo «Prima» in forma canonica (righe separate da LF, senza BOM) più
/// lo stile originale per riscriverlo identico.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PromptFile {
    text: String,
    eol: Eol,
    bom: bool,
    /// Testo esatto letto dal disco (o `None` per un prompt creato da zero): permette il
    /// roundtrip byte per byte anche con fine riga misti.
    original: Option<String>,
}

impl Default for PromptFile {
    fn default() -> Self {
        PromptFile::empty()
    }
}

impl PromptFile {
    /// Prompt vuoto: il file non esiste ancora, si salva con fine riga LF e senza BOM.
    pub fn empty() -> PromptFile {
        PromptFile { text: String::new(), eol: Eol::Lf, bom: false, original: None }
    }

    /// Legge un contenuto `.prompt.md` già decodificato in testo. Non fallisce mai.
    pub fn parse(raw: &str) -> PromptFile {
        let (bom, body) = match raw.strip_prefix('\u{feff}') {
            Some(rest) => (true, rest),
            None => (false, raw),
        };
        PromptFile {
            text: to_lf(body),
            eol: detect_eol(body),
            bom,
            original: Some(raw.to_string()),
        }
    }

    /// Testo «Prima» canonico (fine riga LF, senza BOM).
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Sostituisce il testo «Prima»: eventuali CRLF o CR diventano LF; fine riga e BOM originali
    /// restano quelli del file su disco.
    pub fn set_text(&mut self, text: &str) {
        self.text = to_lf(text);
    }

    pub fn eol(&self) -> Eol {
        self.eol
    }

    pub fn has_bom(&self) -> bool {
        self.bom
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// Contenuto esatto da scrivere nel file: identico all'originale finché il testo non cambia,
    /// altrimenti con lo stile di fine riga e il BOM originali.
    pub fn serialize(&self) -> String {
        if let Some(orig) = &self.original {
            let (bom, body) = match orig.strip_prefix('\u{feff}') {
                Some(rest) => (true, rest),
                None => (false, orig.as_str()),
            };
            if bom == self.bom && to_lf(body) == self.text {
                return orig.clone();
            }
        }
        let mut out = String::with_capacity(self.text.len() + usize::from(self.bom) * 3);
        if self.bom {
            out.push('\u{feff}');
        }
        out.push_str(&self.text.replace('\n', self.eol.as_str()));
        out
    }

    /// Byte UTF-8 esatti da scrivere su disco.
    pub fn bytes(&self) -> Vec<u8> {
        self.serialize().into_bytes()
    }

    /// Legge il file. Un file mancante è un errore: per aprire una finestra vuota quando il
    /// percorso non esiste ancora si usa [`PromptFile::read_or_empty`].
    pub fn read(path: &Path) -> Result<PromptFile, String> {
        let bytes = std::fs::read(path)
            .map_err(|e| format!("Impossibile leggere il file {}:\n{e}", path.display()))?;
        let raw = String::from_utf8(bytes)
            .map_err(|_| format!("Il file {} non è UTF-8 valido.", path.display()))?;
        Ok(PromptFile::parse(&raw))
    }

    /// Come [`PromptFile::read`], ma un file mancante dà un prompt vuoto (da salvare con il primo
    /// salvataggio).
    pub fn read_or_empty(path: &Path) -> Result<PromptFile, String> {
        match std::fs::read(path) {
            Ok(bytes) => {
                let raw = String::from_utf8(bytes)
                    .map_err(|_| format!("Il file {} non è UTF-8 valido.", path.display()))?;
                Ok(PromptFile::parse(&raw))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(PromptFile::empty()),
            Err(e) => Err(format!("Impossibile leggere il file {}:\n{e}", path.display())),
        }
    }

    /// Scrive atomicamente il contenuto esatto nel file (UTF-8, con lo stile e il BOM originali).
    /// Se il percorso non esiste ancora lo crea.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        write_atomic(path, &self.bytes())
    }

    /// Sostituisce il testo e salva subito.
    pub fn save_text(&mut self, path: &Path, text: &str) -> Result<(), String> {
        self.set_text(text);
        self.save(path)
    }
}

/// Il file è un prompt `.prompt.md`? Suffisso in fondo al nome, maiuscole indifferenti; non basta
/// il solo `.prompt.md` né un file che finisce diversamente (`a.prompt.md.bak`).
pub fn is_prompt_path(path: &Path) -> bool {
    let Some(name) = path.file_name() else { return false };
    let lower = name.to_string_lossy().to_lowercase();
    lower.ends_with(SUFFIX) && lower.len() > SUFFIX.len()
}

/// Percorso con il suffisso `.prompt.md` (lo aggiunge se manca, senza toccarlo se c'è già).
pub fn with_suffix(path: &Path) -> PathBuf {
    if is_prompt_path(path) {
        return path.to_path_buf();
    }
    let mut s = path.as_os_str().to_os_string();
    s.push(SUFFIX);
    PathBuf::from(s)
}

fn to_lf(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

fn detect_eol(text: &str) -> Eol {
    let b = text.as_bytes();
    let (mut crlf, mut lf, mut cr) = (0usize, 0usize, 0usize);
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\r' && i + 1 < b.len() && b[i + 1] == b'\n' {
            crlf += 1;
            i += 2;
            continue;
        }
        match b[i] {
            b'\r' => cr += 1,
            b'\n' => lf += 1,
            _ => {}
        }
        i += 1;
    }
    if crlf == 0 && lf == 0 && cr == 0 {
        return Eol::Lf;
    }
    if crlf >= lf && crlf >= cr {
        Eol::Crlf
    } else if lf >= cr {
        Eol::Lf
    } else {
        Eol::Cr
    }
}

/// Scrittura atomica: temporaneo nella stessa cartella + rename, come l'editor dei file.
fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let tmp = path.with_file_name(format!(".{name}.spritzer-prompt-tmp"));
    std::fs::write(&tmp, bytes).map_err(|e| format!("Salvataggio non riuscito:\n{e}"))?;
    if let Err(e) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("Salvataggio non riuscito:\n{e}"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT: AtomicU64 = AtomicU64::new(0);

    fn temp_dir(tag: &str) -> PathBuf {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "spritzer-prompt-file-{}-{}-{}",
            std::process::id(),
            n,
            tag
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn riconosce_il_suffisso_prompt_md() {
        assert!(is_prompt_path(Path::new("prompt.prompt.md")));
        assert!(is_prompt_path(Path::new(r"C:\Work\mio prompt.PROMPT.MD")));
        assert!(is_prompt_path(Path::new("spazi è unicode/prompt.prompt.md")));
        assert!(!is_prompt_path(Path::new("README.md")));
        assert!(!is_prompt_path(Path::new("prompt.md")));
        assert!(!is_prompt_path(Path::new(".prompt.md")));
        assert!(!is_prompt_path(Path::new("prompt.prompt.md.bak")));
        assert!(!is_prompt_path(Path::new("prompt.prompt.markdown")));
        assert!(!is_prompt_path(Path::new("")));
        assert!(is_prompt_path(Path::new("cartella.prompt.md")));
    }

    #[test]
    fn aggiunge_il_suffisso_senza_duplicarlo() {
        assert_eq!(with_suffix(Path::new(r"C:\w\a")), PathBuf::from(r"C:\w\a.prompt.md"));
        assert_eq!(with_suffix(Path::new(r"C:\w\a.md")), PathBuf::from(r"C:\w\a.md.prompt.md"));
        assert_eq!(with_suffix(Path::new(r"C:\w\a.prompt.md")), PathBuf::from(r"C:\w\a.prompt.md"));
        assert_eq!(with_suffix(Path::new(r"C:\w\a.PROMPT.MD")), PathBuf::from(r"C:\w\a.PROMPT.MD"));
    }

    #[test]
    fn roundtrip_esatto_fine_riga_unicode_e_bom() {
        let casi = [
            "",
            "solo testo senza fine riga 😀",
            "riga uno\nriga due\n",
            "riga uno\r\nriga due\r\n",
            "riga uno\rriga due\r",
            "misto\r\nuno\ndue\rfine\n",
            "\u{feff}# Prompt\nCittà è bello\n",
            "\u{feff}senza a capo",
            "\n\n fine righe vuote \n\n",
            "日本語 e Ελληνικά e emoji 🚀👩‍💻",
        ];
        for raw in casi {
            let f = PromptFile::parse(raw);
            assert_eq!(f.serialize(), raw, "roundtrip di {raw:?}");
            assert_eq!(f.bytes(), raw.as_bytes());
            assert_eq!(f.text().contains('\r'), false, "testo canonico LF per {raw:?}");
            assert_eq!(f.text().starts_with('\u{feff}'), false);
        }
    }

    #[test]
    fn riconosce_fine_riga_e_bom() {
        assert_eq!(PromptFile::parse("a\nb").eol(), Eol::Lf);
        assert_eq!(PromptFile::parse("a\r\nb").eol(), Eol::Crlf);
        assert_eq!(PromptFile::parse("a\rb").eol(), Eol::Cr);
        assert_eq!(PromptFile::parse("nessun a capo").eol(), Eol::Lf);
        assert_eq!(PromptFile::parse("a\r\nb\r\nc\n").eol(), Eol::Crlf);
        assert!(PromptFile::parse("\u{feff}ciao").has_bom());
        assert!(!PromptFile::parse("ciao").has_bom());
    }

    #[test]
    fn testo_canonico_e_modifica_conservano_lo_stile() {
        let mut f = PromptFile::parse("\u{feff}prima\r\nseconda\r\n");
        assert_eq!(f.text(), "prima\nseconda\n");
        f.set_text("nuova prima\r\nnuova seconda");
        assert_eq!(f.text(), "nuova prima\nnuova seconda");
        assert_eq!(f.serialize(), "\u{feff}nuova prima\r\nnuova seconda");
        // Tornare al testo originale restituisce il file letto alla lettera (anche se misto).
        let raw = "uno\r\ndue\ntre";
        let mut m = PromptFile::parse(raw);
        m.set_text("altro");
        assert_eq!(m.serialize(), "altro");
        m.set_text("uno\r\ndue\r\ntre");
        assert_eq!(m.serialize(), raw);
    }

    #[test]
    fn file_nuovo_parte_vuoto_e_salva_in_lf() {
        let dir = temp_dir("nuovo");
        let p = dir.join("mio prompt.prompt.md");
        let mut f = PromptFile::read_or_empty(&p).unwrap();
        assert!(f.is_empty());
        assert_eq!(f.text(), "");
        assert_eq!(f.eol(), Eol::Lf);
        assert!(!p.exists());
        f.save_text(&p, "Prima riga\nseconda con è e 😀").unwrap();
        let raw = std::fs::read_to_string(&p).unwrap();
        assert_eq!(raw, "Prima riga\nseconda con è e 😀");
        let g = PromptFile::read(&p).unwrap();
        assert_eq!(g.text(), raw);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn salva_e_riapre_identico_con_percorso_con_spazi_e_unicode() {
        let dir = temp_dir("spazi");
        let sub = dir.join("cartella con spazi e àèì");
        std::fs::create_dir_all(&sub).unwrap();
        let p = sub.join("il mio prompt.prompt.md");
        let raw = "\u{feff}# Tìtolo\r\n\r\nTesto con accénti e 🚀\r\nfine senza a capo";
        let mut f = PromptFile::parse(raw);
        f.save(&p).unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), raw.as_bytes());
        let g = PromptFile::read(&p).unwrap();
        assert_eq!(g, f);
        assert_eq!(g.serialize(), raw);
        // Modifica e risalvataggio: preserva CRLF e BOM.
        f.set_text("nuovo\n\ntesto è 😀\n");
        f.save(&p).unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "\u{feff}nuovo\r\n\r\ntesto è 😀\r\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn file_mancante_errore_o_vuoto() {
        let dir = temp_dir("mancante");
        let p = dir.join("non c'è.prompt.md");
        assert!(PromptFile::read(&p).is_err());
        assert_eq!(PromptFile::read_or_empty(&p).unwrap(), PromptFile::empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn file_non_utf8_e_errore() {
        let dir = temp_dir("binario");
        let p = dir.join("strano.prompt.md");
        std::fs::write(&p, [0xFF, 0xFE, 0x00, 0x80]).unwrap();
        assert!(PromptFile::read(&p).is_err());
        assert!(PromptFile::read_or_empty(&p).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn salvataggio_senza_cartella_e_errore() {
        let dir = temp_dir("padre-mancante");
        let p = dir.join("non_esiste").join("x.prompt.md");
        let f = PromptFile::empty();
        assert!(f.save(&p).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
