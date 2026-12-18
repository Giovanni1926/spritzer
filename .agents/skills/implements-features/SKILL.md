---
name: implements-features
description: Implementa le feature di Spritzer non ancora fatte, tenute come issue GitHub con label `feature` (albero di sub-issue e dipendenze "blocked by"), in parallelo se indipendenti, altrimenti una alla volta; a implementazione compilata e testata chiude la issue, con `da-recensire` se serve una recensione visiva (la farà la skill `review-features`). Usare quando l'utente chiede di implementare le feature pianificate.
---

# implements-features

Le feature sono issue GitHub (label `feature`). Modello e funzioni in `scripts/features-gh.ps1`:

| Stato | Su GitHub |
|---|---|
| da fare | issue aperta |
| lavoro proprio fatto, sotto-feature aperte | aperta + label `implementata` |
| fatta, in review (da recensire visivamente) | chiusa (completed) + `da-recensire`; padre con figli aperti: `implementata` + `da-recensire` |
| recensita dall'utente | chiusa senza `da-recensire` (la toglie la skill `review-features`) |
| scartata | chiusa (not planned), motivo nel commento |

Un figlio (sub-issue) dipende dal padre: il padre è il prerequisito. I legami fra rami sono
dipendenze "blocked by". `features/FEATURES.md` e `features/IMPLEMENTED-FEATURES.md` sono
l'archivio di prima della migrazione: non si aggiornano più.

**Review visiva**: il corpo di ogni issue dice se la feature ha modi visivi di essere provata:
`**Review visiva:** si` (cambia ciò che l'utente vede: la recenserà visivamente l'utente con la
skill `review-features`) oppure `**Review visiva:** no` (refactoring o fix interni, nessun modo visivo di
provarli: si chiude direttamente come recensita, fidandosi dei test automatici unitari **e**
orchestration). Senza la riga vale il default: review visiva.

## Modelli

Per ogni task e subagente usa `deepseek v4.1 flash 1214`; se c'è del reasoning da fare
(analisi, decisioni di design, diagnosi) usa `deepseek pro`. L'implementazione del codice
però va sempre fatta con `deepseek v4.1 flash 1214`, anche se il ragionamento è stato fatto
con il pro.

## Procedura

1. Leggi `docs/ARCHITETTURA.md`, `docs/kb/README.md` (indice della knowledge base funzionale) e
   `dev.ps1` (ambiente: `. .\dev.ps1`). In PowerShell carica le
   funzioni: `. .\scripts\features-gh.ps1; $repo = Get-FeatureRepo` (serve `gh` autenticato; se
   manca, fermati e dillo all'utente).
2. Guarda l'albero con `Show-FeatureTree $repo` e le feature implementabili ora con
   `Show-FeatureTree $repo -ReadyOnly`: issue aperte, senza `implementata`, con il padre chiuso o
   `implementata` (o senza padre) e con ogni "blocked by" chiusa o `implementata`. Leggi il corpo
   di ognuna (`gh issue view N`): **Dove** e **Come** sono la specifica, i commenti possono
   aggiungere decisioni.
3. Se l'utente ha indicato quali feature (numeri o titoli), usa solo quelle.
4. Decidi l'esecuzione:
   - **Parallelo**: feature indipendenti (rami diversi, file e moduli che non si sovrappongono) →
     un subagente per feature (modelli come da sezione Modelli). Passa all'agente titolo,
     numero, Dove e Come.
     Se usi worktree separati, creali dal branch corrente con le modifiche già presenti (non da
     `main`: verifica la base con `git merge-base`), in `..\spritzer-worktree\<nome>` (fuori dal
     repo), con un `CARGO_TARGET_DIR` diverso per ognuno, e riporta i file a fine riga LF.
   - **Sequenziale**: feature che toccano gli stessi file o dipendono l'una dall'altra → una alla
     volta.
   - Un padre con lavoro proprio si implementa prima dei figli. Se il suo Dove e Come sono già
     coperti tutti dai figli (padre solo contenitore), non c'è codice da scrivere: passa al punto 6.
5. Ogni implementazione deve: seguire Dove e Come, rispettare i livelli di `docs/ARCHITETTURA.md`
   (`scripts/check-layers.ps1`), compilare (`cargo build`) e passare i test pertinenti. Un branch
   per feature o gruppo di feature (`feature/<nome>`); nel messaggio di merge o nella PR scrivi
   `Closes #N` per ogni feature completa.
6. A implementazione compilata, **subito**:
   `Complete-Feature $repo N -Comment "<riepilogo>"`. Il riepilogo dice branch e commit, scelte
   fatte, come provare la feature a mano e i limiti noti. Prima di chiamarla:
   - controlla che il corpo abbia `**Review visiva:** si|no`; se manca, aggiungila tu
     (`Set-FeatureBody $repo N $corpo`): `no` solo se la feature non ha alcun modo visivo di essere
     provata e i test automatici (unitari e orchestration) la coprono; altrimenti `si`;
   - una feature `no` si chiude direttamente solo se i test automatici pertinenti passano davvero:
     se non li hai, scrivili o passa a `si`.
   La funzione legge la riga `**Review visiva:**` e mette la feature in review (`da-recensire`)
   oppure la chiude come recensita; se ha sotto-feature aperte, le mette `implementata` e la lascia
   aperta; chiude i padri `implementata` rimasti senza figli aperti.
   Se una feature è fatta solo in parte, non chiamarla: aggiungi un commento con cosa manca
   (`Add-FeatureComment $repo N "..."`).
7. Aggiorna la documentazione:
   - `docs/ARCHITETTURA.md` se ci sono decisioni o misure rilevanti; se cambia una scelta
     architetturale o tecnologica, segnalalo all'utente;
   - `docs/kb/` per ogni feature completa o fatta in parte: nel file della sua area descrivi il
     comportamento come lo vede l'utente (cosa fa, tasti, menu, limiti, dove salva i dati),
     riscrivendo le voci che cambiano e togliendo quelle superate. Se nessuna area va bene creane
     una e aggiungila all'indice in `docs/kb/README.md`, di cui aggiorni anche la data. Le regole di
     scrittura sono in fondo a `docs/kb/README.md`. Con i subagenti, a ognuno il file della sua
     area; se due agenti toccano la stessa area, aggiornala tu alla fine.
8. Dopo ogni feature (o batch parallelo) ricalcola le feature sbloccate (`-ReadyOnly`) e ripeti
   finché non ce ne sono più o l'utente ferma.
9. Non cancellare mai issue. Se una feature non è realizzabile, lasciala aperta, scrivi il motivo
   in un commento e spiegalo all'utente.
10. Riepiloga all'utente cosa è stato implementato (con i numeri delle issue) e cosa va recensito
    visivamente: `gh issue list --label da-recensire --state all`. La recensione la fa l'utente con
    la skill `review-features`; se una recensione non passa, la issue torna aperta e la riprendi qui.
