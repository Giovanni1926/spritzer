//! Impostazioni della «Linux sandbox» (sezione `[sandbox]` di `config.toml`) e la regola che
//! decide quale cartella di Windows montare su `/work`.
//!
//! La sandbox ha la rete: una cartella montata è leggibile da qualunque programma lanciato lì
//! dentro. Per questo il predefinito monta solo cartelle di progetto e mai la home, i suoi
//! antenati, la radice di un disco, `AppData`, `.ssh` o le cartelle di sistema.

use serde::{Deserialize, Serialize};

use crate::entity::i18n::fill;

/// Memorie proposte nelle impostazioni (MB).
pub const MEMORY_CHOICES: [u32; 5] = [512, 1024, 2048, 3072, 4096];
/// CPU al più (limite del kernel di unkernel).
pub const MAX_CPUS: u32 = 16;

/// Quale cartella montare su `/work`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MountMode {
    /// La cartella del pane, solo se è una cartella di progetto ([`is_project_dir`]).
    #[default]
    Project,
    /// Sempre la cartella del pane.
    Pane,
    /// La cartella `mount_dir`, qualunque sia quella del pane.
    Folder,
    /// Niente `/work`.
    None,
}

impl MountMode {
    pub const ALL: [MountMode; 4] = [MountMode::Project, MountMode::Pane, MountMode::Folder, MountMode::None];
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SandboxConfig {
    /// Memoria del guest in MB (riservata, occupata solo quando il guest la usa).
    pub memory_mib: u32,
    /// CPU del guest, ognuna su un thread.
    pub cpus: u32,
    /// Scheda di rete (internet attraverso spritzer); `false` = sandbox isolata.
    pub network: bool,
    /// Cartella su `/work`.
    pub mount: MountMode,
    /// Cartella per `mount = "folder"`.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub mount_dir: String,
    /// `/work` modificabile dalla sandbox (altrimenti in sola lettura).
    pub writable: bool,
}

impl Default for SandboxConfig {
    fn default() -> Self {
        Self { memory_mib: 1024, cpus: 1, network: true, mount: MountMode::Project, mount_dir: String::new(), writable: false }
    }
}

/// Dove si trova la macchina: servono per riconoscere le cartelle da non montare.
pub struct HostDirs<'a> {
    /// La home dell'utente (`C:\Users\nome`).
    pub home: &'a str,
    /// Cartelle di sistema (`C:\Windows`, `C:\Program Files`, …).
    pub system: &'a [String],
}

/// Esito della scelta della cartella.
#[derive(Debug, PartialEq, Eq)]
pub enum Mount {
    /// Monta questa cartella.
    Dir(String),
    /// Nessun mount, come chiesto.
    Off,
    /// Nessun mount: la cartella non va bene (il motivo va mostrato nel pane).
    Refused(String),
}

impl SandboxConfig {
    /// Memoria valida (fra 256 MB e 4 GB).
    pub fn memory(&self) -> u32 {
        self.memory_mib.clamp(256, 4096)
    }

    /// CPU valide, al più `threads` (quelli della macchina) e [`MAX_CPUS`].
    pub fn cpu_count(&self, threads: u32) -> u32 {
        self.cpus.clamp(1, MAX_CPUS.min(threads.max(1)))
    }

    /// La memoria successiva/precedente fra [`MEMORY_CHOICES`].
    pub fn step_memory(&mut self, delta: i32) {
        let i = MEMORY_CHOICES.iter().position(|&m| m >= self.memory()).unwrap_or(MEMORY_CHOICES.len() - 1);
        let n = MEMORY_CHOICES.len() as i32;
        self.memory_mib = MEMORY_CHOICES[(i as i32 + delta).rem_euclid(n) as usize];
    }

    /// Una CPU in più o in meno, fra 1 e `threads`.
    pub fn step_cpus(&mut self, delta: i32, threads: u32) {
        let max = MAX_CPUS.min(threads.max(1)) as i32;
        self.cpus = ((self.cpu_count(threads) as i32 - 1 + delta).rem_euclid(max) + 1) as u32;
    }

    pub fn step_mount(&mut self, delta: i32) {
        let i = MountMode::ALL.iter().position(|m| *m == self.mount).unwrap_or(0) as i32;
        self.mount = MountMode::ALL[(i + delta).rem_euclid(MountMode::ALL.len() as i32) as usize];
    }

    /// Cartella da montare per un pane aperto in `pane_dir`.
    pub fn mount_for(&self, pane_dir: &str, dirs: &HostDirs) -> Mount {
        let dir = match self.mount {
            MountMode::None => return Mount::Off,
            MountMode::Folder if self.mount_dir.trim().is_empty() => {
                return Mount::Refused(crate::entity::i18n::tr("manca mount_dir in [sandbox] di config.toml").into());
            }
            MountMode::Folder => self.mount_dir.trim(),
            MountMode::Pane | MountMode::Project => pane_dir,
        };
        if dir.is_empty() {
            return Mount::Off;
        }
        if self.mount == MountMode::Project
            && let Err(why) = is_project_dir(dir, dirs)
        {
            return Mount::Refused(why);
        }
        Mount::Dir(dir.to_string())
    }
}

