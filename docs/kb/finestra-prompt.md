# Finestra del prompt

## Percorsi rinominati o cancellati

Quando il prompt cita un percorso che non esiste più nel workspace, la finestra guarda la
cronologia recente del repository (con il rilevamento delle rinomine) e aggiunge una nota:

- se il file è stato rinominato, la nota dice il nome nuovo e il commit che l'ha rinominato;
- se è stato cancellato, la nota dice il commit che l'ha cancellato.

Senza git, fuori da un repository o se il percorso non compare nella cronologia recente resta la
sola nota di file non trovato. I percorsi si confrontano relativi alla radice del repository,
scritti con `/` o `\`.
