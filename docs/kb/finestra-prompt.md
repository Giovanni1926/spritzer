# Finestra del prompt

La finestra per scrivere un prompt e mandarlo a un agente. Per lo stato degli agenti e la
colonna Agenti vedi [agenti.md](agenti.md).

## Conflitti fra prompt e istruzioni

- Se il prompt contraddice una regola scritta nei file di istruzioni del workspace (`CLAUDE.md`,
  `AGENTS.md`), accanto al prompt compare una nota informativa che cita la regola e il file.
  Per esempio, con «Gli studi e gli approfondimenti vanno in `docs/studi/`» in `CLAUDE.md` e
  «scrivi lo studio in `docs/kb/`» nel prompt, la nota segnala il possibile conflitto.
- La nota non blocca mai l'invio: un prompt può voler cambiare una regola di proposito.
- Non compare nessuna nota quando il prompt indica la stessa destinazione della regola, quando
  parla di un altro soggetto o quando non chiede dove mettere qualcosa.
- Il riconoscimento è prudente: considera solo frasi con un verbo chiaro, un soggetto semplice
  e una destinazione con forma di percorso (cartella o file); nel dubbio non mostra nulla.
  Anche le regole sono confrontate solo fra soggetti uguali (per esempio studio/studi) e
  destinazioni diverse non annidate (studi dentro `docs/studi/schede/` non è un conflitto).
- Si considerano anche i divieti: una regola «gli studi vanno in `docs/studi/`» e un prompt
  «non scrivere lo studio in `docs/studi/`» sono in conflitto.
