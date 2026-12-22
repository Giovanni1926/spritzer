# Finestra del prompt

Il menu ┬½Strumenti┬╗ della finestra del prompt raccoglie le analisi sul testo da mandare
all'agente. La finestra non ha una scorciatoia: si apre dal menu Strumenti, dal menu
dell'intestazione del pane agente e dalla proposta all'incolla lungo.

## Scadenza della cache e nota di passaggio

La finestra mostra quanto manca alla scadenza della cache della sessione di destinazione:

- per Claude Code la cache dura un'ora dall'ultima risposta: prima della scadenza dice quanti
  minuti mancano, dopo dice da quanto ├¿ scaduta;
- per gli altri agenti (Codex, opencode, GitHub Copilot CLI) non compare nessun timer, perch├® la
  durata della cache non ├¿ documentata.

Il suggerimento ┬½Invia in una sessione nuova┬╗ compare quando il prompt non tocca nessuno dei file
della sessione e il contesto ├¿ gi├á grande (almeno 100.000 token). Con la cache scaduta compare
anche sotto quella soglia, perch├® il contesto verrebbe comunque riscritto.

Vicino alla compattazione automatica la finestra propone una nota di passaggio da mandare in una
sessione nuova, con il pulsante ┬½Copia┬╗. La nota elenca i file modificati, i comandi con il loro
esito (per esempio `cargo test sql::` uscito con 101 e poi con 0) e i commit della sessione.

## Percorsi rinominati o cancellati

Quando il prompt cita un percorso che non esiste pi├╣ nel workspace, la finestra guarda la
cronologia recente del repository (con il rilevamento delle rinomine) e aggiunge una nota:

- se il file ├¿ stato rinominato, la nota dice il nome nuovo e il commit che l'ha rinominato;
- se ├¿ stato cancellato, la nota dice il commit che l'ha cancellato.

Senza git, fuori da un repository o se il percorso non compare nella cronologia recente resta la
sola nota di file non trovato. I percorsi si confrontano relativi alla radice del repository,
scritti con `/` o `\`.

## Vincoli del progetto

Un progetto pu├▓ dichiarare le proprie regole in `.spritzer/constraints.json`, nella radice del
workspace. Il file ├¿ versionato con il repository e lo leggono sia Spritzer sia
`scripts/check-layers.ps1`: le regole stanno in un solo posto.

- `max_lines`: righe massime per file (`limit`), contate fino al blocco `#[cfg(test)]` se
  `until_test_module` ├¿ vero. Se un prompt chiede di modificare un file oltre il limite (es.
  ┬½aggiungi a `usage.rs`┬╗), Spritzer lo segnala con il conteggio e la soglia.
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
- il confronto fra due copie (per esempio `CLAUDE.md` e `AGENTS.md`): se il file ├¿ identico lo
  dice, altrimenti mostra sezione per sezione quali mancano da una parte e quali sono cambiate,
  con il diff per righe;
- i riferimenti a file o simboli che non esistono nel workspace;
- i rimandi a file grandi letti interi: oltre 10.000 token stimati il file si segnala e si
  propone di indicare la sezione invece del file intero;
- le sezioni che riguardano una sola estensione di file (per esempio solo `.rs`), con la
  proposta di spostarle in `.claude/rules/` con un filtro `paths:`.

In questo repository il controllo segnala che `AGENTS.md` non ha la sezione ┬½Implementazione con
subagenti┬╗ presente in `CLAUDE.md` e che nella sezione Documentazione ha in pi├╣ la nota su
sccache.

## Indice momentaneo dei termini

Per la durata di una sessione di destinazione la finestra ricorda a che cosa si riferiscono i
termini del prompt come li scrivi: un percorso di file, un simbolo, un'etichetta
dell'interfaccia o una tabella. I termini si riconoscono senza badare a maiuscole, articoli e
singolare o plurale (┬½il pannello del consumo┬╗ e ┬½i pannelli del consumo┬╗ sono lo stesso
termine).

- Se un termine pu├▓ riferirsi a pi├╣ destinazioni la finestra chiede di sceglierne una (in
  ┬½Scegli┬╗); una volta scelta, nella stessa sessione la domanda non si ripete.
- Nella sezione ┬½Prima┬╗ i termini gi├á noti si completano mentre scrivi il prefisso.
- Se un termine gi├á noto compare in un'altra destinazione, per esempio dopo una rinomina, una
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
  nei file di istruzioni. Se uno dei transcript ├¿ stato cancellato, la nota indica le sessioni
  senza testo.
- **Rapporti caratteri/token per modello**: aggregati per modello dalle risposte dei transcript,
  usati per stimare il peso dei prompt.
- **Co-occorrenze parole/file**: quali parole compaiono insieme agli stessi file nei prompt passati.
- **Correzioni e interruzioni**: ogni prompt ├¿ etichettato guardando il prompt successivo (una
  correzione esplicita) o l'interruzione dell'utente. Questi dati si usano solo oltre una soglia
  di casi (almeno 30), sotto non producono previsioni.

