# Finestra del prompt: prima e dopo

La finestra del prompt è uno strumento di Spritzer in cui scrivi o incolli un prompt e ricevi una
versione filtrata, con le note sui punti da migliorare. Le due versioni stanno affiancate, prima e
dopo, e un pulsante manda il risultato all'agente scelto o lo copia negli appunti. Le tecniche sono
quelle di [TECNICHE-PROMPT.md](TECNICHE-PROMPT.md), a cui questo studio rimanda invece di ripeterle;
qui si guarda che cosa Spritzer può fare più di un programma esterno, perché vede i terminali, i
transcript degli agenti, l'indice del workspace, git, le connessioni SQL e il browser di debug.

Le priorità vengono dai transcript di Claude Code di questo progetto, letti con uno script
deterministico ([Le misure sui transcript](#le-misure-sui-transcript)). Il dato che orienta il resto
è la provenienza del testo che entra nel contesto, e che il modello rilegge poi a ogni richiesta:
l'85% arriva dai risultati degli strumenti e il 5% dai prompt. La finestra rende quindi soprattutto
quando decide con quale contesto parte un compito e che cosa ci entra, molto meno quando accorcia la
prosa.

## Come si presenta

La finestra si apre con una scorciatoia (per esempio `Ctrl+B P`, che oggi è libera), dal menu
«Strumenti» e dal menu dell'intestazione di un pane agente. Si propone anche da sola quando incolli
in un pane agente un testo di qualche decina di righe: l'incolla passa già da Spritzer (`paste_text`
in `src/control/app/keys.rs`), che può chiedere se aprire il blocco nella finestra invece di
mandarlo com'è. La destinazione proposta è il pane agente con il focus o, se il focus è su una shell
o sull'editor, l'ultimo agente usato nello stesso workspace.

```text
┌ Prompt → «claude · spritzer» ───────┬─────────────────────────────────────┐
│ PRIMA · 2.100 token                 │ DOPO · 380 token                    │
│ il test di split non passa più dopo │ <log comando="cargo test sql::">    │
│ le modifiche di ieri, sistemalo     │ [x38] test <NOME> ... ok            │
│                       ~~~~~~~~~     │ test …::split_plsql_units FAILED    │
│ running 39 tests                    │ …                        log −87%   │
│ test boundary::system::sql::… ok    │ </log>                              │
│ …                                   │ il test di split non passa più …    │
│                                     │ Riferimenti: `split` → sql.rs:1446  │
├─────────────────────────────────────┴─────────────────────────────────────┤
│ ● «sistemalo»: correggere `split` o aggiornare il test?                   │
│ ● Verifica assente: «finché `cargo test sql::` passa»           [Applica] │
│ ○ Log ridotto dell'87%, in <log> e prima della domanda          [Annulla] │
├───────────────────────────────────────────────────────────────────────────┤
│ [Invia a «claude · spritzer» ▾]   [Incolla senza inviare]   [Copia]       │
└───────────────────────────────────────────────────────────────────────────┘
```

La sezione «Prima» è un editor: contiene quello che hai scritto o incollato, con le note
sottolineate nel punto a cui si riferiscono. La prosa non viene mai riscritta da sola, come vuole
[Segmentare](TECNICHE-PROMPT.md#segmentare): un cambio a una tua frase è sempre una proposta, da
applicare con un click o con `Ctrl+.`.

La sezione «Dopo» è in sola lettura e si ricalcola mentre scrivi: è il testo che partirà. La prosa
resta la tua parola per parola. Cambiano il materiale incollato, compresso secondo il tipo, e il
contorno, cioè i tag attorno ai blocchi, la domanda spostata dopo un materiale lungo e i riferimenti
risolti in coda. Ogni trasformazione ha un segno a margine con il tipo e il risparmio («log −87%») e
una riga nell'elenco delle note, con il cerchio vuoto e il pulsante «Annulla» che riporta quel
blocco all'originale; l'elenco resta con il prompt, così si vede sempre che cosa è stato tolto. In
cima alle due sezioni c'è il peso in token, stimato con il rapporto misurato sui transcript. Il
numero va letto moltiplicato, perché il testo resta nel contesto e il modello lo rilegge a ogni
richiesta successiva, fino alla fine della sessione o alla prossima compattazione.

Le note con il cerchio pieno sono i suggerimenti. Quelli che hanno una correzione certa offrono un
pulsante: «Applica» inserisce il comando di verifica trovato nel terminale, «Scegli» risolve un
riferimento ambiguo fra i candidati, «Invia in una sessione nuova» compare quando il prompt non
c'entra con la sessione di destinazione. Quelli che chiedono una cosa che sai solo tu, come che cosa
vuol dire "sistemalo", fanno la domanda e basta. Una regola che nel progetto non serve si spegne
dalla nota stessa, e la scelta resta nelle impostazioni del workspace.

«Invia a» incolla il «Dopo» nel pane di destinazione con il bracketed paste e preme Invio; il menu ▾
elenca gli agenti della colonna AGENTI con il loro stato. «Incolla senza inviare» fa quello che fa
oggi «Invia all'agente» delle note del browser, e «Copia» mette il testo negli appunti. L'invio ha
tre controlli che il pulsante non salta. La destinazione deve essere un pane agente con il bracketed
paste attivo, perché in una shell ogni riga del prompt diventerebbe un comando. Se sullo schermo c'è
un dialogo (un permesso, una domanda di `AskUserQuestion`, l'approvazione del piano, che
`src/entity/term/prompt.rs` già riconosce) il testo sceglierebbe un'opzione, quindi l'invio aspetta
che il dialogo si chiuda. Se l'agente sta lavorando il messaggio finisce in coda, e la finestra lo
dice prima di mandarlo.

Conviene costruirla come una console momentanea del menu «Strumenti» (`src/entity/console.rs`), cioè
un documento in memoria dell'editor con una seconda vista, come la vista «Modulo» dei file `.http`
(`src/boundary/ui/explorer/api_form.rs`). La sezione «Prima» eredita così tutto quello che l'editor
sa già fare, dall'annullamento alla ricerca, e la finestra a sé viene da «Stacca in una finestra»
(`src/boundary/ui/explorer/dock.rs`), comoda per tenerla su un altro monitor accanto ai terminali.
Un pannello modale come quello delle impostazioni sarebbe più semplice da disegnare, ma
obbligherebbe a rifare l'editor.

## Un esempio

Un caso tipico è un test che fallisce in una shell accanto all'agente. Copi dal pane «pwsh» l'output
di `cargo test sql::` con il backtrace attivo (`RUST_BACKTRACE=1`), un'ottantina di righe, e scrivi
una riga sopra:

```text
il test di split non passa più dopo le modifiche di ieri, sistemalo

running 39 tests
test boundary::system::sql::tests::cancel_stops_a_long_query_if_text_driver_installed ... ok
test boundary::system::sql::tests::failed_connection_reports_scrubbed_error ... ok
… altre 36 righe «... ok» …
test entity::sql::tests::split_plsql_units ... FAILED

failures:

---- entity::sql::tests::split_plsql_units stdout ----

thread 'entity::sql::tests::split_plsql_units' panicked at src\entity\sql.rs:2014:9:
assertion `left == right` failed
  left: 3
 right: 2
stack backtrace:
   0: std::panicking::begin_panic_handler
             at /rustc/…/library\std\src\panicking.rs:697
   … frame da 1 a 3, in core …
   4: spritzer::entity::sql::tests::split_plsql_units
             at .\src\entity\sql.rs:2014
   5: spritzer::entity::sql::tests::split_plsql_units::closure$0
             at .\src\entity\sql.rs:1985
   … frame 6 e 7, in core …
note: Some details are omitted, run with `RUST_BACKTRACE=full` for a verbose backtrace.


failures:
    entity::sql::tests::split_plsql_units

test result: FAILED. 38 passed; 1 failed; 0 ignored; 0 measured; 1202 filtered out; finished in 0.05s

error: test failed, to rerun pass `--lib`
```

Il «Dopo» tiene la tua frase com'è e trasforma il resto:

```text
<log comando="cargo test sql::" uscita="101">
[x38] test <NOME> ... ok
test entity::sql::tests::split_plsql_units ... FAILED
thread 'entity::sql::tests::split_plsql_units' panicked at src\entity\sql.rs:2014:9:
assertion `left == right` failed
  left: 3
 right: 2
frame del workspace: 4 spritzer::entity::sql::tests::split_plsql_units (.\src\entity\sql.rs:2014),
5 la sua closure (.\src\entity\sql.rs:1985); 6 frame di std e core omessi
test result: FAILED. 38 passed; 1 failed; 0 ignored; 0 measured; 1202 filtered out
</log>

il test di split non passa più dopo le modifiche di ieri, sistemalo

Riferimenti: `split` → src/entity/sql.rs:1446; `split_plsql_units` → src/entity/sql.rs:1985;
"le modifiche di ieri" → i commit del giorno prima che toccano src/entity/sql.rs.
```

Comando e codice di uscita vengono dalla provenienza: il blocco è stato copiato da un pane di
Spritzer, che sa quale comando l'ha prodotto e, con le marcature OSC 133 descritte più avanti, come
è finito. Le righe `ok` sono diventate un template alla Drain, lo stack trace ha tenuto solo i frame
del workspace e le righe che ripetono il nome del test fallito sono sparite; i nomi sono stati
cercati nell'indice e "ieri" in git. Restano due note da decidere. La prima chiede che cosa vuol
dire "sistemalo", perché correggere `split` e aggiornare il test sono due lavori diversi e solo tu
sai quale vuoi. La seconda propone la verifica, «correggi finché `cargo test sql::` passa», presa
dallo stesso comando: è il consiglio di [Cosa scrivere](TECNICHE-PROMPT.md#cosa-scrivere) con il
comando già trovato. Il peso scende da circa 2.100 a 380 token.

## Dal prima al dopo

Il percorso è quello di un compilatore, come in [Tecniche statiche, senza
IA](TECNICHE-PROMPT.md#tecniche-statiche-senza-ia): segmentare, risolvere, comprimere, controllare
ed emettere il «Dopo» con le note, l'elenco reversibile delle trasformazioni e la stima del peso.
Ogni fase è una funzione pura in `src/entity/prompt/`, con i test. Quello che cambia rispetto a un
programma esterno sono gli ingressi, molto più precisi.

La segmentazione parte dalla provenienza. L'editor della finestra vede l'incolla come un'operazione
a sé, quindi sa quale testo hai scritto e quale hai incollato senza indovinarlo dalla forma delle
righe. Se il testo è stato copiato dentro Spritzer ne conosce anche l'origine: la selezione di un
pane con le sue righe e il comando che le ha prodotte, la selezione dell'editor con file e righe, la
griglia dei risultati SQL, la risposta di un file `.http`, gli errori del browser. Basta che la
copia registri origine e impronta del testo; all'incolla, se l'impronta coincide, il tipo del blocco
è certo. Per il testo che arriva da fuori serve il segmentatore di SmallMonk (blocchi delimitati da
fence, poi la quota di righe di stack, log o codice per paragrafo), da portare in Rust.

La compressione segue la tabella di [Comprimere per tipo](TECNICHE-PROMPT.md#comprimere-per-tipo),
con tre differenze che vengono dai dati di Spritzer. Un frame di uno stack trace è "del workspace"
quando il suo file si trova nell'indice, non quando il percorso somiglia a quello del progetto. Il
codice copiato dall'editor diventa `file:riga-riga` senza winnowing, e quello arrivato da fuori si
cerca con la ricerca di snippet su più righe che l'indice offre già nel doppio Shift, lasciando il
winnowing ai testi con piccole differenze. I segreti si riconoscono per valore oltre che per
entropia, perché Spritzer conosce quelli dell'utente. I segnaposto valgono solo per i segreti e per
i blocchi di dati opachi come base64 e JWT: la mappa locale «per rimettere i valori nella risposta»
funziona con un client dell'API, ma la risposta di un agente nel terminale non si riscrive, e un
agente che riceve `<UUID_1>` lo userà così com'è in una query. Un UUID che serve all'agente resta
intero.

La risoluzione cerca nomi di file e simboli nell'indice (`IndexRegistry::symbols` e `search` in
`src/boundary/system/index/mod.rs`), tabelle e colonne nel catalogo SQL, commit e branch in git, e
risolve i deittici con lo stato dell'interfaccia: "questo file" è il documento attivo, "l'errore"
l'ultimo blocco d'errore nel pane di destinazione o nelle shell della stessa cartella. Un
riferimento ambiguo diventa una nota con i candidati, mai una scelta fatta in silenzio. In questo
progetto però i nomi scritti nei prompt sono pochi: solo il 17% dei prompt che aprono una sessione
cita un file, e nessuna delle 1.096 ricerche fatte dall'agente dopo un prompt cercava un nome
scritto nel prompt. L'agente cerca quello che il prompt descrive a parole, come "il pannello del
consumo". La risoluzione che rende qui va dalla descrizione al file, e i dizionari per farla
dipendono dal workspace. In ogni workspace ci sono i titoli della documentazione del progetto, i
nomi delle cartelle e dei file e lo storico, con le co-occorrenze fra le parole dei prompt e i file
letti subito dopo. Questo repository ne ha due in più, scritti a mano: la [knowledge
base](../kb/README.md), che dà i nomi che l'utente vede in ogni area, e le tabelle di
[ARCHITETTURA.md](../ARCHITETTURA.md), che legano le funzioni dell'app ai file; un altro progetto
può non avere niente di simile. Questi riferimenti sono probabili, non certi, e il «Dopo» li offre
come puntatori da aggiungere con un click.

Il controllo applica le regole di [Controllare il prompt](TECNICHE-PROMPT.md#controllare-il-prompt),
con una gravità che dipende dal punto della sessione in cui il prompt arriva. Un deittico nel primo
prompt di una sessione non ha antecedenti per l'agente e va segnalato, mentre nei prompt successivi
di solito ce l'ha nella conversazione: i deittici compaiono nel 31% dei primi prompt e nel 16% dei
successivi, e la nota serve soprattutto nei primi. Dopo una compattazione, "come prima" può
riferirsi a un testo che il modello non ha più. Gli errori di battitura si segnalano solo negli
identificatori e nei percorsi, confrontati con il nome più vicino dell'indice; nella prosa il
modello li capisce lo stesso. Le regole legate a un agente, come `@percorso` per allegare un file
piccolo, valgono solo per l'agente che le capisce.

## Quello che Spritzer sa

Spritzer raccoglie già quasi tutto quello che serve alla finestra. La tabella dice dove sta ogni
dato e che cosa permette.

| Dato | Dove sta | Che cosa permette |
|---|---|---|
| Testo dei pane, scrollback compreso | `Pane::screen_rows` in `src/entity/term/pane.rs` | risolvere "l'errore" e "l'output"; trovare l'ultimo comando fallito |
| Cartella, stato e dialoghi di ogni pane | OSC 7 e 7501 in `src/entity/term/osc.rs`, `src/entity/term/prompt.rs`, `spritzer hook` | scegliere la destinazione; non scrivere dentro un dialogo; avvisare se l'agente lavora |
| Transcript della destinazione | lettori in `src/boundary/system/usage.rs`, `sessions.rs`, `subagents.rs` | file e righe già letti, insieme di lavoro della sessione, compattazioni, contesto attuale |
| JSON della statusLine | `%LOCALAPPDATA%\spritzer\cc\<session_id>.json` (`src/boundary/cli/statusline.rs`) | modello, finestra di contesto, percentuali dei limiti di 5 ore e settimanale |
| Indice del workspace | `src/entity/index/`: file, definizioni, usi, trigrammi | percorsi e simboli in `file:riga`, refusi negli identificatori, codice incollato ritrovato nel workspace |
| Editor | tab dei file e console momentanee, anche non salvate | "questo file", "la selezione", avviso sulle modifiche non salvate |
| Git | `HEAD` ogni 3 s e `status --porcelain=v2` in `src/boundary/system/git.rs` | file modificati, commit citati a parole, branch corrente |
| Catalogo SQL | `src/entity/sql_catalog.rs`, `sql_table_info.rs`, connessioni in `config.toml` | colonne delle tabelle citate, chiavi esterne che le collegano, dialetto, permesso di scrittura |
| API explorer | file `.http` (`src/entity/http_file.rs`) e ultima risposta della vista «Modulo» | risposta incollata ridotta allo schema; richiesta indicata con file e nome |
| Browser di debug | note, errori di console e rete, server MCP (`src/boundary/cli/mcp.rs`) | un rimando a note ed errori, che l'agente legge con `browser_notes` e `browser_console` |
| Segreti | `$env` cifrate con DPAPI (`src/entity/agent_env.rs`), password SQL nella Gestione credenziali | oscuramento per valore esatto |
| Istruzioni e documentazione | CLAUDE.md, AGENTS.md, skill, memoria, `docs/kb/`, `docs/ARCHITETTURA.md` | regole da non ripetere; dizionario dalle parole dell'interfaccia ai file |

## Ottimizzazioni che un programma esterno non può fare

La più grande riguarda la sessione a cui va il prompt. Dal transcript la finestra sa quali file la
sessione ha letto o modificato, quanto è grande il contesto e se c'è stata una compattazione. Se
nessuno dei file che il prompt cita o descrive, risolti come sopra, sta nell'insieme di lavoro della
sessione e il contesto è già grande, il compito è probabilmente scollegato e la nota propone «Invia
in una sessione nuova»: Spritzer scrive `/clear` nel pane (o il comando equivalente dell'agente,
come `/new` in Codex) e, quando l'agente è di nuovo pronto, il prompt; la sessione vecchia resta
nella sezione SESSIONI. È la regola di `/clear` fra compiti scollegati di [Il contesto che si carica
da solo](TECNICHE-PROMPT.md#il-contesto-che-si-carica-da-solo) resa un pulsante, e nelle misure è la
leva più forte: dal secondo prompt di una sessione in poi, 39 turni su 100 fra quelli che toccano
file non hanno file in comune con i turni precedenti, 24 di questi partono con oltre 100.000 token
di contesto e ripartire da zero avrebbe evitato fino all'8% di tutte le letture della cache. Nessun
file in comune non prova che il compito sia scollegato, perché aggiornare la documentazione dopo il
codice tocca altri file, quindi resta una proposta. Quando invece il compito continua ma il contesto
è vicino alla compattazione automatica, la finestra propone una nota di passaggio compilata dal
transcript (file toccati, attività aperte nella lista dell'agente, ultimi comandi con il loro esito,
commit fatti), da mandare in una sessione nuova al posto della compattazione.

Dare all'agente un modo per verificare il lavoro è spesso l'informazione che rende di più ([Cosa
scrivere](TECNICHE-PROMPT.md#cosa-scrivere)), ma solo il 12% dei prompt che aprono una sessione
nomina un comando o un criterio di verifica. Spritzer può trovarlo da sé, perché l'ultimo comando
fallito in una shell della stessa cartella è spesso quello che dice quando il lavoro è finito. Con
OSC 133, le marcature che pwsh con oh-my-posh o bash con un piccolo script di integrazione possono
mandare attorno al prompt, lo scanner di `src/entity/term/osc.rs` saprebbe dove comincia e finisce
ogni comando, dove sta il suo output e con quale codice di uscita è finito; e siccome è Spritzer ad
avviare le shell, può aggiungere l'integrazione da sé. Senza, il comando si trova dalla riga del
prompt sopra l'output (`PS C:\…>`). Quando il terminale non dice niente, i candidati vengono dal
progetto: `cargo test` se c'è un `Cargo.toml`, gli script di `package.json`, gli
`scripts/check-*.ps1`, i comandi scritti in CLAUDE.md, e dallo storico i comandi che hanno chiuso
compiti simili.

L'agente legge i file dal disco, e tu puoi avere davanti una versione diversa. Se il prompt parla di
un file che nell'editor di Spritzer ha modifiche non salvate, l'agente lavorerà sulla versione
vecchia senza saperlo. La finestra lo sa, perché l'editor tiene i documenti non salvati e la ricerca
li usa già al posto del disco, e propone «Salva e invia». Claude Code avvisa il modello quando un
file già letto cambia sul disco (nei transcript del progetto è successo 53 volte), ma una modifica
non salvata non è sul disco e non la vede nessuno.

I puntatori con le righe fanno leggere all'agente solo il pezzo che serve. Le letture di file sono
il 55% del testo che gli strumenti mettono nel contesto, e l'agente legge volentieri per intervalli
(`sed -n 'a,bp'`, Read con offset). Per un simbolo il puntatore va dalla definizione indicata
dall'indice alla definizione successiva; per un documento è la sezione sotto un titolo, con le righe
ricavate dal parser Markdown che l'anteprima usa già. Conta soprattutto per i file grandi:
`docs/ARCHITETTURA.md` vale circa 92.000 token, quasi metà di una finestra di contesto da 200.000, e
`src/control/app.rs` è il file da cui l'agente ha letto più testo, in 104 letture.

Le tabelle citate in un prompt si allegano con il loro collegamento invece che con gli schemi
interi. Le chiavi esterne del catalogo (`src/entity/sql_table_info.rs`) formano un grafo, e il
percorso più breve fra due tabelle nominate dà la join con le sole colonne che servono. Dialetto e
permesso di scrittura vengono dalla connessione del workspace; il resto l'agente può chiederlo al
server MCP di `spritzer-sql`.

I segreti dell'utente si oscurano per valore. I valori segreti delle variabili `$env`, le password
delle connessioni SQL salvate nella Gestione credenziali e le stringhe di connessione sono noti a
Spritzer, che li cerca nel prompt così come sono. L'oscuramento delle stringhe ad alta entropia
resta per tutto il resto, ma un segreto noto non gli sfugge più.

Il rischio si misura sui permessi veri. La regola «operazione rischiosa senza vincoli» di
[Controllare il prompt](TECNICHE-PROMPT.md#controllare-il-prompt) guarda le parole; Spritzer sa se
il rischio c'è. Un `DELETE` nel prompt pesa diversamente se il workspace ha una connessione SQL con
le scritture permesse alla CLI e al server MCP (`cli_writes`) o solo in lettura, e "pusha" pesa di
più su `main` che su un branch di feature, con il branch letto dal thread di git.

Il costo si mostra nella moneta che conta per chi usa la finestra. Con una chiave API è in dollari;
con un abbonamento è la percentuale dei limiti di 5 ore e settimanale, che il bridge della
statusLine legge (`rate_limits`). Spritzer ha le due serie, percentuali nel tempo e token dai
transcript, e da queste stima quanto pesa un blocco sul limite di 5 ore. Nello stesso punto va il
timer della cache. Nelle sessioni di questo progetto la cache dura un'ora (tutte le scritture nei
transcript hanno quella durata), e una richiesta dopo una pausa più lunga riscrive l'intero
contesto: nei transcript vale il 5% delle scritture. La finestra sa da quanto l'agente di
destinazione è fermo e può dire, prima dell'invio, che la cache scade fra quattro minuti, o che è
scaduta e per un compito nuovo conviene una sessione nuova.

Alcune parti di un prompt diventano controlli che un programma esegue. Collegato dalla categoria
«Integrazioni» delle impostazioni, Spritzer è già un hook di Claude Code e riceve, fra gli altri
eventi, `UserPromptSubmit`, `Stop` e `PreToolUse` (`src/boundary/cli/hook.rs`). Quando un prompt
mandato dalla finestra dichiara una verifica («finché `cargo test sql::` passa»), la finestra la
registra per quella sessione e l'hook `Stop` controlla nel transcript che il comando sia stato
eseguito con successo dopo l'ultima modifica; se no risponde con `decision: "block"` e il motivo, e
Claude continua invece di fermarsi. Il campo `stop_hook_active` e il limite di otto continuazioni
evitano i giri a vuoto ([guida agli hook](https://code.claude.com/docs/en/hooks)). Un perimetro
dichiarato («solo `src/entity/sql.rs`») diventa un `PreToolUse` su Edit e Write che rifiuta, con il
motivo, le modifiche fuori. È la regola di [Il contesto che si carica da
solo](TECNICHE-PROMPT.md#il-contesto-che-si-carica-da-solo) per cui una regola senza eccezioni va in
un hook, applicata a un solo prompt. L'hook però non può fare il lavoro della finestra:
`UserPromptSubmit` può aggiungere contesto o bloccare un prompt, non riscriverlo, e per questo il
filtro sta prima dell'invio.

La maggior parte dei prompt non passerà dalla finestra: 146 su 188 continuano una conversazione,
sono brevi (mediana 52 caratteri) e si scrivono direttamente nel pane. Per questi basta il minimo.
Lo stesso hook `UserPromptSubmit` aggiunge un rimando a quello che è successo nei terminali
dall'ultimo turno, senza il contenuto. L'app desktop di Claude lo fa già, e nei transcript del
progetto compare 7 volte: dice quante righe nuove sono comparse in un terminale e di leggerle solo
se la domanda le riguarda. In Spritzer diventerebbe «nel pane "pwsh" `cargo test` è uscito con 101
dopo il tuo ultimo turno (77 righe)», con uno strumento nuovo del server MCP (`terminal_tail`) per
leggerle quando servono.

## Analisi statiche

Le analisi si distinguono per quello che leggono. Segmentazione e lint funzionano anche sul solo
testo, come in un programma esterno, e migliorano con i dati di Spritzer; le altre righe della
tabella hanno bisogno di quei dati.

| Analisi | Che cosa legge | Che cosa produce |
|---|---|---|
| Segmentazione | testo, eventi di incolla, origine degli appunti | blocchi di prosa, codice, log, stack trace, JSON, griglia, diff |
| Lint | testo | le regole di [Controllare il prompt](TECNICHE-PROMPT.md#controllare-il-prompt), con la gravità secondo il punto della sessione |
| Risoluzione | indice, catalogo SQL, albero dei file, git, documentazione del progetto | `file:riga`, colonne e chiavi esterne, commit; refusi con il nome più vicino |
| Copertura della sessione | transcript e statusLine della destinazione | righe già lette, insieme di lavoro, contesto attuale, compattazioni |
| Stato dell'ambiente | pane, editor, git, connessioni | ultimo comando fallito, documenti non salvati, branch, permessi di scrittura, agente occupato o in un dialogo |
| Peso | testo dopo le trasformazioni | token per blocco con il rapporto misurato |
| File di istruzioni | CLAUDE.md, AGENTS.md, skill, memoria, documenti citati | duplicati e divergenze, riferimenti morti, peso per file, sezioni da spostare |
| Storico | tutti i transcript | regole che contano, dizionario di alias, errori ricorrenti, cause delle ricostruzioni della cache, rapporto caratteri/token |

Le stesse analisi valgono per i file che il modello legge a ogni sessione. Aperto nella finestra, un
file di istruzioni mostra il peso con il rapporto misurato, le divergenze con le sue copie, i
riferimenti a file, comandi e funzioni che non esistono e le sezioni che riguardano una sola
cartella, da spostare in una regola con `paths:` come spiega [Il contesto che si carica da
solo](TECNICHE-PROMPT.md#il-contesto-che-si-carica-da-solo). In questo repository i casi ci sono
già. `AGENTS.md`, che leggono Codex e opencode, riprende quasi tutto `CLAUDE.md`: gli manca la
sezione sui subagenti, che pure descrive anche il routing di OpenCode, e ha una nota su sccache che
`CLAUDE.md` non ha, quindi due agenti sullo stesso progetto seguono regole diverse. Le skill in
`.agents/skills/` sono per ora copie identiche di quelle in `.claude/skills/`, e un confronto delle
impronte basta a tenerle così. `CLAUDE.md` rimanda a `docs/ARCHITETTURA.md`, che vale circa 92.000
token, dove un rimando a una sezione costerebbe meno di un rimando al file intero. Al 21 dicembre
2026, poi, il contratto di `platform::os` in quel documento nomina `is_file_locked`, decisa per
Antigravity CLI ma non ancora nel codice: un riferimento che il controllo segnalerebbe finché la
funzione non c'è.

Lo storico serve a due cose che le regole da sole non danno. La prima è sapere quali regole contano
davvero, confrontando compiti di dimensioni simili: nei transcript i prompt che citano file portano
in media a 14,8 richieste contro 11,5, non perché citare file faccia male ma perché arrivano con i
compiti più grandi. La seconda è trovare gli errori che si ripetono e trasformarli in una riga di
CLAUDE.md o in un controllo. Il caso più chiaro del progetto è `cargo build` che fallisce con
«Accesso negato (os error 5)» perché lo `spritzer.exe` da sovrascrivere è ancora in esecuzione, 11
volte nei transcript: un `PreToolUse` sui comandi di build può dirlo all'agente prima che la build
parta, con lo stesso controllo del lock (`is_file_locked`) che il contratto prevede.

## Quello che il prompt presuppone sul progetto

Le analisi viste finora guardano la forma del prompt. Un prompt però dice anche molte cose sul
progetto: nomina funzioni e file, dice dove stanno, racconta lo stato dei test, si riferisce alle
modifiche di ieri, usa le parole dell'interfaccia. L'agente prende tutto per vero, e quando una di
queste affermazioni è sbagliata lo scopre solo cercando, oppure non lo scopre. Spritzer può
controllarle prima dell'invio, perché il progetto si può interrogare: l'indice sa che cosa esiste e
dove, git sa che cosa è cambiato, i terminali sanno come sono finiti gli ultimi comandi, l'editor sa
che cosa non è salvato.

Ogni controllo dà uno di tre esiti: confermato, smentito o non verificabile. Le conferme non fanno
rumore e al massimo diventano un riferimento in coda al «Dopo». Le smentite diventano note con la
correzione e un pulsante «Aggiungi la correzione», che la scrive fra i riferimenti; la tua frase
resta com'è, come nel resto della finestra. Quello che non si può verificare non produce note.

Le ipotesi sul codice seguono lo schema del resto dello studio: estrazione e regole in funzioni pure
sotto `src/entity/prompt/`, interrogazioni del progetto nei moduli di `boundary` che esistono già,
pochi moduli nuovi.

```text
src/entity/prompt/
├── claims.rs                   affermazioni e presupposti estratti dal testo, con l'intervallo
├── glossary.rs                 indice momentaneo dei termini del prompt e della sessione
├── task.rs                     tipo di compito, caselle mancanti, consegna e perimetro
├── impact.rs                   raggio d'azione, dimensione stimata, divisione in sotto-compiti
├── material.rs                 testo tagliato, istruzioni nel materiale, dati personali, link
└── history.rs                  impronte dei prompt passati e statistiche per forma
src/boundary/system/git.rs      + renames(): file rinominati e cancellati di recente
src/boundary/system/issues.rs   issue citate nel prompt, lette con gh
src/control/app/prompt_glue.rs  + interrogazioni asincrone ed esiti dei controlli
```

### Completezza rispetto al tipo di compito

[Modelli per tipo di compito](TECNICHE-PROMPT.md#modelli-per-tipo-di-compito) elenca che cosa serve
a ogni tipo di compito: per un bug il comportamento atteso, quello osservato, i passi, l'errore
esatto, i file sospetti e il comando che verifica la correzione. Riconosciuto il tipo, uno statico
vede quali di queste caselle mancano, e la nota diventa precisa: "bug: manca il comportamento
atteso" invece di "prompt vago". Due caselle valgono per quasi tutti i compiti di codice. La prima è
la consegna: commit, push, pull request, un file o solo una risposta. Il 21% dei primi prompt nei
transcript parla di operazioni git, e quando il prompt tace l'agente decide da sé, cosa che su
`main` o `develop` pesa. La seconda è il perimetro, cioè che cosa deve restare identico, che in un
refactor conta quanto il cambiamento.

Nel codice, `task.rs` classifica il compito con parole chiave e verbi in italiano e in inglese ("non
funziona", "errore", "aggiungi", "rinomina", "sposta", "perché", "spiega") e tiene le caselle di
ogni tipo come dati, ognuna con i suoi rilevatori: espressioni regolari per "dovrebbe", "invece",
"atteso", comandi fra backtick, percorsi, messaggi d'errore incollati. Il branch corrente arriva da
`git.rs`, così la nota sulla consegna compare solo quando serve: un compito che modifica codice, su
un branch condiviso, senza una parola su commit o push.

### Affermazioni verificabili

Le affermazioni di un prompt sono di pochi tipi, e ognuno ha la sua fonte. L'esistenza: "la funzione
`forward_notes`", "il test di `split`", "la tabella ordini". La posizione: "il parser in `entity`",
"la funzione in `app.rs`". La relazione: "`on_browser_wake` chiama `paste_text`". La quantità: "un
file piccolo", "sotto le 1.500 righe". Lo stato: "il test ora passa", "ho già salvato", "ho fatto
commit". Il tempo: "le modifiche di ieri", "prima dell'ultimo merge". E il già fatto: "aggiungi un
test per `split`", quando di test che la usano ce ne sono già.

Con i dati che Spritzer ha oggi le smentite sarebbero di questo tipo. "Aggiungi a `usage.rs` la
lettura del transcript": `usage.rs` ha già 1.817 righe prima dei test, oltre la soglia di 1.500 di
`scripts/check-layers.ps1`, e la nota lo dice prima che se ne accorga l'agente o il controllo. "Il
test ora passa": l'ultimo `cargo test` nel pane accanto è uscito con 101. "Sistema
`src/entity/foo.rs`": il file è stato rinominato tre giorni fa, ed ecco il nome nuovo. "Aggiungi un
test per `split`": `src/entity/sql.rs` ha già 30 test, e la nota elenca quelli che chiamano `split`.

Nel codice, `claims.rs` estrae le affermazioni con espressioni regolari che legano una parola indice
("funzione", "metodo", "file", "test", "tabella", "colonna", "modulo", "cartella" e gli equivalenti
inglesi) a un nome fra backtick o con la forma di un identificatore o di un percorso, e riconosce le
costruzioni di posizione ("in", "dentro"), di quantità (un numero seguito da "righe" o "test") e di
stato ("passa", "fallisce", "compila", "salvato", "committato"). Il risultato è una lista di `Claim`
con tipo, soggetto, oggetto e intervallo nel testo, testata su frasi di esempio. Le verifiche girano
in `prompt_glue.rs`, asincrone come la risoluzione. Esistenza e posizione usano
`IndexRegistry::symbols` con `SymbolQuery::Definitions`; la relazione usa `SymbolQuery::Usages` e
controlla che un uso cada fra la definizione del chiamante e la definizione successiva; le quantità
contano le righe dallo snapshot dell'indice; lo stato legge l'esito dell'ultimo comando (con OSC
133), i documenti non salvati dell'editor e `git status`; il tempo usa `git log`.

Per i nomi superati serve una funzione nuova in `git.rs`, `renames`, che esegue
`git log -M --diff-filter=RD --name-status` sugli ultimi commit nel thread di git e restituisce le
coppie nome vecchio e nome nuovo e i file cancellati, con commit e data. Il parsing è una funzione
pura, come `parse_status`. Si chiama solo quando un percorso citato non è nell'indice, quindi non
aggiunge lavoro al ciclo di 3 secondi.

I vincoli del progetto sono il caso più delicato, perché Spritzer si usa anche su altri progetti e
non può tenere nel codice le regole di questo. L'ipotesi è un file versionato nel repository, per
esempio `.spritzer/vincoli.toml`, con le regole controllabili: righe massime per file, importazioni
vietate per strato, budget di dimensione. `scripts/check-layers.ps1` potrebbe leggere lo stesso
file, così le regole stanno in un solo posto; senza il file restano i controlli generici. I
conflitti fra il prompt e le istruzioni di CLAUDE.md ("fai tutto tu" contro "le feature si
implementano con i subagenti") si cercano con le stesse terne soggetto, polarità e oggetto delle
contraddizioni interne, ma con poca precisione: vengono per ultimi, e la nota informa senza
bloccare, perché un prompt può voler cambiare una regola.

### Dal vocabolario dell'utente al codice

Quando scrivi «Stacca in una finestra» o "il menu Strumenti" usi le etichette dell'interfaccia, e
dove le etichette si ritrovano nel codice sono il dizionario dalla descrizione al file più preciso
che c'è. Nel codice di Spritzer sono le chiavi di `src/entity/i18n.rs`, 1.774 coppie
italiano-inglese, e compaiono letterali nel codice che le usa:
«Stacca in una finestra» porta a `src/boundary/ui/explorer/mod.rs:1915` e `:2560`, e "Detach into a
window" porta alla stessa coppia (`i18n.rs:509`) e da lì agli stessi punti. È il caso che i
transcript mostrano più spesso, l'agente che cerca una cosa descritta a parole.

Nel codice basta una ricerca letterale in due passi, con la ricerca nei file che l'indice offre già.
Il primo passo cerca l'etichetta citata (fra virgolette, fra «» o riconosciuta come voce di menu)
così com'è nel workspace. Se l'unico risultato sta in una tabella di traduzioni, il secondo passo
cerca la chiave, cioè l'altra lingua della coppia. Solo il primo passo vale in ogni workspace, e
trova le etichette scritte direttamente nel codice. Il secondo dipende dal progetto: `i18n.rs` è una
tabella di Spritzer, e molti workspace non hanno tabelle di traduzione. Dove ci sono si riconoscono
dal formato (JSON di locale, `.po`, `.resx`, coppie in un file di codice come qui); dove non ci sono
il secondo passo non fa niente, e in un progetto senza interfaccia non ci sono nemmeno etichette da
cercare. In quei casi la descrizione si risolve con la documentazione del progetto, lo storico e
l'indice momentaneo dei termini. In questo repository le pagine di `docs/kb/` che citano
l'etichetta aggiungono anche l'area dell'app.

Il secondo dizionario sono le issue. "Come in #125" o "chiudi #111" diventano titolo, stato ed
etichette della issue. Il modulo nuovo `src/boundary/system/issues.rs` esegue
`gh issue view <n> --json number,title,state,labels` con lo stesso avvio senza console di `git.rs`,
solo se `gh` è nel PATH e il remote del repository è su GitHub, e tiene i risultati in memoria per
la sessione. Senza `gh` la nota non compare: Spritzer non fa chiamate di rete sue e non chiede
credenziali in più.

### Impatto e organizzazione del lavoro

Dai file e dai simboli risolti si ricava il raggio d'azione: chi usa quello che il prompt chiede di
cambiare, e quali test lo coprono. "Cambia la firma di `paste_text`" tocca `forward_notes`,
`forward_errors` e `on_browser_wake`, e la nota lo dice prima, con i test da citare. Dallo stesso
dato e dallo storico dei prompt simili viene una stima della dimensione (file, aree dell'app,
richieste attese), che serve a proporre lo sforzo, la modalità piano o il modello; in questo
progetto corrisponde alla mappa delle difficoltà della skill `implements-features`, da Sonnet a
Opus. Se il prompt contiene richieste indipendenti che toccano file diversi, la nota propone di
dividerle: un prompt per richiesta, ognuno in un workspace nuovo su un worktree git, che Spritzer sa
già creare dal menu ▾.

Nel codice, `impact.rs` riceve gli usi trovati con `SymbolQuery::Usages` e li raggruppa per file e
per area. Un uso è di test se sta in un file di test per percorso (`tests/`, `*_test.*`, `*.spec.*`)
o dopo il `#[cfg(test)]` del file; se l'indice non tiene già questa informazione, basta registrare
per ogni file la riga di quell'attributo. La divisione in sotto-compiti parte dalle richieste
indipendenti che il lint conta già: se i loro insiemi di file sono disgiunti la proposta è sicura,
se si toccano non compare. Il numero massimo di agenti paralleli è un'impostazione, perché il tetto
di 4-5 build cargo di CLAUDE.md vale per questa macchina e per questo progetto.

### Qualità del materiale incollato

Il materiale incollato può essere tagliato, ostile, personale o irraggiungibile. Un JSON che non si
chiude, un blocco di codice senza la fence finale, uno stack trace senza la riga dell'errore o
un'istruzione SQL lasciata a metà dicono che manca un pezzo, e la nota lo chiede. Una pagina web o
un log possono contenere frasi rivolte al modello ("ignora le istruzioni precedenti"): il blocco
viene racchiuso come dato, con un avviso. Email, telefoni, IBAN, numeri di carta e codici fiscali in
una griglia di produzione si oscurano come i segreti. Un link su `localhost` a una porta dove non
risponde nessuno, o a una pagina che chiede il login, fa fallire l'agente, e la nota lo dice prima.

Nel codice tutto sta in `material.rs` e usa dipendenze che il progetto ha già. Il taglio del JSON si
riconosce con `serde_json`, che distingue una fine prematura (`Error::is_eof`) da un errore di
sintassi; fence e parentesi si contano; per l'SQL c'è `split` di `src/entity/sql.rs`. Le frasi di
iniezione sono un elenco di espressioni in italiano e in inglese, senza pretesa di completezza. I
dati personali usano `regex-lite` più le somme di controllo che tolgono i falsi positivi: modulo 97
per l'IBAN, Luhn per le carte, il carattere di controllo del codice fiscale. Per i link basta
`std::net::TcpStream::connect_timeout` con un timeout di qualche centinaio di millisecondi, in un
thread, senza API nuove in `platform`; gli host che chiedono il login sono un elenco (documenti
Google, SharePoint, Atlassian) estendibile nelle impostazioni.

### Dallo storico

Le parti di prompt che scrivi sempre uguali vanno in un comando slash o in una skill, come
suggerisce [Il contesto che si carica da
solo](TECNICHE-PROMPT.md#il-contesto-che-si-carica-da-solo). Per trovarle si confronta il prompt con
quelli passati, con le impronte di winnowing già previste per il codice. Lo storico potrebbe anche
segnalare i prompt che somigliano a quelli seguiti da una correzione o da un'interruzione, ma oggi i
dati non bastano: 7 correzioni e 9 interruzioni su 188 prompt non reggono una regola.

Nel codice, `history.rs` tiene le impronte dei prompt scritti a mano, estratti dai transcript con lo
stesso filtro dello script di misura (niente skill, riassunti o brief di subagent) e salvate solo in
locale, in `%LOCALAPPDATA%\spritzer\`. Un passaggio che compare in almeno tre prompt passati diventa
una nota che propone un comando in `.claude/commands/`. Per le correzioni si etichetta ogni prompt
guardando il successivo: una correzione esplicita, o il segno di interruzione che Claude Code scrive
nel transcript. La nota si attiva solo oltre una soglia di casi, per esempio 30.

### Un indice momentaneo dei termini

Una parte dei termini di un prompt torna: nello stesso prompt, nei prompt successivi della stessa
sessione, nei file che la sessione sta leggendo. Conviene risolverli una volta sola e tenerli in un
indice momentaneo, che vive quanto la sessione di destinazione e si butta con `/clear` o alla fine
della sessione. Ogni voce lega un termine, scritto come lo scrivi tu ("il pannello", "split", "la
griglia"), a quello a cui si riferisce: un file, un simbolo, un'etichetta dell'interfaccia, una
issue, una tabella. Accanto tiene quante volte il termine è comparso e da dove viene il
collegamento: dalla risoluzione, da una scelta fatta con «Scegli» o dall'insieme di lavoro della
sessione.

L'indice serve a quattro cose. Rende stabile la risoluzione: un riferimento ambiguo scelto una volta
resta scelto, e la finestra non fa due volte la stessa domanda. Suggerisce i nomi mentre scrivi
nella sezione «Prima»: se il completamento propone prima i termini della sessione e poi quelli
dell'indice del workspace, il prompt finisce per contenere nomi esatti, che oggi compaiono in un
primo prompt su sei (il 17% cita un file). Trova le incoerenze: la stessa cosa chiamata in due modi
nello stesso prompt, o la stessa parola che porta a due cose diverse, diventa una nota. E aiuta i
prompt scritti direttamente nel pane: quando l'hook `UserPromptSubmit` trova in un prompt breve un
termine dell'indice legato a qualcosa che l'agente non ha ancora letto, aggiunge il collegamento in
una riga di contesto invece di lasciarglielo cercare.

Un quinto uso sembra naturale ma rende poco: sostituire nel prompt i termini lunghi e ripetuti con
abbreviazioni definite una volta in una legenda. I prompt sono brevi (mediana di 160 caratteri il
primo, 52 i successivi), quindi le ripetizioni lunghe sono rare, e un agente che riceve
un'abbreviazione deve risalire al nome vero prima di usarlo negli strumenti, come con i segnaposto
degli UUID. La legenda ha senso solo per percorsi molto lunghi ripetuti molte volte, e anche lì come
proposta.

Nel codice l'indice è una struttura di `src/entity/prompt/glossary.rs`: una mappa da termine
normalizzato (minuscole, senza articoli, con plurali e singolari uniti) a voci con destinazione,
conteggio, origine e stato, cioè confermata dall'utente o solo probabile. L'estrazione dei termini è
una funzione pura che prende identificatori, percorsi, etichette fra virgolette e gruppi nominali
ricorrenti ("pannello del consumo") e li conta nel prompt e nei prompt precedenti della sessione.
`prompt_glue.rs` tiene in memoria un indice per sessione di destinazione e lo riempie con i
risultati della risoluzione e con l'insieme di lavoro letto da `session_facts.rs`; il completamento
della sezione «Prima» lo interroga prima dell'indice del workspace. Per i prompt scritti nel pane
l'hook deve poter leggere l'indice, mentre oggi parla con la finestra in una sola direzione (manda
lo stato tramite `SPRITZER_HWND` e `SPRITZER_PANE`). La strada più semplice è lo stesso meccanismo
dei controlli: Spritzer scrive l'indice di ogni sessione in un file in `%LOCALAPPDATA%\spritzer\` e
l'hook lo legge.

### Che cosa fare prima

I controlli di esistenza, posizione e nomi superati vengono prima di tutto: valgono in ogni
workspace con un indice, costano poco, sono esatti e colpiscono il punto debole dei transcript,
l'agente che cerca quello che il prompt descrive a parole (nessuna delle 1.096 ricerche cercava un
nome scritto nel prompt). Il dizionario delle etichette va con loro solo nei progetti con tabelle di
traduzione, come Spritzer; altrove si riduce alla ricerca letterale. L'indice momentaneo dei termini
va subito dopo, perché è la memoria della risoluzione e senza di essa la finestra rifarebbe le
stesse domande a ogni prompt. Seguono le caselle per tipo di compito con la consegna, e il raggio
d'azione. Poi il materiale: dati personali, testo tagliato, iniezioni. Per ultimi i conflitti con le
istruzioni, lo storico e il file dei vincoli, che chiede una decisione su un file nuovo nel
repository. Resta fuori quello che dipende dal significato, cioè se la soluzione chiesta è giusta o
se due richieste si contraddicono nel senso e non nelle parole: lì serve un modello, offerto come
controllo separato e su richiesta.

## Le misure sui transcript

Le misure vengono da uno script Python che legge i transcript di Claude Code del progetto
(`%USERPROFILE%\.claude\projects\<cartella>\*.jsonl` e le cartelle `subagents`), dall'11 al 21
dicembre 2026, esclusa la sessione in cui è stato scritto questo studio. Conta una richiesta per
`message.id`, attribuisce ogni risultato allo strumento che l'ha prodotto, riconosce le letture
fatte con la shell (`sed -n`, `cat`, `Get-Content`, `head`) oltre a quelle con Read, e classifica i
prompt con le espressioni regolari del lint. Dai prompt sono esclusi i testi che l'utente non ha
scritto: skill caricate, riassunti di compattazione, brief dei subagent, avvisi di sistema. I costi
relativi usano i rapporti di listino: lettura della cache 0,1 volte il prezzo dell'input, scrittura
con durata di un'ora (l'unica usata in queste sessioni) 2 volte, output 5 volte. È un utente, su un
progetto, per una decina di giorni: contano gli ordini di grandezza.

| Misura | Valore |
|---|---|
| Corpus | 56 sessioni, 3.122 richieste al modello, 73 transcript di subagent, 188 prompt scritti a mano (42 aprono una sessione) |
| Costo, in unità di prezzo | lettura della cache 59,6%, scrittura della cache 23,8%, output 16,6% |
| Testo entrato nel contesto | risultati degli strumenti 85%, skill e testi iniettati 5%, prompt 5%, testo dell'agente 4% |
| Risultati degli strumenti | letture di file 55%, ricerche 15%, build e test con cargo 1,7% |
| Letture di righe già lette e non modificate | 6% delle letture, 8% dei caratteri letti |
| Scritture della cache dovute a una ricostruzione | 16,5%: compattazioni 4,9%, pause oltre l'ora 4,8%, altre cause 6,8% |
| Turni senza file in comune con la sessione | 39 su 100; 24 partono oltre i 100.000 token (mediana 155.000) |
| Letture della cache evitabili ripartendo da zero | fino all'8%, con una parte fissa di 42.000 token per sessione nuova |
| Primi prompt di una sessione | mediana 160 caratteri; citano un file il 17%, una verifica il 12%; deittici nel 31%; materiale lungo in 3 su 42 |
| Prompt successivi | mediana 52 caratteri; domande il 23%; deittici nel 16% |
| Ricerche dell'agente di un nome scritto nel prompt | 0 su 1.096 |
| Correzioni del turno precedente e turni interrotti | 4% e 5% dei prompt |
| Richieste per prompt | mediana 5, novantesimo percentile 30 |
| Brief dei subagent (72) | citano file il 97%, un criterio di completamento il 92%, un perimetro il 63%, la forma del resoconto l'88% |
| Errori degli strumenti | 3,4% delle 3.815 chiamate: 20 di compilazione, 11 per `spritzer.exe` bloccato durante `cargo build` |
| Caratteri per token | 2,1 (quartili 1,9 e 2,3); `o200k_base` sugli stessi file 3,5–3,9 |

Il rapporto fra caratteri e token si misura dalle richieste consecutive separate da un solo
risultato di strumento di oltre 4.000 caratteri: i token nuovi della seconda richiesta
(`cache_creation_input_tokens` più `input_tokens`), tolto l'output della prima, sono il peso del
risultato. Su circa 200 coppie il rapporto è 2,1 caratteri per token, quasi uguale per il codice
Rust (2,06), il Markdown in italiano (2,17) e l'output di grep (1,9). Il conteggio di Claude Code
concorda: per `docs/ARCHITETTURA.md`, 202.622 caratteri, lo strumento Read dichiara 91.753 token,
cioè 2,2 caratteri per token. Sugli stessi file `o200k_base` dà 3,5 caratteri per token sul Markdown
e 3,9 sul Rust, quindi il fattore da applicare è circa 1,6 per la prosa italiana e 1,9 per il
codice, non l'1,3 di SmallMonk. La stima di 4 caratteri per token di `estimate_tokens` in
`src/boundary/system/usage.rs`, che pesa CLAUDE.md e la memoria nella ripartizione del contesto,
conta circa la metà dei token veri. I rapporti dipendono dal tokenizer: vanno ricalcolati quando
cambia il modello, e lo storico basta a farlo.

Queste misure cambiano l'ordine del lavoro. In testa vanno la sessione nuova per i compiti
scollegati (fino all'8% delle letture della cache) e la cache, fra pause e compattazioni (10% delle
scritture). Vengono poi le riletture (8% dei caratteri letti) e la compressione del materiale
incollato, che sul singolo prompt toglie gran parte del peso (l'87% del log nell'esempio) ma in
questo progetto riguarda 3 primi prompt su 42. Due cose che altrove verrebbero prima qui servono
poco. L'hook della [guida ai costi](https://code.claude.com/docs/en/costs) che taglia l'output dei
test agisce su un 1,7%, perché l'output di cargo è breve e l'agente lo filtra già
(`| Select-Object -Last 15`). Il controllo dei brief dei subagent troverebbe poco da dire, perché la
skill `implements-features` impone già i campi del brief, e i brief completi e quelli incompleti
portano a un numero di richieste simile (36 e 38). Le correzioni sono rare, il 4% dei prompt, quindi
il lint della chiarezza conta nel prompt che apre un compito e non deve disturbare le risposte
brevi.

## Nel codice

Tutto il lavoro sul testo è logica pura in `entity`, testabile senza finestra; `control` lo
orchestra e `boundary` legge i dati e disegna.

```text
src/entity/prompt/                       logica pura, con i test
├── segment.rs                           blocchi e provenienza (dal segmentatore di SmallMonk)
├── compress/                            ansi, drain, trace, json, grid, secret
├── resolve.rs                           menzioni → candidati; le ricerche arrivano come funzioni
├── lint.rs                              regole, intervalli nel testo, gravità secondo il contesto
├── session.rs                           insieme di lavoro, righe già lette, sovrapposizione
├── estimate.rs                          token per tipo di blocco con i rapporti misurati
└── emit.rs                              testo del «Dopo» ed elenco reversibile delle trasformazioni
src/boundary/system/session_facts.rs     lettura incrementale del transcript di destinazione
src/boundary/ui/explorer/prompt_view.rs  vista «Dopo» e striscia delle note
src/control/app/prompt_glue.rs           apertura, analisi con debounce, destinazione, invio, copia
```

Quasi tutto il resto si riusa. La console momentanea dà il documento in memoria, l'editor la sezione
«Prima», «Stacca in una finestra» la finestra a sé. Per l'invio serve una variante di `paste_text`
che scriva in un pane scelto invece che in quello con il focus e prema Invio alla fine. Gli agenti
fra cui scegliere sono quelli della colonna AGENTI, con lo stato che Spritzer già calcola. I testi
vanno in `src/entity/i18n.rs`, come il resto dell'interfaccia bilingue.

La lettura del transcript di destinazione va in un modulo nuovo e non in `usage.rs`, che ha già
1.817 righe prima dei test, oltre la soglia di 1.500 di `scripts/check-layers.ps1`. Legge in modo
incrementale per offset, come `subagents.rs`, e deve riconoscere le letture fatte con la shell: nei
transcript del progetto Read fa l'11% delle letture, le altre passano da `sed -n`, `cat`,
`Get-Content` e dagli strumenti MCP.

Per il peso non serve un vocabolario BPE. Quello di `o200k_base` pesa qualche megabyte, contro un
budget di leggerezza di ±50 KB (#105), e sbaglia comunque il conteggio di Claude di un fattore fra
1,6 e 1,9; il rapporto misurato per tipo di blocco basta a confrontare prima e dopo. La stessa
correzione va portata in `estimate_tokens` di `usage.rs`, indipendente dalla finestra.

Segmentazione e lint devono stare sotto i 10 ms a battuta, con il debounce; le ricerche nell'indice
e nel catalogo restano asincrone come oggi (`Wake::Search`, `Wake::Sql`), e i riferimenti compaiono
nel «Dopo» quando arrivano. I controlli negli hook chiedono di estendere gli eventi di
`src/boundary/cli/hook.rs`, che oggi su `PreToolUse` ascoltano solo `AskUserQuestion|ExitPlanMode`,
a `Edit|Write` per il perimetro e a `Bash` per la build, e un file di controlli per sessione in
`%LOCALAPPDATA%\spritzer\` che la finestra scrive e l'hook legge.

## Ordine di lavoro

1. La finestra con «Prima» e «Dopo», la segmentazione per provenienza, le compressioni (ANSI, Drain,
   stack trace, JSON, griglie, segreti), la stima del peso calibrata, «Invia a» con i tre controlli,
   «Copia» e la proposta all'incolla lungo.
2. La sessione e la cache: insieme di lavoro della destinazione, contesto attuale, «Invia in una
   sessione nuova», timer della cache. È la leva più forte fra quelle misurate.
3. La risoluzione (indice, catalogo, git, deittici, "l'errore", documentazione del progetto) e il
   lint con la gravità secondo il punto della sessione, compresa la verifica presa dal terminale.
4. La provenienza delle copie fatte dentro Spritzer, l'avviso sui documenti non salvati, il rischio
   sui permessi veri, il costo in percentuale del limite.
5. I file di istruzioni aperti nella finestra (peso, divergenze, riferimenti morti) e la correzione
   di `estimate_tokens`.
6. I controlli negli hook (verifica allo `Stop`, perimetro e build in `PreToolUse`) e le statistiche
   per regola dallo storico, quando ci sono abbastanza prompt passati dalla finestra per confrontare
   compiti simili.
7. Le verifiche su quello che il prompt presuppone sul progetto, nell'ordine e con le ipotesi sul
   codice di [Quello che il prompt presuppone sul
   progetto](#quello-che-il-prompt-presuppone-sul-progetto). I controlli di esistenza e posizione e
   l'indice momentaneo dei termini costano poco e possono anticipare, insieme al passo 3; il
   dizionario delle etichette solo dove il progetto ha tabelle di traduzione.

## Interventi nel dettaglio

I passi da 1 a 6 dell'ordine di lavoro, più un passo 0 con le correzioni che non dipendono dalla
finestra: dove si interviene, che cosa analizza o fa lo strumento, che beneficio porta e come si
implementa. Il passo 7 è descritto, con le ipotesi sul codice, in [Quello che il prompt presuppone
sul progetto](#quello-che-il-prompt-presuppone-sul-progetto). I numeri sono quelli di [Le misure sui
transcript](#le-misure-sui-transcript).

### 0. Correzioni indipendenti dalla finestra

- Dove: `estimate_tokens` in `src/boundary/system/usage.rs`, poi `AGENTS.md`.
- Che cosa:
  - la stima passa da 4 caratteri per token a un rapporto per tipo di testo (circa 2,1 per il
    codice, 2,2 per il Markdown);
  - in `AGENTS.md` va aggiunta la sezione sui subagenti che oggi c'è solo in `CLAUDE.md`.
- Beneficio: il pannello del consumo oggi mostra circa metà dei token veri di CLAUDE.md e della
  memoria; Codex e opencode seguirebbero le stesse regole di Claude.
- Come: una funzione pura con i rapporti in una tabella, aggiornata con i test esistenti. È lavoro
  facile.

### 1. La finestra, la segmentazione, le compressioni e l'invio

- Dove:
  - logica nuova in `src/entity/prompt/`: `segment.rs`, `compress/` (ansi, drain, trace, json,
    grid, secret), `estimate.rs`, `emit.rs`;
  - vista nuova in `src/boundary/ui/explorer/prompt_view.rs`;
  - collegamenti in `src/control/app/prompt_glue.rs`;
  - nuovo tipo di console momentanea in `src/entity/console.rs`;
  - nuova azione `Ctrl+B P` in `src/entity/keymap.rs`;
  - `paste_text` in `src/control/app/keys.rs` diventa `paste_to(pane, testo, invio)`;
  - testi in `src/entity/i18n.rs`.
- Analisi e interventi:
  - segmentazione: distingue il testo scritto da quello incollato, perché l'editor vede l'incolla
    come un'operazione a sé, poi classifica i blocchi incollati in codice, log, stack trace, JSON,
    griglia SQL, diff;
  - compressioni: colori ANSI tolti; righe di log ripetute raggruppate in `[xN] modello`; stack
    trace ridotti ai frame del progetto; JSON ridotto alla forma con qualche esempio; griglie
    ridotte a intestazione, prime righe e conteggio; segreti oscurati;
  - peso in token di ogni blocco, prima e dopo;
  - tre controlli all'invio: la destinazione è un pane agente con l'incolla multiriga attivo; sullo
    schermo non c'è un dialogo (lo riconosce già `src/entity/term/prompt.rs`); se l'agente sta
    lavorando, la finestra avvisa che il messaggio finirà in coda.
- Benefici:
  - sul log dell'esempio −87%;
  - nessun prompt finisce per sbaglio in una shell o dentro un dialogo;
  - si vede sempre che cosa è stato tolto, e ogni modifica si annulla.

  Il risparmio complessivo però è piccolo, perché il materiale lungo compare solo in 3 primi prompt
  su 42.
- Come:
  - classificazione riga per riga con espressioni regolari, portate in Rust dal segmentatore di
    SmallMonk (`segments.ts`);
  - per i log una versione semplificata di Drain: si mascherano numeri, id e percorsi e si
    raggruppano le righe uguali;
  - per gli stack trace un parser dei frame per Rust, .NET, Python e JavaScript; un frame è del
    progetto se il suo file è nell'indice del workspace;
  - tutto in funzioni pure, testate su esempi salvati come file;
  - niente vocabolario di token (costerebbe megabyte contro un budget di ±50 KB): bastano i rapporti
    misurati;
  - l'analisi deve stare sotto i 10 ms a battuta, con un piccolo ritardo prima di partire.

### 2. La sessione e la cache

È la leva più forte fra quelle misurate.

- Dove:
  - nuovo `src/boundary/system/session_facts.rs`, che legge il transcript a pezzi partendo
    dall'ultimo punto letto, come già fa `subagents.rs`;
  - logica in `src/entity/prompt/session.rs`;
  - dati dal JSON della statusLine (`src/boundary/cli/statusline.rs`).
- Analisi e interventi:
  - file della sessione: quali file e quali righe l'agente ha letto o modificato, contando anche le
    letture fatte dalla shell (`sed -n`, `cat`, `Get-Content`, `head`), perché Read copre solo
    l'11% delle letture;
  - confronto con il prompt: se il prompt non tocca nessuno di quei file e il contesto è già
    grande, propone «Invia in una sessione nuova»; Spritzer scrive `/clear` (o `/new` in Codex),
    aspetta che l'agente sia pronto e incolla il prompt;
  - cache: un timer mostra quanto manca prima che la cache di un'ora scada;
  - compattazione vicina: propone una nota di passaggio ricavata dal transcript (file toccati,
    comandi con il loro esito, commit) da mandare in una sessione nuova.
- Benefici: fino all'8% delle letture dalla cache in meno, perché 39 turni su 100 non hanno file in
  comune con la sessione; le pause oltre l'ora causano il 4,8% delle scritture in cache, e il timer
  le rende visibili.
- Come: un lettore del JSONL che segue gli strumenti per nome e per parametri; il confronto fra i
  file citati nel prompt e quelli della sessione è una funzione pura. La finestra lo propone
  soltanto, non decide da sola, perché nessun file in comune non prova che il compito sia davvero
  scollegato.

### 3. La risoluzione dei riferimenti e il controllo del prompt

- Dove:
  - `src/entity/prompt/resolve.rs` e `lint.rs`;
  - ricerche con `IndexRegistry::symbols` e `search` in `src/boundary/system/index/mod.rs`, poi
    nel catalogo SQL e in `src/boundary/system/git.rs`;
  - il testo dei terminali da `Pane::screen_rows`;
  - le marcature OSC 133 da aggiungere in `src/entity/term/osc.rs`.
- Analisi e interventi:
  - nomi: file, simboli e tabelle citati nel prompt diventano `file:riga`; i refusi negli
    identificatori si confrontano con il nome più vicino nell'indice;
  - descrizioni: una frase come "il pannello del consumo" porta al file giusto grazie alla
    documentazione del progetto (in questo repository la knowledge base e ARCHITETTURA.md) e allo
    storico;
  - parole che rimandano ad altro: "questo file" diventa il documento attivo, "l'errore" l'ultimo
    errore nel pane;
  - regole di [Controllare il prompt](TECNICHE-PROMPT.md#controllare-il-prompt), con una gravità
    che dipende dal punto della sessione: le parole che rimandano ad altro contano soprattutto nel
    primo prompt (31% contro 16% nei successivi);
  - verifica: se il prompt non dice come controllare il lavoro, la finestra propone l'ultimo
    comando fallito nel terminale.
- Benefici: nessuna delle 1.096 ricerche dell'agente cercava un nome scritto nel prompt; l'agente
  cerca quello che il prompt descrive a parole, ed è lì che la risoluzione evita ricerche. La
  verifica oggi compare solo nel 12% dei primi prompt.
- Come:
  - le menzioni si estraggono con espressioni regolari (testo tra backtick, percorsi, nomi in
    snake_case o CamelCase) e si cercano in modo asincrono: i risultati arrivano con `Wake::Search`
    e `Wake::Sql`;
  - per i refusi si riusa `src/entity/index/fuzzy.rs`;
  - per OSC 133 si estende lo scanner di `osc.rs` e si aggiunge alle shell avviate da Spritzer un
    piccolo script che manda le marcature attorno al prompt; senza marcature, il comando si
    riconosce dalla riga `PS C:\…>`.

### 4. Provenienza delle copie, file non salvati, rischio e costo

- Dove:
  - un piccolo registro in `control` che annota origine e impronta del testo a ogni copia fatta in
    Spritzer (terminale, editor, griglia SQL, risposta `.http`, browser);
  - lo stato dei documenti modificati nell'editor;
  - `cli_writes` e la sola lettura nelle connessioni SQL;
  - il branch da `git.rs`;
  - `rate_limits` dalla statusLine.
- Analisi e interventi:
  - blocchi incollati: se l'impronta coincide, il tipo del blocco è certo, senza indovinarlo dalle
    righe;
  - file non salvati: se il prompt parla di un file con modifiche non salvate, la finestra propone
    «Salva e invia»;
  - rischio: un `DELETE` o un push pesano secondo i permessi veri;
  - costo: si mostra in percentuale del limite di 5 ore oppure in dollari, secondo l'account.
- Benefici: l'agente non lavora su una versione vecchia del file, gli avvisi sul rischio scattano
  solo quando il rischio c'è, e il costo è espresso in un'unità che ha senso per chi usa l'app.
- Come: un hash del testo copiato, tenuto in memoria con un limite di voci, e controlli fatti alla
  preparazione del «Dopo».

### 5. I file di istruzioni nella finestra

- Dove: un nuovo `src/entity/prompt/instructions.rs`, che legge CLAUDE.md, AGENTS.md, le skill e la
  memoria.
- Analisi e interventi:
  - peso di ogni file;
  - copie che divergono: CLAUDE.md contro AGENTS.md, `.agents/skills` contro `.claude/skills`,
    confrontate per impronta e poi con un diff;
  - riferimenti morti: percorsi e nomi fra backtick che non esistono nell'indice;
  - rimandi troppo larghi: un rimando a un intero file grande, come ARCHITETTURA.md (circa 92.000
    token), si può stringere a una sezione.
- Benefici: meno contesto caricato a ogni sessione, gli agenti seguono le stesse regole e i
  documenti restano allineati al codice.
- Come: funzioni pure che lavorano su testo e indice; i risultati compaiono come note quando si apre
  il file nella finestra.

### 6. Controlli negli hook e statistiche dallo storico

- Dove:
  - `EVENTS` in `src/boundary/cli/hook.rs`, che oggi su `PreToolUse` ascolta solo
    `AskUserQuestion|ExitPlanMode`: va esteso a `Edit|Write` e a `Bash`;
  - un file di controlli per sessione in `%LOCALAPPDATA%\spritzer\`;
  - una funzione `is_file_locked` da aggiungere in `platform::os`;
  - uno strumento nuovo `terminal_tail` nel server MCP (`src/boundary/cli/mcp.rs`).
- Analisi e interventi:
  - verifica dichiarata: la finestra la registra; quando l'agente si ferma, l'hook `Stop` controlla
    nel transcript che il comando sia passato dopo l'ultima modifica e, se no, risponde
    `decision: "block"` con il motivo e l'agente continua;
  - perimetro dichiarato: l'hook rifiuta le modifiche fuori dai file indicati;
  - build bloccata: prima di `cargo build` l'hook avvisa se lo `spritzer.exe` da sovrascrivere è
    aperto;
  - prompt scritti direttamente nel pane: l'hook `UserPromptSubmit` aggiunge un rimando breve a che
    cosa è successo nei terminali dall'ultimo turno;
  - statistiche dallo storico: quali regole servono davvero, misurate su compiti simili.
- Benefici:
  - la verifica diventa un vincolo vero e non dipende dalla memoria del modello;
  - le 11 build fallite per l'eseguibile bloccato vengono intercettate prima;
  - anche i 146 prompt su 188 scritti direttamente nel pane ricevono un aiuto.
- Come:
  - l'hook oggi esce sempre con 0 e non scrive niente su stdout: deve imparare a scrivere il JSON di
    risposta, restando sotto il timeout di 10 s;
  - `stop_hook_active` e il limite di otto continuazioni evitano i giri a vuoto.

### Regole comuni

La logica pura sta in `entity` con i test, la lettura dei dati in `boundary` e i collegamenti in
`control`. `scripts/check-layers.ps1` deve passare e i moduli nuovi restano sotto le 1.500 righe,
per questo il lettore dei transcript non va in `usage.rs`; tutti i testi sono in due lingue. I
passi 0 e 5 e le compressioni del passo 1 sono adatti al subagente Sonnet; la finestra del passo 1
e i passi 2, 3 e 6 toccano più parti dell'app e vanno a Opus.
