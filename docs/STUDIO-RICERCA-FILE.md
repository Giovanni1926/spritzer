# Studio: ricerca dei file (doppio Shift) e ricerca nel contenuto dei file

Data: 2026-12-17. Branch di lavoro: `file-and-snippet-search` (worktree
`.claude/worktrees/file-and-snippet-search`, staccato da `develop`). Esito: **fattibile** con i
pezzi già presenti (eventi `KeyDown`/`KeyUp`, overlay del launcher, `entity/text/search.rs` con
`regex-lite`, thread che svegliano la UI). Nessuna implementazione: questo documento prepara la
sezione «Ricerca file e testo nel workspace» di [FEATURES.md](FEATURES.md).

Le stime di tempo e memoria non misurate su spritzer sono segnate *(da verificare)*.

## Cosa si vuole

1. **Cerca file**: premendo due volte `Shift` si apre un popup al centro della finestra; si scrive
   parte del nome (anche "a salti", es. `FiTr` → `file_tree.rs`), frecce per scegliere, Invio apre
   il file nell'editor, Esc chiude.
2. **Cerca nei file**: ricerca di testo (parola intera, maiuscole/minuscole, regex) in tutti i file
   del workspace, con i risultati per file e riga, come «Find in Path» di IntelliJ.
3. Capire **come indicizza IntelliJ** per decidere se e quanto copiarne l'approccio.

Vincoli di spritzer (da [STATO.md](STATO.md) e [ARCHITETTURA.md](ARCHITETTURA.md)): GUI nativa
Direct2D, RAM e CPU minime, binario unico, livelli Entity-Boundary-Control con le API di sistema
solo in `boundary/platform/`, lavoro lento in thread che svegliano la UI con un `Waker`.

## Come indicizza IntelliJ

### Virtual File System (VFS)

IntelliJ non legge il disco ogni volta: tiene una copia persistente dell'albero del progetto
(nomi, dimensioni, date, un ID numerico per file). Un processo nativo separato, `fsnotifier`
(su Windows sopra `ReadDirectoryChangesW`), segnala i file cambiati; solo quelli vengono riletti.
All'avvio si fa un "refresh" che confronta il VFS salvato con il disco.

### Indici basati sui file (`FileBasedIndex`)

Ogni indice è definito da una **funzione pura**: *contenuto di un file → `Map<chiave, valore>`*.
Applicata a tutti i file, dà un **indice invertito** (chiave → file che la contengono).
Accanto c'è l'**indice diretto** (file → chiavi che aveva prodotto): quando un file cambia si
tolgono le sue vecchie chiavi dall'indice invertito e si aggiungono le nuove. L'indicizzazione è
quindi **incrementale per file**.

- Persistenza: su disco (`PersistentHashMap`, `PersistentEnumerator`) nella cartella delle cache
  dell'IDE; ogni indice ha una **versione**: se cambia il formato o l'indicizzatore, si ricostruisce.
- *Dumb mode*: durante l'indicizzazione le funzioni che dipendono dagli indici sono disattivate
  (o degradate); per questo all'apertura di un progetto grande si vede la barra «Indexing…».
- *Shared indexes*: per JDK e librerie Maven si possono scaricare indici precalcolati.

### Gli indici rilevanti

| Indice | Chiave → valore | Usato da |
|---|---|---|
| `FilenameIndex` | nome del file → file | **Search Everywhere / Go to File** (doppio Shift) |
| `IdIndex` | parola/identificatore → file + maschera «in codice / commento / stringa / letterale» | Find Usages, ricerca di parole intere, rename |
| `TrigramIndex` | ogni sequenza di 3 caratteri → file | **Find in Path** per sottostringhe e regex |
| Stub index (PSI) | nome di classe/metodo/campo → elemento sintattico | Go to Class, Go to Symbol |

### Come risponde Find in Path

