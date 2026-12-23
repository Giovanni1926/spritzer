//! Console momentanee del menu «Strumenti»: richieste REST/SOAP e fogli SQL che vivono solo in
//! memoria (nessun file sul disco) finché l'utente non sceglie di salvarli. Qui solo le regole
//! pure: numerazione, titolo, percorso «virtuale» (cartella del workspace + nome che non esiste
//! sul disco, così variabili e ambienti si risolvono come per un file della cartella), nome
//! proposto per il salvataggio e decisioni di salvataggio/chiusura.

use std::path::{Path, PathBuf};

/// Nome della finestra del prompt nell'app, uguale in tutte le lingue.
pub const PROMPT_CLEANER: &str = "Prompt Cleaner (SmallMonk)";

/// Tipo di console.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ConsoleKind {
    Rest,
    Soap,
    Sql,
    /// Finestra del prompt: console momentanea con «Prima» e «Dopo» (#137).
    Prompt,
}

impl ConsoleKind {
    /// Etichetta nel titolo («Console REST 1»).
    pub fn label(self) -> &'static str {
        match self {
            ConsoleKind::Rest => "REST",
            ConsoleKind::Soap => "SOAP",
            ConsoleKind::Sql => "SQL",
            ConsoleKind::Prompt => "Prompt",
        }
    }

    /// Estensione del file creato salvando (senza punto).
    pub fn ext(self) -> &'static str {
        match self {
            ConsoleKind::Rest | ConsoleKind::Soap => "http",
            ConsoleKind::Sql => "sql",
            ConsoleKind::Prompt => "txt",
        }
    }

    fn slug(self) -> &'static str {
        match self {
            ConsoleKind::Rest => "rest",
            ConsoleKind::Soap => "soap",
            ConsoleKind::Sql => "sql",
            ConsoleKind::Prompt => "prompt",
        }
    }

    fn index(self) -> usize {
        match self {
            ConsoleKind::Rest => 0,
            ConsoleKind::Soap => 1,
            ConsoleKind::Sql => 2,
            ConsoleKind::Prompt => 3,
        }
    }
}

/// Identità di una console: tipo e numero progressivo (per tipo, dall'avvio dell'app).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Console {
    pub kind: ConsoleKind,
    pub n: u32,
}

impl Console {
    /// Titolo mostrato: «Console REST 1», tranne la finestra del prompt che ha il suo nome.
    pub fn title(&self) -> String {
        if self.kind == ConsoleKind::Prompt {
            return PROMPT_CLEANER.to_string();
        }
        format!("Console {} {}", self.kind.label(), self.n)
    }

    /// Nome del file proposto nel «Salva con nome»: `console-rest-1.http`.
    pub fn suggested_name(&self) -> String {
        format!("console-{}-{}.{}", self.kind.slug(), self.n, self.kind.ext())
    }

    /// Percorso virtuale nella cartella `dir`: non esiste sul disco (il nome contiene `?`, vietato
    /// nei nomi di file di Windows), ma la cartella madre è quella del workspace, da cui si
    /// cercano ambienti (`http-client.env.json`) e file relativi. L'estensione dà il linguaggio.
    pub fn virtual_path(&self, dir: &Path) -> PathBuf {
        dir.join(format!("console-{}-{}?.{}", self.kind.slug(), self.n, self.kind.ext()))
    }

    /// Percorso del file scelto nel «Salva con nome», con l'estensione giusta se manca (per le
    /// richieste vale anche `.rest`).
    pub fn save_target(&self, chosen: &Path) -> PathBuf {
        let ext = chosen.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        let ok = match self.kind {
            ConsoleKind::Rest | ConsoleKind::Soap => ext == "http" || ext == "rest",
            ConsoleKind::Sql => ext == "sql",
            ConsoleKind::Prompt => ext == "txt",
        };
        if ok {
            return chosen.to_path_buf();
        }
        let mut s = chosen.as_os_str().to_os_string();
        s.push(".");
        s.push(self.kind.ext());
        PathBuf::from(s)
    }
}

/// Numerazione delle console: ogni tipo conta da 1, i numeri non si riusano.
#[derive(Clone, Debug, Default)]
pub struct Numbering {
    last: [u32; 4],
}

impl Numbering {
    pub fn next(&mut self, kind: ConsoleKind) -> Console {
        let n = &mut self.last[kind.index()];
        *n += 1;
        Console { kind, n: *n }
    }
}

/// Scelta nel popup di chiusura di una console modificata.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseChoice {
    /// «Salva come file…»: si chiude solo se il salvataggio va a buon fine.
    SaveAsFile,
    /// «Scarta»: si chiude perdendo il testo.
    Discard,
    /// «Annulla» (o Esc): la console resta aperta.
    Cancel,
}

