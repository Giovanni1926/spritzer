# Prompt chiari con meno token

Questo documento raccoglie le tecniche che rendono più chiaro e meno costoso un prompt per un
agente di programmazione come Claude Code: prima quelle che applichi tu mentre scrivi, poi quelle
che un programma può applicare da solo, con regole deterministiche e senza IA. Parte da
[IDEE-PROMPT-E-MODELLI.md](IDEE-PROMPT-E-MODELLI.md), ne tiene solo ciò che migliora la chiarezza
o il costo e aggiunge poche tecniche prese dalle guide di Anthropic sul
[prompting](https://platform.claude.com/docs/en/build-with-claude/prompt-engineering/claude-prompting-best-practices),
sulle [buone pratiche di Claude Code](https://code.claude.com/docs/en/best-practices) e sui
[costi](https://code.claude.com/docs/en/costs). L'ultima sezione elenca quello che è stato tolto,
con il motivo.

## Dove si spendono i token

In una sessione di Claude Code ogni richiesta al modello rimanda tutta la conversazione: prompt di
sistema, definizioni degli strumenti, CLAUDE.md, ogni messaggio precedente e ogni risultato di un
comando. Un tuo prompt ne genera molte, una per ogni passo in cui l'agente usa uno strumento. La
cache non evita il rinvio, lo fa costare meno: rileggere dalla cache costa tra il 2,5% e il 10%
del prezzo pieno a seconda del modello, scriverci costa da 1,25 a 2 volte a seconda della durata.
Ne seguono tre conseguenze che decidono quasi tutto il resto.

Un giro di correzione costa più di qualunque parola tu possa togliere, perché rilegge l'intero
contesto e produce nuovo output, che su tutti i modelli attuali costa cinque volte l'input. La
chiarezza è quindi la prima forma di risparmio.

Quello che incolli resta nel contesto fino al prossimo `/clear` e viene riletto a ogni richiesta.
Dopo quaranta richieste un blocco incollato è costato da due a sei volte quanto costava inviarlo
una volta sola, e per tutto quel tempo ha occupato l'attenzione del modello.

Accorciare la tua prosa, invece, sposta poco: togliere le formule di cortesia da un prompt di due
frasi fa risparmiare una ventina di token, mentre ogni richiesta di una sessione avviata ne
rilegge decine di migliaia (`/context` mostra quanti).

La misura giusta è il costo per compito finito, cioè token e turni fino a "fatto", non i token del
singolo prompt. È anche il criterio con cui sono state scelte le tecniche che seguono.

## Scrivere il prompt

Claude legge il codice in fretta e bene, ma non può leggere quello che sai solo tu: che cosa hai
visto, che cosa vuoi ottenere, quando il lavoro è finito, che cosa non va toccato. Un buon prompt
contiene soprattutto questo, e poco altro. La prova che suggerisce Anthropic è mostrarlo a un
collega che non conosce il compito: se lui avesse dei dubbi, li avrebbe anche il modello.

### Cosa scrivere

Nomina il file, la funzione e il sintomo, e di' che cosa significa "fatto". Al posto di "sistema il
parser della config" scrivi: "in `src/config.rs`, `parseConfig` ignora le chiavi con valore vuoto;
aggiungi in `tests/config.rs` un test che lo riproduce, poi correggi finché `cargo test` passa". I
verbi vaghi come "sistema", "migliora" e "dai un'occhiata" costringono l'agente a esplorare il
repository per capire che cosa intendi, e l'esplorazione si paga in letture e turni. Di' anche se
vuoi che agisca o che proponga: "puoi suggerire delle modifiche?" viene preso alla lettera, e
ricevi suggerimenti invece delle modifiche.

La verifica è spesso l'informazione che rende di più. Se l'agente ha qualcosa che risponde "passa"
o "non passa" (un test, l'exit code di una build, un linter, un output atteso), chiude da solo il
ciclo di modifica, controllo e correzione; senza, si ferma quando il lavoro sembra finito e il
controllo resta a te, con un giro in più. "Ricontrolla il lavoro" non è una verifica: nomina il
comando.

Il perimetro serve quando c'è qualcosa da non toccare ("solo `src/structure.ts`, l'interfaccia
`Structure` non cambia"). Per le operazioni che non si annullano, come `DROP`, `DELETE`, migrazioni
o deploy in produzione, scrivi vincoli precisi: lì un'interpretazione sbagliata costa più di
qualunque token.

Quando un vincolo non si capisce da solo, aggiungi il perché in mezza frase. Il modello generalizza
dalla ragione e applica la regola anche ai casi che non hai previsto: l'esempio di Anthropic è
"niente puntini di sospensione, perché il testo verrà letto da una sintesi vocale".

Chiedi la forma della risposta: "rispondi con il diff", "un elenco `file:riga` con una riga di
motivo", "una tabella con colonne X e Y". È il modo più diretto di accorciare l'output, che è la
parte più cara, e funziona meglio di un limite di parole, che dice quanto ma non che cosa. Anche lo
stile del prompt passa nella risposta: un prompt fatto di elenchi puntati tende a ricevere elenchi
puntati.

Se non sai ancora che cosa vuoi, chiedi a Claude di intervistarti finché non può scrivere una
specifica in un file, poi apri una sessione nuova che parte da quel file: il lavoro comincia con un
contesto pulito e una definizione scritta di "fatto".

### Come scriverlo

Sostituisci pronomi e deittici con riferimenti concreti. "Sistemalo", "quello di prima" e
"l'errore" obbligano a indovinare; `src/config.rs:120`, il testo esatto dell'errore o l'hash di un
commit no. Scrivi giusti i nomi: un identificatore sbagliato (`fecth_user` invece di `fetch_user`)
manda l'agente a cercare qualcosa che non esiste.

Scrivi in forma positiva e a volume normale. "Scrivi in prosa" funziona meglio di "non usare
elenchi". MAIUSCOLE, IMPORTANTE e DEVI ASSOLUTAMENTE servivano ai modelli di qualche generazione
fa; quelli attuali seguono una riga scritta in modo piano e, con l'enfasi, applicano la regola
anche dove non c'entra. Una regola che non deve avere eccezioni va in un hook o in una regola di
permesso, non in maiuscolo. All'opposto, "se possibile", "prova a" e "magari" attaccati a un
requisito vengono letti alla lettera, come il permesso di fare di meno: se è un requisito,
toglili.

Più richieste collegate vanno in un elenco numerato, una per riga, così nessuna si perde per
strada. Spezzarle in più prompt aggiunge turni, e ogni turno rilegge tutto; le richieste scollegate
tra loro vanno invece in sessioni diverse, con `/clear` in mezzo.

"Pensa passo passo", "pensa bene" e "sii accurato" sono testo come un altro: la profondità del
ragionamento la decide l'impostazione di effort (`/effort`, oppure `ultrathink` per un singolo
prompt). Gli esempi servono quando il formato è difficile da descrivere a parole. In quel caso
mettine da tre a cinque, diversi tra loro e racchiusi in `<example>`: da un esempio solo il modello
copia anche quello che non volevi.

### Il materiale incollato

Dai la cosa invece di descriverla, perché il messaggio d'errore esatto vale più di "non funziona";
ma dai solo la parte che serve. Un log di 300 righe o un JSON di 500 elementi vanno ridotti prima
di incollarli, con le tecniche di [Comprimere per tipo](#comprimere-per-tipo).

Se il codice è già nel workspace, scrivi il percorso con le righe (`src/foo.rs:120-180`) invece di
incollarlo. Se l'agente deve modificarlo lo leggerà comunque, perché Claude Code non permette di
modificare un file che non ha letto, e la copia incollata si paga due volte. Incolla solo ciò che
l'agente non può aprire: un altro repository, una versione vecchia, l'output di un'altra macchina.

`@percorso` include subito tutto il file nel messaggio, mentre il percorso scritto in chiaro lascia
all'agente la scelta di aprirlo. La regola pratica è allegare ciò che serve di sicuro e lasciar
recuperare ciò che forse serve: `@` per i file piccoli e certamente necessari, il percorso semplice
per gli altri.

Racchiudi il materiale in tag (`<log>`, `<codice>`) o in un blocco di codice, così un log non viene
scambiato per un'istruzione. Se è lungo, mettilo in cima e la domanda in fondo: nei test di
Anthropic la qualità delle risposte migliora fino al 30%, soprattutto con più documenti.

Non incollare quello che l'agente ha già letto in questa sessione e non è cambiato; se è cambiato,
basta il diff. Non ripetere nemmeno le regole che stanno già in CLAUDE.md: il modello le ha già
davanti.

### Modelli per tipo di compito

Un modulo fisso è il modo più semplice di non dimenticare niente: ogni campo è una domanda a cui
rispondere prima di inviare.

| Compito | Campi |
|---|---|
| Bug | atteso / osservato / passi per riprodurlo / errore esatto / file sospetti / comando che verifica la correzione |
| Feature | obiettivo / perimetro / criteri di accettazione / che cosa resta fuori |
| Refactor | che cosa cambia / che cosa resta identico / come verifico che nulla si rompa |
| Review | diff / su che cosa concentrarsi / che cosa ignorare |
| SQL | tabelle, con le sole colonne che servono / risultato voluto / dialetto / sola lettura sì o no |
| Spiegazione | che cosa / per chi / quanto lunga |
| Brief per un subagente | obiettivo / quando è fatto / che cosa è già escluso / file da leggere / che cosa non toccare / forma del resoconto |

Il brief per un subagente merita più cura degli altri, perché il subagente non vede la tua
conversazione: sa soltanto quello che c'è scritto.

### Il contesto che si carica da solo

CLAUDE.md entra in ogni sessione e fa parte di ogni richiesta, quindi ogni sua riga si paga sempre,
anche quando non c'entra. Tieni solo quello che Claude non può ricavare dal codice: i comandi di
test e di build, i punti in cui il codice inganna, le decisioni prese fuori dal repository, le cose
che hai già dovuto correggere due volte. Le guide di Claude Code indicano di stare sotto le 200
righe per file, perché oltre l'aderenza cala.

Gli import `@percorso` dentro CLAUDE.md aiutano a ordinare ma non fanno risparmiare, perché i file
importati si caricano insieme. Fanno risparmiare le regole in `.claude/rules/` con un filtro
`paths:` e i CLAUDE.md nelle sottocartelle, che si caricano solo quando l'agente lavora sui file
corrispondenti, e le skill, di cui all'avvio entrano solo nome e descrizione. Una regola senza
eccezioni va in un hook o in una regola di permesso, che non occupano il contesto e valgono sempre.
Il testo che ripeti in molti prompt va in un comando slash o in una skill: in CLAUDE.md lo
pagherebbero anche le sessioni che non lo usano.

Tra compiti scollegati usa `/clear`: il contesto vecchio si paga a ogni messaggio e peggiora le
risposte. Se hai corretto la stessa cosa due volte e non va ancora, una terza correzione si
aggiunge a una conversazione che contiene già due tentativi falliti; conviene `/clear` e un prompt
nuovo che includa quello che hai imparato. Una nota di passaggio (obiettivo, fatto, da fare, file
toccati, decisioni) permette di ripartire senza trascinarsi dietro la storia.

Non cambiare modello a metà sessione: la cache è legata al modello, quindi dopo il cambio il primo
messaggio rilegge tutto come se fosse nuovo. Lo stesso succede dopo una pausa più lunga della
durata della cache, circa un'ora con un abbonamento e cinque minuti con una chiave API. I cambi
conviene farli subito dopo un `/clear`.

## Tecniche statiche, senza IA

Tutto ciò che è deterministico (filtrare, contare, normalizzare, riconoscere) conviene farlo in
codice prima che il testo arrivi al modello: costa zero token e dà sempre lo stesso risultato. Le
stesse regole servono in due punti, sul prompt prima dell'invio e sull'output dei comandi che
l'agente esegue, tramite gli hook di Claude Code; la guida ai costi mostra un hook che riduce
l'output dei test alle ultime 100 righe. Regge anche il modello mentale del file originale:
trattare il prompt come un compilatore tratta il sorgente, in fasi separate e testabili, che sono le
sezioni qui sotto.

### Misurare

Contatore di token e heatmap per blocchi, già in SmallMonk, mostrano dove sta il peso: senza, si
comprime alla cieca. Va tenuto presente che `o200k_base` e i tokenizer simili sottostimano i token
di Claude, secondo Anthropic del 15–20% sul testo comune e di più sul codice e sulle lingue diverse
dall'inglese. Un solo fattore per modello, come quello di SmallMonk (1,0 o 1,3), quindi non basta:
lo scarto cambia con il tipo di blocco e con la lingua, e il rapporto va calibrato per entrambi,
con una regressione sui `usage.input_tokens` reali dei transcript. Il conteggio esatto lo dà l'endpoint `count_tokens` dell'API, gratuito con
un limite di richieste al minuto, ma richiede rete e credenziali.

L'inventario di ciò che il modello legge a ogni turno esiste già in Claude Code: `/context` mostra
lo spazio occupato per categoria, `/usage` la quota di skill, subagenti e server MCP, con consigli
come "Trim CLAUDE.md · 49k tokens per request". Non serve ricostruirlo.

### Segmentare

Prima di comprimere bisogna sapere che cosa si ha davanti. Euristiche per riga (rapporto tra
simboli e lettere, indentazione, regex per timestamp, `at …`, `error[E…]`, `ORA-\d{5}`, `{` o `[`
iniziali, parole chiave SQL) classificano le righe, e le righe consecutive dello stesso tipo
formano un blocco. Due regole valgono per tutte le compressioni che seguono: la prosa dell'utente
non si tocca mai, e ogni riduzione è reversibile, con un manifesto e "mostra originale" per blocco,
proposta all'utente e non imposta.

### Comprimere per tipo

Le misure sono fatte su campioni sintetici e contate con `o200k_base`, quindi contano le
proporzioni più dei valori assoluti.

| Materiale | Tecnica | Token prima → dopo | Attenzione |
|---|---|---|---|
| Log ripetitivo, 300 righe | Template alla Drain: maschera i campi variabili (IP, numeri, id), unisce le righe con lo stesso template in `[x214] Connection to <IP>:<N> refused`, tiene intere le righe rare | 14.880 → 159 (−99%) | Le righe rare sono spesso la causa: non vanno mai riassunte |
| Testo copiato dal terminale | Toglie sequenze ANSI, `\r`, spazi a fine riga e ripetuti fuori dal codice; i timestamp se il problema non riguarda i tempi | Sullo stesso log: −14% solo ANSI, −44% anche senza timestamp | Senza perdita, tranne i timestamp |
| Stack trace | Messaggio, frame del workspace e ultimo frame; il resto diventa "… 31 frame di librerie" | 770 → 95 (−88%) | |
| JSON grande | Schema dedotto, primi 3 elementi, "…+497 elementi della stessa forma" | 43.798 → 346 (−99%) | Se servono i valori, solo minificare: −37%, senza perdita |
| Griglia di risultati SQL | Prime 5 righe e statistiche per colonna (null, valori distinti, minimo e massimo) | 7.024 → 259 (−96%) | |
| Hash, UUID, JWT, base64 | Segnaposto coerenti (`<UUID_1>`), con una mappa locale per rimettere i valori nella risposta | 1.632 → 46 (−97%); un UUID da solo 26 → 5 | Stesso valore, stesso segnaposto, così le correlazioni restano. Oscura anche i segreti |
| Codice che esiste nel workspace | Winnowing o rolling hash, tolleranti a piccole differenze, trovano il file → `file:riga-riga` | 1.044 → 10 (−99%) | Se l'agente deve modificarlo lo leggerà comunque |
| File già letto nella sessione | Hash e mtime confrontati con le letture del transcript → tolto, oppure solo il diff | | Vale solo se hash e mtime coincidono |
| Schema di database | Solo le colonne delle tabelle citate nel prompt, prese dal catalogo | | |
| Frasi ripetute | Duplicati esatti o quasi (shingle e similarità di Jaccard) | | |

### Risolvere i riferimenti

Un riferimento risolto risparmia all'agente una ricerca. Percorsi e nomi di file si confrontano
con l'albero del workspace, con trigrammi o distanza di Levenshtein per suggerire il più vicino
quando non esistono. Gli identificatori si cercano in un indice dei simboli costruito con regex su
`fn`, `struct`, `enum`, `impl` o con tree-sitter, che dà `file:riga` della definizione e scopre i
refusi; tabelle e colonne nel catalogo SQL; hash, branch e "l'ultimo commit" in git. I deittici si
risolvono con lo stato dell'editor e dei terminali: "questo file" è il file attivo, "la selezione"
la selezione corrente, "l'errore" l'ultimo blocco d'errore nello scrollback del pane di
destinazione, "come prima" l'ultimo prompt della sessione. Se un riferimento è ambiguo si chiede,
non si indovina. Dentro Claude Code, un plugin di code intelligence dà già all'agente lo stesso
"vai alla definizione".

Quando il tool propone del contesto da allegare, l'ordine di valore del file originale regge: prima
ciò che il prompt nomina, poi ciò che l'errore cita, poi i file modificati di recente (git,
fswatch), poi lo stesso modulo. Si allega il primo gruppo e gli altri restano puntatori.

### Controllare il prompt

Le regole del lint si basano su elenchi di parole, regex o assenze, e ognuna corrisponde a una
tecnica della prima parte.

| Regola | Come si rileva |
|---|---|
| Verifica assente | Compito di codice senza un comando, un test o un risultato atteso |
| Forma della risposta assente | Nessuna indicazione su che cosa restituire: diff, elenco, tabella, solo codice |
| Operazione rischiosa senza vincoli | `DROP`, `DELETE`, `rm -rf`, "migrazione", "produzione" senza un perimetro vicino |
| Verbi vaghi | "sistema", "migliora", "dai un'occhiata", "ottimizza" senza un file o un simbolo nella stessa frase |
| Riferimenti non risolti | Pronomi e deittici senza antecedente; percorsi e simboli che non esistono |
| Enfasi | MAIUSCOLE e parole d'allarme (IMPORTANTE, DEVI, MAI, SEMPRE, `!!`) ogni 100 parole |
| Requisiti attenuati | "se possibile", "prova a", "magari" accanto a un imperativo |
| Negazioni | "non usare", "evita", "mai": proporre la forma positiva |
| Richieste sparse nella prosa | Più imperativi indipendenti nello stesso paragrafo (SmallMonk li conta già): proporre un elenco numerato |
| Materiale non delimitato | Blocco incollato lungo senza tag o fence; domanda prima di un blocco lungo |
| Contraddizioni e ripetizioni | "sempre X" e "mai X" sullo stesso termine, anche contro CLAUDE.md; regole già presenti in CLAUDE.md |
| Formule a vuoto | "pensa passo passo", "sii accurato", "ricontrolla" senza un controllo preciso |

Applicate a CLAUDE.md e alla memoria, le stesse regole si completano con il conteggio dei token per
file (avviso oltre le 200 righe, import `@` compresi), i duplicati tra livelli (utente, progetto,
regole), i riferimenti a file e comandi che non esistono più e tre spostamenti da proporre: le
sezioni che riguardano una sola cartella in una regola con `paths:`, le procedure in una skill, le
regole senza eccezioni in un hook. Allo stesso modo si compila la nota di passaggio prima di un
`/clear`, da `git diff` e da FEATURES.md.

### Imparare dallo storico

I transcript `.jsonl` permettono di misurare il risultato invece di indovinarlo, con sola
statistica. Si collegano le caratteristiche di ogni prompt (regole violate, contesto allegato,
lunghezza) ai turni, ai token e alle correzioni fino al "fatto"; le correzioni si riconoscono dai
messaggi successivi ("no", "sbagliato", "ancora", "non funziona") e dalle interruzioni. È l'unico
modo di sapere quali regole del lint contano davvero e quali si possono spegnere.

Dagli stessi dati escono il contesto mancante (l'agente ha usato Grep o Glob e poi letto un file
che si poteva indicare), il contesto sprecato (file allegati mai usati né citati), il testo
ricorrente da spostare in un comando slash e un dizionario di alias tra le parole dei prompt e i
file letti subito dopo (per co-occorrenza o PMI), che migliora la risoluzione dei riferimenti. Per
confrontare due versioni dello stesso modello di prompt bastano asserzioni deterministiche:
compila, i test passano, `git diff` non tocca file fuori perimetro, i turni restano sotto una
soglia.

## Cosa è stato tolto dal file originale

"Non serve" indica le idee che non migliorano né la chiarezza né il costo; "fuori tema" quelle
valide, ma che non riguardano il prompt.

| Idea (sezione) | Esito | Motivo |
|---|---|---|
| Indice Gulpease e parole per frase (Parte 1 §1) | Non serve | Misurano la leggibilità per una persona. Al modello le frasi lunghe non pesano; pesa l'ambiguità, che queste misure non vedono |
| Togliere le formule di cortesia per risparmiare token (Parte 1 §2) | Non serve | Una ventina di token contro decine di migliaia riletti a ogni richiesta. "Se possibile" va tolto per un altro motivo: rende facoltativo un requisito |
| Togliere commenti e indentazione dal codice incollato (Parte 1 §2) | Non serve | Fa risparmiare il 6%; i commenti portano l'intento e in Python o YAML l'indentazione è sintassi. Meglio il riferimento al file |
| "Comprimi a N token" con TextRank o TF-IDF (Parte 1 §2) | Non serve | Taglia la prosa dell'utente, che deve restare intatta, e la centralità di una frase non dice se serve alla domanda |
| Prompt golf, densità informativa (Parte 1 §8) | Non serve | "Concetti utili per token" non si misura senza IA, e premia la compressione a scapito della chiarezza |
| Punteggio di qualità 0–100 (§3.4) | Non serve | Un numero ricavato da regole non tarate è arbitrario; il dato vero è il costo per compito, dallo storico |
| Rubber duck, sottolineature, checklist, pre-volo, vista "cosa riceve il modello", diff prima/dopo, "I tuoi prompt peggiori", catalogo `P001…` (Parte 1 §6 e §8, §3.1, §3.4) | Fuori tema | Interfaccia del tool: utile al prodotto, non è una tecnica di prompt. Le regole sono nel lint |
| Parte 2, scelta del modello in base al terminale | Fuori tema | Cambia il prezzo per token, non il prompt. Ne resta solo "non cambiare modello a metà sessione" |
| Architettura, "Da dove partire", ordini di implementazione | Fuori tema | Organizzazione del lavoro |
| Inventario del contesto; "gli MCP pesano 8k token a ogni turno" (§3.2) | Già in Claude Code | `/context` e `/usage` lo mostrano; le definizioni MCP sono differite per default e a ogni turno entrano solo i nomi degli strumenti e le istruzioni dei server |
| Testo ricorrente spostato in CLAUDE.md (Parte 1 §6) | Corretto | CLAUDE.md si paga a ogni richiesta di ogni sessione; un comando slash o una skill si carica solo quando serve |
| Un compito per prompt, spezzare oltre tre richieste (§3.1) | Corretto | Ogni prompt in più è un turno che rilegge tutto: le richieste collegate vanno numerate, quelle scollegate in sessioni diverse |
| CLAUDE.md breve con rimandi (§3.2) | Precisato | Gli import `@` non fanno risparmiare: servono un percorso citato in chiaro, una regola con `paths:` o una skill |
| Parte fissa in cima ai prompt consecutivi; elementi volatili nei file sempre caricati (Parte 1 §6, §3.2) | Solo per l'API | In una sessione la cache copre già tutta la conversazione precedente, e CLAUDE.md si legge all'avvio. Conta per chiamate API ripetute con la stessa istruzione e dati diversi |
| Zaino del contesto con budget dallo statusline (§4.5) | Ridotto | Con finestre da un milione di token il budget raramente è il vincolo. Restano l'ordine di valore e la regola "sicuro o forse" |
| Oscurare segreti e PII (Parte 1 §5) | Ridotto | È sicurezza, non qualità del prompt; resta come sostituzione delle stringhe ad alta entropia, che fa anche risparmiare |
| Variabili `{{…}}`, libreria `.prompt.md`, server MCP di Spritzer (Parte 1 §4, §3.3, §4.6) | Ridotto | Sono meccanismi. Restano le tecniche che li motivano (allegare il dato esatto, far recuperare ciò che forse serve), e comandi slash e skill fanno già da libreria versionata nel repository |
