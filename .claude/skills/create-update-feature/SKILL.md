---
name: create-update-feature
description: Discute una nuova feature (o la modifica di una esistente) di Spritzer con l'utente, facendo molte domande e cercando riferimenti su internet e nei doc, finché l'utente dice di terminare; poi scrive la feature come albero di dipendenze in features/FEATURES.md. Usare quando l'utente vuole creare, definire, raffinare o aggiornare una feature.
---

# create-update-feature

## Fase 1 — Discussione (non scrivere ancora nulla)

1. Leggi `CLAUDE.md`/`AGENTS.md`, `docs/ARCHITETTURA.md`, `docs/STATO.md`, `features/FEATURES.md` e `features/IMPLEMENTED-FEATURES.md` (se esistono) per capire cosa c'è già.
2. Se serve, cerca riferimenti su internet (come lo fanno altri terminali/tool, standard, API, crate) e nel codice/doc; riassumi all'utente cosa hai trovato.
3. Fai **molte domande** all'utente (comportamento, casi limite, scorciatoie, UX, piattaforme, configurazione, dipendenze da altre feature, cosa è fuori scopo) **sempre con lo strumento delle domande** (`AskUserQuestion`), non come testo in chat. Poche domande alla volta, mirate, con opzioni e il tuo consiglio di default come prima opzione «(Recommended)».
4. **L'ultima domanda di ogni giro deve essere sempre «Mi fermo e scrivo la feature?»**, con le opzioni «No, continua con le domande» e «Sì, basta: scrivi la feature». Se l'utente sceglie di fermarsi passa alla Fase 2; le domande senza risposta prendono il tuo consiglio di default (dichiaralo nel riepilogo finale).
5. Continua finché l'utente **non dice esplicitamente di terminare** (con quella domanda o a parole: "basta", "termina", "crea la feature"). Non fermarti di tua iniziativa.

## Fase 2 — Scrittura in `features/FEATURES.md`

Crea il file se manca (con intestazione e legenda). Formato, come in CLAUDE.md:

- `[ ]` da implementare · `[X]` implementata · `(da verificare)` in fondo alla riga se non ancora provata a mano dall'utente.
- Mai cancellare voci: se abbandonata, `[ ] ~~testo~~ (scartata: motivo)`.
- La voce padre si barra solo quando tutte le sotto-voci sono `[X]`.

**Albero per dipendenze**: la feature è un albero indentato; un figlio dipende dal padre (il padre è prerequisito), le **foglie** sono le unità implementabili. Feature indipendenti stanno su rami separati (così sono parallelizzabili). Se una feature dipende da una di un altro ramo, indicalo con `(dipende da: <titolo>)`.

Ogni voce, oltre al titolo, ha una **descrizione stringata e chiara** su due righe indentate sotto:

```
- [ ] Titolo feature
  - Dove: file/moduli/livelli (Entity-Boundary-Control) da toccare
  - Come: approccio in 1-3 frasi, comportamento atteso e casi limite chiave
  - [ ] Sotto-feature foglia
    - Dove: ...
    - Come: ...
```

Regole:
- Se la feature esiste già, aggiornala invece di duplicarla; inseriscila nella sezione giusta o creane una nuova.
- Rispetta le regole di dipendenza tra livelli di `docs/ARCHITETTURA.md`.
- Le foglie devono essere abbastanza piccole da essere implementate da un singolo agente.
- Tieni allineati `docs/STATO.md` se cambiano decisioni tecnologiche.
- A fine lavoro mostra all'utente l'albero scritto.
