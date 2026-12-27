# Editor e visualizzatori

I file aperti dall'explorer si mostrano nel pannello accanto all'albero, senza coprire i
terminali, largo quanto si vuole trascinandone il bordo. Senza terminali nella pagina l'editor
prende tutto lo spazio e torna alla larghezza di prima quando ne riappare uno.

## Tab dei file

- Ogni documento (testo, anteprima Markdown, prompt `.prompt.md`, immagine, PDF, diff, `.http`,
  console REST/SOAP/SQL) è una tab con nome, ● se modificato e un segno del tipo; aprire un file
  già aperto passa alla sua tab.
- Click centrale chiude; «» N» per le tab che non ci stanno.
- `Ctrl+W` chiude, `Ctrl+Tab` / `Ctrl+Shift+Tab` passano alla successiva/precedente (solo con il
  pannello dell'editor attivo; azioni `close-file-tab`, `next-file-tab`, `prev-file-tab`).
- Ogni tab ricorda il suo stato (testo, annulla, posizione, connessione e risultati SQL), anche
  cambiando workspace e tornando.
- Si aprono file di qualunque dimensione: il limite è solo la memoria del computer. La tab
  compare subito con l'indicatore di caricamento («Caricamento…» nel pannello e cerchietto sulla
  tab) e il file si legge e si decodifica senza bloccare l'interfaccia; finché carica la tab si
  può chiudere o cambiare. A fine caricamento il file si usa come sempre (evidenziazione,
  ricerca, modifica, salvataggio, codifica). Se il file è sparito, non si legge o è binario
  compare un avviso e la tab di caricamento si chiude. Chiudendo e riaprendo un file mentre
  carica, resta valida solo la riapertura nuova.
- «Riapri con codifica» rilegge il file senza bloccare l'interfaccia: finché non è pronto resta
  il testo di prima, con l'indicatore di caricamento; se la rilettura fallisce il testo e la
  codifica restano com'erano. Anche il diff si prepara in background con lo stesso indicatore.

## File di prompt `.prompt.md`

- Un file del workspace il cui nome finisce in `.prompt.md` (maiuscole indifferenti, anche con
  spazi e caratteri Unicode nel percorso) è un prompt lungo: la sua tab parte in **Modifica** e ha
  un segno `>_` dedicato, sulla tab, nell'albero dei file, in Cerca file e in cerca nei file. Anteprima e vista
  affiancata restano disponibili.
- Aprendolo dall'albero, con Cerca file o da un link si apre anche Prompt Cleaner collegato al file
  (vedi [finestra-prompt.md](finestra-prompt.md)); la tab del file resta nella barra per modificarlo
  come testo. I salti a una riga (cerca nei file, simboli) restano nell'editor.
- Il file contiene solo il testo del prompt (il «Prima» di Prompt Cleaner): non ha intestazioni né
  metadati di Spritzer. Il salvataggio tiene BOM e fine riga del file.

## Vista divisa e finestre staccate

