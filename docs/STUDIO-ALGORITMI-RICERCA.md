# Studio: algoritmi di ricerca di occorrenze nei file di grandi progetti

Data: 2026-12-17. Documento di approfondimento teorico e ingegneristico a complemento di
[STUDIO-RICERCA-FILE.md](STUDIO-RICERCA-FILE.md), che definisce il disegno architetturale per
spritzer e il confronto tra IDE.

---

## Il compromesso fondamentale

Cercare un pattern $P$ di lunghezza $m$ dentro un corpus di file di dimensione totale $N$ (da poche
decine di MB fino a decine di GB) impone una scelta tra due famiglie di soluzioni:

1. **Scansione diretta (senza indice)**: non prepara nulla in anticipo; legge i byte dei file al
   momento della ricerca. Il tempo è inevitabilmente $\Omega(N)$ nel caso peggiore, ma con gli
   algoritmi giusti la costante moltiplicativa scende al limite della banda della RAM o dell'NVMe
   (diversi GB/s su più core), senza occupare memoria a riposo e senza mai restituire risultati
   obsoleti. È la strada di `ripgrep`, GNU `grep`, `git grep`, VS Code e Zed.
2. **Ricerca indicizzata**: costruisce e mantiene una struttura dati ausiliaria (in RAM o su disco)
   per rispondere in tempo sublineare rispetto a $N$ — idealmente proporzionale alla lunghezza
   della query $m$ più il numero di risultati $k$. Paga un costo di indicizzazione iniziale, spazio
   extra (dal 15% a 5× il sorgente) e complessità di invalidazione quando i file cambiano. È la
   strada di IntelliJ IDEA, Google Code Search, Zoekt/Sourcegraph, GitHub Blackbird e `livegrep`.

Nei motori reali le due famiglie **collaborano**: anche chi usa un indice quasi sempre lo sfrutta
come *filtro di candidati* e poi lancia un algoritmo di scansione diretta sui soli file superstiti.

---

## Parte 1 — Algoritmi di scansione diretta (senza indice)

### 1.1 Singola sottostringa: KMP, Boyer-Moore, Horspool e Two-Way

Il confronto ingenuo prova ad allineare il pattern $P$ a ogni posizione del testo $T$: costa
$O(N \cdot m)$ nel caso peggiore (es. cercare `aaaaab` in `aaaaaaaaaa…`) e legge ogni byte più
volte. Gli algoritmi classici eliminano il lavoro ripetuto in modi diversi:

#### Knuth-Morris-Pratt (KMP, 1977)

Precalcola in $O(m)$ una tabella dei **bordi propri** (*prefix function* $\pi$): per ogni prefisso
di $P$, indica la lunghezza del più lungo prefisso proprio che ne è anche suffisso. Quando il
confronto fallisce al carattere $j$, il testo **non torna mai indietro** e il pattern scorre in
avanti usando $\pi[j-1]$.

- **Pro**: garantisce $O(N + m)$ nel caso peggiore e lavora in streaming puro byte per byte.
- **Contro**: su codice sorgente o testo naturale non è il più veloce, perché ispeziona comunque
  *almeno una volta* ogni singolo byte del testo.

#### Boyer-Moore (1977) e Boyer-Moore-Horspool (1980)

L'intuizione decisiva di Boyer e Moore è **confrontare il pattern da destra verso sinistra** mentre
la finestra avanza da sinistra verso destra. Se l'ultimo carattere della finestra nel testo non
compare affatto in $P$, si può **saltare di colpo un blocco intero di $m$ byte** senza nemmeno
leggere i $m - 1$ byte intermedi:

```text
Testo:    fn calculate_layout(rect: Rect) -> usize
Finestra: [layout_box]          confronto da destra: 'c' (in "calculate") != 'x'
                                'c' non appare in "layout_box" -> salto di 10 byte!
Nuova:              [layout_box]
```

Boyer-Moore combina due tabelle di salto:

1. **Bad-character rule**: quanto spostare $P$ per allineare il byte sbagliato del testo con la sua
   ultima occorrenza in $P$ (tabella di 256 interi per byte ASCII/UTF-8).
