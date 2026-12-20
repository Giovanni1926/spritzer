---
name: create-update-features
description: Discute una nuova feature (o la modifica di una esistente) di Spritzer con l'utente, facendo molte domande e cercando riferimenti su internet e nei doc, finché l'utente dice di terminare; analizza anche le issue in stato `Draft` per trasformarle in feature; poi scrive la feature come albero di issue GitHub (label `feature`, sub-issue, dipendenze "blocked by") con stato `Todo`. Usare quando l'utente vuole creare, definire, raffinare o aggiornare una feature o analizzare e convertire issue in stato Draft.
---

# create-update-features

Le feature sono issue GitHub con label `feature`; modello e funzioni in `scripts/features-gh.ps1`
(stato nativo della issue: `Draft`, `Todo`, `In progress`, `In review`, `Done`, descritto nella
skill `implements-features`; serve `gh` autenticato). Le issue in stato `Draft` sono bozze da
analizzare: questa skill le legge, ne discute con l'utente e le trasforma in feature (vedi la
sezione «Issue in stato Draft»). Le label di stato (`in-corso`, `da-recensire`, `implementata`)
non si usano; `Todo` è l'issue aperta da fare.
`features/FEATURES.md` e `features/IMPLEMENTED-FEATURES.md` sono l'archivio di prima della
migrazione: si leggono, non si scrivono più.

## Modello

Questa skill va eseguita con **Claude Opus**: in OpenCode usa l'agente `feature-design` o il
comando `/crea-feature` (una skill da sola non cambia il modello della sessione). Se la carichi in
una sessione con un altro modello, segnalalo all'utente.

## Issue in stato Draft

Le issue in stato nativo `Draft` sono bozze/idee da analizzare, non ancora feature (di solito
senza label `feature` e senza Dove/Come). All'inizio elencale:

```powershell
. .\scripts\features-gh.ps1; $repo = Get-FeatureRepo
Show-DraftIssues $repo
```

- Se l'utente ha indicato una o più issue in Draft (numero, titolo o «le draft»), parti da quelle;
  altrimenti, se ce ne sono, mostragliele e chiedi con lo strumento delle domande quali analizzare
  (tutte o alcune) e se convertirle in feature.
- Per ogni issue in Draft leggila (`gh issue view N --comments`), guarda kb, codice e feature
  esistenti (`Show-FeatureTree $repo`, `gh issue view`) e fai con l'utente la Fase 1 (Discussione)
  come per una feature nuova: chiarisci comportamento, casi limite, area, difficoltà, se è una
  feature unica o un albero con figli, dipendenze da altre feature.
- Se l'analisi dice che non è una feature (duplicata da una esistente, già coperta, fuori scopo),
  spiegalo all'utente e, se conferma, chiudila come scartata con un commento che rimanda alla
  feature esistente o al motivo: `Close-Feature $repo N -Discard 'motivo'`. Non cancellarla.
- Se è una feature, la issue in Draft diventa la feature stessa (stesso numero e storico): in
  Fase 2 aggiornala con `Convert-DraftToFeature` invece di creare una issue nuova per la radice;
  le sub-issue figlie si creano con `New-FeatureIssue` e `Add-SubIssue` come al solito.

## Fase 1 — Discussione (non scrivere ancora nulla)

1. Leggi `CLAUDE.md`/`AGENTS.md` e `docs/ARCHITETTURA.md`. Leggi `docs/kb/README.md` e i file
   della kb delle aree che la feature tocca: dicono cosa fa già l'app, così non chiedi
   all'utente cose già decise, non proponi ciò che esiste e vedi con cosa la feature interagisce
   (tasti già presi, impostazioni, file di dati). Se la kb non concorda col codice, vale il codice:
   dillo all'utente. Guarda le feature esistenti:
   `. .\scripts\features-gh.ps1; $repo = Get-FeatureRepo; Show-FeatureTree $repo`, le issue in
   stato Draft (`Show-DraftIssues $repo`), e `gh issue view N` per il dettaglio. Se `gh` manca o
   non è autenticato, dillo all'utente.
2. Se serve, cerca riferimenti su internet (come lo fanno altri terminali e tool, standard, API,
   crate) e nel codice e nei doc; riassumi all'utente cosa hai trovato.
3. Fai **molte domande** all'utente (comportamento, casi limite, scorciatoie, UX, piattaforme,
   configurazione, dipendenze da altre feature, cosa è fuori scopo) con lo strumento delle
   domande, se l'agente ne ha uno (in Claude Code `AskUserQuestion`), non come testo in chat.
   Poche domande alla volta, mirate, con opzioni e il tuo consiglio di default come prima opzione
   («(Recommended)»). La **difficoltà** (easy, medium, hard, very hard) la assegni tu a ogni
   feature/issue in base alla complessità: non serve chiederla, ma nel riepilogo finale di' che
   l'utente può sempre chiederti di cambiarla.
4. **L'ultima domanda di ogni giro è sempre «Mi fermo e scrivo la feature?»**, con le opzioni
   «No, continua con le domande» e «Sì, basta: scrivi la feature». Se l'utente sceglie di fermarsi
   passa alla Fase 2; le domande senza risposta prendono il tuo consiglio di default (dichiaralo
   nel riepilogo finale).
5. Continua finché l'utente **non dice esplicitamente di terminare** (con quella domanda o a
   parole: "basta", "termina", "crea la feature"). Non fermarti di tua iniziativa.

## Fase 2 — Scrittura come issue GitHub

**Albero per dipendenze**: la feature è un albero; un figlio dipende dal padre (il padre è il
prerequisito), le foglie sono le unità implementabili. Ogni voce è una issue; un figlio è una
**sub-issue** del padre. Feature indipendenti stanno su rami separati (così si fanno in
parallelo). Se una voce dipende da una di un altro ramo, aggiungi la dipendenza **"blocked by"**.

