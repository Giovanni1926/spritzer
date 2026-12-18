# Studio: immagini e diagrammi Mermaid nell'anteprima Markdown

Data: 2026-12-12. Esito: **fattibile e implementato** (voce «Anteprima Markdown potenziata» in
[FEATURES.md](../../features/FEATURES.md)). Questo documento spiega perché si è scelta questa strada, che cosa
costa e che cosa resta fuori.

## Il problema

L'anteprima ([preview.rs](../../src/boundary/ui/explorer/preview.rs)) è disegnata in Direct2D e
DirectWrite, senza browser. Un README tipico ha tre cose che finora non mostrava:

1. righe di badge SVG remoti, spesso con link: `[![CI](https://…/badge.svg)](https://…)`;
2. figure in HTML: `<p align="center"><img src="docs/a.svg" width="680"></p>`;
3. diagrammi in blocchi ```` ```mermaid ````, che GitHub disegna al posto del codice.

Le immagini apparivano come testo alternativo, i tag HTML come testo e i diagrammi come codice.

## Strade valutate

| Strada | Pro | Contro | Esito |
|---|---|---|---|
| **A. Anteprima in WebView2** (HTML + mermaid.js) | resa identica a GitHub | tema, font, scorrimento e tastiera diversi dal resto dell'app; WebView2 è una finestra figlia che copre il disegno Direct2D (serve la gestione a ritagli già fatta per il browser); mermaid.min.js pesa 2,6-2,9 MB, oppure serve una CDN; un controller WebView2 nascosto può non disegnare | scartata |
| **B. Mermaid con WebView2 fuori schermo**, PNG catturato | diagrammi fedeli a mermaid.js | stessa dipendenza da 2,6-2,9 MB di JavaScript, avvio lento del motore, cattura poco affidabile con `IsVisible = false` | scartata |
| **C. SVG di Direct2D** (`ID2D1SvgDocument`) per badge e diagrammi | nessuna dipendenza | Direct2D **non disegna `<text>`** negli SVG: i badge perdono le scritte e i diagrammi le etichette | scartata |
| **D. merman + resvg in Rust**, bitmap disegnate da Direct2D | nessun browser né JavaScript; testo compreso; stesso tema e scorrimento dell'anteprima; lavoro tutto in background | binario più grande; resa vicina ma non identica a mermaid.js | **scelta** |

[merman](https://github.com/Latias94/merman) (0.12.3) è un port in Rust di Mermaid 12.4.1, usato
anche dall'editor Zed: analizza il sorgente, fa il layout (dagre, ELK, cytoscape) e produce SVG,
che la sua copia di resvg rasterizza in PNG con i font di sistema. Copre i tipi di diagramma
principali (flowchart, sequence, class, state, ER, gantt, pie, mindmap, timeline, gitgraph e
altri).

## Come funziona

- **Parser** ([markdown.rs](../../src/entity/text/markdown.rs)): un paragrafo fatto solo di
  immagini, eventualmente con link, diventa `Block::Images`. Lo stesso vale per i blocchi HTML
  con `<img>`, che portano `width`, `height`, il link di un `<a>` contenitore e `align="center"`.
  Gli altri blocchi HTML perdono i tag e tengono il testo. I blocchi ```` ```mermaid ```` restano
  codice: è l'anteprima a decidere di disegnarli.
- **Preparazione** ([md_assets.rs](../../src/boundary/system/md_assets.rs)): un thread per asset,
  con cache in memoria per la sessione. Quando un asset è pronto il thread sveglia la UI
  (`Wake::Assets`).
  - Le immagini locali si risolvono rispetto alla cartella del file. Le remote si scaricano con
    WinHTTP ([http.rs](../../src/boundary/platform/win32/http.rs)), con un limite di 16 MB e 15 s.
  - Gli SVG si disegnano con resvg (la stessa copia usata da merman), sovracampionati ×2.
  - PNG, JPEG, GIF, BMP e TIFF si decodificano con WIC (`gfx::decode_image`), senza crate
    aggiuntivi.
  - I diagrammi Mermaid si disegnano con merman ×2, nel tema scuro o chiaro secondo lo sfondo
    dell'app, a meno che il sorgente non scelga già un tema.
