# Studio: sessioni degli agenti del workspace sotto l'albero dei file

Data: 2026-12-14. Esito: **fattibile**, implementato nel branch `session-lister`
(sezione SESSIONI dell'explorer). Tutte le fonti sono locali e in sola lettura; i formati dei file
di sessione non sono documentati dai produttori e sono stati ricavati dai file su disco.

## Il problema

La barra del contesto ([`usage.rs`](../../src/boundary/system/usage.rs)) trova la sessione
dell'agente *del pane con il focus*, ma non c'è modo di vedere lo storico delle sessioni di una
cartella né di riprenderne una. Si vuole, sotto l'albero dei file:

1. l'elenco delle sessioni della cartella del workspace, **divise per agente** (Claude Code, Codex…);
2. da ogni sessione, **aprire un terminale** che la riprende, o che ne fa un **fork**;
3. se la sessione gira già in un pane, **portare il fuoco** su quel pane invece di aprirne un altro.

## Dove stanno le sessioni

### Claude Code

- Transcript: `<CLAUDE_CONFIG_DIR | %USERPROFILE%\.claude>\projects\<cwd codificato>\<sessionId>.jsonl`
  (codifica: ogni carattere non alfanumerico ASCII → `-`, già in `usage::encode_project_dir`; nomi
  lunghi troncati con suffisso, già gestiti in `usage.rs`). Le sottocartelle `<sessionId>\subagents`
  sono i subagenti: non si elencano.
- Titolo, record che Claude Code ripete più volte nel file (vale **l'ultimo**):
  `custom-title` (`customTitle`, nome dato dall'utente) > `agent-name` (`agentName`) >
  `ai-title` (`aiTitle`, generato) > `last-prompt` (`lastPrompt`) > primo messaggio `user` umano
  (contenuto stringa, non `tool_result`, non comandi `<command-…>`).
- Altri campi utili sui messaggi: `cwd`, `gitBranch`, `timestamp`, `isSidechain`.
- Data: mtime del file. Sessioni senza messaggi utente (aperte e chiuse subito) si scartano.
- Sessioni **attive**: `<claude home>\sessions\<pid>.json` con `pid`, `sessionId`, `cwd`, scritto
  dalla CLI e aggiornato dopo `/clear` e `/resume` (già usato dalla barra del contesto). Attiva =
  il `pid` è un processo vivo.
- Comandi (doc ufficiale, <https://code.claude.com/docs/en/cli-reference>):
  - riprendi: `claude --resume <sessionId>`
  - fork: `claude --resume <sessionId> --fork-session` («When resuming, create a new session ID
    instead of reusing the original»).

### Codex

- Rollout: `<CODEX_HOME | %USERPROFILE%\.codex>\sessions\YYYY\MM\DD\rollout-*.jsonl`. La prima
  riga è `session_meta` con `payload.id` e `payload.cwd` (già letta da `usage::rollout_cwd`; la riga
  può superare 64 KB per via delle istruzioni, quindi si legge fino al primo a capo, con un tetto).
- Titolo: primo `event_msg` di tipo `user_message` (`payload.message`); in mancanza il primo
  `response_item` utente che non sia contesto iniettato (`<environment_context>`, `<user_instructions>`).
  Codex non scrive un titolo nel rollout (formato non documentato: verificato solo nel codice
  sorgente di Codex, non nelle pagine di documentazione).
- Sessioni attive: Codex non scrive un file per processo. Si considerano attive solo quelle aperte
  da spritzer in un pane (`Program::Resume` con lo stesso id).
- Comandi (<https://learn.chatgpt.com/docs/developer-commands?surface=cli>):
  `codex resume <SESSION_ID>`, `codex fork <SESSION_ID>`.
- Non installato su questa macchina: la lettura è coperta da test con rollout finti.

### opencode: messaggi e fatti della sessione (#143)

Per i fatti della sessione destinazione (`entity/prompt/session.rs`) opencode si legge in sola
lettura da `<XDG_DATA_HOME | %USERPROFILE%\.local\share>\opencode\opencode.db`, lo stesso
database da cui [`sessions.rs`](../../src/boundary/system/sessions.rs) legge `session_v2`.
Formato ricavato dal database reale (schemi Drizzle di opencode; non documentato dai produttori):

- Formato attuale: `session_message(id, session_id, type, seq, time_created, time_updated, data)`
  e `session_part(message_id, session_id, ordinal, type, call_id, time_created, time_updated, data)`.
  `session_message.type` vale `user`, `assistant`, `compaction` (anche `idle`, `system`,
  `synthetic`, `model-switched`...). `seq` cresce per sessione. I messaggi `assistant` hanno
  `data.tokens = { input, output, reasoning, cache: { read, write } }` (contesto = somma di
  input, output, reasoning, cache.read e cache.write) e `data.time.completed` in millisecondi
  (anche `time.created`); i tempi sono millisecondi Unix. La compattazione è un messaggio
  `type = "compaction"` con `data.time.created`, `reason`, `summary`; il formato non registra i
  token prima/dopo (`before_tokens`/`after_tokens` restano vuoti). `session_part.type` è `tool`,
  `reasoning` o `text`; per `tool`, `data.name` è `read`, `edit`, `write`, `shell`, `grep`, ... e
  `data.state` ha `status` (`pending`/`running`/`completed`/`error`), `input` (`path` per read,
  edit e write; `offset`/`limit` per read; `command` e `workdir` per shell), `output`, `metadata`.
- Formato precedente (sessioni più vecchie, ancora in `session_v2`): `message(id, session_id,
  time_created, time_updated, data)` con `data.role` (`user`/`assistant`), `data.tokens` nella
  stessa forma e `part(id, message_id, session_id, time_created, time_updated, data)`. Le parti
  `data.type = "tool"` hanno `data.tool` (stessi nomi, `bash` invece di `shell`) e `data.state.input`
  usa `filePath` invece di `path`; la compattazione è una parte `data.type = "compaction"`.
- Le sessioni con almeno una riga in `session_message` si leggono dal formato attuale; le altre
  dal formato precedente. Il lettore è incrementale: rilegge l'ultimo `seq` (le parti possono
  arrivare dopo il messaggio), deduplica le chiamate per `call_id` e le compattazioni per id, e
  scarta le chiamate `error` o ancora `pending`/`running`; i file letti da shell passano dal
  parser comune (`sed -n`, `cat`, `Get-Content`, `head`).

### Altri agenti

`~/.copilot` (GitHub Copilot CLI) e simili: fuori scope. Il modulo ha un `Agent` per sorgente e
una funzione di scansione per agente: aggiungerne uno vuol dire una funzione `scan_*`, i comandi
di ripresa in `Program::command_line` e l'icona.

## Scelte

| Tema | Scelta |
|---|---|
| Quali sessioni | Solo quelle con cwd **uguale** alla cartella del workspace (non le sottocartelle: per Claude sono altre cartelle di progetto, e un worktree è un workspace a sé). |
| Quante | Le 50 più recenti per agente; Codex: si guardano al più gli ultimi 400 rollout. |
| Costo | Thread `sessions` di sfondo; di ogni file si leggono solo testa e coda (64 KB), con cache per (percorso, dimensione, mtime). Nuova scansione al cambio di cartella, con ⟳, e ogni 5 s solo con la sezione aperta. |
| Dove | Sezione **SESSIONI** in fondo alla colonna dell'albero (≤ 40 % dell'altezza), gruppi per agente comprimibili, sezione intera comprimibile. |
| Click | Sessione già in un pane → fuoco a quel pane; altrimenti nuovo pane che la riprende, nella cartella della sessione. |
| Tasto destro | Riprendi · Fork · Vai al terminale · Sposta nel gruppo ▸ · Togli dal gruppo · Copia id · Elimina sessione. |
| Eliminazione | Con conferma nel popup del tema. Claude Code: il `.jsonl` e la cartella omonima dei subagent; Codex: il file rollout. Rifiutata (avviso) se la sessione è attiva o aperta in un pane. Il nome del file deve corrispondere all'id (Claude) o essere un `rollout-*.jsonl` (Codex). |
| Gruppi | Creati dall'utente, per cartella del workspace, in `%APPDATA%\spritzer\sessions.json` (`{"v":1,"folders":{"<cartella in minuscolo>":{"groups":[{"name":…,"sessions":["claude:<id>",…]}]}}}`). Modello in `src/entity/session_groups.rs`, disco in `src/boundary/system/session_groups.rs`. Sotto-intestazioni comprimibili prima delle sessioni senza gruppo; tasto destro sull'intestazione: Rinomina · Elimina gruppo (le sessioni tornano senza gruppo). Lo stato aperto/chiuso dei gruppi non si salva. |
| Pane ripreso al riavvio | `Program::Resume` si salva in `layout.json`: al riavvio riprende la stessa sessione. Un **fork** si salva come agente semplice (rilanciarlo creerebbe un nuovo fork a ogni avvio). |
| Formati non documentati | Se un record cambia nome si perde solo il titolo (si ricade sul primo messaggio o sull'id); se `sessions\<pid>.json` sparisce si perde solo il pallino «attiva». |
