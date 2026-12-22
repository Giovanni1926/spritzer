# Finestra del prompt

Il menu «Strumenti» della finestra del prompt raccoglie le analisi sul testo da mandare
all'agente. La finestra non ha una scorciatoia: si apre dal menu Strumenti, dal menu
dell'intestazione del pane agente e dalla proposta all'incolla lungo.

## Scadenza della cache e nota di passaggio

La finestra mostra quanto manca alla scadenza della cache della sessione di destinazione:

- per Claude Code la cache dura un'ora dall'ultima risposta: prima della scadenza dice quanti
  minuti mancano, dopo dice da quanto è scaduta;
- per gli altri agenti (Codex, opencode, GitHub Copilot CLI) non compare nessun timer, perché la
  durata della cache non è documentata.

Il suggerimento «Invia in una sessione nuova» compare quando il prompt non tocca nessuno dei file
della sessione e il contesto è già grande (almeno 100.000 token). Con la cache scaduta compare
anche sotto quella soglia, perché il contesto verrebbe comunque riscritto.

Vicino alla compattazione automatica la finestra propone una nota di passaggio da mandare in una
sessione nuova, con il pulsante «Copia». La nota elenca i file modificati, i comandi con il loro
esito (per esempio `cargo test sql::` uscito con 101 e poi con 0) e i commit della sessione.

## Percorsi rinominati o cancellati

Quando il prompt cita un percorso che non esiste più nel workspace, la finestra guarda la
cronologia recente del repository (con il rilevamento delle rinomine) e aggiunge una nota:

- se il file è stato rinominato, la nota dice il nome nuovo e il commit che l'ha rinominato;
- se è stato cancellato, la nota dice il commit che l'ha cancellato.

Senza git, fuori da un repository o se il percorso non compare nella cronologia recente resta la
sola nota di file non trovato. I percorsi si confrontano relativi alla radice del repository,
scritti con `/` o `\`.

## Vincoli del progetto

Un progetto può dichiarare le proprie regole in `.spritzer/constraints.json`, nella radice del
workspace. Il file è versionato con il repository e lo leggono sia Spritzer sia
`scripts/check-layers.ps1`: le regole stanno in un solo posto.

- `max_lines`: righe massime per file (`limit`), contate fino al blocco `#[cfg(test)]` se
  `until_test_module` è vero. Se un prompt chiede di modificare un file oltre il limite (es.
  «aggiungi a `usage.rs`»), Spritzer lo segnala con il conteggio e la soglia.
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
- il confronto fra due copie (per esempio `CLAUDE.md` e `AGENTS.md`): se il file è identico lo
  dice, altrimenti mostra sezione per sezione quali mancano da una parte e quali sono cambiate,
  con il diff per righe;
- i riferimenti a file o simboli che non esistono nel workspace;
- i rimandi a file grandi letti interi: oltre 10.000 token stimati il file si segnala e si
  propone di indicare la sezione invece del file intero;
- le sezioni che riguardano una sola estensione di file (per esempio solo `.rs`), con la
  proposta di spostarle in `.claude/rules/` con un filtro `paths:`.

In questo repository il controllo segnala che `AGENTS.md` non ha la sezione «Implementazione con
subagenti» presente in `CLAUDE.md` e che nella sezione Documentazione ha in più la nota su
sccache.

## Indice momentaneo dei termini

Per la durata di una sessione di destinazione la finestra ricorda a che cosa si riferiscono i
termini del prompt come li scrivi: un percorso di file, un simbolo, un'etichetta
dell'interfaccia o una tabella. I termini si riconoscono senza badare a maiuscole, articoli e
singolare o plurale («il pannello del consumo» e «i pannelli del consumo» sono lo stesso
termine).

- Se un termine può riferirsi a più destinazioni la finestra chiede di sceglierne una (in
  «Scegli»); una volta scelta, nella stessa sessione la domanda non si ripete.
