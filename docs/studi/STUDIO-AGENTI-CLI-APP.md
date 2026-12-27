# Studio: agenti CLI e app — superfici, rendering e dati

Data: 2026-12-24. Oggetto: come Claude Code, Codex, opencode e GitHub Copilot CLI esistono
insieme come **CLI/TUI** e come **app** (desktop, web, IDE), come rendono i contenuti nei due
contesti e da dove prendono i dati strutturati/formattati. Ricerca online su fonti primarie:
documentazione ufficiale, changelog e release note, repository e sorgenti aperti, issue
ufficiali. Dove la documentazione non arriva, il documento lo dichiara e usa fonti di terze
parti solo come corroboramento.

Legenda:

- **[UFF]** documentazione ufficiale o changelog/release note ufficiali.
- **[SRC]** codice o repository ufficiale: fatto del codice, non necessariamente contratto
  documentato.
- **[ISSUE]** issue/PR ufficiali: testimonianza o proposta, non garanzia.
- **[TERZE]** analisi indipendenti, usate solo dove manca la fonte primaria.
- **[NON DOC]** dettaglio non documentato pubblicamente (spesso UI closed source).

Versioni osservate il 2026-12-24: Claude Code CLI `2.1.358` e Claude Desktop
`v19.56994.1` (Claude Code incorporato `2.1.355`) ([changelog Claude Code](https://code.claude.com/docs/en/changelog), [changelog Desktop](https://claude.com/docs/cowork/claude-desktop-changelog));
Codex `rust-v0.180.0` del 23 dicembre, sorgente `openai/codex` al commit
[`6d81c1f`](https://github.com/openai/codex/commit/6d81c1ff938eb52a6984cbe0e7f5de7938a2c6c2)
([release](https://github.com/openai/codex/releases/tag/rust-v0.180.0));
opencode `v2.6.7` del 22 dicembre, sorgente `anomalyco/opencode` al commit
[`42fd233`](https://github.com/anomalyco/opencode/commit/42fd2339ef6c5fedfcc767b87d77640ac4a20fa5)
([changelog](https://opencode.ai/changelog));
GitHub Copilot CLI `1.0.129` (changelog 18 dicembre) e GitHub Copilot app `v1.8.0` (15 dicembre)
([changelog CLI](https://github.com/github/copilot-cli/blob/main/changelog.md), [release app](https://github.com/github/app/releases/tag/v1.8.0)).

## Sintesi

1. **Non sono due prodotti separati.** In tutti e quattro i casi esiste un **motore/harness di
   sessione** e esistono **client** diversi: TUI nel terminale, app desktop, web, IDE, SDK. La
   "doppia versione" è quasi sempre lo stesso stato di sessione visto da renderer diversi; in
   alcuni casi (Claude locale, Copilot) la condivisione è tramite file locali, in altri (Codex,
   opencode) tramite un vero protocollo client-server.
2. **Il rendering è locale a ciascun client.** Il motore produce Markdown grezzo, blocchi
   strutturati, eventi tipizzati, diff e metadati; ogni superficie li disegna con la propria
   tecnologia: TUI a celle nel terminale, DOM/webview o UI nativa nell'app. Fanno eccezione i
   "render sites" di Claude Code, dove il motore invia al client un albero di elementi da
   disegnare.
3. **I dati formattati vengono dai transcript/eventi locali**, quasi sempre in formati interni
   non garantiti. Le interfacce stabili o documentate sono altre: hook, status line, SDK,
   stream-json, App Server, API HTTP/SSE, ACP. Per leggere i transcript "grezzi" bisogna
   accettare che il formato cambi tra versioni.
4. **Quattro architetture diverse:**

   | Agente | Motore e condivisione | Protocollo verso i client |
   |---|---|---|
   | Claude Code | Motore Claude Code; CLI/app/VS Code/cloud usano lo stesso motore; transcript locali condivisi in `~/.claude/projects` | Render tree over-the-wire per Desktop/VS Code/mobile; Ink in locale per il terminale; SDK ↔ CLI via stdio |
   | Codex | Codex harness (`codex core`) | Codex App Server: JSON-RPC (senza header `jsonrpc`) su stdio/WebSocket/Unix socket; la TUI stessa ne è un client dal 26/03/2026 |
   | opencode | Server OpenCode condiviso (anche in background); sessioni e stato nel server | API HTTP/JSON + SSE live `/api/event` + WebSocket per PTY; tutti i client usano lo stesso server |
   | GitHub Copilot | Runtime Copilot condiviso (Rust) | SDK JSON-RPC, ACP, AHP (state-first per multi-client), `events.jsonl` locale; CLI/app condividono `session-state` |

## Tabella d'insieme: superfici e condivisione

| Agente | CLI/TUI | App desktop | Altre superfici | Come condividono le sessioni |
|---|---|---|---|---|
| **Claude Code** | `claude`; TUI Ink/React, renderer classico (scrollback) o fullscreen (alternate screen) | Code tab di Claude Desktop (Electron, pagina "desktop page") | Claude Code on the web (`claude.ai/code`, cloud session), app mobile, VS Code/Cursor (webview), plugin JetBrains (esegue la CLI nel terminale), Remote Control | Transcript locali condivisi in `~/.claude/projects`; Desktop ha record UI in `claude-code-sessions/`; `/desktop`, `/resume`, import CLI; cloud session e Remote Control per il multi-dispositivo. **Non** c'è mirroring live automatico tra CLI e Desktop ([UFF](https://code.claude.com/docs/en/desktop#move-a-cli-session-into-desktop)) |
| **Codex** | `codex` (Rust + ratatui), `codex exec`, `codex resume` | Vista Codex della nuova app desktop ChatGPT (ex Codex app) | Estensione VS Code/Cursor/Windsurf, integrazioni JetBrains/Xcode, Codex Cloud, mobile/Remote, SDK TS/Python | Stesso `CODEX_HOME` (default `~/.codex`): rollout JSONL e SQLite condivisi; App Server elenca e riprende thread anche di altre fonti (`cli`, `vscode`, …). Cloud separato ([UFF](https://learn.chatgpt.com/docs/app-server.md)) |
| **opencode** | `opencode` (TypeScript/SolidJS su OpenTUI), `opencode mini`, `opencode run` | App desktop nativa Rust/Rune (da v2.6.0) | OpenCode Web (stesso codice Rune in wasm/WebGPU), mobile come telecomando, VS Code (apre la TUI), `opencode acp`, SDK embedded | Tutti i client parlano con lo stesso server (servizio in background condiviso, `opencode serve`, o server remoto); persistenza nel SQLite del server `opencode.db` ([UFF](https://opencode.ai/docs/cli/), [changelog v2.6.0](https://opencode.ai/changelog/v2.6.0)) |
| **GitHub Copilot** | `copilot` (TUI), `-p`/`--output-format json`, `--acp`, `--headless`/server | GitHub Copilot app (Tauri, macOS/Windows/Linux), "built on Copilot CLI" | VS Code Chat/Agents window (harness Copilot via Microsoft Copilot SDK), Copilot Language Server per IDE, coding agent cloud, cloud sandbox, web/mobile, SDK | CLI e app condividono `~/.copilot/session-state/` e `session-store.db`; l'app importa sessioni CLI solo con "Show Copilot CLI Session" attivo (default Off); VS Code scopre sessioni locali come External; cloud sandbox/AHP per la sessione live multi-client ([UFF](https://docs.github.com/en/copilot/concepts/security-governance-and-network-settings/session-data)) |

## Rendering: la stessa informazione, due tecnologie

| Agente | TUI | App / IDE / web | Cosa cambia |
|---|---|---|---|
| **Claude Code** | **Ink/React**; layout con Box/Text (sottoinsieme di Ink); due renderer: classico e fullscreen virtualizzato con mouse; tabelle >200 righe troncate; diff in dialogo/pannello; immagini solo in alcuni terminali | Desktop **Electron 44/Chromium 152** con "desktop page"; VS Code **webview**; web/mobile. Markdown, code block, card permessi, diff visuale con commenti, Mermaid, LaTeX; Desktop può stile/backdrop/Shader via mods | Il motore espone **render site** (`UserMessage`, `AssistantMessage`, `ToolUse`, `ToolResult`, …) e un albero di elementi (`Box`, `Text`, `Markdown`, `Code`, `Progress`, `Svg`, `Raster`, …). `terminal` è Ink e disegna in locale; `desktop`, `vscode`, `mobile` chiedono il disegno "over the wire". Tabelle di elementi diverse per superficie (es. `terminal` non ha `Svg`; Desktop ha `Shader`/`Client`) ([SRC `claude-code.d.ts`](https://github.com/anthropics/claude-code/blob/main/mods/types/claude-code.d.ts), [UFF mods](https://code.claude.com/docs/en/plugins/mods/reference#render-sites)) |
| **Codex** | **Rust + ratatui/crossterm**; Markdown con `pulldown-cmark`, sintassi `syntect`/`two-face`, diff `diffy`; tabelle adattive, task list, Mermaid, temi `.tmTheme`; streaming incrementale e cache | App desktop/IDE **closed source**: stessi item/delta tipizzati dal Codex App Server, UI nativa non documentata; Cloud: worker con App Server nel container, browser ↔ backend HTTP/SSE | Dal 26/03/2026 (v0.117.0) **anche la TUI è un client dell'App Server** (embedded, daemon locale, remoto o Cloud). Riceve `ServerNotification`/`ServerRequest`, converte `ThreadItem` in celle di transcript e usa `thread/turns/list` + `thread/items/list` per la cronologia ([UFF App Server](https://learn.chatgpt.com/docs/app-server.md), [SRC tui](https://github.com/openai/codex/blob/6d81c1ff938eb52a6984cbe0e7f5de7938a2c6c2/codex-rs/tui/src/app_server_session/history.rs)) |
| **opencode** | **OpenTUI** (core Zig, binding TypeScript/SolidJS): componente `<markdown>` nativo CommonMark/GFM, `<diff>` unified/split, Tree-sitter, card tool, prompt permessi | **Rust + Rune** (da v2.6.0): crate `session-view`, `rune-markdown`, `opencode-code-view` virtualizzato; Mermaid, `genui`, card tool richiudibili, dock permessi; Web = stesso codice compilato wasm32/WebGPU | Il server serve **dati e Markdown grezzo**, non HTML/ANSI. Il rendering è interamente client-side; TUI e Desktop condividono il protocollo (REST+SSE) ma **non il codice di rendering** ([SRC `session-view`](https://github.com/anomalyco/opencode/blob/42fd2339ef6c5fedfcc767b87d77640ac4a20fa5/packages/desktop/crates/session-view/src/lib.rs), [SRC TUI](https://github.com/anomalyco/opencode/blob/42fd2339ef6c5fedfcc767b87d77640ac4a20fa5/packages/tui/src/routes/session/message-parts.tsx)) |
| **GitHub Copilot** | Renderer React/Yoga a celle (derivato da Ink, ma compositor proprio), alternate screen, Markdown in celle, syntax highlighting, immagini dove il terminale lo consente ([TERZE](https://github.com/LukasParke/tui-patterns/blob/main/copilot-cli/index.md), [changelog](https://github.com/github/copilot-cli/blob/main/changelog.md)) | App **Tauri + webview** con UI React e backend Rust (runtime Rust nativo dalla v1.4.0): DOM HTML, Markdown, Mermaid, grafici, canvas, MCP Apps; VS Code: content part DOM, Markdown `marked`, code block con editor, reasoning/tool collassabili | Stesso runtime/eventi, presentazione diversa: celle nel terminale vs DOM arricchito nell'app; VS Code usa l'SDK Microsoft Copilot dentro l'Agent Host e riceve stato AHP. Il renderer del language server/ACP è del client ([SRC VS Code](https://github.com/microsoft/vscode/blob/main/src/vs/workbench/contrib/chat/browser/widget/chatContentParts/chatContentParts.ts)) |

## Da dove arrivano i dati formattati

| Agente | Deposito locale | Formato e contenuto | Interfacce ufficiali per leggere dati strutturati | Stato del formato |
|---|---|---|---|---|
| **Claude Code** | `~/.claude/projects/<cwd codificato>/<sessionId>.jsonl` (o `CLAUDE_CONFIG_DIR`); subagent in `<sessionId>/subagents/`, output grandi in `tool-results/` | JSONL: messaggi `user`/`assistant`, blocchi API Messages (`text`, `thinking`, `tool_use`, `tool_result`), `toolUseResult`/`structuredPatch`, uso token, modello, metadati (`uuid`, `parentUuid`, `isSidechain`, …) | `claude -p --output-format json\|stream-json`; Agent SDK (`listSessions`, `getSessionMessages`, `SessionStore`); hook JSON su stdin/HTTP; status line JSON su stdin; `/export` | **Interno e instabile**: Anthropic dice esplicitamente che il formato JSONL cambia tra versioni e che per dati solidi si usano export/SDK ([UFF sessions](https://code.claude.com/docs/en/sessions#where-transcripts-are-stored)); i dettagli dei campi sono in parte da reverse engineering |
| **Codex** | `$CODEX_HOME/sessions/YYYY/MM/DD/rollout-*.jsonl`, `archived_sessions`, rollout freddi compressi `.jsonl.zst`; SQLite `state_5.sqlite`, `thread_history_1.sqlite`, `images_1.sqlite` | JSONL con `session_meta`, `response_item`, `event_msg` (es. `token_count`, `user_message`), `turn_context`, `compacted`, `token_usage_record`; SQLite = indice/metadati e cronologia paginata | **Codex App Server** JSON-RPC (`initialize`, `thread/*`, `turn/*`, `item/*` started/delta/completed, richieste di approvazione); SDK TS/Python che avviano l'App Server | Formato rollout **non documentato** nella guida utente, ma **sorgente aperto** (`openai/codex`) e specificato dal codice; App Server dichiarato sperimentale |
| **opencode** | `~/.local/share/opencode/opencode.db` (o `XDG_DATA_HOME`/`OPENCODE_DB`); storage JSON `storage/` storico | SQLite (33 tabelle, 80 migrazioni): `session_v2`, `session_message`, `session_part` (parti `text`/`reasoning`/`tool`), `session_inbox`, `event`/`event_sequence`; tabelle V1 `session`/`message`/`part` restano dopo upgrade | API HTTP/JSON + SSE `/api/event` (e log SSE sperimentale per sessione), OpenAPI 3.1; SDK embedded; plugin server/TUI/GUI; export Markdown/JSON | Schema **non documentato ufficialmente**, ma **sorgente aperto** (`anomalyco/opencode`); migrazioni forward-only; il server è la fonte di verità |
| **GitHub Copilot** | `~/.copilot/session-state/<id>/events.jsonl` (più `workspace.yaml`, `checkpoints/`, `plan.md`, `files/`); `session-store.db` SQLite indice/FTS; app: `data.db` | JSONL con envelope `{id,parentId,timestamp,type,data}`; eventi `session.start`, `user.message`, `assistant.message`, `tool.execution_*`, `session.usage_record`, `session.shutdown`, permessi, subagent, compattazioni; ~159 tipi nello schema interno (83 ephemeral) | SDK JSON-RPC (`listSessions`, `getEvents`, streaming), CLI `-p --output-format json`, server ACP, hook di lifecycle, OpenTelemetry | `events.jsonl` **non è un'API ufficiale stabile** (feature request #3551 aperta); envelope ed eventi principali sono documentati dall'SDK "streaming events"; dettagli completi da teardown di terze parti |

## 1. Claude Code

**Superfici.** CLI/TUI, Code tab di Claude Desktop (macOS/Windows/Linux beta), Claude Code on the
web (`claude.ai/code`, cloud session), app mobile (client per cloud e Remote Control), VS Code /
Cursor (chat panel in webview), plugin JetBrains (lancia la CLI nel terminale), Remote Control
(web/mobile come client di una sessione locale). Claude Desktop non è un'app separata: è la
Code tab dell'app Claude; incorpora una **propria copia** del binario Claude Code, con versione
che può differire dalla CLI ([UFF](https://code.claude.com/docs/en/desktop#claude-code-version-in-the-code-tab)).

**Rendering.** La TUI è Ink/React; il renderer classico usa lo scrollback nativo, il fullscreen
è research preview su alternate screen con virtualizzazione, mouse, ricerca nel transcript e
pannelli. Desktop è Electron 44/Chromium 152 e riceve il disegno dalla "desktop page"; VS Code
è una webview. I tipi ufficiali dei mods dicono esplicitamente che `terminal` è Ink e disegna
l'intero albero, mentre `desktop`/`vscode`/`mobile` chiedono il disegno "over the wire"; ogni
superficie ha una tabella di elementi diversi (Desktop può usare `Svg`, `Shader`, `Client`;
terminale no) ([SRC](https://github.com/anthropics/claude-code/blob/main/mods/types/claude-code.d.ts),
[UFF mods](https://code.claude.com/docs/en/plugins/mods/reference#render-sites)). Desktop e VS Code
rendono Mermaid/LaTeX; il terminale no (non documentato). Il protocollo wire completo tra
motore e Desktop/VS Code/mobile è **[NON DOC]**.

**Dati.** Transcript JSONL in `~/.claude/projects/`; il motore arricchisce i risultati dei tool
con output strutturati (`toolUseResult`, es. `structuredPatch` per Edit); per i dati leggibili da
script sono ufficiali `stream-json`, l'Agent SDK (che lancia la CLI come sottoprocesso stdio),
gli hook (con `transcript_path` e `last_assistant_message`) e la status line JSON (limiti,
costo, contesto, modello, sessione) ([UFF status line](https://code.claude.com/docs/en/statusline),
[UFF hooks](https://code.claude.com/docs/en/hooks), [UFF headless](https://code.claude.com/docs/en/headless)).
Le sessioni locali sono condivise su file tra CLI, Desktop, VS Code e SDK; `/desktop` porta una
sessione CLI in Desktop, `/resume` in Desktop continua lo stesso transcript; non c'è mirroring
live automatico tra finestre locali. Cloud session e Remote Control coprono il multi-dispositivo.
ACP non è nativo (adattatore esterno Zed sopra l'Agent SDK; issue ufficiale chiusa "not planned").

## 2. Codex

**Superfici.** CLI/TUI Rust (`codex`, `codex exec`, `codex resume`), app desktop oggi integrata
nella nuova app ChatGPT con vista Codex (ex Codex app, macOS/Windows), estensione IDE VS Code /
Cursor / Windsurf e integrazioni JetBrains/Xcode, Codex Cloud, mobile/Remote, SDK TypeScript e
Python ([UFF](https://learn.chatgpt.com/docs/app-server.md), [HELP](https://help.openai.com/en/articles/20001276-moving-from-the-codex-app-and-chatgpt-app-to-the-new-chatgpt-app)).

**Rendering.** La TUI è un client dell'App Server dal 26 marzo 2026 (v0.117.0): usa
`AppServerTarget` (Embedded/LocalDaemon/Remote/Cloud), riceve `ServerNotification` e
`ServerRequest`, ricostruisce il transcript dai `ThreadItem` e usa la cronologia paginata
(`thread/turns/list`, `thread/items/list`). Disegna con ratatui: Markdown `pulldown-cmark`,
sintassi `syntect`/`two-face`, diff `diffy`, tabelle adattive, Mermaid, temi `.tmTheme`.
L'app desktop e l'estensione IDE sono closed source: ricevono gli stessi item/delta tipizzati
(`agentMessage`, `reasoning`, `commandExecution`, `fileChange`, `mcpToolCall`, `contextCompaction`,
…), richieste di approvazione e diff aggregati; il renderer GUI non è documentato
([UFF App Server](https://learn.chatgpt.com/docs/app-server.md), [BLOG](https://openai.com/index/unlocking-the-codex-harness/)).

**Dati.** Rollout JSONL in `$CODEX_HOME/sessions/YYYY/MM/DD/rollout-*.jsonl` (archivio in
`archived_sessions`, `.jsonl.zst` per i freddi); SQLite `state_5.sqlite` (indice/thread),
`thread_history_1.sqlite` (turni/item paginati), `images_1.sqlite` (immagini esterne). Il
formato JSONL non è documentato nella guida utente ma è nel sorgente aperto; l'App Server è
l'interfaccia pubblica documentata (JSON-RPC con `"jsonrpc":"2.0"` omesso, stdio/WebSocket/Unix
socket; `thread/*`, `turn/*`, notifiche `item/*`, richieste di approvazione) ed è dichiarato
sperimentale/non per produzione. CLI/TUI, app, IDE e SDK condividono lo stesso `CODEX_HOME` e le
API dell'App Server; Cloud resta separato.

## 3. opencode

**Superfici.** CLI/TUI (`opencode`, `mini`, `run`), app desktop nativa **Rust + Rune** (da v2.6.0,
sostituisce Electron/SolidJS), OpenCode Web (stesso codice Rune compilato wasm32/WebGPU), mobile
(telecomando via pairing/OpenTunnel), estensione VS Code (lancia la TUI), `opencode acp` per Zed
e client ACP, SDK embedded ([UFF CLI](https://opencode.ai/docs/cli/), [changelog v2.6.0](https://opencode.ai/changelog/v2.6.0)).

**Rendering.** La TUI è TypeScript/SolidJS su **OpenTUI** (core Zig): componente Markdown
nativo CommonMark/GFM con parsing incrementale, Tree-sitter per il codice, componente diff
unified/split, card dedicate per i tool noti, prompt permessi con diff. Desktop e Web usano
**Rune/Rust**: crate `session-view` (timeline virtualizzata), `rune-markdown`, `opencode-code-view`
(highlight incrementale anche per diff grandi), dock permessi. Il server è Effect `HttpApi` /
OpenAPI 3.1 e trasporta **REST + SSE** (`/api/event`, heartbeat 15 s, coda di 4096 frame per
connessione, live-only con risincronizzazione su `server.connected`); le sessioni stanno nel
server, il rendering è locale a ciascun client. TUI e Desktop **non condividono il codice di
rendering** ([SRC](https://github.com/anomalyco/opencode/blob/42fd2339ef6c5fedfcc767b87d77640ac4a20fa5/packages/desktop/crates/session-view/src/lib.rs)).

**Dati.** SQLite del server `~/.local/share/opencode/opencode.db` (o `XDG_DATA_HOME` /
`OPENCODE_DB`); schema non documentato ufficialmente ma nel sorgente: `session_v2`,
`session_message`, `session_part`, `session_inbox`, `event`/`event_sequence`; tabelle V1
`session`/`message`/`part` conservate dopo upgrade e migrate da `V1Migration`; 80 migrazioni
forward-only. Lo storage JSON `storage/` è storico. Le parti assistant sono `text`, `reasoning`,
`tool`; i tool edit/write/patch producono `metadata.files` con patch unified. API HTTP/SSE,
SDK, plugin server/TUI/GUI e ACP sono le interfacce ufficiali.

## 4. GitHub Copilot CLI e app

**Superfici.** Copilot CLI (TUI interattiva; `-p`/`--output-format json`; `copilot --acp`;
`--headless`/server per SDK; `--cloud`), GitHub Copilot app desktop (Tauri, macOS/Windows/Linux,
"built on Copilot CLI"), VS Code Chat/Agents window (harness Copilot con Microsoft Copilot SDK
nell'Agent Host), Copilot Language Server (LSP/ACP) per altri IDE, coding agent cloud su GitHub
Actions, cloud sandbox, web/mobile, SDK multi-linguaggio e AHP ([UFF superfici](https://docs.github.com/en/copilot/concepts/copilot-surfaces/copilot-cli)).

**Rendering.** CLI: renderer React/Yoga a celle derivato da Ink, schermo alternato, Markdown in
celle, syntax highlighting tree-sitter, immagini dove il terminale lo consente (fonti
[TERZE](https://github.com/LukasParke/tui-patterns/blob/main/copilot-cli/index.md) + changelog
ufficiale). App: Tauri + webview con UI React e backend Rust; dalla v1.4.0 runtime Rust nativo,
non più Node. VS Code: content part DOM nativi, Markdown `marked`, code block con editor,
reasoning/tool collapsible. La condivisione del runtime non implica tool/modelli/permessi
identici tra superfici ([UFF VS Code harness](https://code.visualstudio.com/docs/agents/run/agent-harnesses)).

**Dati.** `~/.copilot/session-state/<id>/events.jsonl` (envelope `{id,parentId,timestamp,type,data}`;
eventi persistiti e ephemeral; `session.start`, `user.message`, `assistant.message`,
`tool.execution_*`, `session.usage_record`, `session.shutdown`, `session.compaction_*`,
`subagent.*`, permessi); `workspace.yaml`; `session-store.db`; `data.db` dell'app. `events.jsonl`
non è ancora un'API documentata stabile (issue #3551 aperta); sono ufficiali SDK JSON-RPC,
`-p --output-format json`, ACP, AHP, hook di lifecycle e OpenTelemetry. CLI e app condividono
`session-state/` e `session-store.db`; l'app importa le sessioni CLI solo con "Show Copilot CLI
Session" attivo (default Off, con filtri e bug noti); VS Code scopre sessioni locali come
"External" osservando `events.jsonl`/`workspace.yaml`; la continuità live multi-client è affidata
a cloud sandbox/AHP.

## Che cosa insegna il confronto

- **Il confine è tra motore e presentazione.** Tutti e quattro separano (più o meno nettamente)
  lo stato/eventi della sessione dal renderer. Il formato "formattato" che i client consumano è
  fatto di Markdown e strutture tipizzate (tool call, diff, reasoning, permessi); non di HTML o
  ANSI, salvo il rendering finale della TUI.
- **La condivisione CLI ↔ app è un problema di sessione, non di rendering.** Claude e Copilot
  condividono file locali e offrono handoff/import; Codex condivide `CODEX_HOME` e un'API
  App Server; opencode condivide il server HTTP/SSE e il database. Solo opencode e Codex hanno
  un protocollo strutturato pensato fin dall'inizio per client multipli; in Claude e Copilot il
  livello strutturato stabile sono SDK/hook/ACP/AHP, non il file di sessione.
- **Per un rendering proprio in Spritzer** (vista conversazione nativa read-only) la strada più
  solida è un modello comune in `entity` alimentato dai transcript/eventi già letti in
  `boundary/system/session_facts/` (Claude JSONL, Codex rollout, opencode SQLite, Copilot
  `events.jsonl`), con adattatori per agente e fallback al file grezzo. I formati sono interni e
  cambiano: servono fixture, lettura tollerante e test di regressione. I protocolli ufficiali
  (Codex App Server, opencode HTTP/SSE, Copilot SDK/ACP, Claude stream-json/Agent SDK) sono più
  stabili ma implicano avviare o collegarsi a un processo/server dell'agente e gestire permessi,
  streaming e versioni. Per un viewer in sola lettura conviene partire dai transcript; per una
  vista live interattiva conviene valutare i protocolli caso per caso.

## Fonti principali

**Claude Code**

- Documentazione: [overview](https://code.claude.com/docs/en/overview), [desktop](https://code.claude.com/docs/en/desktop), [fullscreen](https://code.claude.com/docs/en/fullscreen), [sessions](https://code.claude.com/docs/en/sessions), [sessions/access](https://code.claude.com/docs/en/sessions#access-conversations-from-scripts), [status line](https://code.claude.com/docs/en/statusline), [hooks](https://code.claude.com/docs/en/hooks), [headless](https://code.claude.com/docs/en/headless), [Agent SDK](https://code.claude.com/docs/en/agent-sdk/overview), [cloud](https://code.claude.com/docs/en/claude-code-on-the-web), [Remote Control](https://code.claude.com/docs/en/remote-control), [mods reference](https://code.claude.com/docs/en/plugins/mods/reference#render-sites), [changelog](https://code.claude.com/docs/en/changelog), [changelog Desktop](https://claude.com/docs/cowork/claude-desktop-changelog).
- Sorgenti e dati: [tipi mods `claude-code.d.ts`](https://github.com/anthropics/claude-code/blob/main/mods/types/claude-code.d.ts), [issue ACP #6686](https://github.com/anthropics/claude-code/issues/6686), [data storage Desktop](https://claude.com/docs/third-party/claude-desktop/data-storage).
- Reverse engineering (non ufficiale): [Mekara JSONL schema](https://meksys-dev.github.io/mekara/docs/dependencies/claude-cli/jsonl-schema), [gist samkeen](https://gist.github.com/samkeen/dc6a9771a78d1ecee7eb9ec1307f1b52).

**Codex**

- Documentazione: [App Server](https://learn.chatgpt.com/docs/app-server.md), [CLI](https://learn.chatgpt.com/docs/codex/cli.md), [IDE](https://learn.chatgpt.com/docs/codex/ide.md), [ChatGPT desktop](https://learn.chatgpt.com/docs/app.md), [SDK](https://learn.chatgpt.com/docs/codex-sdk.md), [cloud](https://learn.chatgpt.com/docs/cloud.md), [config/env](https://learn.chatgpt.com/docs/config-file/environment-variables.md), [troubleshooting](https://learn.chatgpt.com/docs/reference/troubleshooting.md), [blog App Server](https://openai.com/index/unlocking-the-codex-harness/), [blog Codex app](https://openai.com/index/introducing-the-codex-app/), [Help Center unione app](https://help.openai.com/en/articles/20001276-moving-from-the-codex-app-and-chatgpt-app-to-the-new-chatgpt-app).
- Sorgente (`openai/codex` @ `6d81c1f`): [TUI Cargo.toml](https://github.com/openai/codex/blob/6d81c1ff938eb52a6984cbe0e7f5de7938a2c6c2/codex-rs/tui/Cargo.toml), [markdown_render.rs](https://github.com/openai/codex/blob/6d81c1ff938eb52a6984cbe0e7f5de7938a2c6c2/codex-rs/tui/src/markdown_render.rs), [diff_render.rs](https://github.com/openai/codex/blob/6d81c1ff938eb52a6984cbe0e7f5de7938a2c6c2/codex-rs/tui/src/diff_render.rs), [history/lib.rs](https://github.com/openai/codex/blob/6d81c1ff938eb52a6984cbe0e7f5de7938a2c6c2/codex-rs/history/src/lib.rs), [protocol.rs](https://github.com/openai/codex/blob/6d81c1ff938eb52a6984cbe0e7f5de7938a2c6c2/codex-rs/protocol/src/protocol.rs), [state/lib.rs](https://github.com/openai/codex/blob/6d81c1ff938eb52a6984cbe0e7f5de7938a2c6c2/codex-rs/state/src/lib.rs), [SDK TS](https://github.com/openai/codex/blob/6d81c1ff938eb52a6984cbe0e7f5de7938a2c6c2/sdk/typescript/README.md).
- Release: [v0.117.0](https://github.com/openai/codex/releases/tag/rust-v0.117.0), [v0.145.0](https://github.com/openai/codex/releases/tag/rust-v0.145.0), [v0.174.0](https://github.com/openai/codex/releases/tag/rust-v0.174.0), [v0.180.0](https://github.com/openai/codex/releases/tag/rust-v0.180.0).

**opencode**

- Documentazione: [intro](https://opencode.ai/docs/), [CLI](https://opencode.ai/docs/cli/), [web/pairing](https://opencode.ai/docs/cli/web/), [ACP](https://opencode.ai/docs/cli/acp/), [troubleshooting](https://opencode.ai/docs/troubleshooting/), [API](https://opencode.ai/docs/build/api/), [client JavaScript](https://opencode.ai/docs/build/client/), [SDK](https://opencode.ai/docs/build/sdk/), [plugin](https://opencode.ai/docs/build/plugins/).
- Changelog: [v2.6.0](https://opencode.ai/changelog/v2.6.0), [v2.6.4](https://opencode.ai/changelog/v2.6.4), [v1.2.0](https://opencode.ai/changelog/v1.2.0), [v1.2.6](https://opencode.ai/changelog/v1.2.6), [v2.4.0](https://opencode.ai/changelog/v2.4.0).
- Sorgente (`anomalyco/opencode` @ `42fd233`): [schema DB](https://github.com/anomalyco/opencode/blob/42fd2339ef6c5fedfcc767b87d77640ac4a20fa5/packages/core/src/database/schema.gen.ts), [session/sql.ts](https://github.com/anomalyco/opencode/blob/42fd2339ef6c5fedfcc767b87d77640ac4a20fa5/packages/core/src/session/sql.ts), [schema messaggi](https://github.com/anomalyco/opencode/blob/42fd2339ef6c5fedfcc767b87d77640ac4a20fa5/packages/schema/src/session-message.ts), [event stream spec](https://github.com/anomalyco/opencode/blob/42fd2339ef6c5fedfcc767b87d77640ac4a20fa5/specs/v2/event-stream-architecture.md), [TUI message-parts](https://github.com/anomalyco/opencode/blob/42fd2339ef6c5fedfcc767b87d77640ac4a20fa5/packages/tui/src/routes/session/message-parts.tsx), [session-view](https://github.com/anomalyco/opencode/blob/42fd2339ef6c5fedfcc767b87d77640ac4a20fa5/packages/desktop/crates/session-view/src/lib.rs), [desktop README](https://github.com/anomalyco/opencode/blob/42fd2339ef6c5fedfcc767b87d77640ac4a20fa5/packages/desktop/README.md).
- Note tecniche: [OpenTUI Markdown](https://opentui.com/docs/components/markdown), [OpenTUI Diff](https://opentui.com/docs/components/diff), [issue TUI Go #2956](https://github.com/anomalyco/opencode/issues/2956), [issue storage JSON #22110](https://github.com/anomalyco/opencode/issues/22110).

**GitHub Copilot**

- Documentazione: [superfici CLI](https://docs.github.com/en/copilot/concepts/copilot-surfaces/copilot-cli), [GitHub Copilot app](https://docs.github.com/en/copilot/concepts/copilot-surfaces/github-copilot-app), [session data](https://docs.github.com/en/copilot/concepts/security-governance-and-network-settings/session-data), [CLI programmatic](https://docs.github.com/en/copilot/reference/copilot-cli-reference/cli-programmatic-reference), [ACP server](https://docs.github.com/en/copilot/reference/copilot-cli-reference/acp-server), [streaming events SDK](https://docs.github.com/en/copilot/how-tos/copilot-sdk/features/streaming-events), [session persistence](https://docs.github.com/en/copilot/how-tos/copilot-sdk/features/session-persistence), [hooks](https://docs.github.com/en/copilot/reference/hooks-reference), [OTel](https://docs.github.com/en/copilot/reference/enterprise-administrators/opentelemetry-reference), [VS Code harness](https://code.visualstudio.com/docs/agents/run/agent-harnesses), [VS Code manage sessions](https://code.visualstudio.com/docs/agents/run/sessions/manage-sessions).
- Release e issue: [changelog CLI](https://github.com/github/copilot-cli/blob/main/changelog.md), [changelog app](https://github.com/github/app/blob/main/changelog.md), [release app v1.0.13](https://github.com/github/app/releases/tag/v1.0.13), [issue events.jsonl #3551](https://github.com/github/copilot-cli/issues/3551), [issue import CLI #3346](https://github.com/github/app/issues/3346), [issue #4992](https://github.com/github/app/issues/4992), [issue #5414](https://github.com/github/copilot-cli/issues/5414).
- Sorgenti e terze parti: [SDK Microsoft Copilot](https://github.com/microsoft/copilot-sdk), [AHP](https://github.com/microsoft/agent-host-protocol), [language server](https://github.com/github/copilot-language-server-release), [VS Code copilotSessionDiscoveryWatchers.ts](https://github.com/microsoft/vscode/blob/main/src/vs/platform/agentHost/node/copilot/copilotSessionDiscoveryWatchers.ts), [doubleagent CLI](https://github.com/seanthegeek/doubleagent/blob/main/research/copilot-cli.md), [doubleagent desktop](https://github.com/seanthegeek/doubleagent/blob/main/research/copilot-desktop.md), [tui-patterns](https://github.com/LukasParke/tui-patterns/blob/main/copilot-cli/index.md), [ccusage Copilot](https://ccusage.com/guide/copilot).
