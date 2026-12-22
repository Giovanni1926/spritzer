# Finestra del prompt

Finestra per scrivere un prompt e vederne le note prima dell'invio all'agente. Si apre dal menu
«Strumenti» e dal menu dell'intestazione del pane agente.

## Lint del prompt

Mentre scrivi, la finestra controlla il prompt con regole deterministiche e mostra le note con
l'intervallo di testo a cui si riferiscono:

- **Verifica assente**: un compito di codice senza un comando, un test o un risultato atteso.
- **Forma della risposta assente**: non dice che cosa restituire (diff, elenco, tabella, solo
  codice).
- **Operazione rischiosa senza vincoli**: `DROP`, `DELETE`, `rm -rf`, migrazione o produzione
  senza un perimetro nella stessa frase.
- **Verbi vaghi**: «sistema», «migliora», «dai un'occhiata», «ottimizza» senza un file o un
  simbolo nella stessa frase.
- **Riferimenti non risolti**: «sistemalo», «come dicevamo prima», «l'altro file» e simili che
  rimandano a qualcosa che l'agente non ha.
- **Enfasi**: parole in maiuscolo, parole d'allarme e `!!`.
- **Requisiti attenuati**: «se possibile», «prova a», «magari» accanto a un imperativo.
- **Negazioni**: «non usare», «evita», «mai» al posto della forma positiva.
- **Richieste sparse nella prosa**: tre o più imperativi nello stesso paragrafo, da mettere in un
  elenco numerato.
- **Materiale non delimitato**: un blocco lungo senza tag o recinzione di codice, oppure una
  domanda messa prima di un blocco lungo.
- **Contraddizioni e ripetizioni**: «sempre X» e «mai X» sullo stesso termine.
- **Formule a vuoto**: «pensa passo passo», «sii accurato», «ricontrolla» senza un controllo
  preciso.

Le regole valgono per l'italiano e per l'inglese. Le parole dentro il codice in linea o in un
blocco di codice non producono note.

La gravità di una nota dipende da dove si trova il prompt e dall'agente di destinazione:

- al primo prompt di una sessione le note sono più gravi; nei prompt successivi scendono di un
  livello quelle che si risolvono con il contesto già presente;
- dopo una compattazione recente del contesto, i riferimenti che rimandano a prima del
  riassunto («come dicevamo prima») tornano una nota di gravità media;
- con un agente di destinazione noto (Claude Code, Codex, GitHub Copilot CLI, opencode,
  Antigravity) le note puramente stilistiche (enfasi, requisiti attenuati, negazioni, formule a
  vuoto) scendono di un livello; con un agente sconosciuto restano piene;
- una risposta breve a una domanda dell'agente non riceve note.

Ogni regola si spegne con il pulsante sulla sua nota: resta spenta per quel workspace e si
riaccende dalle sue impostazioni. Senza note visibili, le regole spente restano elencate e
riaccendibili nelle impostazioni del workspace.

**Dove salva**: le regole spente nel `layout.json` del workspace, campo `prompt_lint_disabled`,
mai nella cartella del progetto. Un `layout.json` senza il campo ha tutte le regole attive.
