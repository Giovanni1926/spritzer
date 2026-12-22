# Interventi per la finestra del prompt

Questo file elenca gli interventi sul codice che vengono da
[STUDIO-FINESTRA-PROMPT.md](STUDIO-FINESTRA-PROMPT.md), uno per scheda, per validarli prima di
trasformarli in feature. Ogni scheda dice la causa, cioè il dato o il difetto che giustifica
l'intervento, l'obiettivo, cioè che cosa cambia e come si riconosce che funziona, e come
implementarlo, con i file toccati e il modo di verificarlo. Le motivazioni lunghe e le misure stanno
nello studio; i numeri citati vengono dai transcript di Claude Code del progetto dall'11 al 21
dicembre 2026.

Stato al 22 dicembre 2026: in validazione, implementazione non ancora pianificata. Le decisioni
prese dopo lo studio sono in [Decisioni](#decisioni), e dove lo studio dice altro valgono quelle.
Gli esempi con i casi da provare per ogni intervento sono in
[ESEMPI-FINESTRA-PROMPT.md](ESEMPI-FINESTRA-PROMPT.md).

La difficoltà segue la mappa della skill `implements-features`: easy e medium vanno al subagente
Sonnet, hard e very hard a Opus. La colonna «Vale per» dice dove l'intervento serve. Spritzer si usa
su qualunque workspace, e alcune fonti di dati esistono solo in certi progetti: le tabelle di
traduzione di `src/entity/i18n.rs`, la knowledge base `docs/kb/` e le regole di
`scripts/check-layers.ps1` sono di questo repository, e altrove l'intervento deve funzionare senza.

## Riepilogo

| ID | Intervento | Fase | Difficoltà | Vale per | Dipende da | Issue |
|---|---|---|---|---|---|---|
| I-01 | Stima dei token calibrata | 0 | easy | ogni workspace | — | #133 |
| I-02 | Segmentazione del testo | 1 | medium | ogni workspace | — | #134 |
| I-03 | Compressioni per tipo di blocco | 1 | medium | ogni workspace | I-02 | #135 |
| I-04 | Emissione del «Dopo» | 1 | easy | ogni workspace | I-02 | #136 |
| I-05 | La finestra «Prima» e «Dopo» | 1 | hard | ogni workspace | I-01, I-02, I-03, I-04 | #137 |
| I-06 | Invio sicuro e copia | 1 | medium | ogni workspace | I-05 | #138 |
| I-07 | Proposta all'incolla lungo | 1 | easy | ogni workspace | I-05 | #139 |
| I-08 | Lettore del transcript di destinazione | 2 | hard | sessioni degli agenti di AGENTI | — | #140-#143 |
| I-09 | Suggerimento di una sessione nuova | 2 | medium | sessioni degli agenti di AGENTI | I-08, I-11 | #144 |
| I-10 | Timer della cache e nota di passaggio | 2 | medium | sessioni degli agenti di AGENTI; il timer solo dove la durata della cache è nota | I-08 | #145 |
| I-11 | Risoluzione dei riferimenti | 3 | hard | ogni workspace | I-02 | #146 |
| I-12 | Dalla descrizione al file | 3 | medium | ogni workspace; il secondo passo solo con tabelle di traduzione | I-11 | #147 |
| I-13 | Lint con gravità secondo il contesto | 3 | medium | ogni workspace | I-02 | #148 |
| I-14 | Marcature OSC 133 nei terminali | 3 | medium | ogni workspace | — | #149 |
| I-15 | Verifica presa dal terminale | 3 | medium | ogni workspace | I-13, I-14 | #150 |
| I-16 | Puntatori con le righe | 3 | easy | ogni workspace | I-11 | #151 |
| I-17 | Provenienza delle copie | 4 | medium | ogni workspace | I-02 | #152 |
| I-18 | Avviso sui documenti non salvati | 4 | easy | ogni workspace | I-11 | #153 |
| I-19 | Segreti oscurati per valore | 4 | easy | workspace con segreti salvati in Spritzer | I-03 | #154 |
| I-20 | Rischio sui permessi veri | 4 | easy | ogni workspace | I-13 | #155 |
| I-21 | Tabelle SQL citate | 4 | medium | workspace con connessioni SQL | I-11 | #156 |
| I-22 | Costo nella moneta giusta | 4 | medium | agenti con limiti o prezzi noti | I-08 | #157 |
| I-23 | File di istruzioni nella finestra | 5 | medium | workspace con file di istruzioni | I-01 | #158 |
| I-24 | Hook che risponde | 6 | medium | Claude Code collegato a Spritzer | — | #159 |
| I-25 | Verifica allo `Stop` | 6 | medium | Claude Code collegato a Spritzer | I-15, I-24 | #160 |
| I-26 | Perimetro in `PreToolUse` | 6 | easy | Claude Code collegato a Spritzer | I-24, I-29 | #161 |
| I-27 | Build con l'eseguibile bloccato | 6 | medium | progetti che compilano un eseguibile su Windows | I-24 | #162 |
| I-28 | Rimando ai terminali per i prompt scritti nel pane | 6 | medium | Claude Code collegato a Spritzer | I-14, I-24 | #163 |
| I-29 | Caselle per tipo di compito | 7 | medium | ogni workspace | I-13 | #164 |
| I-30 | Affermazioni verificabili | 7 | hard | ogni workspace | I-11, I-14 | #165 |
| I-31 | Nomi superati | 7 | easy | workspace con git | I-11 | #166 |
| I-32 | Vincoli del progetto | 7 | medium | progetti che dichiarano i vincoli | I-13 | #167 |
| I-34 | Raggio d'azione e divisione del lavoro | 7 | hard | ogni workspace | I-11, I-36 | #168 |
| I-35 | Materiale tagliato, ostile, personale o irraggiungibile | 7 | medium | ogni workspace | I-02 | #169 |
| I-36 | Storico dei prompt | 7 | medium | sessioni degli agenti di AGENTI | I-08 | #170 |
| I-37 | Indice momentaneo dei termini | 7 | medium | ogni workspace | I-11; I-24 per l'hook | #171, #172 |
| I-38 | Conflitti fra prompt e istruzioni | 7 | medium | workspace con file di istruzioni | I-23 | #173 |

Le fasi sono quelle dell'ordine di lavoro dello studio. La fase 2 rende più di tutte le altre: fino
all'8% delle letture dalla cache. Le voci I-30, I-31 e I-37 costano poco rispetto a quello che danno
e possono anticipare insieme alla fase 3. I-33 è stato scartato: vedi [Interventi
scartati](#interventi-scartati).

## Decisioni

Prese il 22 dicembre 2026, dopo lo studio; dove lo studio dice altro valgono queste.

1. La finestra non ha una scorciatoia: si apre dal menu «Strumenti», dal menu dell'intestazione dei
   pane agente e dalla proposta all'incolla lungo. (I-05)
2. La sessione nuova è solo un suggerimento: la nota spiega perché e indica il comando dell'agente,
   ma Spritzer non lo scrive nel pane. (I-09)
3. L'integrazione OSC 133 è attiva di default e si spegne dalle impostazioni; se la shell manda già
   le marcature, Spritzer non aggiunge niente. (I-14)
4. L'hook blocca o rifiuta solo per i controlli registrati da un prompt mandato dalla finestra; per
   tutto il resto informa. (I-24, I-25, I-26, I-27)
5. I vincoli del progetto stanno in `.spritzer/constraints.json`, versionato nel repository e letto
   da Spritzer e da `scripts/check-layers.ps1`. JSON si legge con `serde_json` e in PowerShell 5.1
   con `ConvertFrom-Json`; il nome è inglese perché il file finisce anche nei repository di altri.
   (I-32)
6. Lo storico salva solo le impronte dei prompt; il testo si rilegge dai transcript quando serve.
   (I-36)
7. I riferimenti alle issue restano come sono scritti: un numero dopo `#` può essere una issue di
   provider diversi o solo un numero, e dipende dal contesto. I-33 esce dal piano. (I-33)
8. Soglie iniziali: 20 righe per la proposta all'incolla lungo, 100.000 token di contesto per la
   nota sulla sessione nuova. (I-07, I-09)
9. I transcript si leggono per Claude Code, Codex, opencode e GitHub Copilot CLI, con una feature
   per agente. Antigravity si aggiungerà con una feature a parte quando #111-#116 saranno fatte.
   (I-08, I-09, I-10, I-22, I-36)
10. Chiudendo la finestra senza inviare, il testo resta fino alla chiusura di Spritzer, come nelle
    console momentanee del menu «Strumenti». (I-05)
11. Aperta dal menu «Strumenti», la finestra ha come destinazione l'ultimo pane agente con il focus
    nella tab corrente; se non ce n'è nessuno, la destinazione si sceglie dal menu ▾ di «Invia a».
    (I-05, I-06)
12. Una regola spenta dalla sua nota resta spenta nel workspace, salvata nelle sue impostazioni.
    (I-13)
13. Il numero massimo di agenti paralleli proposto dalla divisione del lavoro parte da 4, come in
    CLAUDE.md per il lavoro con cargo, e si cambia nelle impostazioni. (I-34)
14. I-27 non aspetta Antigravity: la prima fra I-27 e #112 aggiunge `is_file_locked` con il
    contratto già scritto in ARCHITETTURA.md, l'altra la riusa. (I-27)
15. Le guide del sito hanno una pagina nuova, «Finestra del prompt», scritta in due passi: la
    finestra con la sessione, poi le analisi e gli hook.
16. Le feature sono le issue #132-#175 su GitHub, create il 22 dicembre 2026: la radice #132, una
    issue per intervento (I-08 in quattro, I-37 in due) indicata nella colonna «Issue» del
    riepilogo, e due foglie per le guide del sito (#174, #175).


## Punti aperti

Restano da verificare durante l'implementazione, e le issue lo dicono:

- il formato di messaggi e chiamate agli strumenti nel database di opencode, di cui Spritzer oggi
  legge solo l'elenco delle sessioni, e il comando che apre una sessione nuova in GitHub Copilot CLI
  (I-08, I-09);
- la durata della cache di Codex, opencode e Copilot CLI (I-10): senza un dato affidabile il timer
  compare solo per Claude Code.

## Fase 0 · Correzioni indipendenti

### I-01 · Stima dei token calibrata

- Causa: `estimate_tokens` in `src/boundary/system/usage.rs` conta 4 caratteri per token, ma nei
  transcript il rapporto misurato è 2,1 (codice Rust 2,06, Markdown italiano 2,17, output di grep
  1,9). La ripartizione del contesto nel pannello del consumo mostra circa metà dei token veri di
  CLAUDE.md e della memoria.
- Obiettivo: una sola funzione di stima, usata dal pannello e dalla finestra, entro il 10% del
  conteggio di Claude Code.
- Come: una funzione pura che riceve testo e tipo (codice, prosa, output, sconosciuto) e usa una
  tabella di rapporti per famiglia di modello, ricalcolabile dallo storico (I-36). `usage.rs` la
  chiama al posto di `chars.div_ceil(4)`. Niente vocabolario BPE: pesa megabyte contro il budget di
  ±50 KB (#105) e sbaglia comunque di un fattore fra 1,6 e 1,9.
- Dove: nuovo `src/entity/tokens.rs`; `src/boundary/system/usage.rs`.
- Verifica: test unitari; per `docs/ARCHITETTURA.md`, 202.622 caratteri, la stima deve stare vicino
  ai 91.753 token che dichiara lo strumento Read.

## Fase 1 · La finestra

### I-02 · Segmentazione del testo

- Causa: per comprimere il materiale e controllare la prosa bisogna distinguerli. Oggi l'incolla
  passa intero da `paste_text`.
- Obiettivo: il testo diviso in blocchi con origine (scritto o incollato) e tipo (prosa, codice,
  log, stack trace, JSON, griglia, diff).
- Come: l'editor della finestra registra gli intervalli incollati, così l'origine è certa. Ogni
  blocco incollato passa da un classificatore riga per riga portato in Rust da `segments.ts` di
  SmallMonk: blocchi delimitati da fence, poi la quota di righe di stack, log o codice per
  paragrafo, e il parsing JSON. Funzioni pure.
- Dove: nuovi `src/entity/prompt/mod.rs` e `src/entity/prompt/segment.rs`.
- Verifica: test su esempi salvati come file: output di `cargo test`, stack trace .NET e Python,
  JSON, griglia SQL, prosa con codice in linea.

### I-03 · Compressioni per tipo di blocco

- Causa: un blocco incollato può pesare migliaia di token e resta nel contesto fino alla
  compattazione; nell'esempio dello studio il log di `cargo test` scende dell'87%. Il materiale
  lungo però compare in 3 primi prompt su 42: il risparmio è grande sul singolo prompt e piccolo
  nell'insieme.
- Obiettivo: ogni blocco ridotto senza perdere quello che serve all'agente, con l'elenco delle
  trasformazioni e l'annullamento blocco per blocco.
- Come: un modulo per tipo. `ansi` toglie le sequenze di escape. `drain` è un Drain semplificato:
  maschera numeri, id e percorsi, raggruppa le righe uguali in `[xN] modello` e tiene intere le
  righe d'errore. `trace` riconosce i frame di Rust, .NET, Python e JavaScript, tiene quelli il cui
  file è nell'indice del workspace e riassume gli altri. `json` riduce alla forma con un esempio per
  array, con `serde_json`. `grid` tiene intestazione, prime righe e conteggio. `secret` oscura le
  stringhe ad alta entropia; i valori noti arrivano con I-19. Ogni modulo restituisce il testo e una
  voce reversibile.
- Dove: nuova cartella `src/entity/prompt/compress/`.
- Verifica: test con il risparmio atteso; annullare una trasformazione restituisce l'originale byte
  per byte.

### I-04 · Emissione del «Dopo»

- Causa: la struttura conta quanto la lunghezza: tag attorno al materiale, domanda dopo un materiale
  lungo (TECNICHE-PROMPT.md, «Il materiale incollato»).
- Obiettivo: un testo finale deterministico, con i blocchi racchiusi in tag con attributi (comando,
  uscita, origine), la prosa parola per parola e i riferimenti risolti in coda.
- Come: una funzione pura da blocchi, trasformazioni e riferimenti al testo finale. La prosa non
  viene mai riscritta: i cambi alle frasi restano proposte nella sezione «Prima».
- Dove: nuovo `src/entity/prompt/emit.rs`.
- Verifica: test di confronto con testi attesi salvati.

### I-05 · La finestra «Prima» e «Dopo»

- Causa: oggi non c'è un posto dove vedere il prompt prima dell'invio: l'unica strada è l'incolla
  diretto nel pane.
- Obiettivo: una finestra con «Prima» (editor con le note sottolineate) e «Dopo» (sola lettura,
  ricalcolato mentre scrivi), l'elenco delle note con i loro pulsanti e il peso in token delle due
  versioni. Si apre dal menu «Strumenti», dal menu dell'intestazione dei pane agente e dalla
  proposta all'incolla lungo (I-07), senza scorciatoia, e si stacca in una finestra a sé. Aperta da
  «Strumenti», la destinazione è l'ultimo pane agente con il focus nella tab corrente. Chiusa senza
  inviare, tiene il testo fino alla chiusura di Spritzer.
- Come: un nuovo tipo di console momentanea con una seconda vista, sul modello della vista «Modulo»
  dei file `.http`, così la sezione «Prima» eredita l'editor. L'analisi gira a ogni modifica dopo un
  breve ritardo; segmentazione e lint devono stare sotto i 10 ms. Voci nei due menu, testi in due
  lingue, distacco con «Stacca in una finestra».
- Dove: `src/entity/console.rs`, nuovo `src/boundary/ui/explorer/prompt_view.rs`, nuovo
  `src/control/app/prompt_glue.rs`, il menu «Strumenti» e il menu dell'intestazione del pane,
  `src/entity/i18n.rs`, `src/boundary/ui/explorer/dock.rs`.
- Verifica: prova in interfaccia con `review-features`: apertura dai tre punti, ricalcolo mentre si
  scrive, annullamento di una trasformazione, finestra staccata.

### I-06 · Invio sicuro e copia

- Causa: `paste_text` scrive solo nel pane con il focus e non guarda che cosa c'è sullo schermo. Un
  prompt incollato in una shell esegue ogni riga; dentro un dialogo sceglie un'opzione.
- Obiettivo: «Invia a ‹agente› ▾», «Incolla senza inviare» e «Copia», con tre controlli: la
  destinazione è un pane agente con il bracketed paste attivo; sullo schermo non c'è un dialogo
  (permesso, `AskUserQuestion`, approvazione del piano); se l'agente sta lavorando, un avviso dice
  che il messaggio finirà in coda.
- Come: `paste_to(pane, testo, invio)` ricavata da `paste_text`. Gli agenti fra cui scegliere
  vengono dalla colonna AGENTI con il loro stato, i dialoghi da `src/entity/term/prompt.rs`, lo
  stato di lavoro da OSC 7501 e da `spritzer hook`. I controlli sono una funzione pura dallo stato
  del pane all'esito.
- Dove: `src/control/app/keys.rs`, `src/control/app/prompt_glue.rs`.
- Verifica: test dei controlli; prova con un agente al lavoro, con un dialogo aperto e con una shell
  come destinazione.

### I-07 · Proposta all'incolla lungo

- Causa: la maggior parte dei prompt si scrive direttamente nel pane, e chi incolla un log non apre
  una finestra apposta.
- Obiettivo: quando in un pane agente si incollano 20 righe o più, Spritzer propone di aprire il
  blocco nella finestra; se rifiuti, lo incolla com'è.
- Come: un controllo in `paste_text` prima dell'invio, la proposta nella barra di stato, la soglia
  (20 righe all'inizio) e lo spegnimento nelle impostazioni.
- Dove: `src/control/app/keys.rs`, impostazioni in `config.toml`.
- Verifica: prova con un incolla di 19 e di 20 righe.

## Fase 2 · La sessione e la cache

### I-08 · Lettore del transcript di destinazione

- Causa: per sapere che cosa la sessione di destinazione conosce già servono i file che ha letto e
  modificato. `usage.rs` legge i transcript solo per il consumo, e ha già 1.817 righe prima dei
  test, oltre la soglia di 1.500.
- Obiettivo: per ogni sessione aperta in un pane, con qualunque agente della colonna AGENTI (Claude
  Code, Codex, opencode, GitHub Copilot CLI), i file e gli intervalli di righe letti, i file
  modificati, le compattazioni, il contesto attuale e l'ora dell'ultima risposta, in un modello
  comune a tutti gli agenti.
- Come: un lettore per formato, tutti incrementali per offset come `subagents.rs`, che riempiono la
  stessa struttura. Claude Code: JSONL in `%USERPROFILE%\.claude\projects\`, strumenti Read, Edit,
  Write e Bash. Codex: rollout in `%USERPROFILE%\.codex\sessions\`, comandi di shell e
  `apply_patch`. Copilot CLI: `events.jsonl` in `%USERPROFILE%\.copilot\session-state\`. Per questi
  tre `usage.rs` sa già trovare il file giusto per pane, e quella logica va riusata, non copiata. Di
  opencode `src/boundary/system/sessions.rs` legge solo l'elenco delle sessioni da `opencode.db`
  (tabella `session_v2`, con token e costo); messaggi e chiamate agli strumenti stanno nello stesso
  database e il loro formato va studiato, partendo da `docs/studi/STUDIO-SESSIONI.md`. In tutti i
  casi vanno riconosciute anche le letture fatte con la shell (`sed -n 'a,bp'`, `cat`,
  `Get-Content`, `head`), perché nei transcript di Claude Code Read è solo l'11% delle letture; il
  parsing dei comandi è una funzione pura comune.
- Dove: nuovo `src/boundary/system/session_facts.rs` (o una cartella con un file per agente), nuovo
  `src/entity/prompt/session.rs`, ricerca del file per pane in `src/boundary/system/usage.rs`. Si
  implementa in quattro feature: modello comune e Claude Code, poi Codex, Copilot CLI e opencode.
- Verifica: test del parsing su righe reali anonimizzate di ogni formato; sui transcript di Claude
  Code i numeri devono coincidere con quelli dello studio.

### I-09 · Suggerimento di una sessione nuova

- Causa: 39 turni su 100 non hanno file in comune con il resto della sessione, e 24 di questi
  partono oltre i 100.000 token. Mandarli in una sessione nuova avrebbe evitato fino all'8% delle
  letture dalla cache, la voce più grande fra quelle misurate.
- Obiettivo: quando il prompt non tocca nessun file dell'insieme di lavoro e il contesto supera i
  100.000 token, una nota spiega che conviene una sessione nuova e indica il comando dell'agente di
  destinazione (`/clear` in Claude Code, `/new` in Codex e opencode; per Copilot CLI è da
  verificare). Spritzer non scrive niente nel pane: il comando lo dai tu, e dopo «Invia a» manda il
  prompt nella sessione nuova. La sessione vecchia resta nella sezione SESSIONI.
- Come: la sovrapposizione fra i file risolti dal prompt (I-11) e l'insieme di lavoro (I-08) è una
  funzione pura; la soglia sta nelle impostazioni. La nota non compare se il prompt non porta a
  nessun file, e resta un suggerimento, perché nessun file in comune non prova che il compito sia
  scollegato.
- Dove: `src/entity/prompt/session.rs`, `src/control/app/prompt_glue.rs`.
- Verifica: test della regola; prova con una sessione grande e un prompt su un'altra area dell'app.

### I-10 · Timer della cache e nota di passaggio

- Causa: la cache di Claude Code dura un'ora. Dopo una pausa più lunga la prima richiesta riscrive
  tutto il contesto (4,8% delle scritture in cache), e le compattazioni valgono un altro 4,9%.
- Obiettivo: la finestra mostra quanto manca alla scadenza della cache della destinazione, solo per
  gli agenti di cui si conosce la durata: per Claude Code un'ora, come risulta dai transcript. Se la
  cache è scaduta e il compito è nuovo, la nota suggerisce la sessione nuova. Vicino alla
  compattazione automatica, per qualunque agente, propone una nota di passaggio (file toccati,
  comandi con il loro esito, commit) da mandare in una sessione nuova.
- Come: ora dell'ultima risposta e contesto vengono da I-08 e, per Claude Code, dalla statusLine.
  Per gli altri agenti la durata della cache va cercata nella loro documentazione; senza un dato
  affidabile il timer non compare. La nota di passaggio è una funzione pura sui fatti della
  sessione.
- Dove: `src/entity/prompt/session.rs`, `src/boundary/ui/explorer/prompt_view.rs`.
- Verifica: test con orari simulati; prova dopo una pausa di oltre un'ora.

## Fase 3 · Risoluzione e controllo

### I-11 · Risoluzione dei riferimenti

- Causa: solo il 17% dei primi prompt cita un file, e nessuna delle 1.096 ricerche fatte dall'agente
  dopo un prompt cercava un nome scritto nel prompt.
- Obiettivo: nomi di file, simboli, tabelle e commit diventano `file:riga` o riferimenti esatti.
  "Questo file" diventa il documento attivo, "l'errore" l'ultimo errore nel pane. Un riferimento
  ambiguo diventa una nota «Scegli».
- Come: le menzioni si estraggono con espressioni regolari (testo fra backtick, percorsi, nomi in
  snake_case e CamelCase, nomi di tabella) e si cercano in modo asincrono nell'indice, nel catalogo
  SQL e in git; i risultati arrivano con `Wake::Search` e `Wake::Sql`. I refusi si confrontano con
  il nome più vicino.
- Dove: nuovo `src/entity/prompt/resolve.rs`; usa `IndexRegistry::symbols` e `search`
  (`src/boundary/system/index/mod.rs`), `src/entity/index/fuzzy.rs`, `src/boundary/system/git.rs`,
  il catalogo SQL.
- Verifica: test dell'estrazione; prova con nomi giusti, sbagliati e ambigui.

### I-12 · Dalla descrizione al file

- Causa: l'agente cerca quello che il prompt descrive a parole, non i nomi.
- Obiettivo: una descrizione ("il pannello del consumo", «Stacca in una finestra») porta a pochi
  file probabili, offerti come puntatori da aggiungere con un click.
- Come, dalla fonte più generale alla più specifica. La ricerca letterale delle etichette citate nel
  workspace vale ovunque e trova le etichette scritte nel codice. Il secondo passo, nelle tabelle di
  traduzione, vale solo dove esistono: in Spritzer `src/entity/i18n.rs`, altrove JSON di locale,
  `.po` o `.resx`; molti workspace non ne hanno. Poi i titoli della documentazione del progetto (in
  questo repository anche `docs/kb/` e le tabelle di ARCHITETTURA.md) e le co-occorrenze parole e
  file dallo storico (I-36). I risultati sono probabili e non entrano nel «Dopo» senza un click.
- Dove: `src/entity/prompt/resolve.rs`, ricerca nei file dell'indice.
- Verifica: prova con etichette italiane, inglesi e descrizioni libere; su un workspace senza
  tabelle di traduzione deve restare solo il primo passo, senza errori.

### I-13 · Lint con gravità secondo il contesto

- Causa: le regole di TECNICHE-PROMPT.md pesano in modo diverso secondo il punto della sessione. Le
  parole che rimandano ad altro compaiono nel 31% dei primi prompt e nel 16% dei successivi, e solo
  nei primi l'agente non ha antecedenti. Le correzioni sono il 4% dei prompt, quindi il lint non
  deve disturbare le risposte brevi.
- Obiettivo: note con l'intervallo nel testo e una gravità che dipende dalla posizione nella
  sessione, da una compattazione recente e dall'agente di destinazione; ogni regola si spegne dalla
  sua nota, per il workspace, e si riaccende dalle sue impostazioni.
- Come: regole come dati, con espressioni regolari italiane e inglesi (`regex-lite`, già una
  dipendenza); il contesto della sessione arriva da I-08.
- Dove: nuovo `src/entity/prompt/lint.rs`.
- Verifica: test per regola con esempi positivi e negativi.

### I-14 · Marcature OSC 133 nei terminali

- Causa: Spritzer non sa dove comincia e finisce un comando né con che codice è uscito, e il dato
  serve alla verifica (I-15), alla provenienza delle copie (I-17), alle affermazioni sullo stato
  (I-30) e al rimando ai terminali (I-28).
- Obiettivo: per ogni pane, l'elenco dei comandi con testo, righe dell'output e codice di uscita.
  L'integrazione è attiva di default e si spegne dalle impostazioni.
- Come: libghostty-vt legge già le marcature: per ogni riga sa se è un prompt
  (`Row::semantic_prompt`) e per ogni cella se è prompt, input o output (`Cell::semantic_content`),
  quindi la struttura non va ricostruita. Lo scanner OSC di Spritzer deve solo intercettare il
  codice di uscita della marcatura D (`ESC ]133;D;<codice>`). Le shell però non mandano le marcature
  da sole. Alle shell che avvia, Spritzer aggiunge un piccolo script: in pwsh avvolge la funzione
  `prompt` (D con il codice del comando precedente, poi A, il prompt di sempre e B; C all'Invio
  tramite PSReadLine), in bash usa `PROMPT_COMMAND` e `PS0`. Lo script chiama il prompt originale e,
  se il suo testo contiene già le marcature (oh-my-posh configurato per mandarle), non ne aggiunge.
  Senza marcature si ripiega sulla riga del prompt (`PS C:\…>`), senza codice di uscita.
- Dove: `src/entity/term/osc.rs`, `src/entity/term/pane.rs`, l'avvio delle shell, le impostazioni.
- Verifica: test dello scanner; prova con pwsh semplice, pwsh con oh-my-posh, bash, e con
  l'integrazione spenta.

### I-15 · Verifica presa dal terminale

- Causa: dare all'agente un modo per verificare il lavoro è spesso l'informazione che rende di più,
  ma lo fa solo il 12% dei primi prompt.
- Obiettivo: la nota «Verifica assente» con «Applica», che inserisce l'ultimo comando fallito in una
  shell della stessa cartella o un candidato dal progetto.
- Come: il comando fallito viene da I-14. I candidati sono generici: `cargo test` se c'è un
  `Cargo.toml`, lo script `test` di `package.json`, gli script con test o check nel nome, i comandi
  citati in CLAUDE.md o AGENTS.md. Più avanti anche i comandi che hanno chiuso compiti simili
  (I-36).
- Dove: `src/entity/prompt/lint.rs`, `src/control/app/prompt_glue.rs`.
- Verifica: prova dopo un test fallito; test dei candidati su cartelle di esempio.

### I-16 · Puntatori con le righe

- Causa: le letture di file sono il 55% del testo che gli strumenti mettono nel contesto, e
  `docs/ARCHITETTURA.md` da solo vale circa 92.000 token.
- Obiettivo: un riferimento a un simbolo o a un documento diventa un intervallo di righe, così
  l'agente legge solo quel pezzo.
- Come: per un simbolo, dalla definizione indicata dall'indice alla definizione successiva; per il
  Markdown, la sezione sotto il titolo, con le righe prese dal parser dell'anteprima.
- Dove: `src/entity/prompt/resolve.rs`.
- Verifica: test su file di esempio.

## Fase 4 · I dati che ha solo Spritzer

### I-17 · Provenienza delle copie

- Causa: un blocco copiato dentro Spritzer e incollato nella finestra viene classificato dalla forma
  delle righe, anche se Spritzer sapeva da dove veniva.
- Obiettivo: all'incolla, tipo certo e attributi: pane e comando con il codice di uscita, file e
  righe, connessione SQL, richiesta `.http`, pagina del browser.
- Come: a ogni copia un registro annota origine e impronta (`sha2`, già una dipendenza), con un
  numero massimo di voci. All'incolla nella finestra, se l'impronta coincide, il blocco prende tipo
  e attributi dal registro.
- Dove: i cinque punti di copia (terminale, editor, griglia SQL, risposta `.http`, browser),
  registro in `src/control/app/`.
- Verifica: prova di copia e incolla da ognuna delle cinque origini.

### I-18 · Avviso sui documenti non salvati

- Causa: l'agente legge il disco. Se il file citato ha modifiche non salvate nell'editor, lavora
  sulla versione vecchia senza saperlo; Claude Code avvisa solo dei cambiamenti su disco (53 volte
  nei transcript).
- Obiettivo: una nota con «Salva e invia».
- Come: lo stato dei documenti modificati dell'editor, confrontato con i file risolti (I-11).
- Dove: `src/control/app/prompt_glue.rs`.
- Verifica: prova con un file modificato e non salvato.

### I-19 · Segreti oscurati per valore

- Causa: l'oscuramento per entropia lascia passare i segreti con poca entropia, come le password
  brevi.
- Obiettivo: i segreti che Spritzer conosce (variabili `$env` cifrate con DPAPI, password SQL nella
  Gestione credenziali, stringhe di connessione) si oscurano sempre, per valore esatto.
- Come: `compress/secret` riceve da `boundary` l'elenco dei valori, solo in memoria e solo durante
  l'analisi; i valori non finiscono mai nell'elenco delle trasformazioni.
- Dove: `src/entity/prompt/compress/`, `src/entity/agent_env.rs`, credenziali SQL.
- Verifica: test con un valore noto dentro un log; controllo che il valore non compaia in nessun
  file scritto.

### I-20 · Rischio sui permessi veri

- Causa: la regola «operazione rischiosa senza vincoli» guarda solo le parole.
- Obiettivo: la gravità dipende dai permessi veri: una connessione SQL con `cli_writes` o in sola
  lettura, il branch corrente (`main` e `develop` contro un branch di feature).
- Come: la regola riceve le connessioni del workspace e il branch da `git.rs`.
- Dove: `src/entity/prompt/lint.rs`.
- Verifica: test della regola sui casi.

### I-21 · Tabelle SQL citate

- Causa: incollare schemi interi pesa; servono le colonne citate e il collegamento fra le tabelle.
- Obiettivo: per le tabelle nominate, le colonne citate e il percorso più breve fra le chiavi
  esterne, con dialetto e permesso di scrittura della connessione. Il resto l'agente lo chiede a
  `spritzer-sql --mcp`.
- Come: un grafo dalle chiavi esterne del catalogo e una ricerca in ampiezza.
- Dove: `src/entity/sql_table_info.rs`, `src/entity/prompt/resolve.rs`.
- Verifica: test sul grafo; prova su un database di esempio.

### I-22 · Costo nella moneta giusta

- Causa: i token non dicono quanto pesa un prompt su un abbonamento.
- Obiettivo: il costo nella moneta di ogni agente: la percentuale del limite di 5 ore con un
  abbonamento a Claude Code o Codex, i dollari con una chiave API, le richieste premium per Copilot
  CLI.
- Come: per Claude Code `rate_limits` dalla statusLine, per Codex `rate_limits` dai rollout
  (`usage.rs` li legge già), per Copilot gli eventi di consumo, che non hanno limiti né costi in
  dollari; per opencode dipende dal provider configurato. Il rapporto fra la variazione della
  percentuale e i token consumati si stima dallo storico.
- Dove: `src/entity/prompt/estimate.rs`, `src/boundary/cli/statusline.rs`,
  `src/boundary/system/usage.rs`.
- Verifica: confronto fra stima e variazione osservata del limite.

## Fase 5 · I file di istruzioni

### I-23 · File di istruzioni nella finestra

- Causa: CLAUDE.md, AGENTS.md, le skill e la memoria si caricano a ogni sessione e nessuno li
  controlla. In questo repository `AGENTS.md` non ha la sezione sui subagenti di `CLAUDE.md`, e
  `docs/ARCHITETTURA.md` cita `is_file_locked`, che nel codice non c'è ancora.
- Obiettivo: aperto nella finestra, un file di istruzioni mostra il peso per sezione, le copie che
  divergono (sezione per sezione), i riferimenti morti, i rimandi a file grandi interi e le sezioni
  da spostare in `.claude/rules/` con `paths:`.
- Come: il Markdown diviso in sezioni per titolo, con backtick, link e percorsi estratti;
  l'esistenza si controlla nell'indice; le copie si confrontano per impronta e poi con un diff per
  sezione; il peso viene da I-01.
- Dove: nuovo `src/entity/prompt/instructions.rs`.
- Verifica: test; su questo repository deve trovare i due casi citati nella causa.

## Fase 6 · Gli hook

### I-24 · Hook che risponde

- Causa: `spritzer hook` esce sempre con 0 e non scrive niente su stdout: manda solo lo stato alla
  finestra. Su `PreToolUse` ascolta solo `AskUserQuestion|ExitPlanMode`.
- Obiettivo: l'hook legge un file di controlli per sessione e risponde con il JSON previsto da
  Claude Code; gli eventi si estendono a `PreToolUse` su `Edit|Write` e `Bash`. Blocca
  (`decision: "block"`) o rifiuta (`permissionDecision: "deny"`) solo per i controlli registrati da
  un prompt mandato dalla finestra; per tutto il resto al massimo aggiunge contesto
  (`additionalContext`).
- Come: la finestra scrive il file in `%LOCALAPPDATA%\spritzer\` e l'hook lo legge, restando sotto
  il timeout di 10 s; senza file l'hook si comporta come oggi. Il collegamento dalla categoria
  «Integrazioni» aggiorna i matcher in `~/.claude/settings.json`.
- Dove: `src/boundary/cli/hook.rs` (`EVENTS`, `run`), `src/entity/integrations.rs`.
- Verifica: test della risposta per ogni evento; prova con l'hook collegato, con e senza controlli
  registrati.

### I-25 · Verifica allo `Stop`

- Causa: una verifica scritta nel prompt dipende dalla memoria del modello.
- Obiettivo: se un prompt mandato dalla finestra dichiara una verifica, l'hook `Stop` controlla nel
  transcript che il comando sia passato dopo l'ultima modifica; se no risponde `decision: "block"`
  con il motivo e l'agente continua.
- Come: la finestra registra comando e sessione nel file dei controlli; l'hook legge il transcript
  dall'ultimo Edit o Write in poi. `stop_hook_active` e il limite di otto continuazioni evitano i
  giri a vuoto.
- Dove: `src/boundary/cli/hook.rs`, `src/control/app/prompt_glue.rs`.
- Verifica: prova con una verifica che prima fallisce e poi passa.

### I-26 · Perimetro in `PreToolUse`

- Causa: «solo `src/entity/sql.rs`» resta un'indicazione che l'agente può dimenticare.
- Obiettivo: le modifiche fuori dal perimetro dichiarato vengono rifiutate con il motivo
  (`permissionDecision: "deny"`).
- Come: il perimetro estratto dal prompt (I-29) va nel file dei controlli; l'hook confronta i
  percorsi di Edit e Write.
- Dove: `src/boundary/cli/hook.rs`.
- Verifica: prova con una modifica fuori dal perimetro.

### I-27 · Build con l'eseguibile bloccato

- Causa: `cargo build` è fallito 11 volte con «Accesso negato (os error 5)» perché lo `spritzer.exe`
  da sovrascrivere era in esecuzione.
- Obiettivo: prima di un comando di build l'hook avvisa l'agente se l'eseguibile di destinazione è
  aperto, invece di lasciarlo scoprire dalla build fallita. Non blocca, perché è un controllo del
  progetto e non un controllo registrato dalla finestra.
- Come: `is_file_locked` in `platform::os`, già prevista per Antigravity (#112), che prova ad aprire
  il file in scrittura senza condivisione: la prima fra I-27 e #112 la aggiunge, l'altra la riusa.
  Per Rust il percorso viene da `CARGO_TARGET_DIR` e dal nome del pacchetto; per altri progetti il
  controllo vale per qualunque eseguibile indicato. La risposta è solo un `additionalContext` con il
  motivo.
- Dove: `src/boundary/platform/win32/os.rs` e il contratto di `platform::os`,
  `src/boundary/cli/hook.rs`.
- Verifica: prova con l'eseguibile aperto e poi chiuso.

### I-28 · Rimando ai terminali per i prompt scritti nel pane

- Causa: 146 prompt su 188 continuano una conversazione, sono brevi (mediana 52 caratteri) e non
  passeranno dalla finestra.
- Obiettivo: l'hook `UserPromptSubmit` aggiunge una riga su che cosa è successo nei terminali
  dall'ultimo turno (comando, codice di uscita, numero di righe), senza il contenuto; lo strumento
  MCP nuovo `terminal_tail` legge le righe quando servono.
- Come: i comandi arrivano da I-14 e la riga va in `additionalContext`. L'app desktop di Claude fa
  già una cosa simile (7 volte nei transcript).
- Dove: `src/boundary/cli/hook.rs`, `src/boundary/cli/mcp.rs`.
- Verifica: prova con un test fallito fra due prompt.

## Fase 7 · Quello che il prompt presuppone sul progetto

### I-29 · Caselle per tipo di compito

- Causa: una nota "prompt vago" non dice che cosa manca. Il 21% dei primi prompt parla di operazioni
  git, e quando la consegna non è detta l'agente sceglie da sé.
- Obiettivo: il tipo del compito riconosciuto (bug, feature, refactor, domanda, revisione,
  documentazione) e note sulle caselle mancanti, sulla consegna (commit, push, PR, risposta) quando
  si è su un branch condiviso e sul perimetro nei refactor.
- Come: parole chiave e verbi italiani e inglesi; le caselle di ogni tipo come dati, ognuna con i
  suoi rilevatori; il branch da `git.rs`. Il perimetro dichiarato serve anche a I-26.
- Dove: nuovo `src/entity/prompt/task.rs`.
- Verifica: test per ogni tipo.

### I-30 · Affermazioni verificabili

- Causa: l'agente prende per vere le affermazioni del prompt sul progetto, e quando sono sbagliate
  lo scopre cercando, o non lo scopre.
- Obiettivo: esistenza, posizione, relazioni, quantità, stato, tempo e lavoro già fatto controllati,
  con esito confermato, smentito o non verificabile; le smentite hanno il pulsante «Aggiungi la
  correzione», che la scrive fra i riferimenti.
- Come: l'estrazione produce una lista di `Claim` (tipo, soggetto, oggetto, intervallo nel testo).
  Le verifiche sono asincrone: `SymbolQuery::Definitions` per esistenza e posizione,
  `SymbolQuery::Usages` per le relazioni (un uso fra la definizione del chiamante e la successiva),
  righe dallo snapshot dell'indice, esito dei comandi (I-14), documenti non salvati, `git status` e
  `git log`.
- Dove: nuovo `src/entity/prompt/claims.rs`, `src/control/app/prompt_glue.rs`.
- Verifica: test dell'estrazione; gli esempi dello studio: "aggiungi a `usage.rs`" segnala le 1.817
  righe, "il test ora passa" segnala l'uscita 101.

### I-31 · Nomi superati

- Causa: un percorso citato può essere stato rinominato o cancellato.
- Obiettivo: una nota con il nome nuovo, o con il commit che ha cancellato il file.
- Come: `renames(dir, n)` esegue `git log -M --diff-filter=RD --name-status` sugli ultimi commit,
  nel thread di git; il parsing è una funzione pura come `parse_status`. Si chiama solo quando un
  percorso citato non è nell'indice.
- Dove: `src/boundary/system/git.rs`.
- Verifica: test del parsing; prova dopo un `git mv`.

### I-32 · Vincoli del progetto

- Causa: le regole di questo progetto (strati, 1.500 righe per file, ±50 KB di binario) stanno in
  `scripts/check-layers.ps1` e nei documenti. Spritzer si usa anche su altri progetti e non può
  tenerle nel codice.
- Obiettivo: un prompt che chiede qualcosa contro le regole, come codice di sistema in `entity` o
  un'aggiunta a un file oltre la soglia, riceve una nota prima dell'invio.
- Come: il file `.spritzer/constraints.json`, versionato nel repository, con righe massime per file,
  importazioni vietate per cartella e budget, letto da Spritzer (`serde_json`) e da
  `scripts/check-layers.ps1` (`ConvertFrom-Json`), che non tiene più le regole scritte dentro lo
  script. Senza il file restano i controlli generici.
- Dove: nuovo modulo di lettura in `src/boundary/system/`, regole in `src/entity/prompt/lint.rs`,
  `scripts/check-layers.ps1`.
- Verifica: le regole di oggi riscritte nel file danno lo stesso risultato dello script attuale.



### I-34 · Raggio d'azione e divisione del lavoro

- Causa: chi chiede di cambiare una funzione non vede chi la usa; i compiti grandi meritano più
  sforzo o la modalità piano; le richieste indipendenti si possono fare in parallelo.
- Obiettivo: per i simboli citati, i file che li usano e i test coinvolti; una stima della
  dimensione del compito; la proposta di dividere richieste indipendenti su file disgiunti in
  workspace separati su worktree git.
- Come: gli usi arrivano da `SymbolQuery::Usages`. Un uso è di test se sta in un file di test per
  percorso (`tests/`, `*_test.*`, `*.spec.*`) o dopo il `#[cfg(test)]` del file; se l'indice non lo
  sa già, si registra per ogni file la riga di quell'attributo. La stima viene dallo storico (I-36);
  i worktree dal menu ▾ che esiste già; il numero massimo di agenti paralleli parte da 4 e si cambia
  nelle impostazioni.
- Dove: nuovo `src/entity/prompt/impact.rs`, `src/boundary/system/index/`.
- Verifica: test su un progetto di esempio; per `paste_text` deve trovare i cinque chiamanti:
  `paste`, `forward_notes` e `forward_errors` in `keys.rs`, `drop_on_pane` in `drop_glue.rs` e
  `on_browser_wake` in `app.rs`.

### I-35 · Materiale tagliato, ostile, personale o irraggiungibile

- Causa: un materiale tagliato fa lavorare l'agente su metà del problema; una pagina incollata può
  contenere istruzioni rivolte al modello; una griglia di produzione può contenere dati personali;
  un link a una porta chiusa fa fallire l'agente.
- Obiettivo: una nota per ognuno dei quattro casi; i dati personali oscurati come i segreti; il
  blocco con istruzioni sospette racchiuso come dato.
- Come: il taglio con `serde_json` (`Error::is_eof`), il conteggio di fence e parentesi e `split` di
  `src/entity/sql.rs` per l'SQL. Le iniezioni con un elenco di frasi italiane e inglesi. I dati
  personali con `regex-lite` e le somme di controllo (modulo 97 per l'IBAN, Luhn per le carte,
  carattere di controllo del codice fiscale). I link `localhost` con
  `std::net::TcpStream::connect_timeout` in un thread, e un elenco di host che chiedono il login.
- Dove: nuovo `src/entity/prompt/material.rs`.
- Verifica: test per ogni caso.

### I-36 · Storico dei prompt

- Causa: il testo che si ripete in molti prompt va in un comando slash o in una skill, e diverse
  voci (I-01, I-12, I-15, I-34) hanno bisogno di statistiche sui prompt passati.
- Obiettivo: note sui passaggi ripetuti in almeno tre prompt; i rapporti caratteri/token ricalcolati
  per modello; le co-occorrenze fra parole e file. Più avanti, i prompt simili a quelli seguiti da
  una correzione, solo oltre una soglia di casi (oggi 7 correzioni e 9 interruzioni su 188 prompt).
- Come: impronte di winnowing dei prompt scritti a mano, estratti dai transcript di tutti gli agenti
  della colonna AGENTI con il filtro dello script di misura (niente skill, riassunti o brief di
  subagent). Si salvano solo le impronte, in `%LOCALAPPDATA%\spritzer\`; quando una nota deve
  mostrare un passaggio ripetuto, il testo si rilegge dai transcript, che sono già sul disco, così
  non esiste una seconda copia dei prompt. Se un transcript è stato cancellato, la nota dice dove
  c'era la ripetizione senza mostrarla. Le correzioni si etichettano dal prompt successivo o dal
  segno di interruzione che l'agente scrive nel transcript.
- Dove: nuovo `src/entity/prompt/history.rs`, file in `%LOCALAPPDATA%\spritzer\`.
- Verifica: sugli stessi transcript i numeri devono coincidere con quelli dello script dello studio.

### I-37 · Indice momentaneo dei termini

- Causa: senza memoria la finestra rifarebbe le stesse domande di risoluzione a ogni prompt, e i
  prompt scritti nel pane non ricevono niente.
- Obiettivo: per ogni sessione di destinazione, una mappa dai termini come li scrivi alle loro
  destinazioni (file, simbolo, etichetta, tabella), con conteggio, origine e stato confermato
  o probabile, buttata con `/clear` o alla fine della sessione. Serve alla risoluzione stabile, al
  completamento nella sezione «Prima», alle incoerenze e al rimando nell'hook.
- Come: normalizzazione dei termini (minuscole, senza articoli, plurali e singolari uniti) ed
  estrazione di identificatori, percorsi, etichette e gruppi nominali ricorrenti con funzioni pure;
  l'indice sta in memoria e, per l'hook, in un file per sessione.
- Dove: nuovo `src/entity/prompt/glossary.rs`, `src/control/app/prompt_glue.rs`; la parte dell'hook,
  in `src/boundary/cli/hook.rs`, è una feature a parte che aspetta I-24.
- Verifica: test della normalizzazione; due prompt consecutivi con lo stesso termine ambiguo: la
  seconda volta la finestra non fa la domanda.

### I-38 · Conflitti fra prompt e istruzioni

- Causa: se il prompt dice il contrario di CLAUDE.md, l'agente sceglie in silenzio.
- Obiettivo: una nota informativa, mai bloccante, perché un prompt può voler cambiare una regola.
- Come: terne soggetto, polarità e oggetto estratte dal prompt e dai file di istruzioni (I-23),
  confrontate per oggetto. La precisione è bassa, per questo la voce viene per ultima.
- Dove: `src/entity/prompt/lint.rs`, `src/entity/prompt/instructions.rs`.
- Verifica: test su coppie di frasi note.

## Interventi scartati

### I-33 · Issue citate

Scartato il 22 dicembre 2026. Un numero dopo `#` può essere una issue di GitHub, GitLab o Azure
DevOps, una chiave Jira ha un'altra forma, e spesso è solo un numero: dipende dal contesto. I
riferimenti restano come sono scritti, e la finestra non li interpreta.

## Fuori dal codice

Due interventi non toccano il codice dell'app. `AGENTS.md` va allineato a `CLAUDE.md` con la sezione
sui subagenti, che descrive anche il routing di OpenCode. Gli script Python usati per le misure
dello studio vanno portati in `tools/`, così le misure si possono ripetere quando cambia il modello
o per confrontare il prima e il dopo della finestra.