1. La query `parseHeader` si scompone in trigrammi: `par`, `ars`, `rse`, `seH`, …
2. Si **intersecano** gli elenchi di file dei trigrammi: restano i *candidati*, cioè i file che li
   contengono tutti (per le regex si estraggono i letterali obbligatori; se non ce ne sono, si
   scansiona tutto).
3. Si **aprono davvero i candidati** e li si scansiona con il motore di ricerca per confermare e
   trovare riga e colonna.
4. I risultati arrivano alla UI **in streaming**, man mano che vengono trovati.

Punto chiave: **l'indice non dà la risposta, restringe i file da scansionare.** La correttezza
viene sempre dalla scansione finale. Lo stesso schema è usato da Google Code Search (Russ Cox,
«Regular Expression Matching with a Trigram Index»), Zoekt e Sourcegraph.

Search Everywhere sui file, invece, usa `FilenameIndex` (e il VFS) più un **matcher fuzzy**
(`MinusculeMatcher`): le lettere della query devono comparire in ordine, con preferenza per inizi
di parola e gobbe CamelCase.

## Progetto per spritzer

### 1. Riconoscimento del doppio Shift

Gli eventi esistono già: `Event::KeyDown` e `Event::KeyUp` in `src/control/input.rs`
(`WM_KEYUP` in `src/boundary/platform/win32/window.rs`). Il riconoscimento è una **macchina a
stati pura in `entity`**, con l'istante passato da fuori, testabile senza finestra:

```text
Idle --Shift giù--> Primo --Shift su--> Rilasciato --Shift giù (entro ~300 ms)--> Secondo --Shift su--> SCATTA
           un altro tasto, click o rotella in qualsiasi stato → Idle
```

Casi da coprire:

- **autorepeat**: tenendo Shift arrivano `KeyDown` ripetuti → ignorati se già «giù»;
- **Shift usato per scrivere** (`Shift+A`): un altro tasto in mezzo azzera;
- **Shift+click / Shift+rotella** (selezione, scorrimento orizzontale): il mouse azzera;
- **Shift tenuto a lungo**: se fra giù e su passano più di ~300 ms non conta come pressione;
- intervallo: un valore fisso (300 ms) o il tempo di doppio click di sistema via `platform`.

Nel terminale non c'è conflitto: Shift da solo non produce byte verso la PTY. Il comando è
un'azione della keymap (`find-file`) come le altre, rimappabile in `[keys]` (es. anche
`Ctrl+Shift+N`).

### 2. Popup «Cerca file»

`src/boundary/ui/launcher.rs` è già un riquadro centrato con query, selezione, scorrimento,
pulsante ✕ ed Esc, disegnato come overlay con i colori del tema. Il nuovo `ui/file_finder.rs`
segue lo stesso modello (niente widget generico estratto finché non serve una terza lista uguale).

Ogni riga: icona del tipo di file, **nome** con le lettere trovate evidenziate, cartella relativa
in grigio. Piede: numero di file trovati / totali, stato «indicizzazione…» se l'elenco non è pronto.

### 3. Elenco dei file del workspace (il nostro `FilenameIndex`)

- **Dove**: `boundary/system/file_index.rs`, percorso del workspace su un **thread separato**,
  risveglio `Wake::FileIndex` a lavoro finito (come SQL e API explorer).
- **Quali file**: se il workspace è un repo git, `git ls-files --cached --others --exclude-standard`
  (veloce, rispetta `.gitignore`); altrimenti percorso delle cartelle saltando `HIDDEN` di
  `entity/file_tree.rs` (`.git`, `target`, `node_modules`).
