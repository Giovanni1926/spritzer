# Editor e visualizzatori

I file aperti dall'explorer si mostrano nel pannello accanto all'albero, senza coprire i
terminali, largo quanto si vuole trascinandone il bordo. Senza terminali nella pagina l'editor
prende tutto lo spazio e torna alla larghezza di prima quando ne riappare uno.

## Tab dei file

- Ogni documento (testo, anteprima Markdown, immagine, diff, `.http`, console REST/SOAP/SQL) è
  una tab con nome, ● se modificato e chiusura; aprire un file già aperto passa alla sua tab.
- Click centrale chiude; «» N» per le tab che non ci stanno.
- `Ctrl+W` chiude, `Ctrl+Tab` / `Ctrl+Shift+Tab` passano alla successiva/precedente (solo con il
  pannello dell'editor attivo; azioni `close-file-tab`, `next-file-tab`, `prev-file-tab`).
- Ogni tab ricorda il suo stato (testo, annulla, posizione, connessione e risultati SQL), anche
  cambiando workspace e tornando.

## Vista divisa e finestre staccate

- Due gruppi affiancati, ognuno con le sue tab: «Apri a lato» (menu della tab, `Ctrl+\`, azione
  `open-to-side`) sposta il documento nell'altro gruppo; divisore trascinabile; un gruppo vuoto
  richiude la divisione.
- Una tab trascinata fuori dalla finestra si stacca in una finestra che segue il mouse (anche
  «Stacca in una finestra»); trascinando la finestra sul pannello dell'editor si riattacca, con le
  zone sinistra, destra e centro evidenziate. I fogli `.sql` non si staccano.

## Modifica

- Evidenziazione della sintassi secondo il tipo di file (anche `.sql` e `.http`).
- Il cursore lampeggiante è disegnato da Spritzer; il caret di sistema di Windows non compare mai
  sopra l'editor, i menu o i pannelli: resta solo come punto invisibile per l'IME, che apre ancora
  la composizione accanto al cursore. Quando l'editor perde il focus (terminale, altra finestra,
  menu o pannello aperto sopra) il caret di sistema viene distrutto e ricreato al ritorno.
- `Ctrl+S` salva; chiudendo un file modificato si sceglie salva, scarta o annulla.
- Zoom del contenuto con `Ctrl+=`/`Ctrl+-`/`Ctrl+0` quando il pannello ha la tastiera: cambia solo
  il testo dei file, non l'interfaccia né i terminali; salvato come «Testo dell'editor» (50–300%).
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

## Immagini

PNG, JPEG, GIF, WebP, BMP, ICO, SVG… aperte dall'albero: adattamento all'area, zoom, scorrimento,
✕ per chiudere.

## Diff

Dalla sezione MODIFICHE: diff del file rispetto a git, righe aggiunte in verde e tolte in rosso,
in sola lettura.
