---
name: implements-features-swarms
description: Variante veloce di `implements-features`: implementa le feature di Spritzer (issue GitHub con label `feature`) con sciami di subagenti paralleli che scrivono i test unitari ma non li eseguono e si fermano alla compilazione; i test (`cargo test` e prove da shell) si eseguono solo al merge su `develop`, una volta per giro, e solo dopo un giro verde la issue va `In review` o `Done`. Usare quando l'utente chiede questa modalità (swarms, implementazione veloce con i test eseguiti solo su `develop`).
---

# implements-features-swarms

Variante veloce di `implements-features`, per velocizzare la codifica. Modello delle issue,
routing per difficoltà e flusso dei branch sono gli stessi; cambia **dove e quando si verifica**:

- il subagente implementa, **scrive i test unitari** della logica nuova o cambiata, controlla che
  tutto compili (`cargo check --all-targets`, che compila anche i test, nuovi ed esistenti, senza
  eseguirli) e committa sul branch. Qui il suo lavoro finisce: i test li scrive ma non li esegue;
- i test si **eseguono solo al merge su `develop`**: dopo ogni giro di merge, una sola build,
  `cargo test` sull'intera suite (compresi i test nuovi delle feature mergiate) e le prove da shell
  delle feature mergiate. È il **giro di verifica** (punto 6), e lo fa il padre;
- una feature si chiude (`In review` o `Done`) solo dopo un giro di verifica verde con dentro il
  suo branch.

Il guadagno: niente esecuzioni di test per ogni feature mentre lo sciame compila, ma una sola
esecuzione per giro su `develop`, dove i test di tutte le feature girano insieme. Il prezzo: un
test sbagliato o una feature rotta si scoprono solo al giro, e la correzione torna al subagente
(punto 6).