2. **Good-suffix rule**: quanto spostare $P$ sapendo che il suffisso già verificato a destra dovrà
   ricomparire altrove in $P$.

**Boyer-Moore-Horspool (BMH)** elimina la *good-suffix rule* (complessa e con più diramazioni) e
calcola il salto sempre e solo sul byte allineato con la fine della finestra. Su testo e codice ha
meno istruzioni per iterazione e prestazioni medie sublineari **$O(N / m)$**: più lunga è la parola
cercata, più veloce corre la scansione. GNU `grep` ha usato storicamente una variante ottimizzata
di Boyer-Moore (*Commentz-Walter* / BMH con *guard byte*).

#### Two-Way (Crochemore-Perrin, 1991)

Fattorizza il pattern in due metà ($P = u \cdot v$) scegliendo un punto di taglio «critico» dove il
periodo locale coincide col periodo globale. Combina la velocità dei salti in avanti di Boyer-Moore
con la garanzia lineare di KMP:

- **Tempo**: $O(N)$ garantito nel caso peggiore.
- **Spazio**: **$O(1)$ costante** (nessuna tabella da allocare sul mucchio, nemmeno dipendente da
  $m$ o dall'alfabeto).

Per l'assenza di allocazioni e la resistenza a input malevoli è l'algoritmo scelto da `glibc`
(`memmem`/`strstr`), `musl` e dalla libreria standard di Rust (`str::find` come fallback).

---

### 1.2 Accelerazione hardware SIMD: `memchr`, byte rari e Teddy

Sulle CPU moderne (x86-64 con SSE2/AVX2, ARM64 con NEON) Boyer-Moore puro è spesso **battuto** da
algoritmi vettoriali. Il motivo è microarchitetturale:

- i salti di lunghezza variabile di Boyer-Moore causano *branch misprediction* nella pipeline della
  CPU (10–20 cicli di penalità ciascuna);
- un'istruzione SIMD confronta **16 byte (SSE2 / NEON) o 32 byte (AVX2)** in un solo ciclo di clock
  senza diramazioni.

#### `memchr` e l'euristica della coppia di byte rari (*Packed Pair*)

 È la tecnica usata dal crate Rust `memchr::memmem` (cuore di `ripgrep`):

1. Usa una tabella statica di frequenza empirica dei byte (es. spazio ` `, `e`, `t`, `a` sono
   comunissimi; `z`, `q`, `J`, `_`, `(` sono molto più rari).
2. Sceglie nel pattern i **due byte più rari** agli indici $i$ e $j$ (es. in `serialize_json` può
   scegliere `z` e `j`).
3. Carica due finestre di 32 byte dal testo sfasate di $j - i$, confronta tutti i 32 byte in
   parallelo contro `z` e contro `j`, e fa un `AND` bit a bit dei due risultati vettoriali:

```text
Vettore T[pos + i .. +32]  == 'z'  --> maschera 1: 00001000...00100000
Vettore T[pos + j .. +32]  == 'j'  --> maschera 2: 00000000...00100000
                                       AND:        00000000...00100000  (1 solo candidato in 32 byte!)
```

4. Se la maschera risultante è zero (il caso quasi universale), salta subito di 32 byte senza alcun
   branch interno. Solo per i bit a `1` esegue `memcmp` sul resto del pattern. Se un input
   artificiale produce troppi falsi positivi (es. `zzzzzzzz`), ripiega automaticamente su Two-Way
   per preservare $O(N)$ nel caso peggiore.

#### Teddy (SIMD multi-pattern)

Ideato da Andrew Gallant (*BurntSushi*) per `aho-corasick` e `ripgrep` (ispirato a * Hyperscan* di
Intel), **Teddy** estende il trucco SIMD a un piccolo insieme di stringhe (tipicamente da 2 a 64
letterali):

- spezza i primi 1–3 byte di ciascun pattern nei loro *nibble* (4 bit alti e 4 bit bassi, valori
  `0..15`);
- sfrutta l'istruzione di permutazione vettoriale (`pshufb` su x86, `tbl` su ARM NEON) come una
  **tabella di lookup parallela a 16 voci** eseguita su 16 o 32 byte contemporaneamente;
- ottiene in pochissime istruzioni una maschera dei byte dove inizia almeno uno dei pattern cercati,
  e verifica solo quelli.

Quando una regex contiene alternative come `error|warn|fatal|panic`, Teddy le cerca tutte insieme a
velocità vicine a una singola `memchr`.

---

### 1.3 Ricerca multi-pattern: Aho-Corasick (1975)

Quando i pattern da cercare simultaneamente diventano decine, centinaia o migliaia (oltre la
capienza delle maschere SIMD di Teddy), l'algoritmo di riferimento è **Aho-Corasick**:

1. Inserisce tutti i pattern in un **trie** (albero dei prefissi).
2. Aggiunge a ogni nodo un **failure link** (calcolato con una visita in ampiezza): se leggendo il
   carattere $c$ non esiste un arco in avanti nel trie, il failure link porta al nodo che
   rappresenta il **più lungo suffisso proprio** della stringa letta finora che sia anche prefisso
   di qualche pattern.
3. Volendo la massima velocità (a costo di più RAM), materializza tutte le transizioni in una
   matrice `stato × 256 byte`, trasformando il trie in un **DFA completo**.

Complessità: **$O(N + M + Z)$**, dove $N$ è la dimensione del file, $M$ la somma delle lunghezze
dei pattern e $Z$ il numero di occorrenze trovate. Il tempo di scansione di un file **non dipende
dal numero di parole cercate**: cercare 5 parole o 5.000 parole costa un solo accesso in tabella
per byte.

---

### 1.4 Espressioni regolari: Backtracking vs Thompson NFA e Lazy DFA

Nei motori di espressioni regolari esistono due scuole inconciliabili (rese celebri dalla serie di
articoli di Russ Cox):

#### 1. Backtracking ricorsivo (PCRE, Python `re`, JavaScript, Java, .NET)

Tratta la regex come un programma con punti di scelta: di fronte a `a|b` o `a+`, prova la prima
strada e, se fallisce più avanti, **torna indietro** (*backtrack*) e riprova l'altra.

- **Pro**: supporta costrutti non regolari come *backreference* (`\1`) e *lookaround* arbitrari.
- **Contro**: su espressioni ambigue può impiegare tempo **esponenziale $O(2^n)$** (*Catastrophic
  Backtracking* / ReDoS, es. `(a+)+b` su una riga di `aaaa…a`), bloccando un thread di ricerca.

#### 2. Automi a stati finiti (Thompson NFA / PikeVM e Lazy DFA — RE2, `ripgrep`, `regex-lite`)

Rinunciano alle backreference per restare nei linguaggi regolari veri e garantire **tempo lineare
$O(N)$** su qualunque input:

- **Thompson NFA / PikeVM** (Ken Thompson, 1968; Rob Pike per `sam`): anziché scegliere un ramo e
  tornare indietro, mantiene l'**insieme di tutti gli stati NFA attivi** in parallelo. A ogni byte
  letto calcola il nuovo insieme di stati attivi; ogni stato compare al massimo una volta nell'elenco,
  quindi per un automa di $|R|$ stati ogni byte costa al più $O(|R|)$ operazioni.
  - È il motore usato da **`regex-lite`** (attualmente in `src/entity/text/search.rs` di spritzer):
    compilazione istantanea, pochissimo codice e memoria, nessun caso esponenziale, ma più lento di
    un DFA sui file grandi perché a ogni byte aggiorna una lista di stati.
- **DFA completo**: precalcola tutte le combinazioni possibili di stati NFA (*powerset
  construction*). Ogni byte richiede **una sola lettura in tabella** (`state = next[state][byte]`),
  indipendente dalla complessità della regex. Problema: il numero di stati del DFA può esplodere in
  modo esponenziale ($2^{|R|}$) durante la compilazione (es. `[a-z][a-z0-9]{50}`).
- **Lazy DFA (DFA costruito al volo)**: la soluzione di Google **RE2** e del crate Rust **`regex`**
  (`regex-automata`). Parte senza compilare il DFA intero: calcola e mette in cache le transizioni
  DFA **solo per gli stati effettivamente toccati** dai byte dei file reali. Se la cache raggiunge
  un tetto fisso (es. 2 MB), viene svuotata e ricostruita al volo o ripiega su PikeVM. Nella
  pratica combina il meglio dei due mondi: avvio immediato, memoria limitata e scansione a 1
  transizione per byte.

#### Il segreto pratico di `ripgrep`: *Literal Extraction* (prefiltro)

Nemmeno un Lazy DFA può battere una scansione SIMD che salta 32 byte alla volta. Per questo i motori
come `ripgrep` analizzano l'albero sintattico (AST/HIR) della regex **prima** di eseguirla per
estrarre prefissi, suffissi o letterali interni obbligatori:

| Regex scritta dall'utente | Prefiltro estratto | Come viene cercata |
|---|---|---|
| `parse_header` | sottostringa esatta `"parse_header"` | **solo** `memchr::memmem` (l'automa non gira mai!) |
| `fn\s+render_[a-z_]+` | letterale interno `"render_"` | `memchr::memmem` salta a `"render_"`, poi il DFA verifica i contorni sulla riga |
| `(TODO\|FIXME\|HACK):` | insieme `{"TODO", "FIXME", "HACK"}` | **Teddy** SIMD trova i candidati, poi il DFA verifica `:` |
| `^\s*[0-9]{3,5}\s*$` | nessun letterale stabile | scansione diretta col **Lazy DFA** |

Su progetti reali la stragrande maggioranza delle ricerche contiene almeno 2–3 caratteri fissi: il
99% dei byte del progetto viene quindi scartato da istruzioni SIMD senza mai entrare nel motore
regex né dividere il file in righe.

---

### 1.5 Ottimizzazioni di sistema per la scansione di migliaia di file

Quando l'algoritmo di ricerca arriva a più GB/s, il collo di bottiglia si sposta sull'I/O e sul
file system:

- **Salto anticipato delle cartelle ignorate**: valutare `.gitignore` e cartelle nascoste (`.git`,
  `target`, `node_modules`) durante la visita ricorsiva in parallelo (*work-stealing* tra thread)
  evita centinaia di migliaia di chiamate `stat` / `NtQueryDirectoryFile` inutili.
- **Buffer scorrevole riusato vs `mmap`**: su molti file piccoli/medi (il caso tipico del codice
  sorgente, 2–50 KB) `read()` dentro un unico buffer di 64 KB preallocato per thread è spesso più
  veloce di `mmap`, perché evita il costo di creazione/distruzione delle tabelle delle pagine
  virtuali e i lock nel kernel (`mmap_sem` su Linux, section object su Windows).
- **Conteggio righe ritardato e vettorizzato**: non si spezza il file in righe (`lines()`) prima di
  cercare! Si cerca direttamente nel blocco intero di byte; solo *se* si trova un'occorrenza si
  contano i `\n` precedenti con `memchr(b'\n')` vettorizzato.
- **Rilevamento rapido dei file binari**: un controllo SIMD di `memchr(b'\0')` sul primo blocco
  letto scarta eseguibili, immagini e `.o`/`.pdb` prima di sprecare tempo.

---

## Parte 2 — Algoritmi con indice precalcolato

Quando i sorgenti superano diversi gigabyte (monorepo aziendali, ricerca su migliaia di repository,
o IDE che devono rispondere in < 20 ms a ogni pressione di tasto senza saturare i core), la
scansione di tutti i file non basta più: serve scartare il 99,9% dei file **prima di aprirli**.

### 2.1 Indice invertito di token / parole (`IdIndex`, Apache Lucene)

Un lexer leggero divide ogni file in identificatori/parole (`calculate_layout`, `Rect`, `usize`) e
costruisce una mappa:

$$\text{parola} \longrightarrow [(\text{file}_1, \text{maschera}), (\text{file}_4, \text{maschera}), \dots]$$

La lista ordinata degli ID dei file associata a una chiave si chiama **posting list**.

- In **IntelliJ (`IdIndex`)** ogni voce salva anche una maschera di bit del contesto sintattico
  (`IN_CODE`, `IN_COMMENT`, `IN_STRINGS`), così «Find Usages» ignora subito i file dove il nome
  compare solo in un commento.
- **Pro**: indice compatto, ricerche di **parole intere** istantanee ($O(1)$ lookup della lista).
- **Contro**: non può rispondere in modo efficiente a **sottostringhe parziali** (es. cercare
  `layout` non trova `calculate_layout` senza scansionare l'intero dizionario dei token) né a
  espressioni regolari generiche.

---

### 2.2 Indice invertito a trigrammi (Russ Cox — Google Code Search, Zoekt, IntelliJ)

Nel 2006 Russ Cox progettò la prima incarnazione di **Google Code Search** attorno a una domanda:
*come usare un indice invertito per accelerare espressioni regolari arbitrarie?* La risposta è
l'**indice a trigrammi**.

#### Costruzione dell'indice

Un **trigramma** è qualsiasi sequenza contigua di 3 caratteri (o 3 byte). Scorrendo una finestra di
ampiezza 3 sul testo di un file se ne estraggono tutti i trigrammi distinti:

```text
Stringa:   "parseHeader"
Trigrammi: "par", "ars", "rse", "seH", "eHe", "Hea", "ead", "ade", "der"
```

L'indice invertito associa ciascun trigramma alla *posting list* ordinata dei file che lo
contengono:

```text
"par" -> [file 1, file 4, file 7, file 12, file 19]
"ars" -> [file 2, file 4, file 12, file 30]
"rse" -> [file 4, file 9, file 12]
```

Le liste di interi crescenti si comprimono molto bene memorizzando solo le differenze tra ID
consecutivi (**delta encoding**: `1, 4, 7, 12` → `1, +3, +3, +5`) codificate in **varint** (1 byte
per piccoli scarti) oppure con **Roaring Bitmaps**.

#### Traduzione di una regex in algebra booleana sui trigrammi

Qualsiasi espressione regolare viene trasformata ricorsivamente in una **formula booleana (`AND` /
`OR`) di trigrammi** che ogni file corrispondente *deve necessariamente contenere* (se una parte è
opzionale o troppo corta, vale `ANY`, cioè «tutti i file»):

| Costrutto regex | Regola sui trigrammi richiesti |
|---|---|
| Letterale `"abcd"` | `"abc" AND "bcd"` |
| Letterale corto `"ab"` ($< 3$) | `ANY` (nessun filtro possibile da solo) |
| Alternativa `e1 \| e2` | `trigrammi(e1) OR trigrammi(e2)` |
| Concatenazione `e1 e2` | `trigrammi(e1) AND trigrammi(e2)` + trigrammi a cavallo tra i suffissi certi di `e1` e i prefissi certi di `e2` |
| Ripetizione `e*` o `e?` | `ANY` (può corrispondere alla stringa vuota) |
| Ripetizione `e+` | `trigrammi(e)` |

**Esempio completo** sulla regex `Http(Request|Response)Handler`:

1. `"Http"` richiede `"Htt" AND "ttp"`.
2. `(Request|Response)` richiede `("Req" AND "equ" AND …) OR ("Res" AND "esp" AND …)`, più i
   trigrammi di giunzione a sinistra (`"tpR"`, `"pRe"` — comuni a entrambi i rami!).
3. `"Handler"` richiede `"Han" AND "and" AND "ndl" AND "dle" AND "ler"`.

#### Esecuzione in due fasi (intersezione + verifica)

1. **Intersezione (*skip-ahead / galloping search*)**: si parte dalla posting list **più corta**
   (es. `"tpR"`, presente magari in soli 8 file su 200.000!) e la si interseca con le altre saltando
   con ricerca esponenziale/binaria gli ID che non possono combaciare. Il tempo dipende quasi dalla
   sola lista più rara, non da quelle comuni.
2. **Verifica esatta**: un file che contiene `"par"`, `"ars"` e `"rse"` potrebbe contenere `"parse"`,
   oppure `"part"`, `"cars"` e `"horse"` in tre punti diversi (*falso positivo*, mai *falso
   negativo*). Perciò sui pochi file candidati rimasti si esegue la scansione reale (Parte 1) per
   confermare l'occorrenza ed estrarre riga e colonna.

#### Evoluzioni moderne: Zoekt e GitHub Blackbird

- **Trigrammi posizionali (`Zoekt`, usato da Sourcegraph e GitLab)**: oltre agli ID dei file,
  memorizza le **posizioni in byte** delle occorrenze dei trigrammi. Se `"par"` è al byte 100,
  `"ars"` deve trovarsi esattamente al byte 101: può confermare i letterali **senza nemmeno aprire
  il file sorgente**, abbattendo i falsi positivi.
- **N-grammi sparsi a lunghezza variabile (`Blackbird`, motore Rust di GitHub Code Search)**: con
  trigrammi fissi di 3 byte, sequenze frequentissime nel codice come `"   "`, `"ing"`, `"tion"`,
  `"_id"` producono posting list gigantesche e costose da leggere. Blackbird assegna un peso a ogni
  byte/coppia e taglia il testo in **n-grammi di lunghezza variabile** più lunghi sulle sequenze
  comuni e più corti su quelle rare, bilanciando la lunghezza delle posting list su scala di
  decine di milioni di repository.

---

### 2.3 Suffix Array e FM-Index (Burrows-Wheeler)

Gli indici a trigrammi faticano su query cortissime ($< 3$ caratteri) o regex prive di sequenze
fisse di 3 caratteri (es. `[a-z]{2}_[0-9]{2}`). Le strutture su suffissi risolvono la ricerca di
*qualsiasi* sottostringa senza lunghezza minima.

#### Suffix Array + LCP Array (Manber-Myers, 1990; SA-IS, 2009)

Si concatenano tutti i file in un unico testo $T$ di lunghezza $N$ e si costruisce un array di $N$
interi che contiene gli **indici di inizio di tutti i suffissi di $T$ ordinati alfabeticamente**:

```text
Testo T: "banana$"  (indici 0..6)
Suffissi ordinati:
  SA[0] = 6  "$"
  SA[1] = 5  "a$"
  SA[2] = 3  "ana$"
  SA[3] = 1  "anana$"
  SA[4] = 0  "banana$"
  SA[5] = 4  "na$"
  SA[6] = 2  "nana$"
```

Poiché **ogni sottostringa di $T$ è il prefisso di un suffisso**, tutte le occorrenze di `"ana"` si
trovano contigue in `SA[2..=3]`!

- **Ricerca**: due ricerche binarie su `SA` trovano l'intervallo di tutte le occorrenze in
  **$O(m \log N)$**, riducibile a **$O(m + \log N)$** affiancando l'**LCP Array** (*Longest Common
  Prefix* tra suffissi adiacenti). La costruzione iniziale con l'algoritmo **SA-IS** (*Induced
  Sorting*) è lineare $O(N)$.
- **Chi lo usa**: **`livegrep`** (scritto da Nelson Elhage, usato a lungo in Stripe e su grandi
  monorepo Linux/Chromium) combina un Suffix Array in RAM con RE2 per rispondere in pochi
  millisecondi su diversi GB di codice.
- **Limiti**: richiede **4 byte (fino a 4 GB) o 8 byte per ogni singolo carattere del progetto**
  solo per `SA`, più il testo originale (circa **5×–9× la dimensione del sorgente in RAM**), ed è
  monolitico: modificare un singolo file richiede di ricostruire l'array (o affiancare un secondo
  mini-indice per i file modificati di recente).

