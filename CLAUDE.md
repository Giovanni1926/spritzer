# Spritzer — istruzioni per Claude

## Tracciamento delle feature (obbligatorio)

Tutte le feature si tracciano in [docs/FEATURES.md](docs/FEATURES.md), una lista di checkbox:

- `[ ]` feature da implementare
- `[X]` feature implementata

Regole:
1. **Ogni nuova feature richiesta dall'utente va aggiunta subito a `docs/FEATURES.md` come `[ ]`**, prima di iniziare a scriverla, nella sezione giusta (o in una nuova sezione).
2. Si lavora **in modo incrementale**: una feature (o un piccolo gruppo coerente) alla volta.
3. Quando una feature è implementata e compila, si **barra con `[X]`** nello stesso momento in cui si completa il lavoro. Se non è ancora verificata a mano dall'utente, aggiungere in fondo alla riga `(da verificare)`; togliere la nota quando l'utente conferma.
4. Feature grandi si spezzano in sotto-voci indentate; la voce padre si barra solo quando tutte le sotto-voci sono `[X]`.
5. Non cancellare mai voci: se una feature viene abbandonata, scrivere `[ ] ~~testo~~ (scartata: motivo)`.
6. Tenere allineato anche [docs/STATO.md](docs/STATO.md) (scelte tecnologiche, decisioni, misure).

## Implementazione con subagenti

Le feature abbastanza semplici (ben delimitate, non trasversali) si implementano con subagenti Sonnet (`model: "sonnet"`), senza aspettare che l'utente lo chieda; più feature indipendenti vanno in agenti paralleli. Il modello più pesante solo per lavoro oneroso o che tocca molte parti dell'app. Se gli agenti lavorano in worktree separati, vanno creati dal branch corrente con le modifiche già presenti (non da `main`), e i file vanno riportati a fine riga LF.

## Documentazione

- [docs/PLAN.md](docs/PLAN.md) — piano e milestone
- [docs/STATO.md](docs/STATO.md) — scelte tecnologiche, stato, storico decisioni
- [docs/ARCHITETTURA.md](docs/ARCHITETTURA.md) — livelli Entity-Boundary-Control, regole di dipendenza (`scripts/check-layers.ps1`), contratto per nuovi sistemi operativi, build ARM64
- [docs/hc-protocol.md](docs/hc-protocol.md) — protocollo JSON-RPC di `hc` (storico: `hc` è stato rimosso, i terminali girano in ConPTY locali, `src/boundary/platform/win32/conpty.rs`)
- Ambiente di sviluppo: `. .\dev.ps1` (PATH, Zig 0.15.2, `CARGO_TARGET_DIR` fuori da OneDrive)
