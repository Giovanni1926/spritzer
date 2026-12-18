# Aspetto e impostazioni

## Pannello impostazioni

- `Ctrl+,`, `Ctrl+B ,` o l'ingranaggio. Schede «Generali», «Linux sandbox», «SSH», «SQL»
  (click o `PgSu`/`PgGiù`); ✕ per chiudere.
- «Generali» ha otto categorie a sinistra e le righe a destra; la ricerca filtra per nome
  della categoria e dell'impostazione e guarda anche la descrizione della categoria e il testo di
  aiuto delle impostazioni (es. «scorrimento» trova Scrollback), evidenziando le parole trovate
  nel nome e nell'aiuto:
  - Aspetto: tema, font, lingua;
  - Dimensioni del testo: le quattro grandezze (sotto);
  - Editor: codifica predefinita dei file;
  - Suoni: agente finito, agente in attesa, solo se la finestra non ha il focus;
  - Agenti e consumo: barra del consumo, piani Claude e Codex, collegamento a statusLine e hook
    di Claude Code;
  - Terminali e finestre: quanti terminali affiancati nella pagina; in fondo la sezione
    «Avanzate», chiusa di default (un click la apre o chiude; lo stato resta finché l'app è
    aperta), con Scrollback, Shift+Invio, comando della shell e comandi degli agenti. Una ricerca
    che trova un'impostazione avanzata apre la sezione da sola;
  - Link e browser: dove si aprono i link;
  - Sistema: controllo degli aggiornamenti.
- Le barre di scorrimento verticali di elenco e modulo (schede SQL, SSH, Generali, sandbox,
  workspace) si trascinano afferrando il pollice, anche uscendo dal pannello; un click sulla
  traccia scorre di una pagina.
- Le impostazioni si salvano in `%APPDATA%\spritzer\config.toml`.
- Le impostazioni del singolo workspace sono a parte (vedi [workspace.md](workspace.md)).

## Temi

43 temi divisi in «Scuri» e «Chiari» (fra questi Darcula, in stile IntelliJ), scelti da un menu
con anteprima; Esc ripristina quello di prima. La barra del titolo diventa chiara o scura col
tema; menu, popup, conferme e browser di debug seguono il tema.

## Lingua

Italiano e inglese, scelti con «Lingua» (`language`), cambio immediato. Tutta l'interfaccia è
tradotta, compresi browser, overlay delle annotazioni e messaggi di `spritzer statusline`/`hook`.

## Grandezze

- «Testo dei terminali» (`font_size`, anche `Ctrl+=`/`Ctrl+-`/`Ctrl+0` su un terminale) e font
  monospazio.
- «Testo dell'editor» (`editor_zoom`, 50–300%).
- «Icone dell'interfaccia» (`icon_scale`, 80–150%): le zone cliccabili non cambiano.
- «Testo degli explorer» (`explorer_text_scale`, 80–150%): albero, git, AGENTI, SESSIONI.

## Interfaccia

- Tooltip sulle icone dopo 500 ms di mouse fermo, con la scorciatoia della keymap.
- Le liste lunghe dei menu scorrono; i titoli di gruppo non si selezionano.
- Avvisi e conferme sono finestre nel tema dell'app, non MessageBox di Windows.
- Icona: bicchiere di spritz con `>_`.

## Tasti

La keymap si cambia in `config.toml` (`[keys]`); le azioni hanno un nome (es. `find-file`,
`format-document`, `open-to-side`).

Prefisso `Ctrl+B`, stile tmux:

| Tasti | Azione |
|---|---|
| `%` o `\|` | split verticale |
| `"` o `-` | split orizzontale |
| frecce | focus |
| `Alt`/`Ctrl`+frecce | ridimensiona |
| `z` / `x` / `o` | zoom / chiudi pane / scambia |
| `c` / `n` / `p` / `1-9` / `&` | nuova tab / successiva / precedente / vai alla tab / chiudi tab |
| `s` | mostra o nasconde la sidebar |
| `w` | scelta del workspace |
| `,` | impostazioni |
| `[` | copy mode |
| `Spazio` | launcher |
| `u` | pannello consumo |
| `E` | errori del browser |
| `N` | invia le note del browser all'agente |
| `Ctrl+B` | invia `Ctrl+B` al terminale |
| `?` o `F1` | foglio delle scorciatoie (vedi [onboarding.md](onboarding.md)) |

Senza prefisso: `Ctrl+Shift+F` cerca nel terminale, doppio `Shift` cerca file, `Ctrl+Alt+F` cerca
nei file, `Ctrl+Shift+L` formatta, `Ctrl+W`/`Ctrl+Tab` per le tab dei file, `Ctrl+\` apri a lato.
