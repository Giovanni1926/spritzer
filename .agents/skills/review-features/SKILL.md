---
name: review-features
description: Recensisce visivamente le feature di Spritzer nello stato `In review` della issue GitHub (label `feature`): per ognuna fa una domanda con cosa provare in interfaccia (il funzionamento l'ha già verificato `implements-features`), l'utente risponde sì o no e cosa gli risulta in interfaccia; se la recensione non passa, l'issue torna da implementare. Usare quando l'utente chiede di recensire le feature implementate.
---

# review-features

Le feature sono issue GitHub (label `feature`); lo stato di review è `In review` (stato nativo
della issue): l'issue è aperta con il lavoro fatto, in attesa di recensione visiva (anche se è un
padre con figli aperti). Modello e funzioni in `scripts/features-gh.ps1`; serve `gh` autenticato
(se GitHub chiede uno scope per gli stati delle issue: `gh auth refresh -s project`). La skill
`implements-features` mette le feature in questo stato a implementazione fatta, dopo averle
mergiate in `develop` per provarle. Quando la review passa, la issue va mergiata su `main` da
sola, una issue alla volta.

L'utente prova **solo le interfacce**: ciò che vede e con cui interagisce (finestre, pannelli,
menu, tasti, aspetto). Che la feature funzioni l'ha già verificato `implements-features` (test
unitari e prove da shell): non chiedere all'utente di eseguire comandi, leggere log o file,
controllare dati o logica.

**Cosa serve per la review:** prima di fare qualsiasi domanda, guarda cosa cambia la issue
recensita (i file toccati dal suo commit o dal branch, o il riepilogo di `implements-features`).

- Se la review comprende **codice nuovo** (o modifiche all'app: `src/`, script, build, ecc.):
  **tassativo** che l'app aggiornata (build di `develop`) sia già avviata e in esecuzione, così
  l'utente può provare subito le interfacce. Compila `develop` (`cargo build`) e lancia
  l'eseguibile (`spritzer.exe`), poi verifica che la finestra sia aperta: senza app avviata non
  fare domande di review.
- Se la review comprende **solo documentazione** (nessun codice nuovo: `docs/`, `site/`,
  `README*`, guide, skill; per esempio uno studio o dei mockup): **non** compilare e **non** far
  partire l'app. Fai comunque la domanda con cosa guardare (per esempio una pagina nel browser) e,
  dopo il feedback positivo dell'utente, metti direttamente la issue `Done` (`Approve-FeatureReview`),
  mergiando su `main` la documentazione senza build né test.

## Procedura

1. Carica le funzioni: `. .\scripts\features-gh.ps1; $repo = Get-FeatureRepo` (serve `gh`
   autenticato; se manca, fermati e dillo all'utente).
2. Elenca le issue da recensire: `Show-FeatureTree $repo -InReview` (in ordine di numero). Se non
   ce ne sono, dillo all'utente e fermati.
3. Per ogni issue, in ordine, leggi il corpo (`gh issue view N --comments`): il **Come** del corpo
   e il riepilogo di `implements-features` (ultimo commento, sezione «cosa provare in
   interfaccia») dicono cosa provare. Tieni solo i passi da interfaccia; se mancano, ricavali dal
   codice. Se il riepilogo non dice che il funzionamento è stato verificato (test e prove da
   shell), verificalo tu prima di chiedere all'utente.
4. **Avvia l'app** aggiornata da `develop` solo se la review comprende codice nuovo (tassativo,
   vedi sopra): compila e lancia l'eseguibile, verifica che la finestra sia aperta. Non
   proseguire finché l'app non è in esecuzione. Se la review comprende solo documentazione, salta
   questo passo.
5. Fai **una domanda per issue** con lo strumento delle domande (in Claude Code
   `AskUserQuestion`), non come testo in chat. Nel testo della domanda metti:
   - il numero e il titolo della feature;
   - **cosa provare in interfaccia** (passi concreti: dove andare, cosa cliccare o premere, cosa
     dovrebbe apparire; niente comandi da shell);
   - la domanda «Ti risulta come previsto?».
   Opzioni: «Sì, va bene» e «No, non va». L'utente può rispondere sì o no **e** descrivere
   liberamente cosa gli risulta in interfaccia (risposta libera al posto delle opzioni).
6. Per ogni risposta:
   - **Sì** → mergia su `main` solo la issue recensita: `git checkout main`, `git merge --no-ff
     feature/<numero>-<nome> -m "Merge feature/<numero>-<nome> (Closes #N)"`, `git push origin
     main` (se la issue non ha un branch suo nato da `main`, cherry-pick del suo commit su `main`
     sciogliendo eventuali conflitti; compila e passa i test su `main` prima di pushare, tranne
     per le review di sola documentazione, che non hanno bisogno di build né test). Poi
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
7. Alla fine riepiloga: recensite ok (`Done`, chiuse), non passate (tornate `Todo`, riaperte, con
   cosa ha detto l'utente), saltate (ancora `In review`). Se ce ne sono di non passate, ricorda
   all'utente che può rilanciare `implements-features` per correggerle.
8. Pulisci i worktree temporanei: `. .\scripts\cleanup-worktrees.ps1`. Rimuove i worktree di
   `..\spritzer-worktree\` puliti e già mergiati in `develop` o `main`, con il loro branch e la
   `CARGO_TARGET_DIR` dedicata (`C:\dev\target\<worktree>`, il grosso dello spazio); avvisa su
   quelli non mergiati, sporchi o bloccati, che lascia stare. Riporta l'esito all'utente
   (soprattutto i saltati).
