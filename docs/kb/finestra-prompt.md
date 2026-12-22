# Finestra del prompt

Il menu Ôö¼┬¢StrumentiÔö¼Ôòù della finestra del prompt raccoglie le analisi sul testo da mandare
all'agente. La finestra non ha una scorciatoia: si apre dal menu Strumenti, dal menu
dell'intestazione del pane agente e dalla proposta all'incolla lungo.

## Scadenza della cache e nota di passaggio

La finestra mostra quanto manca alla scadenza della cache della sessione di destinazione:

- per Claude Code la cache dura un'ora dall'ultima risposta: prima della scadenza dice quanti
  minuti mancano, dopo dice da quanto Ôö£┬┐ scaduta;
- per gli altri agenti (Codex, opencode, GitHub Copilot CLI) non compare nessun timer, perchÔö£┬« la
  durata della cache non Ôö£┬┐ documentata.

Il suggerimento Ôö¼┬¢Invia in una sessione nuovaÔö¼Ôòù compare quando il prompt non tocca nessuno dei file
della sessione e il contesto Ôö£┬┐ giÔö£├í grande (almeno 100.000 token). Con la cache scaduta compare
anche sotto quella soglia, perchÔö£┬« il contesto verrebbe comunque riscritto.

Vicino alla compattazione automatica la finestra propone una nota di passaggio da mandare in una
sessione nuova, con il pulsante Ôö¼┬¢CopiaÔö¼Ôòù. La nota elenca i file modificati, i comandi con il loro
esito (per esempio `cargo test sql::` uscito con 101 e poi con 0) e i commit della sessione.

## Percorsi rinominati o cancellati

Quando il prompt cita un percorso che non esiste piÔö£Ôòú nel workspace, la finestra guarda la
cronologia recente del repository (con il rilevamento delle rinomine) e aggiunge una nota:

- se il file Ôö£┬┐ stato rinominato, la nota dice il nome nuovo e il commit che l'ha rinominato;
- se Ôö£┬┐ stato cancellato, la nota dice il commit che l'ha cancellato.

Senza git, fuori da un repository o se il percorso non compare nella cronologia recente resta la
sola nota di file non trovato. I percorsi si confrontano relativi alla radice del repository,
scritti con `/` o `\`.

## Vincoli del progetto

Un progetto puÔö£Ôûô dichiarare le proprie regole in `.spritzer/constraints.json`, nella radice del
workspace. Il file Ôö£┬┐ versionato con il repository e lo leggono sia Spritzer sia
`scripts/check-layers.ps1`: le regole stanno in un solo posto.

- `max_lines`: righe massime per file (`limit`), contate fino al blocco `#[cfg(test)]` se
  `until_test_module` Ôö£┬┐ vero. Se un prompt chiede di modificare un file oltre il limite (es.
  Ôö¼┬¢aggiungi a `usage.rs`Ôö¼Ôòù), Spritzer lo segnala con il conteggio e la soglia.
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
- il confronto fra due copie (per esempio `CLAUDE.md` e `AGENTS.md`): se il file Ôö£┬┐ identico lo
  dice, altrimenti mostra sezione per sezione quali mancano da una parte e quali sono cambiate,
  con il diff per righe;
- i riferimenti a file o simboli che non esistono nel workspace;
- i rimandi a file grandi letti interi: oltre 10.000 token stimati il file si segnala e si
  propone di indicare la sezione invece del file intero;
- le sezioni che riguardano una sola estensione di file (per esempio solo `.rs`), con la
  proposta di spostarle in `.claude/rules/` con un filtro `paths:`.

In questo repository il controllo segnala che `AGENTS.md` non ha la sezione Ôö¼┬¢Implementazione con
subagentiÔö¼Ôòù presente in `CLAUDE.md` e che nella sezione Documentazione ha in piÔö£Ôòú la nota su
sccache.

## Indice momentaneo dei termini

