//! Lettura del file dei vincoli del progetto `.spritzer/constraints.json`, versionato nella
//! cartella del workspace. Le regole stanno in `entity::prompt::constraints`: qui si legge solo
//! il JSON e si danno al controllo dei prompt i file citati, con le loro righe. Senza file il
//! progetto non ha vincoli ([`load`] restituisce `Ok(None)`) e [`notes`] non produce note.

use crate::entity::prompt::constraints::{
    check_prompt, count_code_lines, path_mentions, ConstraintNote, FileFacts, ProjectConstraints,
};
use std::path::{Path, PathBuf};

/// Percorso del file dei vincoli, relativo alla radice del workspace.
pub const RELATIVE_PATH: &str = ".spritzer/constraints.json";

/// Percorso assoluto del file dei vincoli sotto `root`.
pub fn path(root: &Path) -> PathBuf {
    root.join(".spritzer").join("constraints.json")
}

/// Legge i vincoli del workspace con radice `root`.
///
/// `Ok(None)` se il file non esiste (restano i controlli generici); `Err` se non si legge o se
/// il JSON non è valido.
pub fn load(root: &Path) -> Result<Option<ProjectConstraints>, String> {
    load_file(&path(root))
}

/// Come [`load`], da un percorso già risolto.
pub fn load_file(p: &Path) -> Result<Option<ProjectConstraints>, String> {
    let bytes = match std::fs::read(p) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("impossibile leggere {}: {e}", p.display())),
    };
    // Un file salvato da PowerShell può cominciare con il BOM UTF-8.
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&bytes);
    serde_json::from_slice::<ProjectConstraints>(bytes)
        .map(Some)
        .map_err(|e| format!("{} non è un file dei vincoli valido: {e}", p.display()))
}

/// Percorsi del workspace (relativi alla radice, `/`) che le citazioni di `prompt` possono
/// indicare: un percorso con cartella resta com'è, un nome senza cartella (`usage.rs`)
/// corrisponde ai file di `workspace` con quel nome. `workspace` sono i percorsi dei file del
/// workspace, relativi alla radice con `/`.
pub fn mentioned_paths(prompt: &str, workspace: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let push = |p: String, out: &mut Vec<String>| {
        if !p.is_empty() && !out.iter().any(|x| x.eq_ignore_ascii_case(&p)) {
            out.push(p);
        }
    };
    for mention in path_mentions(prompt) {
        if mention.contains('/') {
            push(mention, &mut out);
            continue;
        }
        let mention_lower = mention.to_lowercase();
        let suffix = format!("/{mention_lower}");
        for w in workspace {
            let w = w.replace('\\', "/");
            let w = w.trim_end_matches('/').to_string();
            let w_lower = w.to_lowercase();
            if w_lower == mention_lower || w_lower.ends_with(&suffix) {
                push(w, &mut out);
            }
        }
    }
    out
}

/// Righe di codice del file `p`, contate come le conta il file dei vincoli: se
/// `until_test_module` si ferma al `#[cfg(test)]` di primo livello.
pub fn file_lines(p: &Path, until_test_module: bool) -> Result<usize, String> {
    let text = std::fs::read_to_string(p).map_err(|e| format!("impossibile leggere {}: {e}", p.display()))?;
    Ok(count_code_lines(&text, until_test_module))
}

