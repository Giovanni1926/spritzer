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
- Chiudere una conversazione che sta lavorando chiede conferma.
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
  `Invio` lo attiva, `Esc` torna al campo, `Alt+Fine` va in fondo. Con un punto scelto valgono anche
  `Tab` e `Shift+Tab`. Scrivere torna al campo.
- Le richieste dell'agente (permessi, domande, piani) si leggono ma non si può ancora rispondere: si
  può solo interrompere con `Esc`.

## Scrivere

| Tasti | Azione |
|---|---|
| `Invio` | manda; se l'agente lavora il messaggio va in coda e parte quando ha finito |
| `Shift+Invio` | va a capo |
| `Esc` | interrompe l'agente |
| `Backspace` | cancella l'ultimo carattere |

- Dopo un'interruzione i messaggi in coda non partono da soli: `Invio` con il campo vuoto manda il
  primo.
- Si scrive solo in fondo al testo: niente selezione, annulla o cronologia.
- Il testo incollato va nel campo e non parte da solo.

## Cosa non vale per una conversazione

Copy mode, ricerca nel terminale e variabili `$env` riguardano solo i terminali. Una conversazione
non è fra le destinazioni di Prompt Cleaner.

## Cosa si salva

`layout.json` ricorda il pane e il suo agente (`"program": {"chat": "claude"}`), non i messaggi né
il testo non inviato: alla riapertura la conversazione è vuota.
