<p align="center">
  <img src="assets/spritzer-256.png" alt="Spritzer" width="160">
</p>

<h1 align="center">Spritzer</h1>

<p align="center"><em>Un'app desktop nativa per Windows che fa girare più terminali e agenti AI (Claude Code, Codex) in pane splittabili stile tmux: leggera, in Rust, con Direct2D e niente webview.</em></p>

---

Ogni pane è una ConPTY locale con un emulatore VT (`libghostty-vt`). Oltre ai terminali ci sono tab e workspace con layout salvati, una sidebar con lo stato degli agenti, un pannello con i limiti d'uso residui, un file explorer e un browser di debug pilotabile via MCP.

## Avvio

```powershell
. .\dev.ps1     # PATH, Zig, CARGO_TARGET_DIR fuori da OneDrive
.\run.ps1       # compila in release e avvia (-Debug per la build di debug)
```

I prerequisiti sono in [deps.md](deps.md).

## Documentazione

- [docs/FEATURES.md](docs/FEATURES.md): elenco delle feature e del loro stato
- [docs/PLAN.md](docs/PLAN.md): piano e milestone
- [docs/STATO.md](docs/STATO.md): scelte tecnologiche e storico delle decisioni
- [docs/ARCHITETTURA.md](docs/ARCHITETTURA.md): livelli Entity-Boundary-Control e build ARM64
