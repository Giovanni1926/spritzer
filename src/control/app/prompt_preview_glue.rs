//! Finestra del prompt: apertura del file citato e anteprima del codice nella scheda (#197). Il
//! file si legge solo quando la scheda lo chiede, con un limite di dimensione, e le righe estratte
//! si tengono finché il file non cambia. I segreti noti si oscurano alla consegna (#154).

use super::App;
use crate::entity::prompt::preview::{self, CodeLines, CodeSpot, MAX_BYTES};
use crate::entity::text::encoding::{self, Encoding};
use crate::entity::text::syntax::Lang;
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Anteprime tenute al massimo.
const MAX_CACHED: usize = 64;

/// Data e dimensione del file: con le stesse si riusano le righe già estratte.
type Stamp = (Option<SystemTime>, u64);

#[derive(Default)]
pub(super) struct PreviewCache {
    entries: HashMap<(PathBuf, Option<u32>), (Stamp, Option<CodeLines>)>,
}

impl PreviewCache {
    /// Righe di `path` attorno a `line`; `None` se il file manca, è binario, vuoto o troppo grande.
    fn lines(&mut self, path: &Path, line: Option<u32>) -> Option<CodeLines> {
        let meta = std::fs::metadata(path).ok().filter(|m| m.is_file())?;
        let stamp = (meta.modified().ok(), meta.len());
        let key = (path.to_path_buf(), line);
        if let Some((s, lines)) = self.entries.get(&key)
            && *s == stamp
        {
            return lines.clone();
        }
        let lines = read_text(path).and_then(|t| preview::extract(Lang::from_path(path), &t, line));
        if self.entries.len() >= MAX_CACHED {
            self.entries.clear();
        }
        self.entries.insert(key, (stamp, lines.clone()));
        lines
    }
}

/// Testo di un file entro [`MAX_BYTES`]; `None` se manca, è binario o più grande.
pub(super) fn read_text(path: &Path) -> Option<String> {
    let mut bytes = Vec::new();
    let file = std::fs::File::open(path).ok()?;
    file.take(MAX_BYTES + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > MAX_BYTES {
        return None;
    }
    encoding::decode_with(&bytes, Encoding::Utf8, None).ok().map(|(text, _)| text)
}

fn full_path(root: &Path, spot: &CodeSpot) -> PathBuf {
    root.join(spot.path.replace('/', std::path::MAIN_SEPARATOR_STR))
}

/// Riga e byte da passare a `Explorer::open_at`; il nome si cerca nel file com'è ora.
fn open_position(path: &Path, spot: &CodeSpot) -> (usize, usize, usize) {
    let Some(line) = spot.line.map(|l| l as usize) else { return (0, 0, 0) };
    let text = read_text(path);
    let (start, end) = match text.as_deref().and_then(|t| t.lines().nth(line)) {
        Some(l) => preview::selection(l, spot.col, &spot.name),
        None => (spot.col as usize, spot.col as usize + spot.name.len()),
    };
    (line, start, end)
}

impl App {
    /// La scheda aperta aspetta un'anteprima: la legge e gliela consegna.
    pub(super) fn prompt_card_previews(&mut self) {
        let Some(spot) = self.explorer.take_prompt_preview_request() else { return };
        let path = full_path(Path::new(self.prompt.refs.root()), &spot);
        let mut lines = self.prompt.previews.lines(&path, spot.line);
        if let Some(l) = &mut lines {
            let secrets = self.prompt_known_secrets();
            l.mask(&|s| secrets.obscure(s).text);
        }
        self.explorer.set_prompt_preview(&spot, lines);
        self.invalidate();
        self.dock_invalidate();
    }

    /// Click sul nome del file nella scheda: lo apre alla riga giusta con il nome selezionato. La
    /// finestra del prompt resta nella sua tab.
    pub(super) fn prompt_open_spot(&mut self, spot: &CodeSpot) {
        let path = full_path(Path::new(self.prompt.refs.root()), spot);
        if !path.is_file() {
            return;
        }
        if !self.explorer.visible {
            self.toggle_explorer();
        }
        let (line, start, end) = open_position(&path, spot);
        self.explorer.open_at(&path, line, start, end);
        self.relayout();
        self.invalidate();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str, bytes: &[u8]) -> PathBuf {
        let path = std::env::temp_dir().join(format!("spritzer-anteprima-{}-{name}", std::process::id()));
        std::fs::write(&path, bytes).unwrap();
        path
    }

    fn spot(line: Option<u32>, col: u32, name: &str) -> CodeSpot {
        CodeSpot { path: "a.rs".into(), line, col, name: name.into() }
    }

    #[test]
    fn missing_binary_empty_and_huge_files_have_no_preview() {
        let mut cache = PreviewCache::default();
        assert!(cache.lines(Path::new("non-esiste.rs"), Some(0)).is_none());
        for (name, bytes) in [("bin", vec![1u8, 0, 2]), ("vuoto", Vec::new()), ("grande", vec![b'a'; MAX_BYTES as usize + 1])] {
            let p = temp(name, &bytes);
            assert!(cache.lines(&p, Some(0)).is_none(), "{name}");
            let _ = std::fs::remove_file(p);
        }
    }

    #[test]
    fn cached_lines_follow_the_file() {
        let mut cache = PreviewCache::default();
        let p = temp("cambia.rs", b"uno\ndue\n");
        assert_eq!(cache.lines(&p, Some(1)).unwrap().lines, ["uno", "due"]);
        std::fs::write(&p, "uno\ndue\ntre\n").unwrap();
        assert_eq!(cache.lines(&p, Some(1)).unwrap().lines, ["uno", "due", "tre"]);
        let _ = std::fs::remove_file(p);
    }

    #[test]
    fn position_given_to_open_at() {
        let p = temp("apri.rs", b"// x\npub fn parse_status() {}\n");
        assert_eq!(open_position(&p, &spot(Some(1), 7, "parse_status")), (1, 7, 19));
        // Colonna vecchia: il nome si ritrova nella riga.
        assert_eq!(open_position(&p, &spot(Some(1), 3, "parse_status")), (1, 7, 19));
        assert_eq!(open_position(&p, &spot(None, 0, "apri.rs")), (0, 0, 0));
        assert_eq!(open_position(&p, &spot(Some(40), 2, "ab")), (40, 2, 4));
        let _ = std::fs::remove_file(p);
    }

    #[test]
    fn relative_and_absolute_spots() {
        let root = Path::new("ws");
        assert_eq!(full_path(root, &spot(None, 0, "")), root.join("a.rs"));
    }
}
