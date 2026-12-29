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
//! Opzioni: `--allow` consente i permessi e approva i piani, `--always` consente sempre, `--allow-all`
//! consente tutto in quella conversazione, altrimenti si rifiuta; alle domande si risponde con la
//! prima opzione. `--trust` dichiara fidata la cartella
//! (senza, Claude Code, Codex e opencode non partono). `--list` non manda niente: aspetta che l'agente dica
//! modelli e comandi ed esce, senza consumare (codice 0, 1 se dà un errore). `--mode ask|accept_edits|plan|auto`, `--model M`, `--effort L`,
//! `--resume ID`, `--cwd DIR`, `--command CMD`, `--speed N` (finto), `--interrupt-after MS`,
//! `--timeout S` (predefinito 120). `--delegate` consegna alla sessione dell'agente il server MCP
//! di delega (#261) e fa girare il ponte come nell'app: usa una fiducia e un libro di accettazione
//! temporanei, dove gli agenti validi di `.spritzer/agents.json` sono già accettati (con `--trust`
//! la cartella è fidata). Le deleghe si seguono su stderr (stato e numero di passi di ognuna) e la
//! prova finisce quando hanno finito tutte, anche se l'agente ha chiuso prima il suo turno;
//! `--interrupt-after` le ferma insieme a lui. `--parallel N` (con `--delegate`) chiede che almeno N
//! deleghe abbiano lavorato insieme e siano arrivate in fondo. Come nell'app, se l'agente ha chiuso
//! il turno lasciando deleghe in corso riceve da Spritzer i resoconti che non ha letto (#289):
//! `--wakes N` chiede che sia successo esattamente N volte.
//!
//! `--aside RIGA` (ripetibile) manda `/btw …`, `/mcp …` o `/skills …` fuori dai turni, dopo
//! `--aside-after MS` (predefinito 0), e aspetta una risposta per ognuno.
//!
//! Codice di uscita: 0 se l'ultimo turno è finito, 1 se è fallito o interrotto, 2 per un uso
//! sbagliato, 3 a tempo scaduto, 4 se le deleghe di `--parallel` non hanno lavorato insieme o non
//! sono finite, 5 se i risvegli non sono quelli di `--wakes`.

use spritzer::boundary::cli::mcp::delegate::{self as delegate_server, SlotInfo};
use spritzer::boundary::platform::pty::Job;
use spritzer::boundary::system::agent_chat::{ChatInbox, StartOptions, fake, open, open_recording};
use spritzer::boundary::system::{chat_models, project_agents, trust};
use spritzer::control::app::{DelegateHub, ParentView};
use spritzer::control::input::Waker;
use spritzer::entity::chat::delegation::{DelegateStatus, FLAG_DELEGATE};
use spritzer::entity::chat::{
    Activity, Answer, ChatCommand, ChatError, ChatEvent, Conversation, Engine, EntryKind, Outcome, Pending, PermissionMode, Reply, Rule, UserMessage,
};
use spritzer::entity::config::Config;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::sync::mpsc::channel;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// Deleghe viste durante la prova.
#[derive(Default)]
struct Delegates {
    seen: BTreeMap<String, (DelegateStatus, usize)>,
    /// Quante hanno lavorato insieme, al massimo.
    together: usize,
}

impl Delegates {
    /// Annota lo stato delle deleghe e scrive ciò che è cambiato.
    fn watch(&mut self, hub: &DelegateHub) {
        let cards = hub.cards_of(0);
        self.together = self.together.max(cards.iter().filter(|c| c.is_active()).count());
        for c in cards {
            let state = (c.status, c.steps.len());
            if self.seen.insert(c.id.clone(), state) != Some(state) {
                eprintln!("delega {} «{}» ({}): {}, {} passi", c.id, c.agent, c.engine.name(), c.status.label(), c.steps.len());
            }
        }
    }

    fn working(&self) -> bool {
        self.seen.values().any(|(s, _)| s.active())
    }

    fn finished(&self) -> usize {
        self.seen.values().filter(|(s, _)| *s == DelegateStatus::Finished).count()
    }
}

fn usage(why: &str) -> ! {
    eprintln!("{why}\nuso: chat_probe <agente|fake=file> [opzioni] \"messaggio\"... (vedi examples/chat_probe.rs)");
    std::process::exit(2);
}