- Nella sezione «Prima» i termini già noti si completano mentre scrivi il prefisso.
- Se un termine già noto compare in un'altra destinazione, per esempio dopo una rinomina, una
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
  nei file di istruzioni. Se uno dei transcript è stato cancellato, la nota indica le sessioni
  senza testo.
- **Rapporti caratteri/token per modello**: aggregati per modello dalle risposte dei transcript,
  usati per stimare il peso dei prompt.
- **Co-occorrenze parole/file**: quali parole compaiono insieme agli stessi file nei prompt passati.
- **Correzioni e interruzioni**: ogni prompt è etichettato guardando il prompt successivo (una
  correzione esplicita) o l'interruzione dell'utente. Questi dati si usano solo oltre una soglia
  di casi (almeno 30), sotto non producono previsioni.

**Dove salva**: le impronte dei prompt in `%LOCALAPPDATA%\spritzer\prompt-history.json`. Su disco
non finisce mai il testo dei prompt: quando una nota deve mostrarlo, Spritzer lo rilegge dai
transcript. Per questo, se un transcript è stato cancellato, il passaggio ripetuto si riconosce
ancora dalle impronte, ma il testo non si può mostrare.

## Lint del prompt

Mentre scrivi, la finestra controlla il prompt con regole deterministiche e mostra le note con
l'intervallo di testo a cui si riferiscono:

- **Verifica assente**: un compito di codice senza un comando, un test o un risultato atteso.
- **Forma della risposta assente**: non dice che cosa restituire (diff, elenco, tabella, solo
  codice).
- **Operazione rischiosa senza vincoli**: `DROP`, `DELETE`, `rm -rf`, migrazione o produzione
  senza un perimetro nella stessa frase.
- **Verbi vaghi**: «sistema», «migliora», «dai un'occhiata», «ottimizza» senza un file o un
  simbolo nella stessa frase.
- **Riferimenti non risolti**: «sistemalo», «come dicevamo prima», «l'altro file» e simili che
  rimandano a qualcosa che l'agente non ha.
- **Enfasi**: parole in maiuscolo, parole d'allarme e `!!`.
- **Requisiti attenuati**: «se possibile», «prova a», «magari» accanto a un imperativo.
- **Negazioni**: «non usare», «evita», «mai» al posto della forma positiva.
- **Richieste sparse nella prosa**: tre o più imperativi nello stesso paragrafo, da mettere in un
  elenco numerato.
- **Materiale non delimitato**: un blocco lungo senza tag o recinzione di codice, oppure una
  domanda messa prima di un blocco lungo.
- **Contraddizioni e ripetizioni**: «sempre X» e «mai X» sullo stesso termine.
- **Formule a vuoto**: «pensa passo passo», «sii accurato», «ricontrolla» senza un controllo
  preciso.

Le regole valgono per l'italiano e per l'inglese. Le parole dentro il codice in linea o in un
blocco di codice non producono note.

La gravità di una nota dipende da dove si trova il prompt e dall'agente di destinazione:

- al primo prompt di una sessione le note sono più gravi; nei prompt successivi scendono di un
  livello quelle che si risolvono con il contesto già presente;
- dopo una compattazione recente del contesto, i riferimenti che rimandano a prima del
  riassunto («come dicevamo prima») tornano una nota di gravità media;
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

Quando il prompt descrive a parole una parte dell'app o del progetto («la voce Stacca in una
finestra non funziona», «il pannello del consumo»), la finestra propone pochi file probabili da
aggiungere al «Dopo».

- Sono proposte: entrano nel «Dopo» solo con un click, mai da sole.
- Ogni proposta dice da dove viene: etichetta trovata nel codice, etichetta tradotta da una
  tabella di traduzione, titolo della documentazione del progetto, oppure un file già toccato da
  un prompt simile dello storico.
