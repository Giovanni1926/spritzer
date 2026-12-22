# Finestra del prompt

## Apertura e destinazione

- Si apre dal menu ┬½Strumenti┬╗, dal menu dell'intestazione di un pane agente (destinazione quel
  pane) o dalla proposta che compare quando incolli 20 righe o pi├╣ in un pane agente
  (┬½Apri nella finestra┬╗ o ┬½Incolla com'├¿┬╗; la soglia e la proposta si regolano nelle impostazioni,
  vedi [terminali.md](terminali.md)). Da ┬½Strumenti┬╗ la destinazione ├¿ l'ultimo pane agente con il
  focus nella tab corrente, altrimenti nessuna.
- Si stacca in una finestra separata (┬½Stacca in una finestra┬╗) e si chiude senza inviare tenendo
  il testo fino alla chiusura dell'app, salvo quando c'├¿ una bozza salvata.
- L'intestazione mostra agente, stato, modello, sessione, cartella di lavoro e token di contesto
  della destinazione; un click apre l'elenco dei pane agente della tab per cambiare destinazione e
  ricalcola ┬½Dopo┬╗, note, cache e costo. Se la destinazione non ├¿ pi├╣ disponibile compare un
  avviso e la scelta resta disabilitata; l'ultima destinazione scelta si ricorda alla riapertura.

## Prima e Dopo

- ┬½Prima┬╗ ├¿ l'editor del testo, con gli intervalli incollati registrati, le note sottolineate e
  l'elenco delle note con i loro pulsanti. ┬½Dopo┬╗ ├¿ in sola lettura, si ricalcola dopo una breve
  pausa e mostra il peso in token delle due versioni e l'elenco delle trasformazioni, ognuna con
  ┬½Annulla┬╗.
- Il testo si pu├▓ ridurre per tipo di blocco (riduzioni reversibili), copiare o incollare; ┬½Dopo┬╗
  tiene il materiale ridotto e i riferimenti risolti. Il materiale copiato dentro Spritzer ricorda
  la provenienza (pane e comando, file e righe, connessione e query, richiesta e stato, pagina):
  un blocco dell'editor diventa `file:riga-riga`, e se il testo ├¿ cambiato si classifica dalla
  forma.
- I riferimenti (percorsi, simboli, tabelle SQL, deittici come ┬½questo file┬╗ o ┬½l'errore┬╗)
  risolvono in `file:riga` o `file:inizio-fine`; se un nome ha pi├╣ candidati nasce una nota
  ┬½Scegli┬╗, un refuso diventa ┬½Forse ÔÇª┬╗. I risultati probabili dalla descrizione a parole (etichette,
  traduzioni, titoli della documentazione, storico) entrano nel ┬½Dopo┬╗ solo con un click. Le tabelle
  SQL citate portano colonne, percorso tra chiavi esterne, dialetto e permesso della connessione;
  tabelle o percorsi scomparsi danno una nota, con il nome nuovo e il commit quando git lo sa.
- L'indice momentaneo dei termini ricorda per sessione dove portano i termini gi├á risolti, li
  completa nel ┬½Prima┬╗ e segnala lo stesso termine che ora punta altrove.
- I file citati con modifiche non salvate danno una nota con ┬½Salva e invia┬╗. I segreti noti
  (variabili `$env` segrete, password e stringhe di connessione SQL) si oscurano per valore con il
  nome al posto del valore; i dati personali riconosciuti (IBAN, carte, codice fiscale) si
  oscurano allo stesso modo, e le frasi rivolte al modello vengono racchiuse come dato con una
  nota. Materiale tagliato (JSON, fence, SQL non chiusi) e link locali irraggiungibili danno una
  nota.
- Le note del lint hanno gravit├á secondo il punto della sessione (primo prompt o successivo,
  compattazione recente, agente di destinazione); le risposte brevi a una domanda dell'agente non
  ricevono note. Le regole si spengono dalla loro nota per il workspace e si riaccendono dalle
  impostazioni. ┬½Operazione rischiosa senza vincoli┬╗ sale di gravit├á su branch principale o di
  integrazione e con connessioni scrivibili, e diventa informativa con una connessione in sola
  lettura.
- Il tipo di compito (bug, feature, refactor, domanda, revisione, documentazione) determina le
  caselle mancanti da segnalare, la consegna su branch condivisi e il perimetro nei refactor.
  Verifica assente, affermazioni sul progetto verificate (confermata, smentita, non verificabile),
  conflitti informativi con i file di istruzioni, file di istruzioni con sezioni pesanti o
  riferimenti rotti, chi usa i simboli cambiati e i test coinvolti, stima del compito dallo storico
  e proposta di dividere richieste indipendenti in workspace su worktree completano le note.
- Per le regole con correzione meccanica la nota ha ┬½Applica┬╗, che sostituisce l'intervallo nel
  ┬½Prima┬╗; `Ctrl+Z` annulla l'ultima applicazione. Le regole senza correzione non mostrano il
  pulsante.
- Ogni nota ha una casella ┬½fatto/ignorato┬╗: le spuntate restano visibili in grigio fuori dal
  conteggio e l'ignoramento si ricorda per workspace; ┬½Inserisci come checklist nel testo┬╗ aggiunge
  i punti non spuntati al ┬½Prima┬╗; si azzera a nuovo invio.
- Nel ┬½Prima┬╗ le parole sconosciute sono sottolineate (attivo di default, spegnibile in
  `config.toml`); sotto il campo ci sono ┬½Ignora┬╗ per workspace, ┬½Aggiungi al dizionario┬╗ e le
  segnalazioni di doppie maiuscole, spazio prima della punteggiatura e apostrofo errato. Codice in
  backtick e percorsi sono esenti; l'italiano o l'inglese segue la lingua dell'interfaccia.
- Il suggerimento di una sessione nuova compare se i file a cui porta il prompt non toccano quelli
  letti o modificati dalla sessione di destinazione e il contesto supera 100.000 token (soglia
  configurabile), oppure con la cache scaduta anche sotto la soglia, e indica il comando
  dell'agente (`/clear` in Claude Code, `/new` in Codex e opencode, quello previsto per Copilot
  CLI). Spritzer non scrive niente nel pane; dopo il comando la finestra segue la sessione nuova.
