# Finestra del prompt

Il menu ├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝├ö├▓├ÿÔö£├ÂÔö£├éÔö¼ÔòØ├ö├Â┬╝Ôö£ÔöéStrumenti├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝├ö├▓├ÿ├ö├Â┬úÔö£├é├ö├Â┬ú├ö├╗├┤├ö├Â┬ú├ö├▓├║ della finestra del prompt raccoglie le analisi sul testo da mandare
all'agente. La finestra non ha una scorciatoia: si apre dal menu Strumenti, dal menu
dell'intestazione del pane agente e dalla proposta all'incolla lungo.

## Scadenza della cache e nota di passaggio

La finestra mostra quanto manca alla scadenza della cache della sessione di destinazione:

- per Claude Code la cache dura un'ora dall'ultima risposta: prima della scadenza dice quanti
  minuti mancano, dopo dice da quanto ├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝Ôö£ÔòæÔö£├ÂÔö£├éÔö¼ÔòØÔö£├ÂÔö£├éÔö£├½ scaduta;
- per gli altri agenti (Codex, opencode, GitHub Copilot CLI) non compare nessun timer, perch├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝Ôö£ÔòæÔö£├ÂÔö£├éÔö¼ÔòØ├ö├Â┬╝Ôö¼┬ó la
  durata della cache non ├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝Ôö£ÔòæÔö£├ÂÔö£├éÔö¼ÔòØÔö£├ÂÔö£├éÔö£├½ documentata.

Il suggerimento ├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝├ö├▓├ÿÔö£├ÂÔö£├éÔö¼ÔòØ├ö├Â┬╝Ôö£ÔöéInvia in una sessione nuova├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝├ö├▓├ÿ├ö├Â┬úÔö£├é├ö├Â┬ú├ö├╗├┤├ö├Â┬ú├ö├▓├║ compare quando il prompt non tocca nessuno dei file
della sessione e il contesto ├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝Ôö£ÔòæÔö£├ÂÔö£├éÔö¼ÔòØÔö£├ÂÔö£├éÔö£├½ gi├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝Ôö£ÔòæÔö£├ÂÔö£├éÔö¼├║├ö├Â┬úÔö¼├¡ grande (almeno 100.000 token). Con la cache scaduta compare
anche sotto quella soglia, perch├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝Ôö£ÔòæÔö£├ÂÔö£├éÔö¼ÔòØ├ö├Â┬╝Ôö¼┬ó il contesto verrebbe comunque riscritto.

Vicino alla compattazione automatica la finestra propone una nota di passaggio da mandare in una
sessione nuova, con il pulsante ├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝├ö├▓├ÿÔö£├ÂÔö£├éÔö¼ÔòØ├ö├Â┬╝Ôö£ÔöéCopia├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝├ö├▓├ÿ├ö├Â┬úÔö£├é├ö├Â┬ú├ö├╗├┤├ö├Â┬ú├ö├▓├║. La nota elenca i file modificati, i comandi con il loro
esito (per esempio `cargo test sql::` uscito con 101 e poi con 0) e i commit della sessione.

## Percorsi rinominati o cancellati

Quando il prompt cita un percorso che non esiste pi├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝Ôö£Ôòæ├ö├Â┬úÔö£├é├ö├Â┬ú├ö├╗├┤├ö├Â┬ú├ö├▓├ª nel workspace, la finestra guarda la
cronologia recente del repository (con il rilevamento delle rinomine) e aggiunge una nota:

- se il file ├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝Ôö£ÔòæÔö£├ÂÔö£├éÔö¼ÔòØÔö£├ÂÔö£├éÔö£├½ stato rinominato, la nota dice il nome nuovo e il commit che l'ha rinominato;
- se ├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝Ôö£ÔòæÔö£├ÂÔö£├éÔö¼ÔòØÔö£├ÂÔö£├éÔö£├½ stato cancellato, la nota dice il commit che l'ha cancellato.