#### FM-Index (Ferragina-Manzini, 2000)

Unisce la **Trasformata di Burrows-Wheeler (BWT)** (la stessa permutazione reversibile usata dal
compressore `bzip2`, che raggruppa caratteri con contesto simile rendendo il testo molto
comprimibile) con strutture dati succinte (**Wavelet Tree** e tabelle di *rank* su bitvector).

Tramite l'operazione *backward search* (proprietà LF-mapping della BWT), conta quante volte una
sottostringa di lunghezza $m$ compare nell'intero corpus in **$O(m)$ passi** (indipendente da $N$!),
occupando spesso **meno spazio del testo non compresso stesso** (0,3×–0,8× di $N$).

- **Perché è raro negli IDE**: ogni passo di *backward search* salta in una posizione pseudo-casuale
  della BWT, causando un **cache miss L3/RAM** per carattere cercato, ed estrarre la posizione nel
  file (*locate*) richiede campionamenti aggiuntivi; inoltre, come il Suffix Array, è costoso da
  aggiornare file per file. Trova impiego soprattutto su archivi immutabili e in bioinformatica
  (allineamento del genoma: `Bowtie`, `BWA`).

---

### 2.4 L'ibrido pratico: archivio compresso in blocchi (`qgrep`)

Su progetti locali enormi (es. Unreal Engine o Chromium su Windows, con 200.000+ file) la scansione
diretta non è lenta per la CPU: è lenta perché **aprire 200.000 piccoli file su NTFS** domina il
tempo totale.

