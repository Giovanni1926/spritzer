//! Prova da shell dei motori delle conversazioni, senza interfaccia.
//!
//! ```text
//! cargo run --example chat_probe -- <agente> [opzioni] "messaggio" ["messaggio" ...]
//! cargo run --example chat_probe -- fake=tests/fixtures/chat/turno.jsonl --allow "ciao"
//! ```
//!
//! L'agente è `claude`, `codex`, `copilot`, `opencode`, `antigravity` o `fake=<registrazione>`. I
//! messaggi si mandano subito: il primo parte, gli altri aspettano in coda. Ogni evento è una riga
//! JSON su stdout, nel formato delle registrazioni (rediretta su file, è già una registrazione); su
//! stderr i comandi mandati all'agente e lo stato finale.
//!
//! Opzioni: `--allow` consente i permessi e approva i piani, `--always` consente sempre, altrimenti
//! si rifiuta; alle domande si risponde con la prima opzione. `--trust` dichiara fidata la cartella
//! (senza, l'agente non parte). `--list` non manda messaggi: avvia l'agente, stampa sessione,
//! modelli, modalità e comandi, e chiude (nessun turno, nessun consumo).
//! `--mode ask|accept_edits|plan|auto`, `--model M`, `--effort L`, `--resume ID`, `--cwd DIR`,
//! `--command CMD`, `--speed N` (finto), `--interrupt-after MS`, `--timeout S` (predefinito 120).
//!
//! Codice di uscita: 0 se l'ultimo turno è finito, 1 se è fallito o interrotto, 2 per un uso
//! sbagliato, 3 a tempo scaduto.

use spritzer::boundary::platform::pty::Job;
use spritzer::boundary::system::agent_chat::{ChatInbox, ChatSession, StartOptions, fake, open};
use spritzer::control::input::Waker;
use spritzer::entity::chat::{Activity, Answer, ChatError, ChatEvent, Conversation, Engine, Outcome, Pending, PermissionMode, Reply, Rule, UserMessage};
use std::sync::Arc;
use std::sync::mpsc::channel;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

fn usage(why: &str) -> ! {
    eprintln!("{why}\nuso: chat_probe <agente|fake=file> [opzioni] \"messaggio\"... (vedi examples/chat_probe.rs)");
    std::process::exit(2);
}

