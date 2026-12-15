# Studio: scrittura ed esecuzione di query SQL, driver configurabili, connessioni salvate

Data: 2026-12-14. Esito: **fattibile**, senza WebView né runtime esterni, riusando editor,
impostazioni e modello delle connessioni SSH. Strada consigliata: **ODBC** (driver manager già
presente in Windows) come motore unico, più eventualmente SQLite incorporato. Nessuna
implementazione: questo documento prepara la sezione «SQL» di [FEATURES.md](FEATURES.md).

I dati su crate e driver non verificati sul campo sono segnati *(da verificare)*.

## Cosa si vuole

1. **Scrivere** query con evidenziazione e (poi) completamento.
2. **Eseguire** una query o la selezione verso una connessione e vedere i risultati in una griglia.
3. **Configurare i driver**: quali motori si possono usare e con quali parametri.
4. **Salvare le connessioni**, raggruppate, come per SSH, senza mai mettere password in chiaro.

Vincoli di spritzer (da [STATO.md](STATO.md) e [ARCHITETTURA.md](ARCHITETTURA.md)): GUI nativa
Direct2D, RAM e CPU minime (niente webview per la UI, niente tokio), binario unico, livelli
Entity-Boundary-Control con le API di sistema solo in `boundary/platform/`, lavoro lento in thread
che svegliano la UI con un `Waker`.

## Il nodo: come parlare con i database

| Strada | Pro | Contro | Esito |
|---|---|---|---|
| **A. ODBC** (crate `odbc-api`, sopra `odbc32.dll`) | Driver manager **incluso in Windows**; un solo codice per SQL Server, PostgreSQL, MySQL/MariaDB, Oracle, Snowflake, Databricks, DB2, Access/Excel…; «configurazione dei driver» = driver ODBC installati (`SQLDrivers`) e DSN (`SQLDataSources`); API sincrona (adatta ai nostri thread, niente async); catalogo portabile (`SQLTables`, `SQLColumns`) per schema e completamento; su Linux/macOS c'è unixODBC/iODBC con la stessa API, quindi il modulo resta in `boundary/system` | L'utente deve **installare il driver** a 64 bit del suo database (eccetto il vecchio «SQL Server» di sistema); la qualità varia da driver a driver; tipi esotici da trattare come testo; ARM64: non tutti i produttori offrono driver ARM64 *(da verificare per motore)* | **scelta** |
| **B. Driver Rust nativi** (`postgres`, `mysql`, `tiberius`, `oracle`…) | Nessun driver da installare | Uno per motore, ognuno con il suo modello di tipi e TLS; `postgres`/`tiberius` portano **tokio** (scartato in STATO); `oracle` vuole comunque Instant Client; peso e manutenzione moltiplicati | scartata come base; caso per caso solo se un motore non ha ODBC |
| **C. SQLite incorporato** (`rusqlite` con `bundled`) | Zero installazioni, caso molto comune in sviluppo (file `.db`/`.sqlite` nel progetto); sincrono | ~1 MB in più nell'exe *(stima, da misurare)*, sorgente C compilato da `cc` (MSVC già presente) | **fase 3**, dietro feature di Cargo `sqlite` come `mermaid` |
| **D. CLI nel terminale** (`psql`, `sqlcmd`, `mysql`, `sqlite3`, `duckdb`) aperte come le connessioni SSH | Zero codice di rete, stessa pipeline VT, utile per chi usa già quelle CLI | Nessuna griglia, nessun editor collegato, password da gestire per ogni CLI | **complemento** economico: voce «Apri nel terminale» della stessa connessione |
| **E. JDBC** (modello DBeaver/DataGrip) | Enorme catalogo di driver | Serve una JVM: centinaia di MB di RAM, contro la scelta fondante dell'app | scartata |
| **F. UI in WebView2** (Monaco + griglia JS) | Componenti pronti | Stessi motivi per cui l'editor è nativo (RAM, tema, focus, finestra figlia) | scartata |
| **G. OLE DB / ADO** | In Windows | COM, solo Windows, provider in declino | scartata |

Perché ODBC: è l'unica strada che dà **«configurazione di driver»** reale (l'utente sceglie fra i
driver installati, come in DBeaver sceglie fra i JDBC) senza JVM e senza un crate per motore.
`odbc-api` è puro Rust (bindings `odbc-sys`), sincrono, su Windows usa le funzioni wide UTF-16
*(da verificare: feature `narrow` spenta di default su Windows)*, e linka `odbc32.lib` che è già
nell'SDK. Peso atteso: poche centinaia di KB *(da misurare)*.

## Disegno proposto

