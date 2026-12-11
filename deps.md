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

## Crate dirette (Cargo.toml)

| Crate | Versione | Uso |
|---|---|---|
| `libghostty-vt` | 0.2.2 | parser/stato del terminale VT (libghostty, link statico) |
| `serde` (+ `derive`) | 1.0.230 | serializzazione |
| `serde_json` (+ `preserve_order`) | 1.0.157 | JSON |
| `toml` (`parse`, `serde`, `display`) | 0.9.12 | configurazione |
| `windows` | 0.101.0 | Win32, Direct2D, DirectWrite, DWM, ConPTY, Job Object, COM, Shell, audio |

Build-dependency:

| Crate | Versione | Uso |
|---|---|---|
| `embed-resource` | 3.0.12 | incorpora `assets/spritzer.rc` (icona, manifest, version info) |

## Crate transitive (Cargo.lock)

bitflags 2.13.2 · cc 1.14.0 · cfg-if 1.0.5 · equivalent 1.0.3 · find-msvc-tools 0.1.18 · foldhash 0.2.0 · hashbrown 0.17.2 · indexmap 2.14.2 · int-enum 1.3.0 · itoa 1.0.19 · libc 0.2.191 · libghostty-vt-sys 0.2.2 · memchr 2.8.4 · proc-macro2 1.0.107 · proc-macro2-diagnostics 0.11.0 · quote 1.0.47 · rustc_version 0.4.1 · semver 1.0.28 · serde_core 1.0.230 · serde_derive 1.0.230 · serde_spanned 1.1.3 · shlex 2.0.1 · syn 2.0.119 · syn 3.0.10 · toml 1.2.3 · toml_datetime 0.7.5 / 1.1.3 · toml_parser 1.1.7 · toml_writer 1.2.0 · unicode-ident 1.0.27 · vswhom 0.1.0 · vswhom-sys 0.1.3 · windows-collections · windows-core · windows-future · windows-implement · windows-interface · windows-numerics · windows-reference · windows-result · windows-strings · windows-threading · windows-time (tutte 0.101.0) · windows-link 0.2.1 / 0.101.0 · windows-sys 0.61.2 · winnow 0.7.15 / 1.0.5 · winreg 0.56.0 · zmij 1.0.23

## Runtime

Nessuna dipendenza da installare: binario unico. Richiede Windows 10 1809+ (ConPTY) con Direct2D/DirectWrite.

## Build e avvio

```powershell
.\run.ps1          # build release + avvio
.\run.ps1 -Debug   # build debug + avvio
. .\dev.ps1        # solo ambiente (PATH, Zig, CARGO_TARGET_DIR=C:\dev\target\spritzer)
```
