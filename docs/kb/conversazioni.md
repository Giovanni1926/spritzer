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

- I messaggi sono testo semplice: il Markdown non viene interpretato e di ogni passaggio
  dell'agente si vede una riga.
- La rotella e `Shift+PgSu`/`Shift+PgGiù` scorrono. In fondo il pane segue i messaggi nuovi; se si
  è risaliti resta fermo dov'è.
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

`layout.json` ricorda il pane e il suo agente, non i messaggi né il testo non inviato: alla
riapertura la conversazione è vuota. Una versione di Spritzer senza conversazioni (fino alla 0.2.3)
apre al suo posto una shell; quando risalva il layout, il pane resta una shell anche per le versioni
nuove.
