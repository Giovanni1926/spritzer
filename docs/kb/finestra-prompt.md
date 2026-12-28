# Prompt Cleaner (SmallMonk)

## Apertura e destinazione

- Si apre dal menu «Strumenti», dal menu dell'intestazione di un pane agente (destinazione quel
  pane) o dalla proposta che compare quando incolli 20 righe o più in un pane agente
  («Apri in Prompt Cleaner» o «Incolla com'è»; la soglia e la proposta si regolano nelle impostazioni,
  vedi [terminali.md](terminali.md)). Da «Strumenti» o aprendo un file `.prompt.md` la destinazione
  è l'ultima scelta a mano nello stesso workspace (se quel pane ha ancora lo stesso agente),
  altrimenti l'ultimo pane agente con il focus nella tab corrente; se la destinazione ricordata non
  si riconosce più, la barra chiede di sceglierne una dall'elenco invece di indovinare.
- Si apre anche dalla matita sotto il campo di una [conversazione](conversazioni.md), con quella
  chat come destinazione. Le conversazioni della tab stanno fra le destinazioni accanto ai pane
  agente, nel menu con agente, titolo e stato; con l'agente al lavoro il prompt entra nella coda
  della conversazione. Stime e consigli (contesto, cache, costo, note) usano agente, modello e
  contesto che la conversazione comunica. «Incolla senza inviare» porta il testo nel campo della
  chat. Il piano a passi vale solo per gli agenti nei terminali.
- Si stacca in una finestra separata («Stacca in una finestra») e si chiude senza inviare tenendo
  il testo, che resta anche come bozza dopo il riavvio.
- «Apri in Prompt Cleaner» dopo un incolla lungo aggiunge il testo in fondo al «Prima», segnato come
  incollato, senza toccare quello che c'è già.
- In cima una sola barra da 34 DIP mostra i campi noti della destinazione (agente, stato, modello
  disponibile per Claude Code, sessione, cartella di lavoro e token di contesto; campi assenti e
  stato a riposo si omettono; in poco spazio si accorcia la cartella e cadono prima i campi meno
  utili, mentre il tooltip li mostra tutti per intero), la scadenza della cache della destinazione
  (vale per Claude Code, «cache: scade fra 20 min» e poi «cache scaduta da 10 min»; si spegne con
  `prompt_cache_timer`), il nome del file `.prompt.md` o di istruzioni collegato con ● quando ha
  modifiche non salvate (e l'avviso se è cambiato anche nel file) e l'ingranaggio delle impostazioni
  della finestra. Un click sulla destinazione apre l'elenco dei pane con un agente aperto nel
  workspace selezionato (mai quelli di altri workspace o tornati alla shell) per cambiare
  destinazione e ricalcola «Dopo», note, cache e costo; la scelta fatta a mano si ricorda solo in
  memoria per le finestre aperte dopo nello stesso workspace. Durante la scelta a più destinazioni
  la barra ne indica il conteggio. Senza pane agente nella tab compare un avviso e la scelta sulla
  barra resta disabilitata. Sotto una certa altezza la barra si nasconde per lasciare posto al
  testo.
- Il corpo della finestra, sopra la barra delle azioni, ha il testo a sinistra (58% della
  larghezza, senza intestazione) e a destra un pannello largo fra 330 e 520 DIP con le schede
  «Revisione», «Dopo» e «Libreria». Sotto 720 DIP la finestra è una colonna sola con la scheda
  «Scrivi» davanti alle altre; cliccando «Scrivi» si vede l'editor, le altre schede il pannello.
  A finestra stretta si parte da «Scrivi». Se la finestra si stringe mentre scrivi (l'ultima cosa
  fatta è un tasto o un click nel «Prima») si passa a «Scrivi» e, riallargandola, torna la scheda
  di prima; se invece l'ultima cosa fatta è la scelta di una scheda, resta quella. Chiudendo la
  libreria a finestra stretta si torna a «Scrivi».
  Da 1200 DIP nella scheda «Dopo» c'è «Affianca», che fissa il «Dopo» come terza colonna e diventa
  «Sgancia» (la scheda «Dopo» sparisce); la scelta si salva in `config.toml` (`prompt_after_pinned`)
  e vale alle aperture successive, e sotto 1200 il «Dopo» torna una scheda senza perdere la
  scelta. La larghezza è quella dell'area della finestra, anche in una finestra staccata o in un
  pannello diviso. Statistiche, Confronto e Piano a passi si aprono come viste temporanee del
  pannello, con titolo e «×» che riportano alla scheda di prima; cliccare un'altra scheda le chiude.
  In una finestra staccata o in un pannello diviso valgono le stesse schede, barre e tasti.

## Prima e Dopo

- «Prima» è l'editor del testo, con gli intervalli incollati registrati e le note segnate. Ogni
  gruppo di note ha una forma e un colore: «Da
  decidere» ha fondo tenue al 17% e riga piena (`warn`, `err` per il rischio), «Consigli» puntini
  blu, «Ortografia» onda (`err`), i riferimenti già risolti puntini tenui, le variabili una
  pillola `accentSoft` e la nota aperta un contorno `accent`; le note ignorate e le informazioni
  non hanno segno. I consigli di stile (verbi vaghi, requisiti attenuati, enfasi, negazioni,
  formule a vuoto, richieste sparse) non hanno né puntini né simbolo nel margine finché la nota
  non si apre: aperta, la parola ha il contorno come ogni altra nota aperta. I fondi stanno sotto il testo, che resta
  sempre leggibile; righe, puntini, onde e contorni stanno sopra. I colori si correggono verso il testo perché il segno resti leggibile su ogni
  tema e il fondo si attenua finché il testo resta leggibile. Nel margine sinistro compare un solo
  simbolo per riga, quello della nota più importante fra «Da decidere» e «Consigli» (avviso o
  lampadina); i numeri di riga compaiono solo quando la finestra ha un file `.prompt.md` collegato.
  I blocchi incollati hanno un fondo appena diverso, una riga verticale e, quando la provenienza è
  nota, una didascalia che la riporta.
- Due frasi in contrasto sono segnate tutte e due, anche con «Revisione» chiusa: sottolineatura
  sottile piena `warn` se il contrasto è da decidere, a puntini blu se è un consiglio, senza fondo,
  con il simbolo nel margine sulle righe di entrambe. Nel margine, a sinistra dei simboli, un filo
  unisce le righe delle due frasi, con un aggancio verso la prima riga di ognuna (pieno o a puntini
  come la sottolineatura). I contrasti che hanno una frase in comune stanno sullo stesso filo, e ogni
  tratto prende il colore del più grave che ci passa. A riposo si vedono al più due fili: prima quelli
  da decidere, poi nell'ordine del testo; gli altri compaiono con il mouse sulla frase o sulla nota,
  o a nota aperta, al posto del secondo (se mouse e nota aperta ne chiedono due diversi, vince il
  mouse). La coppia accesa ha il filo più spesso e gli altri si attenuano. Il testo si sposta a
  destra solo se accanto ai simboli non c'è posto per i fili (numeri di riga con un file collegato,
  zoom piccolo), e solo finché c'è un contrasto. A nota aperta, se una sola delle due frasi è fuori
  vista, un riquadro in cima al «Prima» (in fondo, se la frase è più in basso) la cita con il numero
  di riga, e il click la porta in vista. Con una richiesta ripetuta ha il segno la seconda frase; la prima
  si contorna solo col mouse o a nota aperta. Il mouse su una delle due frasi, o sulla nota, le
  contorna entrambe, e il contorno resta a nota aperta. Il click su una qualunque apre la nota; se la
  frase è in più contrasti, i click passano dall'uno all'altro. Una parola dentro la frase con una sua
  nota (ortografia, file) risponde per prima al mouse e al primo click.
