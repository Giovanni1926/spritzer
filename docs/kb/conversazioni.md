# Conversazioni con gli agenti

Una conversazione è una chat con un agente dentro un pane, al posto del terminale: i messaggi in
alto, il campo per scrivere in basso.

## Aprire una conversazione

- `Ctrl+B g`, «Nuova conversazione» nel menu `▾` o nel launcher (`Ctrl+B Spazio`). La scorciatoia
  si cambia in `config.toml` con l'azione `new-chat`.
- Si apre nella cartella del workspace, sempre con Claude Code.
- L'agente parte con il primo messaggio: aprire il pane, o riaprire l'app con molte conversazioni,
  non avvia nulla. Se l'agente si chiude, riparte con il messaggio dopo e riprende la sessione.
- Una sessione già esistente si apre in conversazione dalla sezione Sessioni (vedi sotto).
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
- Le richieste dell'agente (permessi, domande, piani) si leggono ma non si può ancora rispondere: si
  può solo interrompere con `Esc`.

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
- Un turno in corso alla chiusura è segnato «Interrotto».
- Permessi in attesa e «consenti sempre» non tornano. Nemmeno le modalità che accettano le modifiche o
  decidono da sole: si riparte da quella che chiede. «Pianifica» resta.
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