Senza git, fuori da un repository o se il percorso non compare nella cronologia recente resta la
sola nota di file non trovato. I percorsi si confrontano relativi alla radice del repository,
scritti con `/` o `\`.

## Vincoli del progetto

Un progetto pu├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝Ôö£Ôòæ├ö├Â┬úÔö£├é├ö├Â┬ú├ö├▓├╣├ö├Â┬ú├ö├Â├▒ dichiarare le proprie regole in `.spritzer/constraints.json`, nella radice del
workspace. Il file ├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝Ôö£ÔòæÔö£├ÂÔö£├éÔö¼ÔòØÔö£├ÂÔö£├éÔö£├½ versionato con il repository e lo leggono sia Spritzer sia
`scripts/check-layers.ps1`: le regole stanno in un solo posto.

- `max_lines`: righe massime per file (`limit`), contate fino al blocco `#[cfg(test)]` se
  `until_test_module` ├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝Ôö£ÔòæÔö£├ÂÔö£├éÔö¼ÔòØÔö£├ÂÔö£├éÔö£├½ vero. Se un prompt chiede di modificare un file oltre il limite (es.
  ├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝├ö├▓├ÿÔö£├ÂÔö£├éÔö¼ÔòØ├ö├Â┬╝Ôö£Ôöéaggiungi a `usage.rs`├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝├ö├▓├ÿ├ö├Â┬úÔö£├é├ö├Â┬ú├ö├╗├┤├ö├Â┬ú├ö├▓├║), Spritzer lo segnala con il conteggio e la soglia.
- `forbidden_imports`: per ogni regola, una cartella (`folder`), un'espressione regolare da
  cercare nel prompt (`pattern`), eventuali sottocartelle escluse (`except`) e il testo della nota
  (`message`). Un prompt che, citando un file di quella cartella, chiede codice che corrisponde
  al `pattern` (es. `windows::` dentro `src/entity`) riceve la nota della regola.
- `budget`: il budget di leggerezza del progetto (`binary_kb`, `memory_mb`, `note`); un prompt che
  chiede di aggiungere una dipendenza o una libreria riceve una nota con il budget.

Senza `.spritzer/constraints.json` non ci sono note del progetto: restano i controlli generici.
I nomi di file senza cartella (es. `usage.rs`) si risolvono con i file del workspace.

## Controllo dei file di istruzioni

Quando si apre un file di istruzioni (`CLAUDE.md`, `AGENTS.md`, una skill o la memoria), la
finestra mostra:

- il peso di ogni sezione in token stimati e il totale del file;
- il confronto fra due copie (per esempio `CLAUDE.md` e `AGENTS.md`): se il file ├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝Ôö£ÔòæÔö£├ÂÔö£├éÔö¼ÔòØÔö£├ÂÔö£├éÔö£├½ identico lo
  dice, altrimenti mostra sezione per sezione quali mancano da una parte e quali sono cambiate,
  con il diff per righe;
- i riferimenti a file o simboli che non esistono nel workspace;
- i rimandi a file grandi letti interi: oltre 10.000 token stimati il file si segnala e si
  propone di indicare la sezione invece del file intero;
- le sezioni che riguardano una sola estensione di file (per esempio solo `.rs`), con la
  proposta di spostarle in `.claude/rules/` con un filtro `paths:`.

In questo repository il controllo segnala che `AGENTS.md` non ha la sezione ├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝├ö├▓├ÿÔö£├ÂÔö£├éÔö¼ÔòØ├ö├Â┬╝Ôö£ÔöéImplementazione con
subagenti├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝├ö├▓├ÿ├ö├Â┬úÔö£├é├ö├Â┬ú├ö├╗├┤├ö├Â┬ú├ö├▓├║ presente in `CLAUDE.md` e che nella sezione Documentazione ha in pi├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝Ôö£Ôòæ├ö├Â┬úÔö£├é├ö├Â┬ú├ö├╗├┤├ö├Â┬ú├ö├▓├ª la nota su
sccache.

## Indice momentaneo dei termini

Per la durata di una sessione di destinazione la finestra ricorda a che cosa si riferiscono i
termini del prompt come li scrivi: un percorso di file, un simbolo, un'etichetta
dell'interfaccia o una tabella. I termini si riconoscono senza badare a maiuscole, articoli e
singolare o plurale (├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝├ö├▓├ÿÔö£├ÂÔö£├éÔö¼ÔòØ├ö├Â┬╝Ôö£Ôöéil pannello del consumo├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝├ö├▓├ÿ├ö├Â┬úÔö£├é├ö├Â┬ú├ö├╗├┤├ö├Â┬ú├ö├▓├║ e ├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝├ö├▓├ÿÔö£├ÂÔö£├éÔö¼ÔòØ├ö├Â┬╝Ôö£Ôöéi pannelli del consumo├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝├ö├▓├ÿ├ö├Â┬úÔö£├é├ö├Â┬ú├ö├╗├┤├ö├Â┬ú├ö├▓├║ sono lo stesso
termine).

