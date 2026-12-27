//! Processi senza console con stdin, stdout e stderr collegati a pipe, per i programmi che parlano
//! a righe (gli agenti delle conversazioni).
//!
//! Ognuno ha un suo Job Object dentro quello dell'app: chiudendo spritzer termina tutto, e un
//! singolo programma si chiude con tutti i suoi discendenti (i lanciatori npm sono un `cmd.exe` che
//! avvia `node`, e fermare solo il primo lascerebbe vivo il secondo).

use super::conpty::Job;
use std::io;
use std::os::windows::io::{AsRawHandle, OwnedHandle};
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{ChildStderr, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::Arc;
use std::time::Duration;
use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{
    CREATE_NO_WINDOW, CREATE_SUSPENDED, GetExitCodeProcess, INFINITE, TerminateProcess, WaitForSingleObject,
};

/// Cosa avviare.
pub struct Spec<'a> {
    /// Percorso completo; un `.cmd` o `.bat` passa da `cmd.exe` con gli argomenti protetti.
    pub program: &'a Path,
    pub args: &'a [String],
    pub cwd: &'a Path,
    /// Variabili da impostare, o da togliere con `None`.
    pub env: &'a [(String, Option<String>)],
}

/// Processo avviato, con le sue pipe.
pub struct Child {
    pub stdin: ChildStdin,
    pub stdout: ChildStdout,
    pub stderr: ChildStderr,
    pub proc: Arc<Proc>,
}

/// Maniglia del processo, usabile da più thread. Il drop dell'ultima copia termina il processo e i
/// suoi discendenti.
pub struct Proc {
    process: OwnedHandle,
    job: Option<Job>,
    pub pid: u32,
}

impl Proc {
    /// Aspetta la fine del processo, al più per `limit`. `None` se gira ancora.
    pub fn wait(&self, limit: Option<Duration>) -> Option<u32> {
        let ms = limit.map_or(INFINITE, |d| u32::try_from(d.as_millis()).unwrap_or(INFINITE - 1));
        let mut code = 0u32;
        // SAFETY: l'handle è valido finché esiste `self` e `code` vive per tutta la chiamata.
        unsafe {
            if WaitForSingleObject(self.handle(), ms) != WAIT_OBJECT_0 {
                return None;
            }
            let _ = GetExitCodeProcess(self.handle(), &mut code);
        }
        Some(code)
    }

    /// Termina subito il processo e tutti i discendenti.
    pub fn kill_tree(&self) {
        if let Some(job) = &self.job {
            job.terminate();
        }
        // SAFETY: handle valido; su un processo già finito la chiamata fallisce senza effetti.
        let _ = unsafe { TerminateProcess(self.handle(), 1) };
    }

    fn handle(&self) -> HANDLE {
        HANDLE(self.process.as_raw_handle())
    }
}

impl Drop for Proc {
    fn drop(&mut self) {
        self.kill_tree();
    }
}

/// Avvia il programma; `app_job` è il job dell'app, che lo chiude con essa.
pub fn spawn(spec: &Spec, app_job: Option<&Job>) -> io::Result<Child> {
    let mut cmd = Command::new(spec.program);
    cmd.args(spec.args).current_dir(spec.cwd);
    cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    for (k, v) in spec.env {
        match v {
            Some(v) => cmd.env(k, v),
            None => cmd.env_remove(k),
        };
    }
    // Sospeso finché non è nei job, così anche i figli nascono dentro.
    cmd.creation_flags(CREATE_NO_WINDOW.0 | CREATE_SUSPENDED.0);
    let mut child = cmd.spawn()?;
    let pid = child.id();
    let (Some(stdin), Some(stdout), Some(stderr)) = (child.stdin.take(), child.stdout.take(), child.stderr.take()) else {
        let _ = child.kill();
        return Err(io::Error::other("pipe del processo mancanti"));
    };
    let process = OwnedHandle::from(child);
    // Prima il job dell'app, poi il suo: i job annidati vanno dal più esterno al più interno.
    // Se uno dei due non è permesso il processo parte lo stesso.
    if let Some(job) = app_job {
        let _ = job.assign(&process);
    }
    let job = Job::new().ok().filter(|j| j.assign(&process).is_ok());
    // Da qui in poi un'uscita anticipata termina il processo (drop di `Proc`).
    let proc = Arc::new(Proc { process, job, pid });
    resume(&proc)?;
    Ok(Child { stdin, stdout, stderr, proc })
}

/// Fa partire un processo creato sospeso. `Command` non restituisce il thread principale, che
/// servirebbe a `ResumeThread`.
fn resume(proc: &Proc) -> io::Result<()> {
    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn NtResumeProcess(process: *mut core::ffi::c_void) -> i32;
    }
    // SAFETY: handle valido, con tutti i diritti perché il processo l'abbiamo creato noi.
    let status = unsafe { NtResumeProcess(proc.handle().0) };
    if status < 0 {
        return Err(io::Error::other(format!("avvio del processo non riuscito (0x{status:08x})")));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    fn cmd(args: &[&str]) -> Child {
        let system = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
        let program = Path::new(&system).join("System32").join("cmd.exe");
        let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        let env = [("SPRITZER_PROVA".to_string(), Some("ok".to_string())), ("USERNAME".to_string(), None)];
        spawn(&Spec { program: &program, args: &args, cwd: &std::env::temp_dir(), env: &env }, None).unwrap()
    }

    #[test]
    fn pipes_env_and_exit_code() {
        let mut c = cmd(&["/d", "/c", "echo %SPRITZER_PROVA%-%USERNAME%& findstr x& exit 3"]);
        c.stdin.write_all(b"uno\r\nx due\r\n").unwrap();
        drop(c.stdin);
        let mut out = String::new();
        c.stdout.read_to_string(&mut out).unwrap();
        assert_eq!(out.lines().map(str::trim).collect::<Vec<_>>(), ["ok-%USERNAME%", "x due"]);
        assert_eq!(c.proc.wait(Some(Duration::from_secs(10))), Some(3));
    }

    /// Il nipote tiene aperta la pipe: la fine dell'uscita arriva solo se muore anche lui.
    #[test]
    fn kill_tree_ends_the_grandchildren() {
        let mut c = cmd(&["/d", "/c", "ping -n 60 127.0.0.1"]);
        assert_eq!(c.proc.wait(Some(Duration::from_millis(300))), None);
        let start = std::time::Instant::now();
        c.proc.kill_tree();
        let mut out = Vec::new();
        c.stdout.read_to_end(&mut out).unwrap();
        assert!(start.elapsed() < Duration::from_secs(20), "ping è rimasto vivo");
        assert_eq!(c.proc.wait(Some(Duration::from_secs(5))), Some(1));
    }
}