/// Minuscolo, `/` → `\`, senza `\` finale (tranne la radice `c:\`).
fn norm(p: &str) -> String {
    let p = p.trim().replace('/', "\\").to_lowercase();
    let t = p.trim_end_matches('\\');
    if t.len() == 2 && t.ends_with(':') { format!("{t}\\") } else { t.to_string() }
}

/// `p` è `base` o sta dentro `base`.
fn inside(p: &str, base: &str) -> bool {
    p == base || p.strip_prefix(base).is_some_and(|rest| rest.starts_with('\\') || base.ends_with('\\'))
}

/// Una cartella di progetto: non la home né un suo antenato, non la radice di un disco, non
/// dentro `AppData`, `.ssh` o le cartelle di sistema. `Err` con il motivo.
pub fn is_project_dir(dir: &str, dirs: &HostDirs) -> Result<(), String> {
    let p = norm(dir);
    let home = norm(dirs.home);
    if p.len() <= 3 {
        return Err(fill("{} è la radice di un disco", &[dir]));
    }
    if !home.is_empty() && inside(&home, &p) {
        return Err(fill("{} contiene la tua home", &[dir]));
    }
    for sub in ["appdata", ".ssh", ".aws", ".azure", ".kube", ".gnupg", ".docker"] {
        if !home.is_empty() && inside(&p, &format!("{home}\\{sub}")) {
            return Err(fill("{} contiene dati personali ({})", &[dir, sub]));
        }
    }
    for s in dirs.system {
        let s = norm(s);
        if !s.is_empty() && (inside(&p, &s) || inside(&s, &p)) {
            return Err(fill("{} è una cartella di sistema", &[dir]));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dirs() -> (String, Vec<String>) {
        ("C:\\Users\\me".into(), vec!["C:\\Windows".into(), "C:\\Program Files".into()])
    }

    #[test]
    fn project_dirs() {
        let (home, sys) = dirs();
        let d = HostDirs { home: &home, system: &sys };
        assert!(is_project_dir("C:\\Users\\me\\src\\app", &d).is_ok());
        assert!(is_project_dir("D:\\lavoro\\sito", &d).is_ok());
        assert!(is_project_dir("C:\\Users\\me\\.sshkeys-demo", &d).is_ok());
        for bad in ["C:\\Users\\me", "c:/users/me/", "C:\\Users", "C:\\", "D:", "C:\\Users\\me\\AppData\\Local\\x", "C:\\Users\\Me\\.ssh", "C:\\Windows\\System32", "c:\\program files"] {
            assert!(is_project_dir(bad, &d).is_err(), "{bad}");
        }
    }

    #[test]
    fn mount_choice() {
        let (home, sys) = dirs();
        let d = HostDirs { home: &home, system: &sys };
        let mut c = SandboxConfig::default();
        assert_eq!(c.mount_for("C:\\Users\\me\\src", &d), Mount::Dir("C:\\Users\\me\\src".into()));
        assert!(matches!(c.mount_for("C:\\Users\\me", &d), Mount::Refused(_)));
        c.mount = MountMode::Pane;
        assert_eq!(c.mount_for("C:\\Users\\me", &d), Mount::Dir("C:\\Users\\me".into()));
        c.mount = MountMode::Folder;
        assert!(matches!(c.mount_for("C:\\x", &d), Mount::Refused(_)));
        c.mount_dir = "D:\\dati".into();
        assert_eq!(c.mount_for("C:\\x", &d), Mount::Dir("D:\\dati".into()));
        c.mount = MountMode::None;
        assert_eq!(c.mount_for("C:\\x", &d), Mount::Off);
    }

    #[test]
    fn steps_wrap_and_clamp() {
        let mut c = SandboxConfig::default();
        c.step_memory(1);
        assert_eq!(c.memory_mib, 2048);
        c.step_memory(-2);
        assert_eq!(c.memory_mib, 512);
        c.step_memory(-1);
        assert_eq!(c.memory_mib, 4096);
        c.step_cpus(1, 4);
        assert_eq!(c.cpus, 2);
        c.step_cpus(-2, 4);
        assert_eq!(c.cpus, 4);
        assert_eq!(SandboxConfig { cpus: 40, ..Default::default() }.cpu_count(64), 16);
        c.step_mount(-1);
        assert_eq!(c.mount, MountMode::None);
    }

    #[test]
    fn toml_names() {
        let c: SandboxConfig = toml::from_str("mount = \"none\"\ncpus = 2").unwrap();
        assert_eq!((c.mount, c.cpus, c.memory_mib, c.network), (MountMode::None, 2, 1024, true));
    }
}