- Se un termine pu├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝Ôö£Ôòæ├ö├Â┬úÔö£├é├ö├Â┬ú├ö├▓├╣├ö├Â┬ú├ö├Â├▒ riferirsi a pi├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝Ôö£Ôòæ├ö├Â┬úÔö£├é├ö├Â┬ú├ö├╗├┤├ö├Â┬ú├ö├▓├ª destinazioni la finestra chiede di sceglierne una (in
  ├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝├ö├▓├ÿÔö£├ÂÔö£├éÔö¼ÔòØ├ö├Â┬╝Ôö£ÔöéScegli├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝├ö├▓├ÿ├ö├Â┬úÔö£├é├ö├Â┬ú├ö├╗├┤├ö├Â┬ú├ö├▓├║); una volta scelta, nella stessa sessione la domanda non si ripete.
- Nella sezione ├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝├ö├▓├ÿÔö£├ÂÔö£├éÔö¼ÔòØ├ö├Â┬╝Ôö£ÔöéPrima├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝├ö├▓├ÿ├ö├Â┬úÔö£├é├ö├Â┬ú├ö├╗├┤├ö├Â┬ú├ö├▓├║ i termini gi├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝Ôö£ÔòæÔö£├ÂÔö£├éÔö¼├║├ö├Â┬úÔö¼├¡ noti si completano mentre scrivi il prefisso.
- Se un termine gi├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝Ôö£ÔòæÔö£├ÂÔö£├éÔö¼├║├ö├Â┬úÔö¼├¡ noto compare in un'altra destinazione, per esempio dopo una rinomina, una
  nota lo segnala senza sostituire la scelta fatta.
- L'indice vale solo per la sessione: si svuota con `/clear` o alla fine della sessione. Non
  viene salvato su disco.

## Tipo di compito e caselle mancanti

Finestra per scrivere un prompt lungo con l'anteprima delle note prima dell'invio.

La finestra riconosce che tipo di compito chiede il prompt, dalle parole e dai verbi italiani
o inglesi:

- bug: correggere un errore, un crash, un test che non passa;
- feature: aggiungere o cambiare una funzione;
- refactor: rinominare, spostare, semplificare, riorganizzare;
- domanda: chiedere un perche', un come o una spiegazione (per esempio "perche' il pannello del
  consumo mostra il 50%?"). Per una domanda non ci sono caselle da compilare e la consegna e' una
  risposta;
- revisione: rivedere modifiche, un diff, un branch o una PR;
- documentazione: aggiornare una guida, un README o dei commenti.

Per ogni tipo elenca le caselle che mancano nel prompt, in italiano o in inglese secondo la lingua
dell'interfaccia:

- bug: comportamento osservato, riproduzione, verifica; un log o uno stack trace coprono il
  comportamento osservato e la riproduzione;
- feature: punto di avvio (menu, pulsante, scorciatoia, finestra) e cosa fa e su quali dati;
- refactor: perimetro e comportamento invariato;
- revisione: cosa rivedere e cosa controllare;
- documentazione: documento da aggiornare e cosa spiegare.

Se il prompt dichiara un perimetro ("modifica solo `src/entity/sql.rs`"), la finestra lo ricorda
e non chiede il perimetro nei refactor; il limite vale per quel file o per i file sotto quella
cartella. Un nome di file senza cartella vale per quel nome ovunque.

Quando si e' su un branch condiviso (`main`, `master`, `develop`, `trunk`) e il prompt di un
compito diverso da una domanda non dice come consegnare, la finestra avvisa di indicare la
consegna: commit, branch nuovo, push o PR. Se la consegna e' gia' scritta nel prompt, l'avviso non
compare. Nei refactor senza perimetro dichiarato la finestra ricorda di dire se la modifica resta
in un solo file o tocca anche chi lo chiama.

## Storico dei prompt

Lo storico guarda i transcript delle sessioni degli agenti di AGENTI e ricorda i prompt scritti a
mano: niente skill, niente riassunti di compattazione, niente brief dei subagent.

Cosa ricava:

- **Passaggi ripetuti**: un testo che compare in almeno tre prompt passati diventa una nota, con
  il testo letto dai transcript e la proposta di trasformarlo in un comando slash o in una regola
  nei file di istruzioni. Se uno dei transcript ├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝Ôö£ÔòæÔö£├ÂÔö£├éÔö¼ÔòØÔö£├ÂÔö£├éÔö£├½ stato cancellato, la nota indica le sessioni
  senza testo.
- **Rapporti caratteri/token per modello**: aggregati per modello dalle risposte dei transcript,
  usati per stimare il peso dei prompt.
- **Co-occorrenze parole/file**: quali parole compaiono insieme agli stessi file nei prompt passati.
- **Correzioni e interruzioni**: ogni prompt ├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝Ôö£ÔòæÔö£├ÂÔö£├éÔö¼ÔòØÔö£├ÂÔö£├éÔö£├½ etichettato guardando il prompt successivo (una
  correzione esplicita) o l'interruzione dell'utente. Questi dati si usano solo oltre una soglia
  di casi (almeno 30), sotto non producono previsioni.

