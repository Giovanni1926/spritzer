# Studio: restyle leggero dell'interfaccia

Data: 2026-12-19. Issue #96 (studio), da cui dipendono #97-#106 (implementazione). Esito:
**fattibile con gli strumenti grafici di oggi** (Direct2D con `ID2D1HwndRenderTarget`, DirectWrite,
DWM), senza dipendenze nuove. Lo studio fissa i valori: raggi, spaziature, altezze, formule dei
toni ricavati da `Theme`, durate delle animazioni, budget. I mockup sono pagine HTML/CSS in
[`estetica/`](estetica/) con gli stessi colori del tema, Segoe UI, Segoe Fluent Icons e Cascadia
Mono e le misure reali in DIP, fotografate con Edge headless. Il confronto completo prima e dopo,
da aprire nel browser, è [`estetica/index.html`](estetica/index.html).

## Vincoli decisi

- Stesso stile in tutta l'app; sostituisce quello di oggi, senza un'impostazione per tornare indietro.
- Stessa densità: le altezze delle righe restano quelle di oggi, al più ±2 DIP. **Superato il
  2026-12-28** dalla revisione delle spaziature (vedi sotto).
- Stato dell'agente nel pane: un pallino nell'intestazione e una barretta di 2 DIP in cima al pane.
  Il bordo d'accento resta solo sul pane attivo.
- Animazioni di circa 120 ms, solo con «Effetti di animazione» di Windows attivo.
- Barra del titolo con icona, tab, pulsanti dell'app e controlli della finestra.
- Niente Mica né Acrylic: richiedono uno sfondo trasparente e il testo perderebbe il ClearType.
- Budget: nessuna dipendenza, exe ±50 KB, RAM invariata, tempo di frame del pane entro +5%.

## Revisione delle spaziature (2026-12-28)

Su richiesta dell'utente la densità lascia il posto al respiro. I valori delle sezioni 2-5 che
non coincidono con questi sono superati; i mockup restano quelli dello studio.

| Cosa | Studio | Ora |
|---|---|---|
| Testo del terminale nel pane | 2 ai lati, 1 sopra e sotto | 8 ai lati, 4 sopra e sotto |
| Intestazione del pane, pulsanti | 22, 20×18 | 28, 24×20 |
| Righe di albero, sessioni, modifiche, SQL | 22, 22, 20, 22 | 24 |
| Titoli di sezione | 30, 26 | 32 |
| Riga di un agente | 40 | 44 |
| Voce di menu | 24 | 28 |
| Margine del titolo e del piede dei pannelli | 20 | 24, come il contenuto |
| Riga d'elenco dei pannelli, rientro del testo | 42, 10 | 44, 12 |
| Testo secondario | `muted` (soglia 2,0 su `raised`) | `secondary` (soglia 4,5 su `bg`, `raised`, `surface`) |

## Revisione a schede (2026-12-30)

L'interfaccia a una superficie sola (colonne, barre e pane tutti su `bg`) risultava piatta. Ora
i pane sono schede su un fondo di un altro tono, come nei layout di shadcn/ui: `chrome` e
`canvas` sono `bg` spostato verso `fg` (4,5% scuri, 4% chiari), `pane` resta `bg`. Cambiano
anche i valori delle sezioni 1-5: raggi 6/8/12 (controlli e pane, popup, modali), spazio fra i
pane 6, anello del focus 2 DIP al 40%, pulsanti a contorno, interruttore con pomello da 14,
testo da 13 DIP in Segoe UI Variable Text. I valori in vigore sono quelli di
`src/entity/style.rs`; le tabelle qui sotto restano come storia dello studio. Temi nuovi «Zinc»
e «Zinc Light».

## Rifare i mockup

```powershell
.\docs\studi\estetica\genera-mockup.ps1                           # tutto: temi.js, controllo, 15 PNG
.\docs\studi\estetica\genera-mockup.ps1 -Pagine finestra -Temi latte
.\docs\studi\estetica\genera-mockup.ps1 -SoloControllo            # solo temi.js e contrasti
```

