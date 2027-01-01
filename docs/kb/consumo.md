# Consumo degli agenti

## Pannello consumo

`Ctrl+B u` o il pulsante ◔ nella barra del titolo.

- Claude Code: limiti delle 5 ore e settimanali e costi, dal bridge statusLine e dai transcript.
- Codex: dai rollout JSONL, con i prezzi del listino OpenAI.
- opencode: token e costo per giorno e modello dal database locale, sessioni attive.
- GitHub Copilot CLI: token e costo stimato a prezzi API dagli eventi locali, sessioni attive.
- Titolo «Consumo agenti» in grassetto leggero con un filo sotto, sezioni per agente con il nome
  in maiuscolo piccolo, barre dei limiti arrotondate, piede con i tasti sotto un filo sottile.
- Piano Claude (Automatico, Pro, Max 5x, Max 20x, API) e piano Codex (Plus, Pro, API) nelle
  impostazioni: percentuale del budget usata e tempo al reset, adattati al piano.
- Il bridge statusLine di Claude Code (`spritzer statusline`), che legge i limiti reali, si
  attiva dalla categoria «Integrazioni» delle impostazioni (vedi
  [aspetto-e-impostazioni.md](aspetto-e-impostazioni.md)).

## Barra del consumo

Barra in basso con il consumo dell'agente nel pane selezionato; cambia col pane e si nasconde se
il pane non esegue un agente. Si mostra o nasconde dalle impostazioni.

- Per tutti gli agenti (Claude Code, Codex, opencode, GitHub Copilot CLI) il contesto è quello
  della sessione attuale: token dell'ultima chiamata e, quando la finestra del modello è nota,
  barretta «usato / finestra» con la percentuale. Se la finestra non è nota si mostrano solo i
  token usati, senza barretta né percentuale.
- Claude Code e Codex: contesto, costi, limiti.
- La barra segue tutto ciò che cambia il contesto, non solo i messaggi:
  - conversazione nuova, `/clear` e `/new`: contesto a zero sulla finestra del modello, costo
    azzerato; i limiti restano perché sono dell'account;
  - `/compact` e compattazione automatica: il contesto che resta dopo il riassunto;
  - cambio di modello: la finestra del modello nuovo;
  - sessione ripresa: il contesto dell'ultima risposta.
- Nelle conversazioni la barra c'è sempre, anche prima del primo messaggio. I limiti sono gli
  ultimi detti in una qualunque conversazione con lo stesso agente; quelli di un periodo già
  ricominciato spariscono. Claude Code dice quanto contesto occupa anche quando parte, dopo
  `/compact` e quando cambia il modello. Con gli altri agenti vale ciò che comunicano loro, e la
  finestra di un modello mai usato può mancare fino alla prima risposta.
- Claude Code in un terminale: dopo `/compact` e fino alla risposta seguente il contesto è una
  stima (istruzioni e strumenti, più ciò che resta dei messaggi). Dopo `/clear` è zero, sulla
  finestra dell'ultimo modello usato in quel pane.
- Codex, opencode e Copilot CLI in un terminale scrivono la sessione nuova solo al primo messaggio:
  dopo il loro `/new` la barra resta su quella di prima fino ad allora.
- opencode: contesto, modello `provider/id`, token della sessione senza la cache (input, output e
  ragionamento), cache a parte e costo registrato dalla sessione. La sessione segue il pane: se
  opencode è stato avviato con `--session` si usa quella, altrimenti la più recente della
  cartella. La finestra del modello viene dal catalogo locale di opencode, dalla configurazione
  o dalla tabella dei modelli noti.
- GitHub Copilot CLI: contesto dell'ultima chiamata rispetto alla finestra del modello (128k se
  la sessione non la indica), modello, token e richieste premium della sessione, senza costo in
  dollari (quello stimato resta nel pannello consumo). I dati vengono da
  `%COPILOT_HOME%\session-state\<id>\events.jsonl` (default `%USERPROFILE%\.copilot`), dalla
  sessione più recente della cartella del pane; se la sessione ha i record per chiamata si
  contano quelli, altrimenti si usa il riepilogo di fine sessione contando solo le differenze
  fra un riepilogo e il successivo.
