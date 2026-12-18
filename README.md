<p align="center">
  <img src="assets/spritzer-256.png" alt="Spritzer" width="160">
</p>

<h1 align="center">Spritzer</h1>

<p align="center">English · <a href="README.it.md">Italiano</a></p>

<p align="center"><em>A native Windows desktop app that puts terminals, AI agents (Claude Code, Codex), an editor, a file explorer, SQL and SSH in one window: light, written in Rust, with Direct2D and no webview for the interface.</em></p>

---

Terminals and agents run in tmux-style split panes, grouped into tabs and workspaces with saved layouts. Around them you get an editor with encodings and Markdown preview, a file explorer with git and worktrees, workspace-wide search (double Shift), SQL sheets, SSH connections, a debug browser that agents can drive over MCP, a Linux sandbox, `$env` variables passed only to agents, and a usage panel with the real limits of your agents.

<!-- TODO: add a screenshot of the main window here (assets/screenshot.png). -->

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
& ([scriptblock]::Create((irm https://github.com/Giovanni1926/spritzer/releases/latest/download/install.ps1))) -Version 0.1.3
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

## Getting started

1. Start Spritzer and press "Open a folder", or "Start Claude Code" / "Start Codex", in the box shown at first launch.
2. Split the pane with `Ctrl+B` then `%` or `"`; `Ctrl+B Space` opens the launcher with shells, agents, SSH connections and the Linux sandbox.
3. Press `F1` for the shortcuts sheet, `Ctrl+,` for settings.

The full guides (SQL, SSH, `$env`, sandbox, Claude Code and Codex integration) are on the
[website](https://giovanni1926.github.io/spritzer/en/) and in
[site/en/guide/](site/en/guide/index.html).

## Privacy

Spritzer collects no telemetry and contacts no servers of its own. Network connections start only
from your actions: pages you open in the debug browser, remote images in a Markdown preview, the
Linux sandbox network (through a local Wisp server on 127.0.0.1), SSH connections you start, and
the agents (Claude Code, Codex) you run in the terminals, under their own terms. The usage panel
reads only local files of the agents. Settings and data stay on your PC, in `%APPDATA%\spritzer`
and `%LOCALAPPDATA%\spritzer`.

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

## Website (GitHub Pages)

The site is in the `site/` folder and the `.github/workflows/pages.yml` workflow publishes it on
every push to `main` that changes `site/`. To publish it from a fork, turn it on once by hand:
Settings → Pages → Source: **GitHub Actions**.

## Documentation

The documentation is written in Italian.

- [features/FEATURES.md](features/FEATURES.md): features to do (dependency tree)
- [features/IMPLEMENTED-FEATURES.md](features/IMPLEMENTED-FEATURES.md): implemented features
- [docs/ARCHITETTURA.md](docs/ARCHITETTURA.md): project structure, Entity-Boundary-Control layers, architecture and technology choices, plan, status and decision log
- [docs/kb/](docs/kb/README.md): what Spritzer does, area by area (functional knowledge base)
- [docs/studi/](docs/studi/): studies and deep dives