**`qgrep`** (Arseny Kapoulkine) adotta una scorciatoia ingegnosa a metà tra scansione e indice:

1. Impacchetta tutti i file sorgente in pochi grandi flussi contigui compressi con **LZ4** (che si
   decomprime a **> 3–4 GB/s per core** in memoria).
2. Per ogni blocco di ~64 KB salva un piccolo filtro (**bitmap dei caratteri/coppie presenti** nel
   blocco).
3. In ricerca legge un solo grande file sequenziale, salta senza decomprimere i blocchi bocciati dal
   filtro bitmap e scansiona in SIMD su più thread quelli superstiti.

Risultato: ricerche in decine di millisecondi su decine di GB di codice con un indice grande appena
~20–30% del sorgente originale.

---

## Confronto riassuntivo

| Algoritmo / Struttura | Tempo di ricerca | Memoria / Disco extra | Aggiornamento su modifica | Regex arbitrarie | Chi lo usa |
|---|---|---|---|---|---|
| **Boyer-Moore-Horspool** | $O(N/m)$ medio, $O(Nm)$ pegg. | ~256 byte | nessuno (scansione) | no (solo stringa fissa) | GNU `grep` (variante), editor classici |
| **Two-Way** | $O(N)$ garantito | $O(1)$ costante | nessuno | no (solo stringa fissa) | `glibc`, `musl`, Rust `std` |
| **SIMD Packed Pair + Teddy** | $O(N)$ a banda RAM (GB/s) | trascurabile | nessuno | come **prefiltro** | `memchr`, `ripgrep`, Zed |
| **Aho-Corasick** | $O(N + M + Z)$ | trie / tabella DFA | nessuno (ricompila query) | multi-letterale | `ripgrep`, antivirus, IDS (Snort) |
| **Thompson NFA (PikeVM)** | $O(N \cdot \|R\|)$ garantito | pochissimi KB | nessuno | **sì** (senza ReDoS) | `regex-lite` (oggi in spritzer), RE2 fallback |
| **Lazy DFA + prefiltro SIMD** | ~$O(N)$ a 1 op/byte (o sublineare col prefiltro) | cache DFA (~KB–2 MB) | nessuno | **sì** (senza ReDoS) | `ripgrep` (`regex`), Google RE2 |
| **Indice di parole (`IdIndex`)** | $O(\text{hit})$ | ~10–25% sorgente | incrementale per file | no (solo token interi) | IntelliJ `IdIndex`, Lucene / OpenGrok |
| **Indice a trigrammi** | $O(\text{posting}) + \text{verifica}$ | ~20–40% sorgente | incrementale per file | **sì** (con fallback a scansione) | IntelliJ `TrigramIndex`, Zoekt, GitHub |
| **Archivio LZ4 + bitmap** | $O(N_{\text{compresso}})$ sequenziale | ~25% sorgente | incrementale a blocchi | **sì** | `qgrep` |
| **Suffix Array (+ LCP)** | $O(m + \log N)$ | **500–900%** sorgente | ricostruzione pesante | sottostringhe + guida a RE2 | `livegrep` |
| **FM-Index (BWT)** | $O(m)$ (cache-miss bound) | ~30–80% sorgente | ricostruzione pesante | sottostringhe esatte | archivi statici, bioinformatica |