Lo script fa tre cose:

1. Legge i 43 temi da `src/entity/theme.rs` e scrive `estetica/temi.js`, così i mockup usano
   sempre i colori dell'app.
2. Apre `livelli.html` con `msedge --headless --dump-dom` e controlla le soglie di contrasto dei
   toni ricavati su tutti i temi. Se una soglia non passa esce con codice 1.
3. Fotografa le pagine con `msedge --headless --screenshot` in `estetica/png/`. Edge gira con un
   profilo temporaneo.

| File | Cosa contiene |
|---|---|
| `stile.js` | misure in DIP e formule dei toni: è il modello di `src/entity/style.rs` |
| `mockup.css` | componenti: barra del titolo, tab, colonne, pane, menu, modali, campi |
| `finestra.html` | finestra 1600×1000 della scena «agents»; `?overlay=cerca` e `?overlay=impostazioni` per le due modali |
| `dettagli.html` | componenti uno per uno, al 200% |
| `icone.html`, `animazioni.html`, `livelli.html` | icone prima e dopo, fotogrammi delle animazioni, toni e contrasti |

Ogni pagina accetta `?tema=mocha|latte|darcula` o il nome intero di uno dei 43 temi. Il «prima» è
lo screenshot di oggi in `site/assets/shots/it` (solo Catppuccin Mocha, come lo fa
`scripts/screenshots.ps1`). I mockup sono a 100%: 1 px CSS vale 1 DIP. Il testo di Edge non è
identico a quello di DirectWrite (crenatura e ClearType leggermente diversi), ma misure, colori e
font sono gli stessi.

## Prima e dopo

### Finestra: barra del titolo, colonne, pane

| Prima | Dopo |
|---|---|
| ![](../../site/assets/shots/it/agents.webp) | ![](estetica/png/finestra-mocha.png) |
| Catppuccin Latte | Darcula |
| ![](estetica/png/finestra-latte.png) | ![](estetica/png/finestra-darcula.png) |

Cosa cambia:

- La barra del titolo di Windows (31 DIP) e la barra delle tab (28 DIP) diventano un'unica barra
  da 36 DIP, e l'area dei pane guadagna 23 DIP in altezza.
- I pane hanno angoli da 4 e un bordo neutro, separati da 4 DIP di `canvas`.
- Lo stato dell'agente è il pallino più la barretta in cima, non più il contorno colorato da 2 DIP.
- Il pane attivo ha l'unico bordo d'accento.
- Le righe selezionate delle colonne sono arrotondate e rientrate di 4 DIP.
- I pallini sono cerchi, non più quadrati.

### Cerca file e modali

| Prima | Dopo |
|---|---|
| ![](../../site/assets/shots/it/find-file.webp) | ![](estetica/png/cerca-mocha.png) |
| Catppuccin Latte | Darcula |
| ![](estetica/png/cerca-latte.png) | ![](estetica/png/cerca-darcula.png) |

### Impostazioni e pannelli interni

| Prima | Dopo |
|---|---|
| ![](../../site/assets/shots/it/settings.webp) | ![](estetica/png/impostazioni-mocha.png) |
| Catppuccin Latte | Darcula |
| ![](estetica/png/impostazioni-latte.png) | ![](estetica/png/impostazioni-darcula.png) |

### Componenti al 200%, icone, animazioni

| Catppuccin Mocha | Catppuccin Latte | Darcula |
|---|---|---|
| ![](estetica/png/dettagli-mocha.png) | ![](estetica/png/dettagli-latte.png) | ![](estetica/png/dettagli-darcula.png) |

| Icone (prima e dopo) | Micro-animazioni |
|---|---|
| ![](estetica/png/icone.png) | ![](estetica/png/animazioni.png) |

![Livelli di superficie e contrasti su tutti i temi](estetica/png/livelli.png)

## 1. Livelli di superficie (#97)

