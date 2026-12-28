<p align="center">
  <img src="assets/spritzer-256.png" alt="Spritzer" width="160">
</p>

<h1 align="center">Spritzer</h1>

<p align="center">English · <a href="README.it.md">Italiano</a></p>

Spritzer is a Windows desktop app for people who work with terminals and AI coding agents such as Claude Code and Codex. It puts the terminals, the agents, an editor, a file explorer, SQL, SSH and a debug browser in one window, so you don't juggle five programs to follow what an agent is doing. It is written in Rust and draws its interface with Direct2D, with no webview for the UI.

<p align="center">
  <img src="site/assets/shots/en/window.webp" alt="The Spritzer window with terminals, the agents column and the file explorer" width="900">
</p>

Each section below covers one area of the app and ends with links to the matching pages of the [website guides](https://giovanni1926.github.io/spritzer/en/guide/), which explain it step by step.

## Terminals and agents

Every terminal is a pane with a local ConPTY and a VT emulator (libghostty). Panes split and move like in tmux, with `Ctrl+B` as the prefix.

<p align="center"><img src="site/assets/shots/en/agents.webp" alt="Terminals and agents in split panes" width="800"></p>

- PowerShell, Git Bash and WSL shells, plus Claude Code, Codex, opencode, GitHub Copilot CLI and Antigravity, from the `+` button or the launcher (`Ctrl+B Space`).
- Vertical and horizontal splits, resizing, zoom, swap and renamable pane headers.
- Tabs and workspaces with saved layouts, and terminals you can send to the background.
- Selection and copy, and `Ctrl+click` on the paths and links the shell prints.
- Files dropped on a terminal.

Guides: [terminals](https://giovanni1926.github.io/spritzer/en/guide/terminals.html), [workspaces and tabs](https://giovanni1926.github.io/spritzer/en/guide/workspace.html), [Claude Code and Codex integration](https://giovanni1926.github.io/spritzer/en/guide/agents-integration.html).

## Conversations with agents

A conversation is a chat with an agent inside a pane, in place of the terminal (Ctrl+B g, "New conversation" in the `▾` menu or from the launcher). Each agent uses its own sign-in and its own limits: Spritzer does not merge subscriptions.

<p align="center"><img src="site/assets/shots/en/chat-new.webp" alt="The New conversation screen with the agents, the starting model and the project agents" width="800"></p>

- Agents Claude Code, Codex, GitHub Copilot CLI, opencode and Antigravity, with model, reasoning and permissions that can be changed halfway through a conversation too.
- Commands and skills with `/`, workspace files with `@`, image attachments, queued messages and search in the chat.
- SmallMonk, the monk under the field: cleans up pasted material, flags conflicting requests and unclear references in your prose, marks spelling mistakes and estimates the cost, with limits per message and per session. Prose analysis sends the text to the provider of the agent chosen in the settings.
- Permission, question and plan cards above the field, with `1`, `2`, `3` and `Esc`; "Always allow" applies only to that conversation and "Allow all" skips later permissions in that conversation.
- Project agents in `.spritzer/agents.json` (name, engine, model, reasoning and goal), with trust, switches and delegation, also in parallel: a card with live steps, the delegate's pane, rows in the Agents column, a list of the called agents, permissions reported in the chat and a warning when the same file changes in two places.
- "Open in terminal" resumes the same session and "Back to the conversation" goes back; a conversation can also be resumed from Sessions.
- Messages stay on the computer only, in `%LOCALAPPDATA%\spritzer\chats`, and remain 30 days after the pane is closed; unsent drafts in `chat-drafts.json`.

Guide: [conversations with agents](https://giovanni1926.github.io/spritzer/en/guide/conversations.html).

## The Agents column and usage

Spritzer reads what each agent is doing and shows it next to the terminals, and it reads the agents' local files to show how much of their limits you have used.

<p align="center"><img src="site/assets/shots/en/agents-column.webp" alt="The Agents column with agents and subagents" width="800"></p>

- The state of each agent (working, waiting for input, finished, blocked) as a coloured bar at the top of the pane, a dot and label in the pane header and a dot on the tab, and a taskbar flash when one waits for you.
- Sounds for finished and waiting agents, which you can limit to when the window is not focused.
- A column with the agents of your terminals and conversations and, under each, its subagents and delegations, with a detail view for each.
- A Sessions list to resume (in a conversation too, for Claude Code), fork, rename and group past sessions of Claude Code, Codex, opencode and GitHub Copilot CLI.
- A usage panel (`Ctrl+B u`) with the 5-hour and weekly limits of Claude Code and the usage of Codex, opencode and Copilot CLI, a usage bar for the selected pane and the context breakdown.

<p align="center"><img src="site/assets/shots/en/usage.webp" alt="The usage panel" width="800"></p>

Guides: [agents and the Agents column](https://giovanni1926.github.io/spritzer/en/guide/agents.html), [usage panel](https://giovanni1926.github.io/spritzer/en/guide/usage.html).

## Explorer and editor

<p align="center"><img src="site/assets/shots/en/explorer-editor.webp" alt="The file explorer next to the editor" width="800"></p>

- A file tree that refreshes when agents or other programs change files, with multiple selection, drag and drop, copy, cut and paste.
- Git status and worktrees in the explorer.
- File tabs, split view and detached windows, find and replace, formatting, and a choice of encoding.
- Markdown preview, PDF viewer, image viewers and diffs.

<p align="center"><img src="site/assets/shots/en/markdown-preview.webp" alt="A Markdown file in preview" width="800"></p>

Guides: [the file explorer](https://giovanni1926.github.io/spritzer/en/guide/explorer.html), [editor and Markdown preview](https://giovanni1926.github.io/spritzer/en/guide/editor.html).

## Search

Each workspace has an index of files, text and symbols that updates by itself. Until it is ready, searches still work with a direct scan, only slower.

<p align="center"><img src="site/assets/shots/en/find-file.webp" alt="The find-file popup opened with double Shift" width="800"></p>

- Find a file by fuzzy name with double Shift.
- Find in files, including unsaved ones.
- Definitions and usages with `Ctrl+click`.

Guide: [searching files](https://giovanni1926.github.io/spritzer/en/guide/search.html).

## SQL and `spritzer-sql`

Run queries from `.sql` sheets or throwaway consoles on SQL Server, PostgreSQL, MySQL/MariaDB, Oracle, Snowflake, Databricks, SQLite and generic ODBC.

<p align="center"><img src="site/assets/shots/en/sql.webp" alt="A SQL sheet with results" width="800"></p>

- Saved connections with a test button; passwords go in the Windows Credential Manager and never in `config.toml`.
- Read-only and colored connections, which ask for confirmation before statements that change data.
- A database explorer and a results panel.
- `spritzer-sql`, a command you run in PowerShell for a connection, and an MCP server so agents can query it. Changes from the CLI and MCP are off until you allow them per connection.

Guide: [connecting a database](https://giovanni1926.github.io/spritzer/en/guide/database.html).

## API requests

Write REST and SOAP calls as `.http` files in your project, in the format of the VS Code and JetBrains REST clients.

<p align="center"><img src="site/assets/shots/en/api.webp" alt="An .http request with its response" width="800"></p>

- A form view and a source view of the same file, with variables, environments from `http-client.env.json`, and Basic and Bearer authentication.
- SOAP 1.1 and 1.2 with WSDL import.
- Status, time, size and a formatted body for the response.

Guide: [API requests](https://giovanni1926.github.io/spritzer/en/guide/api.html).

## SSH

<p align="center"><img src="site/assets/shots/en/ssh.webp" alt="Saved SSH connections" width="800"></p>

- Saved connections that open as terminals running the Windows OpenSSH `ssh`, with key file, `ProxyJump` and `-o` options.
- The hosts of `~/.ssh/config` can appear as connections.
- Files dragged onto an SSH pane are uploaded.
- Passwords and passphrases are never stored.

Guide: [SSH connections](https://giovanni1926.github.io/spritzer/en/guide/ssh.html).

## Debug browser over MCP

A WebView2 panel (the Edge engine) beside your terminals, for trying local web interfaces. Agents can drive it over MCP.

<p align="center"><img src="site/assets/shots/en/browser.webp" alt="The debug browser next to a terminal" width="800"></p>

- Opens with `Ctrl+click` on a `localhost` link in the terminal.
- Console and network errors, which you can forward to the agent of the active shell.
- Annotations on page elements, with selector, nearby text, styles and a screenshot, passed to an agent as Markdown.

Guide: [debug browser](https://giovanni1926.github.io/spritzer/en/guide/browser.html).

## Linux sandbox

A Linux running in WebAssembly inside a pane, without WSL. Its network goes through a local Wisp server on 127.0.0.1.

<p align="center"><img src="site/assets/shots/en/sandbox.webp" alt="The Linux sandbox in a pane" width="800"></p>

Guide: [the Linux sandbox](https://giovanni1926.github.io/spritzer/en/guide/sandbox.html).

## `$env` variables for agents

Set variables such as `ANTHROPIC_MODEL` so that only agents receive them, not your shells, with profiles and secrets.

<p align="center"><img src="site/assets/shots/en/env.webp" alt="Environment variable profiles for agents" width="800"></p>

Guide: [variables for agents](https://giovanni1926.github.io/spritzer/en/guide/env-variables.html).

## Settings and first run

<p align="center"><img src="site/assets/shots/en/settings.webp" alt="The settings panel" width="800"></p>

- Settings (`Ctrl+,`) for theme, language, sizes, the Claude Code and Codex integrations and shortcuts.
- Conversations with agents (`Ctrl+B g`), project agents and delegation, besides terminals.
- A first-run box to open a folder or start Claude Code or Codex, and hints the first time you reach a feature.
- A shortcuts sheet on `F1`.

<p align="center"><img src="site/assets/shots/en/first-run.webp" alt="The first-run screen" width="800"></p>

<p align="center"><img src="site/assets/shots/en/shortcuts.webp" alt="The shortcuts sheet" width="800"></p>

Guides: [appearance and settings](https://giovanni1926.github.io/spritzer/en/guide/appearance.html), [shortcuts](https://giovanni1926.github.io/spritzer/en/guide/shortcuts.html), [getting started](https://giovanni1926.github.io/spritzer/en/guide/getting-started.html).

## Installation

In PowerShell (Windows PowerShell 5.1 or PowerShell 7), no administrator rights needed:

```powershell
irm https://github.com/Giovanni1926/spritzer/releases/latest/download/install.ps1 | iex
```

The installer downloads the release zip, checks its SHA-256 and installs into
`%LOCALAPPDATA%\Programs\spritzer`. It then adds the folder to your user PATH (the `spritzer hook`,
`statusline` and `mcp` commands used by Claude Code and Codex need it) and creates the Start menu
shortcut and the entry in "Installed apps". For a specific version:

```powershell
& ([scriptblock]::Create((irm https://github.com/Giovanni1926/spritzer/releases/latest/download/install.ps1))) -Version 0.2.5
```

**Requirements**: Windows 10 1809 (build 17763) or later, x64; it runs emulated on ARM64. The debug
browser and the Linux sandbox need the
[Microsoft Edge WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/),
already present on Windows 11. The executable is not signed: code signing will come in a later
version.

**Uninstall**: Settings → Apps → Installed apps → Spritzer, or

```powershell
powershell -ExecutionPolicy Bypass -File "$env:LOCALAPPDATA\Programs\spritzer\uninstall.ps1"          # keeps settings and data
powershell -ExecutionPolicy Bypass -File "$env:LOCALAPPDATA\Programs\spritzer\uninstall.ps1" -Purge   # also deletes %APPDATA%\spritzer and %LOCALAPPDATA%\spritzer
```

The [installation guide](https://giovanni1926.github.io/spritzer/en/guide/installation.html) covers updates and where settings and data end up.

## Getting started

1. Start Spritzer and press "Open a folder", or "Start Claude Code" or "Start Codex", in the box shown at first launch.
2. Split the pane with `Ctrl+B` then `%` or `"`. `Ctrl+B Space` opens the launcher with shells, agents, SSH connections and the Linux sandbox.
3. Watch the Agents column and the usage bar while the agent works, and press `Ctrl+B u` for the full usage panel.
4. Press `F1` for the shortcuts sheet and `Ctrl+,` for settings.

The [getting started guide](https://giovanni1926.github.io/spritzer/en/guide/getting-started.html) goes through the same steps in more detail.

## Privacy

Spritzer collects no telemetry and contacts no servers of its own. Network connections start only
from your actions: pages you open in the debug browser, remote images in a Markdown preview, the
Linux sandbox network (through a local Wisp server on 127.0.0.1), SSH connections you start, and
the agents (Claude Code, Codex, opencode, GitHub Copilot CLI, Antigravity) you run in terminals or
conversations, each with its own sign-in and terms. The usage panel reads only local files of the
agents. Settings and data stay on your PC, in `%APPDATA%\spritzer` and `%LOCALAPPDATA%\spritzer`;
conversation messages live in `%LOCALAPPDATA%\spritzer\chats`.

## License

Spritzer is free software, released under the [Apache 2.0 license](LICENSE)
(© 2026 Giovanni Balzano), without warranty. Third-party components included in the executable
and their licenses are listed in [NOTICE](NOTICE) and [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).
They include the Linux sandbox from [unkernel](https://github.com/pithings/unkernel), with a Linux
kernel and BusyBox under GPL-2.0: their sources are attached to every release.

## Building from source

```powershell
. .\dev.ps1     # PATH, Zig, CARGO_TARGET_DIR outside OneDrive, one per worktree
.\run.ps1       # builds in release and starts (-Debug for the debug build)
.\scripts\package.ps1   # release assets in dist\ (zip, install.ps1, SHA256SUMS.txt)
```

Prerequisites are listed in [deps.md](deps.md).

## Documentation

If you use the app, start with the [guides on the website](https://giovanni1926.github.io/spritzer/en/guide/), one page per area.

If you contribute, these documents are written in Italian:

- [Issues labeled `feature`](https://github.com/Giovanni1926/spritzer/issues?q=label%3Afeature): features to do and done, as a tree of sub-issues. [features/FEATURES.md](features/FEATURES.md) and [features/IMPLEMENTED-FEATURES.md](features/IMPLEMENTED-FEATURES.md) are the archive from before they moved to GitHub.
- [docs/kb/](docs/kb/README.md): what Spritzer does, area by area (functional knowledge base).
- [docs/ARCHITETTURA.md](docs/ARCHITETTURA.md): project structure, Entity-Boundary-Control layers, architecture and technology choices, plan, status and decision log.
- [docs/studi/](docs/studi/): studies and deep dives.