- **Memoria**: non `Vec<PathBuf>` (24 byte + un'allocazione per file) ma **un unico `String`** con
  tutti i percorsi relativi e un `Vec<u32>` di offset: ~6 MB per 100k file invece di ~10-12 MB
  *(da verificare)*.
- **Aggiornamento, fase 1**: rilettura all'apertura del popup se l'elenco ha più di N secondi, e
  dopo creazione/rinomina/eliminazione dall'explorer (`ui/explorer/file_ops.rs`).
- **Aggiornamento, fase 2**: watcher `ReadDirectoryChangesW` in `boundary/platform/win32/`, dietro
  una facciata neutra in `boundary::platform` (contratto per gli altri sistemi: inotify, FSEvents).

### 4. Fuzzy matching (`entity/fuzzy.rs`)

Logica pura, stile IntelliJ/fzf: le lettere della query compaiono **in ordine** nel percorso.
Punteggio con bonus per:

- inizio di parola (dopo `/`, `\`, `_`, `-`, `.`, spazio);
- gobbe CamelCase (`FiTr` → `FileTree.rs`);
- lettere consecutive;
- corrispondenza nel **nome del file** rispetto alla cartella;
- percorso più corto a parità di punteggio.

Un `/` nella query vincola la cartella (`explorer/ed` → `explorer/editor.rs`); parole separate da
spazio devono comparire tutte. Restituisce le posizioni trovate per l'evidenziazione. Su 100k
percorsi il calcolo a ogni tasto sta sotto i ~10 ms *(da verificare)*: si parte sincroni sul
thread UI, con un thread solo se le misure lo richiedono.

### 5. Ricerca nel contenuto dei file: la scelta architetturale

| | **A. Scansione senza indice** (stile ripgrep) | **B. Indice a trigrammi** (stile IntelliJ/Zoekt) |
|---|---|---|
| Velocità | ~100-300 ms su 10k file / 100 MB in cache del SO, più thread *(da verificare)* | ~10-50 ms anche su repo enormi |
| RAM / disco | niente di persistente | indice ≈ 20-40% del sorgente + persistenza |
| Risultati vecchi | impossibili | servono watcher, invalidazione, versioni |
| Complessità | bassa | alta |

**Raccomandazione: partire da A**, con l'interfaccia in due fasi come IntelliJ:

```text
candidati(query) -> elenco di file      // oggi: tutti i file dell'elenco del punto 3
verifica(file, Searcher) -> righe       // sempre la scansione vera
```

Dettagli della scansione:

- più thread (uno per core, coda di file condivisa), **interrompibile** a ogni tasto con un flag
  atomico di generazione;
- risultati in **streaming** verso la UI a blocchi (risveglio a tempo, non per ogni riga);
- file binari saltati (byte NUL nei primi 8 KB), limite di dimensione per file (es. 2 MB), tetto
  al numero di risultati (`MAX_MATCHES` di `entity/text/search.rs`);
- motore: `Searcher` di `src/entity/text/search.rs` (parola intera, maiuscole, regex già pronti,
  `regex-lite` in tempo lineare), riga per riga;
- i file aperti e modificati nell'editor si cercano nel buffer, non sul disco.

Se un giorno servirà B, si sostituisce solo `candidati` con il filtro a trigrammi; il resto resta
uguale. Un indice vecchio non può dare risultati sbagliati (la verifica è sempre sul contenuto), al
massimo perdere file: per quelli segnalati come modificati dal watcher si torna alla scansione.

### Dove va ogni pezzo

```text
entity/    double_shift.rs (macchina a stati), fuzzy.rs (punteggio), text/search.rs (esiste)
control/   app: azione find-file / find-in-files, stato dei popup, avvio e annullamento ricerche
boundary/  system/file_index.rs (elenco file + scansione su thread)
           ui/file_finder.rs (popup file), ui/text_finder.rs (popup risultati)
platform/  (fase 2) watcher ReadDirectoryChangesW dietro facciata neutra
```

## Come fanno gli altri IDE ed editor

Riassunto per strumento di tre problemi: **nomi dei file** (l'equivalente del doppio Shift),
**testo in tutto il progetto** (Find in Files), **simboli** (classi, funzioni). I dettagli interni
non verificati sui sorgenti sono segnati *(da verificare)*.

### IntelliJ IDEA (e gli altri IDE JetBrains)

- **Nomi dei file**: VFS persistente + `FilenameIndex` su disco; matcher fuzzy con gobbe CamelCase
  (`MinusculeMatcher`).
- **Testo nel progetto**: `TrigramIndex` per scegliere i file candidati, poi scansione vera per
  confermare; risultati in streaming. Per le parole intere anche `IdIndex`.
- **Simboli**: PSI (albero sintattico completo) e stub index; `IdIndex` con maschera di contesto
  (codice / commento / stringa) per Find Usages.
- **Aggiornamento**: `fsnotifier` (processo nativo, su Windows `ReadDirectoryChangesW`),
  reindicizzazione incrementale per file, indici versionati, *dumb mode* durante l'indicizzazione.
- **Lexer**: uno per linguaggio, scelto da estensione → `FileType` → `Language` →
  `ParserDefinition`; più lexer nello stesso file per file misti (`FileViewProvider`) e language
  injection (SQL dentro una stringa Java).
- **Idea**: tutto passa da indici persistenti; costoso all'avvio, poi ricerca quasi istantanea.

### Visual Studio Code

- **Nomi dei file**: elenco ottenuto con ripgrep (`rg --files`, rispetta `.gitignore`), tenuto in
  memoria; fuzzy scorer in TypeScript.
- **Testo nel progetto**: lancia **ripgrep** a ogni ricerca (`--json`) e legge i risultati in
  streaming; i file modificati e non salvati si cercano a parte nella memoria dell'editor e si uniscono.
- **Simboli**: delegati ai language server (**LSP**, `workspace/symbol`); ogni server indicizza a
  modo suo.
- **Aggiornamento**: file watcher; nessun indice di testo.
- **Idea**: nessun indice proprio, lo strumento esterno più veloce (ripgrep) più LSP.

### Zed

- **Nomi dei file**: albero del progetto **sempre in memoria** (worktree), crate `fuzzy` in parallelo.
- **Testo nel progetto**: scansione parallela dell'albero in memoria (crate `regex`, `aho-corasick`),
  poi apre come buffer solo i file con occorrenze per calcolare le posizioni; i buffer aperti si
  cercano direttamente *(da verificare)*.
- **Simboli**: LSP, più tree-sitter per la struttura del file.
- **Aggiornamento**: watcher del sistema operativo (FSEvents, inotify, `ReadDirectoryChangesW`).
- **Idea**: app nativa in Rust, tutto in memoria, niente indice di testo: il modello più vicino a spritzer.

### Sublime Text

- **Nomi dei file**: elenco in memoria, Goto Anything fuzzy molto ottimizzato.
- **Testo nel progetto**: scansione su più thread, senza indice.
- **Simboli**: indice proprio in background costruito dalle **grammatiche di colorazione** (gli scope
  come `entity.name.function`): vede le dichiarazioni, non i tipi.
- **Idea**: riusa l'evidenziatore di sintassi per un indice dei simboli leggero.

### Eclipse

- **Nomi dei file**: albero delle risorse del workspace in memoria (Open Resource, con `*` e CamelCase).
- **Testo nel progetto**: File Search a scansione.
- **Simboli**: indice JDT su disco (file `.index`) di dichiarazioni e riferimenti Java.
- **Idea**: scansione per il testo, indice semantico solo per il linguaggio principale.

### Visual Studio

- **Testo nel progetto**: Find in Files a scansione; la nuova «Code Search» usa indici
  *(dettagli interni da verificare)*.
- **Simboli**: Roslyn (modello semantico del compilatore C#), Go To All.
- **Idea**: il compilatore stesso fa da indice dei simboli.

### Vim / Neovim

- **Nomi dei file**: fzf o telescope sopra `rg --files`, `fd`, `git ls-files`; si rilancia ogni volta.
- **Testo nel progetto**: `:grep` con ripgrep o `git grep`.
- **Simboli**: ctags / cscope / GNU Global (file precalcolati da rigenerare), oggi soprattutto LSP e
  tree-sitter.
- **Idea**: componibilità di programmi esterni.

### Strumenti di ricerca su codice molto grande (non editor)

| Strumento | Meccanismo | Note |
|---|---|---|
| `git grep` | scansione parallela dei file tracciati | nessun indice |
| **qgrep** | tutto il progetto in un **archivio compresso LZ4**, scansionato decomprimendo | aggiornamento manuale |
| **Zoekt** (Sourcegraph, GitLab) | trigrammi **con posizione**, indice a shard, ordinamento per rilevanza | meno falsi positivi |
| **GitHub code search** (Blackbird) | n-grammi di lunghezza variabile («sparse grams»), indice distribuito | cluster |
| **OpenGrok** | **Lucene** (indice di parole) + ctags | solo parole intere |
| **livegrep** | **suffix array** su tutto il codice, ricerca binaria | memoria altissima, codice che cambia poco |
| **Everything** (Windows, solo nomi) | legge la **MFT di NTFS** e il journal USN | richiede amministratore o un servizio |

### Le idee in sintesi

| Idea | Chi | Memoria extra | Risultati vecchi | Adatto a |
|---|---|---|---|---|
| Scansione al volo | VS Code, Zed, Sublime, Eclipse, Vim, `git grep` | nessuna | mai | progetti locali normali |
| Archivio compresso | qgrep | ~sorgente compresso | sì, fino all'update | progetti enormi su disco lento |
| Indice a trigrammi / n-grammi | IntelliJ, Zoekt, GitHub | alta | possibili | testo libero su codice grande |
| Indice di parole | IntelliJ `IdIndex`, Lucene/OpenGrok | media | possibili | identificatori interi |
| Suffix array | livegrep | altissima | ricostruzione | server su codice stabile |
| Simboli dal compilatore / LSP | VS Code, Zed, Neovim, Visual Studio | nel server | gestiti dal server | navigazione semantica |
| Simboli dalla grammatica | Sublime, tree-sitter | bassa | possibili | definizioni senza tipi |

**Conclusione per spritzer**: il riferimento è **Zed** (nativo, in memoria, scansione al volo).
Per i nomi dei file un elenco in memoria più un fuzzy matcher; per il testo una scansione parallela
con i trucchi di ripgrep (visita parallela con `.gitignore`, letterali estratti dalla regex, salto
dei binari), buffer non salvati cercati in memoria come in VS Code; interfaccia «candidati →
verifica» per aggiungere più avanti trigrammi o un archivio stile qgrep. Per i simboli, se mai
servirà, LSP o un indice leggero stile Sublime sopra `entity/text/syntax.rs`.

## Decisioni aperte

1. **UI della ricerca nel testo**: (a) scheda «File | Testo» nello stesso popup del doppio Shift,
   come Search Everywhere; (b) popup separato più grande con elenco risultati e anteprima delle
   righe intorno, come Find in Path. Nota: `Ctrl+Shift+F` è già la ricerca nel terminale; serve
   un'altra scorciatoia o la stessa solo con l'editor/explorer attivo.
2. **Ambito**: solo il workspace attivo o tutte le radici aperte.
3. **`.gitignore`**: rispettarlo (proposta: sì, come le cartelle escluse di IntelliJ).
4. **Indice a trigrammi**: subito o solo se le misure della scansione (opzione A) lo giustificano
   (proposta: dopo).
5. **Motore regex**: restare su `regex-lite` (già presente, piccola) o passare a `regex` per la
   ricerca nel progetto (letterali estratti e SIMD, scansioni molto più veloci, ~1 MB in più
   sull'eseguibile *(da misurare)*).

## Ordine di lavoro proposto

1. `entity/double_shift.rs` + test; azione `find-file` nella keymap.
2. `boundary/system/file_index.rs` (elenco file su thread) e `entity/fuzzy.rs` + test.
3. `ui/file_finder.rs` collegato in `control/app`: apre il file nell'editor.
4. Scansione del contenuto (opzione A) e relativo popup, secondo la decisione 1.
5. Misure su repo grandi; watcher (fase 2) ed eventuale indice a trigrammi.

I punti 1 e 2 sono indipendenti e si possono fare in parallelo.
