# herdr-core (`hc` 0.1.23) integration spec for spritzer

Sources: `hc schema` (OpenRPC 1.3.2, saved at `hc-schema.json`), `hc --help` / `hc --skill`, and the
public source at github.com/herdrdev/herdr-core, tag `v0.1.23`: `schema/README.md` (the wire/attach/events
doc), `crates/herdr-core/src/wire.rs`, `attach.rs` (the reference viewer), `paths.rs`, `platform/windows.rs`.
Copies are in `scratchpad/src/`. Everything marked **[verified]** was checked against the running core on
this machine. All experiments were read-only: hello, server.status, terminal.list, templates.list,
machine.list, doc.get on an unused name, events.subscribe, and an attach to a nonexistent `t999` that
failed as expected.

Protocol: JSON-RPC 2.0, **generation 1**, "preview / 0.x". The API only grows: no breaking change happens
within a generation. Every error carries `error.data.kind` (stable) and `error.data.hint`.

---

## 1. Transport (Windows)

### Endpoint
- Named pipe: `\\.\pipe\herdr-core-<USER>-<SESSION>.sock`
  - `<USER>` = `%USERNAME%` with every character that is not ASCII alphanumeric removed
    (`giovanni.balzano` -> `giovannibalzano`).
  - `<SESSION>` = `HC_SESSION` after trimming, or `default`. It must not contain `/ \ : * ? " < > |` or
    control characters, and must not be `.` or `..`.
  - **[verified]** Live pipe: `\\.\pipe\herdr-core-giovannibalzano-default.sock`. A holder pipe sits
    beside it (`...-default.holder.<8hex>.sock`). Clients must never connect to the holder pipe.
- Overrides, in priority order: env `HC_SOCKET` (full endpoint path), then `socket = "..."` in the config,
  then the default above. Maximum path length is 256.
- Config: `%APPDATA%\herdr-core\config.toml`. `XDG_CONFIG_HOME` overrides the config home. The file does
  not exist on this machine yet.
- State: `%LOCALAPPDATA%\herdr-core\<session>\`, overridden by `XDG_STATE_HOME`. It holds `core.json`
  (`{id, name, machine_id}`), `core.lock`, `core.log`, `holder.log`, `terminals.json`, **`docs.json`**,
  and `screens\tN.snap`. Treat this directory as private and read-only. Use the API, not these files.
- **[verified]** A pipe opened as a plain byte stream works. Python `open(r'\\.\pipe\...', 'r+b')` spoke
  plain JSON lines successfully. From Rust, use `CreateFileW` on the pipe, or
  `tokio::net::windows::named_pipe::ClientOptions`.

### `hc connect` (stdin/stdout)
- `hc connect [--session S] [--json]` speaks **exactly the same protocol** over stdin/stdout. That
  includes plain mode, the `hello framed` switch, and binary frames. **[verified]** for both modes.
- It finds the endpoint by the rules above and **starts the core if it is not running** (the client
  uses `connect_or_start`). This is also how remote access works: `ssh box hc connect`, or a WSL `via`.
- **herdr-app (the official GUI, 0.1.21, installed here) uses `hc connect` as a subprocess.** Its binary
  contains "cannot run `hc connect`: is herdr-core installed?" and sends
  `{"jsonrpc":"2.0","id":0,"method":"hello","params":{"framed":true}}`. It advertises the feature
  `size_control`.
- Recommendation for spritzer:
  - Primary path: spawn `hc.exe connect` with `CREATE_NO_WINDOW` and piped stdio. You get auto-start,
    session handling and remote/WSL support for free, and the cost is one extra small process.
  - Optional fast path: connect to the pipe directly. If the pipe is missing, run `hc server start`
    (or fall back to `hc connect`) and retry.
  - Locate `hc.exe` on `PATH`, falling back to `%LOCALAPPDATA%\Programs\herdr-core\hc.exe`.
- Notes from `hc --skill`:
  - On Windows, `hc server status` never starts a core.
  - Never stop or restart the user's core. It is shared with herdr-app and the user's agents.
  - Tests should use their own `HC_SESSION`, for example `HC_SESSION=spritzer-test`, which gives a
    separate pipe and state directory.

---

## 2. Handshake and framing

### `hello` (must be the first message, sent in plain mode as one JSON line terminated by `\n`)
Params (all optional):

| param | type | meaning |
|---|---|---|
| `generation` | int\|null | protocol generation you speak (send `1`). A mismatch returns error kind `unsupported_generation`. |
| `framed` | bool | switch to framed mode **after** the reply |
| `features` | string[] | features of a client/core dialing in. herdr-app sends `size_control`. |
| `core` | `CoreInfo{id,name}`\|null | only for core-to-core links. Do not send. |
| `calls_you` | string\|null | only for core-to-core links. Do not send. |

Result `HelloResult`:

| field | type |
|---|---|
| `core` | `{id, name}` |
| `features` | string[] |
| `framed` | bool |
| `generation` | int |
| `methods` | string[] |
| `version` | string |
| `keeps_running_after_logout` | bool\|null |
| `logout_linger_user` | string\|null |
| `login_session` | `LoginSession`\|null |

**[verified]** reply:

```
{"id":1,"jsonrpc":"2.0","result":{"core":{"id":"f364ff…","name":"napglgnkxz3fp3f"},
 "features":["framed","attach","events","status","shell","resize_notifications","automatic_input",
 "restart_environment","put_chunks"],"framed":true,"generation":1,...,"methods":[...36 methods...],"version":"0.1.23"}}
