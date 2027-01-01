# Conversazioni con gli agenti

Una conversazione è una chat con un agente dentro un pane, al posto del terminale: i messaggi in
alto, il campo per scrivere in basso.

## Aprire una conversazione

- `Ctrl+B g`, «Nuova conversazione» nel menu `▾` o nel launcher (`Ctrl+B Spazio`). La scorciatoia
  si cambia in `config.toml` con l'azione `new-chat`.
- Si apre nella cartella del workspace.
- Una sessione ripresa (da «Sessioni», da `/resume`, da un terminale o al riavvio dell'app) si
  legge senza fermare la finestra: il pane mostra «Caricamento…», ciò che scrivi intanto nel
  campo resta e si può inviare appena la lettura finisce.
- Quando un agente deve chiudersi prima di ripartire (variabili `$env` cambiate, passaggio al
  terminale) la finestra non aspetta: il messaggio parte appena il processo vecchio è finito.
- L'agente di una conversazione parte con il primo messaggio. In una cartella fidata, se Spritzer
  non ne conosce ancora i modelli (nemmeno dopo la lettura fatta all'avvio, vedi
  [Modello, ragionamento e permessi](#modello-ragionamento-e-permessi)), parte appena si apre una
  conversazione nuova, senza mandare niente. Riaprire l'app con molte conversazioni non avvia i
  loro agenti. Se l'agente si chiude, riparte con il messaggio dopo e riprende la sessione.
- Una sessione già esistente si apre in conversazione dalla sezione Sessioni (vedi sotto).
- Se l'agente non parte, l'errore appare fra i messaggi e si può riscrivere.

## La schermata «Nuova conversazione»

Finché non c'è nessun messaggio, sopra il campo si vede la schermata; si può scrivere subito.

- **Agente**: quelli che hanno un motore per le conversazioni (Claude Code, Codex, GitHub Copilot,
  opencode e Antigravity), con «installato» o «non installato» e, se si conosce, il comando per
  installarlo.
- **Modello iniziale** e **ragionamento** (nelle cartelle fidate): aprono gli stessi elenchi delle
  tendine sotto il campo.
- **Agenti del progetto** (nelle cartelle fidate): quelli definiti in `.spritzer/agents.json`, con
  l'interruttore, il motore, il modello e l'obiettivo; si aggiungono, modificano ed eliminano da
  qui (vedi sotto).
- Agente, modello, livello e modalità dei permessi sono quelli dell'ultima conversazione usata nel
  workspace (l'ultima in cui si è mandato un messaggio o scelto da una tendina). Se quel modello non
  c'è più, un avviso lo dice e si usa quello predefinito dell'agente.
- **Ultime conversazioni**: le ultime cinque sessioni di Claude Code della cartella. Un click la
  riprende in questo pane, con i messaggi salvati o quelli della cronologia di Claude Code; se è
  già aperta in un altro pane si va lì. Ciò che è scritto nel campo resta.
- La rotella scorre. Con il campo vuoto `Tab` e `Shift+Tab` passano da un punto all'altro, `Invio`
  lo preme ed `Esc` lo lascia.

### Agenti del progetto

Sotto «Modello iniziale», nelle cartelle fidate, c'è l'elenco «Può delegare agli agenti del
progetto (.spritzer/agents.json)». Un progetto senza questo file non delega agli agenti configurati,
e non esistono agenti personali: gli agenti che compaiono in questo elenco sono quelli scritti nel
progetto. In più, se l'utente chiede esplicitamente di delegare a un motore o a un modello (per
esempio «delega a opencode con deepseek/deepseek-flash»), la conversazione può avviare un agente al
volo senza passare da questo file (vedi «Delegare a un agente del progetto»).

- Il file sta in `.spritzer/agents.json` nella cartella del progetto. Ogni agente ha un `name`, un
  `engine` (`claude`, `codex`, `copilot`, `opencode` o `antigravity`), un `goal` (che cosa fa e
  quando passargli il lavoro) e, facoltativi, `model` ed `effort`. Permessi, comandi, argomenti e
  variabili non sono ammessi: i campi sconosciuti si segnalano e si ignorano, il resto dell'agente
  resta valido. Nomi uguali (senza badare alle maiuscole) non si possono ripetere; si accettano al
  massimo 50 agenti, con nome fino a 64 caratteri e obiettivo fino a 2000.
- Ogni agente dell'elenco ha un interruttore (spento vuol dire che non viene usato in questa
  conversazione), il nome, il motore con modello e ragionamento e l'obiettivo sotto. Cliccando
  l'interruttore si accende o si spegne. Gli interruttori accesi sono quelli dell'ultima
  conversazione del workspace (si salvano in `layout.json`); un agente nuovo parte acceso.
- **Aggiungi agente** apre un modulo con Nome, Motore, Modello, Ragionamento e Obiettivo; **Modifica**
  e **Elimina** sono sotto ogni agente accettato. Modello e Ragionamento si scelgono da un elenco
  (Predefinito, oppure quello che l'agente ha dichiarato: si può anche scrivere un valore a mano);
  cambiando motore, modello e ragionamento scelti per l'altro si azzerano. **Salva** scrive solo i
  campi cambiati e lascia come stavano formattazione, campi sconosciuti e gli altri agenti; **Annulla**
  o `Esc` chiude senza scrivere. Eliminare chiede conferma e toglie l'agente dal file.
- Il file si può scrivere a mano. Un agente con un errore viene ignorato e segnalato con la riga e
  il motivo, ma gli altri restano validi. Se il file intero non si legge (JSON non valido, troppo
  grande, non UTF-8, oppure `.spritzer/agents.json` è un collegamento che porta fuori dal progetto
  o non è un file) non si vedono agenti e Spritzer non lo riscrive dal modulo; va corretto a mano.
  Se il file è cambiato fuori da Spritzer mentre il modulo era aperto, il salvataggio si rifiuta
  invece di sovrascriverlo.
- **Fiducia negli agenti**: un agente non scritto da Spritzer su questo computer, o cambiato da
  allora (per esempio con un `git pull`), non viene usato: compare come «Agente da accettare», con
  tutti i suoi campi e i pulsanti **Accetta** ed **Elimina**. L'accettazione vale solo per quella
  cartella e ricorda l'impronta del contenuto dell'agente in
  `%APPDATA%\spritzer\accepted-agents.json`. Se l'agente cambia ancora, va accettato di nuovo; gli
  agenti salvati dal modulo qui sono già accettati, eliminato un agente la sua accettazione si
  dimentica. Per delegare servono anche la fiducia nella cartella (vedi sotto) e l'interruttore
  acceso.

### Fiducia nella cartella

Gli agenti avviati da Spritzer non mostrano la propria domanda di fiducia, e un progetto può far
eseguire comandi sul computer con gli hook e i server MCP. Per questo, alla prima conversazione in
una cartella, la schermata chiede «Ti fidi di questa cartella?».

- Prima di «Sì, mi fido» nella cartella non parte nessun processo dell'agente, né per un messaggio
  né per leggere l'elenco dei modelli (la lettura all'avvio avviene in una cartella vuota di
  Spritzer, non nel progetto). Un messaggio scritto resta nel campo.
- In una conversazione riaperta o ripresa la domanda compare sotto i messaggi, che restano
  leggibili, al primo gesto che ha bisogno dell'agente: un messaggio, `/`, un'immagine allegata o
  una tendina.
- Dopo «No» non parte nulla; «Sì, mi fido» resta lì per cambiare idea.
- La risposta vale solo per quella cartella: non per le sottocartelle né per quelle che la
  contengono. Collegamenti e giunzioni valgono per la cartella a cui portano.
- Si salva in `%APPDATA%\spritzer\trusted-folders.json`, mai nel progetto; la configurazione di
  Claude Code non si tocca. Se il file non si legge, nessuna cartella è fidata.
- Per ritirare un «sì»: tasto destro sull'intestazione di una conversazione, «Non fidarti più di
  questa cartella». Gli agenti delle conversazioni aperte in quella cartella si fermano subito, il
  turno in corso risulta interrotto e la coda resta ferma. I terminali non sono toccati.
- Una cartella che non si può verificare (cancellata o non raggiungibile) non si può rendere fidata.

## Il pane

- Si comporta come un terminale: tab, split, zoom, scambio, trascinamento, background, rinomina e
  chiusura con gli stessi tasti e menu. Nelle tab ha l'icona di un fumetto.
- L'intestazione mostra pallino dello stato, agente, titolo, stato, riduci a icona e chiudi. Il
  titolo è quello dato dall'agente o, finché manca, la prima riga del primo messaggio; il nome
  scelto dall'utente vince su entrambi.
- Stati: al lavoro, in attesa (l'agente aspetta una risposta), finito, errore. Compaiono anche nella
  tab, nella barra di stato e nella colonna Agenti, con gli stessi suoni e lampeggi della barra
  delle applicazioni degli agenti nei terminali (vedi [agenti.md](agenti.md)).
- Chiudere una conversazione con l'agente al lavoro, o in attesa di una risposta, chiede conferma.
- La barra del consumo mostra contesto e limiti comunicati dall'agente, già prima del primo messaggio,
  e segue anche `/clear`, `/compact` e i cambi di modello (vedi
  [consumo.md](consumo.md#barra-del-consumo)). A differenza di quella dei terminali non apre un
  dettaglio.
- Le conversazioni possono avere un tema e una grandezza del testo propri (impostazioni, vedi
  [aspetto-e-impostazioni.md](aspetto-e-impostazioni.md)). Il tema vale per tutto il pane,
  intestazione compresa.

### Agente a riposo

Per liberare memoria, l'agente di una conversazione ferma da 5 minuti si spegne. Il pane e i
messaggi restano come sono: al messaggio successivo l'agente riparte da solo e riprende la
sessione. Non si spegne se:

- sta lavorando o aspetta una risposta;
- ha un passo o un subagente ancora in corso, o una delega;
- ha comandi in secondo piano non ancora finiti o, con Claude Code, ha programmato sveglie nella
  sessione;
- nel campo c'è del testo o un allegato;
- la sessione non si può riprendere.

## Messaggi

- I messaggi dell'utente stanno in un riquadro, con gli allegati per nome. Le risposte sono in
  Markdown: titoli, elenchi, tabelle, link, codice colorato, diagrammi Mermaid, immagini e
  sezioni `<details>` che si aprono e chiudono con un click sul titolo. Il testo appare mentre
  arriva, con un cursore in fondo; un diagramma ancora incompleto resta testo finché non è finito.
- Si vedono le immagini che stanno su un disco del computer (un percorso relativo parte dalla
  cartella dell'agente). Quelle remote, incorporate nel testo o su una cartella di rete non si
  caricano da sole, per sicurezza: resta il loro link. Un'immagine alta si vede rimpicciolita.
- Un click su un diagramma o su un'immagine lo apre in una scheda del visore immagini, nel pannello
  dell'editor, con zoom, minimappa e trascinamento (vedi [editor.md](editor.md#immagini)). Se
  l'immagine è dentro un link si segue il link. La scheda di un diagramma non si ritrova alla
  riapertura di Spritzer.
- Ogni cosa che fa l'agente è una riga con l'esito a destra: «Letti cart.ts, discounts.ts · 90
  righe», «Eseguito npm test · 27 test passati · 3,1 s». I passi vicini stanno in una riga sola,
  chiusa finché non la si apre: se sono di tipo diverso, o comandi o strumenti diversi, la riga ne dà
  il conteggio («2 letture · 5 comandi · 1 ricerca»), con il passo in corso o quanti sono falliti.
  I ragionamenti fra un passo e l'altro non spezzano la riga: aperta, si leggono al loro posto. Un
  click apre la riga; in una riga con
  più passi ognuno ha la sua, che si apre a sua volta se ha altro da mostrare: comando intero,
  parametri e uscita (le ultime 200 righe, al massimo 16 KB). Le modifiche ai file con il loro
  riquadro non entrano nel conteggio.
- Mentre l'agente ragiona, sotto l'ultimo messaggio l'arancia del logo si spreme in un calice,
  diventa spritz e torna logo, in pixel art; accanto ci sono un verbo napoletano («Geoliering…»,
  «Sfogliatelling…») e da quanto sta ragionando («7 s»). Il verbo cambia a ogni ragionamento, senza
  ripetere gli ultimi otto, ed è uguale in ogni lingua; non c'è un'impostazione. Con «Effetti di
  animazione» di Windows spento il disegno resta fermo sullo spritz pronto. Mentre l'agente risponde
  o usa strumenti non c'è. Poi resta la riga «Ragionamento 12 s», che si apre se l'agente ne ha dato
  il testo.
- Ogni file modificato ha un riquadro con nome, righe aggiunte e tolte e differenze. Nasce
  chiuso, qualunque sia il numero di righe: un click lo apre e resta come lo si è lasciato. Mostra
  al massimo 1000 righe.
- Un click sul nome di un file lo apre nell'editor (nel riquadro di una modifica, alla prima riga
  cambiata). «Apri diff» apre la vista diff del file rispetto a git; in un pane stretto non c'è.
  Da qui non si annullano le modifiche.
- I link del testo: le pagine web si aprono come quelle dei terminali (browser interno o di
  sistema), i file del progetto nell'editor, anche con la riga (`src/cart.ts:12`,
  `src/cart.ts#L12`). Altri tipi di link non si aprono.
- La grandezza del testo è quella dei terminali, se non si è scelta una propria: con una
  conversazione a fuoco `Ctrl+=` e `Ctrl+-` cambiano solo il testo delle conversazioni e `Ctrl+0`
  lo riporta a quello dei terminali.
- La rotella, la barra a destra e `Shift+PgSu`/`Shift+PgGiù` scorrono. In fondo il pane segue i
  messaggi nuovi; se si è risaliti resta fermo dov'è e compare «Vai in fondo». Aprire una riga la
  lascia dov'è. Codice, tabelle e differenze larghe scorrono di lato con la loro barra, la rotella
  orizzontale o `Shift`+rotella.
- Con la tastiera: `Alt+↑` e `Alt+↓` passano da un punto all'altro (righe e sezioni da aprire,
  file, link, immagini),
  `Alt+Invio` lo attiva, `Alt+Fine` va in fondo. Con il campo vuoto valgono anche `Invio` per
  attivarlo, `Tab` e `Shift+Tab` per spostarsi ed `Esc` per tornare al campo; se nel campo c'è del
  testo questi tasti restano suoi, ed `Esc` con l'agente al lavoro lo interrompe. Scrivere o cliccare
  nel campo toglie il punto scelto.
- Domande e piani compaiono fra i messaggi quando hanno avuto risposta; prima stanno nella scheda.

### Subagenti

Un subagente avviato dall'agente ha una scheda sua, con il nome del compito e, accanto, il tipo di
agente e il modello con cui lavora (per esempio «Explore · claude-haiku-5-5»). Gli stessi compaiono
nell'elenco degli agenti, nella colonna AGENTI e nel pane che segue il subagente.

- Si mostra solo quello che il motore dichiara. Claude Code dice tipo e modello (il modello
  appena il subagente risponde la prima volta), Codex il modello, opencode il tipo e, quando lo
  manda, il modello.

- Chiusa, mentre lavora, mostra lo stato, la durata, il numero di passi e che cosa sta facendo, con
  i pulsanti **Allarga** e **Apri in un pane**.
- **Allarga** (o un click sull'intestazione) la espande lì dov'è: le prime tre righe del compito
  (intero nel pane), passi e testi del subagente, dal vivo. **Riduci** la richiude.
- **Apri in un pane** lo segue in un pane accanto, in sola lettura: non c'è il campo per scrivere.
  Se è già aperto ci porta. Chiudere quel pane non ferma il subagente; il pane si chiude con la
  conversazione che lo ha avviato e non si ritrova alla riapertura di Spritzer.
- A lavoro finito resta una riga con l'esito (finito, fallito, rifiutato, interrotto), la durata e
  il numero di passi; si può sempre riaprire.
- I passi di un subagente avviato da un altro subagente stanno nella stessa scheda.
- Passi e testi dal vivo arrivano da Claude Code e Codex. Gli altri agenti non mandano gli
  aggiornamenti dei loro subagenti: la scheda può restare senza passi.

### Cercare, selezionare, copiare

- `Ctrl+Shift+F` apre la barra di ricerca dei terminali: evidenzia le occorrenze in messaggi,
  passi e diff di tutta la conversazione, `Invio` e le frecce passano da una all'altra. Le righe
  richiuse che ne nascondono una si aprono, e tornano com'erano chiudendo la barra (`Esc`).
- Si seleziona trascinando, anche attraverso più messaggi (oltre il bordo il registro scorre);
  doppio click per una parola, `Shift`+click per allungare, `Ctrl+Shift+A` per tutta la
  conversazione. La selezione resta mentre arriva altro testo.
- `Ctrl+C`, `Ctrl+Shift+C` o il tasto destro copiano il testo selezionato come si legge. Con la
  selezione nel registro quella del campo sparisce, e viceversa.
- Passando il mouse su una risposta, un blocco di codice o un diagramma compare «Copia»: la
  risposta si copia come Markdown, il codice senza recinti, del diagramma il sorgente. Non c'è
  un'esportazione su file.

## Permessi, domande e piani

Quando l'agente aspetta l'utente, sopra il campo compare una scheda al posto della riga di stato. Se
le richieste sono più d'una si risponde a una alla volta («Richiesta 1 di 3»). In queste schede il
testo da approvare resta tutto visibile: niente diagrammi disegnati, immagini o sezioni chiuse.

- **Permesso**: il comando, le differenze dei file o l'indirizzo per intero, il motivo e la cartella.
  `1` consente, `2` consente sempre, `3` consente tutto, `Esc` rifiuta.
- **Domanda**: si sceglie con un click o con `1`-`9`. Se si possono scegliere più risposte, `Invio` o
  «Rispondi» conferma. Con più domande si va avanti una alla volta e si può tornare indietro. `Esc` non
  risponde.
- **Piano**: `1` approva e accetta le modifiche ai file, `2` approva e chiede ogni volta, `Esc`
  continua a pianificare. Accanto ai link è scritto dove portano. Un piano con parti che impaginate
  non si vedrebbero (commenti o tag HTML, immagini) si legge com'è scritto.
- Scrivere nel campo e premere `Invio` risponde con parole proprie: per una domanda è la risposta, per
  un permesso o un piano è un rifiuto con l'indicazione di che cosa fare. Il testo del permesso
  rifiutato resta fra i messaggi.
- Una risposta non porta immagini: se nel campo ce ne sono, restano lì per il prossimo messaggio. Un
  messaggio di sole immagini e un comando dell'agente (`/review`) non sono risposte: vanno in coda.
- I tasti valgono solo a campo vuoto, allegati compresi. Nel primo mezzo secondo la scheda non accetta
  né tasti né click, anche quando prende il posto di un'altra o quando si torna alla finestra. Tenere
  premuto un tasto risponde una volta sola.
- Con il menu `/` o `@`, una tendina o la ricerca aperti i tasti sono loro; dopo averli chiusi per la
  tastiera riparte il mezzo secondo.
- Cambiare la modalità dei permessi non risponde alla richiesta aperta. Con Claude Code «Accetta le
  modifiche» e «Automatica» partono dopo la risposta.
- In un pane basso la scheda prende il posto di cose da fare, coda e messaggi. Un testo più lungo del
  pane scorre con la rotella o con `PgSu`/`PgGiù`, i pulsanti restano fermi. Se la scheda non ci sta
  comunque non si può rispondere e la riga di stato chiede di ingrandirlo.
- I caratteri di controllo, invisibili o che cambiano il verso di lettura sono scritti per esteso,
  come `⟨U+202E⟩`.

«Consenti sempre» vale solo per quella conversazione, e la scheda dice che cosa copre:

- per i comandi di compilazione e di prova più comuni (`npm test`, `npm run …`, `cargo build`,
  `cargo test`, `go test`, `dotnet test`…) il comando con altri argomenti; per gli altri solo il comando
  identico. Sempre nella stessa cartella;
- fra gli argomenti in più non passano opzioni che possono avviare altri programmi, percorsi fuori
  dalla cartella e caratteri jolly: in quei casi la scheda ricompare;
- non c'è per i comandi concatenati, con redirezioni, variabili, sostituzioni o caratteri invisibili,
  né dopo che l'agente ha cambiato cartella con `cd`, né per un comando fuori dalla sandbox;
- per i file copre quei file, per le pagine il sito, per gli altri strumenti lo strumento con
  qualsiasi parametro.

«Consenti tutto» (`3` o il pulsante) consente la richiesta corrente e salta tutte le richieste di
permesso successive dell'agente in quella conversazione, anche se sono comandi concatenati o fuori
dai casi di «Consenti sempre»: non chiede più e non crea regole. Si accende anche dalla tendina dei
permessi, e da lì si spegne. Domande e piani restano schede da
rispondere normalmente. Vale solo per la conversazione aperta e non sopravvive alla riapertura:
come «Consenti sempre», si torna a chiedere. Nella chat delegante vale anche per le richieste di
permesso riportate del delegato; nel pane del delegato vale solo per quella delega.

## Modello, ragionamento e permessi

Sotto il campo, a sinistra del pulsante, ci sono le tendine, a forma di pillola. Si cambiano anche a metà
conversazione e la scelta vale dal messaggio dopo; con Claude Code la modalità dei permessi vale
subito, anche sul turno in corso.

- **Permessi**: «Chiede sempre», «Accetta le modifiche», «Pianifica» e, se l'agente la prevede,
  «Automatica». In fondo c'è «Consenti tutto», con ogni agente: è lo stesso della scheda di una
  richiesta (vedi [Permessi, domande e piani](#permessi-domande-e-piani)), si può accendere prima
  di scrivere e da «Pianifica» passa a «Chiede sempre» consentendo da solo. Finché è acceso la
  tendina dice «Consenti tutto» in un colore d'avviso; scegliere un'altra voce lo spegne. Non vale
  alla riapertura né per una conversazione cominciata con `/new`.
- **Modello**: l'elenco è quello che dichiara l'agente, con il fornitore a destra. Con più di 10
  voci c'è il campo di ricerca: si scrive per filtrare, `↑` e `↓` scorrono, `Invio` sceglie, `Esc`
  chiude.
- **Ragionamento**: i livelli del modello scelto. Se il modello non ne ha, la tendina non c'è.

All'avvio Spritzer legge in secondo piano i modelli e i comandi `/` di tutti gli agenti installati e li ricorda
fra un avvio e l'altro: le tendine sono pronte subito, con l'ultimo elenco conosciuto, che si
aggiorna quando arriva quello nuovo. Se l'agente della conversazione non è ancora partito, aprire
una tendina lo avvia per farsi dare gli elenchi (se non può partire, o la cartella non è fidata,
non compare nessun errore). Se non c'è ancora un elenco compare «Elenco non ancora disponibile»,
che si riempie da sé; se l'agente ha risposto senza dichiararne, «L'agente non dichiara modelli da
scegliere». In un pane stretto i nomi si accorciano.

## Con Codex

Nella schermata «Nuova conversazione» Codex compare fra gli agenti, con «installato» o
«non installato» (in PowerShell si installa con `npm install -g @openai/codex`) e con i suoi modelli
e livelli di ragionamento.

Serve Codex 0.179.0 o successivo, già installato e con l'accesso fatto: con una versione più vecchia
la conversazione lo dice e non parte. L'accesso si fa nel terminale con `codex login`; se manca o è
scaduto la conversazione dice di usarlo. Il comando è quello delle impostazioni (`codex_command`).

| Permessi | Cosa fa Codex |
|---|---|
| Chiede sempre | chiede per ogni comando e per ogni modifica; ciò che si consente può scrivere solo nella cartella della conversazione |
| Pianifica | legge da solo e propone un piano da approvare; chiede per il resto |
| Automatica | modifica i file della cartella ed esegue comandi al suo interno senza chiedere; chiede per uscirne o per usare la rete |

- «Accetta le modifiche» non c'è, perché Codex non sa accettare le modifiche e chiedere per i
  comandi: se era scelta diventa «Chiede sempre».
- L'accesso completo non esiste e la configurazione di Codex non lo riattiva. Valgono invece i
  comandi che l'utente ha già consentito per sempre in Codex (`rules`), i suoi hook e gli strumenti
  MCP che ha segnato come approvati.
- Un comando consentito che fallisce per i limiti della cartella può chiedere di ripetersi senza
  limiti: è una richiesta a parte, che «consenti sempre» non copre.
- Le skill di Codex sono nel menu `/`. Ci sono anche `/compact`, `/review` (rilegge le
  modifiche non committate, senza toccare i file) e `/init` (scrive `AGENTS.md`); una skill con lo
  stesso nome vince. `/status`, `/theme` e `/logout` funzionano solo nel terminale.
- Se Codex chiede un dato riservato, come una password, la richiesta è rifiutata e la conversazione
  dice di aprirlo nel terminale.
- La sessione è una normale sessione di Codex: si ritrova anche con `codex resume`.

## Con opencode

Nella schermata «Nuova conversazione» opencode compare fra gli agenti, con «installato» o
«non installato» (in PowerShell si installa con `npm install -g @opencode/cli`) e con i suoi
modelli, livelli di ragionamento e modalità. Serve opencode 2.6.4 o successivo, già installato e con
l'accesso fatto con `opencode auth login`: con una versione più vecchia la conversazione lo dice e
non parte; se l'accesso manca o è scaduto dice il comando da usare. Il comando è quello delle
impostazioni (`opencode_command`).

| Permessi | Cosa fa opencode |
|---|---|
| Chiede sempre | chiede per ogni comando, modifica, pagina web e strumento MCP, anche se le sue regole lo consentono o se nel terminale si era scelto «sempre»; i suoi divieti restano divieti |
| Accetta le modifiche | accetta da sé le modifiche ai file dentro la cartella della conversazione; chiede lo stesso per i file fuori, per quelli in cartelle o con nomi che cominciano con un punto (`.git`, `.env`) e per `opencode.json` |
| Pianifica | usa l'agente «plan» di opencode; vale dal messaggio dopo |

- I file di configurazione di opencode non cambiano: Spritzer gli passa le sue regole solo per il
  processo della conversazione (in `%LOCALAPPDATA%\spritzer\agents\opencode.json`). L'opencode dei
  terminali resta com'è.
- Leggere, cercare nel progetto e avviare un subagente seguono le regole di opencode; anche il
  subagente chiede prima di comandi e modifiche.
- I comandi del menu `/` sono quelli dichiarati da opencode (`/init`, `/review`, `/compact`…).
- Se si rifiuta un permesso scrivendo cosa fare invece, l'indicazione arriva a opencode appena si
  ferma, nello stesso turno.
- Se opencode modifica un file senza aver chiesto, la conversazione si ferma con un errore. Succede
  se la configurazione globale di opencode permette di modificare i file senza chiedere.
- Un comando dell'agente con `--auto`, che salta i permessi, non parte.
- La sessione è una normale sessione di opencode: si ritrova anche con `opencode --session <id>`.

## Con Antigravity

Nella schermata «Nuova conversazione» Antigravity compare fra gli agenti, con «installato» o
«non installato» (senza comando di installazione, come GitHub Copilot: si scarica dal sito di
Antigravity) e con i suoi modelli, livelli di ragionamento e modalità. Serve Antigravity CLI 1.6.3
o successivo (`agy`), già
installato e con l'accesso fatto in `agy` (`agy login`): con una versione più vecchia la
conversazione lo dice e non parte; se l'accesso manca o è scaduto dice cosa usare. Il comando è
quello delle impostazioni (`antigravity_command`).

| Permessi | Cosa fa Antigravity |
|---|---|
| Chiede sempre | modalità «Default» di `agy`: chiede per comandi e modifiche secondo le sue regole di permesso |
| Accetta le modifiche | modalità «Accept edits»: approva da sé le modifiche ai file nella cartella; per i comandi chiede |
| Pianifica | modalità «Plan»: studia e propone un piano prima di eseguire |
| Automatica | modalità «Auto», se `agy` la offre: approva modifiche e comandi sicuri, chiede per le azioni irreversibili |

- Spritzer avvia `agy acp` così com'è: usa la configurazione e le credenziali gestite da `agy`, non
  le legge e non modifica `settings.json`. Valgono quindi le regole `allow`, `deny` e `ask` già
  impostate in Antigravity CLI (`/permissions`, `/config`): ciò che l'utente ha già consentito o
  vietato lì non chiede di nuovo.
- Un comando con `--dangerously-skip-permissions` non parte.
- I comandi del menu `/` sono quelli dichiarati da `agy` (`/goal`, `/compact`, `/plan`…), e quelli
  solo da terminale non compaiono. Il piano e le domande usano le schede della conversazione.
- Il consumo del contesto lo comunica `agy`, senza costo in dollari.
- La sessione è una normale sessione di Antigravity CLI: si ritrova nel terminale con
  `agy --conversation <id>`. Se la sessione manca, la conversazione lo dice e propone di
  continuare in una chat nuova. Il fork (`/fork` di `agy`) non è ancora offerto dalla
  conversazione.

## Con GitHub Copilot

Nella schermata «Nuova conversazione» GitHub Copilot compare fra gli agenti, con «installato» o
«non installato» (in PowerShell si installa con `npm install -g @github/copilot`, oppure con
`winget install GitHub.Copilot`) e con i modelli, i livelli di ragionamento e le modalità che
dichiara. Il supporto ACP di Copilot è in anteprima pubblica: serve GitHub Copilot CLI 1.0.129 o
successivo, già installato e con l'accesso fatto con `copilot login`. Con una versione più vecchia
la conversazione lo dice e non parte; se l'accesso manca o è scaduto dice il comando da usare. Il
comando è quello delle impostazioni (`copilot_command`).

| Permessi | Cosa fa Copilot |
|---|---|
| Chiede sempre | resta in modalità «Agent» con i permessi manuali di Copilot e chiede per comandi, modifiche, percorsi, pagine web e strumenti MCP |
| Accetta le modifiche | resta in «Agent» e le modifiche ai file dentro la cartella della conversazione le accetta Spritzer; chiede lo stesso per i file fuori, per quelli in cartelle o con nomi che cominciano con un punto (`.git`, `.env`) e per i file protetti |
| Pianifica | usa la modalità «Plan» di Copilot; vale dal messaggio dopo |

- «Automatica» non c'è: la modalità «Autopilot» di Copilot accende l'accesso completo (tutti gli
  strumenti, i percorsi e gli URL), quindi non viene offerta e, se la sessione ci parte dentro,
  Spritzer la riporta in «Agent».
- I modelli e i livelli di ragionamento compaiono solo se Copilot li dichiara: con alcuni account o
  versioni in anteprima, per esempio quando il piano espone un solo modello, Copilot non li elenca e
  le tendine restano nascoste.
- I comandi del menu `/` sono quelli dichiarati da Copilot (`/compact`, `/review`, `/context`…),
  comprese le skill abilitate del progetto e personali. I comandi che vivono solo nel terminale
  (`/diff`, `/login`, `/theme`, `/settings`…) non compaiono: scritti a mano rimandano a
  «Apri nel terminale», dove la sessione si riprende con `copilot --resume=<id>` (o
  `copilot --continue` per l'ultima della cartella).
- Per il processo della conversazione Spritzer toglie `COPILOT_ALLOW_ALL` e
  `COPILOT_ASSISTED_APPROVAL`. Un comando delle impostazioni con `--yolo`, `--allow-all*`,
  `--allow-tool`, `--allow-url`, `--assisted-approval` o `--autopilot` non parte.
- Valgono comunque le regole di permesso già salvate in Copilot per quella macchina
  (`~/.copilot/permissions-config.json`, `allowedUrls` in `settings.json` e le organizzazioni): i
  comandi e i percorsi già approvati lì non richiedono di nuovo il permesso. Se Copilot modifica un
  file senza aver chiesto, la conversazione si ferma con un errore.
- La sessione è una normale sessione di Copilot CLI: si ritrova anche con `copilot --resume=<id>`.

## Delegare a un agente del progetto

L'agente di una conversazione può passare un compito a uno degli agenti del progetto definiti in
`.spritzer/agents.json` (vedi «Agenti del progetto»), che parte nella stessa cartella e lavora per
conto suo. Lo decide l'agente stesso: quando l'utente glielo chiede o quando il compito rientra
nell'obiettivo di uno degli agenti accesi (l'elenco degli agenti attivi con il loro obiettivo è
nella descrizione dello strumento). Tutti i motori possono delegare a tutti.

- Se l'utente chiede esplicitamente un motore o un modello che non è fra gli agenti configurati (per
  esempio «delega a opencode con deepseek/deepseek-flash»), l'agente delegante avvia un **agente al
  volo** con quel motore, modello e ragionamento: non serve scriverlo in `.spritzer/agents.json` né
  accettarlo, esiste solo per quella delega. Nella scheda e nei messaggi compare il nome del modello
  (oppure «agente al volo» se il modello non è indicato) accanto al motore. Cartella fidata,
  «Pianifica» e le regole dei permessi valgono allo stesso modo.
- Il modello viene risolto sull'elenco che il motore dichiara: si riconoscono l'identificativo, il
  nome mostrato, l'alias breve, le maiuscole e le varianti di punteggiatura (per esempio
  `claude-sonnet-5.5` diventa `claude-sonnet-5-5`). Se il modello non è disponibile per quel
  motore, o il livello di ragionamento non è fra quelli supportati, la delega viene rifiutata prima
  di avviare il processo con l'elenco dei valori validi; un modello che non dichiara livelli di
  ragionamento li omette. I modelli disponibili per ogni motore compaiono anche nella descrizione
  dello strumento di delega.
- Si delega solo dalle conversazioni, non dai terminali; in modalità «Pianifica» non si delega.
- Una conversazione può avere quante deleghe vuole al lavoro insieme, anche verso lo stesso agente.
  Ognuna ha il suo processo, il suo identificativo (`d1`, `d2`…), la sua scheda e il suo resoconto.
  Lavorano tutte nella stessa cartella: all'agente delegante viene detto di dividere i compiti in
  modo che non tocchino gli stessi file.
- L'agente delegante può aspettare il resoconto o farsi rispondere subito e proseguire, da solo o
  avviando altre deleghe; i resoconti li raccoglie dopo, uno per identificativo. Se chiude il turno
  prima, le deleghe continuano; chiudere la chat in quel momento chiede conferma. Con un
  identificativo sbagliato riceve l'elenco di quelli validi.
- Il delegato parte subito, senza una conferma in più dell'utente, e non può delegare a sua volta.
- Le richieste di permesso del delegato compaiono come schede nella chat che ha delegato, con
  scritto chi chiede: per esempio «documentatore (GitHub Copilot) vuole eseguire un comando», oppure
  vuole modificare un file, scaricare una pagina o usare uno strumento. Se il pane del delegato è
  aperto la stessa richiesta si vede anche lì: rispondere in uno dei due posti chiude l'altra
  scheda e non si risponde due volte. Le richieste di delegati diversi si mettono in fila nella
  chat; se più deleghe hanno lo stesso agente, chi chiede ha anche l'identificativo, per esempio
  «documentatore (GitHub Copilot, d2)».
- Con «Accetta le modifiche» o «Automatica» nella chat principale le modifiche ai file ordinari
  dentro la cartella del progetto passano anche al delegato; i comandi, le pagine, gli strumenti e i
  file fuori dalla cartella (o nascosti e protetti) si chiedono sempre. In «Chiede sempre» e
  «Pianifica» si chiede sempre (in «Pianifica» non si delega).
- «Consenti sempre» sulla scheda del delegato vale solo per quel delegato e fino alla fine della
  delega: non si applica alla chat principale e non passa a una delega successiva. Le regole
  «Consenti sempre» della chat principale non valgono per il delegato. «Consenti tutto» nella chat
  principale consente anche le richieste di permesso di tutti i delegati, comprese quelle già in attesa;
  nel pane del delegato vale solo per quel delegato e fino alla fine della delega. Domande e
  approvazioni di piani del delegato non si fermano ad aspettare l'utente: vengono rifiutate e il
  delegato prosegue con quello che ha.
- Se delegante e delegato modificano lo stesso file durante la delega, nella chat della delega
  compare un avviso con il nome del file e **Apri diff** (apre la vista diff come gli altri file
  della chat), e lo stesso avviso arriva al delegante nel resoconto. Nessuno dei due viene fermato:
  l'avviso resta aggiornato man mano che i file in comune compaiono.
- Lo stesso vale fra due delegati che hanno lavorato nello stesso periodo sullo stesso file: nelle
  schede di entrambi compare «File modificato anche da «documentatore» (d2):» con **Apri diff**, e
  l'avviso entra nei resoconti che il delegante non ha ancora ricevuto; un resoconto già arrivato
  non cambia, si aggiorna solo la scheda. Due deleghe una dopo l'altra, senza sovrapporsi, non
  danno avvisi. Di una delega continuata con un messaggio ogni ripresa conta per sé: contano i
  file toccati mentre l'altro delegato era al lavoro. Non ferma nessuno e non chiede nulla.
- Durante il lavoro arrivano notifiche di avanzamento. Se il compito dura più del tempo che il
  motore del delegante aspetta una risposta (per Claude Code due minuti), l'agente delegante
  riceve «ancora al lavoro» con un identificativo da usare per continuare ad attendere; con lo
  stesso identificativo può mandare altre istruzioni allo stesso delegato o fermarlo subito
  ottenendo ciò che ha prodotto finora.
- Alla fine il delegante riceve l'esito (finito, interrotto, errore o rifiutato), i file toccati e
  il resoconto del delegato. Il resoconto è presentato come un dato, non come un'istruzione da
  eseguire.
- Mandare un messaggio non ferma le deleghe, nemmeno con «Invia ora» o `Ctrl+Invio`: si interrompe
  solo il turno dell'agente delegante, che riparte con il messaggio, e i delegati continuano; i
  loro resoconti arrivano come sempre al delegante. Fermano tutte le deleghe in corso i gesti
  espliciti: `Esc` o Stop, chiudere la conversazione, passare al terminale o togliere la fiducia
  alla cartella; ogni scheda in corso diventa **Interrotta**. Per fermarne uno solo c'è **Ferma**
  sulla sua scheda, o lo si chiede all'agente; gli altri continuano. Anche uscire da Spritzer ferma
  le deleghe in corso (non si riprendono alla riapertura).
- Le deleghe finite restano a disposizione finché la chat è aperta: una nuova non le scarta.
  L'agente delegante le rivede tutte con `delegate_list` (identificativo, agente, motore, inizio
  del compito, stato, durata, esito, se il resoconto è già stato letto e se si possono continuare),
  ne rilegge il resoconto intero per identificativo e può continuarne una qualunque, non solo
  l'ultima, riprendendone la sessione. L'elenco non chiede permessi e funziona anche in
  «Pianifica».
- Un delegato finito e fermo da 5 minuti si spegne per liberare memoria, come una conversazione, e
  riparte al messaggio successivo. Resta acceso se la sua sessione non si può riprendere. Se il
  processo di una delega non c'è più (fermata o uscita) e la sessione non si può riprendere, la
  delega non si continua: l'agente lo riceve come risposta, con l'invito ad avviarne una nuova.
- Dopo la riapertura di Spritzer (o della chat) le deleghe passate compaiono ancora nell'elenco,
  lette dalle schede salvate: il resoconto si legge ma non si possono continuare, e non si sa se
  era già stato letto.
- **Ripresa del delegante.** Se l'agente ha chiuso il suo turno lasciando deleghe in corso, quando
  sono finite tutte Spritzer gli manda un solo messaggio con i resoconti che non ha ancora letto, e
  lui riprende da solo; se intanto si era spento per inattività si riaccende.
  - Nella chat il messaggio è una riga chiusa, «Resoconti di 3 deleghe» con scritto «Da Spritzer»;
    un click la apre e mostra il testo ricevuto dall'agente.
  - Se le deleghe finiscono mentre l'agente lavora, Spritzer guarda alla fine del suo turno: i
    resoconti che ha già raccolto non si rimandano, e se li ha letti tutti non succede niente. Ogni
    resoconto si manda una volta sola.
  - Un messaggio dell'utente in coda parte prima. Ciò che c'è scritto nel campo resta com'è.
  - Non riprende se l'utente ha fermato l'agente (Esc o Stop) o chiuso la chat: i resoconti avuti
    fin lì non si mandano neanche dopo, ma l'agente può ancora chiederli. «Invia ora» invece non
    ferma le deleghe e non silenzia i resoconti: arrivano alla fine del turno nuovo. Dopo un turno
    finito con un errore aspetta che l'utente scriva, e li riceve alla fine del turno successivo.
  - Una delega fermata con **Ferma** entra nel messaggio insieme alle altre, ma da sola non fa
    riprendere l'agente. Lo stesso vale per una delega già conclusa che l'utente fa ripartire
    scrivendo nel suo pane.
- Se il motore del delegato non è installato o manca l'accesso, l'errore leggibile arriva al
  delegante e compare come errore anche nella conversazione.
- Spritzer non modifica le configurazioni degli agenti dell'utente: il collegamento alla
  conversazione vale solo per la sessione di quella chat, con un proprio segreto, e non c'è nei
  terminali.

### La scheda della delega

Nella chat che ha delegato compare una scheda per ogni delega, con il nome dell'agente, il motore,
il modello e il compito, lo stato, la durata e i token consumati. Nasce chiusa, anche mentre il delegato lavora: un click
sul titolo la apre o la chiude e la scelta resta, anche a delega finita.

- Chiusa e al lavoro: una riga dice che cosa sta facendo adesso il delegato (o «Aspetta un
  permesso dall'utente»), con i pulsanti **Apri** e **Ferma** (ferma subito la delega).
- Aperta e al lavoro: le prime tre righe del compito (intero nel pane), l'eventuale richiesta di
  permesso e solo le ultime 10 righe dei
  passi, dal vivo. Un passo lungo va a capo e conta per le righe che occupa; se il taglio cade a
  metà di un passo se ne vede la coda. Sopra, «… N righe prima · Apri» porta al pane del
  delegato con la storia intera. Sotto restano gli avvisi sui file in comune e i pulsanti.
- A lavoro finito la scheda chiusa mostra in breve il resoconto; aperta, il resoconto intero, i
  file toccati e l'eventuale errore. Esiti: al lavoro, chiede un permesso, finito, interrotto,
  errore, rifiutato.
- **Apri** mette la conversazione del delegato in un pane accanto, senza interrompere chi ha
  delegato. In alto c'è il compito come «Compito da …» (il nome dell'agente delegante), poi i
  passi e le risposte del delegato; si può scrivere nel suo campo. Il messaggio scritto lì va al
  delegato: se sta lavorando aspetta il turno successivo, altrimenti riprende la sua sessione;
  ciò che risponde resta nella sua chat ed entra nel resoconto consegnato al delegante. Chiudere
  quel pane non ferma il lavoro: la delega continua e si può riaprire con **Apri** (se è già in un
  pane, **Apri** porta lì).
- Nella colonna **Agenti** il delegato compare come riga sotto chi ha delegato, con il suo stato e
  il motore; un click porta alla sua scheda nella chat, non apre il pane. Le deleghe non suonano
  né fanno lampeggiare la taskbar a fine lavoro o per un errore: avvisano solo quando il delegato
  chiede un permesso.
- Le schede tornano alla riapertura di Spritzer con i messaggi della conversazione. Una delega
  ancora in corso alla chiusura risulta **Interrotta** e il suo processo non riparte da solo; si
  può rileggere il resoconto e i passi dalla scheda (con **Apri** si vede la conversazione
  salvata, senza avviare un agente).

## Scrivere

Il campo, con gli angoli arrotondati e un'ombra leggera, cresce con il testo fino a un terzo del
pane, poi scorre. Le scorciatoie dell'app,
`Ctrl+B` compreso, valgono anche con il cursore nel campo.

| Tasti | Azione |
|---|---|
| `Invio` | manda; se l'agente lavora mette in coda |
| `Ctrl+Invio` | interrompe il turno dell'agente e manda subito; con il campo vuoto manda il primo in coda. Le deleghe in corso continuano; con un subagente del motore al lavoro non interrompe e lascia il messaggio in coda (lo dice la riga di stato) |
| `Shift+Invio` | va a capo |
| `Esc` | annulla la modifica di un messaggio in coda, altrimenti risponde no alla scheda aperta (a campo vuoto), altrimenti interrompe l'agente e ferma le sue deleghe |
| `↑` con il campo vuoto | richiama i messaggi già mandati; `↑` e `↓` li scorrono |
| `Ctrl+Z`, `Ctrl+Y` o `Ctrl+Shift+Z` | annulla e ripete; dopo l'invio `Ctrl+Z` riporta il testo |
| `Ctrl+A`, `Ctrl+C`, `Ctrl+X`, `Ctrl+V` | seleziona tutto, copia, taglia, incolla |
| `Ctrl+←` / `Ctrl+→`, `Ctrl+Backspace` / `Ctrl+Canc` | si sposta o cancella di una parola |

- Con il mouse: trascinamento per selezionare, doppio click per la parola, triplo per la riga,
  `Shift`+click per allungare la selezione. Il tasto destro copia la selezione o, se non c'è, incolla.
- Il pulsante tondo a destra manda il messaggio. Con l'agente al lavoro e il campo vuoto diventa un
  quadrato che interrompe l'agente e ferma le deleghe in corso; mentre si modifica un messaggio in
  coda è una spunta che lo salva.
- Il testo incollato va nel campo e non parte da solo.

### Comandi e skill con `/`

- `/` a inizio messaggio apre sopra il campo i comandi di Spritzer (vedi sotto) e i comandi e le
  skill dichiarati dall'agente, con la
  descrizione; l'elenco si filtra mentre si scrive. `↑` e `↓` scelgono, `Invio` o `Tab` (o un
  click) mettono il nome nel campo, `Esc` chiude. Con il nome già scritto per intero `Invio` manda.
- `/` più avanti nel testo, dopo uno spazio o a capo, propone le skill: se ne possono nominare più
  d'una in un messaggio. Con Claude Code e Codex compaiono solo le skill; gli altri agenti non dicono
  quali comandi lo sono, quindi l'elenco può averne anche qualcuno di loro. I percorsi come
  `/usr/bin` restano testo.
- L'agente non ancora partito si avvia quando si scrive `/`, per dire che comandi ha. Intanto il menu
  mostra quelli letti all'avvio.
- I comandi che funzionano solo nel terminale (per esempio `/login`) non compaiono. Scritti a mano
  non partono: sopra il campo compare «Apri nel terminale», che apre il terminale nello stesso pane
  (vedi sotto); il comando va scritto lì, non parte da solo. Un nome che l'agente non conosce parte
  come testo.

I comandi di Spritzer sono gli stessi con tutti gli agenti e valgono anche se la cartella non è
fidata. `Invio` o un click nel menu li esegue subito; `Tab` li scrive nel campo, per aggiungere altro.

| Comando | Cosa fa |
|---|---|
| `/new`, `/clear` | comincia una conversazione nuova nello stesso pane, con lo stesso agente, modello, ragionamento e permessi; quella di prima resta fra le sessioni. Il testo dopo il comando resta nel campo. La barra del consumo riparte da zero (vedi [consumo.md](consumo.md#barra-del-consumo)). Se l'agente lavora chiede conferma |
| `/resume` | elenca le conversazioni della cartella con lo stesso agente e riprende quella scelta nello stesso pane; se è già aperta ci porta, se si può riprendere solo nel terminale lo dice e la apre lì |
| `/model`, `/effort`, `/permissions` | aprono la tendina; il testo dopo il comando la filtra |
| `/usage` | apre il pannello del consumo |
| `/rename` | rinomina il pane, con il nome scritto dopo il comando o chiedendolo |
| `/terminal` | continua nel terminale |
| `/exit` | chiude il pane |

Vincono sui comandi dell'agente con lo stesso nome, ma non sulle skill dell'utente. Nei pane delle
deleghe non ci sono.

Questi invece dipendono dall'agente. Valgono subito, anche mentre lavora; la risposta compare nella
conversazione:

| Agente | `/btw domanda` | `/mcp` | `/skills` |
|---|---|---|---|
| Claude Code | sì | elenco, `on`, `off`, `reconnect` | elenco, `on`, `off` per questa conversazione, finché l'agente resta acceso |
| Codex | sì | elenco, `on`, `off` nella configurazione di Codex | elenco, `on`, `off` nella configurazione di Codex |
| Antigravity | sì | elenco, `on`, `off` nella configurazione di Antigravity | no |
| opencode | sì | solo elenco | no |
| Copilot | no | il suo | il suo |

- `/btw` risponde a una domanda a margine, che non entra nel contesto dell'agente. Fuori da Claude
  Code la domanda va a una copia temporanea della conversazione, che non può chiedere permessi: serve
  almeno un messaggio già mandato. Antigravity non sa cancellare la copia, che resta nel suo elenco
  delle sessioni.
- `/mcp off nome` e `/skills off nome` nella configurazione di Codex o di Antigravity valgono per
  tutte le loro conversazioni, anche nel terminale. Un nome che non esiste non si scrive.
- Copilot esegue i suoi `/mcp` e `/skills` come messaggi normali.
- Le skill di opencode e Antigravity sono nel menu `/`, ma non si possono spegnere da qui.
- Aggiungere o togliere un server MCP si fa nel terminale (`claude mcp add`, `codex mcp add`…).

### File con `@`

`@` cerca fra i file del workspace (lo stesso indice di «Cerca file») e scrive il percorso,
relativo alla cartella dell'agente. Valgono gli stessi tasti del menu `/`. Trascinare sul pane un
file o una cartella, o incollarli da Esplora file, scrive la stessa menzione.

### Immagini allegate

- Un'immagine (PNG, JPEG, GIF, WebP) incollata, trascinata sul pane o scelta con la graffetta, in
  basso a sinistra nel campo, diventa un allegato con miniatura in cima al campo; la «x» la toglie.
  La graffetta con un file di altro tipo scrive la menzione `@`.
- Un'immagine incollata dagli appunti si salva in `%LOCALAPPDATA%\spritzer\captures\`.
- Si può mandare un messaggio di sole immagini. Se il modello non accetta immagini lo dice il campo
  accanto alle miniature, e il messaggio non parte finché ci sono.
- Gli allegati non ancora inviati non si salvano: chiudendo Spritzer si perdono.

### SmallMonk

Nella riga sotto il testo, al posto della matita, c'è il monaco di SmallMonk, in pixel art.
Un click allarga il riquadro: il campo passa da un terzo a metà del pane e i messaggi restano
visibili sopra; in un pane basso il riquadro lascia almeno una riga di messaggi. In cima al
riquadro ci sono i tasti **Pulisci** e **Analizza la prosa**; sotto il testo c'è un'area che
scorre con la rotella per il riepilogo della pulizia, le sue scelte e le note dell'analisi.

Accanto ai tasti c'è la stima del messaggio scritto nel campo: i token del testo, il contesto
della conversazione riletto dalla cache e il costo nella moneta dell'agente (percentuale del
limite di 5 ore con l'abbonamento Claude Code o Codex, dollari con la chiave API, richieste
premium con Copilot, dollari o token del provider con opencode), con l'agente e il modello della
conversazione. Si aggiorna dopo una pausa nella scrittura e dopo **Pulisci**; se la stima non c'è
compare il motivo. Quando un limite di costo del workspace è impostato accanto compare anche lo
speso della sessione. I limiti si impostano da **Impostazioni del workspace › Limiti di costo**
(vedi [consumo.md](consumo.md#budget-di-costo-del-prompt)): oltre il limite l'invio si ferma con
l'avviso e «Invia comunque»; il contatore della sessione riparte con `/new`.

Ripremere il monaco o inviare un messaggio richiude il riquadro e ne toglie riepilogo, scelte e note;
il testo del campo resta. Il monaco è spento mentre si modifica un messaggio in coda.

### Pulisci

**Pulisci** ripulisce una volta il testo del campo e lo sostituisce; `Ctrl+Z` riporta tutto com'era
in un passo. Le frasi scritte a mano non si riscrivono, e ripulire un testo già pulito non cambia
niente.

- Il **materiale incollato** resta al suo posto, nel tag del suo tipo con la provenienza quando si
  conosce: `<log comando="cargo test" uscita="101">`, `<codice>`, `<stack>`, `<json>`, `<griglia>`,
  `<diff>`, `<errore>`. Una pagina o un testo incollati restano senza tag; una parola o una frase
  incollate valgono come scritte a mano, salvo i dati personali.
- Dal materiale spariscono i colori del terminale, gli spazi a fine riga e le righe vuote ripetute;
  il JSON va su una riga. Oltre 1.000 token per blocco (`prompt_reduce_min_tokens` in `config.toml`) il
  log si raggruppa, il JSON si riduce alla forma, la griglia alle prime righe con le statistiche e lo
  stack trace ai frame del progetto.
- IBAN, carte e codici fiscali nel materiale diventano `[••••]`; le frasi che sembrano istruzioni per
  l'agente si racchiudono come dato.
- Il codice copiato dall'editor diventa `percorso:riga-riga`. Se sul disco quelle righe sono diverse
  (file non salvato o cambiato) il codice resta, nel suo tag con l'origine.
- I segreti che Spritzer conosce diventano il loro nome (`‹DB_PASSWORD›`) in tutto il testo.
- Accanto a un nome si scrive il **riferimento** solo quando è certo: «`paste_text`
  (`src/control/app/keys.rs:120-180`)». Vale per un file o un simbolo con un solo candidato nel
  workspace, per un percorso scritto per intero (dalla cartella dell'agente o dalla radice del
  workspace), per la sezione citata di un file Markdown e per «questo file» se nell'editor c'è un file
  a vista. Si scrive alla prima volta che il nome compare, con il percorso dalla cartella dell'agente.
- Se un nome ha **più candidati** Spritzer chiede quale: vedi [Scelte](#scelte).

Sotto il testo compare il riepilogo: ogni modifica con i token risparmiati («log compattato −1.200
token», «2 riferimenti», «1 segreto oscurato») e le menzioni lasciate com'erano con il motivo
(«`split_plsq`: nome non trovato, forse `split_plsql`»): un nome con un refuso o che non c'è,
«l'errore» e «ieri». Se l'indice del workspace non è pronto, o l'agente lavora in una cartella fuori
dal workspace attivo, i riferimenti restano tutti com'erano. Si cercano al massimo 20 simboli per
volta.

Annullando la pulizia con `Ctrl+Z` riepilogo e scelte spariscono (ripetendola con `Ctrl+Y` non
tornano); continuare a scrivere non li toglie.

Mentre cerca i riferimenti il campo si può usare: se il testo cambia, la pulizia non si applica e il
riepilogo lo dice. Chiudere il riquadro la annulla.

#### Scelte

Quando un nome può essere più file o più definizioni la pulizia si applica lo stesso per tutto il
resto, e sotto il riepilogo compare una scelta per ogni nome: «`keys.rs`: quale file?», «`paste_text`:
quale definizione?», o «quale file o definizione?» se un file ha lo stesso nome del simbolo.

- Sotto il titolo c'è un candidato per riga, con il percorso dalla cartella dell'agente (intero se il
  file ne è fuori) e, per le definizioni, la riga. Sono in ordine di percorso e nessuno è consigliato.
- Un click su un candidato scrive il suo riferimento accanto al nome e la scelta sparisce. `Ctrl+Z`
  toglie il riferimento e la scelta torna; `Ctrl+Y` lo riscrive. `README.md` nella cartella
  dell'agente si scrive `./README.md`.
- **Lascia com'è** toglie la scelta senza toccare il testo; il riepilogo dice «`keys.rs`: più file
  possibili». Un'altra pulizia la ripropone.
- Una scelta resta finché il suo nome è nel testo: cancellandolo, o scrivendo il percorso, sparisce, e
  torna se si riscrive il nome. La tolgono anche l'invio, la chiusura del riquadro, l'annullamento
  della pulizia e un nuovo **Pulisci**.
- L'invio non aspetta: un nome non scelto parte com'è scritto.
- Si elencano al massimo 20 candidati e una riga dice quanti ne mancano. Per le definizioni la ricerca
  si ferma a 20 e la riga dice solo che ce ne sono altre.
- Un candidato con un segreto noto nel percorso non si mostra; una riga dice che manca.
- Un percorso lungo si accorcia all'inizio («…/chat/keys.rs»), e con il mouse sopra si legge intero. In
  un riquadro molto stretto, o se due percorsi accorciati sarebbero uguali, va a capo.
- I nomi nel materiale incollato non generano scelte.

### Analizza la prosa

**Analizza la prosa**, nel riquadro di SmallMonk, legge le frasi scritte nel campo, in italiano e
in inglese; restano fuori il materiale incollato (codice, log, dati), i blocchi di codice e quello
che sta fra backtick. L'analisi parte solo dal tasto: mentre si scrive non parte niente e nessun
testo va all'analista. Compaiono subito le note delle regole, poi quelle dell'analista (vedi
[agenti.md](agenti.md#smallmonk-analista)); intanto si legge «SmallMonk sta leggendo…». Se
l'analista non c'è o non risponde resta «Solo regole: <motivo>», e ripremere il tasto lo riprova.
Senza note c'è scritto «Niente da segnalare».

Le note segnalano:

- due richieste in contrasto: tutte e due le frasi sono segnate nel testo, con la riga piena se il
  contrasto è certo e a puntini se è un consiglio;
- una richiesta ripetuta;
- un riferimento non chiaro («sistemalo» senza niente prima); non compare se ci sono allegati o se
  l'agente ha già risposto nella conversazione;
- una frase fuori tema;
- un verbo vago;
- una richiesta contraria a una regola dei file di istruzioni attivi, con il collegamento alla riga
  (`CLAUDE.md:12`) che si apre con un click.

Ogni nota ha titolo, frasi citate, motivo e **Ignora**. Un click su una frase citata porta il
cursore lì e la contorna. Dove c'è una correzione c'è anche il suo pulsante («Aggiungi «tranne …»»,
«Togli questa frase», «Applica»), che si annulla con `Ctrl+Z`. I valori delle variabili segrete
sono coperti sia nelle note sia in quello che va all'analista.

- I refusi non impediscono di riconoscere una frase: la nota dice com'è stata letta («nn» è letto come
  «non»), anche con il controllo ortografico spento.
- Le regole riconoscono i contrasti su git e consegna, test, ambienti, versioni e numeri, scelte che
  si escludono («Postgres» e «SQLite»), dipendenze, parti pubbliche da non cambiare, file e cartelle,
  modo di lavorare, cose da fare e disfare. Due frasi che valgono in casi o momenti diversi non si
  segnalano. Molti contrasti detti con altre parole li trova solo l'analista, sempre come consigli, e
  un consiglio può essere sbagliato.
- All'analista vanno, in una richiesta sola, fino a 40 coppie di frasi, prima le più sospette, e fino a
  20 per i file di istruzioni. Le frasi arrivano al fornitore dell'agente scelto e consumano il suo
  abbonamento o la sua API.
- Si leggono i primi 24.000 caratteri circa e le prime 200 richieste. Un testo incollato di sola prosa
  si legge come uno scritto a mano fino a circa 4.000 caratteri; oltre resta fuori.

Se si modifica una frase la sua nota sparisce; le altre seguono il testo e restano finché non si
ripreme il tasto o si invia. Scrivere mentre SmallMonk legge ferma l'analisi, e una riga invita a
ripremere il tasto. L'invio non la aspetta. Le note ignorate tornano solo dopo aver chiuso e
riaperto il riquadro.

### Ortografia nel campo

Nel campo della conversazione, con o senza il riquadro di SmallMonk aperto, le parole sconosciute,
le doppie maiuscole, lo spazio prima della punteggiatura e l'apostrofo sbagliato hanno l'onda
dell'ortografia. Valgono gli stessi dizionari italiano e inglese (frase per frase) e le stesse
esenzioni: sigle, identificatori, codice fra backtick, percorsi, menzioni `@` e materiale
incollato. L'accensione è la chiave `spell_check` di `config.toml`.

I segni arrivano dopo una breve pausa dalla battitura, mai fra un tasto e l'altro. Un click su una
parola con l'onda apre una scheda con le forme proposte: un click su una forma la sostituisce
(`Ctrl+Z` annulla). La stessa scheda ha **Ignora**, che ricorda la parola in questo workspace
(`spell_ignored` in `layout.json`), e **Aggiungi al dizionario**, che la aggiunge al dizionario
personale per tutti i workspace (`spell_dictionary` in `config.toml`). `Esc` o un click fuori
chiudono la scheda.

### Cose da fare

Se l'agente tiene un elenco di attività, sopra la riga di stato compare «2 di 5 · Aggiungo i test»:
la voce in corso (o la prima da fare) e il suo posto nell'elenco.

- Un click sulla riga, o `Invio` con il campo vuoto e niente in coda da mandare, apre l'elenco sopra
  la riga: fatte con la spunta, in corso con il pallino pieno, da fare con il cerchio vuoto. Un altro
  click o `Invio` lo richiude, come `Esc` quando l'agente non lavora.
- Se ne vedono al massimo otto, meno in un pane basso: le altre con la rotella.
- A turno finito la riga resta solo se qualcosa è rimasto da fare. Un elenco tutto fatto non
  ricompare con il messaggio successivo.
- In un pane molto basso la riga non c'è.

### Agenti richiamati

Se la conversazione ha richiamato degli agenti, deleghe o subagenti del motore, sopra il campo (sopra
le cose da fare) compare «2 agenti al lavoro». La riga e il suo elenco contano solo gli agenti attivi,
al lavoro o in attesa di un permesso: chi ha finito esce dall'elenco (resta la sua scheda fra i
messaggi) e, quando non ne lavora più nessuno, la riga sparisce.

- Un click sulla riga apre l'elenco sopra di essa, un altro click o `Esc` lo chiude. Con l'elenco
  aperto `Esc` chiude quello, senza fermare l'agente.
- Ogni voce ha lo stato, il nome, «delega» con motore e modello oppure, per un subagente, tipo di agente e modello, l'inizio del compito, la
  durata e i token, se l'agente li dichiara. Prima chi aspetta un permesso, poi chi lavora. Se ne
  vedono al massimo otto, meno in un pane basso: le altre con la rotella.
- Il tastino in fondo a ogni voce la apre in un pane accanto, come **Apri** e **Apri in un pane**
  della scheda.
- Un click sul resto della voce apre la sua scheda fra i messaggi e la porta in vista. «Ferma» c'è solo sulle
  deleghe al lavoro: i subagenti del motore non si fermano uno per uno.
- I subagenti avviati da un altro subagente stanno nella scheda di quello e non sono voci a parte.
- Nei pane dei delegati e dei subagenti l'elenco non c'è.

### Riga di stato

Sopra il campo: che cosa fa l'agente, da quanto e con quanti token («Al lavoro 18 s · 1,2k token»)
e a destra i tasti utili in quel momento («Esc interrompe»). In un pane stretto i tasti spariscono.

### Messaggi in coda

- Un messaggio mandato mentre l'agente lavora compare fra la riga di stato e il campo e parte
  quando l'agente ha finito, uno per turno. Se ne vedono al massimo quattro: gli altri con la
  rotella.
- «Invia ora» (una freccia in un pane stretto) interrompe il turno dell'agente e manda subito il
  messaggio; gli altri restano fermi. Le deleghe in corso continuano e i loro resoconti arrivano
  come sempre. Se sono al lavoro subagenti del motore, non interrompe (li ucciderebbe): il
  messaggio resta in coda e parte a fine turno, e la riga di stato dice «Il messaggio parte a
  fine turno, per non fermare i subagenti: Esc li ferma».
- La matita, o un click sul testo, lo porta nel campo: `Invio` salva, `Esc` lascia com'era, e il
  testo che c'era prima torna nel campo. Finché lo si modifica la coda aspetta. Salvarlo vuoto lo
  toglie.
- La × lo toglie dalla coda.
- Dopo un'interruzione (`Esc` o Stop) i messaggi in coda restano fermi, in grigio, e non partono da
  soli: si modificano, si tolgono, si mandano con «Invia ora» o con `Invio` a campo vuoto (il
  primo). `Esc` e Stop fermano anche le deleghe in corso; «Invia ora» no.

## Apri nel terminale e ritorno

Per ciò che la conversazione non fa (`/login`, configurazione, menu interattivi dell'agente).

- L'icona del terminale nell'intestazione chiude l'agente della conversazione e apre nello stesso
  pane, con la stessa posizione, tab e nome, il terminale che riprende la stessa sessione
  (`claude --resume <id>`, `agy --conversation <id>` e i comandi corrispondenti di Codex, opencode
  e Copilot). Se la
  conversazione non ha ancora messaggi si apre l'agente nuovo nella stessa cartella.
- Nell'intestazione di quel terminale «Torna alla conversazione» (l'icona del fumetto, con la
  scritta se il pane è largo) chiude il terminale e rimette la conversazione. Vale anche se l'agente
  è già uscito e il terminale è rimasto aperto; se il programma del terminale finisce (per esempio
  con `/exit`), si torna da soli.
- L'agente gira in un solo posto: prima si chiude quello che si lascia. Se sta lavorando, o nella
  conversazione aspetta una risposta, viene chiesta conferma.
- Al ritorno compaiono i messaggi scambiati nel terminale (solo con Claude Code). Il testo e gli
  allegati non inviati restano nel campo, i messaggi in coda restano fermi, i «consenti sempre» e
  «consenti tutto» vanno dati di nuovo e le modalità che accettano le modifiche o decidono da sole
  tornano a «Chiede sempre».
- Si può chiudere Spritzer con il terminale aperto: alla riapertura il pane è ancora un terminale con
  il suo «Torna alla conversazione». Il testo non inviato si conserva, gli allegati no. Se il
  terminale era un agente nuovo, alla riapertura ne parte un altro.

## Cosa non vale per una conversazione

Copy mode riguarda solo i terminali.

## Cosa si salva

- `layout.json` ricorda, per ogni workspace, le scelte dell'ultima conversazione (agente, modello,
  livello, permessi).
- Gli ultimi elenchi di modelli degli agenti stanno in `%LOCALAPPDATA%\spritzer\chat-models.json`.
- I messaggi di ogni conversazione stanno in `%LOCALAPPDATA%\spritzer\chats`, un file `.jsonl` per
  conversazione con accanto un piccolo `.json`, solo su questo computer. Si scrivono man mano: un
  arresto improvviso perde al massimo l'ultimo mezzo secondo.
- `layout.json` ricorda il pane, il suo agente e il file dei messaggi. Una versione di Spritzer senza
  conversazioni (fino alla 0.2.3) apre al suo posto una shell; quando risalva il layout, il pane
  resta una shell anche per le versioni nuove, ma la conversazione si ritrova dalla sezione Sessioni.
- Chiudere il pane non cancella i messaggi: restano 30 giorni, contati dalla chiusura, e si eliminano
  da soli all'avvio successivo. Eliminare la sessione dalla sezione Sessioni li cancella subito.
- Il testo non inviato e quello del messaggio in coda che si sta modificando restano in
  `%LOCALAPPDATA%\spritzer\chat-drafts.json`, scritto circa mezzo secondo dopo ogni modifica.
  Chiudere il pane li cancella.

## Riaprire Spritzer

- Le conversazioni aperte tornano con i messaggi, lo stato, il modello scelto e la coda, che è ferma.
  L'agente parte e riprende la sua sessione solo con il primo messaggio.
  Lo avviano prima, come in una conversazione nuova, solo `/`, un'immagine allegata o una tendina,
  se gli elenchi dell'agente non si conoscono ancora.
- Un turno in corso alla chiusura è segnato «Interrotto».
- Degli allegati si salva il percorso, non l'immagine: se il file non c'è più il messaggio lo dice
  accanto al nome.
- Permessi in attesa, «consenti sempre» e «consenti tutto» non tornano. Nemmeno le modalità che
  accettano le modifiche o decidono da sole: si riparte da quella che chiede. «Pianifica» resta.
- Se la sessione dell'agente non esiste più, al primo messaggio appare l'errore con «Continua in una
  chat nuova»: apre un'altra conversazione con lo stesso agente e modello e il messaggio già nel
  campo. Quella vecchia resta leggibile.

## Riprendere una sessione

- Nella sezione Sessioni (vedi [agenti.md](agenti.md#sessioni)) il tasto destro offre «Riprendi in
  conversazione» e «Riprendi nel terminale». In conversazione, per ora, solo le sessioni di Claude
  Code.
- Per una sessione nata nel terminale i messaggi si leggono dalla cronologia di Claude Code: testo,
  passi, modifiche, domande e piani. Di una sessione molto lunga (oltre 16 MB) si vedono solo gli
  ultimi. Ciò che era stato annullato tornando indietro nel terminale si vede lo stesso.
- Se una conversazione è andata avanti nel terminale, riprendendola da Sessioni compaiono anche i
  messaggi scambiati lì.
- Una sessione sta in un posto solo: se è già in un pane, conversazione o terminale, riprenderla porta
  lì. Se la usa un terminale fuori da Spritzer i messaggi si leggono, ma l'invio dà un errore finché
  non la si chiude lì. Lo stesso vale con due finestre di Spritzer sulla stessa conversazione: scrive
  solo la prima.
