---
name: release-latest
description: Porta una nuova versione di Spritzer da main alla release GitHub pubblicata come Latest: bump della versione, commit e tag vX.Y.Z, attesa della pipeline di rilascio e pubblicazione della bozza. Usare quando l'utente chiede di battezzare o taggare una nuova versione, fare una release, pubblicare la nuova latest o "rilascia la vX.Y.Z" (anche dopo un giro di feature o guide).
---

# release-latest

Porta una versione da `main` a una release pubblicata e marcata come **Latest**. La pipeline
`.github/workflows/release.yml` parte dal push del tag `vX.Y.Z`, compila e crea una release in
**bozza**; il passo finale (pubblicazione come Latest) lo fa questa skill solo dopo un giro verde.

## 1. Preparare main e scegliere la versione

- Controlla `git status` e conserva eventuali modifiche locali non committate con
  `git stash push -m "wip-release-X.Y.Z"`: vanno rimesse nel branch di partenza alla fine. Non
  committare file estranei alla release (studi, mockup, file di prova).
- Passa a `main` e allinealo: `git fetch origin main --tags`, `git checkout main`,
  `git pull --ff-only origin main`.
- La versione nuova è quella chiesta dall'utente (`vX.Y.Z`); se non è indicata, usa la prossima
  patch della versione in `Cargo.toml` e dilla nel riepilogo.
- Prima di toccare qualcosa verifica che tag e release non esistano già:
  `git ls-remote --tags origin vX.Y.Z` e `gh release view vX.Y.Z`. Se esistono, fermati e
  chiedi all'utente: non sovrascrivere una release già pubblicata.

## 2. Bump della versione su main

Aggiorna tutti i punti allineati al numero di versione, nelle stesse forme:

- `Cargo.toml`: `version = "X.Y.Z"` nella sezione `[package]` di spritzer.
- `Cargo.lock`: solo il blocco `[[package]] name = "spritzer"` (non gli altri crate che hanno
  per caso la stessa versione).
- `assets/spritzer.rc`: `FILEVERSION X,Y,Z,0`, `PRODUCTVERSION X,Y,Z,0`, `FileVersion` e
  `ProductVersion` con i punti; il pacchetto controlla che coincidano con `Cargo.toml`.
- `README.md`, `README.it.md`, `install.ps1`: l'esempio del comando di installazione con
  `-Version X.Y.Z`.

Controlla con `git grep "X.Y.Z"` (o la vecchia versione) che non restino punti dimenticati; ignora
`THIRD-PARTY-NOTICES.md` e le dipendenze omonime in `Cargo.lock`. Verifica `git diff --check`, poi
committa e pusha:

```powershell
git commit -a -m "Versione X.Y.Z"
git push origin main
```

## 3. Tag e pipeline

Crea un tag annotato e pushalo (il push del tag fa partire la pipeline di rilascio):

```powershell
git tag -a vX.Y.Z -m "Spritzer X.Y.Z"
git push origin vX.Y.Z
```

Trova il run legato al tag e aspetta che finisca:

```powershell
gh run list --workflow release.yml --limit 5 --json databaseId,status,conclusion,headBranch,createdAt,url
# con l'id trovato, cycle breve senza stampare ogni aggiornamento:
while ($true) {
  $j = gh run view <id> --json status,conclusion | ConvertFrom-Json
  if ($j.status -eq 'completed') { "status=$($j.status) conclusion=$($j.conclusion)"; break }
  Start-Sleep -Seconds 30
}
```

Il run è verde solo con `status=completed` e `conclusion=success`. Se fallisce, leggi il motivo
con `gh run view <id> --log-failed`: `scripts/package.ps1` esegue test, `check-layers.ps1`, build
release, zip e sorgenti GPL. Se il problema è nel codice o nei livelli (per esempio un uso di API
di sistema fuori da `boundary/platform`), correggilo su `main`, committa, pusha e **sposta il tag**
(prima che la release sia pubblicata):

```powershell
git tag -f -a vX.Y.Z -m "Spritzer X.Y.Z"
git push --force origin vX.Y.Z
```

Poi ripeti l'attesa di un nuovo run verde. Non pubblicare mai una bozza dopo una pipeline rossa.

## 4. Pubblicare come Latest

Quando il run è verde la pipeline ha creato la release in bozza (`Spritzer X.Y.Z` con gli asset).
Verifica la bozza, gli asset e poi pubblicala come Latest:

```powershell
gh release view vX.Y.Z --json tagName,isDraft,isPrerelease,name,url,assets
gh release edit vX.Y.Z --draft=false --latest --title "Spritzer X.Y.Z"
gh release list --limit 3   # la colonna mostra "Latest"
```

`gh release view --json` non offre `isLatest`: per confermarlo usa `gh release list`. Controlla che
gli asset attesi ci siano (`spritzer-X.Y.Z-x86_64-pc-windows-msvc.zip`, `install.ps1`,
`SHA256SUMS.txt`, sorgenti GPL/unkernel).

## 5. Chiudere

- Torna al branch di partenza e ripristina lo stash:
  `git checkout <branch>; git stash pop`.
- Riferisci all'utente: commit della versione, tag e commit puntato, esito del run di rilascio e
  URL della release pubblicata come Latest, con gli asset. Se c'è stato un passaggio rosso,
  riassumi la correzione fatta prima del run verde.

## Note pratiche

- PowerShell 5 non accetta `&&`: separa i comandi con `;` o usa `if`.
- I warning di `gh` sul credential helper git arrivano su stderr e possono risultare in un errore
  di PowerShell pur avendo esito positivo: controlla l'uscita reale (`git ls-remote`,
  `gh release view`).
- La working copy può essere su `develop` con modifiche locali: stalla, lavora su `main`, poi
  ripristina tutto; non toccare i file dell'utente.