- La nota di due frasi le riporta una sotto l'altra, nell'ordine del testo, su al più due righe
  ciascuna: il click su una la porta in vista nel «Prima». La scheda sulla parola, quando «Revisione»
  non è a vista, cita l'altra frase. «Ignora» toglie il filo e il segno da entrambe, che tornano testo normale.
  Come per le altre note, fra una modifica e la nuova analisi i segni restano sulle posizioni di prima.
  La scheda «Revisione» mostra in cima una frase di riepilogo («4 cose da decidere prima di
  inviare» e «Il resto sono consigli: puoi inviare anche così», oppure «Pronto da inviare») e sotto
  i gruppi richiudibili con il numero: «Da decidere» aperto, «Consigli» chiuso con il solo numero
  (aperto mostra i primi cinque consigli, poi «Mostra altri N»), «Ortografia», «Informazioni» e
  «Fatte e ignorate» chiusi; un gruppo vuoto non si disegna. Lo stato aperto o chiuso si ricorda
  finché la finestra resta aperta. Una nota chiusa ha simbolo, titolo ed estratto del testo (o, se non
  riguarda una parola precisa, che cosa dice) e sotto, in grigio e per esteso, perché c'è: che cosa
  succede all'agente se il testo resta così. Il suo pulsante compare al passaggio del mouse. Una sola
  nota alla volta è aperta, con che cosa è stato trovato e come sistemarlo, il motivo sotto «Perché»,
  la correzione «prima → dopo», i candidati con nome del file, cartella
  e «Usa», l'anteprima del codice del file collegato (#197), i pulsanti e il menu «⋯» della nota
  («Spegni regola», «Aggiungi al dizionario»). Dopo «Applica», «Usa» o «Ignora» si apre la nota
  successiva, prima fra le cose da decidere e poi fra i consigli, solo se il suo gruppo è già
  aperto e senza spostare il cursore nel testo: risolta l'ultima cosa da decidere con «Consigli»
  chiuso non si apre niente e il pannello dice «Pronto da inviare», mentre il click su una parola
  segnata apre ancora il suo gruppo. Più consigli della stessa famiglia sono una riga sola con il numero
  («Verbo vago ×3») e aprirla passa dall'uno all'altro. Una nuova analisi non cambia la nota
  aperta, i gruppi né lo scorrimento. L'analisi parte quando ti fermi (circa 0,3 secondi), mai fra un
  tasto e l'altro; la ricerca dei file descritti a parole e le domande all'analista della prosa,
  più pesanti, aspettano 0,7 secondi senza modifiche. Mentre scrivi, le note nuove che toccano la frase in corso
  (dall'ultimo `.`, `!`, `?` o a capo prima del cursore fino al successivo; i punti in percorsi
  come `sql.rs`, versioni e abbreviazioni come `es.` non contano) aspettano: compaiono quando il
  cursore esce dalla frase o dopo 2 secondi senza scrivere (i dati che arrivano in sottofondo,
  come indice, sessione, git o dizionari, aggiornano la finestra ma non le fanno uscire prima,
  né rinviano l'uscita). Aspettano insieme il segno nel
  «Prima», la riga nel pannello e il conteggio «N da decidere». Le note già a vista restano
  finché il loro testo non cambia; un click o le frecce, senza modifiche, non nascondono niente.
  Un incollato nuovo si vede subito, e la scheda «Dopo», i pesi e l'invio non aspettano mai: prima
  di inviare tutte le note sono a posto. Con «Revisione» a vista parola e nota sono collegate: il
  mouse su una parola del «Prima» illumina la sua nota nel pannello e il mouse su una nota illumina
  la parola nel testo; il click sulla parola mette il cursore sulla parola e apre la nota, apre il
  gruppo se è chiuso e scorre il pannello fino a lei, mentre il click sulla nota porta il testo
  alla parola. Con più note sulla stessa parola si apre prima la più importante e i click successivi
  passano alle altre. La scheda sospesa sulla parola compare solo quando «Revisione» non è a vista
  (scheda «Dopo» o «Libreria», vista temporanea, finestra stretta); i riferimenti già risolti, che
  non stanno nel pannello, tengono sempre la loro scheda con l'anteprima del codice. La scheda «Dopo» è in sola lettura, si ricalcola dopo una
  breve pausa; in cima ha «Quello che riceve l'agente» con «Affianca»/«Sgancia» da 1200 DIP. Sotto
  la fascia, in cima alla scheda, stanno le modifiche fatte da Spritzer, una per riga con il
  risparmio e «Annulla»; una modifica annullata resta in grigio con «Rifai», che la rimette; i
  segreti oscurati hanno un lucchetto e nessun pulsante. Sotto c'è il testo che riceve l'agente,
  con una riga verticale e il nome della modifica sui blocchi ridotti (con il risparmio); il click
  su una modifica porta al suo blocco, e la posizione si aggiorna a ogni nuova analisi. `Ctrl+Z`,
  finita la scrittura da annullare nel «Prima», continua ad annullare l'ultima trasformazione. Il
  peso in token prima e dopo, il risparmio e il costo stanno a destra nella barra delle azioni;
  accanto alla scheda «Dopo» compare il risparmio in percentuale.
- Nel «Prima» e nel «Dopo» le righe vanno a capo automaticamente alla larghezza della sezione: si
  va a capo sull'ultimo spazio che ci sta, a metà parola solo se la parola è più larga della riga.
  Gli a capo aggiunti sono solo a schermo: non finiscono mai nel testo copiato, inviato o salvato.
  `Su`/`Giù` e `Inizio`/`Fine` seguono la riga di schermo (conservando la colonna); le
  sottolineature delle note, il completamento dei termini e la finestra dell'IME seguono il testo
  andato a capo. Non c'è scorrimento orizzontale: «Prima» e «Dopo» scorrono separatamente in
  verticale con la rotella e la barra verticale (che si trascina o si clicca sulla guida), e quando
  il «Dopo» si ricalcola resta dov'era, entro la nuova lunghezza del testo.
- Il testo si può ridurre per tipo di blocco (riduzioni reversibili), copiare o incollare; «Dopo»
  tiene il materiale ridotto e i riferimenti risolti. La barra delle azioni in fondo è alta 44
  DIP: il selettore della destinazione e «Invia» (vedi
  [sotto](#invio-coda-e-più-destinazioni)), l'etichetta «N da decidere» o «Pronto» (il click
  porta alla prima cosa da decidere e l'invio non si blocca mai per le note), Copia, Dividi in
  passi, Scarta bozza (con un file collegato «Salva» e «Chiudi file» prendono il posto di «Scarta
  bozza») e il menu «⋯» con Incolla senza inviare, Inserisci i consigli come checklist, Confronta
  destinazioni e Statistiche; i pulsanti che non ci stanno passano nel menu «⋯», dall'ultimo. A
  destra ci sono i token prima e dopo (`prima → dopo token`), il risparmio in percentuale e il
  costo.
- Log, JSON e griglie incollati passano prima da una compattazione che non perde dati (voce «spazi
  superflui tolti»): il JSON va su una riga senza spazi, con stringhe, numeri, chiavi e ordine
  identici; nei log spariscono gli spazi a fine riga e le righe vuote ripetute, mentre rientri,
  spazi interni e a capo restano; nelle griglie le righe con tabulazioni restano intere. Un JSON non
  valido resta com'era.
- Le riduzioni che omettono dati (log raggruppato, JSON ridotto alla forma, griglia ridotta) partono
  solo se il blocco, già compattato, supera la soglia minima (1.000 token, `prompt_reduce_min_tokens`;
  si cambia nelle impostazioni della finestra, 0 riduce sempre). La soglia vale per ogni blocco e
  per ogni allegato. «Annulla» sulla compattazione riporta il testo originale byte per byte senza
  far partire riduzioni. Colori del terminale, segreti, dati personali, istruzioni sospette e stack
  trace si trattano a ogni dimensione.
- La griglia ridotta (tabella ASCII, Markdown o TSV) tiene l'intestazione, le prime 5 righe, il
  conteggio delle righe totali e omesse e, per ogni colonna, le statistiche su tutte le righe: fino
  a 5 valori diversi i conteggi di ognuno (`stato: OK ×40, KO ×2`), altrimenti il numero dei
  distinti, con minimo e massimo se la colonna è tutta di numeri (punto decimale) o di date ISO; in
  coda il numero dei null (celle vuote, `NULL`, `(null)`), se ce ne sono. I valori sono quelli già
  oscurati: segreti diversi contano come un solo `<segreto>`. Se il risultato non pesa meno
  dell'originale la griglia resta intera; una TSV con righe di lunghezza diversa non si riduce.
- «JSON ridotto alla forma» raggruppa gli elementi di un array per forma (nomi e tipi dei campi,
  anche annidati): di ogni forma restano il primo elemento (`…esempio`), quanti sono (`…elementi`:
  «200 della stessa forma» se la forma è una sola, altrimenti «1 di 200») e, per i campi semplici
  con pochi valori diversi (fino a 5), i conteggi (`…conteggi`, per esempio `ok ×199, errore ×1`).
  Le liste di valori semplici restano intere fino a 20; oltre, i primi 3, quanti sono e, se sono
  numeri, minimo e massimo. Con più di 10 forme restano le 10 più frequenti e il numero delle altre.
  Chiavi, stringhe e numeri sono scritti come nell'originale; un array che così peserebbe di più
  resta intero.
- «log raggruppato»: le righe che differiscono solo per numeri, id, indirizzi, percorsi, orari o
  nome di un test diventano una voce `[xN] …` al posto della prima, con scritto ciò che è uguale in
  tutte. Di ciò che cambia si vedono fino a 5 valori con il conteggio (`{200 ×3, 500 ×1}`), oltre il
  minimo e il massimo (`{11–8012}`) o, se non sono numeri, quanti sono (`{38 valori diversi}`);
  degli orari il primo e l'ultimo. Restano intere le righe uniche, gli avvisi e gli errori (warn,
  warning, error, fatal, critical), le righe con una posizione `file:riga`, il codice citato dal
  compilatore e i frame di stack; avvisi, errori e posizioni identici e isolati si contano. Le cifre
  dentro un nome (`i32`, `utf8`) restano. Se la voce non è più corta delle righe, restano le righe.
- Un testo copiato dentro Spritzer e incollato nella finestra (`Ctrl+V`, `Maiusc+Ins` o «Apri in
  Prompt Cleaner») non passa dal classificatore e porta la sua provenienza:
  - selezione di un terminale: `<log comando="…" uscita="…">` (l'uscita solo con le marcature OSC 133;
    senza comando riconosciuto, il nome del pane);
  - copia dall'editor di un file: il blocco diventa `percorso:riga-riga`, relativo al workspace, con
    «Annulla» per rimettere il codice (`<codice origine="…">`);
  - celle della griglia SQL: `<griglia connessione="…" query="…">`;
  - risposta di un file `.http`: `<json richiesta="…" stato="…">` (`<log>` se non è JSON);
  - errori del browser copiati dal pannello `Ctrl+B E`: `<errore pagina="…">`.

  Vale solo per un incollato a righe intere e identico alla copia (i fine riga non contano): se è
  stato cambiato, o sta in mezzo a una frase, si classifica dalla forma. I segreti negli attributi
  sono oscurati. Il registro sta in memoria (le ultime 32 copie) e si perde alla chiusura.
- Il codice incollato va nel «Dopo» fra tag `<codice>`; elenchi Markdown (anche su più
  righe) e citazioni restano testo, e i simboli fra backtick non fanno sembrare codice una frase.
- I riferimenti (percorsi, simboli, tabelle SQL, deittici come «questo file» o «l'errore»)
  risolvono in `file:riga` o `file:inizio-fine`; se un nome ha più candidati nasce la nota
  «Quale file intendi?» (il pulsante «Scegli» nell'elenco apre il menu dei candidati), un refuso
  diventa «Nome non trovato» con «Usa». «Questo file» è
  l'ultimo file mostrato nell'editor, «l'errore» l'ultimo comando fallito nel pane di destinazione o
  negli altri pane della stessa cartella, «ieri» i commit del giorno prima che toccano i file citati.
  Un simbolo diventa l'intervallo dal suo commento di documentazione alla fine della definizione;
  una sezione Markdown citata («la sezione Misure di ARCHITETTURA.md», `file.md#ancora`) dal titolo
  alla riga prima del titolo successivo di livello uguale o superiore. Resta `file:riga` (o il solo
  file) se il file è cambiato rispetto all'indice, supera 1 MB, è in un linguaggio senza graffe né
  rientri Python, è una procedura o funzione SQL, o mentre lo si sta ancora leggendo. La scheda
  del collegamento mostra lo stesso intervallo.
  Un nome incollato dentro una riga, o una frase breve incollata da sola, vale come scritto a mano;
  il resto del materiale incollato non si risolve, ma aiuta a scegliere fra più candidati. Quando
  scrivi una descrizione a parole senza citare percorsi o nomi di codice (ad esempio una voce o un
  pulsante dell'interfaccia, in italiano o in inglese, oppure un argomento come «il pannello del
  consumo»), Spritzer cerca in sottofondo, senza rallentare la scrittura: le etichette citate nel
  codice del workspace, le tabelle di traduzione se presenti (JSON di locale, `.po`, `.resx` o la
  tabella di Spritzer; i workspace senza tabelle usano solo la ricerca letterale senza errori), i
  titoli della documentazione del progetto (`docs/kb/`, `ARCHITETTURA.md` e gli altri file Markdown)
  e le co-occorrenze fra parole e file nello storico dei prompt. I file trovati restano probabili:
  compaiono come note cliccabili («Usa» se ce n'è uno solo, «Scegli» se i candidati sono più di
  uno, con l'anteprima nella scheda sulla parola) ed entrano nel «Dopo» solo con un click, che la
  sessione poi ricorda. Un percorso citato che non è nel workspace né su disco viene cercato
  negli ultimi 500 commit con rinomine o cancellazioni: la nota «File rinominato» dice il nome nuovo
  e il commit (con «Usa», se il file nuovo c'è), «File cancellato» il commit che l'ha tolto. Senza
  git o senza risultati resta la nota «Nome non trovato» (con il nome più vicino) o, per un percorso con cartella
  ed estensione, «File non trovato». Il percorso va citato intero: un nome senza cartella si trova
  nella cronologia solo se stava nella cartella del workspace.
- Le tabelle SQL nominate nel testo scritto (anche al singolare: «prodotto» per `prodotti`) vanno
  in coda al «Dopo» con le colonne citate, il percorso più breve fra le chiavi esterne
  (`clienti.id = ordini.cliente_id, …`), il dialetto e il permesso della connessione, cioè quello
  che può fare l'agente: «scrittura consentita» con «Consenti modifiche dalla CLI e da MCP» acceso
  (anche se la connessione è in sola lettura), altrimenti «sola lettura» o «scrittura non
  consentita da CLI e MCP». Tabelle senza percorso e «la tabella X» inesistente (con i nomi più
  vicini) danno una nota. Dopo «tabella»/«table» il nome vale solo se è esatto: «la tabella
  fatture», se c'è solo `fattura`, è inesistente e `fattura` è fra i nomi vicini. Un nome che è una
  parola comune (`user`, `order`, `file`, `log`…) conta solo se scritto come tabella: «la tabella
  user», «user table», `` `user` ``, `user.email`, `FROM user`. Il materiale incollato, i percorsi e
  i nomi di file non contano. Si usano solo le connessioni già aperte o con il catalogo già in
  memoria: nessuna connessione parte dalla finestra e nessuna password viene chiesta; si leggono
  solo metadati. Se più connessioni hanno le tabelle, vale quella che ne ha di più (a parità una
  aperta, poi la prima in elenco) e una nota lo dice. Si guarda lo schema predefinito; oltre 80
  tabelle il percorso si cerca solo fra quelle citate e non si dice che manca, e con un elenco di
  tabelle incompleto non si dice che una tabella non esiste.
- I template del Prompt Cleaner sono dieci (`bug`, `indagine`, `feature`, `refactor`, `piano`,
  `revisione`, `operazione`, `dati`, `documento`, `studio`) e si aprono scrivendo il loro nome da
  solo sull'ultima riga del
  «Prima», con il cursore in fondo: bastano due lettere e valgono il nome italiano, i sinonimi e il
  nome inglese (`bug` o `errore`, `indagine` o `causa` o `investigation`, `studio` o `study`…).
  Compare l'elenco di completamento con il nome del template, la sua descrizione e il resto della
  parola in grigio; scrivendo `template` (o il suo inizio, per esempio `templ`) si completa la
  parola e si vede la lista di tutti i template. `Su`/`Giù` spostano la scelta, `Invio` accetta
  solo dopo aver scelto con le frecce, il click su una voce apre, `Tab` apre il template scelto e
  toglie dal testo solo il nome digitato, lasciando identico tutto il resto e i template già
  aperti. `Esc` chiude l'elenco finché non si riprende a scrivere e il nome resta testo. Un solo
  `Ctrl+Z` dopo l'apertura rimette il nome e chiude solo quel template. Se lo stesso prefisso
  combacia con un template e con un termine della sessione, i template vengono prima. Non vale
  dentro una frase, nel materiale incollato, con una selezione o in un file di istruzioni aperto.
  Il template `studio` aggiunge al testo la riga «È uno studio: non modificare i file del
  progetto.», normale e modificabile, e mette il cursore sulla richiesta, sopra di lei. Con il
  «Prima» vuoto e i template accesi si legge in grigio «Scrivi la richiesta, oppure «template» per
  la lista». Aperto un template, con la richiesta ancora vuota sulla prima riga compare in grigio
  «Richiesta ·» con la domanda e l'esempio dell'ultimo template aperto; sparisce appena si
  scrive. Sotto il testo compaiono tutte le sezioni mancanti dei template aperti, senza
  doppioni, spente: `Tab` non fa niente e le frecce muovono il cursore. Scritta la richiesta, la
  prima sezione mancante è evidenziata: `Tab` con il cursore a fine riga, o il click sulla
  sezione, scrive il titolo (`Verifica: `) al suo posto nell'ordine dei template aperti, anche
  fra due sezioni già scritte, e ci porta il cursore; la domanda resta in grigio finché la
  sezione è vuota. Compilando un'altra sezione, i titoli rimasti vuoti spariscono. Con il
  cursore sull'ultima riga di testo `Giù`/`Su` cambiano la sezione scelta; altrove muovono il
  cursore; l'elenco di completamento aperto ha la precedenza e altrove `Tab` resta quello
  dell'editor. `Backspace` su un titolo vuoto lo toglie intero; `Esc` chiude tutti i template
  aperti lasciando il testo; ogni passo si annulla con un solo `Ctrl+Z`. Sotto le sezioni una
  riga ricorda i tasti. Le righe grigie (domande, sezioni, tasti) scorrono con il testo, vanno a
  capo, si leggono in tutti i temi e non si selezionano né si copiano. Titoli vuoti e domande non
  arrivano mai al «Dopo», ai pesi, alla copia, all'invio, alla coda o ai passi, e non producono
  note: prima dell'analisi le sezioni vuote si tolgono spostando anche gli intervalli incollati.
  I template si spengono dal pannello impostazioni con l'interruttore «Template nel «Prima»»
  (sezione «Template»; `prompt_templates` in `config.toml`, predefinito acceso), vale subito
  senza riavvio: da spenti non compare l'elenco di completamento dei template né il testo grigio
  nel «Prima» vuoto e `Tab` fa quello che faceva prima dei template; i termini della sessione e
  il completamento SQL restano. Spegnendoli con dei template aperti, questi si chiudono e il
  testo resta. Finché il prompt corrente ha usato un template (aperto o chiuso con `Esc`), nella
  scheda «Revisione» non compaiono le note sulle caselle mancanti né «Manca la verifica»: la nota
  sulla consegna in un branch condiviso e tutte le altre restano. Tornano con un prompt nuovo
  (invio, «Scarta bozza», testo svuotato), che azzera anche i template aperti e usati. La verifica
  e il perimetro scritti nelle sezioni valgono per gli hook come oggi.
  La bozza ricorda anche i template usati, in ordine, e se sono ancora aperti: riaprendo Spritzer
  la finestra torna con i template ricaricati e con le sezioni ancora mancanti; cambiando
  destinazione seguono il testo. Un template sconosciuto in una bozza si ignora. Il file
  `.prompt.md` contiene solo il testo: riaprendolo il template non torna.
- L'indice momentaneo dei termini vale per la sessione dell'agente di destinazione: sta in memoria
  e, per i termini confermati, viene scritto per l'hook di Claude Code (vedi [agenti.md](agenti.md))
  così vale anche nei prompt scritti direttamente nel pane; i termini probabili non entrano nel
  file dell'hook. La scelta fatta in «Scegli» (o con «Usa») non si richiede più in quella
  sessione, anche se il termine viene riscritto con altri articoli o preposizioni, al plurale o
  con maiuscole diverse, e vale anche per un termine di una parola sola. Un
  termine a parole, anche di una parola sola, si insegna scrivendolo con la destinazione fra
  parentesi («il pannello del consumo (`src/boundary/system/usage.rs`)» o «il contatore
  (`src/boundary/system/usage.rs`)») e inviando: dai prompt successivi porta lì nel «Dopo»
  senza domande, anche con altri articoli; verbi e riempitivi della richiesta intorno al termine
  («Guarda il contatore (…)», «e rispondi solo ok») non diventano termini. Scrivendo le prime tre
  lettere di un termine noto nel
  «Prima» compare l'elenco di completamento (`Tab` accetta, `Invio` solo dopo aver scelto con le
  frecce, `Esc` chiude); l'elenco si aggiorna anche se il termine arriva nell'indice mentre il
  prefisso è già scritto. Se il termine portava a un file che non c'è più, o ora porta altrove, lo
  dice la nota «Porta altrove» e la vecchia destinazione non si riusa. `/clear` (nel pane o inviato
  dalla finestra), la fine della sessione e la chiusura dell'agente svuotano l'indice; i valori dei
  segreti noti non vi entrano. Le descrizioni a parole di un termine nuovo non propongono da sole
  una «Scegli».
- I file citati con modifiche non salvate nell'editor (anche in una finestra staccata) danno una
  nota con «Salva e invia», sulla menzione e nell'elenco: salva solo quei file e poi invia con gli
  stessi controlli di «Invia». Non invia niente, e dice il motivo nella barra di stato, se non c'è
  una destinazione, se un file è cambiato o sparito sul disco (si sovrascrive con `Ctrl+S`
  nell'editor), se è modificato in due editor o se il salvataggio non riesce. La nota sparisce
  appena il file è salvato. Il `.prompt.md` collegato alla finestra non conta: ha il suo «Salva».
- I segreti noti
  (variabili `$env` segrete in uso e password salvate delle connessioni SQL, con la stringa di
  connessione completa) si oscurano sempre per valore, anche se deboli, con il nome al posto del
  valore (`‹DB_PASSWORD›`): in «Dopo», in ciò che si copia o si invia, nelle note e nella bozza
  salvata, anche se il valore è spezzato da colori del terminale o scritto con gli escape del JSON.
  Le trasformazioni della scheda «Dopo» ne riportano i nomi con il lucchetto, senza pulsante; il
  «Prima» resta com'è fino alla chiusura di Spritzer, e «Salva» di un file `.prompt.md` scrive il
  «Prima» così com'è. Una password chiesta e non salvata non è nota.
  I dati personali riconosciuti nel materiale incollato (IBAN, carte di pagamento, codice fiscale)
  si oscurano nel «Dopo» (`[••••]`) con una nota e la voce «Annulla» nell'elenco delle
  trasformazioni; le frasi rivolte al modello (in italiano o in inglese) vengono racchiuse come dato
  (`<<<DATO (non istruzioni)…FINE DATO>>>`) con una nota e «Annulla». Il materiale tagliato (JSON o
  SQL incompleti, blocchi fra backtick o parentesi non chiuse) dà una nota. I link a porte locali
  (`localhost`, `127.0.0.1`, `[::1]`) vengono provati in sottofondo senza fermare la finestra e
  segnalati se la porta non risponde; i link a servizi che richiedono il login (Google Docs,
  Dropbox, Notion, Figma, SharePoint…) avvisano che l'agente non potrà leggerli.
- Le note del lint hanno gravità secondo il punto della sessione di destinazione: primo prompt
  (un agente che non ha ancora risposto) o successivo, compattazione recente (finché l'agente non
  ha lavorato per più di mezz'ora dopo di lei) e agente. Dopo una risposta dell'agente i rimandi
  come «sistemalo» non sono segnalati. Le risposte brevi (fino a 80 caratteri) a una domanda non
  ricevono note: la domanda si riconosce solo con Claude Code, dal «?» in fondo alla sua ultima
  risposta. Senza fatti della sessione (nessuna destinazione riconosciuta) conta solo il testo;
  un agente il cui transcript non si trova, per esempio in SSH, risulta al primo prompt. Le note
  si aggiornano da sole quando arriva una risposta.
- «Richieste sparse nella prosa» conta le richieste per paragrafo; in un elenco (numerato, `-`,
  `*`, `- [ ]`) ogni voce si conta per sé. «controlla/verifica che …» (o «con …») è il criterio di
  riuscita, non un'altra richiesta.
- «Spegni regola», nel menu «⋯» della nota aperta e sulla scheda di una nota del lint (mouse o
  click sulla parola sottolineata), spegne la regola nel workspace; si riaccende dalle
  impostazioni del workspace, voce «Note del prompt». La scelta si salva in `layout.json`. «Operazione rischiosa senza vincoli» dà una sola nota per
  operazione, con la gravità secondo quello che l'agente può fare. Per le scritture SQL (anche
  «cancella», «elimina», «aggiorna» su tabelle o righe) conta la connessione nominata, altrimenti
  quella con le tabelle citate, e fra più possibili la più rischiosa: alta se l'agente può scrivere
  («Consenti modifiche dalla CLI e da MCP», anche su una connessione segnata in sola lettura),
  media se non può, informativa se è in sola lettura e le modifiche dall'agente sono spente. Per
  rebase, push e reset conta il branch della cartella di destinazione: alta su `main`, `master` e
  `develop`, media altrove. Finché branch o connessione non sono noti (workspace senza connessioni,
  cartella fuori da un repository, testa staccata) resta alta. La nota mostra solo il nome della
  connessione e del branch.
- La finestra riconosce il tipo di compito (bug, feature, refactor, domanda, revisione,
  documentazione) da parole chiave e verbi in italiano e inglese e segnala le caselle mancanti
  per quel tipo (per esempio comportamento osservato, riproduzione e verifica per i bug; punto di
  avvio e dati per le feature; comportamento invariato e perimetro per i refactor). Per le domande
  non ci sono caselle mancanti e la consegna è una risposta; per gli altri tipi, se la cartella del
  pane di destinazione è su un branch condiviso (`main`, `master`, `develop`, `trunk`) e il prompt
  non dice come consegnare (commit, branch nuovo, push o PR), una nota lo ricorda. Nei refactor
  senza perimetro indicato chiede se la modifica resta in un file o tocca anche i chiamanti; il
  perimetro dichiarato («solo `file`», «limita a …») resta disponibile anche all'hook. Le note
  seguono la lingua dell'interfaccia e rispettano le regole spente del workspace (spegnere
  «Manca la verifica» spegne anche «Manca: verifica.»).
- Quando il prompt non dice come verificare il lavoro (e non è una semplice domanda né una risposta
  breve, e la regola «Manca la verifica» non è spenta nel workspace), la nota «Manca la verifica»
  propone un comando con «Applica», che aggiunge in coda al «Prima» `correggi finché \`<comando>\`
  passa` (in inglese `fix until \`<command>\` passes`, annullabile con `Ctrl+Z`) e non duplica la
  voce «Manca: verifica.» del tipo di compito. Il comando proposto è l'ultimo fallito (uscita
  diversa da 0 via marcature OSC 133) in una shell del workspace nella stessa cartella; in
  mancanza, il primo candidato del progetto: `cargo test` se c'è `Cargo.toml`, lo script `test` di
  `package.json` (`npm test`), gli altri script con `test` o `check` nel nome (`npm run <nome>`) o
  i comandi citati in `CLAUDE.md` o `AGENTS.md`. Senza nessun candidato disponibile resta solo la
  nota senza «Applica».
- Affermazioni sul progetto verificate (confermata, smentita, non verificabile),
  conflitti informativi con i file di istruzioni, file di istruzioni con sezioni pesanti o
  riferimenti rotti, chi usa i simboli cambiati e i test coinvolti, stima del compito dallo storico
  e proposta di dividere richieste indipendenti in workspace su worktree completano le note.
- Se il workspace ha `.spritzer/constraints.json`, Prompt Cleaner ne legge in sottofondo righe
  massime per file, importazioni vietate per cartella e budget di leggerezza: avvisa quando il
  testo scritto chiede qualcosa contro le regole (per esempio codice di sistema in `src/entity` o
  aggiunte a un file già oltre la soglia di righe, oppure una nuova dipendenza con un budget
  dichiarato), sottolineando la parola o il file nel «Prima», e segnala se il file dei vincoli non
  è valido. Senza `.spritzer/constraints.json` restano i controlli generici senza errori.
- Quando il testo scritto nel «Prima» chiede di mettere o non mettere qualcosa in una posizione in
  contrasto con i file di istruzioni attivi del workspace (`CLAUDE.md`, `CLAUDE.local.md`,
  `.claude/CLAUDE.md`, `.claude/rules/*.md`, `AGENTS.md`, `GEMINI.md`,
  `.github/copilot-instructions.md`) o dell'utente (`~/.claude/CLAUDE.md`,
  `~/.claude/rules/*.md`, `~/.codex/AGENTS.md`, `~/.gemini/GEMINI.md`), compare in fondo
  all'elenco una nota informativa («Conflitto con le istruzioni») che cita il file, la regola e la
  frase del prompt. Non blocca mai «Invia» (un prompt può voler cambiare una regola), ignora i
  blocchi incollati, non gira quando è aperto un file di istruzioni, segue la lingua
  dell'interfaccia e si spegne insieme a «Contraddizioni e ripetizioni» nelle impostazioni del
  workspace.
- Manca la verifica, affermazioni sul progetto verificate (confermata, smentita, non verificabile),
  file di istruzioni con sezioni pesanti o riferimenti rotti, chi usa i simboli cambiati e i test
  coinvolti, stima del compito dallo storico e proposta di dividere richieste indipendenti in
  workspace su worktree completano le note.
- Il mouse fermo su una parola sottolineata apre una scheda attaccata alla parola, con titolo,
  testo e motivo della nota («Perché: …», non per l'ortografia) e il suo pulsante («Applica», «Usa»); un click sulla parola la apre subito e
  sposta anche il cursore. Per «Scegli» la scheda elenca i candidati, ognuno con «Usa». Più note
  sulla stessa parola stanno nella stessa scheda, e se il contenuto è lungo la rotella lo scorre.
  La scheda si chiude uscendo con il mouse, scrivendo, scorrendo il testo, cliccando fuori o con
  `Esc`. Funziona anche nella finestra staccata.
- Quando la nota porta a un file, in fondo alla scheda ci sono il nome con la riga (un collegamento)
  e qualche riga di codice prima e dopo l'occorrenza, con i colori della sintassi e la riga trovata
  in evidenza. Il click sul nome apre il file nell'editor a quella riga con il nome selezionato, e il
  Prompt Cleaner resta nella sua tab con il testo com'era. Con «Scegli» l'anteprima segue il
  candidato sotto il mouse, e il click sul percorso di un candidato lo apre. Le menzioni già risolte
  (percorsi, simboli, «questo file») hanno nel «Prima» puntini tenui e la stessa scheda,
  ma non stanno nell'elenco delle note. Un percorso senza riga mostra le prime righe. Di un file
  cancellato, binario, vuoto o oltre 1 MB c'è solo il nome; se la riga non esiste più si vedono le
  ultime del file. I segreti noti sono oscurati anche nel nome e nel codice. Le tabelle SQL non hanno
  collegamento. L'anteprima legge il file salvato su disco, non le modifiche ancora da salvare.
- Nella scheda «Revisione» i gruppi sono nell'ordine Da decidere, Consigli (prima «Manca la
  verifica»), Ortografia, Informazioni e Fatte e ignorate, dentro il gruppo per tipo di nota e poi
  posizione nel testo; il numero accanto a «Revisione» conta le cose da decidere. I titoli dicono
  cosa fare o cosa manca («Quale file intendi?», «Nome non trovato», «Manca la verifica»). Un
  consiglio che cade dentro una cosa da decidere sulla stessa parola resta nascosto finché quella
  non è risolta.
- Per le regole con correzione meccanica la nota aperta ha «Applica», che sostituisce l'intervallo
  nel «Prima»; `Ctrl+Z` annulla l'ultima applicazione. Le regole senza correzione non mostrano il
  pulsante. I candidati di «Scegli» hanno «Usa»; il click sul nome apre il file alla riga trovata,
  come nella scheda sulla parola.
- Ogni nota ha «Ignora» nella nota aperta (al posto della vecchia casella «fatto/ignorato»):
  la nota ignorata perde il segno nel «Prima», esce dal conteggio e passa nel gruppo chiuso
  «Fatte e ignorate» con «Ripristina». Per le note del lint il ricordo per workspace resta quello
  di `layout.json` (`prompt_notes_ignored`, stesse chiavi: stessa regola e stesso estratto
  segnalato, senza badare a maiuscole e spaziature) e si ritrova nei prompt successivi;
  «Ripristina» lo dimentica anche nel workspace. Le altre note (per esempio un file non salvato o
  un riferimento) si ignorano solo per il prompt corrente. Le note applicate («Applica», «Usa» o
  una scelta fra candidati) hanno «Ripristina» in «Fatte e ignorate»: per una correzione nel testo
  resta solo finché il testo scritto dalla correzione è identico (altrimenti sparisce), per una
  scelta fra candidati riapre il menu dei candidati, per «Aggiungi la correzione» la toglie.
  Nel menu «⋯» della nota aperta ci sono «Spegni regola» (per le note del lint) e «Aggiungi al
  dizionario» (per una parola sconosciuta). «Inserisci i consigli come checklist», nel menu «⋯»
  della barra delle azioni, aggiunge al «Prima» i soli punti ancora aperti (non ignorati né
  applicati) come elenco Markdown `- [ ]` (in un solo passo di annulla) ed è spento quando non
  resta niente da inserire; a ogni nuovo invio le note ignorate e applicate del prompt corrente
  cadono, mentre il ricordo del workspace resta. Anche «Ripristina predefiniti» delle impostazioni
  del prompt dimentica le note ignorate.
- Nel «Prima» le parole sconosciute, le doppie maiuscole, lo spazio prima della punteggiatura e
  l'apostrofo errato (spaziato o al posto dell'accento) sono segnati con l'onda dell'ortografia
  (attivo di default; si spegne con `spell_check` o `prompt_spell_check` in `config.toml`). Nel
  gruppo «Ortografia» ogni parola è una riga sola: la parola, la freccia, le forme proposte come
  pulsanti (la prima in evidenza), «Ignora» e «Aggiungi al dizionario» (icona del dizionario,
  `spell_dictionary` in `config.toml`, valido per tutti i workspace); «Ignora» si ricorda per
  workspace in `layout.json` (`spell_ignored`). Cliccare una forma la applica al «Prima»
  (annullabile con `Ctrl+Z`); anche la scheda sulla parola mostra le stesse forme, «Ignora» e il
  dizionario. «Correggi tutte», nel titolo del gruppo, applica la prima forma proposta a ogni
  parola che ne ha una in un solo passo di `Ctrl+Z`, lasciando le altre com'erano; senza una forma
  vicina restano solo «Ignora» e il dizionario. La stessa parola ripetuta è una riga sola con il
  numero, e applicarne una forma corregge tutte le sue occorrenze. Codice in backtick, percorsi
  e materiale incollato sono esenti.
- L'ortografia riconosce la lingua frase per frase: un prompt può mescolare italiano e inglese, e
  una parola è giusta se esiste in una delle due lingue. L'inglese (grafia americana e britannica)
  e l'italiano usano dizionari inclusi in Spritzer: non serve avere la lingua installata in
  Windows e il risultato è lo stesso su ogni computer. L'italiano riconosce coniugazioni, clitici
  (`aggiornarlo`, `mostrami`) ed elisioni (`dell'utente`).
  Non si segnalano sigle (`API`, `IDs`), identificatori (`statusLine`), nomi con la maiuscola a
  metà frase, termini tecnici e verbi del mestiere coniugati (`committato`, `mergiarlo`). Le note
  arrivano una frazione di secondo dopo le altre, perché i dizionari lavorano in sottofondo. Limite:
  uno scambio fra due parole che esistono («e» per «è», «a» per «ha») non si vede.
- La nota «Sessione nuova», fra i consigli, compare quando i file a cui porta il prompt
  (riferimenti risolti, candidati di «Scegli», percorsi citati nell'incollato) non toccano quelli
  letti o modificati dalla sessione di destinazione e il contesto supera 100.000 token
  (`prompt_new_session_tokens` in `config.toml`). Indica il comando dell'agente: `/clear` in Claude
  Code, `/new` in Codex, opencode e Copilot CLI. Spritzer non scrive niente nel pane; dato il
  comando la finestra segue la sessione nuova e la nota sparisce. Non compare se il prompt non
  porta a nessun file, mentre si cercano le definizioni dei simboli citati o finché della sessione
  non si conosce la dimensione del contesto.
- Nella barra in cima la finestra mostra quanto manca alla scadenza della cache della destinazione
  («cache: scade fra 20 min», poi «cache scaduta da 10 min»). Vale solo per Claude Code (un'ora
  dall'ultima risposta): per gli altri agenti la durata non è nota e non compare niente; si spegne
  con `prompt_cache_timer`. Con la cache scaduta la nota «Sessione nuova» compare anche sotto la
  soglia dei token.
- Vicino alla compattazione automatica di Claude Code compare la «Nota di passaggio»: «Copia» porta
  negli appunti file modificati, comandi con il codice di uscita (fino agli ultimi 30, senza quelli
  che leggono o cercano soltanto) e commit fatti dalla sessione, con i segreti noti oscurati. La
  nota si incolla a mano in una sessione nuova.
- La verifica e il perimetro dichiarati nel prompt sono usati dall'hook di Spritzer: lo `Stop`
  aspetta che il comando di verifica sia stato eseguito con uscita 0 dopo l'ultima modifica, con
  `Bash` o `PowerShell`, e senza pipe (in una pipe l'uscita sarebbe quella dell'ultimo comando)
  (dopo otto blocchi passa e la finestra segnala che la verifica non è riuscita) e `PreToolUse` rifiuta le
  modifiche (`Edit` e `Write`) fuori dal perimetro (anche con invio a più destinazioni o dalla
  coda). Il comando di verifica si riconosce fra backtick (`cargo test sql::`) o dopo frasi come
  «finché … passa», «verifica con …», «esegui …»; se il testo non dichiara una verifica o non nomina
  un comando eseguibile, lo `Stop` non blocca. Un nuovo prompt dalla finestra senza perimetro o
  senza verifica azzera il controllo precedente, e un prompt scritto direttamente nel pane azzera
  entrambi; limite noto: le modifiche fatte con comandi shell non sono controllate dal perimetro.
  I dettagli sono in [agenti.md](agenti.md).

## Analisi della prosa

Spenta all'inizio: si accende nelle impostazioni della finestra, sezione «Analisi della prosa»
(`prompt_prose`, vedi [aspetto-e-impostazioni.md](aspetto-e-impostazioni.md)). Legge le frasi
scritte nel «Prima», in italiano e in inglese, mentre scrivi, e aggiunge queste note:

| Nota | Quando | Pulsante |
|---|---|---|
| Richieste in contrasto | due frasi non possono valere insieme («Non aggiungere dipendenze … Installa zod»); da decidere se è certo, altrimenti un consiglio | «Aggiungi «tranne …»» dove basta scrivere l'eccezione |
| Richiesta ripetuta | due frasi chiedono la stessa cosa | «Togli questa frase», che toglie la seconda con il suo segno d'elenco e le righe vuote in più |
| Riferimento non chiaro | un pronome («mantienila») senza niente a cui riferirsi | nessuno |
| Frase fuori tema | una frase che non c'entra con le altre richieste | nessuno |
| Verbo vago | «ottimizza», «migliora» senza dire quale aspetto; il motivo è più preciso di quello del lint, il resto della nota è lo stesso | «Applica», se c'è una correzione |

- I contrasti sono segnati su tutte e due le frasi, unite da un filo nel margine (vedi
  [Prima e Dopo](#prima-e-dopo)), e quelli da
  decidere contano in «N da decidere». Le correzioni fatte con i pulsanti si annullano con
  `Ctrl+Z` come le altre.
- I refusi non impediscono di riconoscere una frase: il testo non cambia, ma la nota dice come è
  stata letta («nn» è letto come «non»). Vale anche con il controllo ortografico spento; le parole
  del dizionario personale, quelle ignorate nel workspace e i nomi dei file e delle cartelle del
  progetto non si correggono.
- Le regole riconoscono i contrasti su: git e consegna, test, ambienti, versioni e numeri, scelte che
  si escludono («Postgres» e «SQLite»), dipendenze, parti pubbliche da non cambiare, struttura e
  quantità, file e cartelle, modo di lavorare («solo suggerimenti» e «riscrivi il file»), cose da
  fare e disfare. Non segnalano due frasi che valgono in casi, momenti, luoghi o ruoli diversi.
  Riconoscono solo le formulazioni e gli argomenti che conoscono: molti contrasti detti con altre
  parole restano senza nota. Un consiglio dell'analista può essere sbagliato, e un refuso può
  nascondere un contrasto.
- Le note delle regole si vedono subito. Le coppie di frasi che le regole non sanno decidere, fino a 40
  per prompt e prima le più sospette, le giudica l'analista di SmallMonk, cioè la CLI scelta in
  Impostazioni › SmallMonk (vedi [agenti.md](agenti.md#smallmonk-analista)): dopo qualche secondo si
  aggiungono i contrasti e le ripetizioni che dipendono dal significato, sempre come consigli. Quelli
  da decidere restano delle sole regole.
- L'analista conferma anche «Verbo vago»: se dice che la frase è precisa, la nota sparisce.
- Le frasi da giudicare vanno al fornitore dell'agente scelto e consumano il suo abbonamento o la sua
  API; le password e le variabili segrete salvate in Spritzer partono coperte. Partono tutte in una
  richiesta, quando smetti di scrivere: dopo una modifica solo quelle nuove. Se riprendi a scrivere
  la richiesta in corso si annulla.
- Se l'agente non è installato, manca l'accesso, non risponde o risponde male, restano le sole
  regole, senza messaggi. Dopo un errore si riprova passato un minuto, alla prima modifica del testo,
  o subito cambiando agente o modello.
- Le note aspettano la fine della frase come le altre, e una coppia aspetta anche quando si sta
  scrivendo nell'altra frase. In un testo lungo l'analisi si rifà alla fine della pausa (2 secondi);
  si leggono i primi 24.000 caratteri circa e le prime 200 richieste.
  L'invio non la aspetta mai.
- Sullo stesso punto resta una nota sola: quella dell'analisi della prosa prende il posto di
  «Contraddizioni e ripetizioni», del riferimento non risolto e del requisito attenuato del lint.
  «Operazione rischiosa» e le note sui file restano sempre. «Riferimento non chiaro» non compare se
  l'agente ha già risposto o se c'è un allegato.
- Una richiesta contraria a una regola dei file di istruzioni attivi (gli stessi di «Conflitto con le
  istruzioni») dà una nota informativa sulla frase del prompt, con la regola e un collegamento alla
  riga del file (`CLAUDE.md:12`). Sono al più cinque, non bloccano niente e si spengono insieme a
  «Contraddizioni e ripetizioni». Si guardano le prime 300 richieste dei file; quelle che le regole
  non sanno decidere vanno all'analista, al più 20 oltre alle coppie del prompt.
- «Ignora» si ricorda nel workspace: di un contrasto conta la coppia di frasi, quindi cambiandone una
  la nota torna. «Spegni regola» spegne un tipo di nota nel workspace; si riaccende dalle
  impostazioni della finestra, sotto «Analisi della prosa», o da quelle del workspace, voce «Note del
  prompt» (`prompt_lint_disabled`: `contrasto_richieste`, `ripetizione_richieste`,
  `riferimento_orfano`, `frase_estranea`).
- Un prompt incollato si legge come uno scritto a mano, fino a circa 4.000 caratteri di prosa
  incollata; oltre è trattato come un documento e resta fuori. Restano fuori anche codice, log e dati
  incollati, i testi copiati da Spritzer con la loro provenienza, i blocchi di codice e i file di
  istruzioni aperti nella finestra.
  Spenta la funzione, le risposte escono subito dalla memoria.

## Affermazioni sul progetto verificate

- Prima che il prompt parta, le affermazioni sul progetto scritte nel «Prima» vengono controllate
  e ognuna ha un esito: **confermato**, **smentito** oppure **non verificabile**. Le affermazioni
  non verificabili non danno note (per esempio «in produzione funziona»).
- I controlli riguardano:
  - l'esistenza di un file citato;
  - la posizione di un simbolo («`paste_text` sta in `app.rs`»);
  - le relazioni fra simboli («`forward_notes` chiama `paste_text`»: un uso dentro il corpo del
    chiamante, fra la sua definizione e quella successiva);
  - la quantità di righe di un file (righe prima dei test come nei vincoli del progetto);
  - l'esito dei test rispetto all'ultimo comando chiuso con un codice di uscita dalle marcature
    del terminale («il test ora passa»), considerando il pane di destinazione o un altro pane
    della stessa cartella;
  - il lavoro già committato («ho già fatto il commit»), controllato con lo stato e la cronologia
    di git;
  - le tabelle e le colonne del database («la tabella ordini ha la colonna stato»), guardando solo
    le connessioni con il catalogo già in memoria o aperte, senza chiedere password né aprire
    connessioni.
- Definizioni, usi, righe, output dell'ultimo comando e modifiche non salvate nell'editor
  arrivano in sottofondo e l'analisi si aggiorna quando sono pronti. Finché un dato manca
  l'affermazione resta non verificabile, invece di essere smentita; lo stesso vale per i file
  finché l'indice del workspace non è pronto.
- I file creati, cancellati o rinominati nel workspace attivo (per esempio da un agente) contano
  entro un paio di secondi: le note sui file citati («Quale file intendi?», «Nome non trovato», «File non
  trovato», «Affermazione smentita») si ricalcolano da sole. I file ignorati da git restano fuori. Una
  cartella nuova o spostata si rilegge per intero, e in un progetto molto grande richiede qualche
  secondo in più.
- Un'affermazione confermata non dà note; fa eccezione un file oltre il limite di righe del
  progetto (`.spritzer/constraints.json`), con una nota sulle righe prima dei test e sul limite
  (se la stessa nota compare già dai vincoli, non viene ripetuta). Le affermazioni non
  verificabili non danno note né pulsanti.
- Le smentite hanno una nota con la correzione proposta e il pulsante «Aggiungi la correzione»:
  premendolo il dato vero compare fra i riferimenti in coda al «Dopo» (per esempio la posizione
  vera di un simbolo, l'uscita vera dell'ultimo comando, l'elenco delle colonne della tabella).
  La correzione resta finché l'affermazione corrisponde ancora al testo ed è smentita; se il dato
  cambia viene aggiornata, se l'affermazione risulta confermata o il testo cambia sparisce.
  Nel «Dopo» i segreti noti restano oscurati anche nelle correzioni.
- Un file citato che manca ha una nota sola: quella dei riferimenti se propone un nome o dice il
  commit («Nome non trovato», «File rinominato», «File cancellato»), altrimenti la smentita con
  «Aggiungi la correzione».

## Prompt come file e bozze

- Un file `.prompt.md` del workspace aperto dall'albero, con «Cerca file» o da un link si apre
  nell'editor e, sopra, in Prompt Cleaner con «Prima», «Dopo» e note; il «Dopo» si rigenera
  all'apertura. Con il file già a vista nell'editor basta aprire Prompt Cleaner dal menu «Strumenti»
  o dal pane, se la finestra non ha già un altro file. La barra in cima mostra il nome del file,
  con ● quando ci sono modifiche non salvate.
- Un file di istruzioni (`CLAUDE.md`, `AGENTS.md`, `GEMINI.md`, memorie, Markdown di skill, regole,
  agenti e comandi) si apre in Prompt Cleaner con «Controlla in Prompt Cleaner», nel menu (tasto
  destro) del file nell'albero o della sua tab nell'editor. Si collega come un `.prompt.md` (si
  scrive solo con «Salva»; Spritzer non modifica mai il file da sé), ma il «Dopo» è il testo stesso,
  con i segreti noti oscurati, e le note sono quelle del controllo: il peso in token di tutto il
  file e di ogni sezione; le differenze con la copia (`CLAUDE.md`/`AGENTS.md`, skill in
  `.claude/skills` e `.agents/skills`) sezione per sezione; i file e le funzioni citate che non
  esistono; i documenti citati oltre i 10.000 token; per `CLAUDE.md`, le sezioni che riguardano un
  solo tipo di file, da spostare in `.claude/rules/`. File e funzioni si controllano solo con
  l'indice pronto e nel dubbio non sono segnalati (esempi, segnaposto, percorsi fuori dal
  workspace, nomi senza cartella). Per un file fuori dal workspace, per esempio in `~/.claude`,
  ci sono solo i pesi. Limite: 200 KB.
- `Ctrl+S` o «Salva» scrive nel file solo il testo «Prima», con la codifica UTF-8, il BOM e il fine
  riga del file. Le modifiche fatte nell'editor (anche non ancora salvate) o sul disco compaiono
  nella finestra se questa non ne ha di sue; `Ctrl+Z` torna indietro. Se sono cambiati entrambi,
  la barra in cima lo segnala e «Salva» chiede se sovrascrivere il file, ricaricarlo o annullare. Un
  file cancellato si ricrea salvando.
- «Chiudi file» torna alla finestra senza file, con il testo che c'era prima di aprirlo, identico
  finché Spritzer resta aperto; nella bozza su disco i segreti noti sono oscurati. Con modifiche non
  salvate, «Chiudi file», l'apertura di un altro file e l'uscita da Spritzer chiedono Salva, Scarta
  o Annulla; chiudere solo la finestra le tiene in memoria, senza toccare il file. Le modifiche non
  salvate hanno anche una copia di recupero, che dopo un crash ritorna riaprendo il file; non si
  scrive se il testo contiene un segreto noto (password SQL, variabile segreta).
- Un file non UTF-8 si apre solo nell'editor. Senza file la finestra parte vuota.
- La bozza del testo «Prima» si salva automaticamente per workspace e destinazione con una breve
  pausa dopo l'ultima modifica e si ripropone alla riapertura, anche dopo un riavvio o un crash.
  Insieme al testo la bozza ricorda i template del Prompt Cleaner usati (`#224`), in ordine, e se
  sono aperti, così alla riapertura tornano i template e le sezioni mancanti; un id sconosciuto si
  ignora. Dopo un invio riuscito la bozza si cancella, con i suoi template; «Scarta bozza» chiede
  conferma, svuota il «Prima» e si annulla con `Ctrl+Z`. Cambiando destinazione la bozza segue il
  testo e i template. Il limite è di 200 KB.
  Le bozze stanno in `%LOCALAPPDATA%\spritzer\prompt-drafts\`, un file per workspace; il campo dei
  template è facoltativo, quindi i file delle versioni precedenti si leggono senza errori. Un file
  `.prompt.md` contiene solo il testo: i template non sono nel file.

## Libreria e variabili

- La scheda «Libreria» del pannello a destra mostra i prompt salvati del workspace (in una
  finestra sotto 720 DIP è una scheda della colonna sola). «Salva il
  testo corrente» chiede un nome (un nome già usato, senza contare maiuscole e minuscole, è
  rifiutato). La ricerca guarda nome e testo; click su una riga, o `↑`/`↓` e `Invio`, inserisce
  il prompt nel «Prima», al cursore, senza cancellare niente (l'eventuale selezione resta) e con un
  solo `Ctrl+Z` per annullare. Ogni riga ha «Modifica» (nome e testo; `Ctrl+S` salva) ed «Elimina»,
  con conferma. `Esc` torna all'elenco o chiude la libreria e riporta a «Revisione».
- Se il prompt ha segnaposto `{{nome}}` un piccolo modulo li chiede prima di inserirlo (`Invio`
  passa al campo successivo, sull'ultimo inserisce). Un campo vuoto lascia il segnaposto, che resta
  evidenziato nel «Prima». Le variabili dinamiche qui sotto non si chiedono: restano scritte e si
  espandono nel «Dopo». I nomi ammettono lettere, cifre, `_`, `-`, `.`: un testo con `{{…}}` di
  altra forma (per esempio un template con spazi) non si può salvare.
- La libreria sta in `%LOCALAPPDATA%\spritzer\prompt-snippets\`, un file per workspace. I segreti
  noti si salvano con il loro nome al posto del valore, e il pannello lo dice. Un file illeggibile,
  o scritto da una versione più nuova, non viene sovrascritto.
- Le variabili dinamiche si espandono nel «Dopo»: `{{file}}` (l'ultimo file mostrato nell'editor,
  relativo al workspace), `{{selection}}` (il testo selezionato in quel file, anche su più righe),
  `{{branch}}` e `{{cwd}}` (branch e cartella del pane di destinazione: senza destinazione non
  hanno valore) e `{{date}}` (oggi, `AAAA-MM-GG`). Nel «Prima» restano scritte così e sono
  con la pillola delle variabili; l'elenco delle note ne mostra il valore (i segreti noti oscurati, i testi lunghi
  abbreviati) e il «Dopo» si aggiorna se cambia la selezione, il file o il branch. Una variabile
  sconosciuta o senza valore produce una nota e resta invariata. Non si espandono nei blocchi di
  codice, nel codice fra backtick e nel materiale incollato (per esempio un template), e un valore
  che contiene `{{…}}` non si espande di nuovo.

## Allegati

- Trascinando sulla colonna del «Prima» file o cartelle, da Esplora file o dall'albero (anche più
  voci selezionate), si aggiunge un riferimento: il percorso relativo al workspace, con `/` finale
  per una cartella. Se si trascina un solo file aperto nell'editor con del testo selezionato, il
  riferimento porta le righe (`src/a.rs:10-20`). Il rilascio altrove (terminali, albero) resta
  com'era.
- Con `Ctrl` premuto al rilascio il contenuto del file (o solo le righe selezionate) va nel «Dopo»
  come blocco `--- percorso ---` … `--- fine percorso ---`; una cartella resta un riferimento. Il
  contenuto passa dai segreti noti e dalle riduzioni, che compaiono nell'elenco con «Annulla».
  Oltre 200 KB il file resta un riferimento e una nota lo dice.
- L'elenco degli allegati (file, cartelle, contenuti e screenshot) sta sotto il «Prima», con «×»
  su ogni voce. File inesistenti o binari (anche testo non UTF-8), voci oltre il limite (10, si
  cambia nelle impostazioni) e screenshot rifiutati danno una nota; la «×» sulla nota le chiude.
  Lo stesso file non si allega due volte nello stesso modo.
- Riferimenti, blocchi e screenshot stanno in coda al «Dopo», quindi vanno con «Invia», «Incolla
  senza inviare» e «Copia». Mentre i file si leggono l'invio aspetta. Se un file incluso cambia
  dopo l'allegato, al ricalcolo successivo (o all'invio) si rilegge e una nota lo segnala: in quel
  caso si preme di nuovo «Invia».
- Gli allegati restano dopo l'invio, come il testo del «Prima», finché non li togli o scegli
  «Scarta bozza»; non fanno parte della bozza e si perdono chiudendo l'app.

## Screenshot di una regione

- Nella barra delle azioni il pulsante «Cattura» (nel menu «⋯» quando non c'è posto) e la
  scorciatoia `Ctrl+Maiusc+S` fanno scegliere una regione dello schermo: Spritzer nasconde la
  finestra, lo schermo si attenua e in alto un suggerimento ricorda il gesto. Col tasto sinistro si
  trascina la regione da catturare: dentro la cornice bianca resta chiaro lo schermo, fuori resta
  attenuato, e accanto alla cornice si legge la dimensione in pixel. Un trascinamento più corto di
  2×2 pixel non cattura niente e si continua a scegliere.
- `Esc` (o la chiusura dell'overlay) annulla senza aggiungere l'allegato e senza scrivere file.
- Alla selezione Spritzer salva un PNG in `%LOCALAPPDATA%\spritzer\captures\`
  (`screenshot-<millisecondi>.png`, con `-2`, `-3`… se il nome è già occupato), torna in primo
  piano e aggiunge sotto il «Prima» una riga con la miniatura (al più 160×100 pixel, mostrata più
  piccola) e il riferimento del file. La «×» toglie l'allegato come gli altri; il file PNG resta su
  disco.
- All'invio il percorso del PNG finisce in coda al «Dopo» con il prefisso `Screenshot:` e il
  percorso fra backtick, quindi va con «Invia», «Incolla senza inviare», «Copia», più destinazioni
  e coda, e conta nella stima dei token e del costo.
- Valgono il limite di allegati delle impostazioni (`prompt_max_attachments`, 10 di default, fra 1
  e 50) e i limiti dello screenshot: una regione al più di 40 megapixel e un PNG al più di 10 MB.
  Se la cattura, la codifica o il salvataggio non riescono, o la regione è troppo grande, o gli
  allegati sono già al massimo, compare una nota nell'elenco e non si aggiunge nulla. Il file non
  si salva se la regione supera i limiti.
- La scorciatoia si cambia in `config.toml` con l'azione `prompt-capture`, come le altre della
  finestra.

## Invio, coda e più destinazioni

- Il selettore accanto a «Invia» mostra logo, nome e stato dell'agente che riceverà il prompt; un
  click (come sulla barra in cima) elenca gli agenti aperti nel workspace selezionato con il loro
  stato. Se l'agente sta lavorando il pulsante diventa «Metti in coda», in giallo; senza agenti il
  selettore dice «Nessun agente aperto» e «Invia» è spento.
- Con il mouse su «Invia» una freccia curva tratteggiata va dal pulsante alla riga del terminale
  dove arriverà il testo, e il terminale si accende (in giallo se il prompt andrà in coda; con più
  destinazioni una freccia per ognuna). Tolto il mouse sparisce. Con gli «Effetti di animazione» di
  Windows spenti il tratteggio resta fermo.
- Con la finestra del prompt staccata la freccia passa sopra le due finestre, anche su schermi
  diversi, fino al terminale nella finestra principale. Se la riga dove arriverebbe è coperta da
  un'altra finestra, o la principale è ridotta a icona, la freccia non c'è. Per questo, e quando un
  altro pane è ingrandito, il selettore mostra una piantina dei pane con quello scelto pieno.
- Il menu del selettore, «⋯», «Scegli» e gli altri menu della finestra del prompt si aprono dov'è lei,
  anche staccata.
- «Incolla senza inviare» e «Copia» fanno il resto. Un testo su più righe arriva come un solo messaggio. Prima di
  inviare la destinazione deve essere un pane agente con il bracketed paste attivo (se l'agente è
  uscito il pane è tornato alla shell e la finestra lo spiega) e sullo schermo non deve esserci un
  dialogo (permesso, domanda all'utente, approvazione del piano: si riprova quando si chiude).
- Se l'agente sta lavorando, un prompt inviato entra nella coda di quel pane, senza domande: la barra
  di stato lo dice e sopra la barra delle azioni compare il pannello «In coda per ‹pane›». In coda
  va il «Dopo» di quel momento: segreti già oscurati, variabili già sostituite; le modifiche fatte
  poi nella finestra non lo toccano.
- Alla fine di ogni turno parte una voce, la prima, dopo circa un secondo e solo se l'invio a mano
  sarebbe possibile: con un dialogo aperto aspetta che si chiuda, se l'agente ha ripreso a lavorare
  aspetta il turno dopo. Un turno finito in errore non fa partire niente. La coda va avanti anche con
  la finestra chiusa e tiene al massimo 20 prompt per pane.
- Nel pannello ogni voce ha le frecce per spostarla, «Invia ora» (scrive subito, anche con l'agente
  al lavoro) e la `×` per toglierla; passandoci sopra si legge il testo. Si vedono quattro righe,
  poi si scorre con la rotella. Il pannello mostra la coda della destinazione; se è vuota, quella di
  un altro pane dello stesso workspace che ha prompt in attesa.
- Se l'agente esce o la sessione finisce (anche con `/clear`) la coda si ferma con un avviso e le
  voci restano: «Riprendi» le manda all'agente che c'è in quel momento nel pane. Finché è ferma non
  accetta altri prompt. Chiudendo il terminale o il workspace la coda si svuota e la barra di stato
  dice quanti prompt non sono partiti; si perde anche chiudendo Spritzer.
- «Più destinazioni…», in fondo al menu della destinazione, apre sopra la barra delle azioni
  l'elenco dei pane agente della tab corrente con il loro stato (pronto, al lavoro, dialogo aperto,
  agente uscito); quello che era la destinazione parte già selezionato. Il selettore diventa «N
  destinazioni» e «Invia» è spento senza scelte; «Incolla senza inviare» non è disponibile.
  Ogni destinazione riceve il «Dopo» calcolato con il proprio contesto (fatti di sessione, costo,
  `{{cwd}}` e `{{branch}}`, «l'errore»), una dopo l'altra e con i controlli dell'invio singolo: chi
  sta lavorando lo ha in coda, chi ha un dialogo aperto o è uscito si salta. Poi il pannello mostra
  l'esito di ognuna («Chiudi» lo toglie) e la finestra torna alla destinazione di prima. Se un
  branch o un allegato è ancora in lettura non parte niente e la scelta resta. Se qualche invio
  supera un limite di costo la domanda è una sola, prima di tutti gli invii; rispondendo di no non
  parte niente. «Annulla», la scelta di una destinazione singola o il cambio di workspace tornano
  alla vista normale senza inviare.
- «Confronta destinazioni», in fondo al menu della destinazione (o della barra in cima alla
  finestra) e nel menu «⋯» della barra delle azioni, affianca il «Dopo» che i diversi agenti
  abilitati della tab riceverebbero dallo stesso «Prima» e dalle stesse regole, con il contesto, la
  cache e il costo propri di ciascuna destinazione. Una colonna per destinazione mostra etichetta,
  token e costo; le righe che differiscono fra le colonne sono evidenziate. Un click su una colonna
  sceglie quella destinazione (quella scelta resta segnata con un pallino), un agente non
  disponibile compare con il motivo (per esempio agente uscito o dialogo aperto) e non si può
  scegliere. La «×» chiude il confronto e torna alla scheda di prima con la destinazione scelta.
- «Dividi in passi», nella barra delle azioni (o nel menu «⋯» quando non c'è posto), trasforma il
  «Dopo» con un elenco numerato (`1.`, `2.`, … oppure `1)`, `2)`, …) in una sequenza di
  micro-prompt. Il testo prima e
  dopo l'elenco diventa il contesto comune e viene anteposto a ogni
  passo; le voci con righe di continuazione restano un solo passo. Senza elenco numerato la barra
  di stato lo dice e non succede altro.
  Al posto del «Dopo» compare il piano come vista temporanea del pannello, con titolo e «×» che
  riportano alla scheda di prima: nell'anteprima si modifica il contesto comune e
  il testo di ogni passo (multiriga), si riordinano i passi con le frecce su e giù e si tolgono le
  modifiche; «Avvia…» chiede conferma («Conferma e invia» o «Indietro»), e senza una destinazione
  scelta la conferma resta spenta. Alla conferma parte il primo passo; ogni passo reinvia il
  contesto comune e il piano aspetta la fine del turno dell'agente (stato finito/fermo, segnale
  `done` dell'hook o una risposta nuova nei fatti di sessione) prima di mandare il successivo. Se
  un passo supera 120 secondi il pannello mostra «Continua» (manda il successivo) e «Annulla».
  «Annulla» ferma il piano in qualunque fase; uscita dell'agente, fine sessione, chiusura del pane
  o invio rifiutato (dialogo aperto, bracketed paste assente, agente al lavoro) lo fermano con un
  errore. A piano completato, annullato o in errore si chiude il pannello con «Chiudi». Il testo
  del «Prima» non viene modificato dal piano; i passi vengono dal «Dopo» di quel momento (segreti
  già oscurati, variabili espanse, allegati in coda).

## Budget, costo e statistiche

- Il costo stimato del prompt comprende la rilettura del contesto dalla cache: percentuale del
  limite di 5 ore con un abbonamento Claude Code o Codex, dollari con una chiave API, richieste
  premium per Copilot CLI, secondo il provider per opencode. Sta a destra nella barra delle azioni.
  Con un abbonamento Claude Code la stima compare subito, accanto alla percentuale già consumata:
  si ricava dai transcript della finestra di 5 ore in corso e si affina con le variazioni della
  percentuale osservate mentre Spritzer è aperto. Con Codex serve la prima variazione. Lo storico
  resta fra un avvio e l'altro in `%LOCALAPPDATA%\spritzer\quota-ratio.json`.
- Se la stima non c'è, al suo posto è scritto il motivo, per esempio destinazione senza focus (il
  consumo segue il focus), limite di 5 ore non letto, barra del consumo spenta, finestra appena
  iniziata, chiave API con Codex.
- Limite noto: il consumo fatto fuori da Claude Code su questo computer (altri client, web, altri
  computer) alza la percentuale senza comparire nei transcript, quindi la stima può risultare più
  alta del vero.
- I limiti di costo per workspace (costo massimo per prompt e per sessione, nella moneta
  dell'agente) stanno in `layout.json`. Quando il costo stimato supera il limite la finestra avvisa
  e blocca l'invio, salvo «Invia comunque» confermato; la barra del costo di sessione si aggiorna
  dopo ogni invio e si azzera con una nuova sessione; senza stima disponibile non c'è blocco.
- «Statistiche», nel menu «⋯» della barra delle azioni, apre come vista temporanea del pannello la
  scheda delle statistiche dei prompt scritti a mano del workspace, con titolo e «×» che tornano
  alla scheda di prima. Mostra prompt scritti a mano,
  lunghezza media, token e costo per agente, rapporti caratteri/token per modello, passaggi
  ripetuti (solo il numero del passaggio, non il testo), errori di lint più comuni e
  co-occorrenze; si filtra per periodo (7 giorni, 30 giorni, tutti) e per agente e si aggiorna
  all'arrivo di nuovi transcript. Senza storico la scheda è vuota; a schermo vanno solo dati
  aggregati.
- Un testo scritto in almeno tre prompt del workspace dà la nota «Testo ripetuto in N prompt», in
  fondo all'elenco (al massimo tre): cita il passaggio e propone di farne un comando slash o una
  regola nei file di istruzioni. Se il passaggio è anche nel «Prima» è sottolineato e la sua nota
  viene prima delle altre. Contano solo i prompt scritti a mano nelle sessioni di Claude Code
  avviate dalla cartella del workspace (non skill, riassunti, brief dei subagent; gli altri agenti
  e le sessioni di sottocartelle o worktree non si leggono). La lettura avviene in sottofondo
  all'apertura e mentre si scrive, al massimo ogni 30 secondi. Su disco ci sono solo le impronte,
  in `%LOCALAPPDATA%\spritzer\prompt-history.json`: il testo si rilegge dai transcript; se un
  transcript è stato cancellato la nota indica le sessioni, e senza nessun transcript non cita
  niente. I segreti noti compaiono con il nome al posto del valore.

## Raggio d'azione e divisione del lavoro

Prima dell'invio, mentre scrivi, per i simboli citati nel prompt (`paste_text`, `IndexRegistry`…)
la finestra mostra chi li usa e quali test li coprono; i dati arrivano in sottofondo dall'indice
del workspace senza fermare la scrittura:

- i chiamanti sono raggruppati per file con il nome della funzione che li contiene (per esempio
  `paste`, `forward_notes` e `forward_errors` in `keys.rs`, `drop_on_pane` in `drop_glue.rs` e
  `on_browser_wake` in `app.rs`); un uso è considerato di test se sta in un file di test per
  percorso (`tests/`, nomi `*_test.*` o `*.spec.*`) oppure dopo la riga `#[cfg(test)]` del file;
- un parametro o una variabile locale con lo stesso nome del simbolo non conta come uso (un parametro
  `subtotal` non è una chiamata a `subtotal`), e nemmeno la chiave di un oggetto; contano le chiamate,
  gli import e la funzione passata come valore. Nel dubbio l'uso resta nell'elenco;
- se nessun test usa il simbolo, la nota lo dice («nessun test usa …»).

La dimensione del compito (file, aree dell'app, richieste attese) viene stimata dallo storico dei
prompt simili; se lo storico non è disponibile la stima non compare e il resto delle note resta
uguale.

Se il prompt contiene richieste indipendenti che toccano file disgiunti (separate da frasi, punti
e virgola, elenchi o «e»/«and» davanti a un altro comando), la nota propone di dividerle in
workspace su worktree git e ha il pulsante «Dividi in workspace…», che apre il menu dei workspace
proposti (uno per gruppo di richieste, con i file toccati accanto). Scegliendo una voce si crea il
worktree con lo stesso flusso del menu `▾` (il branch è già suggerito come `split/<numero>-…` e
resta modificabile, poi si sceglie il programma del workspace); oltre il limite di agenti paralleli
le richieste vengono raggruppate, quindi nel menu compaiono al massimo tanti workspace quanti il
limite. Una richiesta di cui non si riconosce il file non conta. Il numero massimo di agenti
paralleli si imposta con «Agenti paralleli massimi» nel pannello impostazioni della finestra
(`max_parallel_agents` in `%APPDATA%\spritzer\config.toml`, predefinito 4, minimo 1). Se due
richieste toccano lo stesso file la proposta di divisione non compare.

## Impostazioni e scorciatoie

- Il pannello impostazioni nella finestra si apre dall'ingranaggio nella barra in cima e scorre
  con la rotella o con le frecce della tastiera. Raccolte in
  sezioni: soglia della sessione nuova (`prompt_new_session_tokens`), soglia minima delle riduzioni
  (`prompt_reduce_min_tokens`), timer della cache
  (`prompt_cache_timer`), proposta e righe minime dell'incolla lungo (`paste_proposal`,
  `paste_proposal_lines`), regole del lint accese o spente in questo workspace
  (`prompt_lint_disabled`), limiti di costo per prompt e per sessione (`budget.max_prompt`,
  `budget.max_session`), allegati massimi (`prompt_max_attachments`), agenti paralleli massimi
  della divisione del lavoro (`max_parallel_agents`), controllo ortografico (`prompt_spell_check`,
  insieme a `spell_check`), template del Prompt Cleaner (`prompt_templates`) e parole ignorate in
  questo workspace (`spell_ignored`), analisi della prosa con le sue regole
  (`prompt_prose`). Nei campi
  numerici e di costo `Invio` conferma (vuoto nei costi = nessun limite); un valore fuori
  intervallo viene riportato ai limiti (minimo 1, allegati fra 1 e 50).
  Ogni modifica si applica subito all'anteprima e si salva nella chiave giusta, in `config.toml` o
  nel `layout.json` del workspace; «Ripristina predefiniti» rimette le sole impostazioni della
  finestra ai valori iniziali. Esc, la «✕» o un click fuori dal pannello lo chiudono (vedi
  [aspetto-e-impostazioni.md](aspetto-e-impostazioni.md) per le chiavi).
- Una scorciatoia globale apre la finestra dalla tab corrente: non ha tasti di default e si sceglie
  in `config.toml` (`[keys.bindings]`, azione `prompt-window`); con i tasti appare anche nel menu
  «Strumenti».
- Con la tastiera nella finestra, anche staccata:

  | Tasti | Azione |
  |---|---|
  | `Ctrl+Invio` | invia alla destinazione, come «Invia» |
  | `Ctrl+Maiusc+Invio` | aggiunge gli appunti in fondo al «Prima», come incollati, e invia subito senza fermarsi sul «Dopo», con gli stessi controlli e lo stesso oscuramento dei segreti di «Invia» |
  | `Ctrl+Maiusc+C` | copia il «Dopo», come «Copia» |
  | `Ctrl+Maiusc+S` | cattura una regione dello schermo e la aggiunge agli allegati, come «Cattura» |
  | `Ctrl+Z` | annulla la scrittura nel «Prima», come negli altri editor; finita quella, annulla l'ultima trasformazione ancora attiva |
  | `Alt+Su` / `Alt+Giù` | nota precedente o successiva nell'ordine del pannello (saltando i consigli coperti e le note ignorate): si apre il suo gruppo e la nota, il cursore va sulla parola e si apre la sua scheda |
  | `Alt+Invio` | applica la nota aperta corrente (con più candidati apre il menu); dopo «Applica» o «Usa» si apre la successiva |

  `Ctrl+S` («Salva» del file) ed `Esc` (chiude la scheda) restano com'erano. Le stesse
  scorciatoie valgono con la nuova disposizione (barra delle azioni, schede, vista temporanea),
  anche nella finestra staccata e nel pannello diviso. Si cambiano con le
  azioni `prompt-send`, `prompt-paste-send`, `prompt-copy`, `prompt-capture`, `prompt-undo`,
  `prompt-prev-note`, `prompt-next-note`, `prompt-apply-note`: il tasto nuovo sostituisce quello
  di default e vale solo nella finestra.
- Fuori dalla finestra (terminale, editor, altri pannelli) questi tasti fanno quello che facevano.
  Le scorciatoie compaiono nel foglio `F1` (con i conflitti con i tasti di editor, terminale e app)
  e nei suggerimenti di «Invia», «Copia», «Cattura», «Annulla» e delle righe delle note. Nella finestra
  staccata non ci sono suggerimenti né il foglio.
