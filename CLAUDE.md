# Spritzer — istruzioni per Claude

## Feature

Le feature si gestiscono con le skill `create-update-feature` (definizione, in `features/FEATURES.md`) e `implements-features` (implementazione, registro in `features/IMPLEMENTED-FEATURES.md`).

## Implementazione con subagenti

Le feature abbastanza semplici (ben delimitate, non trasversali) si implementano con subagenti Sonnet (`model: "sonnet"`), senza aspettare che l'utente lo chieda; più feature indipendenti vanno in agenti paralleli. Il modello più pesante solo per lavoro oneroso o che tocca molte parti dell'app. Se gli agenti lavorano in worktree separati, vanno creati dal branch corrente con le modifiche già presenti (non da `main`), e i file vanno riportati a fine riga LF.

## Documentazione

- [docs/PLAN.md](docs/PLAN.md) — piano e milestone
- [docs/STATO.md](docs/STATO.md) — scelte tecnologiche, stato, storico decisioni
- [docs/ARCHITETTURA.md](docs/ARCHITETTURA.md) — livelli Entity-Boundary-Control, regole di dipendenza (`scripts/check-layers.ps1`), contratto per nuovi sistemi operativi, build ARM64
- [docs/hc-protocol.md](docs/hc-protocol.md) — protocollo JSON-RPC di `hc` (storico: `hc` è stato rimosso, i terminali girano in ConPTY locali, `src/boundary/platform/win32/conpty.rs`)
- Ambiente di sviluppo: `. .\dev.ps1` (PATH, Zig 0.15.2, `CARGO_TARGET_DIR` fuori da OneDrive)
