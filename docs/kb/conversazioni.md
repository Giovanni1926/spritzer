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

- I messaggi sono testo semplice: il Markdown non viene interpretato e di ogni passaggio
  dell'agente si vede una riga.
- La rotella e `Shift+PgSu`/`Shift+PgGiù` scorrono. In fondo il pane segue i messaggi nuovi; se si
  è risaliti resta fermo dov'è.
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

- `layout.json` ricorda il pane e il suo agente, non i messaggi: alla riapertura la conversazione è
  vuota. Una versione di Spritzer senza conversazioni (fino alla 0.2.3) apre al suo posto una shell;
  quando risalva il layout, il pane resta una shell anche per le versioni nuove.
- Il testo non inviato e i messaggi in coda restano, anche dopo un arresto improvviso, in
  `%LOCALAPPDATA%\spritzer\chat-drafts.json`, scritto circa mezzo secondo dopo ogni modifica. Alla
  riapertura la coda è ferma. Chiudere il pane li cancella.
