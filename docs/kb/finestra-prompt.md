# Finestra del prompt

Il menu ├ö├Â┬╝Ôö¼┬óStrumenti├ö├Â┬╝├ö├▓├╣ della finestra del prompt raccoglie le analisi sul testo da mandare
all'agente. La finestra non ha una scorciatoia: si apre dal menu Strumenti, dal menu
dell'intestazione del pane agente e dalla proposta all'incolla lungo.

## Scadenza della cache e nota di passaggio

La finestra mostra quanto manca alla scadenza della cache della sessione di destinazione:

- per Claude Code la cache dura un'ora dall'ultima risposta: prima della scadenza dice quanti
  minuti mancano, dopo dice da quanto ├ö├Â┬úÔö¼ÔöÉ scaduta;
- per gli altri agenti (Codex, opencode, GitHub Copilot CLI) non compare nessun timer, perch├ö├Â┬úÔö¼┬½ la
  durata della cache non ├ö├Â┬úÔö¼ÔöÉ documentata.

Il suggerimento ├ö├Â┬╝Ôö¼┬óInvia in una sessione nuova├ö├Â┬╝├ö├▓├╣ compare quando il prompt non tocca nessuno dei file
della sessione e il contesto ├ö├Â┬úÔö¼ÔöÉ gi├ö├Â┬úÔö£├¡ grande (almeno 100.000 token). Con la cache scaduta compare
anche sotto quella soglia, perch├ö├Â┬úÔö¼┬½ il contesto verrebbe comunque riscritto.

Vicino alla compattazione automatica la finestra propone una nota di passaggio da mandare in una
sessione nuova, con il pulsante ├ö├Â┬╝Ôö¼┬óCopia├ö├Â┬╝├ö├▓├╣. La nota elenca i file modificati, i comandi con il loro
esito (per esempio `cargo test sql::` uscito con 101 e poi con 0) e i commit della sessione.

## Percorsi rinominati o cancellati

Quando il prompt cita un percorso che non esiste pi├ö├Â┬ú├ö├▓├║ nel workspace, la finestra guarda la
cronologia recente del repository (con il rilevamento delle rinomine) e aggiunge una nota:

- se il file ├ö├Â┬úÔö¼ÔöÉ stato rinominato, la nota dice il nome nuovo e il commit che l'ha rinominato;
- se ├ö├Â┬úÔö¼ÔöÉ stato cancellato, la nota dice il commit che l'ha cancellato.

Senza git, fuori da un repository o se il percorso non compare nella cronologia recente resta la
sola nota di file non trovato. I percorsi si confrontano relativi alla radice del repository,
scritti con `/` o `\`.

## Vincoli del progetto

Un progetto pu├ö├Â┬ú├ö├╗├┤ dichiarare le proprie regole in `.spritzer/constraints.json`, nella radice del
workspace. Il file ├ö├Â┬úÔö¼ÔöÉ versionato con il repository e lo leggono sia Spritzer sia
`scripts/check-layers.ps1`: le regole stanno in un solo posto.

- `max_lines`: righe massime per file (`limit`), contate fino al blocco `#[cfg(test)]` se
  `until_test_module` ├ö├Â┬úÔö¼ÔöÉ vero. Se un prompt chiede di modificare un file oltre il limite (es.
  ├ö├Â┬╝Ôö¼┬óaggiungi a `usage.rs`├ö├Â┬╝├ö├▓├╣), Spritzer lo segnala con il conteggio e la soglia.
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
- il confronto fra due copie (per esempio `CLAUDE.md` e `AGENTS.md`): se il file ├ö├Â┬úÔö¼ÔöÉ identico lo
  dice, altrimenti mostra sezione per sezione quali mancano da una parte e quali sono cambiate,
  con il diff per righe;
- i riferimenti a file o simboli che non esistono nel workspace;
- i rimandi a file grandi letti interi: oltre 10.000 token stimati il file si segnala e si
  propone di indicare la sezione invece del file intero;
- le sezioni che riguardano una sola estensione di file (per esempio solo `.rs`), con la
  proposta di spostarle in `.claude/rules/` con un filtro `paths:`.

