# Studio: skill di spritzer incorporate nell'exe e iniettate all'avvio degli agenti

Data: 2026-12-12. Esito: **fattibile**, con due strade distinte (plugin di sessione per Claude Code
oggi; estensione MCP Skills come meccanismo universale). Fonti ufficiali verificate in questa data,
riportate in fondo. Nessuna implementazione: questo documento prepara la voce «Skill per tipo di
documento» di [FEATURES.md](../../features/FEATURES.md).

## Il problema

Spritzer avvia Claude Code e Codex nelle sue pane ([`Program::command_line`](../../src/control/workspace.rs),
[`agent_command`](../../src/boundary/system/programs.rs)). Si vuole che, all'avvio, l'agente riceva le
**skill proprie di spritzer** (formato `SKILL.md` dello standard
[agentskills.io](https://agentskills.io), lo stesso usato da Claude Code, Codex e ChatGPT), con tre
vincoli già scritti in `features/FEATURES.md`:

1. solo per quella sessione;
2. **nulla scritto nel progetto** dell'utente (niente `.claude/`, niente `AGENTS.md` toccati);
3. **nulla scritto nella configurazione dell'agente** dell'utente (`~/.claude`, `~/.codex`).

«Presenti nell'exe»: i contenuti delle skill vengono compilati dentro `spritzer.exe`
(`include_str!`), così la libreria viaggia con l'app, senza file esterni da distribuire.

## Come le skill stanno nell'exe

Un modulo `entity::skills` con un registro statico:

```rust
pub struct Skill { pub id: &'static str, pub name: &'static str, pub description: &'static str,
                   pub files: &'static [(&'static str, &'static str)] } // (percorso relativo, contenuto)
```

dove ogni file è un `include_str!("../../skills/<tipo>/SKILL.md")` e simili. Una cartella
`skills/` del repository resta la sorgente dei contenuti, compilata dentro l'eseguibile
(decine di KB: il binario release è già 22,88 MB, il costo è trascurabile). La cartella
`%LOCALAPPDATA%\spritzer\skills\` prevista in `features/FEATURES.md` resta per le skill **personali**
dell'utente; le due sorgenti si materializzano nello stesso posto all'avvio.

## Strade valutate

| Strada | Pro | Contro | Esito |
|---|---|---|---|
| **A. Plugin di sessione** (`claude --plugin-dir <set>`) | flag ufficiale, solo per la sessione, nulla nel progetto né in `~/.claude`; un plugin è una cartella con `.claude-plugin/plugin.json` (obbligatorio solo `name`) e `skills/<nome>/SKILL.md`; ripetibile, accetta anche una cartella di plugin (v2.1.265+) | serve materializzare la cartella su disco a ogni avvio; un'organizzazione può disattivare il flag (`disableSideloadFlags`); le skill appaiono col prefisso `/set:skill` | **scelta per Claude Code** |
| **B. `claude --add-dir <cartella>`** | carica `.claude/skills/` della cartella indicata per la sola sessione | concede all'agente anche l'**accesso ai file** di quella cartella; è pensato per directory di lavoro, non per distribuire skill | ripiego |
| **C. Skills over MCP** (estensione `io.modelcontextprotocol/skills`, SEP-2640 Final) | **nessun file su disco**: il server MCP di spritzer già esistente serve le skill dall'exe; meccanismo unico per ogni agente che adotta l'estensione; funziona anche con `--mcp-config` per sessione | supporto client ancora giovane: Claude Code ≥ 2.1.331 (beta pubblica), spento di default per Team/Enterprise con login claude.ai (`disableDirectMcpSkills`); Codex da verificare; i file serviti devono avere digest/size coerenti | **scelta come fase 2** (universale) |
| **D. Cartelle native per agente** (`.agents/skills`, `~/.codex/skills`, `.opencode/skills`, `~/.gemini/skills`…) | semplice, niente flag | sono posizioni fisse lette da progetto/home utente: scriverci = violare i vincoli 2 e 3; nessun agente offre un flag «skill dir per sessione» (Codex: `--config` sa solo *disabilitare* skill) | scartata |
| **E. Redirect della home** (`HOME`/`USERPROFILE` del processo figlio) | farebbe leggere le skill da una cartella temporanea | perde anche la configurazione e l'**autenticazione** dell'agente (`~/.codex/auth.json`, `~/.claude.json`): fragile, da ripiegare solo con junction e copie | scartata |
| **F. `--append-system-prompt-file`** (Claude Code) | funziona ovunque, zero preparazione | non è una skill: il testo carica sempre, non su richiesta, e non compare nel menu `/`; non c'è l'equivalente per Codex | ripiego minimale, non equivalente |

## Il dettaglio per agente (verificato il 2026-12-12)

| Agente | Iniezione per sessione | Note |
|---|---|---|
| Claude Code | `--plugin-dir` (A) · `--add-dir` (B) · MCP Skills (C, ≥ 2.1.331) | plugin minimo: `.claude-plugin/plugin.json` + `skills/` alla radice; un `--plugin-dir` può puntare a una cartella di plugin (un set = un plugin); il plugin di sessione appare come `<name>@inline` |
| Codex CLI | niente per le cartelle skill; MCP Skills **da verificare** | legge `.agents/skills` (cwd→radice repo), `$HOME/.agents/skills`, `/etc/codex/skills`; `codex --config` serve solo a disabilitare (`[[skills.config]]`); il `[mcp_servers.spritzer]` già scritto da `spritzer.exe mcp install` può ospitare l'estensione, se il CLI la supporta |
| ChatGPT (app/web) | skills importate dall'MCP server (parziale) | conferma che la strada C è lo standard di fatto che si sta affermando |
| opencode | nessun flag per sessione; `.opencode/skills` e `~/.config/opencode/skills`; MCP Skills non ancora nella matrice client | il formato `SKILL.md` è lo stesso (agentskills.io), quindi le skill restano riusabili in futuro |
| altri (Gemini CLI, ecc.) | cartelle skill proprie, niente flag per sessione | coperti solo quando adotteranno l'estensione MCP Skills |

Nota: lo standard agentskills.io garantisce che **una sola libreria `SKILL.md`** valga per tutti gli
agenti; cambia solo il veicolo con cui arriva alla sessione.

## Come si aggancia in spritzer

- **Materializzazione** (fase A): un nuovo modulo `boundary::system::skills` scrive il set scelto in
  `%LOCALAPPDATA%\spritzer\skills\<set>\` (idempotente, riscritto a ogni avvio: `.claude-plugin/plugin.json`
  generato + `skills/<nome>/SKILL.md` e file di supporto). Niente pulizia: decine di KB che
  rappresentano la libreria corrente.
- **Riga di comando**: `Program::command_line` (src/control/workspace.rs:85) / `agent_command`
  (src/boundary/system/programs.rs:151) aggiungono `--plugin-dir <percorso>` quando la voce
  avviata porta un set di skill; va gestito il quoting con `quote_arg` già esistente.
- **Launcher** (`Ctrl+B Spazio`, src/boundary/ui/launcher.rs): voci «agente + set di skill»; i
  template `[[templates]]` già permettono in via manuale `command = "claude --plugin-dir …"`, ma la
  scelta di un set deve essere di prima classe (con la proposta automatica per tipo di file già in
  `features/FEATURES.md`).
- **MCP** (fase C): in `src/boundary/cli/mcp.rs` si aggiungono i metodi `skills/list`, `skills/get`
  e `resources/read` per URI `skill://spritzer/<nome>/…`, e la dichiarazione
  `capabilities.extensions."io.modelcontextprotocol/skills"` (più `resources`); i digest SHA-256 si
  calcolano una volta all'avvio (contenuti statici nell'exe, quindi banale). La sessione riceve il
  server col già esistente `--mcp-config` (Claude Code) o `--config` (Codex), o per la registrazione
  permanente `spritzer.exe mcp install`.

## Costi e rischi

- Peso dell'exe: contenuti di testo, decine di KB — irrilevante rispetto ai 22,88 MB attuali.
- `--plugin-dir` può essere disattivato da managed settings (`disableSideloadFlags`): caso
  aziendale, accettabile; c'è sempre il ripiego B o F.
- MCP Skills è beta e con vincoli di piano (`disableDirectMcpSkills` spento di default su
  Team/Enterprise con login claude.ai): va bene come meccanismo aggiuntivo, non come unico.
- Il prefisso `/set:skill` dei plugin di sessione è un dettaglio cosmetico, anzi coerente con la
  scelta di un set.

## Raccomandazione

1. **Fase 1 — Claude Code subito**: skill nell'exe (includendo la libreria personale
   `%LOCALAPPDATA%\spritzer\skills\`) materializzate come plugin di sessione e avviate con
   `--plugin-dir`; copre il caso principale e ricalca la voce già in `features/FEATURES.md`.
2. **Fase 2 — universale**: estendere `spritzer.exe mcp` con l'estensione Skills over MCP: stesso
   contenuto, zero file su disco, un solo meccanismo per ogni agente che la supporta.
3. **Codex**: prima di implementare, provare a mano se il CLI legge le skill dall'MCP (la voce
   «da verificare» in `features/FEATURES.md`); altrimenti Codex resta scoperto finché non adotta l'estensione,
   e nel frattempo vale solo il plugin materializzato se un giorno aggiungerà un flag per sessione.

## Riferimenti (verificati il 2026-12-12)

- Claude Code, CLI reference (`--plugin-dir`, `--add-dir`, `--mcp-config`):
  code.claude.com/docs/en/cli-reference
- Claude Code, skills (posizioni, plugin, «Skills from MCP servers»): code.claude.com/docs/en/skills
- Claude Code, plugin (schema `plugin.json`, plugin di sessione, `disableSideloadFlags`):
  code.claude.com/docs/en/plugins/components · /cli-reference · /manifest-reference
- MCP Skills extension (SEP-2640, Final): modelcontextprotocol.io/extensions/skills/overview
- Matrice di supporto client (Skills): modelcontextprotocol.io/extensions/client-matrix
- Codex, build skills (posizioni, `[[skills.config]]`): developers.openai.com/codex/build-skills