impl CloseChoice {
    /// Indice del pulsante scelto (Salva come file / Scarta / Annulla; `None` = Esc).
    pub fn from_button(i: Option<usize>) -> CloseChoice {
        match i {
            Some(0) => CloseChoice::SaveAsFile,
            Some(1) => CloseChoice::Discard,
            _ => CloseChoice::Cancel,
        }
    }
}

/// Decide la chiusura di una console: senza modifiche si chiude senza chiedere (`ask` non viene
/// chiamato), altrimenti decide la risposta dell'utente.
pub fn close_choice(modified: bool, ask: impl FnOnce() -> CloseChoice) -> CloseChoice {
    if modified { ask() } else { CloseChoice::Discard }
}

/// «Salva» su una console: il popup chiede «Salva come file…» (pulsante 0) o «Lascia
/// momentanea» (pulsante 1, o Esc). True = aprire il «Salva con nome».
pub fn save_wanted(button: Option<usize>) -> bool {
    button == Some(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numeri_per_tipo_e_titoli() {
        let mut n = Numbering::default();
        let a = n.next(ConsoleKind::Rest);
        let b = n.next(ConsoleKind::Sql);
        let c = n.next(ConsoleKind::Rest);
        let d = n.next(ConsoleKind::Soap);
        let e = n.next(ConsoleKind::Prompt);
        assert_eq!(a.title(), "Console REST 1");
        assert_eq!(b.title(), "Console SQL 1");
        assert_eq!(c.title(), "Console REST 2");
        assert_eq!(d.title(), "Console SOAP 1");
        assert_eq!(c.suggested_name(), "console-rest-2.http");
        assert_eq!(b.suggested_name(), "console-sql-1.sql");
        assert_eq!(d.suggested_name(), "console-soap-1.http");
        assert_eq!(e.title(), PROMPT_CLEANER);
        assert_eq!(e.suggested_name(), "console-prompt-1.txt");
        assert_eq!(e.kind.label(), "Prompt");
    }

    #[test]
    fn percorso_virtuale_nella_cartella_del_workspace() {
        let c = Console { kind: ConsoleKind::Sql, n: 3 };
        let p = c.virtual_path(Path::new(r"C:\Work\App"));
        assert_eq!(p.parent(), Some(Path::new(r"C:\Work\App")));
        assert_eq!(p.extension().and_then(|e| e.to_str()), Some("sql"));
        // Non può essere un file vero.
        assert!(p.file_name().unwrap().to_string_lossy().contains('?'));
        assert!(!p.exists());
        let r = Console { kind: ConsoleKind::Rest, n: 1 }.virtual_path(Path::new(r"C:\Work\App"));
        assert_ne!(p, r);
        assert_eq!(r.extension().and_then(|e| e.to_str()), Some("http"));
    }

    #[test]
    fn salvataggio_aggiunge_estensione() {
        let rest = Console { kind: ConsoleKind::Rest, n: 1 };
        let sql = Console { kind: ConsoleKind::Sql, n: 1 };
        assert_eq!(rest.save_target(Path::new(r"C:\a\prova")), PathBuf::from(r"C:\a\prova.http"));
        assert_eq!(rest.save_target(Path::new(r"C:\a\prova.http")), PathBuf::from(r"C:\a\prova.http"));
        assert_eq!(rest.save_target(Path::new(r"C:\a\prova.REST")), PathBuf::from(r"C:\a\prova.REST"));
        assert_eq!(rest.save_target(Path::new(r"C:\a\prova.txt")), PathBuf::from(r"C:\a\prova.txt.http"));
        assert_eq!(sql.save_target(Path::new(r"C:\a\q")), PathBuf::from(r"C:\a\q.sql"));
        assert_eq!(sql.save_target(Path::new(r"C:\a\q.sql")), PathBuf::from(r"C:\a\q.sql"));
    }

    #[test]
    fn chiusura_chiede_solo_se_modificata() {
        let mut asked = false;
        assert_eq!(close_choice(false, || { asked = true; CloseChoice::Cancel }), CloseChoice::Discard);
        assert!(!asked);
        assert_eq!(close_choice(true, || CloseChoice::Cancel), CloseChoice::Cancel);
        assert_eq!(close_choice(true, || CloseChoice::SaveAsFile), CloseChoice::SaveAsFile);
        assert_eq!(CloseChoice::from_button(Some(0)), CloseChoice::SaveAsFile);
        assert_eq!(CloseChoice::from_button(Some(1)), CloseChoice::Discard);
        assert_eq!(CloseChoice::from_button(Some(2)), CloseChoice::Cancel);
        assert_eq!(CloseChoice::from_button(None), CloseChoice::Cancel);
    }

    #[test]
    fn salva_apre_il_dialogo_solo_con_il_primo_pulsante() {
        assert!(save_wanted(Some(0)));
        assert!(!save_wanted(Some(1)));
        assert!(!save_wanted(None));
    }
}