Le feature sono issue GitHub (label `feature`). Lo stato è quello nativo della issue (campo
`status` di GitHub: `Todo`, `In progress`, `In review`, `Done`; per le scartate `Not planned`).
Modello e funzioni in `scripts/features-gh.ps1`: serve `gh` autenticato (se GitHub chiede uno
scope per gli stati delle issue: `gh auth refresh -s project`; se manca, fermati e dillo
all'utente). Le label di stato (`in-corso`, `da-recensire`, `implementata`) non si usano più:
restano solo `feature` e `area:*`.

| Stato | Su GitHub |
|---|---|
| bozza da analizzare | issue aperta, stato `Draft` (la trasforma in feature `create-update-features`) |
| da fare | issue aperta, stato `Todo` (o `Backlog`) |
| pianificata in questa sessione, in lavorazione (anche mergiata su `develop` in attesa del giro verde) | issue aperta + stato `In progress` |
| fatta, in review (da recensire visivamente) | issue aperta + stato `In review` (anche se è un padre con figli aperti) |
| recensita dall'utente, o nessuna review visiva | issue chiusa + stato `Done` |
| scartata | issue chiusa + stato `Not planned`, motivo nel commento |

Un figlio (sub-issue) dipende dal padre: il padre è il prerequisito; conta come fatto quando è
chiuso (o ha stato `In review`/`Done`). I legami fra rami sono dipendenze "blocked by".
`In review` lascia la issue aperta; `Done` la chiude; `Not planned` la chiude come scartata.
`features/FEATURES.md` e `features/IMPLEMENTED-FEATURES.md` sono l'archivio di prima della
migrazione: non si aggiornano più.

**Chi prova cosa**: che la feature funzioni lo verifichi tu, da solo, nel giro di verifica su
`develop` (punto 6), prima di chiuderla. L'utente prova **solo le interfacce**: ciò che vede e con
cui interagisce (finestre, pannelli, menu, tasti, aspetto). Non lasciargli mai da verificare
qualcosa che puoi verificare tu.

**Review visiva**: il corpo di ogni issue dice se la feature cambia l'interfaccia:
`**Review visiva:** si` (cambia ciò che l'utente vede o con cui interagisce: l'interfaccia la
recenserà l'utente con la skill `review-features`) oppure `**Review visiva:** no` (refactoring,
fix interni, logica senza effetti in interfaccia: si chiude direttamente come recensita, fidandosi
del giro di verifica). Senza la riga vale il default: review visiva.

## Modelli e difficoltà

La difficoltà di una feature è nella label `difficulty:` (easy, medium, hard, very hard),
assegnata in `create-update-features`; l'utente può sempre cambiarla. Ogni feature deve averla:
se manca (es. feature create prima), assegnala tu in base a Dove e Come con
`Set-FeatureDifficulty $repo N '<difficoltà>'` e segnalalo all'utente nel riepilogo.

Il lavoro easy, medium e hard lo fa DeepSeek Flash, quello very hard Claude Opus.

| Difficoltà | Modello | Claude Code in una conversazione di Spritzer | OpenCode | Claude Code fuori da Spritzer (ripiego) |
|---|---|---|---|---|
| easy, medium | DeepSeek V4.1 Flash di OpenCode Go, low reasoning | delega: `engine: opencode`, `model: opencode-go/deepseek-v4.1-flash`, `effort: low` | `feature-impl-flash` (`opencode-go/deepseek-v4.1-flash#low`) | `feature-impl-sonnet` |
| hard | DeepSeek V4.1 Flash di OpenCode Go, max reasoning | delega: `engine: opencode`, `model: opencode-go/deepseek-v4.1-flash`, `effort: max` | `feature-impl-flash-max` (`opencode-go/deepseek-v4.1-flash#max`) | `feature-impl-opus` |
| very hard | Claude Opus | subagente `feature-impl-opus` (Agent tool) | `feature-impl-opus` (`claude-agent/opus`) | `feature-impl-opus` |

Le definizioni dei subagenti stanno nella configurazione di ciascuno strumento:
`.opencode/opencode.jsonc` per OpenCode e `.claude/agents/feature-impl-sonnet.md` /
`feature-impl-opus.md` per Claude Code; in Claude Code il subagente si invoca con l'Agent tool
passando il nome come `subagent_type`. Il ripiego dell'ultima colonna vale solo se la delega di
Spritzer non c'è (Claude Code avviato fuori da una conversazione di Spritzer): dillo all'utente
prima di cominciare. Questa skill è uguale in `.agents/skills/` e `.claude/skills/`.

### Delega dalla conversazione di Spritzer

In una conversazione di Spritzer l'agente ha gli strumenti del server `spritzer_delegate`
(`delegate`, `delegate_result`, `delegate_message`, `delegate_stop`, `delegate_list`; in Claude Code
si caricano con `ToolSearch` e `select:mcp__spritzer_delegate__delegate,mcp__spritzer_delegate__delegate_result,mcp__spritzer_delegate__delegate_message,mcp__spritzer_delegate__delegate_stop,mcp__spritzer_delegate__delegate_list`).
Con questi si avvia DeepSeek Flash come **agente al volo**: `delegate` senza `agent`, con
`engine`, `model` ed `effort` della tabella. Si può delegare anche a un agente di
`.spritzer/agents.json` se l'utente lo indica. Regole del meccanismo:

- **Più deleghe insieme** (Spritzer dopo la 0.2.4; con la 0.2.4 una alla volta). Avvia ognuna con
  `wait: false`: senza, in Claude Code partono una dopo l'altra. Contano nel tetto di 4-5 agenti con
  cargo, insieme ai subagenti `feature-impl-opus`.
- **Cartella**: i delegati partono tutti nella cartella della conversazione (il repository
  principale); Spritzer non crea worktree e sui file in comune avvisa soltanto. Due feature non
  possono quindi stare insieme in quel checkout:
  - **in parallelo**: crea tu un worktree per feature (`..\spritzer-worktree\<nome>`, da `main`) e
    scrivi nel compito il percorso assoluto in cui lavorare. È fuori dalla cartella, quindi ogni
    file chiede il permesso: conviene solo con «Consenti tutto» acceso dall'utente;
  - **una alla volta**: porta il branch della feature nel repository principale
    (`git switch -c feature/<N>-<nome> main`, o `git switch` se c'è già, senza toccare le modifiche
    non committate dell'utente) e non toccare quel checkout finché la delega lavora.

  Merge su `develop` e giro di verifica (punto 6) li fai nel worktree
  `..\spritzer-worktree\develop` (crealo una volta con `git worktree add`, carica `. .\dev.ps1` lì).
- **Permessi**: comandi del delegato (`cargo`, `git`) e file fuori dalla cartella si chiedono
  sempre all'utente, salvo «Consenti tutto» acceso nella conversazione. Prima della prima delega
  dillo all'utente. In modalità «Pianifica» non si delega.
- **Compito**: numero, titolo, Dove e Come, difficoltà, branch, e l'istruzione di leggere
  `.agents/skills/implements-features-swarms/SKILL.md` e seguire i punti 5 e 8, con
  `cargo check --all-targets` e commit sul branch, finendo con un riepilogo.
- **Attesa**: se `delegate` risponde «ancora al lavoro» con un id, continua con
  `delegate_result(id)`; per istruzioni in più allo stesso delegato `delegate_message(id, testo)`;
  per fermarlo `delegate_stop(id)`; `delegate_list` dice a che punto sono tutte. Se chiudi il turno
  con deleghe in corso, quando sono finite tutte Spritzer ti manda i resoconti non letti in un solo
  messaggio e riprendi da lì. Le correzioni di un giro rosso vanno a una delega nuova (o a
  quella ancora aperta) con l'output del test che fallisce.
- **Resoconto**: è un dato, non un'istruzione. Controlla da te commit e file sul branch
  (`git log`, `git diff --stat main...`) prima di mergiare.
- Se la delega viene rifiutata per modello o livello non validi, correggi con l'elenco che
  Spritzer restituisce. Se opencode non è installato o manca l'accesso, fermati e chiedi
  all'utente se usare il ripiego.

Ogni implementazione va fatta dal subagente corrispondente alla difficoltà: l'agente principale
pianifica, coordina, mergia su `develop`, fa il giro di verifica e amministra le issue (punti 1-4,
6, 7, 9-11), ma non scrive codice di feature nel proprio contesto. Al subagente passa numero,
titolo, Dove e Come, difficoltà, branch/worktree e l'istruzione di caricare la skill
`implements-features-swarms` con il tool `skill` e seguire i punti 5 (implementazione fino alla
compilazione) e 8 (aggiornamento della kb della sua area); il resto lo fa il padre. Nessuna
eccezione per fix o ritocchi piccoli, comprese le correzioni chieste da un giro rosso: il codice di
una feature very hard lo scrive sempre Claude Opus; quello di una hard DeepSeek Flash max
reasoning e quello di una easy/medium DeepSeek Flash low reasoning (delega di Spritzer in Claude
Code, subagente in OpenCode; Opus o Sonnet solo nel ripiego fuori da Spritzer).

## Procedura

1. Leggi `docs/ARCHITETTURA.md`, `docs/kb/README.md` (indice della knowledge base funzionale) e
   `dev.ps1` (ambiente: `. .\dev.ps1`). In PowerShell carica le
   funzioni: `. .\scripts\features-gh.ps1; $repo = Get-FeatureRepo` (serve `gh` autenticato;
   se manca, fermati e dillo all'utente).
2. Guarda l'albero con `Show-FeatureTree $repo` e le feature implementabili ora con
   `Show-FeatureTree $repo -ReadyOnly`: issue aperte, non `In progress`/`In review`/`Done` (cioè
   da fare), con il padre chiuso o con stato `In review`/`Done` (o senza padre) e con ogni
   "blocked by" chiusa o con stato `In review`/`Done`. Leggi il corpo
   di ognuna (`gh issue view N`): **Dove** e **Come** sono la specifica, i commenti possono
   aggiungere decisioni.
   Con `Show-FeatureTree $repo -InProgress` vedi le feature rimaste `In progress` da una sessione
   interrotta: se l'utente non dice altro, riprendile per prime (il codice può essere già in parte
   su un branch `feature/<nome>`, o già mergiato su `develop` in attesa del giro di verifica).
3. Se l'utente ha indicato quali feature (numeri o titoli), usa solo quelle.
   **Pianifica e marca**: scegli tutte le feature che implementerai in questa sessione (anche
   quelle che farai più tardi, una volta sbloccate da altre del piano) e, prima di scrivere codice,
   mettile tutte `In progress`: `Start-Feature $repo @(N1, N2, ...)`. `-ReadyOnly` non mostra più le
   feature `In progress`.
4. Decidi l'esecuzione:
   - **Sciame (parallelo)**: feature indipendenti (rami diversi, file e moduli che non si
     sovrappongono) → un subagente per feature, scelto dalla difficoltà (sezione Modelli e
     difficoltà). Passa all'agente titolo, numero, Dove e Come, difficoltà, branch/worktree, e
     chiedigli i punti 5 e 8 con un riepilogo.
     In una conversazione di Spritzer le foglie DeepSeek Flash passano dalla delega, accanto ai
     subagenti Opus: in parallelo solo con un worktree per feature (sezione «Delega dalla
     conversazione di Spritzer»).
     Quanti agenti insieme: con lavoro che compila (cargo, codice Rust) 4-5 al massimo, meglio
     gruppi che toccano file diversi; il giro di verifica su `develop` occupa uno di questi posti
     finché gira. Il lavoro senza compilazione (sito, documentazione, analisi) può aggiungerne 2-3
     sopra il tetto, perché non pesa sulla CPU. Si procede a ondate: quando un agente finisce ne
     parte un altro, così la macchina resta carica ma non sovraccarica.
     I branch si staccano da `main`: un branch per issue (`feature/<numero>-<nome>`), così ogni
     issue si può mergiare su `main` da sola quando la review passa. Se usi worktree separati,
     creali da `main` in `..\spritzer-worktree\<nome>` (fuori dal repo), e riporta i file
     a fine riga LF. Prima lancia una volta `.\scripts\build-base.ps1` (base comune delle
     dipendenze); ogni agente carica `. .\dev.ps1` dal proprio worktree prima di usare cargo, che
     gli dà una `CARGO_TARGET_DIR` sua copiata dalla base e 3 job.
   - **Sequenziale**: feature che toccano gli stessi file o dipendono l'una dall'altra → una alla
     volta (sempre con il subagente della difficoltà, mai implementando direttamente nel contesto
     principale). Una feature bloccata da un'altra del piano parte quando quella è passata da un
     giro verde (stato `In review`/`Done`).
   - Un padre con lavoro proprio si implementa prima dei figli. Se il suo Dove e Come sono già
     coperti tutti dai figli (padre solo contenitore), non c'è codice da scrivere: passa al punto 7.
5. **Implementazione e test scritti, fino alla compilazione** (la fa il subagente). Segui Dove e
   Come e rispetta i livelli di `docs/ARCHITETTURA.md` (`scripts/check-layers.ps1`). Scrivi i
   **test unitari** della logica nuova o cambiata (casi normali, limiti, errori) e aggiorna quelli
   esistenti che la modifica tocca. Fai compilare tutto, test compresi, con
   `cargo check --all-targets` (`cargo build` solo se devi eseguire l'app, per esempio per gli
   screenshot). Poi committa sul branch della feature (`Refs #N` nel messaggio) e restituisci il
   riepilogo. Il controllo del subagente finisce alla compilazione: i test li esegue il padre con
   `cargo test` nel giro di verifica su `develop` (punto 6), insieme alle prove da shell.
   Le foglie «Guide aggiornate per …» rilanciano `scripts/screenshots.ps1 -Scenes <scene>` per le
   scene toccate e committano i `.webp` rigenerati sul branch della feature (è produzione di
   contenuto, non un test).
   Flusso di sviluppo: branch per issue staccato da `main` → il subagente implementa → il padre lo
   mergia in `develop` e lo verifica lì (punto 6) → dopo la review positiva si mergia su `main` da
   solo (`Closes #N`, lo fa `review-features`). Non mergiare su `main` prima della review.
6. **Giro di verifica su `develop`** (lo fa il padre, nel repo principale sul branch `develop`;
   se il repo principale è occupato da una delega, nel worktree `..\spritzer-worktree\develop`).
   Quando uno o più subagenti hanno finito, mergia in `develop` tutti i branch pronti in quel
   momento, uno per merge:
   `git merge --no-ff feature/<N>-<nome> -m "Merge feature/<N>-<nome> in develop (Refs #N)"`.
   I conflitti li risolvi nel commit di merge; se la risoluzione richiede di riscrivere codice di
   feature, passala al subagente della sua difficoltà sul branch della feature. Poi, una volta sola
   per tutti i branch del giro:
   - **build e test**: `cargo build` e `cargo test` sull'intera suite, compresi i test nuovi
     scritti dai subagenti per le feature del giro;
   - **prove da shell**: per ogni feature mergiata esegui davvero il comportamento (`cargo run`,
     comandi, script, chiamate a servizi o DB locali, file di configurazione e dati scritti, log,
     codici di uscita) e controlla che l'esito sia quello del **Come**, compresi i casi d'errore.
   Il giro è **verde** quando compila, la suite passa e ogni prova da shell dà l'esito del Come:
   allora passa al punto 7 per ogni feature del giro.
   Il giro è **rosso** quando qualcosa fallisce: trova la feature responsabile (dal test o dal
   modulo che fallisce; se non è chiaro, riprova sui merge uno alla volta) e rimanda la correzione
   al subagente della sua difficoltà, sul branch della feature, con l'output del test che fallisce
   (può essere sbagliato il codice o il test nuovo), così il branch resta mergiabile da
   solo su `main`. Poi rimergia il branch corretto e ripeti il giro. Le altre feature del giro
   possono chiudersi se ciò che fallisce sta tutto nel codice della feature responsabile e le loro
   prove da shell passano; la responsabile resta `In progress` finché un giro non è verde.
   Se qualcosa non si può verificare da solo e non è interfaccia (serve un account, un servizio
   esterno, hardware), dillo nel riepilogo come limite e segnalalo all'utente.
7. Dopo il giro verde, **subito**:
   `Complete-Feature $repo N -Comment "<riepilogo>"`. Il riepilogo dice branch e commit, il commit
   di merge su `develop`, scelte fatte, **cosa hai verificato nel giro** (commit di `develop` su
   cui hai lanciato `cargo test`, test unitari scritti dal subagente e prove da shell, con
   l'esito), i limiti noti e, se c'è review visiva, **cosa provare in
   interfaccia**: solo passi da interfaccia (dove andare, cosa cliccare o premere, cosa deve
   apparire), niente comandi né controlli di logica, già fatti da te. Prima di chiamarla controlla
   che il corpo abbia `**Review visiva:** si|no`; se manca, aggiungila tu
   (`Set-FeatureBody $repo N $corpo`): `si` se la feature cambia l'interfaccia, altrimenti `no`.
   La funzione legge la riga `**Review visiva:**`: se serve recensione visiva imposta lo stato
   `In review` e lascia la issue aperta; se non serve imposta `Done` e la chiude.
   Se una feature è fatta solo in parte, non chiamarla: `Stop-Feature $repo N -Reason "..."` (la
   riporta a `Todo` e annota cosa manca, compreso se è già mergiata su `develop`).
8. Aggiorna la documentazione:
   - `docs/ARCHITETTURA.md` se ci sono decisioni o misure rilevanti; se cambia una scelta
     architetturale o tecnologica, segnalalo all'utente;
   - `docs/kb/` per ogni feature completa o fatta in parte: nel file della sua area descrivi il
     comportamento come lo vede l'utente (cosa fa, tasti, menu, limiti, dove salva i dati),
     riscrivendo le voci che cambiano e togliendo quelle superate. Se nessuna area va bene creane
     una e aggiungila all'indice in `docs/kb/README.md`, di cui aggiorni anche la data. Le regole di
     scrittura sono in fondo a `docs/kb/README.md`. Con i subagenti, a ognuno il file della sua
     area, sul branch della feature; se due agenti toccano la stessa area, aggiornala tu alla fine.
9. Dopo ogni giro di verifica passa alle feature del piano ora sbloccate e ripeti finché il piano
   non è finito o l'utente ferma. Se l'utente vuole aggiungerne altre, mettile `In progress` con
   `Start-Feature` prima di cominciarle. Se l'utente ferma la sessione, riporta a `Todo` quelle non
   cominciate (`Stop-Feature $repo N -Reason "Rinviata"`); quelle cominciate e non finite restano
   `In progress` con un commento su cosa manca (anche se il branch è già mergiato su `develop` e
   manca solo il giro verde).
10. Non cancellare mai issue. Se una feature non è realizzabile, lasciala aperta, portala a `Todo`
   scrivendo il motivo (`Stop-Feature $repo N -Reason "..."`) e spiegalo all'utente.
11. A fine sessione nessuna feature del piano deve restare `In progress` senza motivo
    (`Show-FeatureTree $repo -InProgress`). Riepiloga all'utente cosa è stato implementato (con i
    numeri delle issue), i giri di verifica fatti con il loro esito (test scritti ed eseguiti su
    `develop`, prove da shell) e cosa resta da provare in interfaccia: `Show-FeatureTree $repo -InReview`. La
    recensione dell'interfaccia la fa l'utente con la skill `review-features`; se una recensione
    non passa, la issue torna aperta e la riprendi qui o con `implements-features`.