**Dove salva**: le impronte dei prompt in `%LOCALAPPDATA%\spritzer\prompt-history.json`. Su disco
non finisce mai il testo dei prompt: quando una nota deve mostrarlo, Spritzer lo rilegge dai
transcript. Per questo, se un transcript ├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝Ôö£ÔòæÔö£├ÂÔö£├éÔö¼ÔòØÔö£├ÂÔö£├éÔö£├½ stato cancellato, il passaggio ripetuto si riconosce
ancora dalle impronte, ma il testo non si pu├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝Ôö£Ôòæ├ö├Â┬úÔö£├é├ö├Â┬ú├ö├▓├╣├ö├Â┬ú├ö├Â├▒ mostrare.

## Lint del prompt

Mentre scrivi, la finestra controlla il prompt con regole deterministiche e mostra le note con
l'intervallo di testo a cui si riferiscono:

- **Verifica assente**: un compito di codice senza un comando, un test o un risultato atteso.
- **Forma della risposta assente**: non dice che cosa restituire (diff, elenco, tabella, solo
  codice).
- **Operazione rischiosa senza vincoli**: `DROP`, `DELETE`, `rm -rf`, migrazione o produzione
  senza un perimetro nella stessa frase.
- **Verbi vaghi**: ├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝├ö├▓├ÿÔö£├ÂÔö£├éÔö¼ÔòØ├ö├Â┬╝Ôö£Ôöésistema├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝├ö├▓├ÿ├ö├Â┬úÔö£├é├ö├Â┬ú├ö├╗├┤├ö├Â┬ú├ö├▓├║, ├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝├ö├▓├ÿÔö£├ÂÔö£├éÔö¼ÔòØ├ö├Â┬╝Ôö£Ôöémigliora├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝├ö├▓├ÿ├ö├Â┬úÔö£├é├ö├Â┬ú├ö├╗├┤├ö├Â┬ú├ö├▓├║, ├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝├ö├▓├ÿÔö£├ÂÔö£├éÔö¼ÔòØ├ö├Â┬╝Ôö£Ôöédai un'occhiata├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝├ö├▓├ÿ├ö├Â┬úÔö£├é├ö├Â┬ú├ö├╗├┤├ö├Â┬ú├ö├▓├║, ├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝├ö├▓├ÿÔö£├ÂÔö£├éÔö¼ÔòØ├ö├Â┬╝Ôö£Ôöéottimizza├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝├ö├▓├ÿ├ö├Â┬úÔö£├é├ö├Â┬ú├ö├╗├┤├ö├Â┬ú├ö├▓├║ senza un file o un
  simbolo nella stessa frase.
- **Riferimenti non risolti**: ├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝├ö├▓├ÿÔö£├ÂÔö£├éÔö¼ÔòØ├ö├Â┬╝Ôö£Ôöésistemalo├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝├ö├▓├ÿ├ö├Â┬úÔö£├é├ö├Â┬ú├ö├╗├┤├ö├Â┬ú├ö├▓├║, ├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝├ö├▓├ÿÔö£├ÂÔö£├éÔö¼ÔòØ├ö├Â┬╝Ôö£Ôöécome dicevamo prima├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝├ö├▓├ÿ├ö├Â┬úÔö£├é├ö├Â┬ú├ö├╗├┤├ö├Â┬ú├ö├▓├║, ├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝├ö├▓├ÿÔö£├ÂÔö£├éÔö¼ÔòØ├ö├Â┬╝Ôö£Ôöél'altro file├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝├ö├▓├ÿ├ö├Â┬úÔö£├é├ö├Â┬ú├ö├╗├┤├ö├Â┬ú├ö├▓├║ e simili che
  rimandano a qualcosa che l'agente non ha.