### Entity — `src/entity/sql.rs` (puro, testabile)

- `SqlConfig` (`[sql]` in `config.toml`): limite righe per risultato (predefinito 1000), timeout
  query, larghezza massima di cella, conferma per istruzioni che modificano (`INSERT/UPDATE/
  DELETE/DROP/ALTER/TRUNCATE/MERGE`), connessioni.
- `SqlConnection` (`[[sql.connections]]`), stesso stile di `SshConnection`: `name`, `group`,
  `driver` (nome del driver ODBC, es. `ODBC Driver 18 for SQL Server`) **oppure** `dsn`,
  `server`, `port`, `database`, `user`, `auth` (`password` | `integrated` | `none`), `options`
  (coppie chiave=valore libere: `Encrypt=yes`, `TrustServerCertificate=no`, `sslmode=require`…),
  `read_only`, `color` (bordo/etichetta: es. rosso per produzione),
  `cli` (comando per «Apri nel terminale»). **Mai la password.**
- **Profili di driver**: tabella statica per famiglia (SQL Server, PostgreSQL, MySQL/MariaDB,
  Oracle, Snowflake, Databricks, SQLite, generico) con il nome chiave del server
  (`Server=` / `Host=` / `DBQ=`…), porta predefinita, opzioni proposte e dialetto
  (separatore di batch `GO`, quoting degli identificatori, `LIMIT`/`TOP`/`FETCH FIRST`).
  Costruisce la **stringa di connessione** con l'escaping ODBC (`{…}` con `}}`): funzione pura,
  coperta da test, che non contiene mai la password (aggiunta all'ultimo momento nel boundary).
- **Divisione delle istruzioni**: `;` fuori da stringhe, identificatori quotati, commenti `--` e
  `/* */`, dollar-quoting di PostgreSQL, blocchi `BEGIN … END` di base; righe `GO` per SQL Server.
  «Istruzione sotto il cursore» per `Ctrl+Invio`. Riconoscimento delle istruzioni che modificano.
- Risultato: `ResultSet { columns: Vec<Column>, rows: Vec<Box<[Option<Box<str>>]>>, truncated,
  rows_affected, elapsed }`, valori già in testo (formattazione per tipo nel boundary).

### Boundary — `src/boundary/system/sql.rs` (ODBC, portabile)

- Un **thread per connessione aperta** (stack piccolo, come i thread della PTY) che possiede
  l'handle ODBC; riceve comandi (`Execute(sql)`, `Catalog`, `Cancel`, `Close`) da una coda e
  consegna i risultati in una `Inbox`, svegliando la UI con `Wake::Sql`.
- Lettura a blocchi (`TextRowSet`, es. 256 righe per giro) fino al limite configurato; oltre,
  `truncated = true` e pulsante «carica altre righe». Celle lunghe tagliate alla larghezza massima
  (il valore completo si legge a richiesta). Memoria sotto controllo anche con tabelle enormi.
- **Timeout** con l'attributo di statement `SQL_ATTR_QUERY_TIMEOUT`; **annullamento** con
  `SQLCancel` chiamato da un altro thread sullo statement attivo: ODBC lo consente, ma in
  `odbc-api` richiede codice `unsafe` sopra `odbc-sys` *(da verificare l'API esposta)*.
- Elenco driver installati (`SQLDrivers`) e DSN (`SQLDataSources`) per la scheda impostazioni;
  «Prova connessione».
- Catalogo per l'albero dello schema e per il completamento: `SQLTables`, `SQLColumns`
  (portabili, nessuna query specifica per motore).

### Boundary — segreti: nuovo modulo neutro `platform::secrets`

Le password non stanno in `config.toml`. Tre modi, in ordine di preferenza:

1. **Autenticazione integrata** quando il driver la offre (`Trusted_Connection=yes`,
   `Authentication=ActiveDirectoryIntegrated/Interactive` per SQL Server/Azure, browser SSO per
   Snowflake/Databricks): nessun segreto per spritzer.
2. **Gestione credenziali di Windows** (`CredWriteW`/`CredReadW`, feature
   `Win32_Security_Credentials` del crate `windows`): voce `spritzer:sql:<nome>`, cifrata dal
   sistema per l'utente, visibile e cancellabile da «Gestione credenziali». Facciata neutra
   `get/set/delete`; un port userà Keychain (macOS) o Secret Service (Linux). Da aggiungere alla
   tabella del contratto in ARCHITETTURA.md.
3. **Chiedi ogni volta**: popup modale nel tema (come la conferma di chiusura), password tenuta
   solo in memoria finché la connessione resta aperta.

### UI — dove si scrive e dove si leggono i risultati

- **Scrittura**: l'editor esistente (`ui/explorer/editor.rs`) apre già i file; si aggiunge
  l'evidenziazione **SQL** a `entity/text/syntax.rs` (parole chiave, stringhe, identificatori
  quotati, commenti, numeri: stesso tokenizer a mano riga per riga, pochi KB). Per i file `.sql`
  l'intestazione dell'editor mostra il **selettore di connessione** (associazione file →
  connessione salvata in `layout.json`) e i pulsanti Esegui/Annulla. Si può creare un «foglio
  SQL» senza file (scratch, salvato in `%APPDATA%\spritzer\sql\`).
- **Esecuzione**: `Ctrl+Invio` istruzione sotto il cursore (o selezione), `Ctrl+Shift+Invio`
  tutto il file; conferma per le istruzioni che modificano su connessioni `read_only` o colorate
  «produzione».
- **Risultati**: pannello «Risultati» sotto l'editor nella colonna di sinistra (divisore
  trascinabile come quello editor/terminali), con la griglia dei risultati: vedi la sezione
  [Rappresentazione dell'output tabellare](#rappresentazione-delloutput-tabellare).
- **Connessioni**: scheda «SQL» nel pannello impostazioni sul modello di
  `control/app/ssh_settings.rs` (gruppi, aggiungi/modifica/elimina, driver scelto da un elenco
  dei driver installati, «Prova», «Salva password», «Apri nel terminale»). Voci nel launcher
  (`Ctrl+B Spazio`): «SQL → gruppo → connessione» apre un foglio collegato.
- **Schema** (fase successiva): sezione nella colonna di destra o sotto l'albero dei file con
  schemi/tabelle/colonne dal catalogo; doppio click inserisce il nome nell'editor.

Alternativa più economica per un primo MVP, valutata e non consigliata come punto d'arrivo: un
terzo tipo di `PaneIo` (accanto a `Pty` e `Sandbox`) che è una console SQL interna e stampa i
risultati come tabelle di testo nella pipeline VT. Dà subito scroll, selezione e persistenza dei
pane, ma niente griglia né editor collegato: utile solo se si vuole qualcosa di usabile in pochi
giorni.

## Rappresentazione dell'output tabellare

È la parte che decide se la funzione è davvero usabile: un client SQL si giudica da come mostra
le tabelle restituite, non da come le legge. La griglia si disegna con Direct2D/DirectWrite nella
finestra principale, con i colori del tema (anche chiari), il font dell'app, il DPI per monitor
e lo zoom del pannello file (`Ctrl+=`/`Ctrl+-`), come editor e anteprima Markdown. Nessun
controllo nativo (ListView, a cui andrebbero rifatti scrollbar, colori e focus) né WebView.

### Come appare

```text
┌ query.sql ── [● prod-sqlserver ▾]  ▶ Esegui  ■ Annulla ───────────────────────────┐
│ SELECT id, cliente, importo, creato_il, note FROM ordini WHERE stato = 'aperto';   │
├─ Risultati 1 │ Risultati 2 │ Messaggi ───────────────────────── filtro: [       ] ─┤
│   # │ id      │ cliente          │    importo │ creato_il           │ note        │
│     │ int     │ nvarchar(80)     │ decimal    │ datetime2           │ nvarchar    │
├─────┼─────────┼──────────────────┼────────────┼─────────────────────┼─────────────┤
│   1 │   10231 │ Rossi S.p.A.     │   1.250,00 │ 2026-12-01 09:14:03 │ NULL        │
│   2 │   10232 │ Bianchi & C.     │     980,50 │ 2026-12-01 11:02:47 │ consegna↵ur…│
│   3 │   10240 │ Verdi Srl        │  12.400,00 │ 2026-12-02 16:40:00 │ {"rif":"A-1…│
│  …  │         │                  │            │                     │             │
├─────┴─────────┴──────────────────┴────────────┴─────────────────────┴─────────────┤
│ 1000 righe caricate (altre: carica) · 0,42 s · selezione 3 celle · Σ 14.630,50     │
└────────────────────────────────────────────────────────────────────────────────────┘
```

Intestazione fissa con nome e tipo, numero di riga fisso a sinistra, numeri allineati a destra,
`NULL` distinto dal vuoto, testo lungo e JSON troncati con «…» (si aprono per intero),
barra di stato con righe, tempo e statistiche della selezione.

### Dal driver allo schermo

1. **Lettura** (thread della connessione, `boundary/system/sql.rs`): ODBC consegna le righe a
   blocchi come testo (`TextRowSet`) insieme ai metadati delle colonne (nome, tipo SQL,
   precisione, scala, ammette `NULL`). Ogni blocco va nella `Inbox` e sveglia la UI: la griglia
   compare con le prime righe mentre le altre arrivano.
2. **Modello** (`entity::sql`, puro): `ResultSet` con colonne e righe come
   `Option<Box<str>>` (`None` = `NULL`), cioè il valore **originale** del driver, mai
   riformattato. Memoria stimabile e limitata dal numero massimo di righe e dalla larghezza
   massima di cella.
3. **Vista** (`entity::sql::view`, puro e testato): per ogni colonna la *classe* di
   rappresentazione (intero, decimale, data/ora, booleano, testo, JSON/XML, binario) dedotta dal
   tipo SQL; larghezze; ordinamento e filtro come **permutazione di indici** sulle righe (i dati
   non si copiano); formattazione della sola cella da mostrare.
4. **Disegno** (`boundary/ui/sql/grid.rs`): calcola le righe e colonne visibili dallo scroll
   (altezza di riga fissa: posizione e hit-test in O(1)), crea i `TextLayout` solo per quelle
   celle, li tiene in una piccola cache, e disegna sfondo alternato, linee, intestazioni e testo
   con `Draw`. Con centomila righe un frame costa come con cento. Si ridisegna solo su
   `WM_PAINT` (regola dell'app); durante l'esecuzione c'è solo un indicatore a timer.

Separare modello, vista e disegno permette di testare la logica senza finestra e, in un port su
un altro sistema, di cambiare solo il disegno.

### Regole della griglia

| Aspetto | Comportamento |
|---|---|
| Larghezza delle colonne | calcolata su intestazione + un campione di righe (es. prime 200), con minimo e massimo; doppio click sul bordo = adatta al contenuto; trascinamento per ridimensionare; larghezze ricordate per la stessa query nella sessione |
| Intestazioni | fisse in alto con nome e tipo SQL abbreviato in grigio; colonna del numero di riga fissa a sinistra; altre colonne «bloccabili» a sinistra (es. le chiavi) |
| Allineamento per tipo | numeri a destra con cifre tabulari (le colonne si confrontano a colpo d'occhio), testo a sinistra, booleani centrati (✓/✗), date in ISO `AAAA-MM-GG hh:mm:ss` o nel formato locale a scelta |
| Numeri | separatori delle migliaia e decimali secondo la lingua dell'app, scala della colonna rispettata (`decimal(12,2)` → sempre due decimali); nessun arrotondamento nascosto: valori oltre la precisione di `f64` restano testo |
| Valori speciali | `NULL` in corsivo grigio (diverso dalla stringa vuota, che resta vuota); binari come `0x1F8B…` + dimensione; testo lungo troncato con «…»; ritorni a capo come `↵`, tabulazioni come `→` |
| JSON, XML, testo lungo | doppio click o `Invio` su una cella apre il **visualizzatore di valore** in un pannello laterale: JSON/XML indentati ed evidenziati (tokenizer già in `syntax.rs`), testo con a capo, binari in esadecimale; copia del valore intero |
| Vista record | `Ctrl+Shift+R` (o pulsante) mostra la riga corrente in verticale «colonna → valore»: indispensabile per tabelle con molte colonne |
| Selezione | celle, righe, colonne, rettangoli (`Shift`+click/frecce, `Ctrl+A`); barra di stato con conteggio e, per i numeri, somma, media, minimo, massimo |
| Ordinamento e filtro | click sull'intestazione ordina **le righe già caricate** (detto chiaramente: «ordinate 1000 righe caricate, non la tabella»); filtro rapido per testo su tutte le colonne o per colonna; «riesegui con `ORDER BY`» come scorciatoia esplicita |
| Righe non ancora lette | oltre il limite: riga finale «carica altre N righe» e nella barra di stato «1000 di almeno 1000»; con «carica tutto» si chiede conferma sopra una soglia di memoria |
| Copia ed esportazione | TSV (incolla in Excel), CSV, Markdown, JSON, `INSERT` SQL; sempre dal valore originale, salvo «copia come mostrato»; esportazione su file in un thread, con tutte le righe (rilette dal server) e non solo quelle caricate |
| Più result set e messaggi | una scheda per result set, più la scheda «Messaggi» (output del server, `PRINT`/`RAISE NOTICE`, righe toccate e tempo per istruzione); errori in rosso con la **posizione evidenziata nell'editor** quando il driver la fornisce |
| Istruzioni senza risultati | `INSERT/UPDATE/DELETE/DDL`: niente griglia, solo «N righe toccate» nella scheda Messaggi |
| Tastiera | frecce, PgSu/PgGiù, Home/Fine, `Ctrl+C`; un tasto sposta il focus fra editor e griglia (come terminale ↔ file oggi) |

### Modalità testo

Lo stesso result set si può mostrare (e copiare) come **tabella di testo** a passo fisso, con
bordi in caratteri, come nello schema sopra: utile per un ticket o una chat. È solo un'altra
formattazione della stessa vista.

### Costi e rischi della griglia

- È la componente **più costosa** dello studio: griglia di base ~3 giorni (dentro la fase 1),
  griglia completa ~3-4 giorni in più (fase 2b).
- Prestazioni di DirectWrite con molte celle: mitigate da virtualizzazione e cache dei layout;
  da misurare con 50 colonne × righe a schermo intero su 4K.
- Font proporzionale o a passo fisso: proposto il font dell'interfaccia con cifre tabulari
  (allineamento dei numeri senza perdere leggibilità), con opzione per il font dei terminali.
- Peso nell'exe: trascurabile (solo codice Rust, nessuna dipendenza nuova).

## Costi e rischi

- **Driver da installare**: è il prezzo di ODBC. Mitigazioni: la scheda impostazioni mostra i
  driver trovati e, per le famiglie note senza driver, il link ufficiale di download; SQLite
  incorporato copre il caso senza installazioni; «Apri nel terminale» copre chi ha solo la CLI.
- **32 vs 64 bit**: spritzer è a 64 bit, servono driver a 64 bit (i DSN a 32 bit non si vedono):
  da spiegare nella UI.
- **Differenze fra driver**: tipi (date, decimali, binari, GUID, JSON) letti come testo dal driver
  per uniformità; i binari mostrati come `0x…` troncato.
- **Annullamento e timeout**: dipendono dal driver; se `SQLCancel` non è rispettato, si chiude la
  connessione dal thread di lavoro e la si riapre.
- **Sicurezza**: password solo nella Gestione credenziali o in memoria; stringhe di connessione
  mai scritte nei log né nei messaggi di errore (vanno ripulite di `PWD=`); conferme per le
  istruzioni distruttive.
- **Peso**: `odbc-api` piccolo; `rusqlite` bundled ~1 MB, opzionale *(entrambi da misurare)*.
  RAM a riposo invariata: nessun thread finché non si apre una connessione.
- **Portabilità**: ODBC esiste su Linux/macOS (unixODBC/iODBC), quindi `boundary/system/sql.rs`
  non va in `platform/`; i segreti sì (modulo neutro nuovo).
- **Licenze**: `odbc-api` MIT, `rusqlite`/SQLite MIT/pubblico dominio *(da ricontrollare con
  `cargo about`, già configurato)*; i driver ODBC li installa l'utente, spritzer non li
  distribuisce.

## Piano a fasi (stime indicative)

| Fase | Contenuto | Stima |
|---|---|---|
| 0 | Evidenziazione SQL nell'editor; modello `[sql]` e connessioni salvate; «Apri nel terminale» con la CLI del motore (come SSH) | 1–2 giorni |
| 1 | Modulo ODBC con thread per connessione, esecuzione istruzione/selezione/file, timeout; griglia virtualizzata di base (tipi, `NULL`, larghezze, selezione, copia TSV/CSV, barra di stato); segreti in Gestione credenziali; scheda «SQL» nelle impostazioni con elenco driver e «Prova» | 6–9 giorni |
| 2 | Annullamento, più result set e scheda «Messaggi», errori evidenziati nell'editor, conferme per istruzioni distruttive, colore «produzione», launcher | 2–3 giorni |
| 2b | Griglia completa: visualizzatore di valore (JSON/XML/binari), vista record, ordinamento e filtro sui dati caricati, statistiche della selezione, esportazioni Markdown/JSON/`INSERT`, modalità testo | 3–4 giorni |
| 3 | SQLite incorporato (feature `sqlite`), albero dello schema dal catalogo, completamento di tabelle e colonne | 4–6 giorni |

## Raccomandazione

Procedere con **ODBC come motore unico** (fasi 0–2b), che dà connessioni salvate, driver
configurabili e risultati in griglia senza JVM, WebView o tokio, con le password affidate alla
Gestione credenziali di Windows o all'autenticazione integrata. Aggiungere SQLite incorporato
e albero dello schema quando la parte interattiva è stabile. Prima di scrivere codice, una prova di
mezza giornata: `odbc-api` contro SQL Server (driver 18) e PostgreSQL (psqlODBC) per misurare
peso dell'exe, gestione UTF-16, timeout e `SQLCancel`.
