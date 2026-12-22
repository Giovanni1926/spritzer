# Spritzer — istruzioni per Claude

## Feature

Le feature sono issue GitHub con label `feature` (albero di sub-issue, dipendenze "blocked by", stati nativi della issue: `Draft`, `Todo`, `In progress`, `In review`, `Done`; funzioni in `scripts/features-gh.ps1`, serve `gh` autenticato). Si gestiscono con le skill `create-update-features` (definizione, anche a partire dalle issue in stato `Draft`), `implements-features` (implementazione; la variante veloce `implements-features-swarms` scrive i test unitari ma li esegue solo al merge su `develop`) e `review-features` (recensione visiva). `features/FEATURES.md` e `features/IMPLEMENTED-FEATURES.md` sono l'archivio di prima della migrazione (`scripts/features-to-github.ps1`) e non si aggiornano più.

## Documentazione

- [docs/ARCHITETTURA.md](docs/ARCHITETTURA.md) — struttura del progetto, architettura Entity-Boundary-Control, scelte architetturali e tecnologiche, piano, stato, storico decisioni
- Issue GitHub con label `feature` — feature da fare e fatte (`Show-FeatureTree` in `scripts/features-gh.ps1`)
- [features/FEATURES.md](features/FEATURES.md), [features/IMPLEMENTED-FEATURES.md](features/IMPLEMENTED-FEATURES.md) — archivio delle feature prima della migrazione su GitHub
- [docs/kb/](docs/kb/README.md) — knowledge base funzionale: cosa fa l'app per area, come la vede l'utente (aggiornata a ogni feature implementata)
- [docs/studi/](docs/studi/) — studi e approfondimenti
- Ambiente di sviluppo: `. .\dev.ps1` (PATH, Zig 0.15.2, `CARGO_TARGET_DIR` fuori da OneDrive uno per worktree, sccache con cache di compilazione condivisa in `C:\dev\sccache`: le dipendenze si compilano una volta sola per tutti i worktree; nei worktree nuovi copia la base `C:\dev\target\_base` e usa 3 job)
- Prima di avviare agenti in parallelo: `.\scripts\build-base.ps1` (non fa nulla se la base è aggiornata). Non impostare `CARGO_INCREMENTAL`
- Worktree temporanei di implementazione: `..\spritzer-worktree\<nome>` (fuori dal repo; pulizia con `scripts/cleanup-worktrees.ps1`)

Gli studi e gli approfondimenti vanno in `docs/studi/`.