- **Disegno** ([render.rs](../../src/boundary/platform/win32/render.rs)): `Draw::image` crea la
  bitmap Direct2D al primo uso e la tiene in cache finché il raster vive. La cache si svuota
  quando il render target viene ricreato.
- **Anteprima**: le immagini vanno in riga e vanno a capo; si rispettano `width` e `height`, e
  un'immagine non supera mai la larghezza del testo. Finché un asset è in caricamento si vede un
  segnaposto con il testo alternativo, e al suo arrivo l'anteprima reimpagina. Se un'immagine non
  si può mostrare resta un riquadro con il testo alternativo. Se un diagramma non si può
  disegnare resta il sorgente, con una nota che spiega l'errore.

## Misure

| Cosa | Misura |
|---|---|
| `spritzer.exe` release prima | 3,64 MB |
| … con le sole immagini (`--no-default-features`) | 5,90 MB (+2,3 MB) |
| … con immagini e Mermaid ridotto (12 tipi comuni + git, timeline, journey; layout dagre e cytoscape) | 22,88 MB (+19,2 MB) |
| … con immagini e merman completo (34 tipi, anche ELK) | 28,65 MB (+25 MB) |
| Crate in `Cargo.lock` | 251 (prima 72) |
| Build release (LTO completo) | 1 min 53 s senza Mermaid, 6-9 min con |
| Badge shields.io remoto (scaricamento + SVG), test in debug | 0,6 s |
| Flowchart di 3 nodi, test in debug con dipendenze non ottimizzate | 34 s |
| Lo stesso flowchart, debug con dipendenze ottimizzate (primo diagramma, compreso l'indice dei font di sistema) | 2,3 s |
| Badge remoto, debug con dipendenze ottimizzate | 0,3 s |

Il peso è codice, non dati: non ci sono tabelle o font incorporati, sono i parser, i motori di
layout e il rendering di ogni tipo di diagramma. Togliere tipi di diagramma fa risparmiare poco
(6 MB su 25). Per questo Mermaid è una feature di Cargo (`mermaid`, attiva per impostazione
predefinita): `cargo build --release --no-default-features` produce l'eseguibile con le sole
immagini, e l'anteprima mostra i blocchi ```` ```mermaid ```` come codice.

In debug il diagramma era inutilizzabile: font e disegno non sono ottimizzati. Per questo
`Cargo.toml` compila le **dipendenze** ottimizzate anche in debug (`[profile.dev.package."*"]`),
mentre il codice di spritzer resta in debug.

## Alternative per Mermaid, se il peso non va bene

- **mermaid.js nel browser di debug già presente (WebView2)**, caricato solo alla prima anteprima
  con un diagramma: 0 MB sull'eseguibile se preso da una CDN (serve la rete, e il sorgente non
  esce dal PC), oppure ~2,7 MB se incluso. Il diagramma va catturato come immagine da una
  WebView2 fuori schermo, ed è il punto delicato (il controller nascosto può non disegnare).
- **Servizio remoto** (es. mermaid.ink): 0 MB, ma il sorgente del diagramma viene inviato a un
  servizio esterno. Scartata per i file di lavoro.

## Limiti noti

- La resa dei diagrammi è quella di merman, molto vicina a mermaid.js ma non identica. I tipi
  più rari o le direttive non supportate finiscono nel ripiego (sorgente più nota).
- Il click su un'immagine con link non apre ancora la destinazione (voce aperta in
  [FEATURES.md](../../features/FEATURES.md)).
- Le immagini `data:` incorporate e le immagini dentro elenchi, citazioni o in mezzo al testo
  non sono gestite: restano testo alternativo.
- La cache non si invalida se un'immagine locale cambia su disco mentre l'app è aperta.
- Le GIF mostrano solo il primo fotogramma.
- Le immagini remote si scaricano senza chiedere, come fanno GitHub e VS Code. Chi apre un
  Markdown non fidato rivela così il proprio indirizzo IP ai server delle immagini.