- La finestra mostra quanto manca alla scadenza della cache della destinazione (un'ora per Claude
  Code; per gli altri solo se documentata). Vicino alla compattazione automatica compare una nota
  di passaggio (file modificati, comandi con esito, commit) con ┬½Copia┬╗.
- La verifica e il perimetro dichiarati nel prompt sono usati dall'hook di Spritzer: lo `Stop`
  aspetta che il comando di verifica sia stato eseguito con uscita 0 dopo l'ultima modifica (dopo
  otto blocchi passa e la finestra segnala che la verifica non ├¿ riuscita) e `PreToolUse` rifiuta le
  modifiche fuori dal perimetro, tranne quelle fatte con la shell. I dettagli sono in
  [agenti.md](agenti.md).

## Prompt come file e bozze

- Un file `.prompt.md` nel workspace si apre nella finestra del prompt con ┬½Prima┬╗, ┬½Dopo┬╗ e note
  (vedi [editor.md](editor.md)); ┬½Salva┬╗ in finestra (`Ctrl+S`) scrive nel file solo il testo
  ┬½Prima┬╗, e le modifiche fatte nel file in editor si riflettono nella finestra. Senza file la
  finestra parte vuota; ┬½Dopo┬╗ si rigenera all'apertura. Chiudere la finestra senza salvare non
  tocca il file.
