# Conversazioni con gli agenti

Una conversazione è una chat con un agente dentro un pane, al posto del terminale: i messaggi in
alto, il campo per scrivere in basso.

## Aprire una conversazione

- `Ctrl+B g`, «Nuova conversazione» nel menu `▾` o nel launcher (`Ctrl+B Spazio`). La scorciatoia
  si cambia in `config.toml` con l'azione `new-chat`.
- Si apre nella cartella del workspace.
- L'agente parte con il primo messaggio. In una cartella fidata, se Spritzer non ne conosce ancora
  i modelli, parte appena si apre una conversazione nuova, senza mandare niente. Riaprire l'app con
  molte conversazioni non avvia nulla. Se l'agente si chiude, riparte con il messaggio dopo e
  riprende la sessione.
- Se l'agente non parte, l'errore appare fra i messaggi e si può riscrivere.

## La schermata «Nuova conversazione»

Finché non c'è nessun messaggio, sopra il campo si vede la schermata; si può scrivere subito.

- **Agente**: quelli che hanno un motore per le conversazioni (oggi solo Claude Code), con
  «installato» o «non installato» e il comando per installarlo.
- **Modello iniziale** e **ragionamento** (nelle cartelle fidate): aprono gli stessi elenchi delle
  tendine sotto il campo.
- Agente, modello, livello e modalità dei permessi sono quelli dell'ultima conversazione usata nel
  workspace (l'ultima in cui si è mandato un messaggio o scelto da una tendina). Se quel modello non
  c'è più, un avviso lo dice e si usa quello predefinito dell'agente.
- **Ultime conversazioni**: le ultime cinque sessioni di Claude Code della cartella. In questa
  versione si vedono soltanto: riprenderle non è ancora possibile.
- La rotella scorre. Con il campo vuoto `Tab` e `Shift+Tab` passano da un punto all'altro, `Invio`
  lo preme ed `Esc` lo lascia.

### Fiducia nella cartella

Gli agenti avviati da Spritzer non mostrano la propria domanda di fiducia, e un progetto può far
eseguire comandi sul computer con gli hook e i server MCP. Per questo, alla prima conversazione in
una cartella, la schermata chiede «Ti fidi di questa cartella?».

- Prima di «Sì, mi fido» non parte nessun processo dell'agente, né per un messaggio né per leggere
  l'elenco dei modelli. Un messaggio scritto resta nel campo.
- Dopo «No» non parte nulla; «Sì, mi fido» resta lì per cambiare idea.
- La risposta vale solo per quella cartella: non per le sottocartelle né per quelle che la
  contengono. Collegamenti e giunzioni valgono per la cartella a cui portano.
- Si salva in `%APPDATA%\spritzer\trusted-folders.json`, mai nel progetto; la configurazione di
  Claude Code non si tocca. Se il file non si legge, nessuna cartella è fidata. Per ritirare un «sì»
  si toglie la riga della cartella da quel file (vale dal prossimo avvio dell'agente).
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
- Le richieste dell'agente (permessi, domande, piani) si leggono ma non si può ancora rispondere: si
  può solo interrompere con `Esc`.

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
può partire, o la cartella non è fidata, non compare nessun errore). Intanto si vede l'ultimo elenco ricevuto da quell'agente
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
| `Esc` | annulla la modifica di un messaggio in coda, altrimenti interrompe l'agente |
| `↑` con il campo vuoto | richiama i messaggi già mandati; `↑` e `↓` li scorrono |
| `Ctrl+Z`, `Ctrl+Y` o `Ctrl+Shift+Z` | annulla e ripete; dopo l'invio `Ctrl+Z` riporta il testo |
| `Ctrl+A`, `Ctrl+C`, `Ctrl+X`, `Ctrl+V` | seleziona tutto, copia, taglia, incolla |
| `Ctrl+←` / `Ctrl+→`, `Ctrl+Backspace` / `Ctrl+Canc` | si sposta o cancella di una parola |

- Con il mouse: trascinamento per selezionare, doppio click per la parola, triplo per la riga,
  `Shift`+click per allungare la selezione. Il tasto destro copia la selezione o, se non c'è, incolla.
- Il pulsante a destra manda il messaggio. Con l'agente al lavoro e il campo vuoto diventa un
  quadrato che lo interrompe; mentre si modifica un messaggio in coda è una spunta che lo salva.
- Il testo incollato va nel campo e non parte da solo.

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

Copy mode, ricerca nel terminale e variabili `$env` riguardano solo i terminali. Una conversazione
non è fra le destinazioni di Prompt Cleaner.

## Cosa si salva

- `layout.json` ricorda, per ogni workspace, le scelte dell'ultima conversazione (agente, modello,
  livello, permessi).
- `layout.json` ricorda il pane e il suo agente, non i messaggi: alla riapertura la conversazione è
  vuota. Una versione di Spritzer senza conversazioni (fino alla 0.2.3) apre al suo posto una shell;
  quando risalva il layout, il pane resta una shell anche per le versioni nuove.
- Il testo non inviato e i messaggi in coda restano, anche dopo un arresto improvviso, in
  `%LOCALAPPDATA%\spritzer\chat-drafts.json`, scritto circa mezzo secondo dopo ogni modifica. Alla
  riapertura la coda è ferma. Chiudere il pane li cancella.
