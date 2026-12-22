# Finestra del prompt

## Controllo ortografico e grammaticale nel «Prima»

- Nel testo del «Prima» le parole sconosciute sono sottolineate; il controllo è attivo di
  default e si spegne in `config.toml` con `spell_check = false`.
- Sotto il campo, per una parola segnalata, ci sono «Ignora» (vale solo nel workspace corrente,
  salvato nelle sue impostazioni in `layout.json`) e «Aggiungi al dizionario» (vale in tutti i
  workspace, salvato in `config.toml` con `spell_dictionary`).
- Oltre alle parole sconosciute segnala le doppie maiuscole in una parola mista (es. `PARola`),
  lo spazio prima di virgola, punto, punto e virgola, due punti, punto esclamativo e
  interrogativo, e l'apostrofo errato: spaziato (`l' acqua`, `l 'acqua`) o al posto dell'accento
  in coda (`perche'`, `piu'`, `cosi'`, `e'`).
- Non dà note su codice fra backtick (anche più backtick), percorsi, URL, nomi di file e
  identificatori con `_` o cifre.
- Usa il dizionario italiano o inglese secondo la lingua dell'interfaccia; i due dizionari sono
  compatti (circa un migliaio di parole comuni ciascuno), quindi parole rare si aggiungono al
  dizionario personale o si ignorano nel workspace.
