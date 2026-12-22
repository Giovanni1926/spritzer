# Finestra del prompt

## Raggio d'azione e divisione del lavoro

Prima dell'invio, per i simboli citati nel prompt la finestra mostra chi li usa e quali test li
coprono:

- i chiamanti sono raggruppati per file (per esempio i tre chiamanti in `keys.rs`, quello in
  `drop_glue.rs` e quello in `app.rs`); un uso è considerato di test se sta in un file di test
  per percorso (`tests/`, nomi `*_test.*` o `*.spec.*`) oppure dopo la riga `#[cfg(test)]` del
  file;
- se nessun test usa il simbolo, la nota lo dice («nessun test usa …»).

La dimensione del compito (file, aree dell'app, richieste attese) viene stimata dallo storico dei
prompt simili; se lo storico non è disponibile la stima non compare e il resto delle note resta
uguale.

Se il prompt contiene richieste indipendenti che toccano file disgiunti, la nota propone di
dividerle in workspace su worktree git (i workspace si creano dal menu `▾`). Il numero massimo di
agenti paralleli si imposta con `max_parallel_agents` in `%APPDATA%\spritzer\config.toml`
(predefinito 4). Se due richieste toccano lo stesso file la proposta di divisione non compare.