I temi restano quelli di oggi, 43 con 11 colori più 16 ANSI. Le quattro superfici del tema restano
le fondamenta. I toni intermedi si **calcolano** con `theme::mix`, così nessun tema va ritoccato a
mano e un tema aggiunto domani ha già tutti i livelli.

> **Dal 2026-12-24** `canvas` e `chrome` valgono `bg` come `pane`: l'utente vuole un'interfaccia
> omogenea, senza zone più scure e con il minimo di divisori. Sono spariti anche l'icona e il titolo
> nella barra (sezione 7): al loro posto sale la riga «Workspace». La tabella resta come da studio.

| Tono | Formula (`d` = `Theme::is_dark()`) | Dove |
|---|---|---|
| `canvas` | `base` | fondo della finestra fra pane e colonne |
| `chrome` | `mantle` | barra del titolo, colonne, barra di stato |
| `pane` | `bg` | terminale e intestazione dei pane |
| `raised` | `d`: `mix(bg, fg, k)` con k = 0,06, ridotto a passi di 0,01 finché `fg` su `raised` ha contrasto ≥ 4,5; chiari: `mix(bg, 0xffffff, 0,7)` | menu, popup, modali, tooltip |
| `selected` | `surface` | riga o tab selezionata (come oggi) |
| `hover(sotto)` | `mix(sotto, fg, d ? 0,08 : 0,07)` | sfondo sotto il mouse: `hoverChrome`, `hoverPane`, `hoverRaised` |
| `border` | `mix(bg, fg, d ? 0,12 : 0,16)` | bordo neutro dei pane, separatori |
| `borderStrong` | `mix(bg, fg, d ? 0,22 : 0,26)` | bordo di popup, modali, campi, pulsanti |
| `accentSoft` | `mix(bg, accent, d ? 0,22 : 0,16)` | interruttori accesi (Aa, ab, .\*), testo trovato |
| `disabled` | `mix(muted, bg, 0,4)` | voci spente, tab in background |
| `onAccent` | `base` o bianco, quello col contrasto maggiore su `accent` | testo su `accent` (pulsante primario, selezione nella rinomina) |
| `velo` | `base` con alfa `d ? 0,55 : 0,40` | dietro le modali |
| ombra | nero con le alfa della tabella sotto, × `d ? 1,0 : 0,6` | popup e modali |
| `closeHover` | `0xc42b1c`, glifo bianco | «Chiudi la finestra» sotto il mouse, come in Windows 11 |

Selezione del terminale (`Theme::selection`) e colori di stato (`state_color`) non cambiano.

**Soglie del test** (da aggiungere a `style.rs`, come `readable_contrast` in `theme.rs`). Oggi
passano su tutti e 43 i temi, controllate da `genera-mockup.ps1`:

| Coppia | Soglia | Minimo fra i temi |
|---|---|---|
| `fg` su `raised` | ≥ 4,5 | Solarized Dark 4,51 (k ridotto a 0,04) |
| `muted` su `raised` | ≥ 2,0 | One Dark 2,07 |
| `border` su `bg` | ≥ 1,15 | Material Ocean 1,17 |
| `borderStrong` su `raised` | ≥ 1,25 | Material Ocean 1,29 |
| `hoverChrome` su `mantle` | ≥ 1,08 | Tokyo Night Day 1,09 |
| `hoverRaised` su `raised` | ≥ 1,06 | Everforest Light 1,09 |

Due limiti si vedono nella tabella di `livelli.png` e non sono stati corretti, perché restano
com'erano. Nei temi chiari `raised` si distingue poco da `bg` (GitHub Light ha `bg` bianco): il
popup si stacca grazie a `borderStrong` e all'ombra. In Tokyo Night Day `fg` su `surface` ha
contrasto 3,2, ma `selected` è `surface` come oggi.

## 2. Pane più puliti (#98)