- La bozza del testo ┬½Prima┬╗ si salva automaticamente per workspace e destinazione con una breve
  pausa dopo l'ultima modifica e si ripropone alla riapertura, anche dopo un riavvio o un crash. Dopo
  un invio riuscito la bozza si cancella; ┬½Scarta bozza┬╗ chiede conferma. Il limite ├¿ di 200 KB.
  Le bozze stanno in `%LOCALAPPDATA%\spritzer\prompt-drafts\`, un file per workspace.

## Libreria e variabili

- Il pannello ┬½Libreria┬╗ permette di salvare il testo corrente con un nome, cercare uno snippet e
  inserirlo nel ┬½Prima┬╗. I segnaposto `{{nome}}` si compilano in un piccolo modulo prima
  dell'inserimento e restano evidenziati; gli snippet si possono modificare ed eliminare. La
  libreria ├¿ separata per workspace e sta in `%LOCALAPPDATA%\spritzer\prompt-snippets\`.
- Le variabili dinamiche si espandono nel ┬½Dopo┬╗: `{{file}}` (documento attivo), `{{selection}}`
  (testo selezionato nell'editor), `{{branch}}`, `{{cwd}}` (cartella della destinazione) e
  `{{date}}`. Nel ┬½Prima┬╗ restano evidenziate e un elenco mostra i valori risolti; una variabile
  sconosciuta o senza valore produce una nota e resta invariata nel testo. Le variabili dentro i
  blocchi di codice non si espandono.

## Allegati e screenshot

- Trascinando file, cartelle o la selezione dell'albero nell'area ┬½Prima┬╗ si aggiunge un
  riferimento (`file:righe` o cartella); tenendo premuto Ctrl si include il contenuto come blocco.
  L'elenco degli allegati si ripulisce con `├ù`, i file inesistenti o binari danno una nota e il
  massimo ├¿ di 10 allegati. All'invio i riferimenti finiscono nel ┬½Dopo┬╗.
- ┬½Cattura┬╗ (o la sua scorciatoia) nasconde la finestra, fa selezionare una regione dello schermo,
  salva un PNG in `%LOCALAPPDATA%\spritzer\captures\` e lo aggiunge come allegato immagine con
  miniatura nel ┬½Prima┬╗; Esc annulla. All'invio va il percorso del PNG come riferimento; c'├¿ un
  limite di dimensione.

## Invio, coda e pi├╣ destinazioni

- ┬½Invia a ÔÇ╣agenteÔÇ║ Ôû¥┬╗ elenca gli agenti della colonna AGENTI con il loro stato; ┬½Incolla senza
  inviare┬╗ e ┬½Copia┬╗ fanno il resto. Un testo su pi├╣ righe arriva come un solo messaggio. Prima di
  inviare la destinazione deve essere un pane agente con il bracketed paste attivo (se l'agente ├¿
  uscito il pane ├¿ tornato alla shell e la finestra lo spiega) e sullo schermo non deve esserci un
  dialogo (permesso, domanda all'utente, approvazione del piano: si riprova quando si chiude).
- Se l'agente sta lavorando, un prompt inviato entra nella coda di quel pane con stato ┬½in coda┬╗
  (in quel caso l'avviso ┬½finir├á in coda┬╗ non compare pi├╣); alla fine del turno parte il
  successivo. Il pannello della coda permette di riordinare, rimuovere e ┬½invia ora┬╗. Alla chiusura
  del pane la coda si svuota avvisando; se l'agente esce, la coda si ferma.
- Si possono scegliere pi├╣ pane agente attivi nella tab corrente (con il loro stato): il ┬½Dopo┬╗ di
  ciascuna destinazione si ricalcola con il proprio contesto (fatti, cache, costo) e l'invio ├¿
  sequenziale con esito per destinazione. Una destinazione non valida (dialogo aperto, agente
  uscito) si salta con una nota; a fine invio la finestra torna alla destinazione singola.
- ┬½Confronta destinazioni┬╗ affianca il ┬½Dopo┬╗ che i diversi agenti abilitati riceverebbero (stesso
  ┬½Prima┬╗, regole, contesto, cache, costo per destinazione) ed evidenzia le differenze; da l├¼ si
  sceglie la destinazione, un agente non disponibile compare con il motivo e chiudendo si torna
  alla vista singola.
- ┬½Dividi in passi┬╗ trasforma un prompt con elenco numerato in una sequenza di micro-prompt, con
  anteprima per modifica e riordino; l'invio del primo chiede conferma e attende la fine del turno
  (o la risposta) dell'agente prima del successivo, con timeout e ┬½Continua┬╗. Ogni passo reinvia il
  contesto necessario; l'operazione si annulla a fine o su errore.
- Dopo l'invio la finestra mostra l'ultima risposta dell'agente presa dai fatti di sessione, con
  stato ┬½in corso┬╗/┬½pronta┬╗, ┬½Copia┬╗ e ┬½Usa come nuovo Prima┬╗; resta fino alla chiusura. Per gli
  agenti senza lettore non c'├¿ anteprima; niente viene scritto su disco.

## Budget, costo e statistiche

- Il costo stimato del prompt comprende la rilettura del contesto dalla cache: percentuale del
  limite di 5 ore con un abbonamento Claude Code o Codex, dollari con una chiave API, richieste
  premium per Copilot CLI, secondo il provider per opencode.
- I limiti di costo per workspace (costo massimo per prompt e per sessione, nella moneta
  dell'agente) stanno in `layout.json`. Quando il costo stimato supera il limite la finestra avvisa
  e blocca l'invio, salvo ┬½Invia comunque┬╗ confermato; la barra del costo di sessione si aggiorna
  dopo ogni invio e si azzera con una nuova sessione; senza stima disponibile non c'├¿ blocco.
- La scheda ┬½Statistiche┬╗ mostra prompt scritti a mano, lunghezza media, token e costo per agente,
  rapporti caratteri/token per modello, passaggi ripetuti, errori di lint pi├╣ comuni e
  co-occorrenze; si filtra per periodo (7 giorni, 30 giorni, tutti) e per agente e si aggiorna
  all'arrivo di nuovi transcript. Senza storico la scheda ├¿ vuota; a schermo vanno solo dati
  aggregati. Lo storico conserva su disco solo le impronte in `%LOCALAPPDATA%\spritzer\` e rilegge il
  testo dai transcript quando una nota lo mostra; note sui passaggi ripetuti (almeno tre prompt)
  propongono un comando slash o una regola nei file di istruzioni.

## Impostazioni e scorciatoie

- Il pannello impostazioni nella finestra (ingranaggio) raccoglie le soglie: sessione nuova, cache,
  incolla lungo, regole del lint spente, limiti di costo, allegati e ortografia. Le modifiche si
  applicano subito all'anteprima, ┬½Ripristina predefiniti┬╗ rimette i valori iniziali, Esc chiude.
  I valori stanno in `layout.json` del workspace o in `config.toml` secondo la chiave (vedi
  [aspetto-e-impostazioni.md](aspetto-e-impostazioni.md)).
- Una scorciatoia globale configurabile apre la finestra dalla tab corrente. Dentro: `Ctrl+Invio`
  invia, `Ctrl+Maiusc+Invio` incolla e invia senza anteprima, `Ctrl+Maiusc+C` copia, `Ctrl+Z`
  annulla l'ultima trasformazione, `Alt+Su`/`Alt+Gi├╣` naviga le note, `Alt+Invio` applica la nota
  corrente. Le scorciatoie compaiono nel foglio `F1` e nei tooltip; i conflitti con tasti gi├á presi
  da editor e terminale sono segnalati, e la scorciatoia non ├¿ attiva quando un altro pannello ├¿ in
  primo piano.
