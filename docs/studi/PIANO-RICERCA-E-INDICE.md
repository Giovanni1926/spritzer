# Piano: ricerca file (doppio Shift), ricerca nei file e `Ctrl+Click` su indice compresso `.spx`

Data: 2026-12-17. Piano esecutivo basato sugli studi in
[STUDIO-RICERCA-FILE.md](STUDIO-RICERCA-FILE.md) e
[STUDIO-ALGORITMI-RICERCA.md](STUDIO-ALGORITMI-RICERCA.md), rispettando i vincoli di
[ARCHITETTURA.md](../ARCHITETTURA.md).

---

## 1. Obiettivi funzionali

1. **Cerca file (doppio `Shift`)**: premendo due volte `Shift` si apre un popup al centro della
   finestra; scrivendo parte del nome o del percorso anche "a salti" (es. `FiTr` → `file_tree.rs`,
   `exp/ed` → `explorer/editor.rs`), la lista si filtra e ordina per rilevanza; `↑`/`↓` scelgono,
   `Invio` apre il file nell'editor, `Esc` chiude.
2. **Cerca nei file (stile «Find in Path» di IntelliJ)**: ricerca in tutto il workspace con le
   quattro modalità combinabili descritte in §5.B.0 — **sottostringa** (predefinita),
   **maiuscole/minuscole** `Alt+C`, **parola intera** `Alt+W`, **espressione regolare** `Alt+R`
   (le stesse di `Ctrl+F`, stesso `entity::text::search::Searcher`) — più filtro opzionale per
   estensione/percorso; risultati in streaming per file e riga con anteprima del codice
   circostante. La ricerca copre anche i **file non salvati** (§4-bis): buffer aperti e modificati
   (cercati in memoria, mai sul vecchio file su disco), console momentanee e documenti mai salvati.
3. **`Ctrl+Click` su simboli nei file con estensione nota**: sfruttando il lexer già presente in
   `src/entity/text/syntax.rs` (18 linguaggi), tenendo premuto `Ctrl` l'identificatore sotto il
   mouse si sottolinea come link (escludendo commenti e stringhe):
   - cliccando su un **uso** → salta direttamente alla **definizione** (o mostra un popup di scelta
     se esistono più definizioni omonime);
   - cliccando già sulla **definizione** → apre il popup con tutti gli **usage nel codice** del
     workspace (ignorando o separando le occorrenze nei commenti e nelle stringhe).
4. **Indice unico ultra-compresso su disco (`.spx`), uno per workspace**: tutta la conoscenza
   precalcolata di **ciascun workspace** vive in **un singolo file binario compresso a pagine**
   fuori dalla cartella del progetto (`%LOCALAPPDATA%\spritzer\index\<hash>.spx`, hash della
   cartella del workspace), piccolo su disco (~4–7% del sorgente) e quasi a costo zero in RAM a
   riposo (< 500 KB per workspace caricato). Dettagli in §4-ter.
5. **Indicizzazione mai bloccante**: la prima indicizzazione (e ogni ricostruzione) gira su thread
   in background a bassa priorità; il thread della UI non legge mai l'indice dal disco né aspetta
   un lock tenuto dall'indicizzatore. Durante la costruzione c'è un ***dumb mode***: le funzioni
   restano tutte usabili in forma degradata (più lente, mai ferme) e la barra di stato mostra
   l'avanzamento. Dettagli in §4-quater.

---

## 2. Cosa copiamo da IntelliJ (e cosa evitiamo)

| Aspetto in IntelliJ | Scelta per Spritzer |
|---|---|
| **L'indice è un filtro, non la risposta**: restringe i file candidati, poi la scansione sul testo reale conferma riga e colonna | **Sì, identico**: zero risultati errati anche se un file è appena cambiato |
| **`FilenameIndex` + matcher fuzzy CamelCase** per il doppio `Shift` | **Sì**: tabella file in memoria + `entity/index/fuzzy.rs` |
| **`IdIndex` con maschera di contesto** (`CODE` vs `COMMENT`/`STR`) + indice delle definizioni | **Sì**: alimentato direttamente da `entity/text/syntax.rs`, senza LSP né AST pesanti |
| **`TrigramIndex`** per accelerare sottostringhe parziali e regex | **Sì, ma raggruppato in bucket da 8 file**: taglia di 4–6× il peso su disco senza falsi negativi |
| **Aggiornamento incrementale da watcher nativo** (`ReadDirectoryChangesW`) + versione formato | **Sì**: riusiamo `boundary/system/fswatch.rs` già attivo nell'app |
| *Dumb mode* durante l'indicizzazione iniziale | **Sì, ma senza blocchi**: niente funzioni disabilitate né UI ferma; ognuna ha un ripiego (scansione diretta in parallelo, elenco file parziale in arrivo) e un indicatore «Indicizzazione… N/M» (§4-quater) |
| Un indice per progetto | **Sì, uno per workspace**: un `.spx` per cartella del workspace, caricato e scaricato col workspace (§4-ter) |
| Decine di file `PersistentHashMap` e alberi sintattici (PSI) in RAM | **No**: un solo file `.spx` a pagine compresse da 64 KB lette su richiesta |

---

## 3. Perché `.spx` a pagine compresse invece di tabelle SQLite

Anche se `rusqlite` è già nel progetto per lo strumento SQL, salvare milioni di coppie
`(trigramma/parola, file_id)` come righe di tabelle SQLite normalizzate comporta l'overhead delle
pagine B-Tree da 4 KB, degli header di riga e degli indici secondari (~18–25 MB su disco per 50 MB
di sorgenti, e inserimento iniziale molto più lento).

Per ottenere l'ergonomia di SQLite (**un unico file autocontenuto, versionato, con integrità e
lettura di singole pagine senza caricare tutto in RAM**) ma con la **massima compressione possibile
in fase di scrittura iniziale**, progettiamo il contenitore **`.spx` (*Spritzer Packed Index*)**,
ispirato alle *SSTable* di LevelDB/RocksDB e ai *packfile* di Git, usando solo `flate2` (DEFLATE) e
`sha2`, entrambi **già presenti in `Cargo.toml`** (zero nuove dipendenze obbligatorie).

### Tecniche di compressione combinate nella scrittura iniziale

1. **Ordinamento lessicografico + *Front-Coding* (compressione dei prefissi)** per percorsi e nomi:
   stringhe adiacenti come `src/boundary/ui/explorer/api_form.rs` e
   `src/boundary/ui/explorer/editor.rs` salvano solo `(25, "editor.rs")`. Riduce i dizionari del
   60–75% prima ancora di DEFLATE.