- Le etichette fra virgolette o dopo «la voce», «il pulsante», «il menu» (e gli equivalenti
  inglesi) si cercano nel codice così come sono. Con le tabelle di traduzione (`i18n.rs` in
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
  Per esempio, con «Gli studi e gli approfondimenti vanno in `docs/studi/`» in `CLAUDE.md` e
  «scrivi lo studio in `docs/kb/`» nel prompt, la nota segnala il possibile conflitto.
- La nota non blocca mai l'invio: un prompt può voler cambiare una regola di proposito.
- Non compare nessuna nota quando il prompt indica la stessa destinazione della regola, quando
  parla di un altro soggetto o quando non chiede dove mettere qualcosa.
- Il riconoscimento è prudente: considera solo frasi con un verbo chiaro, un soggetto semplice
  e una destinazione con forma di percorso (cartella o file); nel dubbio non mostra nulla.
  Anche le regole sono confrontate solo fra soggetti uguali (per esempio studio/studi) e
  destinazioni diverse non annidate (studi dentro `docs/studi/schede/` non è un conflitto).
- Si considerano anche i divieti: una regola «gli studi vanno in `docs/studi/`» e un prompt
  «non scrivere lo studio in `docs/studi/`» sono in conflitto.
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

## Affermazioni sul progetto verificate

Prima che il prompt parta, le affermazioni sul progetto vengono controllate e ognuna ha un
esito: **confermato**, **smentito** oppure **non verificabile**. Le affermazioni non verificabili
non danno note (per esempio «in produzione funziona»).

I controlli riguardano:

- l'esistenza di un file citato;
- la posizione di un simbolo («`paste_text` sta in `app.rs`»);
- le relazioni fra simboli («`forward_notes` chiama `paste_text`»: un uso dentro il corpo del
  chiamante, fra la sua definizione e quella successiva);
- la quantità di righe di un file;
- l'esito dei test rispetto all'ultimo comando eseguito nel terminale («il test ora passa»);
- il lavoro già committato («ho già fatto il commit»), controllato con lo stato di git;
- le tabelle e le colonne del database («la tabella ordini ha la colonna stato»).

Le affermazioni confermate di solito non danno note; fanno eccezione i file oltre il limite di
righe dichiarato dal progetto, che ricevono una nota con il numero di righe prima dei test e il
limite.

Le smentite hanno una nota con la correzione proposta e il pulsante «Aggiungi la correzione»,
che scrive il dato vero fra i riferimenti del prompt (per esempio la posizione vera di un
simbolo, l'uscita vera dell'ultimo comando, l'elenco delle colonne della tabella).

## Raggio d'azione e divisione del lavoro

Prima dell'invio, per i simboli citati nel prompt la finestra mostra chi li usa e quali test li
coprono:

- i chiamanti sono raggruppati per file (per esempio i tre chiamanti in `keys.rs`, quello in
  `drop_glue.rs` e quello in `app.rs`); un uso è considerato di test se sta in un file di test
  per percorso (`tests/`, nomi `*_test.*` o `*.spec.*`) oppure dopo la riga `#[cfg(test)]` del
  file;
- se nessun test usa il simbolo, la nota lo dice («nessun test usa …»).

La dimensione del compito (file, aree dell'app, richieste attese) viene stimata dallo storico dei
prompt simili; se lo storico non è disponibile la stima non compare e il resto delle note resta
uguale.

Se il prompt contiene richieste indipendenti che toccano file disgiunti, la nota propone di
dividerle in workspace su worktree git (i workspace si creano dal menu `▾`). Il numero massimo di
agenti paralleli si imposta con `max_parallel_agents` in `%APPDATA%\spritzer\config.toml`
(predefinito 4). Se due richieste toccano lo stesso file la proposta di divisione non compare.

## Riduzioni del materiale incollato

- **Colori del terminale**: le sequenze di escape ANSI (colori, iperlink, titolo) spariscono; il
  risultato è uguale a quello del testo copiato senza colori.
- **Log ripetitivo**: numeri, id, indirizzi IP e percorsi diventano segnaposto (`<N>`, `<ID>`,
  `<IP>`, `<PERCORSO>`), e le righe con lo stesso modello si raggruppano in `[xN] modello` (per
  esempio `[x38] test <NOME> ... ok`). Le righe d'errore, il panic con i valori attesi e trovati,
  il riepilogo `test result:` e i frame di stack restano interi.
- **Stack trace**: dei frame di Rust (anche il backtrace MSVC), .NET, Python e JavaScript restano
  quelli il cui file è nel workspace del progetto, compattati in una riga ciascuno; gli altri
  diventano una riga con il conteggio (`6 frame di std e core omessi`, oppure `N frame omessi`).
  Il messaggio d'errore che precede lo stack resta com'è.
- **JSON**: gli array con più di tre elementi diventano un elemento d'esempio più il numero degli
  altri (`...+199 elementi della stessa forma (su 200)`), anche nei campi annidati; il JSON corto
  resta intero.
- **Griglie di risultati**: tabelle ASCII, Markdown o TSV con più di cinque righe diventano
  intestazione, prime cinque righe e conteggio (`... 100 righe in totale, 95 omesse`).
- **Segreti**: le stringhe ad alta entropia (token, chiavi, hash) diventano `<segreto>`, lasciando
  il resto della riga (per esempio `Authorization: Bearer <segreto>`). Gli UUID restano interi.

Limiti: l'analisi è pura e non modifica i file; il log di esempio `cargo test sql::` scende da
circa 2.100 a circa 380 token.

## File `.prompt.md` nel workspace

Un prompt lungo può vivere come file Markdown nel workspace: il nome finisce in `.prompt.md`
(maiuscole indifferenti). Nell'albero e nelle ricerche si riconosce dal segno dedicato `>_` e si
apre nell'editor in modifica; il file contiene solo il testo del prompt, senza «Dopo» né note né
metadati, e `Ctrl+S` lo salva conservando fine riga, BOM e caratteri Unicode. Vale anche per
percorsi con spazi e caratteri accentati; un file mancante parte vuoto e nasce al primo
salvataggio. Tutto quanto sopra è descritto anche in [editor.md](editor.md#file-di-prompt-promptmd).

La finestra del prompt con le sezioni «Prima», «Dopo» e le note usa lo stesso formato: aprendo un
`.prompt.md` riempie il «Prima» con il testo del file e rigenera il «Dopo» all'apertura; «Salva»
nel «Prima» (anche `Ctrl+S`) scrive il solo testo del «Prima» nel file, e le modifiche fatte nel
file in editor si riflettono nella finestra. Chiusa senza salvare, la finestra non tocca il file.

## Bozze

La finestra salva da sola la bozza del testo «Prima» per workspace e destinazione, poco dopo
l'ultima modifica. La bozza si ritrova alla riapertura della finestra e dopo un riavvio o un
crash dell'app. Dopo un invio riuscito la bozza si cancella; «Scarta bozza» la cancella chiedendo
prima conferma (annullando, la bozza resta).

Ogni workspace e ogni pane agente di destinazione hanno la loro bozza: la stessa destinazione in
workspace diversi non si mescola, e destinazioni diverse nello stesso workspace hanno ciascuna la
propria. Il limite è di 200 KB di testo: oltre, la bozza non si aggiorna e resta la precedente.
Le bozze stanno in `%LOCALAPPDATA%\spritzer\prompt-drafts\` (un file JSON per workspace) e non si
cancellano alla chiusura dell'app.

## Libreria di prompt

Nella finestra del prompt un pannello «Libreria» raccoglie prompt riutilizzabili salvati con un
nome: si salva il testo corrente, si cerca per nome o per parole del testo (senza badare a
maiuscole e minuscole) e si inserisce lo snippet nel campo del prompt. Gli snippet si possono
modificare ed eliminare; annullare una modifica lascia lo snippet com'era. I nomi sono unici
senza distinguere maiuscole e minuscole e il nome viene ripulito su una riga (al più 60
caratteri).

Nel testo di uno snippet si possono scrivere segnaposto `{{nome}}` (lettere, cifre, `_`, `-`,
`.`; al più 40 caratteri). Prima dell'inserimento si compilano in un piccolo modulo con un campo
per ogni segnaposto distinto, nell'ordine in cui compare; un valore vuoto è ammesso. I segnaposto
restano evidenziati nel testo. Un `{{` senza chiusura o con un nome non valido rende lo snippet
non salvabile.

La libreria vale per workspace e comincia vuota; ogni workspace ha il suo file in
`%LOCALAPPDATA%\spritzer\prompt-snippets\`. Non si salva mai nella cartella del progetto.

## Coda di invio

- Se l'agente di destinazione sta lavorando, un prompt inviato entra nella coda di quel pane con
  stato «in coda» (in quel caso l'avviso «finirà in coda» non compare più). Ogni pane ha la sua
  coda, al massimo 20 prompt in attesa.
- Alla fine del turno parte il successivo, uno per turno, con il testo intero in un solo
  messaggio.
- Il pannello della coda permette di riordinare le voci, rimuoverle e «invia ora» (scrive subito
  il prompt nel pane).
- Alla chiusura del pane la coda si svuota e la barra di stato avvisa quanti messaggi non sono
  stati inviati. Se l'agente esce la coda si ferma: le voci restano in attesa senza finire nella
  shell, si possono ancora riordinare e rimuovere, e ripartono se nel pane torna un agente.
- La coda sta solo in memoria (si perde chiudendo Spritzer) e non ha un file di dati.

## Invio a più destinazioni

Dalla finestra si possono scegliere più pane agente attivi della tab corrente e inviare il «Dopo»
a ciascuno:

- l'elenco mostra i pane agente attivi della tab corrente con il loro stato: pronto, al lavoro,
  dialogo aperto, agente uscito;
- si selezionano e deselezionano le destinazioni volute; senza nessuna destinazione scelta
  l'invio resta disattivato;
- il «Dopo» si ricalcola per ogni destinazione con il proprio contesto (i fatti della sessione,
  la scadenza della cache e il costo nella moneta dell'agente), quindi due destinazioni possono
  ricevere testi diversi;
- l'invio è sequenziale, una destinazione alla volta, e l'esito è riportato per ciascuna;
- una destinazione non più valida al momento del suo turno viene saltata con una nota: se mostra
  un dialogo aperto (richiesta di permesso, domanda, approvazione del piano) o se l'agente è
  uscito;
- annullando la scelta a più destinazioni non parte nessun invio; annullando durante l'invio non
  partono le destinazioni rimanenti;
- a fine invio, anche se parziale, la finestra torna alla destinazione singola: la prima
  destinazione che ha ricevuto il «Dopo», altrimenti quella scelta prima.

## Allegati e riferimenti dal workspace

Nell'area «Prima» si possono trascinare file, cartelle o la selezione dell'albero dei file del
workspace:

- un file aggiunge un riferimento al file; se si trascina un intervallo di righe il riferimento è
  `file:inizio-fine`, per una cartella è la cartella (`cartella/`);
- tenendo `Ctrl` mentre si trascina un file si include il suo contenuto come blocco nel «Dopo»;
- l'elenco degli allegati mostra una voce per elemento, che si toglie con il pulsante «×»;
- un file inesistente o binario non si aggiunge e produce una nota;
- gli allegati sono al massimo 10: oltre il limite il nuovo elemento non si aggiunge e compare una
  nota.

All'invio i riferimenti e i blocchi inclusi si aggiungono in coda al testo del «Dopo»; senza
allegati il «Dopo» resta uguale al testo scritto.

## Screenshot di una regione

Nel «Prima» il pulsante «Cattura» (e una scorciatoia) fa scegliere una regione dello schermo:

- Spritzer si nasconde, lo schermo si oscura e resta visibile la regione che trascini col tasto
  sinistro; sotto la selezione compaiono la cornice e la dimensione in pixel.
- `Esc` (o chiudere la selezione) annulla senza aggiungere nulla.
- Trascinamento più corto di 2×2 pixel: si continua a scegliere invece di catturare un puntino.

La cattura salva un PNG in `%LOCALAPPDATA%\spritzer\captures\` e aggiunge al «Prima» un allegato
immagine con la miniatura (al più 160×100 pixel); si toglie dall'elenco degli allegati con «×».
All'invio il percorso del PNG compare fra i riferimenti in coda al «Dopo» come
`Screenshot: `<percorso>``.

Limiti: al massimo 10 allegati nel prompt; uno screenshot può essere al più di 40 megapixel
(regione più grande: la finestra lo dice e non aggiunge nulla) e il PNG al più di 10 MB. Se la
cattura, la codifica o il salvataggio non riescono, la finestra lo dice e non aggiunge l'allegato.

## Barra della destinazione e cambio rapido

L'intestazione della finestra mostra la destinazione attiva: agente, stato, modello, sessione,
cartella di lavoro e token di contesto. I campi che non si conoscono si vedono come «—».

Un click sull'intestazione apre l'elenco dei pane agente della tab corrente, con il loro stato.
Sceglierne un altro cambia la destinazione e ricalcola subito «Dopo», note, scadenza della cache
e costo. La destinazione scelta si ricorda quando si riapre la finestra, finché quel pane esiste;
se non c'è una scelta ricordata vale il pane agente con il focus, poi il primo della tab.

Senza pane agente nella tab la finestra mostra un avviso, l'elenco delle destinazioni resta
disabilitato e l'invio spento finché non apri un agente.

## Anteprima dell'ultima risposta

Dopo l'invio di un prompt la finestra mostra l'ultima risposta testuale dell'agente di
destinazione, presa dai fatti di sessione letti dal suo transcript:

- **in corso**: l'agente sta ancora lavorando al turno appena inviato (o sta usando strumenti);
  non c'è ancora una risposta finale da copiare;
- **pronta**: l'ultima risposta testuale dell'agente è disponibile; il testo si può copiare con
  «Copia» o portare nella sezione «Prima» con «Usa come nuovo Prima», per ripartire da lì con un
  nuovo prompt. Finché è in corso i due pulsanti sono spenti.

L'anteprima resta visibile finché la finestra non si chiude. Un agente senza lettore del
transcript o un transcript mancante non mostrano nessuna anteprima. L'anteprima non salva niente
su disco: resta solo in memoria per la durata della finestra.

## Piano a micro-prompt

Quando il prompt contiene un elenco numerato (almeno due voci, da 1 in fila, scritte `1.` o
`1)`), il comando «Dividi in passi» lo trasforma in una sequenza di micro-prompt separati: ogni
voce diventa un passo, mentre il testo fuori dall'elenco (prima e dopo) resta come contesto
comune e viene ripetuto prima di ogni passo. Le voci su più righe e gli elenchi annidati restano
insieme; i numeri dentro i blocchi di codice non contano.

L'anteprima mostra i passi: si può modificare il testo di ciascuno e cambiarne l'ordine.

L'invio del primo passo chiede conferma. Dopo l'invio la finestra aspetta che l'agente finisca il
turno (il segnale `done` o la comparsa di una risposta) prima di mandare il passo successivo; ogni
passo reinvia il contesto comune. Se l'attesa supera il timeout (due minuti), il piano si ferma e
compare «Continua»: premendolo si manda il passo successivo (o si chiude se era l'ultimo). In
qualsiasi momento si può annullare il piano; un errore lo ferma e restano visibili il passo e il
messaggio d'errore. A fine piano, annullamento o errore non parte altro.