```

The hello **reply is still a plain `\n`-terminated JSON line**. Framed mode starts with the next byte in
each direction.

### Plain mode
One JSON-RPC message per line. Every method except `terminal.attach` and `terminal.put_*` works.
Attach fails with `-32000`, kind `needs_framed` **[verified]**. After `events.subscribe` in plain mode,
the connection carries **only** notifications. Use a second connection, or use framed mode.

### Framed mode (wire.rs)
Every frame has this layout:

```
[channel: u32 LE][kind: u8][len: u32 LE][payload: len bytes]
```

The header is 9 bytes. The payload is at most 16 MiB. A larger payload is an error and the connection
drops.

| kind | name | payload / direction |
|---|---|---|
| 0 | `DATA` | channel 0: one JSON-RPC message (no newline needed). Stream channels: raw terminal bytes. Events channel: JSON lines. Both directions. |
| 1 | `CREDIT` | u32 LE: bytes the receiver consumed (viewer to core) |
| 2 | `CLOSE` | channel over. From the core: a JSON reason. From the client: empty. |
| 3 | `RESIZE` | u16 LE cols, u16 LE rows. Viewer to core, and core to observer when the observer opted in. |
| 4 | `FOCUS` | 1 byte: `1` gained focus, `0` lost it (viewer to core) |
| 5 | `FACTS` | JSON `Display` (viewer to core) |
| 6 | `AUTOMATIC_INPUT` | terminal-generated reply bytes (viewer to core). Use only if negotiated. |

- Channel 0 carries JSON-RPC in both directions. Calls run concurrently, so match responses by `id`.
- The core allocates channel numbers starting at 1, one per connection, for attach streams and event
  subscriptions.
- Control frames (channel 0, CLOSE) always go before stream data. A stalled stream never blocks channel
  0 or other streams.
- The core drops a connection whose unread replies exceed 64 MiB.
- **[verified]** In framed mode, `server.status` on ch0 returned its reply on ch0.
  `events.subscribe` returned `{"channel":1,"seq":180,"terminals":[...]}`, followed by
  `ch=1 kind=0 {"jsonrpc":"2.0","method":"heartbeat","params":{"seq":180}}\n` 15 s later.
- A plain JSON line sent after the switch is silently misparsed as a frame header. There is no error, so
  the client simply hangs.

**Design for spritzer:** use one framed connection per window or process. Channel 0 handles RPC, one
channel per attached pane, and one events channel.

---

## 3. Listing and creating terminals

### `terminal.list`
- Params: `all?: bool` (include finished), `labels?: {k: v}` (AND filter).
- Result `ListResult`:
  - `terminals: Terminal[]`: local terminals first, then each connected machine's (`machine/t7`).
  - `hidden_finished: int`
  - `machines: MachineView[]`

### `Terminal` record (also returned by `terminal.get`, `kill`, `label`, `keep`, and events)

| field | type / meaning |
|---|---|
| `address` | e.g. `t7` or `rohan/t7`. Stable forever on that core. |
| `state` | `"live"` or `"finished"` |
| `name` | null or a name (1-32 chars, `[a-z0-9-_.]`) |
| `title` | OSC title |
| `argv` | string[] |
| `cwd` | launch folder |
| `cols`, `rows` | current grid |
| `created_ms`, `finished_ms` | epoch ms |
| `pid` | int\|null |
| `exit_code`, `signal` | int\|null |
| `reason` | `exited`, `killed`, `server_stop`, `host_shutdown`, `holder_lost`, `stopped_by_restart`, `signaled`, `spawn_pending` |
| `foreground` | `{pid, name, argv, cwd}` or null. This is the **current** process and folder, updated about every 0.5 s. |
| `status` | `Status` or null (see section 5) |
| `records` | map of `Status` by id (other OSC 7501 records) |
| `reported` | bool: has ever sent OSC 7501 |
| `status_ms` | int\|null |
| `turn` | int: increments each time the status leaves `working` |
| `labels` | `{string: string}` |
| `parent` | address\|null |
| `template` | string\|null |
| `identity` | e.g. `"ghostty 1.3.2-dev"` (TERM_PROGRAM, fixed at start) |
| `keep` | bool |
| `notify` | bool |
| `rm` | bool |
| `die_with_parent` | bool |
| `screen` | `"exact"` or `"inexact"` |
| `first_message` | `{sent, reason?, started?, turn?}` or null |
| `submit`, `stop`, `paste_gap_ms` | template overrides |

**[verified]** sample: `t4 live 200x120 status={'app':'claude-code','state':'done'}`, with labels
`herdr.seen`, `herdr.space`, `herdr.tab`, `where`. These labels belong to herdr-app, which manages all 7
current live terminals here.

### `terminal.run` (create)

| param | type | meaning |
|---|---|---|
| `argv` | string[] | program and args, or `[templateName, task...]` |
| `line` | string | shell line instead of argv (Windows: `%COMSPEC% /d /s /c`) |
| *(neither `argv` nor `line`)* | | the machine's own shell. On this machine that is pwsh with a prompt hook. |
| `cwd` | string\|null | through the API, defaults to the **core's** cwd. Always pass it. |
| `env` | `{k: v}` | overrides on top of the core's environment |
| `size` | `{cols, rows}` (`InitialSize`, both ≥1) | **pass the pane size.** Default is the headless 200x120. |
| `display` | `{fg, bg, cursor: "#rrggbb", cell: [w, h] px}` | answers color and cell-size queries from the start |
| `labels` | `{k: v}` | e.g. `spritzer.pane=<id>` |
| `name` | string\|null | unique among live terminals; error kind `name_taken` |
| `on` | machine name | result address becomes `machine/tN` |
| `parent` | string\|null | |
| `no_parent` | bool | |
| `no_notify` | bool | |
| `outlive_parent` | bool | |
| `keep` | bool | recover in place after loss |
| `rm` | bool | remove the record once it exits |
| `wait` | bool | do NOT set from a GUI; it blocks until the program is not working |
| `timeout` | number | |
| `caller` | string\|null | |
| `die_with_parent` | bool | ignored |

Result `RunResult` = the `Terminal` fields plus `output?`, `wait?` and `first_message?`. The **`address`**
(`"t13"`) is the handle for everything else. Errors: `invalid_params`, `name_taken`, `spawn_failed`,
`unavailable`, `invalid_template`, `not_found`, `machine_unknown`, `config`.

GUI recipe:

```
terminal.run {argv?, cwd, size: {cols, rows}, display, labels: {"spritzer.pane": id}, no_parent: true, keep?: true}
```

then `terminal.attach`.

Terminal environment: `TERM=xterm-256color`, `COLORTERM=truecolor`, `TERM_PROGRAM=ghostty`, XTVERSION set
to the bundled Ghostty version. On Windows, programs run under **ConPTY**: the core bundles a `conpty`
folder next to `hc.exe`.

---

## 4. Attach (framed only)

### `terminal.attach`

| param | type | meaning |
|---|---|---|
| `terminal`* | string | |
| `cols`*, `rows`* | int | the viewer's size in cells |
| `display` | `Display {fg?, bg?, cursor?: "#rrggbb", cell?: [w, h]}` | the viewer's colors and cell size, used to answer the program's queries |
| `history` | int, default 0 | scrollback lines to paint first (main screen only) |
| `observe` | bool | watch only: never types or resizes |
| `resize_notifications` | bool | observers: receive RESIZE before replacement paints |
| `resumed` | bool | reattaching after a dropped line: set the size only once active again |
| `caller` | string | never attach a terminal to itself. Error `refused` covers self-attach. |

Errors: `not_found`, `machine_unknown`, `finished`, `unavailable` (lost, or `spawn_pending`; retry after
`restarted`), `needs_framed`.

Result `AttachResult`:

| field | type / meaning |
|---|---|
| `channel` | u32: the stream channel |
| `terminal` | `Terminal` |
| `automatic_input` | bool |
| `resize_notifications` | bool |

### Output (core to viewer, on `channel`)
- `DATA` frames carry **raw bytes, not base64**, in chunks of at most 16 KiB.
- The core sends the attach reply on ch0 before any stream frame.
- The first bytes are a **first paint** synthesized by the core's own Ghostty VT. It contains:
  - the current screen,
  - `history` lines of scrollback,
  - the latest status report and title,
  - `CSI ?9001h` or `CSI ?9001l` (whether the program asked for win32-input-mode).

  Feed it straight into libghostty-vt.
- After the first paint, the program's raw output follows, minus terminal queries the core already
  answered.
- **Flow control:**
  - Each stream starts with 256 KiB of credit.
  - After consuming DATA, send `CREDIT` (u32 LE byte count) on the same channel. The reference viewer
    sends one CREDIT per DATA frame.
  - A viewer more than 4 MiB behind gets a fresh repaint instead of the backlog. A repaint starts with
    CAN (0x18).
- **End of stream:** the core sends `CLOSE` with a JSON payload.
  - When the program ends: `{"reason":"exited","exit_code":0,"signal":null}`. Remaining output is flushed
    first.
  - Loss of a kept terminal also closes the stream. Wait for the `restarted` event, then attach again.

### Input (viewer to core, on `channel`)
- **Keys:** `DATA` with raw bytes. The core never encodes keys.
- **ConPTY and win32-input-mode (`?9001`):** if the paint or stream sets `?9001h`, the program (ConPTY)
  wants win32-input-mode key events (`CSI Vk;Sc;Uc;Kd;Cs;Rc _`). Pick one approach:
  - Implement the 9001 encoding. This gives the best fidelity for Windows console apps.
  - Strip it and send plain VT. This is what `hc attach` does: it deletes `\e[?9001h`/`\e[?9001l` from
    the output.
- **Automatic replies** (DA, OSC 10/11/12 color replies, mode 2048, XTGETTCAP, kitty graphics replies
  generated by libghostty-vt):
  - Send them as `AUTOMATIC_INPUT` (kind 6), and only when both `hello.features` contains
    `automatic_input` and `AttachResult.automatic_input == true`. Otherwise use DATA.
  - Tag replies where they are generated, never by inspecting bytes.
  - This matters because DATA counts as human activity: it resets the "draft"/quiet period that delays
    agent sends and notes, and makes this viewer the active one.
- **Resize:** `RESIZE` with u16 LE cols and u16 LE rows. The last *active* viewer sets the PTY size.
  Active means it attached, typed, resized or gained focus.
- **Focus:**
  - Send `FOCUS` `[1]` when the pane gains keyboard focus and `[0]` when it loses it. This picks the
    active viewer.
  - The core forwards `CSI I`/`CSI O` to the program only if the program enabled mode 1004.
- **Display changes** (theme or font change): send `FACTS` with JSON
  `{"fg":"#..","bg":"#..","cursor":"#..","cell":[w,h]}`.
- **Detach:** send `CLOSE` with an empty payload. The core answers with an empty `CLOSE`. Closing the
  connection also detaches every stream on it.
- **Multiple viewers:** multiple viewers are allowed, for example spritzer and herdr-app on the same
  terminal. Only the active one drives size.

### Replay and scrollback
- Replay is provided: the first paint contains the screen plus `history` lines of scrollback.
- `terminal.read {terminal, lines}` returns a text-only screen plus history (`ReadResult {text, how,
  complete, why}`). It is not suitable for rendering.

---

## 5. Agent and program status (OSC 7501)

### Status in the `Terminal` record
- `status: Status|null` is the root record. `Status` has these fields:
  - `state`: `idle` \| `working` \| `done` \| `blocked` \| `error`. It is the program's own word, never
    inferred from the screen.
  - `app`: e.g. `"claude-code"`
  - `msg`
  - `title`
  - `kind`: `permission` \| `question` \| `auth`. Set only when blocked.
  - `progress`: 0-100
- Absent fields are omitted. **[verified]** `{'app':'claude-code','state':'done'}`.
- Related fields: `records` (other ids), `reported`, `status_ms`, `turn`.

### Status inside the attach stream
The first paint includes the latest status report. Live OSC 7501 sequences probably pass through in the
raw stream as well, but do not rely on parsing them. **Use events.**

### `events.subscribe`

| param | type | meaning |
|---|---|---|
| `terminal` | string | only this terminal |
| `children_of` | string | only children of this terminal |
| `labels` | `{k: v}` | only terminals carrying all of these labels |
| `docs` | string[] | names; a trailing `*` is a prefix match. Naming narrows: docs alone give only doc events. |

Result `SubscribeResult`:
- `seq`: events after this sequence number follow.
- `terminals: Terminal[]`: the snapshot.
- `channel`: framed mode only. Events arrive on that channel as DATA frames containing `\n`-terminated
  JSON-RPC notifications, subject to **credit**, so send CREDIT for these bytes too. In plain mode there
  is no channel, and the connection carries only notifications from then on.

### Notifications

```
{"jsonrpc":"2.0","method":"event","params":{"seq":42,"type":"status","terminal":"t7","data":{...}}}
{"jsonrpc":"2.0","method":"heartbeat","params":{"seq":42}}            // every 15 s when idle [verified]
{"jsonrpc":"2.0","method":"missed","params":{"seq":57,"terminals":[...]}}  // fell behind: replace snapshot, drop events with seq <= 57
```

### Event types (`params.type`, `params.data`)

| type | `data` | how to apply it |
|---|---|---|
| `created` | full `Terminal` | add it |
| `lost` | `{reason, exit_code, signal, finished_ms: null}` | kept terminal stays live; clear `pid`/`foreground`. The stream closes; wait for `restarted`. |
| `restarted` | full `Terminal` | replace it, then reattach |
| `keep` | `{keep}` | set `keep` |
| `finished` | `{reason, exit_code, signal, finished_ms}` | set `state` to finished and drop `foreground`. A `status` clear event precedes it. |
| `removed` | `{}` | drop it |
| `status` | `{status, records, reported, status_ms}` | replace fields present. `status` null means cleared. **This is the working/blocked/done indicator.** |
| `turn` | `{turn, state}` | set `turn` (`state` is the word the turn ended on) |
| `title` | `{title}` | set `title` |
| `labels` | `{labels}`, plus `record` (full `Terminal`) when it newly matches your filter | replace labels; add `record` if present |
| `size` | `{cols, rows}` | set both |
| `foreground` | `{pid, name, argv, cwd}` or null | set `foreground` |
| `doc` | `{name, version}`; no `terminal`, `machine` present if remote | call `doc.get` to read the new value |

Rules:
- Subscribe first, then read docs.
- `seq` restarts with each core process. After a reconnect, take a fresh snapshot.
- Terminals on added machines appear as `rohan/t7` in the same stream.

---

## 6. Docs, templates, machines, kill/rm/label/keep

### Documents (layout persistence)
- `doc.get {name, on?}` returns `{value: any|null, version: int}`. A name never written returns
  `{value: null, version: 0}` **[verified]**.
- `doc.set {name, value, version, on?}` returns `{version}`.
  - It is a compare-and-swap on `version` (0 for a new name). A stale version gives error kind
    `conflict`; read again and retry.
  - `value: null` deletes the value but keeps the version.
  - Values are limited to 1 MiB of serialized JSON.
  - Writes persist atomically in `docs.json` and emit a `doc` event.
- Names follow the terminal name rules: 1-32 of `[a-z0-9-_.]`.
- **herdr-app already uses the doc `herdr-app`** (version 17) for its spaces, tabs and pane tree, with
  panes referencing `{"terminal":"t4"}`. Spritzer must use its own name, e.g. `spritzer`, or
  `spritzer.<window>`.
- Watch with `events.subscribe {docs: ["spritzer*"]}` on the events channel, or leave the subscription
  unfiltered.

### Templates
- `templates.list {}` returns `{templates: [{name, description, command, error?}]}`. It is empty here
  **[verified]**.
- Templates are Markdown files in `%APPDATA%\herdr-core\templates\<name>.md`, with frontmatter `name`,
  `description` and `command`.
- To run one: `terminal.run {argv: [templateName, task...]}`. The result has
  `first_message: {sent, reason?, started?, turn?}`.

### Machines
- `machine.list {}` returns `{machines: MachineView[]}`. It is empty here **[verified]**.
- `MachineView` fields:
  - `name`, `host`, `id`, `target`, `via`, `session`, `temporary`, `version`
  - `state`: `connecting` \| `connected` \| `needs_login` \| `unreachable`
  - `since_ms`, `why`, `keeps_running_after_logout`, `logout_linger_user`
- Other machine methods:
  - `machine.add {target?, via?, name?, session?, temporary?}`
  - `machine.connect {machine}`
  - `machine.rename {machine, new_name}`
  - `machine.rm {machine}`
- Remote terminals use the `on` param or `machine/tN` addresses.

### Lifecycle

| method | params | result |
|---|---|---|
| `terminal.kill` | `{terminal, caller?}` | the final `Terminal`. Sends hangup, then terminate, then kill. Errors: `not_found`, `machine_unknown`, `unavailable`. |
| `terminal.rm` | `{terminal}` | `{removed}`. Finished terminals only; error `live` otherwise. |
| `terminal.label` | `{terminal, labels: {k: "v"}}` | `Terminal`. `"k": ""` removes a label. |
| `terminal.keep` | `{terminal, keep: bool}` | `Terminal` |
| `terminal.get` | `{terminal}` | `Terminal` |

Closing a spritzer pane means `terminal.kill` followed by `terminal.rm`. The CLI equivalent is
`hc kill; hc rm`.

### Other methods (agent-oriented; not needed for rendering)
`terminal.send`, `terminal.keys`, `terminal.interrupt`, `terminal.wait`, `terminal.read`,
`terminal.put*`, `machine.exec`, `file.read`, `file.write`, `file.edit`, `server.status`,
`server.stop`, `server.restart`, `rpc.discover`.

---

## 7. Notes and automatic input a GUI should care about

- **Notes:** the core itself *types* text into parent agent terminals.
  - It sends `<hc from="t7 name">…</hc>` notes about children that are blocked, errored or exited.
  - It wraps agent-to-agent `terminal.send` messages in `<hc>` tags.
- **Controlling notes:**
  - To stop the core typing anything on its own, set `notes = false` in `%APPDATA%\herdr-core\config.toml`.
    This is global and also affects the user's agents, so leave it to the user.
  - Per terminal, `terminal.run {no_notify: true}` stops notes going to its parent.
  - `no_parent: true` gives terminals that spritzer creates no parent. GUI-created terminals have no
    parent anyway when `caller` is not sent.
- **Draft hold:**
  - Sends and notes wait while a person has an unfinished draft: up to `draft_wait` (default 60 s) after
    the last human key, otherwise about 3 s of quiet.
  - The core detects human keys through **DATA frames on attach streams**.
  - This is why libghostty-vt's automatic query replies must go as `AUTOMATIC_INPUT` (kind 6). Otherwise
    they look like typing, delay agent deliveries and steal "active viewer" (size) ownership.
  - Related config keys: `notes_quiet` and `draft_wait` (seconds).
- **`observe: true`:** use it for preview or thumbnail panes, so they never type or resize.
- **Never `terminal.send`/`keys`:** do not call these as a substitute for user typing. They paste text
  plus Enter and refuse when the program is `blocked`.
- **Other config keys** (`config.rs`): `detach_key`, `wait_timeout`, `notes`, `notes_quiet`,
  `draft_wait`, `headless` (`"200x120"`), `history_mb`, `restore_screen`, `socket`, `machine_timeout`,
  `shell`.

---

## Surprises and risks
1. **Mode-switch timing:** the hello reply is a plain line, then binary frames start immediately.
   Anything sent as a line after that point is read as a frame header and hangs silently.
2. **ConPTY win32-input-mode (`?9001h`) shows up in paints.** You must either implement 9001 key encoding
   or strip it like `hc attach` does. Otherwise the VT will emit or expect a mode the rest of spritzer
   does not handle.
3. **Shared core with herdr-app:**
   - Every live terminal here belongs to herdr-app (labels `herdr.*`, layout doc `herdr-app`).
   - `terminal.list` returns all of them. Filter by your own labels (`spritzer.*`) or show them
     deliberately.
   - Never write the `herdr-app` doc.
   - Several viewers can attach at once, and the last active one sets the PTY size.
4. **Default size is 200x120 headless.** Always pass `size` on run and `cols`/`rows` on attach.
5. **Credit is mandatory.** Without CREDIT a stream stalls after 256 KiB. This applies to the events
   channel too.
6. **`cwd` defaults to the core's folder** through the API, not spritzer's. Always pass it.
7. **Stream loss:**
   - Streams end on loss of kept terminals and on core restarts or updates (`hc update` restarts the
     core while programs keep running).
   - Handle `CLOSE` reasons plus the `lost`/`restarted` events, then reattach.
   - Pass `resumed: true` when reattaching after a dropped connection.
8. **The protocol is a preview (0.x, generation 1).** Additive changes only, but pin to
   `hello.generation == 1` and check `features`.
