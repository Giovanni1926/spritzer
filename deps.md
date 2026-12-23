# Dipendenze di spritzer

## Toolchain e strumenti di build

| Strumento | Versione | Note |
|---|---|---|
| Rust (rustc / cargo) | stable 1.100.1, edition 2024 | target `x86_64-pc-windows-msvc`, installato con `rustup-init.exe` |
| MSVC Build Tools + Windows SDK | — | linker `link.exe` e compilatore risorse `rc.exe` (usato da `embed-resource` per icona/manifest) |
| Zig | **0.15.2** (non 0.16) | compila libghostty per `libghostty-vt-sys` 0.2.2; atteso in `%LOCALAPPDATA%\Programs\zig\zig-x86_64-windows-0.15.2` |
| PowerShell | 7+ | script `dev.ps1`, `run.ps1`, `tools/make-icon.ps1` (quest'ultimo usa System.Drawing / GDI+) |

### Dipendenze Zig di libghostty

Scaricate nella cache di Zig (`%LOCALAPPDATA%\zig\p`). Dove la rete blocca il fetch di Zig, vanno scaricate a mano (es. in `C:\dev\zig-deps`) e aggiunte con `zig fetch`:

- `ghostty-themes-release-20260629-161812-8c97c3c.tgz`
- `libxev-34fa50878aec6e5fa8f532867001ab3c36fae23e.tar.gz`
- `uucode-0.2.0-ZZjBPqZVVABQepOqZHR7vV_NcaN-wats0IB6o-Exj6m9.tar.gz`
- `z2d-0.10.0-j5P_Hu-6FgBsZNgwphIqh17jDnj8_yPtD8yzjO6PpHRQ.tar.gz`

### Screenshot del sito (`scripts/screenshots.ps1`)

Non entrano nell'eseguibile né nel pacchetto: servono solo a chi rigenera gli screenshot.

| Strumento | Versione | Note |
|---|---|---|
| `cwebp` (libwebp) | 1.6.0 | encoder WebP (Windows non ne ha uno in WIC). Se non è nel PATH lo script scarica `libwebp-1.6.0-windows-x64.zip` da `storage.googleapis.com/downloads.webmproject.org/releases/webp/`, ne controlla lo SHA-256 (`48886f50…93f1`, fissato nello script; lo zip è firmato dalla chiave WebP `6B0E 6B70 976D E303 EDF2 F601 F9C3 D6BD B823 2B5D`) e lo tiene in `%LOCALAPPDATA%\spritzer-dev\tools`. Licenza BSD-3-Clause |
| `git`, `subst` | — | progetto demo con storico e unità virtuale per i percorsi a schermo |

## Crate dirette (Cargo.toml)

| Crate | Versione | Uso |
|---|---|---|
| `libghostty-vt` | 0.2.2 | parser/stato del terminale VT (libghostty, link statico) |
| `serde` (+ `derive`) | 1.0.230 | serializzazione |
| `serde_json` (+ `preserve_order`) | 1.0.157 | JSON |
| `toml` (`parse`, `serde`, `display`) | 0.9.12 | configurazione |
| `merman` (feature `mermaid`, predefinita) | =0.12.3 | diagrammi Mermaid nell'anteprima Markdown, disegnati in PNG |
| `merman-resvg` (come `resvg`) | =0.50.1 | immagini SVG dell'anteprima (badge dei README) |
| `flate2` | 1.1.11 | file di unkernel e dizionari compressi nell'eseguibile |
| `spellbook` | 0.4.2 | controllo ortografico: Hunspell in Rust puro (MPL-2.0), con i dizionari italiano (GPL-3.0) e inglese di `assets/spell/` |
| `base64` | 0.23.1 | byte del terminale fra l'app e la pagina WebView2 della sandbox |
| `roxmltree` | 0.21.3 | parser dei WSDL dell'API explorer (`src/entity/soap.rs`); già nel grafo via resvg/usvg |
| `regex-lite` | 0.1.9 | ricerca con espressioni regolari nei file (`src/entity/text/search.rs`); MIT o Apache-2.0, senza tabelle Unicode |
| `oracledb` (feature `oracle`, predefinita) | =26.0.0-beta.6 | driver Oracle ufficiale in Rust (server 12c+); porta con sé `rustls` e `aws-lc-sys` (C, compilato in build) |
| `windows` | 0.101.0 | Win32, Direct2D, DirectWrite, DWM, ConPTY, Job Object, COM, Shell, audio, WinHTTP, registro |
| `webview2-com` | 0.39.1 | WebView2 (browser di debug e Linux sandbox) |
| `windows` (come `webview2_windows`) | 0.62.2 | seconda copia del crate `windows`, richiesta da `webview2-com` |

Build-dependency:

| Crate | Versione | Uso |
|---|---|---|
| `embed-resource` | 3.0.12 | incorpora `assets/spritzer.rc` (icona, manifest, VERSIONINFO) |

## Crate transitive

`Cargo.lock` contiene 247 pacchetti (270 righe uniche `cargo tree -e normal` per Windows con `mermaid`, 124 con `--no-default-features`; studio in [docs/studi/STUDIO-DIPENDENZE.md](docs/studi/STUDIO-DIPENDENZE.md)). L'elenco completo, con versione, licenza e testo integrale,
è in [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md), generato da `scripts/package.ps1` con
[cargo-about](https://github.com/EmbarkStudios/cargo-about) (`cargo install cargo-about --locked --features cli`).
Le licenze ammesse sono in [about.toml](about.toml): una crate con una licenza diversa fa fallire
la generazione.

## Componenti inclusi che non arrivano da Cargo

- **libghostty-vt** (Ghostty, commit `a887df4`) con uucode e i dati Unicode, simdutf e Google
  Highway, compilati da Zig.
- **unkernel** `0.3.0-261211-8c60aa6` in `assets/unkernel/` (kernel Linux 7.3.8, BusyBox, SDK
  JavaScript, immagine Alpine), vedi [assets/unkernel/README.md](assets/unkernel/README.md).
  I sorgenti GPL si scaricano con `scripts/fetch-gpl-sources.ps1`.

Licenze e avvisi: [docs/legal/THIRD-PARTY-EXTRA.md](docs/legal/THIRD-PARTY-EXTRA.md).

## Runtime

Binario unico, con il runtime C di MSVC collegato in modo statico (`.cargo/config.toml`): non
serve il Visual C++ Redistributable. Richiede Windows 10 1809+ (ConPTY) con Direct2D/DirectWrite.

- **Microsoft Edge WebView2 Runtime**: serve al browser di debug e alla Linux sandbox (non è
  incluso; c'è già su Windows 11). Senza, terminali e agenti funzionano lo stesso.

## Build e avvio

```powershell
.\scripts\package.ps1  # asset di una release in dist\ (test, build, avvisi, zip, SHA256SUMS.txt)
.\run.ps1          # build release + avvio
.\run.ps1 -Debug   # build debug + avvio
.\scripts\build-base.ps1  # base comune delle dipendenze, copiata nei worktree nuovi
. .\dev.ps1        # solo ambiente (PATH, Zig, CARGO_TARGET_DIR=C:\dev\target\<worktree>, fuori da OneDrive)
```
