//! Sessione di opencode aperta in un terminale, dalla riga di comando dei suoi processi.

use crate::boundary::platform::os::ProcessInfo;

/// Divide una riga di comando in parole rispettando le virgolette doppie.
fn split_cmdline(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let (mut quote, mut has) = (false, false);
    for c in s.chars() {
        match c {
            '"' => {
                quote = !quote;
                has = true;
            }
            c if c.is_whitespace() && !quote => {
                if has {
                    out.push(std::mem::take(&mut cur));
                    has = false;
                }
            }
            c => {
                cur.push(c);
                has = true;
            }
        }
    }
    if has {
        out.push(cur);
    }
    out
}

fn exe_name(token: &str) -> String {
    token.replace('/', "\\").rsplit('\\').next().unwrap_or(token).to_ascii_lowercase()
}

fn is_opencode_exe(name: &str) -> bool {
    matches!(name, "opencode" | "opencode.exe" | "opencode.cmd" | "opencode.ps1" | "opencode.bat")
}

/// Argomenti di opencode se la riga di comando è di opencode o di `cmd.exe /c "opencode ..."`.
/// Altri programmi del pane (es. una shell che esegue uno script con la stringa `opencode`)
/// non contano.
fn opencode_args(cmd: &str) -> Option<Vec<String>> {
    let tokens = split_cmdline(cmd);
    let first = tokens.first()?;
    if is_opencode_exe(&exe_name(first)) {
        return Some(tokens);
    }
    if matches!(exe_name(first).as_str(), "cmd" | "cmd.exe") {
        let i = tokens.iter().position(|t| t.eq_ignore_ascii_case("/c"))?;
        let inner = split_cmdline(&tokens[i + 1..].join(" "));
        if inner.first().is_some_and(|t| is_opencode_exe(&exe_name(t))) {
            return Some(inner);
        }
    }
    None
}

fn session_from_args(tokens: &[String]) -> Option<String> {
    let valid = |s: &str| {
        let s = s.trim_matches('"');
        (!s.is_empty() && s.len() <= 100 && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')).then(|| s.to_string())
    };
    for (i, t) in tokens.iter().enumerate() {
        let val = if let Some(v) = t.strip_prefix("--session=") {
            Some(v)
        } else if t == "--session" {
            tokens.get(i + 1).map(String::as_str)
        } else {
            None
        };
        if let Some(id) = val.and_then(valid) {
            return Some(id);
        }
    }
    None
}

/// Id della sessione esplicita (`--session <id>`) fra i processi del pane, preferendo le righe
/// di comando già lette in `Target.processes` (ripiego sul pid con `process_command_line`).
/// Con `--fork` opencode crea una sessione nuova con un altro id: si usa il ripiego sulla
/// sessione più recente della cartella.
pub(crate) fn session_hint(pid: Option<u32>, processes: &[ProcessInfo]) -> Option<String> {
    let cmds: Vec<String> = if processes.is_empty() {
        let Some(root) = pid else { return None };
        crate::boundary::platform::os::process_tree(root)
            .into_iter()
            .filter_map(crate::boundary::platform::os::process_command_line)
            .collect()
    } else {
        processes.iter().map(|p| p.cmdline.clone()).filter(|c| !c.is_empty()).collect()
    };
    let mut hint = None;
    for cmd in cmds {
        let Some(args) = opencode_args(&cmd) else { continue };
        if args.iter().any(|t| t.eq_ignore_ascii_case("--fork")) {
            return None;
        }
        if hint.is_none() {
            hint = session_from_args(&args);
        }
    }
    hint
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session_from_cmdline(cmd: &str) -> Option<String> {
        session_hint(None, &[ProcessInfo { pid: 1, parent: 0, name: String::new(), cmdline: cmd.into() }])
    }

    #[test]
    fn reads_session_hint_from_cmdline() {
        assert_eq!(session_from_cmdline(r#"cmd.exe /d /s /c "opencode --session ses_abc""#).as_deref(), Some("ses_abc"));
        assert_eq!(session_from_cmdline(r#""C:\Program Files\opencode.exe" --session=ab_12"#).as_deref(), Some("ab_12"));
        assert_eq!(session_from_cmdline("opencode --continue"), None);
        assert_eq!(session_from_cmdline("opencode --session ab-12 --fork"), None, "il fork crea un'altra sessione");
        assert_eq!(session_from_cmdline(r#"cmd.exe /d /s /c "opencode --session ab-12 --fork""#), None);
        assert_eq!(session_from_cmdline("notepad C:\\opencode.txt --session ab"), None);
        assert_eq!(
            session_from_cmdline(r#"powershell.exe -Command "Select-String -Pattern 'opencode --session x'""#),
            None,
            "una shell che cita opencode non conta come sessione"
        );
    }

    #[test]
    fn hint_from_pane_processes_uses_cmdline_and_rejects_fork() {
        let p = |cmd: &str| ProcessInfo { pid: 1, parent: 0, name: "opencode.exe".into(), cmdline: cmd.into() };
        assert_eq!(session_hint(None, &[p("opencode --session ses_new")]).as_deref(), Some("ses_new"));
        assert_eq!(session_hint(None, &[p("opencode --session ses_old --fork")]), None);
        assert_eq!(session_hint(None, &[p("opencode --continue")]), None);
    }
}