| Elemento | Oggi | Dopo |
|---|---|---|
| Spazio fra i pane (`GAP`) | 1 | **4** DIP, colore `canvas`; anche margine di 4 attorno all'area dei pane |
| Angoli | 0 | **4** DIP (`fill_round` del fondo; il terminale resta rientrato di 2 DIP su ogni lato, più del 1,17 DIP del raggio a 45°) |
| Bordo | nessuno; contorno d'accento da 1 sul pane attivo, da 2 col colore di stato | **1 DIP `border`** su tutti i pane; **1 DIP `accent`** solo sul pane attivo e solo con più di un pane visibile, come oggi |
| Stato dell'agente | contorno da 2 DIP | **barretta da 2 DIP** in cima (prende il posto del bordo superiore, segue il raggio) e **pallino da 8 DIP** nell'intestazione; a destra del nome l'etichetta 11 DIP `muted` (al lavoro, in attesa, finito, errore) |
| Intestazione | 20 DIP, `surface` se attiva e `mantle` se no, filo d'accento sotto | **22 DIP**, fondo `pane`, filo `border` sotto; nome `fg` Semibold sul pane attivo, `muted` sugli altri |
| Pulsanti «–» «×» «⟳» | glifi di Segoe UI, 18 DIP | Fluent `Remove`, `Cancel`, `Refresh` a 10 DIP in zone **20×18**, raggio 4, hover `hoverPane` («×» rossa) |
| Tab del riquadro in background | rettangoli `base`/`bg` con filo d'accento | pillole da 18 DIP con raggio 4: `selected` l'attiva, testo `muted` le altre |
| Pane di destinazione di un trascinamento | contorno d'accento da 3 | invariato (3 DIP `accent`, con il raggio) |

Il disegno della barretta si fa con un clip rettangolare (`push_clip` sulla fascia alta di 2 DIP) e
un `fill_round` dell'intero pane: costa un'operazione in più per pane.

## 3. Tipografia e spaziature della struttura (#99)

**Font.** I font sono tre, tutti già in Windows:

- **Segoe UI** per l'interfaccia. Corpo 12 DIP (9 pt, come oggi). Etichette di sezione 11 DIP
  **Semibold** maiuscole: WORKSPACE, FILE, AGENTI, SESSIONI, MODIFICHE. Testo secondario 11 DIP:
  sottorighe degli agenti e stato nell'intestazione. Titoli delle modali 14 DIP Semibold.