Ogni issue ha:
- **titolo**: la feature, breve;
- **label**: `feature`, `area:<sezione>` (es. `area:sql`, `area:terminali`; per un'area nuova
  crea la label con `Initialize-FeatureLabels $repo @('area:<nome>')`) e la difficoltà
  (obbligatoria): `difficulty:easy`, `difficulty:medium`, `difficulty:hard` o
  `difficulty:very-hard` (very hard);
- **corpo** stringato e chiaro:

```markdown
**Dove:** file, moduli e livelli (Entity-Boundary-Control) da toccare

**Come:** approccio in 1-3 frasi, comportamento atteso e casi limite chiave

**Review visiva:** si|no  (si = la feature cambia ciò che l'utente vede e va recensita
visivamente; no = nessun modo visivo di provarla, la si chiude direttamente fidandosi dei test
automatici unitari e orchestration)
```

Comandi (PowerShell, dopo `. .\scripts\features-gh.ps1; $repo = Get-FeatureRepo`):

```powershell
Show-DraftIssues $repo                                     # elenco delle issue in stato Draft
Convert-DraftToFeature $repo 45 $body 'medium' @('area:sql')  # bozza Draft -> feature (stessa issue, stato Todo)
$p = New-FeatureIssue $repo 'Titolo del padre' $body @('feature', 'area:sql', 'difficulty:medium')   # -> {number, id}; nasce con stato Todo
$c = New-FeatureIssue $repo 'Titolo del figlio' $body2 @('feature', 'area:sql')
Add-SubIssue $repo $p.number $c.id                         # figlio sotto il padre
Add-BlockedBy $repo $c.number (Get-FeatureId $repo 123)    # dipende da #123 di un altro ramo
Set-FeatureBody $repo 123 $nuovoCorpo                      # aggiornare una feature esistente
Set-FeatureDifficulty $repo 123 'hard'                     # imposta/cambia difficolta: easy, medium, hard, very hard
Close-Feature $repo 123 -Discard 'motivo'                  # scartarla (mai cancellare)
```

Sub-issue e dipendenze vogliono l'**id** della issue (`.id`, o `Get-FeatureId`), non il numero.

Regole:
- Issue in stato `Draft`: non creare una feature nuova per la radice, trasforma la draft con
  `Convert-DraftToFeature` (stessa issue, stato `Todo`); le figlie restano `New-FeatureIssue` +
  `Add-SubIssue`. Se una draft non è una feature, chiudila come scartata con
  `Close-Feature -Discard` e il motivo.
- Ogni feature ha **sempre** una difficoltà (`difficulty:*`), assegnata da te in base a Dove e
  Come; l'utente può chiederti di cambiarla in qualsiasi momento (anche con
  `Set-FeatureDifficulty`). Guida l'implementazione: easy/medium → DeepSeek Flash low reasoning in
  OpenCode, Sonnet in Claude Code; hard → DeepSeek Flash max reasoning in OpenCode, Claude Opus in
  Claude Code; very hard → Claude Opus in entrambi. Nel riepilogo finale e nell'albero scritto
  indica la difficoltà di ogni issue e ricorda all'utente che può cambiarla.
- Se la feature esiste già (cercala con `gh issue list --label feature --state all --search "parole in:title"`),
  aggiornala invece di duplicarla: corpo, difficoltà, nuove sub-issue, un commento con cosa cambia.
- Mai cancellare issue: una feature abbandonata si chiude come scartata, col motivo.
- Rispetta le regole di dipendenza tra livelli di `docs/ARCHITETTURA.md`.
- Le foglie devono essere abbastanza piccole da essere implementate da un singolo agente.
- `**Review visiva:** no` solo per le feature che non hanno alcun modo visivo di essere provate
  (refactoring e fix interni): l'utente si fida dei test automatici. Tutto il resto è `si`.
- Quando la feature cambia un comportamento descritto in `docs/kb/`, il **Come** dice cosa cambia
  rispetto a oggi. La kb non si scrive qui: la aggiorna `implements-features` a implementazione
  fatta.
- Se la feature introduce o cambia una scelta architetturale o tecnologica (struttura del
  progetto, livelli, dipendenze, contratto di piattaforma, build, ecc.), **segnalalo
  esplicitamente all'utente** e aggiorna `docs/ARCHITETTURA.md` (scelte architetturali e
  tecnologiche, piano, stato o storico decisioni).
- Gli studi e gli approfondimenti vanno in `docs/studi/`.
- **Guide**: se la feature cambia ciò che l'utente vede o fa (nuova funzione, pannello,
  impostazione, scorciatoia, integrazione, primo avvio), aggiungi nello stesso ramo una foglia
  «Guide aggiornate per <titolo>», bloccata dalle foglie che cambiano il comportamento e da
  «Guide per funzione sul sito» (area Onboarding).
  - Dove: le pagine di `site/it/guide/` e `site/en/guide/` interessate (o una nuova, aggiunta
    all'indice), la home del sito, e `README.md`/`README.it.md` se cambia l'elenco delle funzioni
    principali.
  - Come: quali passi e screenshot cambiano; per HTML e CSS valgono le regole del ramo «Sito
    GitHub Pages» (skill `modern-web-guidance`).
  - Screenshot: la foglia rilancia `scripts/screenshots.ps1 -Scenes <scene>` per le scene toccate
    e committa i `.webp` in `site/assets/shots/`.
  - Le feature interne (refactoring, prestazioni, correzioni invisibili) non la richiedono.
- A fine lavoro mostra all'utente l'albero scritto (`Show-FeatureTree $repo`) con i link alle issue.
