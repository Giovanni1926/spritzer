# Spritzer — istruzioni per Claude

## Feature

Le feature sono issue GitHub con label `feature` (albero di sub-issue, dipendenze "blocked by", stati nativi della issue: `Draft`, `Todo`, `In progress`, `In review`, `Done`; funzioni in `scripts/features-gh.ps1`, serve `gh` autenticato). Si gestiscono con le skill `create-update-features` (definizione, anche a partire dalle issue in stato `Draft`), `implements-features` (implementazione; la variante veloce `implements-features-swarms` scrive i test unitari ma li esegue solo al merge su `develop`) e `review-features` (recensione visiva). `features/FEATURES.md` e `features/IMPLEMENTED-FEATURES.md` sono l'archivio di prima della migrazione (`scripts/features-to-github.ps1`) e non si aggiornano più.

## Implementazione con subagenti

Le feature easy/medium (ben delimitate, non trasversali) si implementano con il subagente `feature-impl-sonnet` (Sonnet), senza aspettare che l'utente lo chieda; hard/very hard con `feature-impl-opus` (Opus), solo per lavoro oneroso o che tocca molte parti dell'app. In OpenCode il routing è in `.opencode/opencode.jsonc` (`feature-impl-flash` per easy/medium con DeepSeek Flash low reasoning, `feature-impl-flash-max` per hard con DeepSeek Flash max reasoning, `feature-impl-opus` per very hard); la mappa delle difficoltà è nella skill `implements-features`. Più feature indipendenti vanno in agenti paralleli. Se gli agenti lavorano in worktree separati, vanno creati dal branch corrente con le modifiche già presenti (non da `main`), e i file vanno riportati a fine riga LF.

Quanti agenti in parallelo (la macchina è una sola, le build Rust si contendono la CPU):
- lavoro con cargo (codice Rust): 4-5 agenti al massimo, meglio scegliendo gruppi che toccano file diversi;
- lavoro senza compilazione (sito, documentazione, analisi): se ne possono aggiungere 2-3 sopra il tetto, perché non pesano sulla CPU;
- a ondate: quando un agente finisce ne parte un altro, così la macchina resta sempre carica ma non sovraccarica.

## Documentazione

- [docs/ARCHITETTURA.md](docs/ARCHITETTURA.md) — struttura del progetto, architettura Entity-Boundary-Control, scelte architetturali e tecnologiche, piano, stato, storico decisioni
- Issue GitHub con label `feature` — feature da fare e fatte (`Show-FeatureTree` in `scripts/features-gh.ps1`)
- [features/FEATURES.md](features/FEATURES.md), [features/IMPLEMENTED-FEATURES.md](features/IMPLEMENTED-FEATURES.md) — archivio delle feature prima della migrazione su GitHub
- [docs/kb/](docs/kb/README.md) — knowledge base funzionale: cosa fa l'app per area, come la vede l'utente (aggiornata a ogni feature implementata)
- [docs/studi/](docs/studi/) — studi e approfondimenti
- Ambiente di sviluppo: `. .\dev.ps1` (PATH, Zig 0.15.2, `CARGO_TARGET_DIR` fuori da OneDrive, uno per worktree; nei worktree nuovi copia la base `C:\dev\target\_base` e usa 3 job)
- Prima di avviare agenti in parallelo: `.\scripts\build-base.ps1` (non fa nulla se la base è aggiornata). Non impostare `CARGO_INCREMENTAL`
- Worktree temporanei di implementazione: `..\spritzer-worktree\<nome>` (fuori dal repo; pulizia con `scripts/cleanup-worktrees.ps1`)

Gli studi e gli approfondimenti vanno in `docs/studi/`.
