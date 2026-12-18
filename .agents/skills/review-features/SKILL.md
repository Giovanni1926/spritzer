---
name: review-features
description: Recensisce visivamente le feature di Spritzer in stato `da-recensire` (issue GitHub label `feature`): per ognuna fa una domanda con cosa fare per provarla, l'utente risponde sì o no e cosa gli risulta in interfaccia; se la recensione non passa, l'issue torna da implementare. Usare quando l'utente chiede di recensire le feature implementate.
---

# review-features

Le feature sono issue GitHub (label `feature`); lo stato di review è la label `da-recensire`
(issue chiusa = fatta, da recensire; aperta + `implementata` = lavoro proprio del padre fatto,
figli aperti, da recensire). Modello e funzioni in `scripts/features-gh.ps1`; la skill
`implements-features` mette le feature in questo stato a implementazione fatta.

## Procedura

1. Carica le funzioni: `. .\scripts\features-gh.ps1; $repo = Get-FeatureRepo` (serve `gh`
   autenticato; se manca, fermati e dillo all'utente).
2. Elenca le issue da recensire: `gh issue list --label da-recensire --state all` (in ordine di
   numero). Se non ce ne sono, dillo all'utente e fermati.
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
   - **Sì** → `Approve-FeatureReview $repo N "<eventuale nota>"`: toglie `da-recensire` e scrive
     un commento «Recensita dall'utente: ok». L'issue resta chiusa (o `implementata` se è un padre
     con figli aperti).
   - **No**, o descrizione di un problema → `Reject-FeatureReview $repo N "<cosa non va, con le
     parole dell'utente>"`: riapre l'issue, toglie `da-recensire` e `implementata` (torna da fare)
     e scrive un commento «Recensione non passata: ...». L'issue torna in implementazione: la
     riprende la skill `implements-features` (il commento è la specifica di cosa correggere).
   - Se l'utente vuole saltare una feature, lascia la label e passa alla prossima.
   - Se la risposta è ambigua (descrizione senza un sì o un no chiaro), chiedi conferma prima di
     agire.
6. Alla fine riepiloga: recensite ok (label tolta), non passate (rianimata, con cosa ha detto
   l'utente), saltate. Se ce ne sono di non passate, ricorda all'utente che può rilanciare
   `implements-features` per correggerle.
7. Pulisci i worktree temporanei: `. .\scripts\cleanup-worktrees.ps1`. Rimuove i worktree di
   `..\spritzer-worktree\` puliti e già mergiati in `develop` o `main`, con il loro branch e la
   `CARGO_TARGET_DIR` dedicata (`C:\dev\target\<worktree>`, il grosso dello spazio); avvisa su
   quelli non mergiati, sporchi o bloccati, che lascia stare. Riporta l'esito all'utente
   (soprattutto i saltati).