---

## Implicazioni concrete per Spritzer (Rust)

Oggi `src/entity/text/search.rs` compila ogni ricerca (anche testuale semplice, con gestione di
maiuscole/minuscole e accenti tramite classi `[aA]`) in un automa **`regex-lite`** (PikeVM /
Thompson NFA) eseguito riga per riga.

Per la ricerca dentro un **singolo file aperto** (`Ctrl+F`) questa scelta è ottimale: zero peso sul
binario, tempo lineare sicuro $O(n)$ e latenza impercettibile su qualche centinaio di KB.

Per la futura **ricerca in tutti i file del workspace** ([STUDIO-RICERCA-FILE.md](STUDIO-RICERCA-FILE.md))
le lezioni degli algoritmi qui sopra suggeriscono una progressione graduale molto netta:

1. **Prefiltro SIMD sul file intero prima della scansione per riga**: il crate `memchr` è minuscolo,
   senza dipendenze, puro Rust con SIMD nativo sia su `x86_64` (SSE2/AVX2) sia su `aarch64` (NEON,
   importante per la build Windows ARM64 di spritzer). Per ricerche non-regex case-sensitive — o
   estraendo una sottostringa ASCII/case-folded obbligatoria — cercare sull'intero buffer del file
   con `memchr::memmem` permette di **scartare subito i file senza corrispondenze** senza dividere
   in righe e senza invocare `regex-lite`, ottenendo gran parte della velocità di `ripgrep` quasi a
   costo zero sull'eseguibile.