- Due gruppi affiancati, ognuno con le sue tab: «Apri a lato» (menu della tab, `Ctrl+\`, azione
  `open-to-side`) sposta il documento nell'altro gruppo; divisore trascinabile; un gruppo vuoto
  richiude la divisione.
- Una tab trascinata fuori dalla finestra si stacca in una finestra che segue il mouse (anche
  «Stacca in una finestra»); trascinando la finestra sul pannello dell'editor si riattacca, con le
  zone sinistra, destra e centro evidenziate. I fogli `.sql` non si staccano.

## Modifica

- Evidenziazione della sintassi secondo il tipo di file (anche `.sql` e `.http`). I colori dei
  token vengono dalla palette di sintassi del tema dell'editor (`editor_theme`, che se vuoto o
  sconosciuto segue il tema dell'app; vedi [aspetto-e-impostazioni.md](aspetto-e-impostazioni.md#temi)):
  lo stesso vale per i blocchi di codice dell'anteprima Markdown, per il corpo e la risposta del
  Modulo `.http`/SOAP, per il visualizzatore JSON/XML dei risultati SQL e per le istruzioni
  dell'analisi delle sessioni SQL. Sfondo, testo normale, numeri di riga, selezione, gutter,
  bordi e il resto della UI restano del tema dell'app; `Text` e `Strong` del Markdown restano il
  colore del testo dell'app.
- Il cursore lampeggiante è disegnato da Spritzer; il caret di sistema di Windows non compare mai
  sopra l'editor, i menu o i pannelli: resta solo come punto invisibile per l'IME, che apre ancora
  la composizione accanto al cursore. Quando l'editor perde il focus (terminale, altra finestra,
  menu o pannello aperto sopra) il caret di sistema viene distrutto e ricreato al ritorno.
- Il cursore lampeggia alla velocità impostata in Windows (se Windows dice «non lampeggiare» resta
  sempre acceso). Ogni tasto o click lo riaccende e riparte il conteggio, quindi non lampeggia
  mentre scrivi; dopo circa 30 secondi senza input resta acceso e fisso. Vale per l'editor, le
  aree di testo del Modulo `.http` e i campi a riga singola (impostazioni, doppio Shift, Cerca
  nei file, filtro dei risultati SQL, `$env`, launcher, rinomina nell'albero). Senza focus
  l'editor mostra il cursore attenuato e fisso. Il cursore sta sempre sotto menu, popup e pannelli.
- `Ctrl+S` salva; chiudendo un file modificato si sceglie salva, scarta o annulla.
- Incollando testo con fine riga di Windows e poi unendo due righe (Backspace a inizio della
  riga successiva o Canc a fine della precedente), l'intera riga unita resta visibile.
- Se Prompt Cleaner cita un file con modifiche non salvate nell'editor, avvisa che l'agente
  leggerà la versione su disco e offre «Salva e invia», che salva e poi invia; i file non citati
  non danno avvisi.
- Zoom del contenuto con `Ctrl+=`/`Ctrl+-`/`Ctrl+0` quando il pannello ha la tastiera: per testo,
  anteprima e diff cambia solo il testo dei file, non l'interfaccia né i terminali; salvato come
  «Testo dell'editor» (50–300%). Un'immagine o un PDF aperti hanno invece lo zoom proprio del
  visualizzatore (vedi [Immagini](#immagini) e [PDF](#pdf)).
- Rotella orizzontale e inclinazione della rotella scorrono di lato; le scrollbar si trascinano e
  un click sulla traccia scorre di una pagina.
- `Ctrl+click` sui nomi nei file di codice: vedi [ricerca.md](ricerca.md).

### Ricerca e sostituzione

`Ctrl+F` nell'editor e nell'anteprima Markdown: occorrenze evidenziate, successiva/precedente,
conteggio. Opzioni parola intera (`Alt+W`), maiuscole/minuscole (`Alt+C`), espressione regolare
(`Alt+R`), con pulsanti e tooltip; una regex non valida si segnala senza bloccare. Le scelte
restano da un file all'altro.

### Formattazione

`Ctrl+Shift+L` (azione `format-document`) formatta il documento o la selezione, annullabile con un
solo `Ctrl+Z`: JSON (commenti e numeri intatti), XML/HTML, CSS, SQL, TOML/YAML/INI (solo
spaziatura), Markdown (tabelle e spazi), corpo JSON/XML dei `.http`. Un testo non valido non si
tocca: messaggio con riga e motivo.

## Codifiche

- Si aprono e salvano UTF-8 (con o senza BOM), UTF-16 LE/BE con BOM, Windows-1250…1258 e
  ISO-8859-1…16. Salvando si mantiene la codifica del file.
- All'apertura: un BOM decide, poi UTF-8 se valido, poi la codifica predefinita (quella del
  workspace, altrimenti quella generale, Windows-1252 se non scelta). I file nuovi sono UTF-8
  senza BOM.
- La barra di stato mostra la codifica; un click apre «Riapri con codifica» (rilegge dal disco,
  con conferma se ci sono modifiche) e «Salva con codifica». La scelta si ricorda per file nel
  workspace e vince sul rilevamento; scegliendo di nuovo quella rilevata il ricordo si toglie.
- Se un carattere non è rappresentabile nella codifica il salvataggio non avviene e la barra di
  stato suggerisce «Salva con codifica… UTF-8».
- Codifica predefinita generale: impostazioni, categoria «Editor» (`editor_encoding`); del
  workspace: ingranaggio del workspace.
- Diff e anteprima usano la stessa codifica del file.

## Anteprima Markdown

- Sorgente, anteprima o le due affiancate, con scorrimento sincronizzato nei due sensi.
- Supporta tabelle (allineamento, a capo nelle celle, scorrimento orizzontale), blocchi di codice
  con sintassi, citazioni, avvisi GitHub (`> [!NOTE]`…), liste di attività, annidate e numerate,
  note a piè di pagina, barrato, linee, `<details>`/`<summary>`, codice in linea, link e ancore
  interne.
- Immagini locali e remote (anche badge SVG), blocchi HTML dei README (`<p align="center">`,
  `<a><img></a>`), diagrammi Mermaid.
- Selezione e copia del testo (anche celle e codice), ricerca con `Ctrl+F`.
- Un click su un diagramma o su un'immagine lo apre in una scheda del [visore
  immagini](#immagini), con zoom, minimappa e trascinamento; se l'immagine è dentro un link si
  segue il link.
- Un click su un link a un file o a una cartella esistente apre la destinazione: il percorso può
  essere relativo alla cartella del file `.md` (anche con `..`), assoluto o `file://`, con `%20` e
  simili e con `/` o `\`. Un file si apre in una tab dell'editor (riusa quella già aperta), le
  immagini nel visualizzatore; una cartella si espande e si seleziona nell'albero. Se il percorso
  non esiste non succede nulla (la manina compare comunque). Un file fuori dalla cartella
  dell'albero si apre ma non si seleziona; una cartella fuori dall'albero non fa nulla.
- Un link `file.md#ancora` apre il file in anteprima (anche se era aperto in modifica) e scorre
  al titolo indicato, con la stessa regola delle ancore interne; se l'ancora non esiste il file
  resta in cima. I link `http(s)` e `mailto` si aprono nel browser come prima.

## Immagini

- PNG, JPEG, GIF, WebP, BMP, ICO, SVG… aperte dall'albero: all'apertura l'immagine è adattata
  all'area (mai ingrandita oltre il 100%).
- Nello stesso visore si guardano i diagrammi e le immagini cliccati nell'anteprima Markdown o in
  una [conversazione](conversazioni.md#messaggi). Un'immagine del disco è la scheda del suo file; i
  diagrammi e le immagini che non sono file del disco hanno una scheda che non si ritrova alla
  riapertura di Spritzer.
- Zoom proprio del visualizzatore, reale in percentuale: 100% = un pixel dell'immagine per pixel
  DIP, da 10% a 800%. `Ctrl+=`/`Ctrl+-` cambiano lo zoom di un'immagine alla volta e `Ctrl+0` la
  riadatta all'area; editor, anteprima e terminali non cambiano.
- Nella barra di stato del visualizzatore c'è un cursore dello zoom con accanto la percentuale
  reale (es. «100%»). La scala è logaritmica fra 10% e 800%: clic sulla traccia porta lo zoom lì,
  il pollice si trascina, e con il cursore selezionato (click sul cursore) le frecce su/giù e
  destra/sinistra cambiano lo zoom di uno scatto, `Home` va al 10% e `Fine` all'800%. A ogni
  cambiamento la vista resta centrata sul punto attorno a cui si zooma (al centro dell'area per
  cursore e frecce).
- `Ctrl+rotella` ingrandisce/rimpicciolisce attorno al puntatore; la rotella semplice e
  `Shift+rotella` scorrono come prima.
- Scrollbar verticale a destra e orizzontale in basso, visibili solo quando l'immagine supera
  l'area: il pollice si trascina (anche uscendo dall'area), un click sulla traccia scorre di una
  pagina nella direzione del click e al passaggio del mouse il pollice si evidenzia; il cursore
  diventa una manina sulle scrollbar.
- Scorrimento con la rotella (Shift per l'orizzontale), inclinazione, frecce, Pagina su/giù,
  Home/Fine e con le scrollbar; trascinando col tasto sinistro sul corpo dell'immagine la vista
  si sposta (cursore a manina), senza intercettare intestazione e scrollbar. L'immagine resta
  centrata finché sta tutta nell'area.
- Quando l'immagine supera l'area visibile, in basso a destra del corpo compare una minimappa:
  l'anteprima ridotta dell'immagine (proporzioni rispettate, al massimo circa 160×120 DIP, con
  un margine dai bordi e senza coprire le scrollbar), un velo sul resto e il riquadro di ciò che
  si vede. Il riquadro segue zoom e scorrimento; un click sulla minimappa porta il riquadro sotto
  il puntatore e trascinandolo la vista si sposta (cursore a manina), senza interferire con il
  trascinamento dell'immagine né con le scrollbar. Se l'immagine sta tutta nell'area la minimappa
  non compare.
- `Esc` toglie la tastiera al pannello, ✕ chiude la tab.

## PDF

- Un file `.pdf` aperto dall'albero, da Cerca file o da un link si apre in una tab in sola
  lettura, come il visualizzatore di immagini: il documento si carica in background e la tab
  mostra «Caricamento…» finché non è pronto; il file non viene mai modificato.
- Le pagine sono disposte in colonna continua, centrate, con margine attorno alla pila e spazio
  fra una pagina e l'altra. Ogni pagina mostra un segnaposto finché la sua immagine non è pronta
  e, se il rendering di quella pagina fallisce, un errore leggibile al posto del contenuto.
- Nella barra di stato c'è «pagina N di M» e, a destra, il cursore dello zoom con la percentuale
  reale (100% = un pixel della pagina per pixel DIP, da 10% a 800%). La scala del cursore è
  logaritmica: clic sulla traccia porta lo zoom lì, il pollice si trascina e con il cursore
  selezionato (click sul cursore) frecce su/giù e destra/sinistra cambiano lo zoom di uno scatto,
  `Home` va al 10% e `Fine` all'800%.
- Zoom proprio del visualizzatore: `Ctrl+=`/`Ctrl+-` cambiano lo zoom di uno scatto, `Ctrl+0`
  adatta la pagina all'area; `Ctrl+rotella` zooma attorno al puntatore; rotella semplice e
  `Shift+rotella` scorrono in verticale e in orizzontale. Editor, anteprima e terminali non
  cambiano.
- Scrollbar verticale a destra e orizzontale in basso, visibili solo quando le pagine superano
  l'area: il pollice si trascina, un click sulla traccia scorre di una pagina nella direzione del
  click e il cursore diventa una manina sulle barre. Trascinando col tasto sinistro sul corpo la
  vista si sposta; intestazione, barra di stato e scrollbar restano escluse.
- Con la tastiera nel pannello: `PagSu`/`PagGiù` passano alla pagina precedente/successiva,
  `Home`/`Fine` vanno all'inizio/fine del documento, le frecce scorrono di poco; `Esc` toglie la
  tastiera e ✕ chiude la tab.
- Lo scorrimento e la pagina visibile si ricordano per file: riaprendo la tab nella stessa
  sessione o cambiando workspace e tornando si riprende dallo stesso punto. La tab funziona nella
  vista divisa e nelle finestre staccate come gli altri documenti.
- In caso di errore la tab mostra un messaggio leggibile: file non PDF, PDF corrotto o non
  valido, PDF protetto da password (non supportato in questa versione), API PDF di Windows non
  disponibile, oppure errore di rendering della singola pagina.
- Le pagine sono immagini: non si possono selezionare né copiare il testo, non c'è ricerca nel
  testo e non si può modificare il documento.

## Diff

Dalla sezione MODIFICHE: diff del file rispetto a git, righe aggiunte in verde e tolte in rosso,
in sola lettura.
