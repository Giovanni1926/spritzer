# Finestra del prompt

## Rischio secondo i permessi veri

Quando il prompt chiede un'operazione rischiosa senza vincoli, la finestra guarda quello che
l'agente può davvero fare nel workspace invece di fermarsi alle parole:

- Se il prompt chiede una scrittura SQL (`DELETE`, `UPDATE`, `DROP`, `TRUNCATE`, «cancella»,
  «elimina», «aggiorna»…) parlando di tabelle, righe o colonne, la nota sale di gravità alta
  quando la connessione citata, o una connessione del workspace, permette le scritture
  dall'agente (`cli_writes` attivo): la nota chiede come si riconoscono i duplicati e una
  `SELECT` di controllo prima della `DELETE`. Con la connessione in sola lettura la nota diventa
  informativa, perché l'agente non potrà eseguire la scrittura.
- Se il prompt chiede `rebase`, `push`, `reset --hard` o un'altra operazione che riscrive la
  cronologia git, la nota è alta sul branch principale o di integrazione (`main`, `master`,
  `develop`) e media su un branch di feature.