- **Cascadia Mono** per terminali ed editor, scelto dall'utente come oggi.
- **Segoe Fluent Icons** per le icone (vedi #102).

Serve un solo formato DirectWrite in più, Segoe UI Semibold (`DWRITE_FONT_WEIGHT_SEMI_BOLD`), e
uno per gli 11 DIP. Si creano una volta, come `ui_format`.

**Griglia delle spaziature**: multipli di 4 (2, 4, 8, 12, 16, 20, 24). Margine orizzontale nelle
colonne 12; righe selezionate rientrate di 4 con raggio 4.

| Altezza (DIP) | Oggi | Dopo |
|---|---|---|
| Barra del titolo di Windows + barra delle tab | 31 + 28 | **36** (una sola barra, #103) |
| Intestazione del pane (`HEADER_H`) | 20 | **22** |
| Barra di stato (`STATUS_H`) | 22 | **24** |
| Riga di sezione (`WS_LABEL_H`, `HEADER_H` della colonna) | 30 | 30 |
| Selettore del workspace (`WS_SEL_H`) | 36 | 36, riquadro con raggio 6 e fondo `hoverChrome`, rientrato di 6 |
| Riga dell'albero, sottoriga (`SUB_ROW_H`) | 22 | 22 |
| Riga agente (`AGENT_ROW_H`) | 40 | 40 |
| Colonne sinistra e destra | 230 | 230, separate dall'area dei pane da un filo `border` |

## 4. Tipografia e spaziature dei pannelli interni (#100)

Impostazioni, SQL, SSH, consumo, scorciatoie, coda delle indicizzazioni, popover `$env`.

| Elemento | Oggi | Dopo |
|---|---|---|
| Campo (`INPUT_H`) | 28, rettangolo | **28**, raggio 4, fondo `pane`, bordo `borderStrong`; con il focus bordo `accent` più un anello di 1 DIP `accent` (oggi c'è la riga d'accento da 2 sotto) |
| Pulsante (`BTN_H` del modulo) | 30 | **28**, raggio 4, bordo `borderStrong`; primario: fondo `accent`, testo `onAccent` Semibold |
| Elenco a discesa | campo con «▾» | come il campo, con `ChevronDown` 10 DIP |
| Interruttore | 38×18 | **36×18**, pomello da 12; acceso: `accent` con pomello `onAccent` |
| Titolo del pannello (`TITLE_H`) | 50 | **48**, 14 DIP Semibold, filo `border` sotto |
| Schede delle impostazioni | testo con riga d'accento da 2 | pillole da 28 con raggio 6, `selected` l'attiva (come le tab della barra del titolo) |
| Elenco delle categorie | riga `surface` con barra d'accento da 3 | riga con raggio 4: `selected` più barretta d'accento da 2 DIP a sinistra, rientrata di 5 sopra e sotto |
| Rientro del contenuto | 18-28 | 12 nelle colonne del pannello, 24 nel contenuto, 20 nel titolo e nel piede |
| Piede con i suggerimenti | testo `muted` | invariato, filo `border` sopra, 48 DIP |

## 5. Popup e modali (#101)

| Elemento | Raggio | Fondo e bordo | Ombra |
|---|---|---|---|
| Menu a comparsa, popover `$env`, scelta del workspace, popup dei simboli | **6** | `raised`, `borderStrong` | popup |
| Tooltip | **4** | `raised`, `borderStrong`; il suggerimento con freccia ha il bordo `accent` | popup |
| Launcher, Cerca file, Cerca nei file, impostazioni, scorciatoie, consumo, coda delle indicizzazioni | **8** | `raised`, `borderStrong`, sopra il `velo` | modale |

Le voci dei menu restano da 24 DIP (`ITEM_H`), con un padding del menu di 4. Ogni voce ha raggio 4
e hover `hoverRaised`. Icona a 16 DIP, scorciatoia `muted` allineata a destra con almeno 28 DIP di
distacco, voci spente `disabled`. Il separatore (`SEP_H` 9) è un filo `border` rientrato di 8.

**Ombra finta.** Gli effetti di sfocatura di Direct2D richiedono `ID2D1DeviceContext` e un
render target diverso da quello di oggi, quindi l'ombra è una pila di rettangoli arrotondati
semitrasparenti disegnati sotto il popup con `fill_round`. Al posto di `drop_shadow` vanno 3
strati, ciascuno descritto da scostamento verticale, allargamento e alfa:

| Tipo | Strato 1 | Strato 2 | Strato 3 |
|---|---|---|---|
| popup | 1, 0, 0,20 | 3, 2, 0,10 | 8, 6, 0,05 |
| modale | 2, 0, 0,24 | 6, 3, 0,12 | 16, 10, 0,06 |

Raggio di ogni strato = raggio del popup + allargamento; alfa × 0,6 nei temi chiari. I mockup
disegnano la stessa pila con `box-shadow` senza sfocatura, quindi l'effetto fotografato è quello
reale.

## 6. Icone coerenti (#102)

Oggi i comandi usano glifi Unicode di Segoe UI (⚙ ◔ « » ▾ × – ⟳) mescolati a icone vettoriali
disegnate a mano (esplora file, chiave inglese, terminale in `icons.rs`). Si passa a **una sola
famiglia, Segoe Fluent Icons**, con ripiego su **Segoe MDL2 Assets** su Windows 10, come fa già la
barra del browser di debug (`browser/mod.rs`). Restano disegnati a mano i loghi colorati degli
agenti e dei tipi di file (`icons.rs`).

| Comando | Glifo | Comando | Glifo |
|---|---|---|---|
| Impostazioni | `E713` Settings | Comprimi / espandi colonna | `E89F` ClosePane / `E8A0` OpenPane |
| Esplora file | `E8B7` Folder | Frecce dell'albero e delle sezioni | `E970` / `E96E` ChevronRight/DownSmall, 8 DIP |
| Strumenti | `E90F` Repair | Cerca | `E721` Search |
| Consumo | `E9D9` Diagnostic | Aggiorna (sessioni, git) | `E895` Sync |
| Nuovo terminale | `E710` Add | Nuova cartella / nuovo file | `E8F4` NewFolder / `ECC8` AddTo |
| Menu dei terminali, elenchi | `E70D` ChevronDown, 10 DIP | Fatto | `E73E` CheckMark |
| Terminale (tab) | `E756` CommandPrompt, 12 DIP | Altro | `E712` More |
| Chiudi (tab, pane, popup) | `E711` Cancel, 10 DIP | Riduci, ingrandisci, ripristina, chiudi la finestra | `E921`, `E922`, `E923`, `E8BB`, 10 DIP |
| In background | `E738` Remove, 10 DIP | Riavvia per le variabili | `E72C` Refresh, 10 DIP, colore `warn` |
| **SQL** Esegui / Tutto | `E768` Play | **SQL** Annulla | `E71A` Stop |
| **SQL** Commit | `E73E` CheckMark | **SQL** Rollback | `E7A7` Undo |
| **SQL** Schema (risorse) | `E80A` (griglia) | **SQL** Sessioni (analisi) | `E9D9` Diagnostic |
| **SQL** Connessione | `E71B` Link | **SQL** Esporta / importa | `E896` Download / `E8B5` Import |
| **REST/SOAP** Invia | `E724` Send | **REST/SOAP** Annulla richiesta | `E71A` Stop |
| **REST/SOAP** Formatta | `E8E4` (righe) | **REST/SOAP** Copia | `E8C8` Copy |
| **REST/SOAP** Salva risposta | `E74E` Save | **REST/SOAP** Importa WSDL | `E8B5` Import |
| **REST/SOAP** Modulo / Sorgente | `E8A1` / `E943` | Categorie, avvisi, ordine griglia | `E790`, `E8D2`, `E70F`, `E767`, `E8AB`, `E774`, `E72E`, `E82F`, `E7BA`, `E74A`/`E74B`, `E946`, `E783`, `E897` |

Dimensioni: 14 DIP nei pulsanti della barra del titolo e dei menu, 12 nelle colonne e nei
pulsanti con etichetta (SQL, REST/SOAP), 10 nelle intestazioni e nei controlli della finestra, 8
nelle frecce dell'albero. `Draw::glyph` applica la scala delle icone dell'interfaccia
(`icon_scale`, 80-150%) attorno al centro del riquadro (`entity::style::glyph::glyph_box`),
quindi le zone cliccabili non cambiano. Tutti i glifi della tabella sono stati verificati in
`icone.png` (Edge li disegna con il font di sistema). Le voci del menu contestuale del pane in
`dettagli.png` usano `E90C`/`E90E` (DockLeft/DockBottom per gli split), `E740` (FullScreen),
`E8AB` (Switch), `E8AC` (Rename) e `E724` (Send). I pulsanti d'icona condividono lo stato
hover/premuto (`widgets::icon_button`, sfondo arrotondato col tono hover della zona).

## 7. Tab dei terminali nella barra del titolo (#103)

Disposizione da sinistra a destra, tutte le misure in DIP:

- **Icona e titolo**: icona 16 a x = 12, poi il titolo della finestra in `muted`, nello spazio
  largo quanto la colonna di sinistra (230).
- **Tab**: allineate all'inizio dell'area dei pane, alte **28** e centrate in verticale (4 sopra
  e sotto), con raggio **6**, distanti 2 fra loro, larghe da **96** a **200**. Dentro: pallino
  di stato da 6, glifo del terminale, nome, «×» da 18×18 visibile solo sulla tab attiva e su
  quella sotto il mouse. Attiva: `selected`; sotto il mouse: `hoverChrome`; in background: testo
  `disabled`. Le tab che non ci stanno vanno nel pulsante «» N», come oggi. Seguono «+» e il menu
  (`ChevronDown`) da 24×24.
- **Spazio vuoto**: trascina la finestra; con il doppio clic la ingrandisce.
- **Pulsanti dell'app**: `$env`, consumo, esplora file, strumenti, impostazioni, ciascuno **32×28**
  con raggio 4, hover `hoverChrome`, acceso in `accent`. Poi un separatore `border` da 1×16.
- **Controlli della finestra**: tre pulsanti **46×36**; «Chiudi» sotto il mouse ha fondo
  `#c42b1c` e glifo bianco. Con la finestra inattiva testo e glifi diventano `disabled`.

**Come farlo con Win32**, senza dipendenze:

- `WM_NCCALCSIZE` (con `wParam` TRUE) toglie solo la didascalia: i bordi laterali e quello in
  basso restano quelli di `DefWindowProc`. Da ingrandita la barra si sposta in basso dello
  spessore del bordo, altrimenti esce dallo schermo.
- `WM_NCHITTEST` risponde con le zone che l'app pubblica:
  - `HTTOP` nei primi 4 DIP, solo se la finestra non è ingrandita;
  - `HTCAPTION` sugli spazi vuoti;
  - `HTSYSMENU` sull'icona;
  - `HTMINBUTTON`, `HTMAXBUTTON`, `HTCLOSE` sui controlli. Con `HTMAXBUTTON` Windows 11 apre i
    layout di Snap;
  - `HTCLIENT` su tab e pulsanti.

  Hover e pressione dei controlli arrivano come `WM_NCMOUSEMOVE`, `WM_NCLBUTTONDOWN` e
  `WM_NCLBUTTONUP` e li disegna l'app.
- L'ombra e gli angoli arrotondati di Windows 11 restano di DWM. Con `DWMWA_BORDER_COLOR` (build
  22000+) il filo della finestra prende il tono `border`; su Windows 10 resta quello di sistema.
  `WS_SYSMENU` resta, quindi `Alt+Spazio` e il menu di sistema funzionano.
- Facciata `platform::window`: l'app le passa le zone del titolo (`TitleZones`: rettangoli di
  trascinamento, icona e controlli) dopo ogni layout. Un nuovo sistema operativo deve implementarla.