In questo repository il controllo segnala che `AGENTS.md` non ha la sezione ├ö├Â┬╝Ôö¼┬óImplementazione con
subagenti├ö├Â┬╝├ö├▓├╣ presente in `CLAUDE.md` e che nella sezione Documentazione ha in pi├ö├Â┬ú├ö├▓├║ la nota su
sccache.

## Indice momentaneo dei termini

Per la durata di una sessione di destinazione la finestra ricorda a che cosa si riferiscono i
termini del prompt come li scrivi: un percorso di file, un simbolo, un'etichetta
dell'interfaccia o una tabella. I termini si riconoscono senza badare a maiuscole, articoli e
singolare o plurale (├ö├Â┬╝Ôö¼┬óil pannello del consumo├ö├Â┬╝├ö├▓├╣ e ├ö├Â┬╝Ôö¼┬ói pannelli del consumo├ö├Â┬╝├ö├▓├╣ sono lo stesso
termine).

- Se un termine pu├ö├Â┬ú├ö├╗├┤ riferirsi a pi├ö├Â┬ú├ö├▓├║ destinazioni la finestra chiede di sceglierne una (in
  ├ö├Â┬╝Ôö¼┬óScegli├ö├Â┬╝├ö├▓├╣); una volta scelta, nella stessa sessione la domanda non si ripete.
- Nella sezione ├ö├Â┬╝Ôö¼┬óPrima├ö├Â┬╝├ö├▓├╣ i termini gi├ö├Â┬úÔö£├¡ noti si completano mentre scrivi il prefisso.
- Se un termine gi├ö├Â┬úÔö£├¡ noto compare in un'altra destinazione, per esempio dopo una rinomina, una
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
  nei file di istruzioni. Se uno dei transcript ├ö├Â┬úÔö¼ÔöÉ stato cancellato, la nota indica le sessioni
  senza testo.
- **Rapporti caratteri/token per modello**: aggregati per modello dalle risposte dei transcript,
  usati per stimare il peso dei prompt.
- **Co-occorrenze parole/file**: quali parole compaiono insieme agli stessi file nei prompt passati.
- **Correzioni e interruzioni**: ogni prompt ├ö├Â┬úÔö¼ÔöÉ etichettato guardando il prompt successivo (una
  correzione esplicita) o l'interruzione dell'utente. Questi dati si usano solo oltre una soglia
  di casi (almeno 30), sotto non producono previsioni.

**Dove salva**: le impronte dei prompt in `%LOCALAPPDATA%\spritzer\prompt-history.json`. Su disco
non finisce mai il testo dei prompt: quando una nota deve mostrarlo, Spritzer lo rilegge dai
transcript. Per questo, se un transcript ├ö├Â┬úÔö¼ÔöÉ stato cancellato, il passaggio ripetuto si riconosce
ancora dalle impronte, ma il testo non si pu├ö├Â┬ú├ö├╗├┤ mostrare.

## Lint del prompt

Mentre scrivi, la finestra controlla il prompt con regole deterministiche e mostra le note con
l'intervallo di testo a cui si riferiscono:

- **Verifica assente**: un compito di codice senza un comando, un test o un risultato atteso.
- **Forma della risposta assente**: non dice che cosa restituire (diff, elenco, tabella, solo
  codice).
- **Operazione rischiosa senza vincoli**: `DROP`, `DELETE`, `rm -rf`, migrazione o produzione
  senza un perimetro nella stessa frase.
- **Verbi vaghi**: ├ö├Â┬╝Ôö¼┬ósistema├ö├Â┬╝├ö├▓├╣, ├ö├Â┬╝Ôö¼┬ómigliora├ö├Â┬╝├ö├▓├╣, ├ö├Â┬╝Ôö¼┬ódai un'occhiata├ö├Â┬╝├ö├▓├╣, ├ö├Â┬╝Ôö¼┬óottimizza├ö├Â┬╝├ö├▓├╣ senza un file o un
  simbolo nella stessa frase.