/// Note dei vincoli del progetto per `prompt`, da mostrare prima dell'invio.
///
/// `root` è la radice del workspace e `workspace` i percorsi dei suoi file (relativi, `/`),
/// come li conosce l'indice: servono a risolvere i nomi di file citati senza cartella e a
/// contare le righe dei file citati. `Ok(None)` se il progetto non ha `.spritzer/constraints.json`
/// (restano i controlli generici); `Err` se il file c'è ma non è valido o non si legge.
pub fn notes(root: &Path, prompt: &str, workspace: &[String]) -> Result<Option<Vec<ConstraintNote>>, String> {
    let Some(c) = load(root)? else { return Ok(None) };
    let until_test_module = c.max_lines.as_ref().is_some_and(|m| m.until_test_module);
    let mut facts: Vec<FileFacts> = Vec::new();
    for rel in mentioned_paths(prompt, workspace) {
        let p = root.join(rel.replace('/', std::path::MAIN_SEPARATOR_STR));
        let Ok(lines) = file_lines(&p, until_test_module) else { continue };
        facts.push(FileFacts { path: rel, lines });
    }
    Ok(Some(check_prompt(&c, prompt, &facts)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("spritzer-test-constraints-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn path_is_under_spritzer_folder() {
        let root = Path::new("C:\\ws\\prog");
        assert_eq!(path(root), PathBuf::from("C:\\ws\\prog").join(".spritzer").join("constraints.json"));
        assert_eq!(RELATIVE_PATH, ".spritzer/constraints.json");
    }

    #[test]
    fn missing_file_is_none() {
        let root = temp_root("missing");
        assert_eq!(load(&root), Ok(None));
        assert_eq!(load_file(&root.join("altro.json")), Ok(None));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn loads_valid_constraints() {
        let root = temp_root("valid");
        let p = path(&root);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(
            &p,
            r#"{
                "max_lines": { "limit": 1500, "until_test_module": true },
                "forbidden_imports": [
                    { "name": "entity -> libreria", "folder": "src/entity", "pattern": "tokio::",
                      "message": "src/entity non può usare tokio" }
                ],
                "budget": { "binary_kb": 50 }
            }"#,
        )
        .unwrap();
        let c = load(&root).unwrap().expect("file presente");
        assert_eq!(c.max_lines.as_ref().map(|m| m.limit), Some(1500));
        assert_eq!(c.forbidden_imports.len(), 1);
        assert_eq!(c.budget.binary_kb, Some(50));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn utf8_bom_is_accepted() {
        let root = temp_root("bom");
        let p = path(&root);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        let mut bytes = vec![0xEF, 0xBB, 0xBF];
        bytes.extend_from_slice(br#"{"max_lines":{"limit":800}}"#);
        std::fs::write(&p, bytes).unwrap();
        let c = load(&root).unwrap().expect("file presente");
        assert_eq!(c.max_lines.unwrap().limit, 800);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn invalid_json_is_an_error() {
        let root = temp_root("invalid");
        let p = path(&root);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, "{ non è json").unwrap();
        let err = load(&root).unwrap_err();
        assert!(err.contains("non è un file dei vincoli valido"), "{err}");
        let _ = std::fs::remove_dir_all(&root);
    }

    fn write_constraints(root: &Path, limit: usize) {
        let p = path(root);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(
            &p,
            format!(
                r#"{{
                    "max_lines": {{ "limit": {limit}, "until_test_module": true }},
                    "forbidden_imports": [
                        {{ "name": "entity -> libreria", "folder": "src/entity", "pattern": "tokio::",
                          "message": "src/entity non può usare tokio" }}
                    ]
                }}"#
            ),
        )
        .unwrap();
    }

    fn put(root: &Path, rel: &str, body: &str) {
        let p = root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, body).unwrap();
    }

    #[test]
    fn mentioned_paths_resolves_bare_names_and_keeps_explicit_paths() {
        let workspace: Vec<String> = vec![
            "src/entity/sql.rs".into(),
            "src/boundary/system/usage.rs".into(),
            "src/boundary/system/sql.rs".into(),
        ];
        let prompt = "in `src/entity/a.rs` e in `usage.rs`, poi ancora `usage.rs`";
        let got = mentioned_paths(prompt, &workspace);
        assert_eq!(got, ["src/entity/a.rs", "src/boundary/system/usage.rs"]);
        // Nome senza cartella presente in più cartelle: si prendono tutti.
        let both = mentioned_paths("usa `sql.rs`", &workspace);
        assert_eq!(both, ["src/entity/sql.rs", "src/boundary/system/sql.rs"]);
        // Senza `.rs` o numeri non sono file.
        assert!(mentioned_paths("correggi il valore 1.500 e `count`", &workspace).is_empty());
    }

    #[test]
    fn file_lines_stops_at_test_module_when_asked() {
        let root = temp_root("lines");
        let p = root.join("a.rs");
        put(&root, "a.rs", "fn a() {}\nfn b() {}\n#[cfg(test)]\nmod tests {\n    #[test] fn t() {}\n}\n");
        assert_eq!(file_lines(&p, true), Ok(2));
        assert_eq!(file_lines(&p, false), Ok(6));
        assert!(file_lines(&root.join("manca.rs"), true).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn notes_require_the_constraints_file() {
        let root = temp_root("no-file");
        put(&root, "src/entity/a.rs", "fn a() {}\n");
        let ws = vec!["src/entity/a.rs".to_string()];
        assert_eq!(notes(&root, "usa tokio::spawn in `src/entity/a.rs`", &ws), Ok(None));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn notes_flag_forbidden_import_and_big_file_by_bare_name() {
        let root = temp_root("notes");
        write_constraints(&root, 5);
        put(&root, "src/entity/a.rs", "fn a() {}\n");
        put(&root, "src/boundary/system/usage.rs", "fn a() {}\nfn b() {}\nfn c() {}\nfn d() {}\nfn e() {}\nfn f() {}\n");
        let ws = vec!["src/entity/a.rs".to_string(), "src/boundary/system/usage.rs".to_string()];

        let forbidden = notes(&root, "usa tokio::spawn in `src/entity/a.rs`", &ws).unwrap().unwrap();
        assert_eq!(forbidden.len(), 1);
        assert_eq!(forbidden[0].message, "src/entity non può usare tokio");

        let big = notes(&root, "aggiungi a `usage.rs` una funzione", &ws).unwrap().unwrap();
        assert_eq!(big.len(), 1);
        assert!(big[0].message.contains("src/boundary/system/usage.rs ha 6 righe"));
        assert!(big[0].message.contains("limite di 5"));

        let ok = notes(&root, "aggiungi a `src/entity/a.rs` una funzione", &ws).unwrap().unwrap();
        assert!(ok.is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn notes_propagate_a_broken_constraints_file() {
        let root = temp_root("broken");
        let p = path(&root);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, "{ rotto").unwrap();
        assert!(notes(&root, "ciao", &[]).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }
}
