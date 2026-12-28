# Aspetto e impostazioni

## Pannello impostazioni

- `Ctrl+,`, `Ctrl+B ,` o l'ingranaggio. Schede «Generali», «Linux sandbox», «SSH», «SQL»
  (click o `PgSu`/`PgGiù`); ✕ per chiudere.
- «Generali» ha dieci categorie a sinistra e le righe a destra; la ricerca filtra per nome
  della categoria e dell'impostazione e guarda anche la descrizione della categoria e il testo di
  aiuto delle impostazioni (es. «scorrimento» trova Scrollback), evidenziando le parole trovate
  nel nome e nell'aiuto:
  - Aspetto: tema dell'app, tema del terminale, tema dell'editor, tema delle conversazioni, font,
    lingua;
  - Dimensioni del testo: le cinque grandezze (sotto);
  - Editor: codifica predefinita dei file;
  - Suoni: agente finito, agente in attesa, solo se la finestra non ha il focus;
  - Agenti e consumo: barra del consumo, piani Claude e Codex;
  - SmallMonk: motore dell'analista (Claude Code, Codex, opencode, GitHub Copilot, Antigravity,
    fra quelli installati), modello e ragionamento dagli elenchi letti all'avvio
    (`chat-models.json`; predefinito Claude Code con Haiku). I testi da analizzare vanno al
    fornitore dell'agente scelto. Le chiavi in `config.toml` sono `smallmonk_engine`,
    `smallmonk_model` e `smallmonk_effort`; cambiare motore o modello riavvia l'analista (vedi
    [agenti.md](agenti.md#smallmonk-analista));
  - Integrazioni: la checklist del collegamento con gli agenti (sotto);
  - Terminali e finestre: quanti terminali affiancati nella pagina, marcature dei comandi
    (OSC 133, Sì/No; vedi [terminali.md](terminali.md#marcature-dei-comandi)); in fondo la
    sezione «Avanzate», chiusa di default (un click la apre o chiude; lo stato resta finché
    l'app è aperta), con Scrollback, Shift+Invio, comando della shell e comandi degli agenti (Claude, Codex,
    opencode, Copilot, Antigravity).
    Una ricerca che trova un'impostazione avanzata apre la sezione da sola;
  - Link e browser: dove si aprono i link;
  - Sistema: controllo degli aggiornamenti; «Velocità dell'indicizzazione» (Gentile, Normale,
    Veloce; vedi [ricerca.md](ricerca.md#indice)); «Suggerimenti» (Sì/No) accende o spegne i
    riquadri dei suggerimenti (spegnerlo chiude anche quello aperto); «Mostra di nuovo i
    suggerimenti» (Invio o click) svuota l'elenco di quelli già visti, che ricompaiono alla
    prima occasione, e accanto dice quanti ne risultano visti.
- La categoria «Integrazioni» controlla il collegamento di Spritzer con gli agenti, con una
  sezione per Claude Code e una per Codex. Ogni riga mostra ✓ (a posto), ✕ (manca) o ⓘ
  (facoltativo non presente): comando dell'agente trovato (con la versione), `spritzer.exe` nel
  PATH, per Claude Code la statusLine e gli hook di stato e attesa input in
  `~/.claude/settings.json`, il server MCP del browser. Accanto alle ✕ riparabili c'è il
  pulsante «Installa» (statusLine) o «Aggiungi» (hook): modifica `~/.claude/settings.json`
  (con un backup accanto) e ripete subito il controllo; da qui non si scollega mai nulla. Un
  agente non installato mostra una sola riga «Non trovato» con il comando configurato. Il server
  MCP è facoltativo e non ha pulsante. I controlli si rifanno a ogni apertura della categoria;
  dopo un clic la riga si aggiorna quando arriva l'esito del controllo.
- Icona «?» con tooltip «Guida» in alto a destra dei titoli nelle schede SQL, SSH e Sandbox,
  nelle categorie delle impostazioni generali (sotto) e nel popover `$env` (accanto alla ✕): un clic apre nel browser
  di sistema la guida corrispondente del sito (`database`, `ssh`, `sandbox`,
  `agents-integration`, `env-variables`, `appearance`, `editor`, `usage`, `terminals`, `browser`, `installation`), in italiano o inglese secondo la lingua
  dell'interfaccia. Nelle schede SQL e SSH compare sul titolo di ogni sezione, anche di ogni
  connessione. Guide delle categorie generali: Aspetto e Dimensioni del testo → `appearance`, Editor → `editor`, Agenti e consumo → `usage`, Integrazioni → `agents-integration`, Terminali e finestre → `terminals`, Link e browser → `browser`, Sistema → `installation`. Suoni non ha guida e quindi nemmeno l'icona.
- Le barre di scorrimento verticali di elenco e modulo (schede SQL, SSH, Generali, sandbox,
  workspace) si trascinano afferrando il pollice, anche uscendo dal pannello; un click sulla
  traccia scorre di una pagina.
- Le impostazioni si salvano in `%APPDATA%\spritzer\config.toml`.
- Le impostazioni del singolo workspace sono a parte (vedi [workspace.md](workspace.md)); il
  pannello del workspace ha il titolo per esteso, senza lo spazio riservato alle schede.
- Prompt Cleaner ha un pannello impostazioni dedicato, aperto dall'ingranaggio nell'intestazione
  del «Prima»: raccoglie le soglie e gli interruttori della finestra in sezioni, con la rotella o
  `Tab`/frecce per scorrere, `Invio` o `Spazio` per attivare un interruttore e `Invio` per
  modificare un numero. Si chiude con Esc, con la «✕» o cliccando fuori dal pannello. Le chiavi
  globali stanno in `config.toml`, quelle del singolo workspace in `layout.json`:
  - `prompt_new_session_tokens` (predefinito 100.000): contesto minimo in token perché compaia il
    suggerimento di una sessione nuova; minimo 1;
  - `prompt_reduce_min_tokens` (predefinito 1.000): fino a questa dimensione, per blocco, log, JSON
    e griglie incollati restano interi; 0 riduce sempre;
  - `prompt_cache_timer` (predefinito attivo): mostra quanto manca alla scadenza della cache
    della destinazione;
  - `paste_proposal` (predefinito attivo) e `paste_proposal_lines` (predefinito 20, minimo 1):
    proposta di aprire in Prompt Cleaner un incolla lungo in un pane agente;
  - `prompt_max_attachments` (predefinito 10, fra 1 e 50): allegati massimi nella finestra;
  - `prompt_spell_check` e `spell_check` (predefiniti attivi): controllo ortografico nel campo
    «Prima» (basta uno dei due spento); `spell_dictionary` elenca le parole aggiunte al
    dizionario personale;
  - `prompt_templates` (predefinito attivo): template del Prompt Cleaner richiamati per nome nel
    campo «Prima»; da spenti restano solo i termini della sessione e il completamento SQL;
  - `prompt_prose` (predefinito spento; sezione «Analisi della prosa»): segnala nel testo le
    frasi che si contraddicono, i pronomi senza riferimento e le ripetizioni. La prima
    accensione, se il modello non c'è, chiede conferma: «Scarica» (modello SmallMonk, 90 MB, da
    GitHub, solo per uso non commerciale; circa 105 MB di memoria mentre lavora, liberata dopo un
    minuto; i testi restano sul computer), «Solo regole» (accende senza scaricare) o «Annulla» (resta spento). Da acceso,
    sotto l'interruttore compare lo stato del modello: non scaricato («Scarica (90 MB)»), in
    scaricamento (MB scaricati e «Annulla»), pronto («Elimina modello»), pronto ma di una versione
    precedente di Spritzer («Aggiorna (90 MB)»: quello di prima resta in uso fino alla fine del
    download, poi si elimina), non disponibile (motivo e «Riprova») o locale. La chiave `prompt_nli_dir` in `config.toml` (nessuna riga nel pannello)
    indica la cartella di un modello locale da provare; «Ripristina predefiniti» non la tocca.
    «Elimina modello» chiede conferma. Un errore nel download resta scritto accanto a «Riprova».
    Da acceso ci sono anche gli interruttori dei quattro tipi di nota (richieste in contrasto,
    richiesta ripetuta, riferimento non chiaro, frase fuori tema), uno per workspace come le altre
    regole. Cosa segnala è in [finestra-prompt.md](finestra-prompt.md#analisi-della-prosa);
  - per workspace in `layout.json`: `prompt_lint_disabled` (regole del lint spente: nel pannello
    gli interruttori sono accesi per le regole attive), `budget.max_prompt` e `budget.max_session`
    (limiti di costo nella moneta dell'agente; assenti = nessun limite), `spell_ignored` (parole
    ignorate dall'ortografia; nel pannello compaiono come interruttori accesi da spegnere).
  Ogni modifica si applica subito all'anteprima; «Ripristina predefiniti» rimette tutte le
  impostazioni della finestra ai valori di partenza, senza toccare tema, lingua, codifica e le
  altre impostazioni. Un `config.toml` o `layout.json` senza queste chiavi usa i predefiniti; una
  chiave fuori intervallo viene riportata nell'intervallo effettivo (un limite di costo negativo,
  nullo o non finito equivale a nessun limite).
- In tutte le schede del pannello (Generali, Linux sandbox, SSH, SQL e impostazioni del workspace)
  i controlli cliccabili si evidenziano sotto il mouse e mostrano il cursore a manina: schede a
  pillola, «✕», «?» Guida, pulsanti, interruttori, campi e elenchi a discesa, righe degli elenchi.
  I pulsanti spenti non si evidenziano e non mostrano la manina. L'evidenziazione sparisce quando
  il mouse esce dalla finestra o il pannello cambia scheda o si chiude.

### Aspetto del pannello e dei moduli

Impostazioni, schede SSH e SQL, consumo, foglio delle scorciatoie e schermata iniziale hanno gli
stessi controlli:

- **Margini**: titolo del pannello, voci dell'elenco e piede cominciano sulla stessa verticale, a
  24 dal bordo; anche il modulo ha 24 di margine.
- **Titolo** del pannello in grassetto leggero più grande del testo, in una fascia alta quanto il
  piede, con un filo sottile sotto. Le schede «Generali», «Linux sandbox», «SSH», «SQL» sono
  pillole arrotondate accanto al titolo; quella aperta ha lo sfondo della selezione.
- **Elenco a sinistra** (categorie o connessioni): righe arrotondate; quella scelta ha lo sfondo
  della selezione e una barretta colorata a sinistra (grigia se la tastiera è nel modulo). I
  titoli dei gruppi sono in maiuscolo piccolo. Un filo sottile separa l'elenco dal modulo.
- **Campi** ed **elenchi a discesa**: riquadri arrotondati col fondo del pane e un bordo neutro;
  con il focus il bordo diventa del colore d'accento e ha un anello attorno, con un errore
  diventa rosso. Gli elenchi a discesa hanno una freccia a destra. L'etichetta a sinistra va a
  capo su più righe quando è più larga della colonna (dopo spazi, `;` e `,`): la riga del campo
  o dell'interruttore cresce quanto basta e l'etichetta resta centrata in altezza rispetto al
  controllo; le etichette corte stanno su una riga come prima. Le parole della ricerca
  evidenziate seguono le righe a capo dell'etichetta.
- **Caselle di spunta** arrotondate, uguali ovunque (connessioni, variabili d'ambiente,
  importazione, invio a più destinazioni): bordo ben visibile da vuote, fondo d'accento da spuntate.
- **Pulsanti** arrotondati alti come i campi, con bordo; quello principale (es. «+ Nuova») ha lo
  sfondo d'accento e la scritta in grassetto; «Elimina» ha la scritta rossa; quelli spenti sono
  attenuati.
- **Icone**: tutte le icone dell'interfaccia vengono dalla stessa famiglia di icone di Windows
  (Segoe Fluent Icons; su Windows 10 Segoe MDL2 Assets), con la stessa grandezza secondo il
  posto (più grandi nella barra del titolo e nei menu, medie nelle colonne, piccole nelle
  intestazioni e nei controlli della finestra, minime nelle frecce dell'albero), centrate e
  allineate al testo accanto. I pulsanti d'icona mostrano lo stesso sfondo arrotondato sotto il
  mouse, più marcato mentre si premono. Restano disegnati a parte i loghi colorati di agenti e
  programmi e le icone dei tipi di file. Anche la barra e l'albero SQL e il modulo REST/SOAP
  usano le stesse icone (Esegui e Tutto, Annulla, Commit, Rollback, connessione, schema,
  sessioni, esporta/importa, Invia e Annulla richiesta, Formatta, Copia, Salva risposta,
  Modulo e Sorgente).
- **Interruttori** Sì/No più compatti: acceso la pista è del colore d'accento.
- I titoli delle sezioni del modulo (GENERALE, SERVER, …) sono in maiuscolo piccolo con un filo
  che arriva al bordo.
- **Piede** con i suggerimenti dei tasti sotto un filo sottile, alla stessa altezza in tutti i
  pannelli.
- Le barre di scorrimento (qui e in editor, risultati SQL e visualizzatore) hanno un pollice
  sottile arrotondato col tono dei bordi, più largo e marcato con il mouse sopra.

Tasti, ordine dei campi e testi sono quelli di sempre.

## Temi

53 temi divisi in «Scuri» e «Chiari» (fra questi Darcula, in stile IntelliJ). In
Impostazioni › Aspetto ci sono quattro righe: «Tema dell'app», «Tema del terminale», «Tema
dell'editor» e «Tema delle conversazioni».

- Ogni riga apre un menu con tutto il catalogo diviso in sezioni «Scuri» e «Chiari»,
  indipendentemente dalla luminosità del tema dell'app; i menu lunghi scorrono con rotella o
  frecce e i titoli dei gruppi non si scelgono.
- Nei menu di terminale, editor e conversazioni, in cima c'è «Segui il tema dell'app» (il
  predefinito): la chiave resta vuota e il tema eredita quello dell'app. Cambiando il tema
  dell'app si aggiornano anche terminale, editor e conversazioni che lo seguono (quelli con un
  tema esplicito restano i loro).
- Muovendosi su una voce l'anteprima si applica subito a ciò che quel tema controlla: per
  «Tema dell'app» l'interfaccia (insieme a barra del titolo, menu e finestre) e i temi di
  terminale, editor e conversazioni che seguono l'app; per «Tema del terminale» i terminali
  aperti; per «Tema dell'editor» l'editor aperto; per «Tema delle conversazioni» le
  conversazioni, intestazione compresa. Esc o l'uscita dal menu senza scelta ripristina il tema
  di prima.
- Scegliere un tema scrive in `%APPDATA%\spritzer\config.toml` la chiave corrispondente
  (`theme`, `terminal_theme`, `editor_theme` o `chat_theme`) col nome del tema; «Segui il tema
  dell'app» lascia vuota la chiave di terminale, editor o conversazioni.

In `config.toml` il tema dell'app si sceglie con `theme` (un nome sconosciuto ricade sul
predefinito, Catppuccin Mocha). Le chiavi `terminal_theme`, `editor_theme` e `chat_theme` vuote
seguono il tema dell'app; un nome sconosciuto o rimosso dal catalogo equivale a vuoto e segue anch'esso il
tema dell'app. Senza queste chiavi (configurazioni esistenti) tutto resta come prima.

Il tema del terminale vale per lo sfondo, il testo, il cursore, la selezione e i 16 colori ANSI
dei pane; intestazioni dei pane, tab, barre, bordi, stato degli agenti e tutto il resto della
finestra restano del tema dell'app. Se il tema del terminale segue l'app il risultato è identico
a prima. Al cambio del tema (anche durante l'anteprima dal menu) tutti i terminali aperti
prendono subito i nuovi colori e i terminali nuovi nascono già col tema del terminale.

Il colore della sintassi (editor dei file, blocchi di codice dell'anteprima Markdown, risposte e
corpo del Modulo `.http`, istruzioni e valori JSON/XML dei pannelli SQL, istruzioni dell'analisi
delle sessioni SQL) viene dalla palette di sintassi del tema scelto per l'editor (`editor_theme`);
se `editor_theme` è vuoto o sconosciuto la sintassi segue il tema dell'app. Sfondo, testo, numeri
di riga, selezione, bordi e il resto dell'interfaccia restano sempre del tema dell'app: cambiando
`editor_theme` cambiano solo i colori dei token, mentre testo normale e grassetto del Markdown
restano del colore del testo del tema dell'app.

La barra del titolo (disegnata da Spritzer, vedi
[workspace.md](workspace.md#barra-del-titolo-e-tab-dei-terminali)) segue il tema, e su Windows 11
anche il filo attorno alla finestra prende il tono dei bordi; menu, popup, conferme, browser di
debug e finestre staccate seguono il tema.

La finestra è una superficie sola: barra del titolo, colonne, editor, terminali, barra di stato e
spazio fra i pane hanno lo stesso sfondo del tema, senza fasce più scure. Le zone si distinguono così:

- i pane hanno un bordo sottile (d'accento su quello attivo, quando ce n'è più di uno) e la
  barretta colorata dello stato dell'agente; niente filo sotto l'intestazione;
- le tab dei terminali e quelle dei file hanno lo stesso aspetto: la tab attiva è una pillola
  arrotondata col tono della selezione e un trattino d'accento in basso, quella sotto il mouse si
  schiarisce, le altre non hanno fondo (testo attenuato, più tenue ancora per i terminali in
  background).

Colonne, barre, intestazioni e tab non hanno fili di separazione: bastano lo spazio e i titoli di
sezione. Restano solo i divisori che si trascinano (fra i due gruppi dell'editor, risultati ed
explorer del database, pannelli del Prompt Cleaner) e le righe delle tabelle.

Tipografia e spaziature della struttura:

- i titoli di sezione delle colonne (Workspace, File · cartella, Sessioni, Agenti, Modifiche ·
  branch) sono in grassetto leggero (Segoe UI Semibold 11), scritti come sono e non più in
  maiuscolo, con un tono a metà fra il testo attenuato e quello normale; il nome della cartella
  nel titolo File resta com'è sul disco;
- le righe selezionate o sotto il mouse dell'albero, delle sessioni, delle modifiche e degli
  agenti sono riquadri arrotondati rientrati dai bordi della colonna; l'agente selezionato e i
  suoi subagent aperti stanno in un unico riquadro; il file aperto ha in più un trattino d'accento
  a sinistra;
- il selettore del workspace è un riquadro arrotondato con il nome in grassetto leggero;
- la riga sotto ogni agente (programma, workspace, cartella) è in testo secondario più piccolo;
- i pallini di stato nelle colonne e nelle tab sono cerchi;
- la barra di stato è alta 24 px, con il testo centrato e un margine di 12 a sinistra;
- le altezze seguono una griglia di 4: righe di albero, sessioni, modifiche, subagent, explorer SQL
  e tabelle da 24, agenti (due righe di testo) da 44, titoli di sezione da 32, voci di menu da 28,
  campi e pulsanti da 28 (24 quelli compatti dentro barre e righe);
- File, Sessioni, Agenti ed explorer SQL condividono la stessa griglia: frecce e pallini in una
  fascia a 12 dal bordo, titoli e nomi tutti a 28, 16 in più per ogni livello dell'albero. In
  Modifiche la lettera dello stato sta nella fascia e il nome del file a 28;
- i testi che non ci stanno (titoli delle sessioni, sottoriga degli agenti, cartelle delle
  modifiche, aiuti dei campi) finiscono con «…».

**Testo secondario**: descrizioni, etichette dei campi, suggerimenti, sottorighe e tab non attive
usano un grigio che si legge in tutti i temi (contrasto di almeno 4,5 a 1 sul fondo dell'app, dei
popup e delle righe selezionate). Il grigio più tenue del tema resta per icone e segni.

## Lingua

Italiano e inglese, scelti con «Lingua» (`language`), cambio immediato. Tutta l'interfaccia è
tradotta, compresi browser, overlay delle annotazioni e messaggi di `spritzer statusline`/`hook`.

## Grandezze

- «Testo dei terminali» (`font_size`, anche `Ctrl+=`/`Ctrl+-`/`Ctrl+0` su un terminale) e font
  monospazio.
- «Testo dell'editor» (`editor_zoom`, 50–300%).
- «Testo delle conversazioni» (`chat_font_size`, 6–36 pt; predefinito «Come i terminali», cioè
  0). Con una conversazione a fuoco `Ctrl+=`/`Ctrl+-` cambiano solo questo e `Ctrl+0` torna a
  quello dei terminali.
- «Icone dell'interfaccia» (`icon_scale`, 80–150%): vale per tutte le icone dei comandi, che
  crescono o diminuiscono restando centrate nel loro pulsante senza cambiarne la zona cliccabile.
- «Testo degli explorer» (`explorer_text_scale`, 80–150%): albero, git, Agenti, Sessioni
  (anche i titoli di sezione e le sottorighe degli agenti).

## Popup e modali

Menu, popup e finestre che si aprono sopra il resto si staccano dalla finestra con un fondo un
poco più chiaro del pane (nei temi chiari quasi bianco), un bordo sottile più marcato di quello
dei pane, angoli arrotondati e un'ombra leggera sotto, un po' più lunga in basso. Nei temi chiari
l'ombra è più tenue.

- **Menu a comparsa** e sottomenu, popover `$env`, scelta del workspace, popup dei simboli
  (`Ctrl+click`), popup della tabella SQL e lista del completamento SQL: angoli da 6.
- **Tooltip**: angoli da 4. Il suggerimento una tantum con la freccia ha bordo e freccia nel
  colore d'accento.
- **Launcher**, Cerca file, Cerca nei file, impostazioni, foglio delle scorciatoie, consumo, coda
  delle indicizzazioni, subagent ed errori del browser: angoli da 8, ombra più profonda, e il resto
  della finestra è coperto da un velo uniforme del colore di fondo (più leggero nei temi chiari).
  La schermata iniziale ha lo stesso riquadro, senza velo.
- Nei menu la voce sotto il mouse o scelta con le frecce è un riquadro arrotondato rientrato dai
  bordi; le scorciatoie sono attenuate e allineate a destra; le voci spente sono più tenui; i
  separatori sono fili sottili rientrati dai lati.
- La ricerca nel terminale (`Ctrl+Shift+F`) è un popup come gli altri, sotto la barra del titolo a
  destra, con la lente, il cursore e il contatore (rosso se non trova nulla).
- Il riquadro del consumo che si apre dalla barra in basso e l'etichetta di ciò che si trascina
  hanno lo stesso stile dei popup.
- Nei popup di ricerca il campo è arrotondato con il bordo d'accento e l'anello (ha sempre la
  tastiera); le levette «Aa», «ab», «.*» accese hanno un fondo d'accento tenue arrotondato; la riga
  scelta ha lo sfondo della selezione con la barretta d'accento a sinistra.
- Avvisi, conferme e richieste di testo (es. «Importa WSDL», nome del branch) sono finestre di
  Windows nel tema dell'app: su Windows 11 hanno angoli arrotondati, ombra e bordo nel tono dei
  bordi; i pulsanti e il campo sono arrotondati. Su Windows 10 angoli e bordo restano quelli di
  sistema. La X della barra del titolo si evidenzia sotto il mouse e torna normale all'uscita.
- X, Alt+F4 ed Esc chiudono subito avvisi, conferme e richieste di testo e valgono sempre come
  annulla, mai come conferma: in una conferma equivalgono ad Annulla, in una scelta a nessuna
  scelta, in un messaggio a No, Annulla o OK secondo i pulsanti (es. una domanda Sì/No vale No,
  Sì/No/Annulla vale Annulla, un avviso con OK vale OK). Le finestre si possono riaprire e
  richiudere più volte; chiusa la finestra, Spritzer torna attivo e con il focus. Annullando
  l'aggiornamento non parte nessuna installazione e l'indicatore «⬆ x.y.z» resta nella barra di
  stato.
- Con il browser di debug aperto, l'area tolta al browser per mostrare un popup segue i suoi angoli
  arrotondati; l'ombra sopra il browser non si vede.

Click, tasti e posizioni dei popup non cambiano.

## Interfaccia

- Tooltip sulle icone dopo 500 ms di mouse fermo, con la scorciatoia della keymap.
- Le liste lunghe dei menu scorrono; i titoli di gruppo non si selezionano.
- Avvisi e conferme sono finestre nel tema dell'app, non MessageBox di Windows.
- Icona: fetta d'arancia in pixel art con il prompt `>_` ritagliato, su sfondo trasparente.
- **Micro-animazioni**: la comparsa di menu, sottomenu, popup, tooltip e finestre modali è
  accompagnata da una breve dissolvenza con un leggero scostamento di 4 px (verso l'alto, o verso
  il basso per i menu che si aprono in su); la chiusura è immediata. Anche lo sfondo sotto il mouse
  (pulsanti, righe, tab, voci dei menu) entra ed esce in dissolvenza, l'indicatore della tab attiva
  scorre da una tab all'altra e pallino e barretta dello stato dell'agente sfumano cambiando stato.
  Le animazioni durano circa 120 ms, non toccano mai il testo del terminale e non si applicano a
  scorrimento, ridimensionamento, apertura delle cartelle, divisione dei pane o compressione delle
  colonne. Seguono l'impostazione «Effetti di animazione» di Windows (anche in Desktop remoto):
  con l'effetto spento i cambi sono istantanei, senza riavviare l'app.

## Tasti

La keymap si cambia in `config.toml` (`[keys]`); le azioni hanno un nome (es. `find-file`,
`format-document`, `open-to-side`).

Prefisso `Ctrl+B`, stile tmux:

| Tasti | Azione |
|---|---|
| `%` o `\|` | split verticale |
| `"` o `-` | split orizzontale |
| frecce | focus |
| `Alt`/`Ctrl`+frecce | ridimensiona |
| `z` / `x` / `o` | zoom / chiudi pane / scambia |
| `c` / `n` / `p` / `1-9` / `&` | nuova tab / successiva / precedente / vai alla tab / chiudi tab |
| `s` | mostra o nasconde la sidebar |
| `w` | scelta del workspace |
| `,` | impostazioni |
| `[` | copy mode |
| `Spazio` | launcher |
| `g` | nuova conversazione con un agente (vedi [conversazioni.md](conversazioni.md)) |
| `u` | pannello consumo |
| `E` | errori del browser |
| `N` | invia le note del browser all'agente |
| `Ctrl+B` | invia `Ctrl+B` al terminale |
| `?` o `F1` | foglio delle scorciatoie (vedi [onboarding.md](onboarding.md)) |

Senza prefisso: `Ctrl+Shift+F` cerca nel terminale, doppio `Shift` cerca file, `Ctrl+Alt+F` cerca
nei file, `Ctrl+Shift+L` formatta, `Ctrl+W`/`Ctrl+Tab` per le tab dei file, `Ctrl+\` apri a lato.
Prompt Cleaner non ha una scorciatoia globale di default: si sceglie con l'azione
`prompt-window` (per esempio `"Ctrl+Alt+P" = "prompt-window"`); i conflitti con tasti già presi
sono segnalati. I tasti che valgono solo dentro la finestra (`Ctrl+Invio`, `Alt+Su`/`Giù` e gli
altri) sono in [finestra-prompt.md](finestra-prompt.md).