2. **Salto dei binari e conteggio righe con `memchr`**: `memchr::memchr(0, &buf[..8192])` per
   ignorare i binari e `memchr_iter(b'\n', ...)` solo sui file che hanno prodotto almeno un
   risultato.
3. **Passaggio a `regex` / `aho-corasick` solo se misurato necessario**: utile solo se le ricerche
   con espressioni regolari complesse prive di un singolo letterale semplice risultassero troppo
   lente con `regex-lite` su progetti grandi.
4. **Separazione `candidati(query) → verifica(file)`**: mantenere isolata la scelta dei file da
   ispezionare consente di partire senza indice (scansione parallela) e, se un giorno servisse su
   monorepo enormi, innestare un **indice a trigrammi in memoria o su disco** senza toccare né la
   logica di verifica né la UI.

---

## Riferimenti essenziali

- **Russ Cox**, *Regular Expression Matching Can Be Simple And Fast* (2007) — confronto tra
  backtracking esponenziale e automi di Thompson / DFA.
- **Russ Cox**, *Regular Expression Matching with a Trigram Index* (2012) — architettura di Google
  Code Search e compilazione delle regex in query booleane di trigrammi.
- **Andrew Gallant (BurntSushi)**, *ripgrep is faster than {grep, ag, git grep, ucg, pt, sift}*
  (2016) — analisi dettagliata di prefiltri letterali, SIMD `memchr`/Teddy, Lazy DFA, I/O e
  `.gitignore`.
- **Crochemore & Perrin**, *Two-way string-matching* (Journal of the ACM, 1991) — ricerca in tempo
  $O(n)$ e spazio costante $O(1)$.
- **Aho & Corasick**, *Efficient string matching: an aid to bibliographic search* (CACM, 1975) —
  automa multi-pattern lineare.
- **Ferragina & Manzini**, *Opportunistic data structures with applications* (FOCS, 2000) —
  FM-Index basato sulla trasformata di Burrows-Wheeler.
- **GitHub Engineering**, *The technology behind GitHub's new code search* (2023) — architettura di
  Blackbird e *sparse n-grams*.