- **Enfasi**: parole in maiuscolo, parole d'allarme e `!!`.
- **Requisiti attenuati**: ├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝├ö├▓├ÿÔö£├ÂÔö£├éÔö¼ÔòØ├ö├Â┬╝Ôö£Ôöése possibile├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝├ö├▓├ÿ├ö├Â┬úÔö£├é├ö├Â┬ú├ö├╗├┤├ö├Â┬ú├ö├▓├║, ├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝├ö├▓├ÿÔö£├ÂÔö£├éÔö¼ÔòØ├ö├Â┬╝Ôö£Ôöéprova a├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝├ö├▓├ÿ├ö├Â┬úÔö£├é├ö├Â┬ú├ö├╗├┤├ö├Â┬ú├ö├▓├║, ├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝├ö├▓├ÿÔö£├ÂÔö£├éÔö¼ÔòØ├ö├Â┬╝Ôö£Ôöémagari├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝├ö├▓├ÿ├ö├Â┬úÔö£├é├ö├Â┬ú├ö├╗├┤├ö├Â┬ú├ö├▓├║ accanto a un imperativo.
- **Negazioni**: ├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝├ö├▓├ÿÔö£├ÂÔö£├éÔö¼ÔòØ├ö├Â┬╝Ôö£Ôöénon usare├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝├ö├▓├ÿ├ö├Â┬úÔö£├é├ö├Â┬ú├ö├╗├┤├ö├Â┬ú├ö├▓├║, ├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝├ö├▓├ÿÔö£├ÂÔö£├éÔö¼ÔòØ├ö├Â┬╝Ôö£Ôöéevita├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝├ö├▓├ÿ├ö├Â┬úÔö£├é├ö├Â┬ú├ö├╗├┤├ö├Â┬ú├ö├▓├║, ├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝├ö├▓├ÿÔö£├ÂÔö£├éÔö¼ÔòØ├ö├Â┬╝Ôö£Ôöémai├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝├ö├▓├ÿ├ö├Â┬úÔö£├é├ö├Â┬ú├ö├╗├┤├ö├Â┬ú├ö├▓├║ al posto della forma positiva.
- **Richieste sparse nella prosa**: tre o pi├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝Ôö£Ôòæ├ö├Â┬úÔö£├é├ö├Â┬ú├ö├╗├┤├ö├Â┬ú├ö├▓├ª imperativi nello stesso paragrafo, da mettere in un
  elenco numerato.
- **Materiale non delimitato**: un blocco lungo senza tag o recinzione di codice, oppure una
  domanda messa prima di un blocco lungo.
- **Contraddizioni e ripetizioni**: ├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝├ö├▓├ÿÔö£├ÂÔö£├éÔö¼ÔòØ├ö├Â┬╝Ôö£Ôöésempre X├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝├ö├▓├ÿ├ö├Â┬úÔö£├é├ö├Â┬ú├ö├╗├┤├ö├Â┬ú├ö├▓├║ e ├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝├ö├▓├ÿÔö£├ÂÔö£├éÔö¼ÔòØ├ö├Â┬╝Ôö£Ôöémai X├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝├ö├▓├ÿ├ö├Â┬úÔö£├é├ö├Â┬ú├ö├╗├┤├ö├Â┬ú├ö├▓├║ sullo stesso termine.
- **Formule a vuoto**: ├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝├ö├▓├ÿÔö£├ÂÔö£├éÔö¼ÔòØ├ö├Â┬╝Ôö£Ôöépensa passo passo├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝├ö├▓├ÿ├ö├Â┬úÔö£├é├ö├Â┬ú├ö├╗├┤├ö├Â┬ú├ö├▓├║, ├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝├ö├▓├ÿÔö£├ÂÔö£├éÔö¼ÔòØ├ö├Â┬╝Ôö£Ôöésii accurato├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝├ö├▓├ÿ├ö├Â┬úÔö£├é├ö├Â┬ú├ö├╗├┤├ö├Â┬ú├ö├▓├║, ├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝├ö├▓├ÿÔö£├ÂÔö£├éÔö¼ÔòØ├ö├Â┬╝Ôö£Ôöéricontrolla├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝├ö├▓├ÿ├ö├Â┬úÔö£├é├ö├Â┬ú├ö├╗├┤├ö├Â┬ú├ö├▓├║ senza un controllo
  preciso.

Le regole valgono per l'italiano e per l'inglese. Le parole dentro il codice in linea o in un
blocco di codice non producono note.

La gravit├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝Ôö£ÔòæÔö£├ÂÔö£├éÔö¼├║├ö├Â┬úÔö¼├¡ di una nota dipende da dove si trova il prompt e dall'agente di destinazione:

- al primo prompt di una sessione le note sono pi├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝Ôö£Ôòæ├ö├Â┬úÔö£├é├ö├Â┬ú├ö├╗├┤├ö├Â┬ú├ö├▓├ª gravi; nei prompt successivi scendono di un
  livello quelle che si risolvono con il contesto gi├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝Ôö£ÔòæÔö£├ÂÔö£├éÔö¼├║├ö├Â┬úÔö¼├¡ presente;
