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
  con gli hook collegati Spritzer ascolta anche i comandi shell (`Bash` e `PowerShell`) prima che
  partano, per l'avviso sulle build; ricollegare aggiorna gli eventi ascoltati.
- Gli hook non bloccano mai l'agente e non rifiutano niente: aggiungono solo contesto
  (`additionalContext`), cioè i comandi finiti nei terminali e l'avviso prima delle build.
- Un collegamento fatto con una versione di prima resta valido: gli eventi che non servono più
  finiscono subito, senza scrivere niente.

## SmallMonk (analista)

L'analisi della prosa, dal riquadro di SmallMonk nella conversazione (vedi
[conversazioni.md](conversazioni.md#analizza-la-prosa)), usa una CLI fra Claude Code, Codex, opencode
e GitHub Copilot, scelta in Impostazioni › SmallMonk insieme a modello e ragionamento
(predefiniti Claude Code e Haiku; gli elenchi vengono letti all'avvio in `chat-models.json`). I
testi da analizzare vanno al fornitore dell'agente scelto.

- Il processo parte al primo click sul monaco di SmallMonk nella conversazione, uno per tutta
  l'app, in una cartella vuota di Spritzer (`%LOCALAPPDATA%\spritzer\smallmonk`): niente
  progetto, MCP né delega, nessuno strumento (ogni richiesta di permesso si rifiuta da sola). Il
  testo parte solo premendo «Analizza la prosa».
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
  disponibile e il riquadro di SmallMonk ne dice il motivo («Solo regole: …»).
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
- Sotto l'agente di un terminale ci sono i suoi subagent di Claude Code attivi, quelli al lavoro
  o in attesa di un permesso, letti dai transcript: stato (● al lavoro, ⚠ chiede un permesso),
  descrizione e attività corrente. Appena un subagent finisce (finito, fallito o interrotto) la
  sua riga sparisce dalla colonna. Click su uno: dettaglio con tipo, stato, durata, strumenti,
  inizio del prompt, ultima attività e «Apri transcript» (Invio apre, Esc o click fuori chiude);
  il dettaglio già aperto resta anche quando il subagent finisce.
- Sotto una conversazione ci sono le deleghe e i subagenti attivi che ha richiamato, al lavoro o
  in attesa di un permesso, con lo stesso ordine dell'elenco nella chat: prima chi aspetta un
  permesso, poi chi lavora. Appena un agente finisce (finito, fallito, rifiutato o interrotto) la
  sua riga sparisce dalla colonna; il resoconto resta nella sua scheda fra i messaggi. Ogni riga
  ha lo stato (● al lavoro, ⚠ chiede un permesso), il nome e, per una delega, motore e modello;
  per un subagente, tipo di agente e modello e l'ultimo passo (per esempio
  «Explore · claude-haiku-5-5 · Letto a.rs»). I subagenti avviati da un altro subagente non hanno
  una riga loro. Un click porta alla scheda nella conversazione. Nei pane dei delegati e dei
  subagenti non ci sono righe.
- Le righe si piegano con ▸/▾ e il numero accanto dice quante sono. Senza una tua scelta sono
  aperte finché c'è un agente attivo. Quando non ce ne sono non restano né la freccia né il
  contatore, neanche nella striscia ridotta; nella striscia ridotta il contatore compare solo se
  ci sono righe (oltre nove, «+»).
- Le deleghe non suonano a fine lavoro: avvisano (taskbar e suono di attesa) solo quando chiedono
  un permesso; la richiesta compare come scheda nella conversazione che ha delegato e, se aperto,
  nel pane del delegato.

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

## Variabili d'ambiente («$env»)

Variabili passate solo agli agenti, nei pane dei terminali (anche quelli ripresi) e nelle
conversazioni (delegati compresi), mai alle shell né alla Linux sandbox.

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
- Nei campi il testo lungo scorre con il cursore; si seleziona con `Maiusc`, col mouse o con un
  doppio click sulla parola; `Ctrl+X/C/V/A` e il menu del tasto destro tagliano, copiano, incollano
  e selezionano tutto.
- In una conversazione l'agente riceve le variabili nel suo processo e il modello ne riceve
  l'elenco con il primo messaggio e quando cambiano: nomi e valori, ma dei segreti solo il nome.
  Se le variabili cambiano, l'agente riparte da solo al messaggio successivo riprendendo la sessione
  (salvo che stia tenendo comandi in secondo piano).
- Nelle conversazioni le variabili con cui Spritzer protegge i permessi (per esempio
  `COPILOT_ALLOW_ALL` e la configurazione di opencode) non si possono cambiare da «$env».
- Il profilo attivo vince sulle variabili comuni, e le variabili di Spritzer su quelle di
  sistema; `${VAR}` nel valore espande quella esistente (es. `PATH=C:\tools;${PATH}`).
- I segreti si salvano in `config.toml` cifrati con DPAPI; se non si decifrano (altro utente o
  altra macchina) restano in elenco disattivati e segnalati.
- Il valore esatto di ogni variabile segreta attiva (anche debole o breve) si oscura sempre con il
  nome al posto del valore (es. `‹DB_PASSWORD›`) quando si usa «Pulisci» o «Analizza la prosa»; il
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
