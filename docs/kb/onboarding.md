# Primo avvio e aiuti

## Schermata di primo avvio

Quando non esiste nessun workspace (al primo avvio, o chiudendo tutti i workspace), al centro
della finestra compare un riquadro con il nome Spritzer, una riga su cosa fa e quattro pulsanti:

- «Apri una cartella»: chiede la cartella e apre lì un workspace con la shell predefinita;
- «Avvia Claude Code» e «Avvia Codex»: aprono un workspace nella cartella dell'utente con l'agente;
- «Apri un terminale»: apre un workspace nella cartella dell'utente con la shell predefinita.

Sotto ci sono quattro scorciatoie essenziali. Il riquadro sparisce appena si apre qualcosa; con
la finestra stretta le scorciatoie si nascondono prima dei pulsanti, che vanno a capo e infine in
colonna. I workspace creati si salvano in `%APPDATA%\spritzer\layout.json` come gli altri.

## Foglio delle scorciatoie

`Ctrl+B ?` o `F1`, oppure Strumenti → Scorciatoie, apre un foglio a tutta finestra con le
scorciatoie attive divise in Pane, Tab e workspace, Explorer ed editor, Ricerca, Agenti. Le righe
seguono i tasti configurati in `config.toml` (`[keys]` e prefisso), comprese quelle tolte; il
campo in alto filtra per nome o tasto, `Esc` chiude e rotella, `PgSu`/`PgGiù`, frecce,
`Home`/`Fine` scorrono.

`F1` è legato al foglio e quindi non arriva più al terminale né all'editor; togliendolo in
`config.toml` (`"F1" = "none"`) il tasto torna al terminale.

## Avvio di un agente fallito

Se un agente (Claude Code, Codex, opencode, GitHub Copilot) o un programma si chiude subito
perché il comando non esiste (codice 9009 di `cmd` o output «non è riconosciuto» / «is not
recognized»), il messaggio dice quale comando è stato cercato e quale voce correggere in
`config.toml` (`claude_command`, `codex_command`, `opencode_command`, `copilot_command`), con il
pulsante «Apri config.toml» che apre il file nell'editor (lo crea con i valori correnti se non
esiste). Negli altri casi resta il messaggio «Il programma si è chiuso subito (codice N)»; in
entrambi i casi sotto ci sono le ultime righe dell'output.

## Sito web

Il sito ufficiale è in `site/`, pubblicato con GitHub Pages: in italiano (`it/`) e inglese
(`en/`), con tema chiaro o scuro secondo il sistema, testata con logo e menu (Home, Guide,
Download, GitHub), selettore IT/EN e piè di pagina. La pagina d'ingresso sceglie la lingua del
browser e offre i link manuali. Si aggiorna a ogni push su `main` che tocca `site/` (o a mano dal
workflow Actions); chi fa un fork deve attivare GitHub Pages (Settings → Pages, sorgente GitHub
Actions). Le guide sono per ora segnaposto.
