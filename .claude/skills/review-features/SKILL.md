---
name: review-features
description: Recensisce visivamente le feature di Spritzer nello stato `In review` della issue GitHub (label `feature`): per ognuna fa una domanda con cosa fare per provarla, l'utente risponde sì o no e cosa gli risulta in interfaccia; se la recensione non passa, l'issue torna da implementare. Usare quando l'utente chiede di recensire le feature implementate.
---

# review-features

Le feature sono issue GitHub (label `feature`); lo stato di review è `In review` (stato nativo
della issue): l'issue è aperta con il lavoro fatto, in attesa di recensione visiva (anche se è un
padre con figli aperti). Modello e funzioni in `scripts/features-gh.ps1`; serve `gh` autenticato
(se GitHub chiede uno scope per gli stati delle issue: `gh auth refresh -s project`). La skill
`implements-features` mette le feature in questo stato a implementazione fatta, dopo averle
mergiate in `develop` per provarle. Quando la review passa, la issue va mergiata su `main` da
sola, una issue alla volta.

## Procedura

1. Carica le funzioni: `. .\scripts\features-gh.ps1; $repo = Get-FeatureRepo` (serve `gh`
   autenticato; se manca, fermati e dillo all'utente).
2. Elenca le issue da recensire: `Show-FeatureTree $repo -InReview` (in ordine di numero). Se non
   ce ne sono, dillo all'utente e fermati.
3. Per ogni issue, in ordine, leggi il corpo (`gh issue view N --comments`): il **Come** del corpo
   e il riepilogo di `implements-features` (ultimo commento) dicono come provare la feature a
   mano. Se mancano passi concreti, ricavali dal codice e dai test.
4. Fai **una domanda per issue** con lo strumento delle domande (in Claude Code
   `AskUserQuestion`), non come testo in chat. Nel testo della domanda metti:
   - il numero e il titolo della feature;
   - **cosa fare per provarla** (passi concreti: comandi da eseguire, tasti da premere, cosa
     dovrebbe apparire in interfaccia);
   - la domanda «Ti risulta come previsto?».
   Opzioni: «Sì, va bene» e «No, non va». L'utente può rispondere sì o no **e** descrivere
   liberamente cosa gli risulta in interfaccia (risposta libera al posto delle opzioni).
5. Per ogni risposta:
   - **Sì** → mergia su `main` solo la issue recensita: `git checkout main`, `git merge --no-ff
     feature/<numero>-<nome> -m "Merge feature/<numero>-<nome> (Closes #N)"`, `git push origin
     main` (se la issue non ha un branch suo nato da `main`, cherry-pick del suo commit su `main`
     sciogliendo eventuali conflitti; compila e passa i test su `main` prima di pushare). Poi
     `Approve-FeatureReview $repo N "<eventuale nota>"`: mette lo stato `Done`, chiude l'issue e
     scrive un commento «Recensita dall'utente: ok».
   - **No**, o descrizione di un problema → `Reject-FeatureReview $repo N "<cosa non va, con le
     parole dell'utente>"`: rimette lo stato `Todo` (riapre l'issue, torna da fare) e scrive un
     commento «Recensione non passata: ...». L'issue torna in implementazione: la riprende la
     skill `implements-features` (il commento è la specifica di cosa correggere). Non va su
     `main`.
   - Se l'utente vuole saltare una feature, lascia lo stato `In review` e passa alla prossima.
   - Se la risposta è ambigua (descrizione senza un sì o un no chiaro), chiedi conferma prima di
     agire.
6. Alla fine riepiloga: recensite ok (`Done`, chiuse), non passate (tornate `Todo`, riaperte, con
   cosa ha detto l'utente), saltate (ancora `In review`). Se ce ne sono di non passate, ricorda
   all'utente che può rilanciare `implements-features` per correggerle.
7. Pulisci i worktree temporanei: `. .\scripts\cleanup-worktrees.ps1`. Rimuove i worktree di
   `..\spritzer-worktree\` puliti e già mergiati in `develop` o `main`, con il loro branch e la
   `CARGO_TARGET_DIR` dedicata (`C:\dev\target\<worktree>`, il grosso dello spazio); avvisa su
   quelli non mergiati, sporchi o bloccati, che lascia stare. Riporta l'esito all'utente
   (soprattutto i saltati).
