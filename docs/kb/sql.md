# SQL

Query su database da fogli `.sql` (o console momentanee) con connessioni salvate. Motori: SQL
Server, PostgreSQL, MySQL/MariaDB, Oracle, Snowflake, Databricks, SQLite e ODBC generico.

## Connessioni

- Scheda «SQL» delle impostazioni, a due colonne: a sinistra l'elenco per gruppo con ricerca,
  «+ Nuova», «Duplica», «Elimina», «Impostazioni generali»; a destra il modulo della connessione
  (Generale, Server, Autenticazione, Avanzate), con validazione in linea e campi che compaiono solo
  quando servono.
- Con nessuna connessione salvata l'elenco lascia il posto a un messaggio («Interroga i tuoi
  database dall'editor: Oracle, SQL Server, SQLite, ODBC.») con «Aggiungi connessione» e «Apri un
  file SQLite» (sceglie un file `.db`/`.sqlite` e crea una connessione SQLite incorporata col nome
  del file, senza estensione).
- Ordine dei campi: Collegamento (driver ODBC o DSN di Windows) → Motore (obbligatorio; «Altro
  (ODBC)» ammette qualunque driver) → Driver o DSN di quel motore → server, porta, database,
  utente…
- Il menu del driver mostra prima quelli installati adatti, poi gli integrati (Oracle, SQLite),
  poi quelli da scaricare: scegliendone uno si sceglie la versione (fra quelle di `winget`) e
  l'installazione parte in una console a parte; tornando nella finestra il driver nuovo si
  seleziona da solo. I DSN sono filtrati per motore, con l'indicazione utente/sistema.
- Oracle usa il driver integrato (dalla 12c), senza installare nulla; campo SID per le
  connessioni che lo usano.
- SQLite è integrato: il file `.db`/`.sqlite` va nel campo server («Sfoglia…»).
- «Prova connessione» con esito visibile, «Salva password» / «Dimentica la password»: le
  password stanno nella Gestione credenziali di Windows, o si chiedono e restano solo in memoria;
  mai in `config.toml`. Anche autenticazione integrata.
- La password salvata e la stringa di connessione completa che la contiene (con `PWD={…}`) si
  oscurano con il nome della connessione (es. `‹prova›`) nel testo analizzato dalla finestra del
  prompt, anche se deboli; i valori restano solo in memoria durante l'analisi.
- Sola lettura e colore della connessione: le istruzioni che modificano chiedono conferma sulle
  connessioni in sola lettura o colorate («produzione»).
- Anteprima della stringa di connessione (senza password). In evidenza vicino ai pulsanti c'è il
  comando `spritzer-sql` copiabile nel formato di PowerShell (con `&` davanti al percorso);
  «Apri nel terminale» apre una shell che esegue `spritzer-sql` per la connessione e resta aperta
  sul prompt. Il campo «Riga di comando» in Avanzate è un override facoltativo di quel comando
  (vuoto = `spritzer-sql`). Nella scheda non compare la CLI del motore (`sqlplus`, `sqlcmd`,
  `psql`…).
- Sezione «CLI e MCP»: una prova riuscita rende la connessione idonea all'uso da riga di comando
  (finché non cambiano i parametri; con password, se è salvata); stato e motivo, interruttore
  «Consenti modifiche dalla CLI e da MCP» (spento di default). Vedi sotto «Da riga di comando».
