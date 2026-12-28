# Agenti

Gli agenti sono Claude Code, Codex, opencode, GitHub Copilot CLI e Antigravity CLI (`agy`)
avviati in un pane. Per il consumo vedi [consumo.md](consumo.md). Di Antigravity non ci sono
ancora barra del consumo, sessioni nell'explorer, subagent, fatti della sessione e hook.

## Stato

- Lo stato (al lavoro, in attesa di input, finito, bloccato) arriva da OSC 7501, dal titolo di
  Claude Code, dalla lettura dello schermo e dagli hook di Claude Code (`spritzer hook`). La
  cartella corrente arriva da OSC 7 / OSC 9;9.
- Antigravity: nei pane avviati come Antigravity (anche ripresi, o da un template il cui comando è
  `agy`) Spritzer imposta `AGY_CLI_OSC7501=on`, così lo stato (al lavoro, in attesa, finito,
  errore) arriva subito via OSC 7501. Se non arriva (versioni vecchie di `agy`), dallo schermo si
  riconosce solo la richiesta in attesa di risposta (permessi, fiducia nella cartella). Un `agy`
  scritto a mano in una shell non riceve la variabile.
- Nel pane lo stato si vede in tre punti: una barretta colorata di 2 DIP in cima al pane, che
  segue gli angoli arrotondati; un pallino nell'intestazione prima del nome; a destra del nome,
  accanto ai pulsanti, l'etichetta grigia «al lavoro» (giallo), «in attesa» (rosso), «finito»
  (verde) o «errore» (rosso). Senza uno stato noto non c'è niente di questo, e il bordo del pane
  resta quello neutro (l'accento è solo del pane attivo). Anche il pallino della tab ha il colore
  dello stato.
- Quando un agente attende input la taskbar lampeggia.
- Suoni per agente finito e in attesa: suoni integrati (goccia d'acqua, campanella morbida…),
  scelti nelle impostazioni con ascolto di prova; si possono limitare a quando la finestra non ha
  il focus.

## Contesto dei prompt: comandi dei terminali

Con gli hook di Claude Code collegati, a ogni prompt scritto in un pane arriva all'agente una
riga per ogni comando finito nei terminali del workspace dall'ultimo turno: pane, comando,
codice di uscita e numero di righe, senza il contenuto dell'output. Se tra due prompt non è
finito nessun comando, o se Spritzer non è aperto, non si aggiunge niente. Per leggere il
contenuto l'agente chiede le ultime righe con lo strumento MCP `terminal_tail` del pane; lo
strumento compare nella sessione dell'agente solo se il server MCP di Spritzer è registrato
(`spritzer mcp install`, vedi [browser.md](browser.md#server-mcp)) e le sessioni avviate prima
della registrazione non lo vedono. La riga di contesto arriva anche senza il server MCP.

## Hook di Claude Code

- Gli hook si collegano e si tolgono da «Integrazioni» (riga «Hook» di Claude Code); il
  collegamento vale per le sessioni di Claude Code avviate da ora. Oltre allo stato dell'agente,
  con gli hook collegati Spritzer ascolta anche le modifiche di file (`Edit`, `Write`, `MultiEdit`, `NotebookEdit`) e i comandi
  shell (`Bash` e `PowerShell`) prima che partano; ricollegare aggiorna gli eventi ascoltati.
- Quando un prompt parte da Prompt Cleaner, Spritzer registra per quella sessione i
  controlli dichiarati nel prompt (in `%LOCALAPPDATA%\spritzer\controls\`, un file per sessione):
  la verifica («finché `cargo test` passa») e il perimetro («solo `src/…`»).
  - Allo `Stop` l'agente non si ferma se la verifica non è stata eseguita con uscita 0 dopo
    l'ultima modifica di file (`Edit`, `Write`, `MultiEdit` o `NotebookEdit`), con `Bash` o `PowerShell`: riceve il motivo (non
    eseguita dopo l'ultima modifica, oppure uscita con il codice N) e continua.
  - Conta solo il comando eseguito davvero: da solo o dopo `cd x &&`, `VAR=x`, `;` o un a capo,
    anche seguito da `&& altro`. Citato in un argomento (`echo "cargo test"`) non conta.
  - L'uscita deve essere quella della verifica: in una pipe (`cargo test 2>&1 | tail -n 40`),
    seguita da `;`, `||`, `&` o da un altro comando a capo (`cargo test; echo fine`), oppure
    lanciata in background, non vale, e l'agente riceve il motivo con l'invito a rilanciarla da
    sola.
  - Dopo otto blocchi consecutivi dello `Stop` la verifica si lascia perdere e il nono `Stop`
    passa, così l'agente non resta in un giro a vuoto; la finestra segnala nella barra di stato
    che la verifica non è riuscita.
  - Le modifiche (`Edit`, `Write`, `MultiEdit` e `NotebookEdit`) fuori dal perimetro dichiarato nel prompt (es. «solo
    `src/entity/sql.rs`» o una cartella come `src/entity/`) vengono rifiutate con il motivo.
    Limite noto: le modifiche fatte con comandi shell non sono controllate dal perimetro.
  - Perimetro e verifica valgono anche con l'invio a più destinazioni e per i prompt in coda
    (applicati quando il prompt parte, ognuno con i controlli della propria voce); un prompt
    successivo della finestra senza perimetro o senza verifica azzera quello precedente, e i prompt
    scritti direttamente nel pane non bloccano e azzerano i controlli del turno precedente.
    Chiudendo il pane, la sessione (`/clear` o fine sessione) o Spritzer, i controlli della
    sessione vengono rimossi.
- Il resto del contesto registrato viene aggiunto come `additionalContext`, senza bloccare né
  rifiutare. Solo i controlli registrati da un prompt mandato dalla finestra possono bloccare o
  rifiutare: i prompt scritti direttamente nel pane non li registrano, quindi per loro `PreToolUse`
  sul perimetro e lo `Stop` di verifica non bloccano mai.
- Con gli hook collegati, quando scrivi nel pane un prompt che contiene un termine confermato
  nell'indice della sessione (anche con articoli diversi o al plurale), Claude Code riceve anche
  il termine con la sua destinazione (file, simbolo, etichetta o tabella) in `additionalContext`; i
  termini solo probabili non vengono aggiunti. L'indice è per sessione, in
  `%LOCALAPPDATA%\spritzer\glossary\<id-sessione>.json`, e si svuota con `/clear` (anche scritto
  nel pane: l'hook cancella il file e la finestra dimentica i termini probabili), alla fine della
  sessione o chiudendo il pane o Spritzer. Se ci sono anche controlli della finestra o comandi dei
  terminali, i testi si aggiungono insieme in `additionalContext`.
- Senza controlli per la sessione (nessun file, file di un'altra sessione o file non regolare)
  l'hook si comporta come prima e non scrive nulla; un file rovinato viene segnalato nel log
  `%LOCALAPPDATA%\spritzer\hook.log`.

## Prompt Cleaner: invio sicuro

- «Invia» manda il prompt all'agente del selettore accanto, che ne mostra lo stato; un testo su più
  righe arriva come un solo messaggio (passa dal bracketed paste del pane).
- Prima di inviare: la destinazione deve essere un pane agente con il bracketed paste attivo. Se
  l'agente è uscito e il pane è tornato alla shell, l'invio non parte e la finestra lo spiega.
- Con un dialogo a schermo (richiesta di permesso, domanda, approvazione del piano) l'invio non
  parte e si riprova quando il dialogo si chiude.
- Se l'agente sta lavorando, un avviso dice che il messaggio finirà in coda; confermando parte.
- «Incolla senza inviare» scrive il testo nel prompt dell'agente senza farlo partire; «Copia»
  mette negli appunti il testo mostrato.

## SmallMonk (analista)

L'analisi della prosa di SmallMonk nella chat usa una CLI fra Claude Code, Codex, opencode e
GitHub Copilot, scelta in Impostazioni › SmallMonk insieme a modello e ragionamento
(predefiniti Claude Code e Haiku; gli elenchi vengono letti all'avvio in `chat-models.json`). I
testi da analizzare vanno al fornitore dell'agente scelto.

- Il processo parte al primo click sul monaco di SmallMonk nella conversazione, uno per tutta
  l'app, in una cartella vuota di Spritzer (`%LOCALAPPDATA%\spritzer\smallmonk`): niente
  progetto, MCP né delega, nessuno strumento (ogni richiesta di permesso si rifiuta da sola).
- Che cosa la CLI carica comunque dell'utente dipende dal motore, sempre con i permessi rifiutati:
  - Claude Code: niente CLAUDE.md, skill, plugin, hook, MCP né strumenti; restano le impostazioni
    imposte dall'amministratore;
  - Codex: niente hook, plugin, app, shell, ricerca web né i server MCP di `config.toml` (tranne
    quelli con punti o spazi nel nome); restano le istruzioni e le skill personali;
  - GitHub Copilot: niente server MCP, plugin e istruzioni personali; restano gli hook personali;
  - opencode: niente server MCP, skill, strumenti e plugin dell'utente, salvo regole globali
    dell'utente che dicano il contrario;
- Antigravity non può fare da analista, perché non permette di escludere server MCP, plugin e
  hook (nelle conversazioni e nelle deleghe resta). Un `smallmonk_engine` scritto così in
  `config.toml` torna a Claude Code con Haiku; se è il solo agente installato l'analista non è
  disponibile e l'errore ne dice il motivo.
- Le richieste vanno in coda, una alla volta, con risposta JSON e un tempo massimo. Ognuna parte
  da un contesto pulito, così il costo non cresce con l'uso.
- Si spegne dopo 5 minuti senza richieste e alla chiusura di Spritzer; cambiare motore o modello
  lo riavvia. Se la CLI non è installata, l'accesso manca o l'agente non risponde, la richiesta
  finisce con un errore leggibile.

## Colonna Agenti

- Colonna di destra con gli agenti dei terminali (e sotto la sezione git); il suo pulsante la
  riduce a una striscia. Il titolo «Agenti» è in grassetto leggero, non in maiuscolo.
- Ogni agente ha un pallino tondo di stato, il titolo e sotto, in testo più piccolo, programma,
  workspace e cartella. L'agente del pane attivo è in un riquadro arrotondato, insieme ai suoi
  subagent aperti.
- Sotto ogni agente i suoi subagent, letti dai transcript: stato (● al lavoro, ✓, ✗),
  descrizione e attività corrente; piegabili ▸/▾ (aperti mentre uno lavora), contatore nella
  striscia ridotta.
- Sotto la conversazione che ha delegato, se c'è una delega a un agente del progetto, compare una
  riga con il nome del delegato, il motore e lo stato (al lavoro, chiede un permesso, finito,
  interrotto, errore); resta visibile anche finita finché non si piega la riga dell'agente. Un
  click porta alla scheda della delega nella conversazione. Le deleghe non suonano a fine lavoro:
  avvisano (taskbar e suono di attesa) solo quando chiedono un permesso; la richiesta compare come
  scheda nella conversazione che ha delegato e, se aperto, nel pane del delegato.
- Click su un subagent: dettaglio con tipo, stato, durata, strumenti, inizio del prompt, ultima
  attività e «Apri transcript» (Invio apre, Esc o click fuori chiude).

## Fatti della sessione

Per ogni pane in cui gira un agente, Spritzer sa che cosa la sessione conosce già: i file e gli
intervalli di righe letti (con lo strumento Read o da un comando di shell come `sed -n`, `cat`,
`Get-Content`, `head`), i file modificati, le compattazioni del contesto, il contesto attuale in
token e l'ora dell'ultima risposta. I dati si leggono in background dal transcript o dal rollout,
solo le righe nuove, senza rallentare l'app, in sola lettura; oggi per Claude Code, Codex,
opencode e GitHub Copilot CLI.

- Codex: i fatti vengono dai rollout in `%USERPROFILE%\.codex\sessions\` (o `CODEX_HOME`), con i
  comandi di shell, le patch `apply_patch` come file modificati, il contesto dagli eventi
  `token_count` e la compattazione se il formato la registra.
- GitHub Copilot CLI: i fatti vengono da `events.jsonl` della sessione
  (`COPILOT_HOME\session-state\<id>\events.jsonl`), dagli strumenti `view`, `edit`, `create`,
  `apply_patch`, `str_replace_editor`, `bash` e `powershell`; il contesto viene dall'ultimo
  `session.usage_record`. Il file non viene modificato.
- opencode: i fatti vengono dal database locale (`%USERPROFILE%\.local\share\opencode\opencode.db`
  o `XDG_DATA_HOME\opencode\opencode.db`), dai messaggi e dalle chiamate agli strumenti della
  sessione più recente della cartella: strumenti `read`, `edit`, `write`, `shell`/`bash` e
  compattazioni (anche nel formato precedente del database, per le sessioni più vecchie). Il
  database non viene modificato.

## Launcher

`Ctrl+B Spazio` apre il launcher con i programmi avviabili, «Nuova conversazione» (vedi
[conversazioni.md](conversazioni.md)), le connessioni SSH e i template degli
agenti definiti in `config.toml` (`[[templates]]`).

## Sessioni

Sezione «Sessioni» in fondo alla colonna dell'albero: le sessioni degli agenti della cartella
esatta del workspace, raggruppate per agente (Claude Code, Codex, opencode, GitHub Copilot) e
comprimibili. Si aggiorna ogni 5 s quando è aperta.

- Click su una sessione: se è già aperta, in un terminale o in una conversazione, porta il fuoco lì;
  se Spritzer ne ha i messaggi la riapre in conversazione, altrimenti apre un terminale che la
  riprende (`claude --resume`, `codex resume`, `opencode --session`, `copilot --resume`).
- Menu del tasto destro: riprendi in conversazione (solo Claude Code, vedi
  [conversazioni.md](conversazioni.md#riprendere-una-sessione)), riprendi nel terminale, fork (non
  per Copilot, la cui CLI non lo offre), vai al terminale o alla conversazione, copia id, rinomina (con «Ripristina il titolo originale»; il nome sta solo in
  Spritzer), gruppi, elimina.
- Gruppi con nome: crea, sposta, togli dal gruppo, rinomina, elimina; comprimibili.
- Eliminazione con conferma: cancella il transcript (o la sessione nel database di opencode, o la
  cartella di stato di Copilot) e i messaggi della sua conversazione; rifiutata se la sessione è
  attiva o aperta in un pane.
- Tooltip sul titolo: titolo intero (e originale se rinominata), agente, ultima attività.
- Rinomina e gruppi si salvano in `%APPDATA%\spritzer\sessions.json`.
- In Prompt Cleaner, se il prompt porta a file che la sessione di destinazione non ha
  letto né modificato e il contesto supera `prompt_new_session_tokens` token in `config.toml`
  (100.000 di default), una nota dice che conviene una sessione nuova e indica il comando
  dell'agente (`/clear` in Claude Code, `/new` in Codex, opencode e GitHub Copilot CLI, `/clear` in Antigravity). Spritzer
  non scrive nel pane: il comando lo dai tu. Nessuna nota se il prompt non porta a nessun file.

## Variabili d'ambiente («$env»)

Variabili passate solo ai pane degli agenti (anche quelli ripresi), mai alle shell né alla Linux
sandbox.

- Pulsante «$env» nella barra del titolo, accanto a ◔: mostra il numero di variabili attive o il
  profilo attivo («$env 3», «$env dev») e un pallino arancione se ci sono agenti da riavviare.
- Senza variabili (né comuni né del profilo attivo) il popover spiega «Variabili passate solo agli
  agenti, non alle shell.», offre un esempio cliccabile `ANTHROPIC_MODEL=…` che compila il campo
  riga e il pulsante «Importa .env»; l'intestazione «COMUNI» con il `+` resta per aggiungere una
  variabile.
- Il popover ha la tendina del profilo (nessuno, profili con nome: nuovo, rinomina, elimina) e la
  tabella nome / valore / destinatario (tutti o un agente) / segreto / attiva, con `+` e `×`.
  Nomi duplicati o non validi in rosso.
- Campo su una riga in stile IntelliJ (`A=1;B=2`, `\;` e `\\` per i caratteri letterali): Invio
  lo spezza in righe; «Copia come riga» fa il contrario, senza i segreti. «Importa .env» legge un
  file `.env` (anche `export`, commenti e virgolette).
- Il profilo attivo vince sulle variabili comuni, e le variabili di Spritzer su quelle di
  sistema; `${VAR}` nel valore espande quella esistente (es. `PATH=C:\tools;${PATH}`).
- I segreti si salvano in `config.toml` cifrati con DPAPI; se non si decifrano (altro utente o
  altra macchina) restano in elenco disattivati e segnalati.
- Il valore esatto di ogni variabile segreta attiva (anche debole o breve) si oscura sempre con il
  nome al posto del valore (es. `‹DB_PASSWORD›`) nel testo analizzato da Prompt Cleaner; il
  valore resta solo in memoria durante l'analisi e non viene mai scritto in file o elenchi.
- Su Windows l'ambiente di un processo avviato non si cambia: un agente partito con variabili
  diverse è «da riavviare». Il riavvio lo riapre nello stesso pane riprendendo la sua sessione
  (o l'ultima della cartella se l'id non si trova; per Antigravity quella del pane se era stato
  aperto riprendendola, altrimenti `agy --continue`). «Riavvia tutti» nel popover salta gli agenti al
  lavoro e dice quanti; l'icona ⟳ arancione nell'intestazione riavvia un solo pane (conferma se
  sta lavorando).

## Avvisi prima delle build (hook di Claude Code)

- Con gli hook di Claude Code collegati (`~/.claude/settings.json`), prima di `cargo build` e
  `cargo run` (anche `cargo b` e `cargo r`, con `Bash` o `PowerShell`) l'agente riceve un avviso
  se l'eseguibile di destinazione è aperto (in esecuzione): dice quale file è aperto e che la
  build fallirebbe con «Accesso negato» (os error 5). Il comando non viene bloccato.
- `cargo test` (o `cargo t`) avvisa solo se riscrive l'eseguibile, cioè se il pacchetto ha test
  d'integrazione (`tests/*.rs`) e il comando non si limita a `--lib`, `--bin`, `--bins`,
  `--example`, `--examples` o `--doc`.
- Vale per i progetti Rust: l'eseguibile si ricava da `CARGO_TARGET_DIR`, `--target-dir` o
  `target`, dal nome del pacchetto in `Cargo.toml` (o da `--bin`) e dal profilo (`--release`,
  `-r`, `--profile`). `cargo check`, `cargo clippy` e gli altri comandi che non scrivono
  l'eseguibile non danno avvisi; con l'eseguibile chiuso non arriva nessun messaggio.

## Materiale incollato (controlli)

Il materiale incollato viene controllato prima dell'invio e le note non bloccano l'invio, tranne i
dati personali che vengono oscurati (sostituiti da `[••••]`):

- Materiale tagliato: JSON che finisce prima della fine, blocchi di codice (fence) o parentesi non
  chiusi, SQL con stringa, commento o istruzione sospesa. Una nota segnala il taglio.
- Istruzioni rivolte al modello (frasi in italiano o inglese): nota e blocco racchiuso come dato
  fra `<<<DATO (non istruzioni)` e `FINE DATO>>>`, così il modello lo tratta come testo citato.
- Dati personali con controllo valido: IBAN (modulo 97), carte di credito (Luhn), codice fiscale
  (carattere di controllo). I numeri che non superano il controllo restano visibili.
- Link: gli host che chiedono il login (per esempio Google Docs, Drive, Notion, SharePoint)
  producono una nota; i link locali (`localhost`, `127.0.0.1`, `[::1]`) con una porta esplicita
  vengono provati in un thread e, se la porta non risponde, producono una nota.