- dopo una compattazione recente del contesto, i riferimenti che rimandano a prima del
  riassunto (├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝├ö├▓├ÿÔö£├ÂÔö£├éÔö¼ÔòØ├ö├Â┬╝Ôö£Ôöécome dicevamo prima├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝├ö├▓├ÿ├ö├Â┬úÔö£├é├ö├Â┬ú├ö├╗├┤├ö├Â┬ú├ö├▓├║) tornano una nota di gravit├ö├Â┬úÔö£├é├ö├Â┬úÔö£├®├ö├Â┬╝Ôö£ÔòæÔö£├ÂÔö£├éÔö¼├║├ö├Â┬úÔö¼├¡ media;
- con un agente di destinazione noto (Claude Code, Codex, GitHub Copilot CLI, opencode,
  Antigravity) le note puramente stilistiche (enfasi, requisiti attenuati, negazioni, formule a
  vuoto) scendono di un livello; con un agente sconosciuto restano piene;
- una risposta breve a una domanda dell'agente non riceve note.

Ogni regola si spegne con il pulsante sulla sua nota: resta spenta per quel workspace e si
riaccende dalle sue impostazioni. Senza note visibili, le regole spente restano elencate e
riaccendibili nelle impostazioni del workspace.

**Dove salva**: le regole spente nel `layout.json` del workspace, campo `prompt_lint_disabled`,
mai nella cartella del progetto. Un `layout.json` senza il campo ha tutte le regole attive.

## File probabili dalla descrizione

Quando il prompt descrive a parole una parte dell'app o del progetto (Ôö£├ÂÔö£├éÔö¼ÔòØ├ö├Â┬╝Ôö¼├│la voce Stacca in una
finestra non funzionaÔö£├ÂÔö£├éÔö¼ÔòØÔö£├ÂÔö£ÔûôÔö£Ôòú, Ôö£├ÂÔö£├éÔö¼ÔòØ├ö├Â┬╝Ôö¼├│il pannello del consumoÔö£├ÂÔö£├éÔö¼ÔòØÔö£├ÂÔö£ÔûôÔö£Ôòú), la finestra propone pochi file probabili da
aggiungere al Ôö£├ÂÔö£├éÔö¼ÔòØ├ö├Â┬╝Ôö¼├│DopoÔö£├ÂÔö£├éÔö¼ÔòØÔö£├ÂÔö£ÔûôÔö£Ôòú.

- Sono proposte: entrano nel Ôö£├ÂÔö£├éÔö¼ÔòØ├ö├Â┬╝Ôö¼├│DopoÔö£├ÂÔö£├éÔö¼ÔòØÔö£├ÂÔö£ÔûôÔö£Ôòú solo con un click, mai da sole.
- Ogni proposta dice da dove viene: etichetta trovata nel codice, etichetta tradotta da una
  tabella di traduzione, titolo della documentazione del progetto, oppure un file giÔö£├ÂÔö£├éÔö¼├║├ö├Â┬úÔö£┬í toccato da
  un prompt simile dello storico.
- Le etichette fra virgolette o dopo Ôö£├ÂÔö£├éÔö¼ÔòØ├ö├Â┬╝Ôö¼├│la voceÔö£├ÂÔö£├éÔö¼ÔòØÔö£├ÂÔö£ÔûôÔö£Ôòú, Ôö£├ÂÔö£├éÔö¼ÔòØ├ö├Â┬╝Ôö¼├│il pulsanteÔö£├ÂÔö£├éÔö¼ÔòØÔö£├ÂÔö£ÔûôÔö£Ôòú, Ôö£├ÂÔö£├éÔö¼ÔòØ├ö├Â┬╝Ôö¼├│il menuÔö£├ÂÔö£├éÔö¼ÔòØÔö£├ÂÔö£ÔûôÔö£Ôòú (e gli equivalenti
  inglesi) si cercano nel codice cosÔö£├ÂÔö£├éÔö¼├║├ö├Â┬╝├ö├▓├ÿ come sono. Con le tabelle di traduzione (`i18n.rs` in
  Spritzer, file JSON di lingua, `.po`, `.resx` altrove) l'etichetta italiana porta anche a
  quella inglese e viceversa, e alla chiave usata dal codice.
- I titoli della documentazione del progetto (in Spritzer `docs/kb/` e
  `docs/ARCHITETTURA.md`) accostati alle parole del prompt portano ai file del codice che li
  nominano.
- In un workspace senza tabelle di traduzione resta solo la ricerca letterale (e la
  documentazione o lo storico se presenti), senza errori.
- Limite: sono suggerimenti per parole, non capiscono il significato; i file proposti vanno
  controllati prima di aggiungerli.

## Conflitti fra prompt e istruzioni

