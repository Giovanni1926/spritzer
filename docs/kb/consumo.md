# Consumo degli agenti

## Pannello consumo

`Ctrl+B u` o il pulsante ◔ nella barra del titolo.

- Claude Code: limiti delle 5 ore e settimanali e costi, dal bridge statusLine e dai transcript.
- Codex: dai rollout JSONL, con i prezzi del listino OpenAI.
- opencode: token e costo per giorno e modello dal database locale, sessioni attive.
- GitHub Copilot CLI: token e costo stimato a prezzi API dagli eventi locali, sessioni attive.
- Titolo «Consumo agenti» in grassetto leggero con un filo sotto, sezioni per agente con il nome
  in maiuscolo piccolo, barre dei limiti arrotondate, piede con i tasti sotto un filo sottile.
- Piano Claude (Automatico, Pro, Max 5x, Max 20x, API) e piano Codex (Plus, Pro, API) nelle
  impostazioni: percentuale del budget usata e tempo al reset, adattati al piano.
- Il bridge statusLine di Claude Code (`spritzer statusline`), che legge i limiti reali, si
  attiva dalla categoria «Integrazioni» delle impostazioni (vedi
  [aspetto-e-impostazioni.md](aspetto-e-impostazioni.md)).

## Barra del consumo

Barra in basso con il consumo dell'agente nel pane selezionato; cambia col pane e si nasconde se
il pane non esegue un agente. Si mostra o nasconde dalle impostazioni.

- Claude Code e Codex: contesto usato, costi, limiti.
- opencode: token e costo della sessione.
- GitHub Copilot CLI: contesto dell'ultima chiamata rispetto alla finestra del modello (128k se
  la sessione non la indica), modello e token della sessione, senza costo in dollari (quello
  stimato resta nel pannello consumo). I dati vengono da
  `%COPILOT_HOME%\session-state\<id>\events.jsonl` (default `%USERPROFILE%\.copilot`), dalla
  sessione più recente della cartella del pane, anche quando Copilot è avviato dentro una shell;
  se la sessione ha i record per chiamata si contano quelli, altrimenti si usa il riepilogo di
  fine sessione contando solo le differenze fra un riepilogo e il successivo.
- La sessione di Claude Code è quella del pane anche con più sessioni nella stessa cartella
  (trovata dal processo del pane, poi da hook e statusLine).

## Ripartizione del contesto

Come `/context` di Claude Code: system prompt, tool, MCP, memoria, messaggi e spazio libero.

La quota di memoria (CLAUDE.md, CLAUDE.local.md, .claude/CLAUDE.md e MEMORY.md) e il primo
messaggio sono stimati dai caratteri con rapporti calibrati per tipo di testo (prosa e Markdown
italiano, codice, output di comandi), vicini ai conteggi che mostra `/context`. La stima dei token
dello stesso testo serve anche a Prompt Cleaner. Le voci stimate sono segnate con `~`.

## Costo di un prompt

Il costo si legge nella moneta con cui si paga l'agente di destinazione: percentuale del limite
di 5 ore con un abbonamento a Claude Code o Codex (accanto a quella già consumata), dollari con
una chiave API, richieste premium con GitHub Copilot CLI, dollari o token del provider con
opencode secondo il provider configurato. Comprende la rilettura del contesto della sessione
dalla cache, che con un contesto grande pesa più del testo del prompt. Il rapporto fra variazione
della percentuale e token consumati si stima dallo storico, con un intervallo di previsione.
## Budget di costo del prompt

- Limiti per workspace, nella moneta dell'agente, salvati in `layout.json` (`budget.max_prompt` e
  `budget.max_session` del workspace): costo massimo di un singolo prompt e di una sessione.
- Prima dell'invio il costo stimato del prompt si confronta con i limiti (per la sessione si
  somma a quanto già speso): sotto i limiti si invia, sopra si avvisa e si blocca salvo
  «Invia comunque» confermato. Uguale al limite passa.
- Senza stima disponibile non si blocca nulla. Il contatore della sessione si aggiorna dopo ogni
  invio riuscito e torna a zero con una nuova sessione.
- Non c'è ancora un'impostazione nell'interfaccia per questi limiti: si modificano in
  `layout.json`.
