# Studio delle dipendenze

Base: develop `9dbda9e`. Misure su `x86_64-pc-windows-msvc`, `cargo tree --prefix none -e normal | sort -u`
(le righe sono `crate versione`, quindi le crate con due versioni contano due volte).

## Numeri

| Misura | Prima | Dopo |
|---|---|---|
| Righe uniche del grafo normale, default (con `mermaid`) | 270 | 270 |
| Idem con `--no-default-features` | 124 | 124 |
| Pacchetti in `Cargo.lock` | 247 | 247 |
| Nomi di crate distinti (grafo normale, default) | 199 | 199 |
| Eseguibile release (misura esistente, non rifatta) | 33,9 MB | da rimisurare |

Il grafo non cambia: la pulizia sicura ha toccato solo feature ridondanti del crate `windows` (nessun
effetto sul codice generato). `mermaid` costa 146 righe del grafo (270 contro 124) e circa 19 MB di eseguibile.
Tempo di build pulita e dimensione release non misurati (la build release `lto = "fat"` è lenta e il target è
condiviso con altri agenti): da misurare con `cargo build --release --timings` su un `CARGO_TARGET_DIR` dedicato.

## Chi porta cosa (righe del sotto-albero normale)

| Dipendenza diretta | Righe | Note |
|---|---|---|
| `merman` | 225 | quasi tutto il grafo: render per diagramma, `indexmap`, `html5ever`, `icu_*`, `png`, `fontdb`, `pulldown-cmark`, `quick-xml`, `phf`, `thiserror` |
| `merman-resvg` (come `resvg`) | 77 | `usvg`, `tiny-skia`, `fontdb`, `roxmltree`, `base64`, `flate2`; condiviso con merman |
| `webview2-com` | 23 | seconda copia di `windows` |
| `windows` 0.101 | 22 | |
| `windows` 0.62 | 19 | dovuta a `webview2-com` 0.39 |
| `libghostty-vt` | 12 | `int-enum`, `syn 3`, `bitflags`, ... |
| `serde`, `serde_json`, `flate2`, `base64`, `toml`, `roxmltree` | 9, 9, 6, 1, 8, 1 | quasi tutte già presenti per altre vie |

Duplicati (`cargo tree -d`): `windows` 0.62/0.101 con tutte le sorelle (`windows-core`, `-strings`, `-result`, ...),
`toml` 0.9/1.x (la 1.x è di `embed-resource`, solo build), `winnow` 0.7/1.x, `syn` 2/3, `phf` 0.13/0.14,
`miniz_oxide` 0.8.9 (`png`) / 0.9.1 (`flate2`), `memchr`, `serde_json`, `serde_core` (duplicati solo di
tipo di dipendenza: build/normal).

## Tabella per dipendenza

| Dipendenza | Uso | Transitive proprie | Verdetto | Azione |
|---|---|---|---|---|
| `libghostty-vt` | stato/parser VT | 12 | necessaria | nessuna |
| `serde` (+`derive`) | config, JSON | 9 (proc-macro `syn 3`) | necessaria | nessuna |
| `serde_json` (`preserve_order`) | hook/settings Claude, MCP, sandbox, sessioni; `shift_remove` in `cli/hook.rs` richiede l'ordine | 9 | necessaria; `indexmap` è già portato da merman | nessuna |
| `toml` (`parse`,`serde`,`display`) | `config.toml`, blocco codex in `cli/mcp.rs` | 8 (`winnow`, `toml_*`) | necessaria, già minimale | nessuna |
| `merman` (`mermaid`) | diagrammi Mermaid | 225 | funzionalità, già ridotta (7 gruppi di diagrammi, niente ELK) | proposta P1, P2 |
| `resvg` (merman-resvg) | immagini SVG README | 77 (condivisi) | necessaria | nessuna |
| `flate2` | decompressione unkernel (`sandbox/assets.rs`) | 6, tutte già portate da `png`/`usvg` | usata in un solo punto, ma a costo zero nel grafo | proposta P4 |
| `base64` | un solo modulo (`sandbox/mod.rs`, 2 chiamate) | 1, già portata da usvg/merman-render | sostituibile con poche righe (esistono già `base64_decode` in `browser/mod.rs` e `base64_encode` in `system/wisp.rs`) | proposta P3, non applicata: guadagno nullo sul grafo |
| `roxmltree` | WSDL (`entity/soap.rs`) | 0 extra | già nel grafo via usvg: ok anche con `--no-default-features` | nessuna |
| `windows` 0.101 | tutto Win32 | 22 | necessaria; feature: 31, ognuna verificata togliendola e facendo `cargo check --all-targets` | tolta `Win32_UI_Shell_Common` (implicata da `Win32_UI_Shell`) |
| `webview2-com` | WebView2 | 23 | necessaria | proposta P5 |
| `windows` 0.62 (`webview2_windows`) | tipi Win32 in `browser/` e `sandbox/` | 19 | necessaria finché `webview2-com` 0.39 usa 0.62 | tolte `Win32_UI_WindowsAndMessaging`, `Win32_System_Com`, `Win32_System_DataExchange` (implicate da altre feature); proposta P5 |
| `embed-resource` (build) | icona/manifest | `toml 1.x`, `cc`, `vswhom`... | necessaria | nessuna |