fn main() {
    let raw: Vec<String> = std::env::args().skip(1).collect();
    // Anche la prova fa da `spritzer mcp --delegate` per le sessioni che delega.
    if raw.first().map(String::as_str) == Some("mcp") && raw.iter().any(|a| a == FLAG_DELEGATE) {
        delegate_server::run_stdio();
        return;
    }
    let mut args = raw.into_iter().peekable();
    // L'agente finto riavvia questo stesso eseguibile.
    if args.peek().map(String::as_str) == Some(fake::SUBCOMMAND) {
        std::process::exit(fake::run(&args.skip(1).collect::<Vec<_>>()));
    }
    let Some(agent) = args.next() else { usage("manca l'agente") };
    let mut options = StartOptions { cwd: std::env::current_dir().unwrap_or_default(), ..Default::default() };
    let (mut messages, mut allow, mut always, mut allow_all, mut speed) = (Vec::new(), false, false, false, 1.0);
    let (mut list, mut delegate) = (false, false);
    let probe_engine = Engine::from_id(&agent);
    let (mut interrupt_after, mut timeout, mut parallel) = (None, 120, 0usize);
    let (mut expected_wakes, mut wakes) = (None, 0usize);
    let (mut asides, mut aside_after, mut unanswered) = (Vec::new(), Duration::ZERO, 0usize);
    while let Some(a) = args.next() {
        if !a.starts_with("--") {
            messages.push(a);
            continue;
        }
        if a == "--allow" || a == "--always" || a == "--allow-all" {
            allow = true;
            always |= a == "--always";
            allow_all |= a == "--allow-all";
            continue;
        }
        if a == "--list" {
            list = true;
            continue;
        }
        if a == "--delegate" {
            delegate = true;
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
            "--parallel" => parallel = number() as usize,
            "--aside" => asides.push(v),
            "--aside-after" => aside_after = Duration::from_millis(number() as u64),
            "--wakes" => expected_wakes = Some(number() as usize),
            _ => usage(&format!("opzione sconosciuta: {a}")),
        }
    }

    let (tx, wake) = channel();
    let waker = Waker::new(move |_| {
        let _ = tx.send(());
    });
    let inbox = Arc::new(ChatInbox::new(waker.clone()));
    let job = Job::new().ok();
    let mut delegate_hub = None;
    let mut delegate_files: Option<(std::path::PathBuf, std::path::PathBuf)> = None;
    let catalog = chat_models::load_catalog(chat_models::path().as_deref());
    if delegate && !list && agent.strip_prefix("fake=").is_none() {
        let Some(engine) = probe_engine else { usage("agente sconosciuto") };
        let base = std::env::temp_dir().join(format!("spritzer-chat-probe-{}-{}", std::process::id(), now()));
        let _ = std::fs::create_dir_all(&base);
        let trust_file = base.join("trusted-folders.json");
        let book_file = base.join("accepted-agents.json");
        if options.trusted
            && let Err(e) = trust::set(Some(&trust_file), &options.cwd, true)
        {
            usage(&format!("fiducia temporanea della prova non salvata: {e}"));
        }
        if let Some(key) = trust::folder_key(&options.cwd) {
            for listed in &project_agents::load(&options.cwd).parsed.agents {
                let agent = listed.agent.clone();
                let _ = project_agents::change_book(Some(&book_file), |b| b.accept(&key, &agent));
            }
        }
        let mut hub = DelegateHub::new(waker.clone());
        let info = SlotInfo {
            caller: engine,
            cwd: options.cwd.clone(),
            off: BTreeSet::new(),
            trust_file: Some(trust_file.clone()),
            book_file: Some(book_file.clone()),
            catalog: catalog.clone(),
            wait_limit: None,
        };
        match hub.register(0, info) {
            Some(mcp) => {
                options.mcp = Some(mcp);
                delegate_hub = Some(hub);
                delegate_files = Some((trust_file, book_file));
            }
            None => eprintln!("ponte di delega non partito"),
        }
    }
    let session = match agent.strip_prefix("fake=") {
        Some(file) => {
            // La registrazione non esegue nulla del progetto.
            options.trusted = true;
            open_recording(0, file, speed, &options, job.as_ref(), inbox.clone())
        }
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
        let start = Instant::now();
        // Alcuni agenti non dichiarano modelli (Copilot con un solo modello): basta un'opzione
        // qualsiasi oltre ai comandi.
        let ready = |c: &Conversation| {
            let o = c.options();
            (!o.models.is_empty() || !o.modes.is_empty() || o.images) && !c.slash_commands().is_empty()
        };
        while !ready(&chat) && start.elapsed() < Duration::from_secs(timeout) {
            let _ = wake.recv_timeout(Duration::from_millis(100));
            for (_, ev) in inbox.drain() {
                done(chat.apply(ev, now()));
            }
            if chat.entries().iter().any(|e| matches!(e.kind, EntryKind::Error(_))) {
                break;
            }
        }
        session.stop();
        std::process::exit(if ready(&chat) { 0 } else { 1 });
    }
    for m in messages {
        done(chat.send(UserMessage::text(m), now()));
    }
    let start = Instant::now();
    let mut delegates = Delegates::default();
    while matches!(chat.activity(), Activity::Working | Activity::Waiting)
        || !chat.queue().iter().all(|q| q.held)
        || delegates.working()
        || !asides.is_empty()
        || unanswered > 0
    {
        if start.elapsed() >= aside_after {
            for text in asides.drain(..) {
                unanswered += 1;
                eprintln!("> fuori turno: {text}");
                session.command(ChatCommand::Aside { text });
            }
        }
        if start.elapsed() > Duration::from_secs(timeout) {
            eprintln!("tempo scaduto");
            if let Some(hub) = delegate_hub.as_mut() {
                hub.close_all();
            }
            session.stop();
            std::process::exit(3);
        }
        if interrupt_after.is_some_and(|d| start.elapsed() >= d) {
            interrupt_after = None;
            if let Some(hub) = delegate_hub.as_mut() {
                hub.interrupt(0);
            }
            done(chat.interrupt());
        }
        let _ = wake.recv_timeout(Duration::from_millis(100));
        for (_, ev) in inbox.drain() {
            if matches!(&ev, ChatEvent::TextDone { item, .. } if item.starts_with("aside-")) {
                unanswered = unanswered.saturating_sub(1);
            }
            done(chat.apply(ev, now()));
        }
        if let (Some(hub), Some((trust_file, book_file))) = (delegate_hub.as_mut(), delegate_files.as_ref())
            && let Some(engine) = probe_engine
        {
            let config = Config::default();
            let (cwd, trust_file, book_file) = (options.cwd.clone(), trust_file.clone(), book_file.clone());
            let off = BTreeSet::new();
            // Le schede non entrano nella conversazione di prova: gli id già dati li ricorda il hub.
            let existing_delegates = Vec::new();
            let notices = hub.pump(&config, job.as_ref(), &mut |_| {
                Some(ParentView {
                    caller: engine,
                    cwd: cwd.clone(),
                    off: off.clone(),
                    mode: chat.mode(),
                    allow_all: chat.allow_all(),
                    touched: spritzer::entity::chat::delegation::delegator_touches(chat.entries()),
                    trust_file: Some(trust_file.clone()),
                    book_file: Some(book_file.clone()),
                    catalog: catalog.clone(),
                    existing_delegates: existing_delegates.clone(),
                    past: Vec::new(),
                })
            });
            for notice in notices {
                done(chat.apply(ChatEvent::Error { error: notice.error }, now()));
            }
            delegates.watch(hub);
            let mirrored = hub.mirrored_pending(0);
            chat.set_mirrored(spritzer::entity::chat::delegation::MIRROR_PREFIX, mirrored);
            if let Some(message) = hub.wake_message(0, &chat) {
                wakes += 1;
                eprintln!("risveglio {wakes}: {} resoconti", message.reports);
                done(chat.send(message, now()));
            }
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
                Pending::Permission(_) if allow_all => (Reply::AllowAll, None),
                Pending::Permission(r) => (Reply::Allow, Rule::for_request(r).filter(|_| always)),
                Pending::Plan(_) => (Reply::Approve { mode: PermissionMode::Ask }, None),
            };
            if p.id().starts_with(spritzer::entity::chat::delegation::MIRROR_PREFIX) {
                let answered = delegate_hub
                    .as_mut()
                    .is_some_and(|h| h.answer_mirrored(0, p.id(), reply, rule));
                if let Some(h) = delegate_hub.as_mut() {
                    chat.set_mirrored(spritzer::entity::chat::delegation::MIRROR_PREFIX, h.mirrored_pending(0));
                }
                if !answered {
                    break;
                }
                continue;
            }
            let out = chat.answer(p.id(), reply, rule, now());
            if out.commands.is_empty() {
                eprintln!("risposta non accettata a {}", p.id());
                break;
            }
            done(out);
        }
    }
    if let Some(hub) = delegate_hub.as_mut() {
        hub.close_all();
    }
    eprintln!("{:?}, sessione {:?}, titolo {:?}", chat.activity(), chat.session(), chat.title());
    let mut code = if chat.activity() == Activity::Done { 0 } else { 1 };
    if delegate {
        let finished = delegates.finished();
        eprintln!("deleghe: {} avviate, {} insieme al massimo, {finished} finite", delegates.seen.len(), delegates.together);
        if code == 0 && (delegates.together < parallel || finished < parallel) {
            eprintln!("attese almeno {parallel} deleghe insieme e finite");
            code = 4;
        }
        eprintln!("risvegli: {wakes}");
        if code == 0
            && let Some(n) = expected_wakes.filter(|n| *n != wakes)
        {
            eprintln!("attesi {n} risvegli");
            code = 5;
        }
    }
    session.stop();
    std::process::exit(code);
}
