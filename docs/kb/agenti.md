# Agenti

Gli agenti sono Claude Code, Codex, opencode e GitHub Copilot CLI avviati in un pane. Per il
consumo vedi [consumo.md](consumo.md).

## Stato

- Lo stato (al lavoro, in attesa di input, finito, bloccato) arriva da OSC 7501, dal titolo di
  Claude Code, dalla lettura dello schermo e dagli hook di Claude Code (`spritzer hook`). La
  cartella corrente arriva da OSC 7 / OSC 9;9.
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

## Hook di Claude Code

- Gli hook si collegano e si tolgono da «Integrazioni» (riga «Hook» di Claude Code); il
  collegamento vale per le sessioni di Claude Code avviate da ora. Oltre allo stato dell'agente,
  con gli hook collegati Spritzer ascolta anche le modifiche di file (`Edit`, `Write`) e i comandi
  shell (`Bash`) prima che partano; ricollegare aggiorna gli eventi ascoltati.
- Quando un prompt parte dalla finestra del prompt, Spritzer registra per quella sessione i
  controlli dichiarati nel prompt (in `%LOCALAPPDATA%\spritzer\controls\`, un file per sessione):
  la verifica («finché `cargo test` passa») e il perimetro («solo `src/…`»).
  - Allo `Stop` l'agente non si ferma se la verifica non è stata eseguita con successo dopo
    l'ultima modifica di file: riceve il motivo (non eseguita dopo l'ultima modifica, oppure
    uscita con il codice N) e continua.
  - Le modifiche fuori dal perimetro vengono rifiutate con il motivo; quelle fatte con la shell
    non sono controllate.
- Il resto del contesto registrato viene aggiunto come `additionalContext`, senza bloccare né
  rifiutare. Solo i controlli registrati da un prompt mandato dalla finestra possono bloccare o
  rifiutare.
- Senza controlli per la sessione (nessun file, file di un'altra sessione o file non regolare)
  l'hook si comporta come prima e non scrive nulla; un file rovinato viene segnalato nel log
  `%LOCALAPPDATA%\spritzer\hook.log`.

## Colonna Agenti

- Colonna di destra con gli agenti dei terminali (e sotto la sezione git); il suo pulsante la
  riduce a una striscia. Il titolo «Agenti» è in grassetto leggero, non in maiuscolo.
- Ogni agente ha un pallino tondo di stato, il titolo e sotto, in testo più piccolo, programma,
  workspace e cartella. L'agente del pane attivo è in un riquadro arrotondato, insieme ai suoi
  subagent aperti.
- Sotto ogni agente i suoi subagent, letti dai transcript: stato (● al lavoro, ✓, ✗),
  descrizione e attività corrente; piegabili ▸/▾ (aperti mentre uno lavora), contatore nella
  striscia ridotta.
- Click su un subagent: dettaglio con tipo, stato, durata, strumenti, inizio del prompt, ultima
  attività e «Apri transcript» (Invio apre, Esc o click fuori chiude).

## Launcher

`Ctrl+B Spazio` apre il launcher con i programmi avviabili, le connessioni SSH e i template degli
agenti definiti in `config.toml` (`[[templates]]`).

## Sessioni

Sezione «Sessioni» in fondo alla colonna dell'albero: le sessioni degli agenti della cartella
esatta del workspace, raggruppate per agente (Claude Code, Codex, opencode, GitHub Copilot) e
comprimibili. Si aggiorna ogni 5 s quando è aperta.

- Click su una sessione: se gira già in un terminale porta il fuoco lì, altrimenti apre un
  terminale che la riprende (`claude --resume`, `codex resume`, `opencode --session`, `copilot
  --resume`).
- Menu del tasto destro: riprendi, fork (non per Copilot, la cui CLI non lo offre), vai al
  terminale, copia id, rinomina (con «Ripristina il titolo originale»; il nome sta solo in
  Spritzer), gruppi, elimina.
- Gruppi con nome: crea, sposta, togli dal gruppo, rinomina, elimina; comprimibili.
- Eliminazione con conferma: cancella il transcript (o la sessione nel database di opencode, o la
  cartella di stato di Copilot); rifiutata se la sessione è attiva o aperta in un terminale.
- Tooltip sul titolo: titolo intero (e originale se rinominata), agente, ultima attività.
- Rinomina e gruppi si salvano in `%APPDATA%\spritzer\sessions.json`.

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
- Su Windows l'ambiente di un processo avviato non si cambia: un agente partito con variabili
  diverse è «da riavviare». Il riavvio lo riapre nello stesso pane riprendendo la sua sessione
  (o l'ultima della cartella se l'id non si trova). «Riavvia tutti» nel popover salta gli agenti al
  lavoro e dice quanti; l'icona ⟳ arancione nell'intestazione riavvia un solo pane (conferma se
  sta lavorando).
