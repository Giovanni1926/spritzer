# Finestra del prompt

## Percorsi rinominati o cancellati

Quando il prompt cita un percorso che non esiste più nel workspace, la finestra guarda la
cronologia recente del repository (con il rilevamento delle rinomine) e aggiunge una nota:

- se il file è stato rinominato, la nota dice il nome nuovo e il commit che l'ha rinominato;
- se è stato cancellato, la nota dice il commit che l'ha cancellato.

Senza git, fuori da un repository o se il percorso non compare nella cronologia recente resta la
sola nota di file non trovato. I percorsi si confrontano relativi alla radice del repository,
scritti con `/` o `\`.

## Vincoli del progetto

Un progetto può dichiarare le proprie regole in `.spritzer/constraints.json`, nella radice del
workspace. Il file è versionato con il repository e lo leggono sia Spritzer sia
`scripts/check-layers.ps1`: le regole stanno in un solo posto.

- `max_lines`: righe massime per file (`limit`), contate fino al blocco `#[cfg(test)]` se
  `until_test_module` è vero. Se un prompt chiede di modificare un file oltre il limite (es.
  «aggiungi a `usage.rs`»), Spritzer lo segnala con il conteggio e la soglia.
- `forbidden_imports`: per ogni regola, una cartella (`folder`), un'espressione regolare da
  cercare nel prompt (`pattern`), eventuali sottocartelle escluse (`except`) e il testo della nota
  (`message`). Un prompt che, citando un file di quella cartella, chiede codice che corrisponde
  al `pattern` (es. `windows::` dentro `src/entity`) riceve la nota della regola.
- `budget`: il budget di leggerezza del progetto (`binary_kb`, `memory_mb`, `note`); un prompt che
  chiede di aggiungere una dipendenza o una libreria riceve una nota con il budget.

Senza `.spritzer/constraints.json` non ci sono note del progetto: restano i controlli generici.
I nomi di file senza cartella (es. `usage.rs`) si risolvono con i file del workspace.
