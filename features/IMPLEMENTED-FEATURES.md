# Feature implementate

Ordine di completamento.

1. 2026-12-18 — Variabili d'ambiente per gli agenti («$env»): modello, riga IntelliJ, .env, segreti DPAPI, passaggio all'avvio, pulsante, popover, riavvio con resume
2. 2026-12-18 — Ctrl+S e Ctrl+X arrivano a Claude Code: diagnosi, sequenze win32-input-mode, focus della tastiera al terminale (implementata nel worktree `feature/ctrl-s-x`, verificata dall'utente)
3. 2026-12-18 — Modello delle codifiche: rilevamento, decodifica, codifica (`encoding_rs`)
4. 2026-12-18 — Codifica predefinita nelle impostazioni (categoria «Editor» delle impostazioni generali)
5. 2026-12-18 — Diff e anteprima con la codifica del file
6. 2026-12-18 — Apertura e salvataggio dell'editor con la codifica del file
7. 2026-12-18 — Menu «Riapri con codifica» / «Salva con codifica» (click sulla codifica nella barra di stato)
8. 2026-12-18 — Impostazioni del workspace (modello in `layout.json`)
9. 2026-12-18 — Ingranaggio e pannello delle impostazioni del workspace
10. 2026-12-18 — Codifica predefinita del workspace
11. 2026-12-18 — Codifica scelta per file ricordata nel workspace
12. 2026-12-18 — Copia e incolla nel campo di ricerca come in un campo di testo
13. 2026-12-18 — Popup che si allarga col testo
14. 2026-12-18 — Pulsanti «Aa» maiuscole/minuscole, «ab» parola intera, «.*» espressione regolare
15. 2026-12-18 — Colonna di sinistra ridimensionabile (bordo trascinabile, doppio click adatta) e tooltip sui nomi troncati
16. 2026-12-18 — Indice in RAM più leggero: una sola copia compatta dell'elenco dei file, scarico rapido dei workspace non attivi
17. 2026-12-18 — Scarico degli indici non attivi dopo 10 s
18. 2026-12-18 — Ricerca di uno snippet su più righe nel doppio Shift (incolla, Shift+Invio)
19. 2026-12-18 — Avviso sui file troppo grandi in check-layers.ps1
20. 2026-12-18 — Idoneità alla CLI e permesso di modifica nel modello della connessione
21. 2026-12-18 — Motore obbligatorio e migrazione delle connessioni senza motore
22. 2026-12-18 — Elenco dei driver di un motore con stato
23. 2026-12-18 — Esecuzione sincrona di uno script SQL fuori dall'app
24. 2026-12-18 — Widget comune delle scrollbar (pollici trascinabili), usato dall'editor
25. 2026-12-18 — Scrollbar trascinabili nella griglia dei risultati SQL
26. 2026-12-18 — Scrollbar trascinabili nei Messaggi e nella Traccia SQL
27. 2026-12-18 — Scrollbar trascinabili nel visualizzatore di valore e nella vista record
28. 2026-12-18 — Prova riuscita che rende idonea e sezione «CLI e MCP» nel modulo della connessione
29. 2026-12-18 — Menu del driver nel modulo, con scaricamento (Collegamento → Motore → Driver)
30. 2026-12-18 — DSN di Windows filtrati per motore
31. 2026-12-18 — Divisione di app.rs in moduli (startup, paint, keys, mouse, panes, workspaces, geometry, menus, settings_glue)
32. 2026-12-18 — Disegno di app.rs spezzato per zona
33. 2026-12-18 — Tastiera di app.rs spezzata per contesto
34. 2026-12-18 — Smistamento degli eventi e mouse di app.rs spezzati
35. 2026-12-18 — Logica pura di app.rs in entity, con test