2. **Codifica differenziale (*Delta-Encoding*) + *Varint LEB128*** sulle *posting list*: una lista
   ordinata di ID `[12, 15, 16, 40]` diventa `[12, +3, +1, +24]`, dove ogni scarto `< 128` occupa
   **1 solo byte**.
3. **Impacchettamento bit a bit dei flag nell'`IdIndex`**: file e contesto viaggiano in un unico
   intero `(delta_file_id << 2) | ctx_bits`, dove `ctx_bits` usa 2 bit (`01` = definizione `DEF`,
   `10` = uso nel codice `CODE`, `11` = entrambi nel medesimo file). Uno scarto `< 32` con i suoi
   flag sta in **1 byte**.
4. **Trigrammi a *bucket* di 8 file + codifica adattiva (`delta` vs `bitset`)**:
   - i file sono ordinati per cartella (file vicini condividono import, header e lessico);
   - ogni trigramma punta a `bucket_id = file_id >> 3` (gruppi di 8 file) invece che al singolo
     file: il numero di voci crolla di 4–6×; al momento della query verificare 8 file contigui in
     SIMD richiede frazioni di millisecondo;
   - se un trigramma è raro usa *delta-varint*; se compare in più di `N_bucket / 8` gruppi (es.
     `"   "`, `"fn "`, `"use"`) passa automaticamente a un **bitset grezzo** di `⌈N_bucket / 8⌉`
     byte, ponendo un tetto rigido ai trigrammi molto comuni.
5. **Compressione a pagine indipendenti da 64 KB (`flate2` DEFLATE liv. 6) con indice sparso**:
   - le sezioni grandi (`IdIndex` e `Trigrams`) sono tagliate in blocchi da ~64 KB non compressi,
     ciascuno compresso separatamente (~12–22 KB su disco);
   - nella *Table of Contents* finale si salva solo la **prima chiave di ogni blocco**;
   - in ricerca si fa ricerca binaria sull'indice sparso in RAM (~20–40 KB) e si legge/decomprime
     dal disco **una sola pagina da 64 KB** (`< 0,3 ms`), mantenendo la RAM dell'app vicina a zero.

### Layout binario del file `.spx`

Percorso: `%LOCALAPPDATA%\spritzer\index\<sha256_canonico_16hex>.spx`. Scrittura sempre atomica su
`<hash>.spx.tmp` seguita da `fs::rename`.

```text
+-------------------------------------------------------------------------+
| HEADER FISSO (32 byte, little-endian)                                   |
|   0..4   magic: b"SPX1"                                                 |
|   4..6   format_version: u16 (cambia se cambia schema o lexer)          |
|   6..8   bucket_shift: u8 (default 3 => 8 file/bucket), flags: u8       |
|   8..12  file_count: u32                                                |
|  12..16  symbol_count: u32                                              |
|  16..24  toc_offset: u64                                                |
|  24..32  toc_len: u32, header_crc32_or_hash: u32                        |
+-------------------------------------------------------------------------+
| SEZIONE 1 — FileTable (1 blocco DEFLATE)                                |
|   - root_path UTF-8 (per verifica anti-collisione hash)                 |
|   - file_count voci ordinate per percorso relativo UTF-8 (con '/'):     |
|       shared_prefix: varint, suffix_len: varint, suffix_bytes           |
|       mtime_secs_delta: zigzag varint, size_bytes: varint, lang: u8     |
+-------------------------------------------------------------------------+
| SEZIONE 2 — SymbolTable (blocchi DEFLATE da 64 KB)                      |
|   - Definizioni ordinate per nome identificatore (Front-Coding):        |
|       count_defs: varint                                                |
|       per ciascuna: file_id (varint), line (varint), col (varint),      |
|                     kind (u8: Fn, Struct, Enum, Trait, Class, Sql, ...) |
+-------------------------------------------------------------------------+
| SEZIONE 3 — IdIndex (pagine DEFLATE indipendenti da 64 KB)              |
|   - Identificatori ordinati lessicograficamente (Front-Coding),         |
|     chiavi case-folded: l'esattezza delle maiuscole la dà la verifica   |
|   - Per ogni identificatore:                                            |
|       posting_byte_len: varint                                          |
|       stream di varint: ((delta_file_id << 2) | ctx_bits)               |
+-------------------------------------------------------------------------+
| SEZIONE 4 — BucketTrigrams (pagine DEFLATE indipendenti da 64 KB)       |
|   - Trigrammi ASCII case-folded a 3 byte ordinati (u24 crescente)       |
|   - Per ogni trigramma:                                                 |
|       mode_and_len: varint (bit 0: 0 = delta-varint, 1 = bitset fisso)  |
|       payload di bucket_id (file_id >> bucket_shift)                    |
+-------------------------------------------------------------------------+
| TABLE OF CONTENTS (TOC, compressa DEFLATE + SHA-256 finale 32 byte)     |
|   - Offset e lunghezze (compressa / grezza) delle 4 sezioni             |
|   - Indice sparso SymbolTable:  [(first_name, block_offset, comp_len)]  |
|   - Indice sparso IdIndex:      [(first_ident, block_offset, comp_len)] |
|   - Indice sparso Trigrams:     [(first_u24, block_offset, comp_len)]   |
|   - Ultimi 32 byte del file (in chiaro): SHA-256 dell'intero contenuto  |
+-------------------------------------------------------------------------+
```

### Stima di spazio e tempi (progetto di ~10.000 file / 50 MB di codice) *(da verificare)*

- **Dimensione `.spx` su disco**: ~2,5–3,8 MB totali (~5–7% del sorgente: ~60 KB `FileTable`,
  ~180 KB `SymbolTable`, ~1,2 MB `IdIndex`, ~1,4 MB `BucketTrigrams`).
- **RAM mantenuta a riposo per workspace**: ~350–500 KB (un'unica `String` piatta + `Vec<u32>` per
  i nomi file del doppio `Shift` + gli indici sparsi della TOC).
- **Indicizzazione iniziale a freddo**: ~0,4–1,2 s su più thread worker.
- **Riapertura successiva del workspace**: < 15 ms per leggere TOC + `FileTable`, poi confronto di
  `(mtime, size)` in background per ricalcolare solo i file toccati mentre l'app era chiusa.

---

## 4. Aggiornamento incrementale senza riscritture continue

Riscrivere `.spx` a ogni salvataggio di un file sarebbe inutile. Usiamo un modello a **due livelli**
(base immutabile su disco + piccolo *overlay* in memoria):