Per la durata di una sessione di destinazione la finestra ricorda a che cosa si riferiscono i
termini del prompt come li scrivi: un percorso di file, un simbolo, un'etichetta
dell'interfaccia o una tabella. I termini si riconoscono senza badare a maiuscole, articoli e
singolare o plurale (Ôö¼┬¢il pannello del consumoÔö¼Ôòù e Ôö¼┬¢i pannelli del consumoÔö¼Ôòù sono lo stesso
termine).

- Se un termine puÔö£Ôûô riferirsi a piÔö£Ôòú destinazioni la finestra chiede di sceglierne una (in
  Ôö¼┬¢ScegliÔö¼Ôòù); una volta scelta, nella stessa sessione la domanda non si ripete.
- Nella sezione Ôö¼┬¢PrimaÔö¼Ôòù i termini giÔö£├í noti si completano mentre scrivi il prefisso.
- Se un termine giÔö£├í noto compare in un'altra destinazione, per esempio dopo una rinomina, una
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
  nei file di istruzioni. Se uno dei transcript Ôö£┬┐ stato cancellato, la nota indica le sessioni
  senza testo.
- **Rapporti caratteri/token per modello**: aggregati per modello dalle risposte dei transcript,
  usati per stimare il peso dei prompt.
- **Co-occorrenze parole/file**: quali parole compaiono insieme agli stessi file nei prompt passati.
- **Correzioni e interruzioni**: ogni prompt Ôö£┬┐ etichettato guardando il prompt successivo (una
  correzione esplicita) o l'interruzione dell'utente. Questi dati si usano solo oltre una soglia
  di casi (almeno 30), sotto non producono previsioni.

**Dove salva**: le impronte dei prompt in `%LOCALAPPDATA%\spritzer\prompt-history.json`. Su disco
non finisce mai il testo dei prompt: quando una nota deve mostrarlo, Spritzer lo rilegge dai
transcript. Per questo, se un transcript Ôö£┬┐ stato cancellato, il passaggio ripetuto si riconosce
ancora dalle impronte, ma il testo non si puÔö£Ôûô mostrare.

## Lint del prompt

Mentre scrivi, la finestra controlla il prompt con regole deterministiche e mostra le note con
l'intervallo di testo a cui si riferiscono:

- **Verifica assente**: un compito di codice senza un comando, un test o un risultato atteso.
- **Forma della risposta assente**: non dice che cosa restituire (diff, elenco, tabella, solo
  codice).
- **Operazione rischiosa senza vincoli**: `DROP`, `DELETE`, `rm -rf`, migrazione o produzione
  senza un perimetro nella stessa frase.
- **Verbi vaghi**: Ôö¼┬¢sistemaÔö¼Ôòù, Ôö¼┬¢miglioraÔö¼Ôòù, Ôö¼┬¢dai un'occhiataÔö¼Ôòù, Ôö¼┬¢ottimizzaÔö¼Ôòù senza un file o un
  simbolo nella stessa frase.
- **Riferimenti non risolti**: Ôö¼┬¢sistemaloÔö¼Ôòù, Ôö¼┬¢come dicevamo primaÔö¼Ôòù, Ôö¼┬¢l'altro fileÔö¼Ôòù e simili che
  rimandano a qualcosa che l'agente non ha.
- **Enfasi**: parole in maiuscolo, parole d'allarme e `!!`.
- **Requisiti attenuati**: Ôö¼┬¢se possibileÔö¼Ôòù, Ôö¼┬¢prova aÔö¼Ôòù, Ôö¼┬¢magariÔö¼Ôòù accanto a un imperativo.
- **Negazioni**: Ôö¼┬¢non usareÔö¼Ôòù, Ôö¼┬¢evitaÔö¼Ôòù, Ôö¼┬¢maiÔö¼Ôòù al posto della forma positiva.
- **Richieste sparse nella prosa**: tre o piÔö£Ôòú imperativi nello stesso paragrafo, da mettere in un
  elenco numerato.
- **Materiale non delimitato**: un blocco lungo senza tag o recinzione di codice, oppure una
  domanda messa prima di un blocco lungo.
