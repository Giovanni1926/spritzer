# Conversazioni con gli agenti

Una conversazione è una chat con un agente dentro un pane, al posto del terminale: i messaggi in
alto, il campo per scrivere in basso.

## Aprire una conversazione

- `Ctrl+B g`, «Nuova conversazione» nel menu `▾` o nel launcher (`Ctrl+B Spazio`). La scorciatoia
  si cambia in `config.toml` con l'azione `new-chat`.
- Si apre nella cartella del workspace, sempre con Claude Code.
- L'agente parte con il primo messaggio: aprire il pane, o riaprire l'app con molte conversazioni,
  non avvia nulla. Se l'agente si chiude, riparte con il messaggio dopo e riprende la sessione.
- Se l'agente non parte, l'errore appare fra i messaggi e si può riscrivere.
- In questa versione l'agente vero non è ancora collegato: un messaggio dà l'errore «Claude Code
  non ha ancora un motore per le conversazioni».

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
- La barra del consumo mostra contesto e limiti comunicati dall'agente. A differenza di quella dei
  terminali non apre un dettaglio.

## Messaggi

- I messaggi dell'utente stanno in un riquadro, con gli allegati per nome. Le risposte sono in
  Markdown: titoli, elenchi, tabelle, link, codice colorato. Le immagini non si scaricano: resta il
  loro link. Il testo appare mentre arriva, con un cursore in fondo.
- Ogni cosa che fa l'agente è una riga con l'esito a destra: «Letti cart.ts, discounts.ts · 90
  righe», «Eseguito npm test · 27 test passati · 3,1 s». I passi vicini dello stesso tipo stanno
  nella stessa riga; quelli di un subagente sono rientrati sotto il suo. Un click sulla riga mostra
  percorsi, comando intero, parametri e uscita (le ultime 200 righe, al massimo 16 KB).
- Mentre l'agente ragiona in fondo c'è «Ragiona…»; poi resta la riga «Ragionamento 12 s», che si
  apre se l'agente ne ha dato il testo.
- Ogni file modificato ha un riquadro con nome, righe aggiunte e tolte e differenze. Nasce aperto
  fino a 30 righe, chiuso oltre; mostra al massimo 1000 righe.
- Un click sul nome di un file lo apre nell'editor (nel riquadro di una modifica, alla prima riga
  cambiata). «Apri diff» apre la vista diff del file rispetto a git; in un pane stretto non c'è.
  Da qui non si annullano le modifiche.
- I link del testo: le pagine web si aprono come quelle dei terminali (browser interno o di
  sistema), i file del progetto nell'editor, anche con la riga (`src/cart.ts:12`,
  `src/cart.ts#L12`). Altri tipi di link non si aprono.
- La grandezza del testo segue quella del font dei terminali.
- La rotella, la barra a destra e `Shift+PgSu`/`Shift+PgGiù` scorrono. In fondo il pane segue i
  messaggi nuovi; se si è risaliti resta fermo dov'è e compare «Vai in fondo». Aprire una riga la
  lascia dov'è. Codice, tabelle e differenze larghe scorrono di lato con la loro barra, la rotella
  orizzontale o `Shift`+rotella.
- Con la tastiera: `Alt+↑` e `Alt+↓` passano da un punto all'altro (righe da aprire, file, link),
  `Alt+Invio` lo attiva, `Alt+Fine` va in fondo. Con il campo vuoto valgono anche `Invio` per
  attivarlo, `Tab` e `Shift+Tab` per spostarsi ed `Esc` per tornare al campo; se nel campo c'è del
  testo questi tasti restano suoi, ed `Esc` con l'agente al lavoro lo interrompe. Scrivere o cliccare
  nel campo toglie il punto scelto.
- Domande e piani compaiono fra i messaggi quando hanno avuto risposta; prima stanno nella scheda.

### Cercare, selezionare, copiare

- `Ctrl+Shift+F` apre la barra di ricerca dei terminali: evidenzia le occorrenze in messaggi,
  passi e diff di tutta la conversazione, `Invio` e le frecce passano da una all'altra. Le righe
  richiuse che ne nascondono una si aprono, e tornano com'erano chiudendo la barra (`Esc`).
- Si seleziona trascinando, anche attraverso più messaggi (oltre il bordo il registro scorre);
  doppio click per una parola, `Shift`+click per allungare, `Ctrl+Shift+A` per tutta la
  conversazione. La selezione resta mentre arriva altro testo.
- `Ctrl+C`, `Ctrl+Shift+C` o il tasto destro copiano il testo selezionato come si legge. Con la
  selezione nel registro quella del campo sparisce, e viceversa.
- Passando il mouse su una risposta o su un blocco di codice compare «Copia»: la risposta si copia
  come Markdown, il codice senza recinti. Non c'è un'esportazione su file.

## Permessi, domande e piani

Quando l'agente aspetta l'utente, sopra il campo compare una scheda al posto della riga di stato. Se
le richieste sono più d'una si risponde a una alla volta («Richiesta 1 di 3»).

- **Permesso**: il comando, le differenze dei file o l'indirizzo per intero, il motivo e la cartella.
  `1` consente, `2` consente sempre, `Esc` rifiuta.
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
  messaggio di sole immagini, un comando dell'agente (`/review`) e un prompt inviato da Prompt Cleaner
  non sono risposte: vanno in coda.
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

## Modello, ragionamento e permessi

Sotto il campo, a sinistra del pulsante, ci sono le tendine. Si cambiano anche a metà
conversazione e la scelta vale dal messaggio dopo; con Claude Code la modalità dei permessi vale
subito, anche sul turno in corso.

- **Permessi**: «Chiede sempre», «Accetta le modifiche», «Pianifica» e, se l'agente la prevede,
  «Automatica». Modalità senza controlli non ce ne sono.