fn main() {
    let mut args = std::env::args().skip(1).peekable();
    // L'agente finto riavvia questo stesso eseguibile.
    if args.peek().map(String::as_str) == Some(fake::SUBCOMMAND) {
        std::process::exit(fake::run(&args.skip(1).collect::<Vec<_>>()));
    }
    let Some(agent) = args.next() else { usage("manca l'agente") };
    let mut options = StartOptions { cwd: std::env::current_dir().unwrap_or_default(), ..Default::default() };
    let (mut messages, mut allow, mut always, mut speed) = (Vec::new(), false, false, 1.0);
    let (mut interrupt_after, mut timeout, mut list) = (None, 120, false);
    while let Some(a) = args.next() {
        if !a.starts_with("--") {
            messages.push(a);
            continue;
        }
        if a == "--allow" || a == "--always" {
            allow = true;
            always |= a == "--always";
            continue;
        }
        if a == "--list" {
            list = true;
            continue;
        }
        if a == "--trust" {
            options.trusted = true;
            continue;
        }
        let Some(v) = args.next() else { usage(&format!("manca il valore di {a}")) };
        let number = || v.parse::<f32>().unwrap_or_else(|_| usage(&format!("{a}: numero non valido")));
        match a.as_str() {
            "--mode" => {
                options.mode = match v.as_str() {
                    "ask" => PermissionMode::Ask,
                    "accept_edits" => PermissionMode::AcceptEdits,
                    "plan" => PermissionMode::Plan,
                    "auto" => PermissionMode::Auto,
                    _ => usage("modalità sconosciuta"),
                }
            }
            "--model" => options.model = Some(v),
            "--effort" => options.effort = Some(v),
            "--resume" => options.resume = Some(v),
            "--cwd" => options.cwd = v.into(),
            "--command" => options.command = v,
            "--speed" => speed = number(),
            "--interrupt-after" => interrupt_after = Some(Duration::from_millis(number() as u64)),
            "--timeout" => timeout = number() as u64,
            _ => usage(&format!("opzione sconosciuta: {a}")),
        }
    }

    let (tx, wake) = channel();
    let inbox = Arc::new(ChatInbox::new(Waker::new(move |_| {
        let _ = tx.send(());
    })));
    let job = Job::new().ok();
    let session = match agent.strip_prefix("fake=") {
        Some(file) => fake::launch(file, speed, &options.cwd).and_then(|(l, a)| ChatSession::start(0, &l, a, job.as_ref(), inbox.clone())),
        None => match Engine::from_id(&agent) {
            Some(engine) => {
                if options.command.is_empty() {
                    options.command = if engine == Engine::Antigravity { "agy".into() } else { engine.id().into() };
                }
                open(0, engine, &options, job.as_ref(), inbox.clone())
            }
            None => usage("agente sconosciuto"),
        },
    };
    let session = session.unwrap_or_else(|ChatError { kind, message, detail }| {
        eprintln!("errore ({kind:?}): {message} {}", detail.unwrap_or_default());
        std::process::exit(1);
    });
    eprintln!("processo {}", session.pid());

    let mut chat = Conversation::new(options.mode);
    let done = |out: Outcome| {
        for r in out.events {
            println!("{}", r.to_line());
        }
        for c in out.commands {
            eprintln!("> {}", serde_json::to_string(&c).unwrap_or_default());
            session.command(c);
        }
    };
    if list {
        let (start, mut ready) = (Instant::now(), None);
        // I comandi arrivano poco dopo gli elenchi.
        while ready.is_none_or(|t: Instant| t.elapsed() < Duration::from_secs(1)) && start.elapsed() < Duration::from_secs(timeout) {
            let _ = wake.recv_timeout(Duration::from_millis(100));
            for (_, ev) in inbox.drain() {
                if matches!(ev, ChatEvent::Options { .. } | ChatEvent::Error { .. } | ChatEvent::Exited { .. }) {
                    ready = Some(Instant::now());
                }
                done(chat.apply(ev, now()));
            }
        }
        let o = chat.options();
        eprintln!("{} modelli, modalità {:?}, {} comandi, in uso {:?} {:?} {:?}", o.models.len(), o.modes, chat.slash_commands().len(), chat.model(), chat.effort(), chat.mode());
        // Il drop chiude l'agente con calma, come quando si chiude il pane.
        drop(session);
        std::thread::sleep(Duration::from_secs(2));
        std::process::exit(if o.modes.is_empty() { 1 } else { 0 });
    }
    for m in messages {
        done(chat.send(UserMessage::text(m), now()));
    }
    let start = Instant::now();
    while matches!(chat.activity(), Activity::Working | Activity::Waiting) || !chat.queue().iter().all(|q| q.held) {
        if start.elapsed() > Duration::from_secs(timeout) {
            eprintln!("tempo scaduto");
            session.stop();
            std::process::exit(3);
        }
        if interrupt_after.is_some_and(|d| start.elapsed() >= d) {
            interrupt_after = None;
            done(chat.interrupt());
        }
        let _ = wake.recv_timeout(Duration::from_millis(100));
        for (_, ev) in inbox.drain() {
            done(chat.apply(ev, now()));
        }
        while let Some(p) = chat.pending().first().cloned() {
            let (reply, rule) = match &p {
                Pending::Question(q) => {
                    let first = |q: &spritzer::entity::chat::Question| match q.options.first() {
                        Some(o) => Answer { choices: vec![o.label.clone()], text: None },
                        None => Answer { choices: Vec::new(), text: Some("Scegli tu".into()) },
                    };
                    (Reply::Answers { answers: q.questions.iter().map(first).collect() }, None)
                }
                _ if !allow => (Reply::Deny { message: None }, None),
                Pending::Permission(r) => (Reply::Allow, Rule::for_request(r).filter(|_| always)),
                Pending::Plan(_) => (Reply::Approve { mode: PermissionMode::Ask }, None),
            };
            let out = chat.answer(p.id(), reply, rule, now());
            if out.commands.is_empty() {
                eprintln!("risposta non accettata a {}", p.id());
                break;
            }
            done(out);
        }
    }
    eprintln!("{:?}, sessione {:?}, titolo {:?}", chat.activity(), chat.session(), chat.title());
    let code = if chat.activity() == Activity::Done { 0 } else { 1 };
    session.stop();
    std::process::exit(code);
}