## Verifica feature del crate `windows`

Metodo: per ciascuna feature elencata, rimozione singola e `cargo check --offline --all-targets`.
Risultato: tutte le feature sono usate dal codice tranne quattro ridondanti per il solo grafo di feature
di `windows` 0.101 (`Win32_Foundation`, `Win32_Graphics_Direct2D`, `Win32_UI_Shell`, `Win32_UI_Shell_Common`) e
cinque per 0.62 (`Win32_Foundation`, `Win32_UI_WindowsAndMessaging`, `Win32_System_Com`,
`Win32_System_DataExchange`, `Win32_UI_Controls`): servono al codice ma sono già abilitate per implicazione da
un'altra feature (quindi togliere una sola alla volta compila, toglierne più insieme può non compilare:
`Win32_UI_Shell` e `Win32_UI_Shell_Common` insieme falliscono). Applicata solo la rimozione sicura e verificata
di `Win32_UI_Shell_Common` (0.101) e di `Win32_UI_WindowsAndMessaging`, `Win32_System_Com`,
`Win32_System_DataExchange` (0.62); le altre si lasciano esplicite per leggibilità (`Foundation`,
`Direct2D`) o perché restano necessarie. L'effetto sulla compilazione è trascurabile: i moduli implicati
restano comunque compilati.

Verifiche dopo la modifica: `cargo test` (319 test ok, 4 ignorati), `cargo check --all-targets` e
`cargo check --no-default-features --all-targets` ok. `cargo build` non rifatto (l'exe di debug può essere in
uso dall'utente).

## Cosa è stato modificato

- `Cargo.toml`: rimosse 1 feature ridondante a `windows` 0.101 e 3 a `windows` 0.62 (nessun cambiamento del grafo né di `Cargo.lock`).
- `deps.md`: aggiunta `roxmltree` (diretta su develop), numero di pacchetti e rimando a questo studio.
- `THIRD-PARTY-NOTICES.md`: il grafo non cambia, nessuna rigenerazione necessaria.

## Proposte non applicate (ordine di guadagno)

1. **P1, `mermaid` non predefinita** (`default = []`): -146 righe di grafo e circa -19 MB di eseguibile, ma
   si perdono i diagrammi Mermaid nella distribuzione standard. Alternativa: due artefatti di release.
2. **P2, merman più stretto**: togliere `png` + `system-fonts` o rendere i diagrammi come SVG e passarli
   a resvg (già presente) eviterebbe un secondo rasterizzatore; richiede lavoro sul render e va verificato
   con `cargo tree -e features -p merman`. Guadagno stimato: poche crate (`png`, `miniz_oxide` 0.8.9 duplicata).
3. **P5, unificare le due copie di `windows`**: -19 righe e un compile della crate `windows` in meno
   (la parte più lenta della build). Richiede portare `webview2-com` a `windows` 0.101 (attendere una
   release upstream) o migrare l'app a 0.62: tocca tutto il codice Win32 e va fatto in un branch dedicato.
4. **P3, togliere `base64` diretta**: -1 voce in `Cargo.toml`, ma 0 nel grafo (usvg la porta comunque).
   Eventuale unificazione dei tre codec base64 locali in `entity/` o `system/`.
5. **P4, togliere `flate2` diretta**: stesso discorso, `png`/`usvg` la portano; resterebbe un decompressore
   da scrivere per unkernel. Sconsigliato.
6. **Duplicati upstream** (`toml` 1.x di `embed-resource`, `syn` 2/3, `phf`): non controllabili da qui;
   si risolvono solo con aggiornamenti dei crate a monte.