**Dove salva**: le impronte dei prompt in `%LOCALAPPDATA%\spritzer\prompt-history.json`. Su disco
non finisce mai il testo dei prompt: quando una nota deve mostrarlo, Spritzer lo rilegge dai
transcript. Per questo, se un transcript ├¿ stato cancellato, il passaggio ripetuto si riconosce
ancora dalle impronte, ma il testo non si pu├▓ mostrare.

## Lint del prompt

Mentre scrivi, la finestra controlla il prompt con regole deterministiche e mostra le note con
l'intervallo di testo a cui si riferiscono:

- **Verifica assente**: un compito di codice senza un comando, un test o un risultato atteso.
- **Forma della risposta assente**: non dice che cosa restituire (diff, elenco, tabella, solo
  codice).
- **Operazione rischiosa senza vincoli**: `DROP`, `DELETE`, `rm -rf`, migrazione o produzione
  senza un perimetro nella stessa frase.
- **Verbi vaghi**: ┬½sistema┬╗, ┬½migliora┬╗, ┬½dai un'occhiata┬╗, ┬½ottimizza┬╗ senza un file o un
  simbolo nella stessa frase.
- **Riferimenti non risolti**: ┬½sistemalo┬╗, ┬½come dicevamo prima┬╗, ┬½l'altro file┬╗ e simili che
  rimandano a qualcosa che l'agente non ha.
- **Enfasi**: parole in maiuscolo, parole d'allarme e `!!`.
- **Requisiti attenuati**: ┬½se possibile┬╗, ┬½prova a┬╗, ┬½magari┬╗ accanto a un imperativo.
- **Negazioni**: ┬½non usare┬╗, ┬½evita┬╗, ┬½mai┬╗ al posto della forma positiva.
- **Richieste sparse nella prosa**: tre o pi├╣ imperativi nello stesso paragrafo, da mettere in un
  elenco numerato.
- **Materiale non delimitato**: un blocco lungo senza tag o recinzione di codice, oppure una
  domanda messa prima di un blocco lungo.
- **Contraddizioni e ripetizioni**: ┬½sempre X┬╗ e ┬½mai X┬╗ sullo stesso termine.
- **Formule a vuoto**: ┬½pensa passo passo┬╗, ┬½sii accurato┬╗, ┬½ricontrolla┬╗ senza un controllo
  preciso.

Le regole valgono per l'italiano e per l'inglese. Le parole dentro il codice in linea o in un
blocco di codice non producono note.

La gravit├á di una nota dipende da dove si trova il prompt e dall'agente di destinazione:

- al primo prompt di una sessione le note sono pi├╣ gravi; nei prompt successivi scendono di un
  livello quelle che si risolvono con il contesto gi├á presente;
- dopo una compattazione recente del contesto, i riferimenti che rimandano a prima del
  riassunto (┬½come dicevamo prima┬╗) tornano una nota di gravit├á media;
- con un agente di destinazione noto (Claude Code, Codex, GitHub Copilot CLI, opencode,
  Antigravity) le note puramente stilistiche (enfasi, requisiti attenuati, negazioni, formule a
  vuoto) scendono di un livello; con un agente sconosciuto restano piene;
- una risposta breve a una domanda dell'agente non riceve note.

Ogni regola si spegne con il pulsante sulla sua nota: resta spenta per quel workspace e si
riaccende dalle sue impostazioni. Senza note visibili, le regole spente restano elencate e
riaccendibili nelle impostazioni del workspace.

**Dove salva**: le regole spente nel `layout.json` del workspace, campo `prompt_lint_disabled`,
mai nella cartella del progetto. Un `layout.json` senza il campo ha tutte le regole attive.

## Suggerimenti applicabili alle note del lint

Le note delle regole che si possono correggere in modo meccanico mostrano il pulsante «Applica»
(in inglese «Apply»):

- verbi vaghi («sistema», «migliora», «ottimizza», «dai un'occhiata» e i corrispondenti inglesi)
  sostituiti con un verbo più diretto;
- enfasi: le parole in maiuscolo diventano minuscole e `!!` diventa `!`;
- requisiti attenuati («se possibile», «prova a», «magari» e i corrispondenti inglesi) tolti;
- formule a vuoto («pensa passo passo», «sii accurato», «ricontrolla» e i corrispondenti inglesi)
  tolte;
- talune negazioni con un imperativo positivo diretto («non usare» diventa «usa», «do not use»
  diventa «use»): le altre («evita», «mai», «never», «avoid») restano senza pulsante.

Premendo «Applica», nel testo della sezione «Prima» l'intervallo della nota viene sostituito con
il suggerimento e la nota sparisce; il pulsante mostra anche un breve riassunto di che cosa
verrà cambiato, nella lingua dell'interfaccia. Le sostituzioni rispettano maiuscole, punteggiatura
e spazi attorno alla frase tolta.

`Ctrl+Z` annulla l'ultima applicazione (e premuto di nuovo le precedenti, in ordine inverso),
riportando il testo a com'era. Se dopo un'applicazione il testo di quell'intervallo è stato
modificato a mano, `Ctrl+Z` non lo tocca. Le regole senza correzione meccanica (verifica o forma
della risposta assenti, operazione rischiosa, riferimenti non risolti, richieste sparse,
materiale non delimitato, contraddizioni e ripetizioni) non mostrano il pulsante.