1. **Base `.spx` su disco**: letta a pagine immutabili.
2. **`DirtyOverlay` in memoria** (alimentato da `boundary/system/fswatch.rs` e dalle operazioni di
   `explorer/file_ops.rs`):
   - mantiene `removed_or_dirty: HashSet<FileId>` (file vecchi da ignorare nelle risposte di `.spx`)
     e una piccola mappa in memoria con nuovi simboli, token e trigrammi dei soli file modificati o
     creati nella sessione;
   - ogni query interroga `(Risultati(.spx) \ removed_or_dirty) ∪ Risultati(DirtyOverlay)`, mentre
     per i file con **modifiche non salvate nell'editor** usa direttamente il `Buffer` in memoria.
3. **Compattazione pigra**: quando i file in `DirtyOverlay` superano una soglia (es. 64 file) oppure
   dopo 60 s di inattività (e alla chiusura pulita del workspace se sporco), un thread in background
   fonde base + overlay e sostituisce atomicamente `.spx`.

---

## 4-bis. Ricerca nei file non salvati

«Non salvato» copre tre casi, tutti cercati **in memoria** e sempre prioritari sulla copia su disco:

| Caso | Esempio | Percorso usato nei risultati |
|---|---|---|
| File su disco con modifiche non salvate | `editor.rs` modificato e non salvato | percorso reale (il file su disco viene **escluso** dalla scansione) |
| Documento senza file | console REST/SOAP/SQL momentanee (`entity/console.rs`) | percorso virtuale della console, titolo «Console SQL 1» |
| File creato ma non ancora scritto | eventuale «Nuovo file» non salvato | percorso virtuale |

Regole:

1. **Istantanea dei buffer (`UnsavedSet`)**: a ogni avvio di ricerca il thread UI passa ai worker un
   `Vec<UnsavedDoc { key: TabKey, path, lang, version: u64, text: Arc<str> }>` dei documenti sporchi
   **del workspace della ricerca**. Il `text: Arc<str>` è ricavato dal `Buffer` e **memorizzato per
   `version`**: si copia solo se il buffer è cambiato dall'ultima istantanea, quindi aprire il popup
   o premere un tasto non ricopia megabyte di testo. Nessun lock condiviso fra editor e worker.
2. **Precedenza**: per ogni `path` presente in `UnsavedSet` la verifica usa il testo in memoria e
   **mai** il file su disco né le voci `.spx`/`DirtyOverlay` di quel file (che sono trattate come
   `removed_or_dirty`). Così un simbolo cancellato e non salvato non compare, e uno appena scritto sì.
3. **Candidati**: i documenti non salvati sono **sempre** candidati (sono pochi): niente trigrammi
   né `IdIndex` per loro, si verifica direttamente il testo (anche in *dumb mode*).
4. **`Ctrl+Click`**: definizioni e usage dei buffer non salvati si estraggono al volo con
   `entity/index/symbols.rs` sul testo in memoria e si uniscono a quelli dell'indice.
5. **Cerca file (doppio `Shift`)**: le console momentanee e i file non salvati compaiono nell'elenco
   con un'etichetta «non salvato»; `Invio` attiva la loro tab.
6. **Anteprima e salto**: riga e colonna si calcolano sul testo in memoria; aprire un risultato porta
   alla tab già aperta, non rilegge il disco. Se il buffer cambia dopo la ricerca, il salto
   ripiega sulla riga più vicina (stessa regola dei risultati su disco cambiati nel frattempo).

---

## 4-ter. Un indice per workspace

Ogni workspace (`control/workspace.rs`) ha **il suo indice**, indipendente dagli altri:

1. **Chiave**: `sha256(percorso canonico della cartella del workspace)` → `<hash16>.spx`. Un worktree
   ha la sua cartella e quindi il suo indice. Due workspace sulla **stessa cartella** condividono lo
   stesso indice (un solo `.spx`, un solo thread, conteggio dei riferimenti).
2. **`IndexRegistry`** (`boundary/system/workspace_index.rs`): mappa `root → Arc<WorkspaceIndex>`
   con stato per workspace (`Assente`, `Scoperta`, `Costruzione { fatti, totali }`, `Pronto`,
   `Aggiornamento`, `Errore`). La UI chiede sempre `registry.get(workspace_attivo)`; ogni ricerca,
   popup e `Ctrl+Click` usa solo l'indice **del workspace in cui nasce** (il workspace attivo, o
   quello del file per il `Ctrl+Click`) e non mescola mai risultati fra workspace.