## 8. Micro-animazioni (#104)

| Animazione | Durata | Cosa cambia |
|---|---|---|
| Apertura di menu, popup, tooltip | 120 ms | opacità 0→1 e scostamento di 4 DIP verso l'alto→0 (verso il basso per i menu che si aprono in su). La chiusura è istantanea |
| Apertura delle modali | 120 ms | velo 0→alfa, pannello opacità 0→1 e 4 DIP→0 |
| Sfondo sotto il mouse | 120 ms | alfa del tono hover 0→1 in entrata, 1→0 in uscita |
| Cambio di stato dell'agente | 120 ms | colore di pallino e barretta con `mix(vecchio, nuovo, p)` |

- **Curva**: ease-out cubica, p = 1 − (1 − t)³ con t = trascorso / 120 ms.
- **Niente animazioni** per scorrimento, ridimensionamento, apertura delle cartelle, divisione
  dei pane e compressione delle colonne, che cambierebbero il layout a ogni fotogramma.
- **Quando sono accese.** Le animazioni partono solo se `SystemParametersInfo(SPI_GETCLIENTAREAANIMATION)`
  è vero. Il valore si rilegge a `WM_SETTINGCHANGE`; con l'impostazione spenta si passa subito
  all'ultimo fotogramma.
- **Timer.** Il timer dei fotogrammi (16 ms) gira solo mentre c'è almeno un'animazione in corso,
  quindi a riposo l'app non ridisegna.