- Se il prompt contraddice una regola scritta nei file di istruzioni del workspace (`CLAUDE.md`,
  `AGENTS.md`), accanto al prompt compare una nota informativa che cita la regola e il file.
  Per esempio, con Ôö£├ÂÔö£├éÔö¼ÔòØ├ö├Â┬╝Ôö¼├│Gli studi e gli approfondimenti vanno in `docs/studi/`Ôö£├ÂÔö£├éÔö¼ÔòØÔö£├ÂÔö£ÔûôÔö£Ôòú in `CLAUDE.md` e
  Ôö£├ÂÔö£├éÔö¼ÔòØ├ö├Â┬╝Ôö¼├│scrivi lo studio in `docs/kb/`Ôö£├ÂÔö£├éÔö¼ÔòØÔö£├ÂÔö£ÔûôÔö£Ôòú nel prompt, la nota segnala il possibile conflitto.
- La nota non blocca mai l'invio: un prompt puÔö£├ÂÔö£├éÔö¼├║Ôö£├ÂÔö£ÔòùÔö£Ôöñ voler cambiare una regola di proposito.
- Non compare nessuna nota quando il prompt indica la stessa destinazione della regola, quando
  parla di un altro soggetto o quando non chiede dove mettere qualcosa.
- Il riconoscimento Ôö£├ÂÔö£├éÔö¼├║├ö├Â┬╝├ö├Â├ë prudente: considera solo frasi con un verbo chiaro, un soggetto semplice
  e una destinazione con forma di percorso (cartella o file); nel dubbio non mostra nulla.
  Anche le regole sono confrontate solo fra soggetti uguali (per esempio studio/studi) e
  destinazioni diverse non annidate (studi dentro `docs/studi/schede/` non Ôö£├ÂÔö£├éÔö¼├║├ö├Â┬╝├ö├Â├ë un conflitto).
- Si considerano anche i divieti: una regola Ôö£├ÂÔö£├éÔö¼ÔòØ├ö├Â┬╝Ôö¼├│gli studi vanno in `docs/studi/`Ôö£├ÂÔö£├éÔö¼ÔòØÔö£├ÂÔö£ÔûôÔö£Ôòú e un prompt
  Ôö£├ÂÔö£├éÔö¼ÔòØ├ö├Â┬╝Ôö¼├│non scrivere lo studio in `docs/studi/`Ôö£├ÂÔö£├éÔö¼ÔòØÔö£├ÂÔö£ÔûôÔö£Ôòú sono in conflitto.
## Rischio secondo i permessi veri

Quando il prompt chiede un'operazione rischiosa senza vincoli, la finestra guarda quello che
l'agente pu├ö├Â┬ú├ö├╗├┤ davvero fare nel workspace invece di fermarsi alle parole:

- Se il prompt chiede una scrittura SQL (`DELETE`, `UPDATE`, `DROP`, `TRUNCATE`, ├ö├Â┬╝Ôö¼┬ócancella├ö├Â┬╝├ö├▓├╣,
  ├ö├Â┬╝Ôö¼┬óelimina├ö├Â┬╝├ö├▓├╣, ├ö├Â┬╝Ôö¼┬óaggiorna├ö├Â┬╝├ö├▓├╣Ôö£├ÂÔö£├ºÔö¼┬¼) parlando di tabelle, righe o colonne, la nota sale di gravit├ö├Â┬úÔö£├¡ alta
  quando la connessione citata, o una connessione del workspace, permette le scritture
  dall'agente (`cli_writes` attivo): la nota chiede come si riconoscono i duplicati e una
  `SELECT` di controllo prima della `DELETE`. Con la connessione in sola lettura la nota diventa
  informativa, perch├ö├Â┬úÔö¼┬½ l'agente non potr├ö├Â┬úÔö£├¡ eseguire la scrittura.
- Se il prompt chiede `rebase`, `push`, `reset --hard` o un'altra operazione che riscrive la
  cronologia git, la nota ├ö├Â┬úÔö¼ÔöÉ alta sul branch principale o di integrazione (`main`, `master`,
  `develop`) e media su un branch di feature.

## Affermazioni sul progetto verificate

Prima che il prompt parta, le affermazioni sul progetto vengono controllate e ognuna ha un
esito: **confermato**, **smentito** oppure **non verificabile**. Le affermazioni non verificabili
non danno note (per esempio ├ö├Â┬╝Ôö¼┬óin produzione funziona├ö├Â┬╝├ö├▓├╣).

I controlli riguardano:

- l'esistenza di un file citato;
- la posizione di un simbolo (├ö├Â┬╝Ôö¼┬ó`paste_text` sta in `app.rs`├ö├Â┬╝├ö├▓├╣);
- le relazioni fra simboli (├ö├Â┬╝Ôö¼┬ó`forward_notes` chiama `paste_text`├ö├Â┬╝├ö├▓├╣: un uso dentro il corpo del
  chiamante, fra la sua definizione e quella successiva);