- **Riferimenti non risolti**: ├ö├Â┬╝Ôö¼┬ósistemalo├ö├Â┬╝├ö├▓├╣, ├ö├Â┬╝Ôö¼┬ócome dicevamo prima├ö├Â┬╝├ö├▓├╣, ├ö├Â┬╝Ôö¼┬ól'altro file├ö├Â┬╝├ö├▓├╣ e simili che
  rimandano a qualcosa che l'agente non ha.
- **Enfasi**: parole in maiuscolo, parole d'allarme e `!!`.
- **Requisiti attenuati**: ├ö├Â┬╝Ôö¼┬óse possibile├ö├Â┬╝├ö├▓├╣, ├ö├Â┬╝Ôö¼┬óprova a├ö├Â┬╝├ö├▓├╣, ├ö├Â┬╝Ôö¼┬ómagari├ö├Â┬╝├ö├▓├╣ accanto a un imperativo.
- **Negazioni**: ├ö├Â┬╝Ôö¼┬ónon usare├ö├Â┬╝├ö├▓├╣, ├ö├Â┬╝Ôö¼┬óevita├ö├Â┬╝├ö├▓├╣, ├ö├Â┬╝Ôö¼┬ómai├ö├Â┬╝├ö├▓├╣ al posto della forma positiva.
- **Richieste sparse nella prosa**: tre o pi├ö├Â┬ú├ö├▓├║ imperativi nello stesso paragrafo, da mettere in un
  elenco numerato.
- **Materiale non delimitato**: un blocco lungo senza tag o recinzione di codice, oppure una
  domanda messa prima di un blocco lungo.
- **Contraddizioni e ripetizioni**: ├ö├Â┬╝Ôö¼┬ósempre X├ö├Â┬╝├ö├▓├╣ e ├ö├Â┬╝Ôö¼┬ómai X├ö├Â┬╝├ö├▓├╣ sullo stesso termine.
- **Formule a vuoto**: ├ö├Â┬╝Ôö¼┬ópensa passo passo├ö├Â┬╝├ö├▓├╣, ├ö├Â┬╝Ôö¼┬ósii accurato├ö├Â┬╝├ö├▓├╣, ├ö├Â┬╝Ôö¼┬óricontrolla├ö├Â┬╝├ö├▓├╣ senza un controllo
  preciso.

Le regole valgono per l'italiano e per l'inglese. Le parole dentro il codice in linea o in un
blocco di codice non producono note.

La gravit├ö├Â┬úÔö£├¡ di una nota dipende da dove si trova il prompt e dall'agente di destinazione:

- al primo prompt di una sessione le note sono pi├ö├Â┬ú├ö├▓├║ gravi; nei prompt successivi scendono di un
  livello quelle che si risolvono con il contesto gi├ö├Â┬úÔö£├¡ presente;
- dopo una compattazione recente del contesto, i riferimenti che rimandano a prima del
  riassunto (├ö├Â┬╝Ôö¼┬ócome dicevamo prima├ö├Â┬╝├ö├▓├╣) tornano una nota di gravit├ö├Â┬úÔö£├¡ media;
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

Quando il prompt descrive a parole una parte dell'app o del progetto (Ôö¼┬¢la voce Stacca in una
finestra non funzionaÔö¼Ôòù, Ôö¼┬¢il pannello del consumoÔö¼Ôòù), la finestra propone pochi file probabili da
aggiungere al Ôö¼┬¢DopoÔö¼Ôòù.

- Sono proposte: entrano nel Ôö¼┬¢DopoÔö¼Ôòù solo con un click, mai da sole.
- Ogni proposta dice da dove viene: etichetta trovata nel codice, etichetta tradotta da una
  tabella di traduzione, titolo della documentazione del progetto, oppure un file giÔö£├í toccato da
  un prompt simile dello storico.
