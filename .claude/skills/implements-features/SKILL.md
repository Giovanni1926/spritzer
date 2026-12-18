---
name: implements-features
description: Implementa le feature foglia non ancora fatte di features/FEATURES.md, in parallelo se indipendenti, altrimenti una alla volta, e registra l'ordine di implementazione con la data in features/IMPLEMENTED-FEATURES.md. Usare quando l'utente chiede di implementare le feature pianificate.
---

# implements-features

## Procedura

1. Leggi `features/FEATURES.md`, `docs/ARCHITETTURA.md` e `dev.ps1` (ambiente: `. .\dev.ps1`).
2. Individua le **feature foglia** `[ ]` (senza sotto-voci non barrate) i cui prerequisiti (padre e `dipende da`) sono già `[X]` o non esistono. Escludi quelle scartate (`~~`).
3. Se l'utente ha indicato quali, usa solo quelle.
4. Decidi l'esecuzione:
   - **Parallelo**: foglie indipendenti (rami diversi, file/moduli che non si sovrappongono) → un subagente per foglia (`model: "sonnet"` per quelle semplici e delimitate, modello più pesante per quelle onerose o trasversali). Se usi worktree separati, creali dal branch corrente con le modifiche già presenti (non da `main`) e riporta i file a fine riga LF.
   - **Sequenziale**: foglie che toccano gli stessi file o dipendono l'una dall'altra → una alla volta.
5. Ogni implementazione deve: seguire "Dove/Come" della feature, rispettare i livelli di `docs/ARCHITETTURA.md` (`scripts/check-layers.ps1`), compilare (`cargo build`) e passare i test pertinenti.
6. A implementazione compilata, **subito**:
   - barra la foglia con `[X]` in `features/FEATURES.md` aggiungendo `(da verificare)` in fondo alla riga; barra il padre solo se tutte le sotto-voci sono `[X]`;
   - aggiungi una riga in coda a `features/IMPLEMENTED-FEATURES.md` (crealo se manca, lista numerata): `N. AAAA-MM-GG — Titolo feature`. L'ordine è quello di completamento effettivo; con feature parallele numerale nell'ordine in cui finiscono.
   - aggiorna `docs/STATO.md` se ci sono decisioni o misure rilevanti.
7. Dopo ogni foglia (o batch parallelo) ricalcola le foglie ora sbloccate e ripeti finché non ce ne sono più o l'utente ferma.
8. Non cancellare mai voci. Se una feature non è realizzabile, lasciala `[ ]` e spiega il motivo all'utente.
9. Riepiloga all'utente cosa è stato implementato e cosa va verificato a mano.