- **Modello**: l'elenco è quello che dichiara l'agente, con il fornitore a destra. Con più di 10
  voci c'è il campo di ricerca: si scrive per filtrare, `↑` e `↓` scorrono, `Invio` sceglie, `Esc`
  chiude.
- **Ragionamento**: i livelli del modello scelto. Se il modello non ne ha, la tendina non c'è.

Se l'agente non è ancora partito, aprire una tendina lo avvia per farsi dare gli elenchi (se non
può partire non compare nessun errore). Intanto si vede l'ultimo elenco ricevuto da quell'agente
da quando Spritzer è aperto; se non ce n'è, «Elenco non ancora disponibile», che si riempie da sé.
In un pane stretto i nomi si accorciano.

## Scrivere

Il campo cresce con il testo fino a un terzo del pane, poi scorre. Le scorciatoie dell'app,
`Ctrl+B` compreso, valgono anche con il cursore nel campo.

| Tasti | Azione |
|---|---|
| `Invio` | manda; se l'agente lavora mette in coda |
| `Ctrl+Invio` | interrompe l'agente e manda subito; con il campo vuoto manda il primo in coda |
| `Shift+Invio` | va a capo |
| `Esc` | annulla la modifica di un messaggio in coda, altrimenti risponde no alla scheda aperta (a campo vuoto), altrimenti interrompe l'agente |
| `↑` con il campo vuoto | richiama i messaggi già mandati; `↑` e `↓` li scorrono |
| `Ctrl+Z`, `Ctrl+Y` o `Ctrl+Shift+Z` | annulla e ripete; dopo l'invio `Ctrl+Z` riporta il testo |
| `Ctrl+A`, `Ctrl+C`, `Ctrl+X`, `Ctrl+V` | seleziona tutto, copia, taglia, incolla |
| `Ctrl+←` / `Ctrl+→`, `Ctrl+Backspace` / `Ctrl+Canc` | si sposta o cancella di una parola |

- Con il mouse: trascinamento per selezionare, doppio click per la parola, triplo per la riga,
  `Shift`+click per allungare la selezione. Il tasto destro copia la selezione o, se non c'è, incolla.
- Il pulsante a destra manda il messaggio. Con l'agente al lavoro e il campo vuoto diventa un
  quadrato che lo interrompe; mentre si modifica un messaggio in coda è una spunta che lo salva.
- Il testo incollato va nel campo e non parte da solo.

### Comandi e skill con `/`

- `/` a inizio messaggio apre sopra il campo i comandi e le skill dichiarati dall'agente, con la
  descrizione; l'elenco si filtra mentre si scrive. `↑` e `↓` scelgono, `Invio` o `Tab` (o un
  click) mettono il nome nel campo, `Esc` chiude. Con il nome già scritto per intero `Invio` manda.
- L'agente non ancora partito si avvia quando si scrive `/`, per dire che comandi ha.
- I comandi che funzionano solo nel terminale (per esempio `/login`) non compaiono. Scritti a mano
  non partono: sopra il campo compare «Apri nel terminale», che per ora dice di aprire l'agente in
  un terminale. Un nome che l'agente non conosce parte come testo.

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

### Prompt Cleaner

La matita nella riga sotto il testo apre [Prompt Cleaner](finestra-prompt.md) con questa
conversazione come destinazione, con ciò che è scritto nel campo e con le immagini allegate (nella
finestra hanno la miniatura e si possono togliere). Il campo resta com'è finché non si invia: poi
perde testo (`Ctrl+Z` lo riporta) e allegati, a meno che nel frattempo non sia stato cambiato.
Chiudere Prompt Cleaner senza inviare non tocca niente. Se la finestra aveva già un altro testo,
quello del campo lo sostituisce (`Ctrl+Z` nella finestra lo riporta); con un file `.prompt.md`
collegato si aggiunge in fondo. La matita è spenta mentre si modifica un messaggio in coda.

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

### Riga di stato

Sopra il campo: che cosa fa l'agente, da quanto e con quanti token («Al lavoro 18 s · 1,2k token»)
e a destra i tasti utili in quel momento («Esc interrompe»). In un pane stretto i tasti spariscono.

### Messaggi in coda

- Un messaggio mandato mentre l'agente lavora compare fra la riga di stato e il campo e parte
  quando l'agente ha finito, uno per turno. Se ne vedono al massimo quattro: gli altri con la
  rotella.
- «Invia ora» (una freccia in un pane stretto) interrompe l'agente e lo manda subito; gli altri
  restano fermi.
- La matita, o un click sul testo, lo porta nel campo: `Invio` salva, `Esc` lascia com'era, e il
  testo che c'era prima torna nel campo. Finché lo si modifica la coda aspetta. Salvarlo vuoto lo
  toglie.
- La × lo toglie dalla coda.
- Dopo un'interruzione i messaggi in coda restano fermi, in grigio, e non partono da soli: si
  modificano, si tolgono, si mandano con «Invia ora» o con `Invio` a campo vuoto (il primo).

## Cosa non vale per una conversazione

Copy mode e variabili `$env` riguardano solo i terminali.

## Cosa si salva

- `layout.json` ricorda il pane e il suo agente, non i messaggi: alla riapertura la conversazione è
  vuota. Una versione di Spritzer senza conversazioni (fino alla 0.2.3) apre al suo posto una shell;
  quando risalva il layout, il pane resta una shell anche per le versioni nuove.
- Il testo non inviato e i messaggi in coda restano, anche dopo un arresto improvviso, in
  `%LOCALAPPDATA%\spritzer\chat-drafts.json`, scritto circa mezzo secondo dopo ogni modifica. Alla
  riapertura la coda è ferma. Chiudere il pane li cancella.
