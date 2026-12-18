# Idee: ottimizzazione dei prompt e scelta del modello (senza IA)

Raccolta di idee da valutare, non ancora feature. Quando una diventa lavoro concreto
va aggiunta a [features/FEATURES.md](../../features/FEATURES.md).

Il punto di forza di Spritzer: conosce già workspace, terminali, git, schemi SQL e
consumo degli agenti, quindi può ottimizzare in modo deterministico con dati che un
tool generico non ha.

---

## Parte 1 — Ottimizzazione dei prompt

### 1. Misurare (la base di tutto)
- **Contatore di token live** con tokenizer BPE offline, costo stimato per modello e
  barra di riempimento della finestra di contesto.
- **Heatmap dei token**: colora il prompt in base a quanto costa ogni parte (si vede
  subito che il log incollato vale l'80% e la domanda il 2%).
- **Indice Gulpease** (leggibilità tarata sull'italiano), lunghezza media delle frasi,
  numero di richieste diverse in un solo prompt.

### 2. Comprimere senza perdere significato
- **Codice → riferimento**: se il codice incollato esiste già nel workspace (hashing a
  finestre / winnowing), sostituirlo con `src/foo.rs:120-180`. È il risparmio più grande.
- **Log e stack trace**: unire le righe ripetute (`[x47] Connection refused`), tenere solo
  i frame del proprio codice, togliere timestamp e sequenze ANSI.
- **Minificare** JSON, XML e SQL incollati; togliere commenti e indentazione superflua.
- **Togliere le formule di cortesia** ("potresti gentilmente", "se possibile",
  "grazie mille"), gli spazi doppi e le frasi duplicate.
- **Budget di token**: cursore "comprimi a N token" che taglia le frasi meno importanti
  con TextRank o TF-IDF (riassunto estrattivo classico, senza IA).

### 3. Lint del prompt (come clippy, ma per i prompt)
- **Verbi vaghi** ("sistema", "migliora", "dai un'occhiata", "un po'") → chiedere
  *cosa*, *dove* e *come verifico*.
- **Mancano** formato di output, criteri di accettazione o perimetro ("solo questo file?").
- **Istruzioni in contraddizione**: "sempre X" e "mai X" sullo stesso termine, anche tra
  prompt e CLAUDE.md.
- **Troppi IMPORTANTE / MAIUSCOLE**: se tutto è urgente, niente lo è.
- **Negazioni** ("non usare X") → suggerire la forma positiva ("usa Y").
- **Pronomi ambigui** ("sistemalo", "quello di prima") senza riferimento chiaro.
- **Percorsi e simboli inesistenti**: il prompt cita `utils.rs` o `parseConfig` che nel
  workspace non esistono → avviso con le alternative più simili (fuzzy match).

### 4. Arricchire con il contesto (il vero valore aggiunto di Spritzer)
- **Variabili da inserire**: `{{selezione}}`, `{{file}}`, `{{diff}}`,
  `{{ultimo_errore_terminale}}`, `{{schema:TABELLA}}`, `{{errore_sql}}`.
- Se il prompt nomina una tabella, **allegare solo le sue colonne** dal catalogo SQL,
  non l'intero schema.
- Se il prompt nomina un identificatore, **proporre i file** dove è definito.
- **Template strutturato** con un tasto: Obiettivo / Contesto / Vincoli / Output /
  Verifica, oppure il contenuto incollato racchiuso in tag `<log>`, `<codice>`.

### 5. Sicurezza
- **Oscurare segreti e PII**: chiavi API, stringhe di connessione (utile per Oracle),
  password, email, IP, nomi host. Sostituirli con segnaposto e tenere una mappa locale
  per rimetterli nella risposta.

### 6. Imparare dallo storico (statistica, non IA)
- Usare il **consumo degli agenti** per collegare le caratteristiche dei prompt
  (lunghezza, lint violati, contesto allegato) a turni, token e correzioni. Le
  correzioni si riconoscono da messaggi successivi come "no", "sbagliato", "ancora",
  "non funziona".
- **"I tuoi prompt peggiori"**: quelli che hanno causato più giri di correzione.
- **Testo ricorrente**: la stessa frase in 10 prompt → suggerire di spostarla in
  CLAUDE.md o in uno snippet / comando slash.
- **Prompt caching**: individuare il prefisso stabile tra prompt consecutivi e
  suggerire di mettere la parte fissa in cima.

### 7. Igiene di CLAUDE.md e della memoria
- Regole duplicate o contraddittorie, file e funzioni citati che non esistono più,
  lunghezza totale in token caricata in ogni sessione.

### 8. Idee più fantasiose
- **Prompt golf**: punteggio di "densità informativa" (concetti utili per token).
- **Diff prima/dopo** dell'ottimizzazione, riusando `src/boundary/ui/explorer/diff.rs`.
- **Correttore ortografico solo sugli identificatori**: `fecth_user` contro il
  `fetch_user` del codice (un refuso lì manda fuori strada l'agente).
- **Modalità "rubber duck"**: prima dell'invio, 3 domande deterministiche scelte in base
  ai lint che il prompt non rispetta.

### Da dove partire
1. Heatmap e contatore dei token
2. Codice incollato → riferimento al file, più compressione dei log
3. Lint di base (vaghezza, output mancante, percorsi inesistenti)

Sono pura logica testabile: starebbero in `src/entity/` (es. `prompt_lint.rs`,
`prompt_compress.rs`), con un solo pannello in `src/boundary/ui`.

---

## Parte 2 — Scelta del modello in base al terminale

Il terminale dice *dove* si lavora, non *cosa* si chiede: va bene come impostazione di
partenza, poi servono regole che la correggano.

### Livello 1 — Profilo del terminale (base)
Ogni terminale ha un ruolo e un modello predefinito, scelto alla creazione:
- `esplorazione / domande sul codice` → Haiku o Sonnet
- `implementazione` → Sonnet
- `architettura / refactor trasversale / debug difficile` → Opus
- `SQL` → Sonnet, con lo schema già allegato

Il profilo si può legare a cartella o worktree (es. un worktree per un subagente parte
con Sonnet, come da regola in CLAUDE.md).

### Livello 2 — Regole sul prompt (modificano il profilo, senza IA)
- **Si sale di modello** con parole come "architettura", "perché non funziona",
  "progetta"; con molti file o moduli citati; dopo molti tentativi falliti di fila nello
  stesso terminale; con un diff allegato molto grande.
- **Si scende di modello** per rinomine, formattazione, "spiegami questo errore",
  domande brevi senza file allegati.
- Lo stesso analizzatore dei lint (Parte 1, §3) produce sia i suggerimenti sia la scelta
  del modello.

### Livello 3 — Budget e limiti
- Tetto di spesa giornaliero per terminale o per progetto; vicino al tetto si scende di
  modello automaticamente, con avviso.
- Su errore di rate limit si passa al modello di riserva invece di restare fermi.

### Attenzioni
- **Cambiare modello a metà sessione costa**: la prompt cache è legata al modello, ogni
  cambio rilegge tutto il contesto a prezzo pieno. Decidere all'apertura della sessione
  o in punti di stacco naturali (dopo `/clear`, nuovo compito), mai a ogni messaggio.
- **Evitare l'altalena**: isteresi, una volta salito il modello resta per N turni.
- **Modello sempre visibile**: badge sulla scheda del terminale (H/S/O con colore); la
  scelta manuale dell'utente vince sempre.
- **Lato tecnico**: all'avvio basta lanciare l'agente con `--model` (affidabile).
  Cambiarlo a sessione aperta vuol dire scrivere `/model …` nel PTY (fragile): farlo
  solo quando l'agente è fermo in attesa con input vuoto, oppure solo come suggerimento
  da confermare.

### Il pezzo che rende l'idea forte
Aggiungere il modello a ogni misura del consumo degli agenti, per verificare il routing:
costo per compito, turni per compito e tasso di correzioni, divisi per modello e per
tipo di terminale. Così le regole del livello 2 si tarano sui dati reali (es. scoprire
che sul terminale SQL Haiku basta nel 90% dei casi).

### Da dove partire
Livello 1 (profilo del terminale con badge e `--model` all'avvio) più la misura del
consumo per modello. Le regole automatiche dopo, quando ci sono dati per giustificarle.

---

## Parte 3 — Prompt Optimization & Engineering di sistema

Tre livelli: il **singolo prompt**, il **sistema** intorno al prompt (tutto ciò che il
modello legge oltre al messaggio) e il **prompt trattato come codice**. Per ogni
principio: come il tool può applicarlo senza IA.

### 3.1 Il singolo prompt: principi controllabili

| Principio | Perché conta | Come lo controlla il tool |
|---|---|---|
| **Criterio di successo esplicito** | Senza "fatto quando…" il modello decide da solo quando fermarsi | Cerca "deve", "fatto quando", "verifica che", "i test passano"; se assenti, avviso |
| **Spiegare il perché** | Una regola motivata si applica meglio anche ai casi non previsti | Conta le regole imperative ("usa", "non", "sempre") senza "perché/così/per" vicino |
| **Contesto prima, domanda alla fine** | Con testi lunghi la domanda in fondo rende meglio | Nessuna domanda/imperativo dopo l'ultimo blocco incollato → suggerisce di spostarla |
| **Delimitare il materiale** | Separa istruzioni e dati: un log non viene scambiato per un ordine | Blocco incollato lungo senza tag/fence → quick-fix "racchiudi in `<log>`" |
| **Esempi vari, non uno solo** | Con un solo esempio il modello tende a copiarlo | "esempio:" seguito da un unico caso → suggerisce 2–3 casi diversi |
| **Forma positiva** | "Scrivi in prosa" funziona meglio di "non usare elenchi" | Regex su "non usare/non fare/evita" → propone la riscrittura in positivo come modello |
| **Enfasi misurata** | I modelli recenti reagiscono troppo a MAIUSCOLE e "DEVI ASSOLUTAMENTE" | Densità di maiuscole e parole d'allarme per 100 parole |
| **Un compito per prompt** | Più richieste insieme = alcune fatte a metà | Conta verbi imperativi indipendenti e "e poi/inoltre/anche"; oltre 3 propone di spezzare |
| **Gradi di libertà calibrati** | Compiti fragili vogliono passi precisi, quelli creativi margine | Parole a rischio (`DROP`, `DELETE`, `migrazione`, `produzione`) senza vincoli → avviso |
| **Chiedere la verifica** | Il modello lavora meglio se sa come controllarsi | Compiti di codice senza "esegui/compila/testa" → suggerisce un passo di verifica |
| **Formato di output** | Lo stile del prompt influenza quello della risposta | Nessuna indicazione → chip rapidi: "solo codice", "diff", "elenco", "tabella", "JSON" |

**Catalogo di regole numerate** stile clippy (`P001 criterio-assente`,
`P007 enfasi-eccessiva`…): gravità, spiegazione di una riga, esempio buono/cattivo,
quick-fix dove possibile, disattivabili per progetto.

### 3.2 Il sistema: context engineering

Il messaggio è solo una parte di ciò che il modello legge: a ogni turno ci sono anche
istruzioni di sistema, CLAUDE.md, memoria, definizioni di tool/MCP e storico.
Ottimizzare il sistema spesso rende più che ottimizzare il messaggio.

- **Inventario del contesto**: pannello "cosa sta leggendo il modello" con token per
  fonte (CLAUDE.md di progetto e utente, memoria, skill, MCP, storico), letti dal disco.
  Es.: gli MCP pesano 8k token a ogni turno anche quando non servono.
- **Livelli e conflitti**: organizzazione → utente → progetto → cartella → sessione →
  messaggio. Rilevare conflitti tra strati ("commit in inglese" contro "commit in
  italiano") e duplicati (stessa regola in tre file: costa tre volte e può divergere).
- **Divulgazione progressiva**: CLAUDE.md breve con rimandi a documenti aperti solo
  quando servono. Sezione oltre N token → "sposta in `docs/X.md` e lascia un rimando";
  segnalare rimandi rotti e documenti che nessuno cita più.
- **Stabilità e cache**: parti fisse in cima, variabili in fondo. Segnalare elementi
  volatili (date, contatori, "ultimo aggiornamento") nei file caricati sempre.
- **Degrado delle sessioni lunghe**: misurare la lunghezza per terminale; oltre soglia
  suggerire `/clear` con una **nota di passaggio** pronta (obiettivo, fatto, da fare,
  file toccati, decisioni), compilata da git diff e da FEATURES.md.
- **Brief per i subagenti**: modulo con campi obbligatori (obiettivo, criterio di
  "fatto", cosa è già escluso, file da leggere, perimetro da non toccare, formato del
  resoconto); invio possibile solo a campi compilati.

### 3.3 Il prompt trattato come codice

- **Libreria di prompt con variabili**: file `.prompt.md` nel repo (git, diff, review);
  variabili tipizzate `{{file:path}}`, `{{selezione}}`, `{{schema:tabella}}`,
  `{{diff:staged}}`, `{{scelta:sonnet|opus}}`; frontmatter con modello consigliato,
  terminale di destinazione, lint da ignorare.
- **Modelli per tipo di compito** (moduli, non testo libero):
  - **Bug**: atteso / osservato / passi / errore (auto da terminale) / file sospetti
  - **Feature**: obiettivo / perimetro / criteri di accettazione / voce di FEATURES.md
  - **Refactor**: cosa cambia / cosa resta identico / come verifico che nulla si rompa
  - **Review**: diff (auto) / su cosa concentrarsi / cosa ignorare
  - **SQL**: tabelle (schema auto) / risultato voluto / dialetto (auto dalla
    connessione) / sola lettura sì/no
  - **Spiegazione**: cosa / per chi (livello) / quanto lungo
- **Valutazione deterministica dei risultati**: asserzioni legate a un prompt di
  libreria (compila, test passano, contiene percorsi esistenti, rispetta uno schema
  JSON, non tocca file fuori perimetro secondo git diff, turni ≤ N). Due varianti dello
  stesso prompt confrontate sui numeri: A/B test su metriche.
- **Registro modifiche e metriche**: storico per prompt di libreria (versione, data,
  turni medi, correzioni medie, costo medio dal consumo agenti). Es.: "questa versione
  del modello Bug ha ridotto i turni medi da 6 a 3,5".

### 3.4 Interfaccia

- **Sottolineature in tempo reale** nell'editor del prompt, quick-fix su `Ctrl+.`.
- **Checklist laterale** che si spunta mentre scrivi (obiettivo, contesto, criterio,
  formato).
- **Pre-volo all'invio**: con avvisi gravi, una schermata "invia comunque / correggi".
- **Punteggio di qualità** 0–100 dalle regole, con dettaglio di cosa lo abbassa.
- **Vista "cosa riceve il modello"**: prompt finale con variabili espanse, segreti
  oscurati e token per blocco.

### 3.5 Ordine di implementazione consigliato

1. **Modelli a moduli** (§3.3) con variabili auto-compilate: massimo impatto, logica
   semplice.
2. **Catalogo lint** con 6–8 regole iniziali (§3.1) e sottolineature.
3. **Inventario del contesto** e controllo di CLAUDE.md (§3.2).
4. **Metriche dal consumo agenti** collegate ai modelli di prompt (§3.3).
5. **Asserzioni e A/B** per ultimi, quando la libreria è stabile.

---

## Parte 4 — Analisi lato software per prompt chiari, efficienti e aderenti al contesto

Spritzer non vede solo il testo del prompt: vede cosa ha già letto l'agente, il
terminale, il repo, lo schema SQL e quanto contesto resta libero. Dati già disponibili
nel codice: transcript `.jsonl` (`src/boundary/system/usage.rs`, `sessions.rs`,
`subagents.rs`), statusline con `context_window` e `model`
(`src/boundary/cli/statusline.rs`), stato dell'agente via OSC 7501
(`src/entity/term/osc.rs`), git, fswatch, catalogo SQL, server MCP
(`src/boundary/cli/mcp.rs`).

Modello mentale: il prompt **come un compilatore**, parse → risoluzione → analisi →
ottimizzazione → emissione. Ogni fase deterministica e testabile.

### 4.1 Segmentazione
- Dividere il testo in **blocchi tipizzati**: prosa dell'utente, codice, log, stack
  trace, JSON, SQL, griglia di risultati, percorsi.
- Euristiche per riga: rapporto simboli/lettere, indentazione, regex per timestamp,
  `at …`, `error[E…]`, `ORA-\d{5}`, `{`/`[` iniziali, parole chiave SQL. Righe
  consecutive dello stesso tipo formano un blocco.
- Regola d'oro: **la prosa dell'utente non si tocca mai**, si comprime solo il
  materiale incollato.

### 4.2 Risoluzione delle entità (aderenza al contesto)

| Menzione | Indice | Esito |
|---|---|---|
| percorsi, nomi di file | `file_tree` + trigrammi/Levenshtein | risolto / ambiguo / inesistente |
| identificatori (`snake_case`, `CamelCase`) | indice simboli (regex su `fn`/`struct`/`enum`/`impl`, o tree-sitter) | file:riga della definizione |
| tabelle, colonne | `sql_catalog` | colonne reali, dialetto della connessione |
| codici d'errore | scrollback del pane | blocco d'errore completo |
| hash, branch, "l'ultimo commit" | `git.rs` | commit concreto |
| nomi di feature | `features/FEATURES.md` | voce e stato |

**Deittici → riferimenti concreti**:
- "questo file" → file attivo nell'editor
- "la selezione" → selezione corrente
- "l'errore" / "non compila" → ultimo blocco d'errore nello scrollback del pane di
  destinazione
- "come prima" → ultimo prompt utente della sessione (dal transcript)

UI: sottolineatura verde se risolto, gialla con scelta tra candidati se ambiguo, rossa
se inesistente con il suggerimento più vicino.

**`@percorso` o percorso semplice**: in Claude Code `@` include subito il contenuto (costa
token), il percorso in chiaro lascia all'agente la scelta di aprirlo. `@` per file piccoli
e sicuramente necessari, percorso semplice per gli altri.

### 4.3 Deduplicazione contro ciò che l'agente sa già
Dal transcript della sessione di destinazione (i `tool_use` di Read/Edit):
- Codice incollato uguale a un file già letto e non modificato da allora (mtime/hash via
  fswatch) → rimosso, "già letto: `src/x.rs`, invariato".
- File letto ma modificato dopo → allegare solo il **diff** rispetto alla versione letta.
- Regole già presenti in CLAUDE.md ripetute nel prompt → tolte (già caricate a ogni turno).
- Testo ripetuto dagli ultimi N prompt → segnalato.

Nessun tool generico può farlo, perché non vede la sessione.

### 4.4 Compressione specifica per tipo
- **Log → algoritmo Drain** (log template mining, deterministico): 300 righe diventano
  `[x214] Connection to <IP>:<PORT> refused after <N>ms` più le righe anomale.
- **Stack trace**: frame del workspace più primo e ultimo; il resto "…12 frame di
  libreria".
- **Codice**: se esiste nel workspace (winnowing / rolling hash, tollerante a piccole
  differenze) → `file:riga-riga`; altrimenti via righe vuote e commenti, su richiesta.
- **JSON grandi**: schema dedotto più i primi k elementi per array, "…+480 elementi
  della stessa forma".
- **Griglie SQL**: prime righe più statistiche per colonna (null, distinti, min/max).
- **ANSI, CR, spazi a fine riga**: sempre.

Ogni compressione finisce in un **manifesto** reversibile, con "mostra originale" per
blocco.

### 4.5 Scelta del contesto come problema dello zaino
- Budget: una percentuale del contesto libero letto dallo statusline (`context_window`).
- Ogni blocco candidato ha **costo** (token) e **valore**: menzionato esplicitamente >
  citato dall'errore > modificato di recente (git/fswatch) > stesso modulo > correlato.
- Greedy valore/costo entro il budget → "contesto consigliato", con i blocchi successivi
  aggiungibili con un clic.

### 4.6 Spingere o far tirare: il server MCP di Spritzer
- Invece di incollare schema, log o errore, esporre pochi strumenti: `last_error(pane)`,
  `terminal_tail(pane, n)`, `sql_schema(tabella)`, `selection()`. Il prompt contiene
  solo un puntatore ("l'errore è nel pane 2"), l'agente recupera solo se serve.
- Contro: ogni definizione MCP costa token a ogni turno → pochi strumenti, descrizioni
  brevissime.
- Regola pratica: allegare ciò che sicuramente serve, far recuperare ciò che forse serve.

### 4.7 Imparare dai transcript (statistica, non IA)
- **Contesto mancante**: l'agente ha fatto Grep/Glob e poi letto un file che si poteva
  indicare → suggerito la volta dopo.
- **Contesto sprecato**: file allegati mai usati né citati dall'agente.
- **Dizionario di alias appreso**: co-occorrenza / PMI tra parole dei prompt e file letti
  o modificati subito dopo (es. "griglia" → `sql_view.rs`, "terminale" →
  `term/pane.rs`). Migliora la risoluzione del §4.2.
- **Costo reale per prompt**: token e turni fino al "fatto", collegati alle regole lint
  violate per capire quali contano davvero.

### 4.8 Misurare i token in modo onesto
- Nessun tokenizer Claude ufficiale offline. **Calibrare** sui `usage.input_tokens` reali
  dei transcript: regressione del rapporto token/caratteri per tipo di blocco e lingua
  (prosa italiana, Rust, JSON, log hanno rapporti diversi).
- Conto esatto opzionale con l'endpoint di conteggio token dell'API (non genera testo,
  ma richiede rete e chiave).

### 4.9 Architettura
- `src/entity/prompt/`: `segment.rs`, `resolve.rs`,
  `compress/{log,trace,json,code,grid}.rs`, `lint.rs`, `budget.rs`, `manifest.rs` —
  logica pura con test.
- `src/control/prompt.rs`: orchestra le fasi, tiene aggiornati gli indici (simboli, file,
  alias) via fswatch.
- `boundary`: riusa la lettura dei transcript (`usage.rs`, `sessions.rs`), lo statusline,
  il catalogo SQL; editor del prompt nell'explorer.
- Prestazioni: segmentazione e lint sotto i 10 ms a battuta (incrementali, debounce);
  indici e Drain in background.

### 4.10 Rischi
- **Troppa compressione**: manifesto, "mostra originale", prosa mai toccata, compressione
  proposta e non imposta all'inizio.
- **Risoluzioni sbagliate**: in caso di ambiguità si chiede sempre.
- **Dati obsoleti**: "già letto" vale solo se mtime e hash coincidono.

### 4.11 Ordine consigliato
1. Segmentazione e compressione di log e stack trace (Drain, filtro dei frame).
2. Risoluzione di percorsi, simboli e deittici, con sottolineature.
3. Deduplicazione contro il transcript (già letto / solo il diff).
4. Zaino del contesto con budget dallo statusline.
5. Dizionario di alias e metriche dai transcript, quando ci sono abbastanza sessioni.