- **Opacità.** Si ottiene con un moltiplicatore d'alfa di `Draw` applicato ai colori di
  riempimento e del testo, senza `PushLayer`. Durante i 120 ms il testo del popup può passare al
  grigio invece del ClearType: non si nota.

Modello proposto: `entity::anim` (avvio, durata, curva; puro e testabile) con le animazioni
attive in `App`.

## 9. Budget di leggerezza (#105)

| Voce | Limite | Come si misura |
|---|---|---|
| Dipendenze | nessuna nuova | `Cargo.toml` e `Cargo.lock` invariati |
| Exe | ±50 KB | `cargo build --release` su `main` e sul branch, dimensione di `spritzer.exe` |
| RAM | invariata, entro il rumore (±1 MB) | working set privato dopo 30 s di riposo con la scena «agents» di `scripts/screenshots.ps1` |
| Tempo di frame del pane | entro +5% | QueryPerformanceCounter attorno a `Renderer::frame`, mediana e 95° percentile su 600 fotogrammi con un pane che scorre (`dir /s`), stessa macchina e stesso tema, prima e dopo |

Cosa costa il nuovo disegno:

- **Per pane**: due `fill_round` al posto di due `fill` (fondo e intestazione), un clip
  rettangolare per la barretta e un `outline` da 1.