- L'agente viene riconosciuto anche quando è avviato dentro una shell: oltre a OSC 7501,
  programma di avvio e titolo, si guardano i processi discendenti del pane (`opencode`, `copilot`,
  `claude`, `codex`). Se l'agente è riconosciuto ma la sessione non si trova ancora, la striscia
  dice «nessuna sessione trovata per questa cartella».
- La sessione di Claude Code è quella del pane anche con più sessioni nella stessa cartella
  (trovata dai processi del pane, poi da hook e statusLine).

## Ripartizione del contesto

Nel riquadro di dettaglio il contesto si divide in istruzioni/tool (più memoria e primo messaggio
per Claude Code), messaggi e spazio libero, con le voci stimate segnate da `~`; senza finestra
nota non c'è la voce «libero» né percentuali. Per Codex, opencode e GitHub Copilot CLI
istruzioni, tool e primo messaggio sono stimati dalla prima chiamata, poi i messaggi e lo spazio
libero.

Per Claude Code come `/context`: system prompt, tool, MCP, memoria, messaggi e spazio libero.

La quota di memoria (CLAUDE.md, CLAUDE.local.md, .claude/CLAUDE.md e MEMORY.md) e il primo
messaggio sono stimati dai caratteri con rapporti calibrati per tipo di testo (prosa e Markdown
italiano, codice, output di comandi), vicini ai conteggi che mostra `/context`. La stima dei token
dello stesso testo serve anche al costo del messaggio nella conversazione. Le voci stimate sono segnate con `~`.

## Costo di un prompt

Il costo si legge nella moneta con cui si paga l'agente di destinazione: percentuale del limite
di 5 ore con un abbonamento a Claude Code o Codex (accanto a quella già consumata), dollari con
una chiave API, richieste premium con GitHub Copilot CLI, dollari o token del provider con
opencode secondo il provider configurato. Comprende la rilettura del contesto della sessione
dalla cache, che con un contesto grande pesa più del testo del prompt. Il rapporto fra variazione
della percentuale e token consumati si stima dallo storico, con un intervallo di previsione.
Un importo maggiore di zero ma più piccolo di un millesimo si scrive «meno di 0,001», mai 0.
## Budget di costo del prompt

- Limiti per workspace, nella moneta dell'agente, salvati in `layout.json` (`budget.max_prompt` e
  `budget.max_session` del workspace): costo massimo di un singolo prompt e di una sessione.
- Si impostano da **Impostazioni del workspace › Limiti di costo** (ingranaggio sulla riga del
  workspace): «Costo massimo per prompt» e «Costo massimo per sessione», vuoto = nessun limite.
- Nella chat la stima compare accanto ai tasti del riquadro SmallMonk, con token del testo,
  contesto riletto dalla cache, agente, modello e costo (vedi
  [conversazioni.md](conversazioni.md#smallmonk)). Limiti e contatore valgono per ogni invio dalla
  chat, anche a riquadro chiuso: invio, «Invia ora», messaggio in coda riscritto e testo scritto
  nel pane di un delegato (con il costo della sua conversazione). Le risposte alle schede
  dell'agente (permessi, domande) non sono messaggi e non si controllano.
- Un messaggio in coda già controllato o confermato con «Invia comunque» non si richiede di
  nuovo quando parte; riscriverlo o toglierlo dalla coda ne sostituisce o restituisce il costo.
  Rinunciando mentre lo si riscrive, il testo resta in modifica.
- Prima dell'invio il costo stimato si confronta con i limiti (per la sessione si somma a quanto
  già speso): sotto i limiti si invia, sopra si avvisa e si blocca salvo «Invia comunque»
  confermato. Uguale al limite passa.
- Senza stima disponibile non si blocca nulla. Il contatore della sessione si aggiorna dopo ogni
  invio riuscito e torna a zero con una nuova sessione (`/new` nella chat).