3. **Ciclo di vita**:
   - **apertura/creazione/selezione** di un workspace → `registry.ensure(root)`: se il `.spx` c'è
     si carica la TOC in background e si riconciliano `(mtime, size)`; se non c'è parte la prima
     indicizzazione in background;
   - **workspace attivo**: `fswatch` (oggi un solo `Monitor` sulla radice dell'albero) alimenta il
     `DirtyOverlay` del suo indice; al cambio di workspace il `Monitor` passa alla nuova radice;
   - **workspace non attivo**: nessun watcher; al ritorno si fa una riconciliazione veloce
     `(mtime, size)` in background (stessa della riapertura) mentre le ricerche partono subito;
   - **RAM**: un indice non attivo da più di 10 secondi (senza lavori) scarica TOC e tabella file
     (resta solo il `.spx` su disco); si ricarica in background quando serve, senza riconciliazione
     se il workspace è stato lasciato da meno di 3 minuti (aggiornamento del 2026-12-18, prima
     erano 10 minuti; vedi ARCHITETTURA.md);
   - **chiusura del workspace**: compattazione dell'overlay se sporco, poi rilascio; il `.spx` resta
     per la prossima apertura. Pulizia pigra della cartella `index\`: file non usati da 30 giorni o
     di workspace non più esistenti.
4. **Priorità e concorrenza**: un solo lavoro pesante (prima indicizzazione o ricostruzione) alla
   volta per tutta l'app, con precedenza al workspace attivo; gli altri restano in coda. Cambiando
   workspace a metà costruzione, quella in corso **continua** (non si butta il lavoro) ma cede la
   precedenza alla prossima pagina di file del nuovo workspace attivo se non indicizzato.
5. **Persistenza**: nessun campo nuovo obbligatorio nel documento dei workspace; la chiave è derivata
   dalla cartella. Opzionale in config: `index.enabled` (globale) e cartelle escluse per workspace.

---

## 4-quater. Indicizzazione non bloccante e *dumb mode*

**Regola d'oro: il thread della UI non fa mai I/O dell'indice e non aspetta mai l'indicizzatore.**

1. **Thread**: un thread coordinatore per l'app (`index-coord`) più un piccolo pool di worker
   (`min(4, core/2)`), avviati con priorità bassa (`THREAD_MODE_BACKGROUND_BEGIN` su Windows: anche
   l'I/O su disco va a priorità bassa, così terminali ed editor restano reattivi). Le ricerche
   interattive usano un pool separato a priorità normale, per non mettersi in coda dietro
   l'indicizzazione.
2. **Pubblicazione senza lock lunghi**: lo stato leggibile è un `Arc<Snapshot>` dietro un
   `Mutex<Arc<_>>` tenuto solo per il tempo di clonare l'`Arc` (nanosecondi); l'indicizzatore
   costruisce il nuovo `Snapshot` fuori dal lock e lo **scambia** a fine lavoro (o ogni ~2000 file
   per l'elenco parziale). Notifica alla UI con `Wake::Index`, raggruppata a ≥ 100 ms.
3. **Interrompibile**: `AtomicBool` di annullamento per workspace (chiusura workspace, uscita
   dall'app, cambio di formato). All'uscita dall'app non si aspetta il thread: si scarta il
   `.spx.tmp` (la scrittura è atomica, un indice a metà non esiste mai).
4. **Avanzamento**: barra di stato «Indicizzazione *nome-workspace*… 3 412 / 10 020» con piccolo
   spinner; click → nessuna azione modale, solo tooltip con dettagli. Nessun popup, nessuna attesa.
5. **Fasi** (ognuna utile da sola):
   1. **Scoperta** (`git ls-files` o visita) → elenco file pubblicato subito: il doppio `Shift`
      funziona dopo poche centinaia di ms anche su progetti grandi, anche a metà della fase 2;
   2. **Costruzione** di simboli, `IdIndex` e trigrammi a lotti;
   3. **Scrittura** del `.spx` su `.tmp` + `rename`, poi passaggio a `Pronto`.
6. ***Dumb mode*** (stato diverso da `Pronto`): tutto resta usabile, cambia solo la strategia:

   | Funzione | Con indice pronto | In *dumb mode* |
   |---|---|---|
   | Cerca file (doppio `Shift`) | tabella file del `.spx` | elenco della fase di scoperta (parziale finché arriva, aggiornato dal vivo) |
   | Cerca nei file | candidati da trigrammi/`IdIndex` + verifica | **scansione diretta in parallelo** di tutti i file non binari (stesso motore di verifica), con nota «indice in costruzione: ricerca completa ma più lenta» |
   | `Ctrl+Click` definizione | `SymbolTable` | scansione parallela a parola intera dei soli file con lo stesso linguaggio + `symbols.rs` sulle righe trovate; popup con «ricerca…» in streaming, annullabile con `Esc` |
   | `Ctrl+Click` usage | `IdIndex` + verifica | come sopra, raccogliendo le occorrenze `CODE` |
   | File non salvati | sempre in memoria | sempre in memoria (invariato) |

   Il risultato in *dumb mode* è **esatto** quanto quello con indice (la verifica è la stessa): cambia
   solo il tempo. Quando l'indice diventa `Pronto` durante una ricerca, quella in corso finisce come è
   partita; la successiva usa l'indice.
7. **Riconciliazione all'apertura** (indice già su disco): l'indice vecchio si usa **subito** (non è
   *dumb mode*); i file con `(mtime, size)` diversi finiscono nel `DirtyOverlay` e fino al loro
   ricalcolo sono trattati come candidati sempre presenti (verifica diretta), quindi i risultati
   restano esatti.

---

## 5. Flussi dei tre casi d'uso

### A. Cerca file (doppio `Shift`)

1. `entity/index/double_shift.rs`: macchina a stati pura sull'ora dell'evento (`Event::KeyDown` /
   `Event::KeyUp` di Shift entro 300 ms; qualunque altro tasto, autorepeat, click o rotella azzera).
   Associata anche all'azione rimappabile `find-file` in `[keys]`.
2. `entity/index/fuzzy.rs`: punteggio in stile IntelliJ `MinusculeMatcher` sopra il buffer piatto
   dei percorsi in memoria:
   - lettere in ordine; `/` nella query vincola il segmento di cartella; spazi separano più token;
   - bonus per corrispondenza nel **nome del file**, inizi parola (dopo `/`, `_`, `-`, `.`), gobbe
     `CamelCase`, caratteri consecutivi e percorsi più corti;
   - restituisce i primi 100 risultati con le posizioni dei caratteri da evidenziare.
3. `boundary/ui/file_finder.rs`: popup centrato sul modello di `ui/launcher.rs` (icona tipo file,
   nome con match evidenziati, cartella attenuata, contatore in basso). `Invio` apre la tab nell'editor.

### B. Cerca nei file («Find in Path»)

0. **Modalità di ricerca** (combinabili, stesse levette e tasti della barra `Ctrl+F`, ricordate per
   la sessione; la verifica usa sempre `entity::text::search::{Opts, Searcher}`, `regex-lite` a
   tempo lineare):

   | Modalità | Significato | Filtro candidati dall'indice |
   |---|---|---|
   | **Sottostringa** (predefinita, nessuna levetta) | testo letterale ovunque nella riga, maiuscole = minuscole | trigrammi case-folded della query (≥ 3 caratteri), altrimenti tutti i file |
   | **Maiuscole/minuscole** `Alt+C` | come sopra ma esatto sulle maiuscole | gli stessi trigrammi case-folded (filtro valido: un'occorrenza esatta è anche case-folded); l'esattezza la dà la verifica |
   | **Parola intera** `Alt+W` | confini su lettere, cifre e `_` (Unicode) | gli stessi trigrammi della sottostringa. **Non** l'`IdIndex` (corretto nell'ondata 2): contiene solo gli identificatori del codice e perderebbe le parole nei commenti, nelle stringhe e le parole chiave; l'`IdIndex` serve solo al `Ctrl+Click` |
   | **Espressione regolare** `Alt+R` | sintassi `regex-lite`; con `Alt+C` spenta case-insensitive, con `Alt+W` avvolta nei confini di parola | formula `AND`/`OR` di trigrammi obbligatori (Russ Cox); regex senza letterali utili → tutti i file |

   Regex non valida: messaggio in rosso nel popup («regex non valida»), nessuna ricerca, nessun
   blocco. Le corrispondenze vuote (`^`, `a*`) si saltano come nell'editor. Le stesse modalità
   valgono per buffer non salvati e per il *dumb mode*: cambia solo la scelta dei candidati.
   La selezione dei candidati per modalità è una funzione pura (`entity/index/plan.rs`), testata
   contro una scansione completa (stessi risultati su un corpus di prova, per ogni combinazione
   delle 4 modalità: zero falsi negativi).

1. **Selezione dei candidati**:
   - `entity/index/trigram.rs` compila la query (o l'espressione regolare) in una
     **formula booleana `AND`/`OR` di trigrammi obbligatori** (algoritmo di Russ Cox) e interseca i
     relativi `bucket_id` nella sezione `BucketTrigrams`, espandendo ciascun bucket superstite nei
     suoi ≤ 8 `file_id`;
   - se la query ha `< 3` caratteri o una regex priva di trigrammi fissi (es. `^\d+$`), oppure se
     l'indice iniziale sta ancora costruendo (*dumb mode*, §4-quater), i candidati sono tutti i file
     non binari del workspace;
   - in ogni caso si aggiungono i file del `DirtyOverlay` non ancora ricalcolati e tutti i documenti
     non salvati (§4-bis), e si tolgono dai risultati su disco i file presenti in `UnsavedSet`.
2. **Verifica esatta in parallelo e streaming**:
   - un contatore atomico `generation: AtomicU64` interrompe subito i worker al tasto successivo;
   - per i candidati aperti e sporchi nell'editor si scansiona la copia del `Buffer`; per gli altri
     si legge il file in un buffer riusato da 64 KB per thread, scartando i binari (`\0` nei primi
     8 KB) e i file oltre una soglia (es. 4 MB);
   - **prefiltro sul file intero**: se dalla query si estrae una sottostringa esatta (o ASCII
     case-folded), si controlla prima il blocco intero senza dividerlo in righe; solo i file che la
     contengono passano riga per riga in `entity::text::search::Searcher` (`regex-lite`);
   - i risultati arrivano alla UI a lotti ogni ~25 ms (`Wake::Search`) fino a `MAX_MATCHES`.
3. **UI (`boundary/ui/text_finder.rs`)**: popup ampio in stile «Find in Path» con campo di ricerca,
   pulsanti `Alt+W` / `Alt+C` / `Alt+R`, filtro file opzionale (`*.rs`, `src/`), lista scorrevole
   dei risultati raggruppati per file in alto e **riquadro di anteprima evidenziata** in basso;
   `Invio` o doppio click apre il file alla riga/colonna esatta.

### C. `Ctrl+Click` nell'editor (Definizioni e Usage su estensioni note)

1. **Estrazione simboli (`entity/index/symbols.rs`) sopra `syntax::highlight`**:
   - scorre riga per riga con `syntax::highlight(lang, line, state)` ignorando `Tok::Comment`,
     `Tok::Str` e `Tok::Num`;
   - classifica un identificatore come **definizione (`DEF` + `SymbolKind`)** quando segue le parole
     chiave dichiarative del linguaggio:
     - **Rust**: `fn`, `struct`, `enum`, `trait`, `type`, `const`, `static`, `mod`, `macro_rules!`
     - **Python**: `def`, `class`
     - **JS/TS**: `function`, `class`, `interface`, `type`, `enum`, e `const`/`let`/`var` dichiarativi
     - **C/C++/C#/Java/Kotlin**: `class`, `struct`, `interface`, `enum`, `record`, `fun`, `def` e
       firme di metodo/funzione fuori da `if`/`for`/`while`/`switch`/`return`
     - **Go**: `func` (saltando l'eventuale receiver `(r *T)`), `type`
     - **PowerShell / Shell**: `function`, `filter` o `nome()`
     - **SQL**: `CREATE [OR REPLACE] TABLE|VIEW|FUNCTION|PROCEDURE|PACKAGE|TRIGGER|TYPE`
   - tutti gli altri identificatori non-keyword producono `CODE` nell'`IdIndex`.
2. **Interazione nell'editor** (`explorer/editor.rs` + `explorer/symbol_popup.rs`, stesso schema già
   usato per `sql_table_popup.rs`):
   - con `Ctrl` premuto, l'identificatore di codice sotto il cursore si sottolinea e mostra il
     cursore a manina;
   - al `Ctrl+Click` sull'identificatore `X` in `(file_corrente, riga_corrente)`:
     1. cerca `X` in `SymbolTable` (+ buffer aperti modificati);
     2. se `(file_corrente, riga_corrente)` **non** è già una definizione di `X`:
        - **1 definizione trovata** → apre direttamente quel file alla riga e colonna della definizione;
        - **più definizioni trovate** → apre `symbol_popup.rs` con l'elenco delle definizioni;
     3. se `(file_corrente, riga_corrente)` **è già una definizione di `X`** (o se non esiste alcuna
        definizione nota ma esistono usi):
        - interroga `IdIndex` per `X` con bit `CODE`, scansiona in pochi millisecondi solo quei
          `file_id` (escludendo commenti e stringhe tramite `syntax.rs`) e apre `symbol_popup.rs`
          con tutti gli **usage** cliccabili e anteprima di riga.

---

## 6. Collocazione nei livelli (`ARCHITETTURA.md`)

Nessuna violazione di `scripts/check-layers.ps1`. Il motore è diviso in più file **apposta**: ogni
file ha un solo proprietario per ondata (§7), così più agenti lavorano insieme senza conflitti.

```text
src/
├── entity/
│   ├── text/buffer.rs       + `Buffer::snapshot() -> (version, Arc<str>)` memorizzato per versione
│   └── index/
│       ├── mod.rs           tipi comuni e contratti (FileId, SymbolKind, DefLoc, Hit, UnsavedDoc,
│       │                    IndexState, Progress, FileFacts) — scritto nell'ondata 0
│       ├── codec.rs         varint LEB128, zigzag, front-coding, delta/bitset
│       ├── spx.rs           scrittura e lettura a pagine compresse del formato .spx (in &[u8]/Read+Seek)
│       ├── symbols.rs       estrazione DEF e token CODE sopra entity::text::syntax
│       ├── trigram.rs       estrazione trigrammi e algebra booleana da testo/regex
│       ├── facts.rs         FileFacts di un file (simboli + id + trigrammi), usato da builder e overlay
│       ├── plan.rs          scelta dei candidati per modalità (§5.B.0) + unione base/overlay/non salvati
│       ├── lifecycle.rs     politica pura per workspace: stati, coda e priorità, scarico dopo 10 s,
│       │                    conteggio riferimenti, pulizia dei .spx vecchi
│       ├── fuzzy.rs         matcher a salti CamelCase / percorsi per Cerca file
│       └── double_shift.rs  macchina a stati pura per il doppio Shift
├── control/
│   ├── input.rs             Wake::Index / Wake::Search
│   ├── keymap (entity)      azioni `find-file`, `find-in-files`
│   └── app/
│       ├── index_glue.rs        workspace ↔ IndexRegistry, fswatch → overlay, barra di stato
│       ├── file_finder_glue.rs  doppio Shift e popup Cerca file
│       ├── text_finder_glue.rs  popup Cerca nei file, UnsavedSet, streaming
│       └── symbol_glue.rs       Ctrl+hover / Ctrl+Click su simboli
└── boundary/
    ├── platform/win32/os.rs     + priorità bassa del thread (THREAD_MODE_BACKGROUND_BEGIN/END)
    ├── system/index/
    │   ├── mod.rs           IndexRegistry (un indice per workspace), Snapshot pubblicato via Arc
    │   ├── store.rs         percorsi %LOCALAPPDATA%\spritzer\index\<hash>.spx, lettura pagine, pulizia
    │   ├── discover.rs      git ls-files / visita filtrata da HIDDEN, elenco file a lotti
    │   ├── builder.rs       prima indicizzazione e compattazione su thread a bassa priorità, .tmp + rename
    │   ├── overlay.rs       DirtyOverlay, riconciliazione (mtime, size), collegamento a fswatch
    │   └── search.rs        verifica parallela interrompibile (pool a priorità normale), streaming,
    │                        ripiego in dumb mode, ricerca definizioni/usage
    └── ui/
        ├── file_finder.rs          popup centrato «Cerca file» (doppio Shift)
        ├── text_finder.rs          popup «Cerca nei file» con levette, streaming e anteprima
        └── explorer/
            └── symbol_popup.rs     popup definizioni / usage per Ctrl+Click nell'editor
```

Dipendenze Cargo:
- **Nessuna dipendenza nuova per l'indice `.spx`** (`flate2` e `sha2` sono già in `Cargo.toml`).
- Opzionale (consigliata, ~30 KB di puro Rust senza dipendenze, SIMD SSE2/AVX2 + ARM64 NEON):
  crate `memchr` per accelerare il prefiltro sui file candidati e il salto dei binari.

---

## 7. Piano di implementazione a ondate (parallelizzato)

Regole comuni (da [CLAUDE.md](../../CLAUDE.md)): ogni ondata compila, ha i suoi test e passa
`scripts/check-layers.ps1`; le voci di [features/FEATURES.md](../../features/FEATURES.md) si barrano a lavoro finito con
`(da verificare)`. Agenti **Sonnet** per i compiti ben delimitati, modello principale per contratti,
motore di ricerca e integrazione trasversale. Agenti paralleli in **worktree creati dal branch
corrente** (non da `main`), file riportati a fine riga LF; ogni agente tocca **solo i file che
possiede** nell'ondata (i `mod.rs` e i punti di aggancio li scrive l'ondata 0).

### Grafo delle dipendenze

```text
Ondata 0 (contratti, sequenziale)
   │
   ├──► Ondata 1: 1a codec+spx │ 1b symbols │ 1c trigram │ 1d fuzzy+double_shift │ 1e plan+lifecycle
   │              1f snapshot buffer + priorità thread │ 1g UI file_finder │ 1h UI text_finder │ 1i UI symbol_popup
   │                      (9 agenti in parallelo, file disgiunti)
   │
   ├──► Ondata 2: 2a store+discover │ 2b builder+facts │ 2c overlay │ 2d search + registry
   │                      (4 agenti in parallelo; dipendono da 1a–1f)
   │
   ├──► Ondata 3: 3a index_glue │ 3b file_finder_glue │ 3c text_finder_glue │ 3d symbol_glue + editor
   │                      (4 agenti in parallelo; dipendono da ondata 2 e da 1g–1i)
   │
   └──► Ondata 4: misure, prove di non-blocco, ARCHITETTURA.md, features/FEATURES.md (sequenziale)
```

Percorso critico: 0 → 1a/1b/1c → 2b/2d → 3c/3d → 4. Le UI (1g–1i) non stanno sul percorso critico:
si scrivono contro i tipi dell'ondata 0 con dati finti nei test.

### Ondata 0 — Contratti e scheletro (sequenziale, modello principale, ~mezza giornata)
- `entity/index/mod.rs` con tutti i tipi condivisi e le firme pubbliche di ogni modulo (corpi
  minimi che compilano e restituiscono vuoto), registrazione di tutti i `mod`.
- `boundary/system/index/mod.rs`: API di `IndexRegistry` (`ensure(root)`, `get(root) ->
  Arc<Snapshot>`, `state(root)`, `release(root)`, `search(root, query, opts, unsaved) ->
  SearchHandle`, `definitions`/`usages`) e i file vuoti dei sotto-moduli.
- `Wake::Index`, `Wake::Search`; azioni `find-file` e `find-in-files` nella keymap; file glue vuoti
  in `control/app/` già chiamati dai punti giusti di `app.rs` (apertura/cambio/chiusura workspace,
  tasti, eventi `Wake`), così l'ondata 3 non tocca `app.rs`.
- Voci in [features/FEATURES.md](../../features/FEATURES.md) (fatto con questo piano). Commit dello scheletro prima di
  creare i worktree.

**Stato (2026-12-17): fatta.** Compila, 649 test passati, `check-layers` ok, nessun avviso nuovo di
clippy. Cosa c'è e cosa cambia rispetto a sopra:
- `entity/index/`: tipi condivisi in `mod.rs` (`FileId`, `SymbolKind` con byte stabile, `lang_to_u8`,
  `FileEntry`, `Def`, `DefLoc`, `FileFacts`, `UnsavedDoc`, `Origin`, `Hit`, `IndexState` con
  `is_dumb`/`busy`, costanti `CTX_*`, `FORMAT_VERSION`, `BUCKET_SHIFT`, `MAX_FILE_BYTES`) e firme di
  `codec`, `spx` (`SpxData`, `write`, `verify`, `SpxReader` con `defs`/`ids`/`trigram`/`read_all`),
  `symbols` (`Token`, `extract`, `ident_at`, `has_symbols`), `trigram` (`Query`, `of_text`, `plan`,
  `eval`), `facts`, `fuzzy` (`Match`, `score`, `rank`), `double_shift` (`Input`, `feed`), `plan`
  (tratto `Lookup`, `Candidates`, `Request`, `candidates`, `is_identifier`), `lifecycle`
  (`Input`/`Action`/`Policy::feed`, `same_root`).
- `boundary/system/index/`: API del registro in `mod.rs` (`IndexRegistry::{new, sync, snapshot,
  state, on_fs_changes, search, symbols, shutdown}`, `Snapshot`, `SearchRequest`, `SymbolRequest`,
  `SymbolQuery`, `Found`, `Batch`, `SearchHandle::{take, cancel}`) e firme di `store`, `discover`,
  `builder`, `overlay`; `search.rs` vuoto (è dell'agente 2d).
- UI: `file_finder.rs` (`FileFinder`, `FinderItem`, `FinderEvent`), `text_finder.rs` (`TextFinder`,
  `TextFinderEvent`), `explorer/symbol_popup.rs` (`SymbolPopup`, `SymbolPopupEvent`), quest'ultimo
  `pub` perché lo possiede `control/app/symbol_glue.rs` e non l'explorer.
- `control/app/`: in più rispetto al piano un **`finder_hooks.rs`** che smista tutti gli eventi
  (tasti, caratteri, click, movimento, rotella, cursore, ritagli sopra il browser, `Wake::Index` e
  `Wake::Search`, disegno) ai quattro file glue. `app.rs` chiama solo `finders_*`, `index_sync`
  (all'inizio di `paint`), `index_fs_tick` (timer dei cambiamenti sul disco), `index_badge` e
  `index_glue::draw` (barra di stato). Le funzioni glue chiamano `invalidate` da sole; il click
  arriva a `sym_mouse_down` **prima** dell'explorer.
- `Wake::Index`/`Wake::Search` (anche nei codici di `window.rs`), azioni `find-file` (senza tasto:
  doppio `Shift`) e `find-in-files` (`Ctrl+Alt+F`), gestite prima dell'editor.
- **Già fatto** dall'agente 1f: `os::set_background_priority` (`THREAD_MODE_BACKGROUND_BEGIN/END`;
  nell'ondata 4 diventata `os::set_low_priority`, solo CPU: vedi «Stato ondate 3 e 4»).
  Resta a 1f solo `Buffer::snapshot(&mut self)` (firma `&mut` per poter memorizzare il testo).
- Nota per 3a: `self.fswatch` osserva la radice dell'albero (cartella del pane attivo, anche una
  sottocartella): l'indice deve tenere un suo `Monitor` sulla cartella del workspace.
- Tutti gli stub hanno `#![allow(dead_code, unused_variables)]` (o `#[allow]` puntuali): si tolgono
  nell'ondata 4.

### Ondata 1 — Mattoni puri e UI (9 agenti Sonnet in parallelo)
| Agente | File posseduti | Contenuto | Test |
|---|---|---|---|
| **1a** | `entity/index/{codec,spx}.rs` | varint, zigzag, front-coding, posting `(delta<<2)\|ctx`, bucket `delta/bitset`; scrittore/lettore `.spx` a pagine DEFLATE 64 KB, TOC sparsa, SHA-256 | round-trip in memoria, corruzione, versione, rapporto di compressione |
| **1b** | `entity/index/symbols.rs` | `DEF`/`CODE` sopra `syntax.rs` per Rust, Python, JS/TS, C#/Java/Kotlin, C/C++, Go, PowerShell/Shell, SQL | un test per linguaggio; commenti e stringhe esclusi |
| **1c** | `entity/index/trigram.rs` | trigrammi case-folded di testo; formula `AND`/`OR` da query e regex (Russ Cox); intersezione di bucket | nessun falso negativo contro scansione su corpus |
| **1d** | `entity/index/{fuzzy,double_shift}.rs` | matcher a salti con posizioni evidenziate; doppio Shift (300 ms, reset su altri tasti/autorepeat/click) | casi limite, ordinamento |
| **1e** | `entity/index/{plan,lifecycle}.rs` | candidati per le 4 modalità (§5.B.0) + unione base \ dirty ∪ overlay ∪ non salvati; politica per workspace (stati, priorità all'attivo, un solo lavoro pesante, scarico dopo 10 min (poi 45 s, poi 10 s), refcount, pulizia 30 giorni) | tabella modalità × combinazioni; sequenze di eventi del ciclo di vita |
| **1f** | `entity/text/buffer.rs`, `boundary/platform/win32/os.rs` | `Buffer::snapshot()` con `Arc<str>` memorizzato per `version`; `set_background_priority(bool)` del thread corrente | nessuna copia se la versione non cambia |
| **1g** | `boundary/ui/file_finder.rs` | popup centrato sul modello di `launcher.rs`, evidenziazione, etichetta «non salvato», elenco parziale in *dumb mode* | disposizione e tasti con dati finti |
| **1h** | `boundary/ui/text_finder.rs` | campo, levette `Alt+C`/`Alt+W`/`Alt+R` (stesse icone di `Ctrl+F`), filtro file, risultati per file, anteprima, «regex non valida», nota *dumb mode* | idem |
| **1i** | `boundary/ui/explorer/symbol_popup.rs` | popup definizioni/usage nel tema (schema di `sql_table_popup.rs`), «ricerca…» in streaming | idem |

### Ondata 2 — Motore in background (4 agenti in parallelo; 2d al modello principale)
| Agente | File posseduti | Contenuto |
|---|---|---|
| **2a** (Sonnet) | `system/index/{store,discover}.rs` | percorsi e hash del workspace, lettura pagine `Read+Seek`, pulizia; scoperta con `git ls-files` e fallback, pubblicazione a lotti |
| **2b** (Sonnet) | `system/index/builder.rs`, `entity/index/facts.rs` | prima indicizzazione su thread a bassa priorità, annullabile, avanzamento, `.tmp` + `rename`; compattazione base + overlay |
| **2c** (Sonnet) | `system/index/overlay.rs` | `DirtyOverlay` da `fswatch::Changes`, riconciliazione `(mtime, size)` all'apertura e al ritorno sul workspace, soglie di compattazione |
| **2d** (principale) | `system/index/{mod,search}.rs` | `IndexRegistry` per workspace con `Arc<Snapshot>` scambiato senza lock lunghi; ricerca parallela interrompibile (`generation`), streaming a lotti ogni 25 ms, precedenza dei non salvati, ripiego *dumb mode* per testo, definizioni e usage |

Test di ondata: costruzione e ricerca su una cartella temporanea; **test di non-blocco**: con una
costruzione in corso su 10 000 file finti, `registry.get`/`state`/`search` rispondono sempre entro
1 ms sul thread chiamante; risultati in *dumb mode* identici a quelli con indice pronto.

**Stato ondate 1 e 2 (2026-12-17): fatte.** 761 test passati, `check-layers` ok. Gli agenti
hanno lavorato nello stesso worktree (`spritzer-ricerca`, una sola cartella di build: 7 GB di disco
liberi non bastavano per una per agente), ognuno sui suoi file. Scelte e differenze dal piano:
- **Parola intera** usa i trigrammi, non l'`IdIndex` (vedi §5.B.0): errore del piano trovato da 2d.
- `store::cleanup` non cancella gli indici di cartelle sparite (un'unità di rete scollegata farebbe
  perdere l'indice): scadono comunque dopo 30 giorni senza uso.
- `builder::merge` riporta i trigrammi dei file invariati a livello di bucket: dopo molte
  compattazioni il filtro diventa più largo (mai risultati persi). Ondata 4: ricostruzione completa
  periodica (es. ogni N compattazioni).
- `.spx`: SHA-256 controllato solo da `spx::verify`, non all'apertura; compressione misurata 3,9×
  su dati sintetici (da misurare su codice vero nell'ondata 4).
- Registro (2d): `with_dir` per i test, `Drop` che annulla senza `join`; chiave delle cartelle solo
  testuale (due grafie della stessa cartella = due voci, stesso `.spx`); alla chiusura di un
  workspace l'overlay sporco non si compatta (si riconcilia alla riapertura). Misure di non-blocco
  con 4000 file in costruzione: p95 `sync` 16 µs, `state` 56 µs, `snapshot` 8 µs, `search` 0,29 ms.
- Aggiunti dal coordinatore per l'ondata 3: `Explorer::open_at(path, riga, inizio, fine)`,
  `Explorer::unsaved_docs(root)` (`explorer/search_hooks.rs`) ed `Editor::reveal_block`.
- UI: Backspace in Cerca file passa da `key`, in Cerca nei file da `char` (come il launcher):
  da uniformare nell'ondata 3.

### Ondata 3 — Integrazione (4 agenti in parallelo, uno per file glue; 3c e 3d al modello principale)
| Agente | File posseduti | Contenuto |
|---|---|---|
| **3a** (Sonnet) | `control/app/index_glue.rs` | `ensure`/`release` su apertura, cambio e chiusura dei workspace; `fswatch` all'indice del workspace attivo; barra di stato «Indicizzazione… N/M» |
| **3b** (Sonnet) | `control/app/file_finder_glue.rs` | doppio Shift + `find-file`, file del workspace attivo + non salvati, apertura/attivazione tab |
| **3c** (principale) | `control/app/text_finder_glue.rs` | `find-in-files`, `UnsavedSet` dei documenti del workspace, avvio/annullamento ricerche, `Wake::Search`, salto a riga/colonna |
| **3d** (principale) | `control/app/symbol_glue.rs`, `boundary/ui/explorer/editor.rs` | `Ctrl+hover` sui simboli (accanto al link SQL esistente, senza rompere `Ctrl+click` sulle tabelle), salto a definizione unica, popup multipli/usage, buffer non salvati inclusi |

### Ondata 4 — Verifica e chiusura (sequenziale)
- Misure su questo repository e su un progetto grande (~10 000 file): dimensione `.spx`, tempo della
  prima indicizzazione, RAM a riposo per workspace, latenza delle ricerche; nessun frame UI oltre
  16 ms durante l'indicizzazione (scrittura e cambio workspace inclusi).
- Prove con più workspace aperti (anche due sulla stessa cartella e un worktree), chiusura a metà
  indicizzazione, uscita dall'app a metà scrittura, file non salvati e console momentanee.
- `cargo clippy`, `scripts/check-layers.ps1`, build ARM64; aggiornamento di [ARCHITETTURA.md](../ARCHITETTURA.md)
  (scelte e misure) e spunta delle voci in [features/FEATURES.md](../../features/FEATURES.md) con `(da verificare)`.

**Stato ondate 3 e 4 (2026-12-18): fatte.** 778 test passati, clippy senza avvisi nei file della
ricerca, `check-layers` ok. Ondata 3 come da tabella sopra. Ondata 4:
- Rifiniture: anteprima di Cerca nei file con la riga accorciata (evidenza spostata di
  `line_offset`), testi inglesi, tolti gli `allow(dead_code)` dello scheletro e le API mai usate
  (`Lookup::has_symbols`/`ids`, `Snapshot.root`, `UnsavedDoc.version`), `Explorer::open_doc`
  (Cerca file riprende anche una console messa da parte).
- **Antivirus**: sulla macchina di sviluppo (Defender, Defender for Endpoint, Tanium) la prima
  apertura di un file costa ~100-350 ms (la scansione avviene dentro `CreateFile`; la lettura del
  contenuto è trascurabile), la seconda ~1 ms finché il file resta nella cache dell'antivirus, che
  non tiene 80 000 file. È il limite della prima indicizzazione (accettato: non blocca nulla) e
  della verifica dei candidati. IntelliJ paga lo stesso costo; sembra più veloce perché riusa gli
  indici e propone le esclusioni di Defender.
- Ottimizzazioni misurate: (1) priorità solo di CPU (`os::set_low_priority`,
  `THREAD_PRIORITY_BELOW_NORMAL`) al posto di `THREAD_MODE_BACKGROUND_BEGIN`, che con l'I/O «molto
  bassa» era 2,6× più lenta a sistema fermo e quasi ferma (0,08 file/s) con una build in corso;
  (2) i binari per estensione (`facts::binary_ext`: immagini, archivi, `.class`, `.jasper`…) non
  si aprono più (20 % dei file su un progetto Java); (3) 8 lettori invece di 4 (16-32 non
  rendono); (4) la scoperta prende `mtime`/`size` dall'elenco delle cartelle (`DirEntry`) invece di
  `fs::metadata` per file, che su Windows apre il file: 85 s → 8 s su 105 000 file; (5)
  `discover_live` pubblica l'elenco solo quando raddoppia (prima: copia e ordinamento a ogni lotto,
  costo quadratico).
- **Pausa**: pulsante nella barra di stato accanto alla barra di avanzamento (percentuale); i
  lettori aspettano fra un file e l'altro, le ricerche restano complete. Non si ricorda fra un
  avvio e l'altro.
- Non fatto: ricostruzione completa periodica dopo molte compattazioni; un indice diretto (file →
  trigrammi, come IntelliJ) per aggiornare un file senza allargare il filtro dei bucket; prove a
  mano con più workspace, chiusura a metà, frame UI; build ARM64; RAM a riposo.

