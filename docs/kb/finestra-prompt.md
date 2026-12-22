# Finestra del prompt

La finestra del prompt ha due sezioni: «Prima» (l'editor del testo) e «Dopo» (in sola lettura).
Si apre dal menu Strumenti e, se configurata, da una scorciatoia globale dalla tab corrente;
lasciandola aperta, non risponde ai tasti quando un altro pannello o popup è in primo piano.

## Apertura dalla tastiera

La scorciatoia globale per aprire la finestra del prompt non è legata a nessun tasto di default.
Si sceglie in `config.toml`, con l'azione `prompt-window`:

```toml
[keys.bindings]
"Ctrl+Alt+P" = "prompt-window"
```

Funziona anche con l'editor attivo, come `F1` per il foglio delle scorciatoie. Se il tasto è già
preso da un'altra scorciatoia dell'app, dal prefix, dall'editor o dal terminale, l'avvio lo segnala
nella barra di stato e la voce compare col conflitto nel foglio delle scorciatoie.

## Tasti dentro la finestra

| Tasti | Azione |
|---|---|
| `Ctrl+Invio` | invia il prompt alla destinazione |
| `Ctrl+Shift+Invio` | incolla e invia senza anteprima |
| `Ctrl+Shift+C` | copia il testo del Prima |
| `Ctrl+Z` | annulla l'ultima trasformazione |
| `Alt+Su` / `Alt+Giù` | nota precedente / successiva |
| `Alt+Invio` | applica la nota corrente |

Questi tasti valgono solo con la finestra del prompt in primo piano: fuori restano quelli di
editor e terminale.

## Foglio delle scorciatoie e tooltip

Le azioni della finestra compaiono nell'area **Finestra del prompt** del foglio (`Ctrl+B ?`,
`F1`, Strumenti → Scorciatoie), con i tasti e una descrizione in italiano o inglese, e negli stessi
tasti dei tooltip. Le voci in conflitto con un tasto già preso da editor o terminale (per esempio
`Ctrl+Shift+C`, `Ctrl+Z`, `Alt+Su`/`Alt+Giù`) lo scrivono nella riga.