- **Contraddizioni e ripetizioni**: Ôö¼┬¢sempre XÔö¼Ôòù e Ôö¼┬¢mai XÔö¼Ôòù sullo stesso termine.
- **Formule a vuoto**: Ôö¼┬¢pensa passo passoÔö¼Ôòù, Ôö¼┬¢sii accuratoÔö¼Ôòù, Ôö¼┬¢ricontrollaÔö¼Ôòù senza un controllo
  preciso.

Le regole valgono per l'italiano e per l'inglese. Le parole dentro il codice in linea o in un
blocco di codice non producono note.

La gravitÔö£├í di una nota dipende da dove si trova il prompt e dall'agente di destinazione:

- al primo prompt di una sessione le note sono piÔö£Ôòú gravi; nei prompt successivi scendono di un
  livello quelle che si risolvono con il contesto giÔö£├í presente;
- dopo una compattazione recente del contesto, i riferimenti che rimandano a prima del
  riassunto (Ôö¼┬¢come dicevamo primaÔö¼Ôòù) tornano una nota di gravitÔö£├í media;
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

Quando il prompt descrive a parole una parte dell'app o del progetto (┬½la voce Stacca in una
finestra non funziona┬╗, ┬½il pannello del consumo┬╗), la finestra propone pochi file probabili da
aggiungere al ┬½Dopo┬╗.

- Sono proposte: entrano nel ┬½Dopo┬╗ solo con un click, mai da sole.
- Ogni proposta dice da dove viene: etichetta trovata nel codice, etichetta tradotta da una
  tabella di traduzione, titolo della documentazione del progetto, oppure un file gi├á toccato da
  un prompt simile dello storico.
- Le etichette fra virgolette o dopo ┬½la voce┬╗, ┬½il pulsante┬╗, ┬½il menu┬╗ (e gli equivalenti
  inglesi) si cercano nel codice cos├¼ come sono. Con le tabelle di traduzione (`i18n.rs` in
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
  Per esempio, con ┬½Gli studi e gli approfondimenti vanno in `docs/studi/`┬╗ in `CLAUDE.md` e
  ┬½scrivi lo studio in `docs/kb/`┬╗ nel prompt, la nota segnala il possibile conflitto.
- La nota non blocca mai l'invio: un prompt pu├▓ voler cambiare una regola di proposito.
- Non compare nessuna nota quando il prompt indica la stessa destinazione della regola, quando
  parla di un altro soggetto o quando non chiede dove mettere qualcosa.
- Il riconoscimento ├¿ prudente: considera solo frasi con un verbo chiaro, un soggetto semplice
  e una destinazione con forma di percorso (cartella o file); nel dubbio non mostra nulla.
  Anche le regole sono confrontate solo fra soggetti uguali (per esempio studio/studi) e
  destinazioni diverse non annidate (studi dentro `docs/studi/schede/` non ├¿ un conflitto).
- Si considerano anche i divieti: una regola ┬½gli studi vanno in `docs/studi/`┬╗ e un prompt
  ┬½non scrivere lo studio in `docs/studi/`┬╗ sono in conflitto.
## Rischio secondo i permessi veri

Quando il prompt chiede un'operazione rischiosa senza vincoli, la finestra guarda quello che
l'agente può davvero fare nel workspace invece di fermarsi alle parole:

- Se il prompt chiede una scrittura SQL (`DELETE`, `UPDATE`, `DROP`, `TRUNCATE`, «cancella»,
  «elimina», «aggiorna»…) parlando di tabelle, righe o colonne, la nota sale di gravità alta
  quando la connessione citata, o una connessione del workspace, permette le scritture
  dall'agente (`cli_writes` attivo): la nota chiede come si riconoscono i duplicati e una
  `SELECT` di controllo prima della `DELETE`. Con la connessione in sola lettura la nota diventa
  informativa, perché l'agente non potrà eseguire la scrittura.
- Se il prompt chiede `rebase`, `push`, `reset --hard` o un'altra operazione che riscrive la
  cronologia git, la nota è alta sul branch principale o di integrazione (`main`, `master`,
  `develop`) e media su un branch di feature.