- la quantit├ö├Â┬úÔö£├¡ di righe di un file;
- l'esito dei test rispetto all'ultimo comando eseguito nel terminale (├ö├Â┬╝Ôö¼┬óil test ora passa├ö├Â┬╝├ö├▓├╣);
- il lavoro gi├ö├Â┬úÔö£├¡ committato (├ö├Â┬╝Ôö¼┬óho gi├ö├Â┬úÔö£├¡ fatto il commit├ö├Â┬╝├ö├▓├╣), controllato con lo stato di git;
- le tabelle e le colonne del database (├ö├Â┬╝Ôö¼┬óla tabella ordini ha la colonna stato├ö├Â┬╝├ö├▓├╣).

Le affermazioni confermate di solito non danno note; fanno eccezione i file oltre il limite di
righe dichiarato dal progetto, che ricevono una nota con il numero di righe prima dei test e il
limite.

Le smentite hanno una nota con la correzione proposta e il pulsante ├ö├Â┬╝Ôö¼┬óAggiungi la correzione├ö├Â┬╝├ö├▓├╣,
che scrive il dato vero fra i riferimenti del prompt (per esempio la posizione vera di un
simbolo, l'uscita vera dell'ultimo comando, l'elenco delle colonne della tabella).

## Raggio d'azione e divisione del lavoro

Prima dell'invio, per i simboli citati nel prompt la finestra mostra chi li usa e quali test li
coprono:

- i chiamanti sono raggruppati per file (per esempio i tre chiamanti in `keys.rs`, quello in
  `drop_glue.rs` e quello in `app.rs`); un uso Ôö£┬┐ considerato di test se sta in un file di test
  per percorso (`tests/`, nomi `*_test.*` o `*.spec.*`) oppure dopo la riga `#[cfg(test)]` del
  file;
- se nessun test usa il simbolo, la nota lo dice (Ôö¼┬¢nessun test usa ├ö├ç┬¬Ôö¼Ôòù).

La dimensione del compito (file, aree dell'app, richieste attese) viene stimata dallo storico dei
prompt simili; se lo storico non Ôö£┬┐ disponibile la stima non compare e il resto delle note resta
uguale.

Se il prompt contiene richieste indipendenti che toccano file disgiunti, la nota propone di
dividerle in workspace su worktree git (i workspace si creano dal menu `├ö├╗┬Ñ`). Il numero massimo di
agenti paralleli si imposta con `max_parallel_agents` in `%APPDATA%\spritzer\config.toml`
(predefinito 4). Se due richieste toccano lo stesso file la proposta di divisione non compare.

## Riduzioni del materiale incollato

- **Colori del terminale**: le sequenze di escape ANSI (colori, iperlink, titolo) spariscono; il
  risultato ├¿ uguale a quello del testo copiato senza colori.
- **Log ripetitivo**: numeri, id, indirizzi IP e percorsi diventano segnaposto (`<N>`, `<ID>`,
  `<IP>`, `<PERCORSO>`), e le righe con lo stesso modello si raggruppano in `[xN] modello` (per
  esempio `[x38] test <NOME> ... ok`). Le righe d'errore, il panic con i valori attesi e trovati,
  il riepilogo `test result:` e i frame di stack restano interi.
- **Stack trace**: dei frame di Rust (anche il backtrace MSVC), .NET, Python e JavaScript restano
  quelli il cui file ├¿ nel workspace del progetto, compattati in una riga ciascuno; gli altri
  diventano una riga con il conteggio (`6 frame di std e core omessi`, oppure `N frame omessi`).
  Il messaggio d'errore che precede lo stack resta com'├¿.
- **JSON**: gli array con pi├╣ di tre elementi diventano un elemento d'esempio pi├╣ il numero degli
  altri (`...+199 elementi della stessa forma (su 200)`), anche nei campi annidati; il JSON corto
  resta intero.
- **Griglie di risultati**: tabelle ASCII, Markdown o TSV con pi├╣ di cinque righe diventano
  intestazione, prime cinque righe e conteggio (`... 100 righe in totale, 95 omesse`).
- **Segreti**: le stringhe ad alta entropia (token, chiavi, hash) diventano `<segreto>`, lasciando
  il resto della riga (per esempio `Authorization: Bearer <segreto>`). Gli UUID restano interi.

Limiti: l'analisi ├¿ pura e non modifica i file; il log di esempio `cargo test sql::` scende da
circa 2.100 a circa 380 token.