- Le etichette fra virgolette o dopo Ôö¼┬¢la voceÔö¼Ôòù, Ôö¼┬¢il pulsanteÔö¼Ôòù, Ôö¼┬¢il menuÔö¼Ôòù (e gli equivalenti
  inglesi) si cercano nel codice cosÔö£┬╝ come sono. Con le tabelle di traduzione (`i18n.rs` in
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
  Per esempio, con Ôö¼┬¢Gli studi e gli approfondimenti vanno in `docs/studi/`Ôö¼Ôòù in `CLAUDE.md` e
  Ôö¼┬¢scrivi lo studio in `docs/kb/`Ôö¼Ôòù nel prompt, la nota segnala il possibile conflitto.
- La nota non blocca mai l'invio: un prompt puÔö£Ôûô voler cambiare una regola di proposito.
- Non compare nessuna nota quando il prompt indica la stessa destinazione della regola, quando
  parla di un altro soggetto o quando non chiede dove mettere qualcosa.
- Il riconoscimento Ôö£┬┐ prudente: considera solo frasi con un verbo chiaro, un soggetto semplice
  e una destinazione con forma di percorso (cartella o file); nel dubbio non mostra nulla.
  Anche le regole sono confrontate solo fra soggetti uguali (per esempio studio/studi) e
  destinazioni diverse non annidate (studi dentro `docs/studi/schede/` non Ôö£┬┐ un conflitto).
- Si considerano anche i divieti: una regola Ôö¼┬¢gli studi vanno in `docs/studi/`Ôö¼Ôòù e un prompt
  Ôö¼┬¢non scrivere lo studio in `docs/studi/`Ôö¼Ôòù sono in conflitto.
## Rischio secondo i permessi veri

Quando il prompt chiede un'operazione rischiosa senza vincoli, la finestra guarda quello che
l'agente pu├▓ davvero fare nel workspace invece di fermarsi alle parole:

- Se il prompt chiede una scrittura SQL (`DELETE`, `UPDATE`, `DROP`, `TRUNCATE`, ┬½cancella┬╗,
  ┬½elimina┬╗, ┬½aggiorna┬╗ÔÇª) parlando di tabelle, righe o colonne, la nota sale di gravit├á alta
  quando la connessione citata, o una connessione del workspace, permette le scritture
  dall'agente (`cli_writes` attivo): la nota chiede come si riconoscono i duplicati e una
  `SELECT` di controllo prima della `DELETE`. Con la connessione in sola lettura la nota diventa
  informativa, perch├® l'agente non potr├á eseguire la scrittura.
- Se il prompt chiede `rebase`, `push`, `reset --hard` o un'altra operazione che riscrive la
  cronologia git, la nota ├¿ alta sul branch principale o di integrazione (`main`, `master`,
  `develop`) e media su un branch di feature.

## Affermazioni sul progetto verificate

Prima che il prompt parta, le affermazioni sul progetto vengono controllate e ognuna ha un
esito: **confermato**, **smentito** oppure **non verificabile**. Le affermazioni non verificabili
non danno note (per esempio ┬½in produzione funziona┬╗).

I controlli riguardano:

- l'esistenza di un file citato;
- la posizione di un simbolo (┬½`paste_text` sta in `app.rs`┬╗);
- le relazioni fra simboli (┬½`forward_notes` chiama `paste_text`┬╗: un uso dentro il corpo del
  chiamante, fra la sua definizione e quella successiva);
- la quantit├á di righe di un file;
- l'esito dei test rispetto all'ultimo comando eseguito nel terminale (┬½il test ora passa┬╗);
- il lavoro gi├á committato (┬½ho gi├á fatto il commit┬╗), controllato con lo stato di git;
- le tabelle e le colonne del database (┬½la tabella ordini ha la colonna stato┬╗).

Le affermazioni confermate di solito non danno note; fanno eccezione i file oltre il limite di
righe dichiarato dal progetto, che ricevono una nota con il numero di righe prima dei test e il
limite.

Le smentite hanno una nota con la correzione proposta e il pulsante ┬½Aggiungi la correzione┬╗,
che scrive il dato vero fra i riferimenti del prompt (per esempio la posizione vera di un
simbolo, l'uscita vera dell'ultimo comando, l'elenco delle colonne della tabella).