- Icona per tipo di motore in barra, menu, explorer e impostazioni, col colore della connessione.
- Importa ed esporta: vedi [ssh.md](ssh.md#importa-ed-esporta-connessioni).
- Modello in `config.toml` (`[sql]`, `[[sql.connections]]`).

### Impostazioni generali SQL

Limiti di righe e timeout, autocommit o modalità Commit (`autocommit`), batch (`batch_size`,
predefinito 100, 0 = tutte insieme; `batch_pause_ms`; `batch_commit`), installazione dei driver
per motore.

Sezione «MCP spritzer-sql»: per Claude Code, Codex e Copilot dice se il server MCP di
`spritzer-sql` è registrato, con i pulsanti «Registra in …» e «Rimuovi» (attivo solo se
registrato); la registrazione punta a `spritzer-sql.exe` accanto a `spritzer.exe` e l'esito
compare nella barra di stato. Lo stato si rilegge all'apertura e dopo ogni azione. Sotto c'è la
riga `claude mcp add …` da copiare per farlo a mano. La registrazione in Claude Code chiama il
comando `claude`: la finestra può fermarsi qualche secondo.

## Da riga di comando (`spritzer-sql`)

`spritzer-sql.exe`, distribuito accanto a `spritzer.exe` (anche ARM64), è un programma a console
per interrogare i database delle connessioni salvate. Non serve Spritzer aperto. I dati vanno su
stdout, avvisi ed errori su stderr; codici di uscita: 0 riuscito, 1 errore SQL o di connessione,
2 argomenti sbagliati, 3 connessione non idonea o modifica non consentita.

- `--help` (o `-h`, o senza argomenti): a cosa serve, sintassi di ogni comando e opzione, regole,
  codici di uscita ed esempi da copiare; `--version`: la versione. Un argomento sbagliato stampa
  l'errore e rimanda a `--help`.
- `--list-connections`: le connessioni utilizzabili (nome, gruppo, motore, server/database, sola
  lettura, modifiche consentite); con `--all` anche le non idonee, col motivo (mai provata,
  parametri cambiati dopo la prova, password non salvata).
- `--connection NOME` con `--query "SQL"`, `--file F` o `--query -` (stdin) esegue lo script; il
  nome non distingue le maiuscole. Ogni risultato va su stdout; righe toccate, troncamento
  (`--max-rows N`), messaggi del server ed errori (con riga e colonna) su stderr. `--timeout S`
  imposta il timeout, `--autocommit` conferma ogni istruzione da sé. Le istruzioni che modificano
  sono rifiutate se nella connessione non è attivo «Consenti modifiche dalla CLI e da MCP»;
  altrimenti lo script è un'unica transazione annullata al primo errore.
- `--connection NOME --tables [schema]` elenca tabelle e viste (lo schema predefinito se manca);
  `--describe [schema.]tabella` mostra colonne (tipo, null, default, chiave), vincoli, indici e
  trigger come il popup `Ctrl+click`.
- `--format tsv|csv|json|markdown` vale per tutti gli elenchi e i risultati (predefinito: tabella
  di testo).
- `--mcp` avvia un server MCP su stdio con gli strumenti `sql_list_connections`, `sql_query`,
  `sql_list_tables` e `sql_describe_table`, con le stesse regole: al massimo 200 righe per
  risultato salvo `max_rows` (fino a 1000), con il troncamento detto nel testo.
  `--mcp install` / `--mcp uninstall` lo registrano o tolgono in Claude Code, Codex e Copilot
  (come la sezione «MCP spritzer-sql» delle impostazioni).

## Editor SQL

- Barra SQL sopra il foglio: connessione (ricordata per file in
  `%APPDATA%\spritzer\sql-files.json`), Esegui (`Ctrl+Invio` istruzione sotto il cursore o
  selezione, `Ctrl+Shift+Invio` tutto il file), Annulla, e in modalità Commit «✓ Commit» e
  «↶ Rollback». Avanzamento «blocco i di N» negli script a blocchi. La connessione ha l'aspetto
  di un elenco a discesa (pallino colorato, icona del motore, nome, freccia), «▶ Esegui» è il
  pulsante principale (fondo d'accento), «↶ Rollback» ha il testo rosso; i pulsanti spenti sono
  attenuati. Lo stato (in esecuzione, sola lettura, commit manuale…) sta a destra.
- Le istruzioni si dividono su `;` fuori da stringhe e commenti, righe `GO`, dollar-quoting; per
  Oracle blocchi `DECLARE … END` e `CREATE PROCEDURE/FUNCTION/PACKAGE/TRIGGER/TYPE BODY` interi,
  riga `/`, stringhe `q'[…]'`.
- Annulla ferma davvero la query in corso (se il driver non risponde la connessione si chiude e
  si riapre).
- In modalità Commit la transazione resta aperta fra un'esecuzione e l'altra; rollback alla
  chiusura e tornando in autocommit. Con «conferma ogni blocco» si fa commit a fine blocco e
  rollback se un'istruzione fallisce.
- Completamento: parole chiave e funzioni del dialetto (con le parentesi), tabelle e colonne del
  catalogo secondo il punto della query (dopo FROM tabelle, dopo SELECT/WHERE colonne), anche dopo
  `alias.`; prima chi inizia col prefisso, poi corrispondenze sulle parti del nome (`ordcli` →
  `ORDINI_CLIENTI`), poi nomi usati nel file. Suggerimento in grigio a fine riga: Tab accetta, Esc
  scarta; Invio accetta solo dopo aver scelto con le frecce.
- `Ctrl`+passaggio sottolinea il nome di una tabella, `Ctrl+click` apre un popup con colonne
  (tipo, null, default, chiave), vincoli (chiavi primarie, esterne cliccabili, unici, check),
  indici e trigger; risolve alias e `schema.tabella`; «tabella non trovata» se non esiste.
- Gli errori con posizione si evidenziano nell'editor; un click sull'errore porta lì.
- Senza terminali nella pagina il foglio prende tutto lo spazio.

## Tabelle SQL nella finestra del prompt

Quando il prompt nomina tabelle di una connessione SQL del workspace (anche al singolare o al
plurale), i riferimenti aggiunti in coda riguardano solo le tabelle nominate: le colonne citate,
i passi di join del percorso più breve fra le chiavi esterne (per esempio
`clienti.id = ordini.cliente_id`, `ordini.id = righe_ordine.ordine_id`,
`righe_ordine.prodotto_id = prodotti.id`), il dialetto del motore e il permesso di scrittura
della connessione («sola lettura» o scrittura consentita da CLI e MCP). Il resto dello schema non
viene allegato: l'agente può chiederlo a `spritzer-sql --mcp`. Se una tabella citata non esiste,
una nota dice «tabella non trovata» con le tabelle dal nome più vicino; se due tabelle citate non
sono collegate da un percorso di chiavi esterne, una nota lo segnala.

## Risultati

Pannello sotto l'editor con le schede dei result set (una per result set), «Messaggi» e
«Traccia».

- Schede a pillola: l'attiva ha il fondo evidenziato e, quando i risultati hanno la tastiera,
  una barretta d'accento sotto; «Messaggi» è rossa se c'è un errore.
- Griglia: intestazioni fisse con tipo, numero di riga, numeri a destra, `NULL` attenuato,
  selezione di celle, righe e colonne, scrollbar trascinabili. Intestazioni e numeri di riga
  hanno un tono più chiaro del foglio, separati da fili sottili; righe alterne leggermente
  ombreggiate; la riga sotto il mouse si illumina; le celle scelte hanno il fondo della
  selezione e, con la tastiera sui risultati, la cella corrente un contorno d'accento. La vista
  record usa gli stessi toni, con una barretta d'accento sul campo scelto.
- Ordinamento col click sull'intestazione e filtro (`Ctrl+F` o click sul campo), solo sulle righe
  caricate. Il filtro è un campo di testo completo: cursore, selezione con `Shift`+frecce e col
  mouse (anche doppio click su una parola), `Home`/`Fine`, `Ctrl`+frecce, `Ctrl+A`,
  `Ctrl+C`/`Ctrl+X`/`Ctrl+V`, `Ctrl+Backspace`; ogni modifica rifiltra subito. `Ctrl+C` senza
  selezione copia tutto il filtro (non le celle); con il fuoco sulla griglia copia le celle.
  Incollando testo su più righe gli a capo diventano spazi. `Esc` svuota il filtro e, se già
  vuoto, riporta il fuoco alla griglia. Il filtro è per scheda risultato e non si salva. Il campo
  ha gli angoli arrotondati e, quando è attivo, il bordo e un anello d'accento; «✕» lo svuota.
- Statistiche della selezione: conteggio e, per i numeri, somma, media, minimo, massimo.
- Visualizzatore di valore (doppio click o Invio): JSON/XML indentati, testo a capo, binari in
  esadecimale, copia intera. Vista record (`Ctrl+Shift+R`): la riga in verticale.
- Copia TSV, CSV, Markdown, JSON, `INSERT`; salvataggio su file; modalità testo a passo fisso.
- «Carica altre righe» oltre il limite.
- Messaggi: righe toccate, errori del driver (senza password), tempi delle fasi della
  connessione; selezionabili e copiabili, pulsante «Copia» sull'errore.
- Traccia: avvio, login, query, catalogo, annullamenti ed errori di tutte le connessioni con
  orario e durata; copiabile, «Apri il file di log» (`%LOCALAPPDATA%\spritzer\sql-trace.log`,
  oltre 1 MB diventa `sql-trace.old.log`).

## Explorer del database

Colonna a destra dell'editor SQL (pulsante col cilindro in fondo alla barra SQL), larghezza
trascinabile. Il pulsante è acceso con fondo tenue e bordo d'accento quando la colonna è visibile;
accanto c'è quello delle sessioni.

- Fondo della colonna come la barra SQL e filo sottile verso l'editor; l'intestazione
  «DATABASE · connessione» è un'etichetta di sezione in grassetto leggero (il nome della
  connessione resta com'è, senza maiuscolo forzato), con ⟳ e ✕. Le righe dell'albero hanno
  l'altezza di quelle dell'albero dei file; la riga selezionata ha il fondo arrotondato e
  rientrato con una barretta d'accento a sinistra, quella sotto il mouse un fondo arrotondato.
  Il filtro in scrittura è un campo arrotondato con bordo e anello d'accento.
- Si legge un passo alla volta: schemi, poi le cartelle per tipo di uno schema (Tabelle, Viste,
  Viste materializzate, Procedure, Funzioni, Package, Sequenze, Trigger, Indici, Sinonimi,
  Tipi… solo quelle del motore), poi le colonne di una tabella.
- Cartelle a pagine da 500 con «Carica altre…»; filtro per nome eseguito dal database.
- Ogni ramo ha il suo stato (in lettura, errore con nuovo tentativo) e «Aggiorna».
- Doppio click inserisce il nome nell'editor; «SELECT TOP 100» (inserisci o esegui, nel dialetto
  giusto) per tabelle e viste; «Inserisci definizione» (DDL) per viste, procedure, funzioni,
  package, trigger.

## Sessioni del server

Pannello in stile Session Browser di Toad, nella stessa colonna dell'explorer del database
(secondo pulsante in fondo alla barra SQL). Per Oracle (anche RAC con `GV$`), SQL Server,
PostgreSQL, MySQL/MariaDB; disattivato con spiegazione per gli altri (es. SQLite). Usa una
connessione a parte, aperta solo col pannello visibile.

- Aspetto come l'explorer del database e i risultati: fondo della colonna come la barra SQL,
  intestazione «SESSIONI · connessione (attive/totali)» come etichetta di sezione in grassetto
  leggero (nome della connessione com'è), ⟳ e ⬓/⬒ con fondo arrotondato sotto il mouse, ✕
  condivisa. Nella barra dei filtri il filtro è un campo arrotondato (bordo e anello d'accento
  mentre si scrive, ✕ per svuotarlo); Attive, Raggruppa (con la freccia del menu), Dettagli, RAC
  e l'intervallo di aggiornamento sono interruttori con fondo tenue e bordo d'accento quando
  accesi; «Disconnetti / Interrompi» e «Termina» sono pulsanti arrotondati, «Termina» con il
  testo rosso, spenti senza una sessione scelta.
- Schede d'istanza, di dettaglio e sottoschede di Istruzione corrente a pillola arrotondata
  (l'attiva ha il fondo della selezione; le sottoschede in fondo anche una barretta d'accento).
  Le tabelle (elenco sessioni, griglie, Parametro/Valore, piano di esecuzione) hanno
  l'intestazione in rilievo con separatori sottili, fili fra le righe, la riga sotto il mouse
  appena più chiara e la selezionata col fondo della selezione, come la griglia dei risultati; le
  sessioni bloccate restano velate di rosso. Il divisore fra lista e dettagli è un filo sottile,
  d'accento sotto il mouse o mentre si trascina.
- Disposizione affiancata o impilata, divisori trascinabili.
- Schede d'istanza: Sessioni (raggruppabili per programma, utente, macchina, utente OS, stato,
  con le sessioni attive e bloccate evidenziate), Lock, RBS / Undo, Attese.
- Dettaglio della sessione con 11 schede: Sessione, Processo, I/O, Attese, Istruzione corrente
  (testo, inserimento nell'editor, piano di esecuzione ad albero), Cursori aperti, Accessi, Lock,
  RBS / Undo, Operazioni lunghe (con %), Statistiche (con filtro).
- Aggiorna, aggiornamento automatico (5–120 s), filtro, «Solo attive», raggruppa, espandi/comprimi,
  Dettagli, RAC.
- «Disconnetti / Interrompi» e «Termina sessione (Kill)» con conferma che mostra il comando SQL
  esatto.