- **Per popup**: tre `fill_round` d'ombra.
- **Font**: due formati DirectWrite in più, creati una volta.
- **Glifi**: si usa il font di sistema Segoe Fluent Icons.
- **Animazioni**: ridisegni solo durante i 120 ms.

Non si aggiungono bitmap, layer né effetti.

## 10. Guide aggiornate (#106)

Dopo #97-#104 si rifanno tutti gli screenshot con `scripts/screenshots.ps1`. Le guide del sito
che nominano la barra delle tab o i bordi colorati dei pane vanno riscritte in base alla nuova
disposizione: tab nella barra del titolo, stato come pallino più barretta.

## Valori per le issue figlie

| Issue | Valori fissati qui |
|---|---|
| #97 stile condiviso e livelli | sezione 1: toni, formule, soglie del test; misure di `stile.js` come costanti di `src/entity/style.rs` |
| #98 pane | sezione 2: spazio 4, raggio 4, bordo `border`, accento solo sull'attivo, barretta 2, pallino 8, intestazione 22 |
| #99 struttura | sezione 3: Segoe UI 12 / 11 Semibold / 14 Semibold, griglia di 4, altezze |
| #100 pannelli interni | sezione 4: campi e pulsanti 28, raggio 4, focus ad anello, interruttore 36×18 |
| #101 popup e modali | sezione 5: raggi 6/4/8, `raised` e `borderStrong`, ombre a 3 strati |
| #102 icone | sezione 6: Segoe Fluent Icons, codici, dimensioni 14/12/10/8 |
| #103 barra del titolo | sezione 7: 36, tab 28 × 96-200 con raggio 6, pulsanti 32×28, controlli 46×36, `WM_NCCALCSIZE`/`WM_NCHITTEST` |
| #104 animazioni | sezione 8: 120 ms, ease-out cubica, quattro animazioni, `SPI_GETCLIENTAREAANIMATION` |
| #105 budget | sezione 9 |
| #106 guide | sezione 10 |

## Rischi e limiti

- **Barra del titolo personalizzata.** È la parte più delicata: DPI diversi fra monitor,
  ingrandimento, Snap, finestra inattiva, schermi touch. Su Windows 10 non ci sono gli angoli
  arrotondati né `DWMWA_BORDER_COLOR`; i layout di Snap esistono solo su Windows 11.
- **Area dei pane.** Il margine di 4 e lo spazio di 4 tolgono 8 + 3·(n−1) DIP in larghezza. In
  altezza l'unione delle barre ne restituisce 23.
- **Accento e stato simili.** In alcuni temi l'accento è vicino al colore di stato (in Catppuccin
  Mocha `accent` pesca e `warn` giallo). Pallino, barretta ed etichetta li distinguono comunque.
- **Ombra a strati.** Ha bordi netti invece che sfumati; in `dettagli.png` si vede quanto. Si può
  ammorbidire aumentando gli strati (5 invece di 3) senza cambiare tecnica.
- **Mockup.** Non sono l'app: il rendering del testo di Edge differisce di poco da DirectWrite e
  le scene sono statiche.
