# Feature di Spritzer

Feature definite con la skill `create-update-feature`; si implementano con `implements-features`
(registro in `features/IMPLEMENTED-FEATURES.md`). L'elenco storico resta in `docs/FEATURES.md`.

Legenda:
- `[ ]` da implementare · `[X]` implementata · `(da verificare)` in fondo alla riga se non ancora provata a mano.
- Mai cancellare voci: se abbandonata, `[ ] ~~testo~~ (scartata: motivo)`.
- Albero per dipendenze: un figlio dipende dal padre; le foglie sono le unità implementabili.
  Rami separati sono indipendenti (parallelizzabili); `(dipende da: <titolo>)` per legami tra rami.
- Il padre si barra solo quando tutte le sotto-voci sono `[X]`.

## Terminali

- [X] Ctrl+S e Ctrl+X arrivano a Claude Code (e agli altri programmi nei terminali)
  - Dove: `src/control/app.rs` (`on_key_down`, `on_char`, `send_input`); `src/entity/term/pane.rs` (win32-input-mode); `src/boundary/ui/explorer` (focus di editor e albero)
  - Come: oggi premuti in un terminale con Claude Code non succede niente (es. per mandare il messaggio in coda), mentre Ctrl+R/O/T funzionano: 0x13 (XOFF) e 0x18 (CAN) sono gli unici due Ctrl+lettera con un significato speciale nell'input VT di ConPTY, che Spritzer usa senza win32-input-mode. Regola: i tasti vanno a chi ha il focus; nel terminale sempre al programma
  - [X] Diagnosi del punto in cui si perdono
    - Dove: `src/control/app.rs` (`on_key_down`/`on_char`, log temporaneo dei byte inviati); prova con un programma che stampa i tasti (es. `showkey`/`node -e` in raw mode) in una ConPTY di Spritzer
    - Come: verificare se Spritzer invia 0x13/0x18 al pane e se il programma li riceve; se arrivano a `send_input` ma non al programma la causa è ConPTY (ramo sotto), se non arrivano è Spritzer (ramo focus). Annotare l'esito in `docs/STATO.md`
    - [X] Ctrl+S / Ctrl+X come sequenze win32-input-mode
      - Dove: `src/control/app.rs` (codifica dei tasti verso il pane); `src/entity/term/pane.rs` (eventuale funzione pura di codifica, con test)
      - Come: per i Ctrl+lettera che ConPTY scarta inviare `CSI Vk;Sc;Uc;Kd;Cs;Rc _` (pressione e rilascio, es. Ctrl+S = `\x1b[83;31;19;1;8;1_`) invece del byte nudo, così conhost li consegna come tasti veri; le altre combinazioni restano invariate. Vale anche per Codex, opencode, Copilot e le shell; non per la sandbox Linux (non è ConPTY)
    - [X] Il focus della tastiera torna al terminale anche senza mouse
      - Dove: `src/boundary/ui/explorer/mod.rs` (`tree_focus`, focus dell'editor); `src/control/app.rs` (cambio pane da tastiera, `GotoTab`, attivazione da sidebar)
      - Come: oggi `tree_focus` si spegne solo con un click fuori dall'albero: se il focus passa a un pane da tastiera o dalla sidebar, editor e albero rilasciano la tastiera, così Ctrl+S non salva un file e Ctrl+X non taglia un file dell'albero mentre si scrive nel terminale. Test sul passaggio di focus

## Editor

- [X] Codifiche dei file oltre a UTF-8 (da verificare)
  - Dove: entity (nuovo `src/entity/text/encoding.rs`), boundary (`ui/explorer/editor.rs`, `system/git.rs`), control (`general_settings.rs`); `Cargo.toml` (`encoding_rs`)
  - Come: l'editor apre e salva UTF-8 (con o senza BOM), UTF-16 LE/BE con BOM, Windows-125x e ISO-8859-x con `encoding_rs` (Rust puro, portabile, ~0,5–1 MB); salvando mantiene la codifica del file. Fuori scopo: indovinare la codifica (chardetng), code page OEM 437/850, codifiche asiatiche nel menu, codifica per estensione o cartella
  - [X] Modello delle codifiche: rilevamento, decodifica, codifica (da verificare)
    - Dove: nuovo `src/entity/text/encoding.rs`; `Cargo.toml` (`encoding_rs`, senza feature in più; voce in `docs/STATO.md`)
    - Come: `Encoding` = UTF-8, UTF-8 BOM, UTF-16 LE/BE (sempre con BOM), Windows-1250…1258, ISO-8859-1…16 (etichetta per la barra di stato). `detect(bytes, default)`: un BOM decide; altrimenti UTF-8 se valido; altrimenti la predefinita. `decode` restituisce testo e codifica; `encode(text, enc)` → byte oppure errore con i caratteri non rappresentabili (primo carattere e riga). Il controllo dei byte `0` per i binari si salta se c'è un BOM UTF-16. Test per ogni caso
    - [X] Apertura e salvataggio dell'editor con la codifica del file (da verificare)
      - Dove: `src/boundary/ui/explorer/editor.rs` (`load_text`, `Editor::open`, `save`, `save_as`, campo `bom` → `encoding`, `draw_status`)
      - Come: `load_text` usa `detect`/`decode` invece di rifiutare i file non UTF-8; `save` codifica con la codifica del file: se un carattere non è rappresentabile il salvataggio non avviene e la nota della barra di stato lo dice, suggerendo «Salva con codifica… UTF-8». La barra di stato mostra la codifica vera (es. «Windows-1252», «UTF-16 LE»). Test esistenti aggiornati (il file `caf\xe8` ora si apre come Windows-1252) e di andata e ritorno
      - [X] Menu «Riapri con codifica» / «Salva con codifica» (da verificare)
        - Dove: `src/boundary/ui/explorer/editor.rs` (hit-test della codifica nella barra di stato, menu); `src/boundary/ui/explorer/mod.rs` (inoltro del click); `src/entity/i18n.rs`
        - Come: click sulla codifica nella barra di stato apre un menu con le due azioni e poi l'elenco delle codifiche. «Riapri» rilegge i byte dal disco con la codifica scelta (se il buffer è modificato chiede conferma: le modifiche si perdono); «Salva con codifica» cambia la codifica del buffer e salva subito (stesso errore sui caratteri non rappresentabili). Cursore a manina e tooltip sulla codifica
    - [X] Codifica predefinita nelle impostazioni (da verificare)
      - Dove: `src/entity/config.rs` (`editor_encoding`, default `windows-1252`); `src/control/app/general_settings.rs` (scelta nella categoria dell'editor); passaggio della predefinita all'explorer (`src/control/app.rs`)
      - Come: la codifica usata quando un file non ha BOM e non è UTF-8 valido; i file nuovi restano UTF-8 senza BOM. Valore sconosciuto in `config.toml` → Windows-1252
    - [X] Impostazioni del workspace (da verificare)
      - Dove: `src/control/workspace.rs` (`Tab`: nuovo campo `settings: WorkspaceSettings`); nuovo `src/entity/workspace_settings.rs` (modello, serde); `src/boundary/system/persist.rs` (in `layout.json`, campo opzionale: i layout vecchi si leggono ancora)
      - Come: impostazioni proprie di un workspace, salvate solo nel `layout.json` di Spritzer (niente file nella cartella del progetto). Per ora: `encoding: Option<String>` (codifica predefinita, `None` = quella globale) e `file_encodings: BTreeMap<percorso relativo, nome codifica>`. Test di andata e ritorno e di lettura di un `layout.json` senza il campo
      - [X] Ingranaggio e pannello delle impostazioni del workspace (da verificare)
        - Dove: `src/control/workspace.rs` / disegno della colonna WORKSPACE in `src/control/app.rs` (icona ⚙ sulla riga del workspace, visibile al passaggio del mouse e sul workspace attivo; hit-test, tooltip); nuovo `src/control/app/ws_settings.rs` (pannello sul modello di `general_settings.rs`: elenco di tab a sinistra, modulo a destra con `ui/form`); `src/boundary/ui/icons.rs`; `src/entity/i18n.rs`
        - Come: click sull'ingranaggio apre il pannello «Impostazioni del workspace «nome»» con una prima tab «Editor»; Esc chiude, si salva alla chiusura come le altre impostazioni. Le tab sono un elenco per poterne aggiungere altre in seguito
        - [X] Codifica predefinita del workspace (da verificare)
          - Dove: tab «Editor» di `src/control/app/ws_settings.rs`; `src/control/app.rs` (`switch_tab` e apertura: `explorer.set_default_encoding`)
          - Come: scelta «Codifica predefinita dei file» con prima voce «Come le impostazioni generali (Windows-1252)» più `Encoding::all()`. La predefinita usata dall'explorer è quella del workspace attivo, altrimenti quella globale, e si aggiorna al cambio di workspace. La regola di apertura resta: BOM, poi UTF-8 valido, poi la predefinita in best effort (mai un errore, salvo i binari); se la codifica è sbagliata si corregge con «Riapri con codifica» (dipende da: Codifica predefinita nelle impostazioni)
      - [X] Codifica scelta per file ricordata nel workspace (da verificare)
        - Dove: `src/boundary/ui/explorer/editor.rs` (`reopen_with`, `save_with`, `Editor::open`); `src/boundary/ui/explorer/mod.rs` (passaggio delle codifiche per file); `src/control/app.rs` (scrittura in `Tab::settings` e salvataggio del layout)
        - Come: la codifica scelta dalla barra di stato («Riapri con codifica» o «Salva con codifica») si salva in `file_encodings` del workspace attivo (percorso relativo alla sua cartella; file fuori dalla cartella: percorso assoluto). All'apertura una codifica ricordata vince sul rilevamento (`decode_as`, best effort), così il file si mostra subito giusto; scegliendo di nuovo la codifica rilevata in automatico la voce si toglie. Diff dello stesso file con la stessa codifica (dipende da: Menu «Riapri con codifica» / «Salva con codifica»)
    - [X] Diff e anteprima con la codifica del file (da verificare)
      - Dove: `src/boundary/system/git.rs` (lettura del file di lavoro e di `git show` per il diff); `src/boundary/ui/explorer/diff.rs`
      - Come: entrambe le versioni del diff si decodificano con `detect` (stessa predefinita) invece di `from_utf8_lossy`, così un file Windows-1252 o UTF-16 non mostra caratteri sbagliati né differenze finte su ogni riga

- [ ] Il cursore lampeggiante dei campi di testo rispetta i livelli
  - Dove: `src/boundary/platform/win32/window.rs` (`set_caret`); `src/boundary/ui/explorer/mod.rs` (`update_caret`); `src/boundary/ui/explorer/editor.rs` (disegno del cursore); `src/boundary/ui/form.rs` (`LineEdit`); `src/control/app.rs` (timer)
  - Come: oggi il cursore che lampeggia è il caret di sistema di Windows (`CreateCaret` in `update_caret`, creato per posizionare l'IME), che il sistema disegna sopra la finestra: copre popup e menu dell'editor (completamento, popup delle tabelle, tasto destro), pannelli dell'app (impostazioni, launcher, doppio Shift, `$env`) e altre aree (terminali, browser), perché dipende solo dal focus dell'editor e non da cosa c'è sopra. Il cursore visibile deve essere solo quello disegnato dall'app, nell'ordine dei livelli
  - [ ] Caret di sistema mai visibile
    - Dove: `src/boundary/platform/win32/window.rs` (`set_caret`: caret creato e tenuto nascosto, `HideCaret` esplicito); `src/boundary/ui/explorer/mod.rs` (`update_caret`, anche quando un popup o pannello copre l'editor o il focus va altrove)
    - Come: il caret di Windows resta solo come punto invisibile per la finestra dell'IME (in alternativa `ImmSetCompositionWindow` senza caret); si distrugge quando l'editor perde il focus. Verificare a mano che la composizione IME (es. giapponese) si apra ancora accanto al cursore e che nessun cursore lampeggi sopra i popup
    - [ ] Lampeggio del cursore disegnato
      - Dove: `src/boundary/platform/mod.rs` + `win32/` (`caret_blink_ms()` da `GetCaretBlinkTime`, `None` se Windows dice «non lampeggiare»); nuovo stato comune `Blink` in `src/boundary/ui/` (acceso/spento, ultimo input); `src/control/app.rs` (timer dedicato con `set_timer`/`kill_timer`)
      - Come: il cursore disegnato lampeggia alla velocità di Windows; ogni tasto o click lo riaccende e riavvia il conteggio (fermo mentre scrivi); dopo circa 30 s senza input resta acceso e il timer si ferma (niente CPU a vuoto); il timer gira solo se un campo di testo ha il focus. A ogni passo si ridisegna solo il necessario. Il cursore resta sotto popup e pannelli perché fa parte del disegno normale
      - [ ] Editor dei file e aree di testo dei moduli
        - Dove: `src/boundary/ui/explorer/editor.rs` (disegno del cursore, `text_caret`), `src/boundary/ui/explorer/api_form.rs`
        - Come: il cursore dell'editor (e delle aree del Modulo `.http`) segue `Blink`; senza focus resta il cursore attenuato fisso di oggi
      - [ ] Campi a riga singola (form::LineEdit)
        - Dove: `src/boundary/ui/form.rs` (`LineEdit` e disegno dei campi); chi li usa: impostazioni, popup doppio Shift, Cerca nei file, filtro dei risultati SQL, `$env`, launcher
        - Come: stesso lampeggio di `Blink` per il campo con il focus, sotto ai livelli che lo coprono

## Explorer

- [X] Colonna di sinistra ridimensionabile e nomi dei file interi (da verificare)
  - Dove: `src/control/workspace.rs` (`SidebarState`, `SIDEBAR_W`), `src/control/app.rs` (layout delle colonne, hit-test, cursore, trascinamento), `src/entity/config.rs`, `src/boundary/ui/explorer/` (albero dei file)
  - Come: la colonna di sinistra (workspace + albero dei file) oggi è larga 230 px fissi; si allarga e si stringe trascinando il bordo destro, e i nomi troncati mostrano un tooltip con il nome intero
  - [X] Larghezza variabile trascinando il bordo (da verificare)
    - Dove: `src/control/workspace.rs` (`left_w` in `SidebarState` al posto della costante nei 5 punti d'uso), `src/control/app.rs` (bordo trascinabile sul modello di `Drag::Resize` dell'editor, cursore ↔, evidenziazione durante il trascinamento, `relayout`), `src/entity/config.rs` (`sidebar_width`, default 230)
    - Come: larghezza fra 160 e 600 px (e mai oltre metà finestra); terminali ed editor si ridispongono subito; salvata in `config.toml` al rilascio. Doppio click sul bordo: si adatta al nome più lungo visibile nell'albero (entro i limiti); di nuovo doppio click torna a 230. Compressa/nascosta continuano a funzionare come prima e, riespansa, torna alla larghezza scelta. Test sui limiti e sul salvataggio
  - [X] Tooltip con il nome intero sui file troncati (da verificare)
    - Dove: `src/control/app/tooltip.rs` (`tooltip_at`), albero dei file in `src/boundary/ui/explorer/` (rettangolo e larghezza del nome per riga)
    - Come: passando sopra un file o una cartella il cui nome è tagliato dalla larghezza della colonna, dopo il solito ritardo compare il tooltip con il nome completo (non il percorso); sui nomi interi nessun tooltip

- [ ] Explorer visibile al primo avvio
  - Dove: `src/entity/config.rs` (`Config::default`, `explorer: true` al posto di `false`; test); nessun cambio in `src/control/app.rs` (`toggle_explorer` salva già lo stato)
  - Come: al primo avvio (nessun `config.toml`, o chiave `explorer` assente: `#[serde(default)]` prende il default) il pannello explorer è visibile; il pulsante lo nasconde e lo stato salvato vale per le aperture successive, come oggi. Chi ha già `explorer = false` nel file lo tiene: nessuna migrazione. Test: config vuoto → `explorer == true`; `explorer = false` letto resta `false`

## Agenti

- [X] Variabili d'ambiente per gli agenti («$env»)
  - Dove: entity (modello e parsing), boundary (DPAPI, popover UI), control (`app.rs`, glue nuovo `env_glue.rs`)
  - Come: elenco globale di variabili passate solo ai pane con un agente (Claude, Codex, opencode, Copilot), non alle shell semplici; si applicano all'avvio del processo perché su Windows l'ambiente di un processo già partito non si cambia da fuori, quindi gli agenti aperti si riavviano con resume
  - [X] Modello delle variabili e unione con l'ambiente
    - Dove: nuovo `src/entity/agent_env.rs`; `src/entity/config.rs` (sezione `[agent_env]`)
    - Come: `EnvVar { name, value, target: Tutti|Claude|Codex|OpenCode|Copilot, secret, enabled }`; variabili comuni + profili con nome (`profiles`, `active`): il profilo attivo vince sui comuni. `resolve(agent, system_env) -> Vec<(nome, valore)>`: i valori di Spritzer vincono su quelli di sistema, `${VAR}` nel valore espande quello esistente (es. `PATH=C:\tools;${PATH}`), nomi Windows confrontati senza maiuscole. Impronta (hash) del risultato per sapere se un pane è aggiornato. Test
    - [X] Riga stile IntelliJ `NOME=valore;NOME2=valore2`
      - Dove: `src/entity/agent_env.rs`
      - Come: `parse_line` e `to_line`: `;` separa le variabili, il primo `=` separa nome e valore (gli altri restano nel valore), `\;` e `\\` per i caratteri letterali; spazi ai bordi tolti, nomi vuoti o non validi segnalati. `to_line` esclude i segreti. Test di andata e ritorno
    - [X] Import da file `.env`
      - Dove: `src/entity/agent_env.rs`
      - Come: righe `NOME=valore`, `export NOME=valore`, commenti `#`, valori tra virgolette singole o doppie; aggiunge o aggiorna per nome nell'elenco o profilo corrente. Test
    - [X] Segreti cifrati con DPAPI
      - Dove: nuovo `src/boundary/platform/win32/dpapi.rs` (`CryptProtectData`/`CryptUnprotectData`, ambito utente); salvataggio in `src/entity/config.rs`
      - Come: le variabili con `secret` si salvano in `config.toml` solo cifrate (base64 del blob DPAPI), mai in chiaro; se la decifratura fallisce (altro utente o altra macchina) la variabile resta in elenco ma disattivata e segnalata. Per gli altri sistemi operativi il contratto resta (cifratura del portachiavi di sistema da fare)
    - [X] Passaggio delle variabili all'avvio degli agenti
      - Dove: `spawn_pane` in `src/control/app.rs`; `src/control/workspace.rs` (`Program::is_agent`, `Program::Resume`)
      - Come: per i programmi agente (anche `Program::Resume`) si aggiungono all'`env` dello `Spawn` le variabili risolte per quell'agente; le shell (PowerShell, Git Bash, WSL) e la sandbox Linux no. Il pane ricorda l'impronta delle variabili con cui è partito
  - [X] Pulsante «$env» nella barra delle tab
    - Dove: `src/control/app.rs` (disegno vicino al pulsante ◔ del pannello consumo, hit-test, cursore a manina); `src/entity/i18n.rs`
    - Come: pulsante testuale «$env» a sinistra di ◔; mostra il numero di variabili attive o il nome del profilo attivo («$env 3», «$env dev») e un pallino arancione se ci sono agenti da riavviare. Il click apre o chiude il popover
    - [X] Popover delle variabili
      - Dove: nuovo `src/boundary/ui/env_popover.rs`; `src/control/app/env_glue.rs` (tastiera, click, salvataggio)
      - Come: riquadro agganciato sotto il pulsante, come il pannello consumo; in cima la tendina del profilo («nessuno», «dev», … con nuovo/rinomina/elimina), poi la tabella NOME / VALORE / destinatario / segreto (`••••`, occhio per mostrare) / casella attiva, `+` per aggiungere e `×` per togliere; Esc chiude, i nomi duplicati o non validi sono segnalati in rosso. Si salva in `config.toml` alla chiusura (dipende da: Modello delle variabili e unione con l'ambiente)
      - [X] Campo riga stile IntelliJ nel popover
        - Dove: `src/boundary/ui/env_popover.rs`
        - Come: campo su una riga dove si scrive o incolla `A=1;B=2`: Invio lo spezza in righe (aggiunge o aggiorna per nome); tasto «Copia come riga» per il contrario, segreti esclusi (dipende da: Riga stile IntelliJ `NOME=valore;NOME2=valore2`)
      - [X] Pulsante «Importa .env»
        - Dove: `src/boundary/ui/env_popover.rs`; `src/control/app/env_glue.rs` (finestra di scelta file)
        - Come: apre la scelta del file e importa nel profilo corrente (dipende da: Import da file `.env`)
  - [X] Riavvio con resume degli agenti con variabili vecchie
    - Dove: `src/control/app/env_glue.rs`; `src/control/app.rs` (pane); `src/control/workspace.rs` (`Program::Resume`); `src/boundary/system/sessions.rs` (sessione del pane)
    - Come: un agente è «da riavviare» se l'impronta con cui è partito è diversa da quella attuale. Il riavvio chiude il processo e riapre nello stesso pane `Program::Resume` con l'ID della sessione di quel pane (Claude dalla sessione attiva per pid o dagli hook, Codex dal rollout, opencode dal db, Copilot da `session-state`), così con più pane nella stessa cartella non si riprende quella sbagliata; se l'ID non si trova ripiega su `--continue` / `resume --last`. Gli agenti al lavoro (stato «in esecuzione») si saltano e restano segnalati (dipende da: Passaggio delle variabili all'avvio degli agenti)
    - [X] Tasto «Riavvia tutti» nel popover
      - Dove: `src/boundary/ui/env_popover.rs`; `src/control/app/env_glue.rs`
      - Come: visibile quando ci sono agenti da riavviare, con il loro numero; riavvia tutti quelli fermi o in attesa di input e riporta quanti sono stati saltati perché al lavoro (dipende da: Popover delle variabili)
    - [X] Icona di riavvio nell'intestazione del pane
      - Dove: intestazione dei pane in `src/control/app.rs` (accanto a «–»/«×»); `src/boundary/ui/icons.rs`
      - Come: icona ⟳ arancione con tooltip «Variabili cambiate: riavvia con resume» sui soli pane da riavviare; il click riavvia quel pane (se sta lavorando, chiede conferma)
  - [ ] ~~Iniezione dal vivo senza riavvio~~ (scartata: l'ambiente di un processo Windows già avviato non si può cambiare; `CLAUDE_ENV_FILE` copre solo i comandi Bash di Claude e ha bug noti su resume e PowerShell)

## Ricerca

- [X] Popup doppio Shift: campo di ricerca completo, popup che si allarga col testo, pulsanti di modalità (da verificare)
  - Dove: `src/boundary/ui/file_finder.rs` (campo, layout, disegno, hit-test); `src/control/app/file_finder_glue.rs` (appunti, opzioni della ricerca nel testo); stato condiviso con `src/control/app/text_finder_glue.rs`
  - Come: tre rami indipendenti sullo stesso popup (lista unica FILE + TESTO NEI FILE); i nomi dei file restano sempre fuzzy, le modalità valgono solo per la sezione «TESTO NEI FILE»
  - [X] Copia e incolla nel campo di ricerca come in un campo di testo (da verificare)
    - Dove: `src/boundary/ui/file_finder.rs` (cursore e selezione nella query, `key`/`char`, click e trascinamento); `src/control/app/file_finder_glue.rs` (`boundary::platform::clipboard`)
    - Come: `Ctrl+V` incolla (un testo su più righe intero: vedi «Ricerca di uno snippet»), `Ctrl+C`/`Ctrl+X` sulla selezione, `Ctrl+A` seleziona tutto, `Shift`+frecce/`Home`/`Fine` selezionano, `Ctrl`+frecce a parole, tasto destro incolla; ogni modifica rilancia la ricerca come la digitazione. Riusare se possibile il campo di testo di Cerca nei file (`text_finder.rs`) invece di riscriverlo
  - [X] Popup che si allarga col testo (da verificare)
    - Dove: `src/boundary/ui/file_finder.rs` (`rect`, `MAX_W`, misura del testo con il renderer)
    - Come: la larghezza segue la più larga fra query e righe visibili (percorsi e riga trovata), da 760 px fino a ~90% della finestra, e si restringe quando il testo si accorcia; oltre il massimo il testo si taglia con «…» come oggi. Niente salti a ogni tasto: si allarga subito, si restringe solo quando cambia l'elenco
  - [X] Pulsanti «Aa» maiuscole/minuscole, «ab» parola intera, «.*» espressione regolare (da verificare)
    - Dove: `src/boundary/ui/file_finder.rs` (levette nel campo, come in `text_finder.rs`); `src/control/app/file_finder_glue.rs` (`SearchOpts` della ricerca nel testo); opzioni condivise con `src/control/app/text_finder_glue.rs`
    - Come: levette a destra del campo con tooltip e scorciatoie `Alt+C`/`Alt+W`/`Alt+R`; cambiano solo la ricerca di «TESTO NEI FILE» e la rilanciano; stesse opzioni di Cerca nei file (`Ctrl+Alt+F`), ricordate finché l'app è aperta. Regex non valida: «Regex non valida: …» al posto dei risultati del testo, i file restano visibili, nessun blocco. Con la regex la soglia di 3 caratteri resta
- [X] Indice in RAM più leggero: una sola copia compatta dell'elenco dei file, scarico rapido dei workspace non attivi (da verificare)
  - Dove: `src/entity/index/files.rs` (`FileList`), `src/entity/index/lifecycle.rs` (`UNLOAD_AFTER_SECS`, `needs_reconcile`, `Input::Busy`), `src/boundary/system/index/mod.rs` (coordinatore, `job_load`), `overlay.rs`, `search.rs`, `src/entity/index/spx.rs`, `src/control/app/file_finder_glue.rs`
  - Come: base del `.spx` e scoperta condividono lo stesso `Arc` quando coincidono; percorsi in un'unica stringa con offset; un indice non attivo e senza lavori si scarica dopo 10 s e si ricarica in background al ritorno (le ricerche aspettano la ricarica), saltando la riconciliazione se il workspace è stato lasciato da meno di 3 minuti senza overflow del monitor dei file
  - [X] Scarico degli indici non attivi dopo 10 s (era 45 s) (da verificare)
    - Dove: `src/entity/index/lifecycle.rs` (`UNLOAD_AFTER_SECS`)
    - Come: stesse regole di prima (mai con lavori in corso o in coda, riconciliazione in corso o cambiamenti non assorbiti; ricarica in background al ritorno; riconciliazione saltata se allineato da meno di 3 minuti); il giro della politica è ogni secondo
- [X] Ricerca di uno snippet su più righe nel doppio Shift (incolla, Shift+Invio) (da verificare)
  - Dove: `src/boundary/ui/file_finder.rs` (campo su più righe), `src/control/app/file_finder_glue.rs` (`is_snippet`, apertura del blocco), `src/entity/text/search.rs` (`is_multiline`, `normalize_eol`, `Searcher::find_blocks`), `src/entity/index/trigram.rs` (piano dei candidati), `src/boundary/system/index/search.rs` (`Matcher::scan`, `Hit::block_end`), `src/boundary/ui/explorer/{editor,search_hooks}.rs` (`reveal_block`, `open_block`); anche Cerca nei file (`src/boundary/ui/text_finder.rs`, `src/control/app/text_finder_glue.rs`)
  - Come: `Ctrl+V`/tasto destro incollano tutto (`\r\n` → `\n`, senza gli a capo in coda), `Maiusc+Invio` va a capo, `Invio` apre la voce scelta; il campo cresce fino a 8 righe e poi scorre, il popup si allunga e risale; `↑`/`↓` muovono il cursore fra le righe del campo e passano alla lista dalla prima/ultima riga, `Home`/`Fine` vanno a inizio/fine riga. Con uno snippet la sezione FILE sparisce (il fuzzy sui nomi con un blocco di codice non ha senso) e «TESTO NEI FILE» cerca il blocco esatto: `\r\n` nei file vale `\n`, maiuscole e parola intera come sempre, con la regex `\n` attraversa le righe e `^`/`$` restano inizio/fine riga; trigrammi solo da sequenze che non attraversano un fine riga. Una voce per file con le occorrenze e la prima riga del blocco, `Invio` apre il file con tutto il blocco selezionato; documenti non salvati compresi. In Cerca nei file (`Ctrl+Alt+F`) stesso incolla e `Maiusc+Invio`, campo di una riga con gli a capo mostrati come «↵»

## Codice

- [X] Refactoring di app.rs: da 4399 righe a circa 600 (da verificare)
  - Dove: `src/control/app.rs` e nuovi moduli figli in `src/control/app/` (stesso schema `impl App` dei `*_glue.rs`); `src/entity/` per la logica pura
  - Come: oggi `app.rs` contiene struttura, avvio, smistamento degli eventi, disegno, tastiera, mouse, ciclo di vita dei pane, workspace, menu e impostazioni. Il comportamento non deve cambiare. Va fatto prima delle feature SQL e senza altri branch aperti su `app.rs`, per evitare conflitti. Verifica a ogni passo: `cargo build`, `cargo test`, `cargo clippy`, `scripts/check-layers.ps1`; alla fine una lista di prove a mano da spuntare (split, chiusura e sfondo dei pane, deck, workspace e selettore, menu del tasto destro e del «+», tasti e azioni, incolla, rotellina, divisori, colonna di sinistra, browser, impostazioni, avvio con argomenti come `wt.exe`)
  - [X] Divisione di app.rs in moduli (solo spostamenti) (da verificare)
    - Dove: `src/control/app.rs` → `app/startup.rs` (`run`, `start_failure`, `host_threads`, `sandbox_mount`), `app/paint.rs` (`paint`, `agent_rows`, `status_line`, `state_color`, `tab_close_rect`), `app/keys.rs` (`on_key_down`, `on_char`, `run_action`, `send_input`, `paste`/`paste_text`, `win32_ctrl_seq`, `special_key`), `app/mouse.rs` (`on_mouse_down/up/move`, `on_click`, `on_right_click`, `on_wheel`, `cursor_at`, `external_cursor_at`, divisori), `app/panes.rs` (`PaneIo`, `PaneState`, spawn, split, chiusura, sfondo, `show_pane`, `swap_pane`, deck, `place_new_pane`, `drain_inbox`, timer del prompt, `set_state`), `app/workspaces.rs` (selettore e rettangoli dell'intestazione, `new/close/drop/switch` dei workspace, `restore`, `save`), `app/geometry.rs` (`sidebar_w`, `pane_area`, browser, `tab_bar`, deck), `app/menus.rs` (`MenuCtx`, `open_menu`, `run_menu`, `tabs_menu`, `plus_menu`), `app/settings_glue.rs` (pannello impostazioni)
    - Come: un solo agente col modello pesante, in sequenza, un modulo per commit con build e test verdi dopo ognuno; il codice si sposta così com'è, cambiano solo `use` e visibilità (`pub(super)`). In `app.rs` restano `App`, `Handler`, `handle_main` e gli helper comuni (`invalidate`, `dip`, `focused`). Annotare la nuova mappa in `docs/ARCHITETTURA.md`
    - [X] Disegno spezzato per zona (da verificare)
      - Dove: `src/control/app/paint.rs`
      - Come: `paint` (415 righe) diventa una sequenza di funzioni per zona (sfondo e tema, colonna di sinistra, barra delle tab/deck, pane e intestazioni, colonna AGENTI, browser, barra di stato, popup e menu sopra tutto), ognuna sotto le 80 righe; stesso ordine di disegno
    - [X] Tastiera spezzata per contesto (da verificare)
      - Dove: `src/control/app/keys.rs`
      - Come: `on_key_down` (270 righe) diventa una catena di gestori per chi ha il focus (rinomina, popup e finder, impostazioni, explorer ed editor, browser, prefisso `Ctrl+B`, terminale), ognuno restituisce se ha consumato il tasto; `run_action` divisa per gruppo di azioni (pane, workspace, finestre e pannelli). Stessa precedenza di oggi
    - [X] Smistamento degli eventi e mouse spezzati (da verificare)
      - Dove: `src/control/app.rs` (`handle_main`), `src/control/app/mouse.rs`
      - Come: `handle_main` (250 righe) resta una `match` di una riga per evento verso metodi nominati; `on_mouse_down`, `on_click` e `on_mouse_move` divise per zona colpita (sidebar, tab, intestazioni, divisori, pane), con la stessa precedenza
    - [X] Logica pura in entity, con test (da verificare)
      - Dove: `src/entity/keys.rs` (o `term`) per `win32_ctrl_seq`/`special_key` (con il test esistente `ctrl_s_x_as_win32_input`); `src/entity/` per `start_failure` (messaggio dai codici d'uscita), colore dello stato, scelta dell'asse dello split (`split_axis`, `split_fits`), calcoli di geometria senza `App`
      - Come: solo dove la funzione non usa UI né sistema; `control` le chiama. Ogni funzione spostata ha test
  - [X] Avviso sui file troppo grandi (da verificare)
    - Dove: `scripts/check-layers.ps1`; `docs/ARCHITETTURA.md`
    - Come: elenca come avviso, senza cambiare il codice d'uscita, i file `.rs` di `src/` oltre 1500 righe (escluso il blocco `#[cfg(test)]`). `explorer/mod.rs` (4083 righe) resta fuori da questo piano: comparirà nell'avviso

## SQL

- [ ] spritzer-sql: interrogare i database delle connessioni di Spritzer da riga di comando e da MCP
  - Dove: nuovo eseguibile console `spritzer-sql.exe` (`[[bin]]` in `Cargo.toml`, il crate diventa libreria + due binari); `src/entity/sql.rs`; `src/boundary/system/sql*`; `src/boundary/cli/`; `src/control/app/sql_settings.rs`; `scripts/package.ps1`
  - Come: `spritzer-sql --list-connections` e `spritzer-sql --connection NOME --query "…"` usano le connessioni configurate nel pannello, senza l'app aperta: leggono `config.toml` e la password dalla Gestione credenziali (mai prompt: senza password salvata errore). Il nome `spritzer-sql` (e non `spritzer-db`) lascia spazio ad altri accessi ai dati in futuro. Niente alias `spritzer.exe --sql-client`: l'exe GUI non può scrivere bene in console
  - [X] Idoneità alla CLI e permesso di modifica nel modello della connessione (da verificare)
    - Dove: `src/entity/sql.rs` (`SqlConnection`: `cli_writes: bool`, `cli_ok: String`; `fingerprint()`, `cli_status(has_password)`)
    - Come: una connessione è idonea se l'impronta salvata in `cli_ok` all'ultima prova riuscita è uguale a quella attuale (driver, DSN, motore, server, porta, database, SID, utente, autenticazione, opzioni; nome, gruppo, colore e sola lettura non contano) e, con autenticazione a password, la password è salvata. `cli_status` restituisce idonea o il motivo (mai provata, parametri cambiati dopo la prova, password non salvata). `cli_writes` (spento di default) consente INSERT/UPDATE/DELETE/MERGE/DDL dalla CLI e da MCP. Test sull'impronta e sui motivi
    - [X] Prova riuscita che rende idonea e sezione «CLI e MCP» nel modulo della connessione (da verificare)
      - Dove: `src/control/app/sql_settings.rs` (esito di `B_TEST`, nuovi campi e anteprima); `src/entity/i18n.rs`
      - Come: una prova riuscita salva l'impronta in `config.toml`. Nuova sezione «CLI e MCP»: stato («Idonea alla CLI» / «Non idonea: <motivo>» con «Prova connessione»), toggle «Consenti modifiche dalla CLI e da MCP». Nelle anteprime in fondo, sotto «Comando per il terminale», un'anteprima copiabile «Comando spritzer-sql» con il percorso di `spritzer-sql.exe` accanto all'exe e il nome della connessione tra virgolette: `"…\spritzer-sql.exe" --connection "NOME" --query "SELECT 1"`
  - [X] Esecuzione sincrona di uno script fuori dall'app (da verificare)
    - Dove: `src/boundary/system/sql.rs` (o nuovo `system/sql_exec.rs`), riusando le parti di ODBC, `sql_sqlite.rs` e `sql_oracle_native.rs`; `src/entity/sql.rs` (divisione delle istruzioni, `modifies_data`)
    - Come: funzione bloccante, senza thread della UI né `Waker`: apre la connessione con la password dai segreti, divide lo script come l'editor, esegue un'istruzione dopo l'altra e restituisce per ciascuna risultati (colonne, righe come testo, troncamento), righe toccate e messaggi; si ferma al primo errore (con la posizione). Rifiuta lo script prima di eseguire se contiene istruzioni che modificano e `cli_writes` è spento. Con modifiche consentite: tutto in una transazione, commit alla fine, rollback al primo errore; `autocommit` la disattiva. Limite di righe e timeout da `[sql]` (`row_limit`, `timeout`), sovrascrivibili. Test con SQLite su un file temporaneo
  - [ ] Eseguibile console spritzer-sql.exe
    - Dove: `Cargo.toml` (`[lib]` + `[[bin]] spritzer-sql`, sottosistema console); nuovo `src/lib.rs` (i moduli `entity`/`control`/`boundary` passano lì, `src/main.rs` resta l'app GUI); nuovo `src/bin/spritzer-sql.rs` + `src/boundary/cli/sql_client.rs`; `scripts/package.ps1`, `scripts/build-arm64.ps1`, `scripts/check-layers.ps1`; `docs/ARCHITETTURA.md`, `docs/STATO.md`
    - Come: un exe console, così PowerShell lo attende e l'output arriva in console come per qualunque CLI. Analisi degli argomenti, `--help`, `--version`; stdout per i dati, stderr per messaggi e errori; codici di uscita: 0 riuscito, 1 errore SQL o di connessione, 2 argomenti sbagliati, 3 connessione non idonea o modifica non consentita. Impacchettato accanto a `spritzer.exe` (anche ARM64)
    - [ ] --help che descrive cosa fa spritzer-sql
      - Dove: `src/boundary/cli/sql_client.rs` (testo dell'aiuto); `src/entity/i18n.rs` se tradotto
      - Come: `spritzer-sql --help` (anche `-h`, e senza argomenti) stampa su stdout, con codice di uscita 0: a cosa serve (interrogare dalla riga di comando i database delle connessioni configurate nella scheda SQL di Spritzer), la sintassi di ogni comando e opzione (`--list-connections [--all]`, `--connection NOME --query "…" | --file F | --query -`, `--format`, `--max-rows`, `--timeout`, `--autocommit`, `--tables`, `--describe`, `--mcp`, `--mcp install/uninstall`, `--version`), le regole (solo connessioni con una prova riuscita, modifiche solo se consentite nella connessione, password dalla Gestione credenziali), i codici di uscita ed esempi pronti da copiare. Un argomento sbagliato stampa l'errore e rimanda a `--help` (codice 2). Ogni foglia sotto che aggiunge un comando o un'opzione aggiorna anche questo testo; un test controlla che ogni opzione riconosciuta compaia nell'aiuto
    - [ ] --list-connections (dipende da: Idoneità alla CLI e permesso di modifica nel modello della connessione)
      - Dove: `src/boundary/cli/sql_client.rs`
      - Come: di default solo le idonee: nome, gruppo, motore, server/database, sola lettura, modifiche consentite; `--all` aggiunge le non idonee con il motivo. Rispetta `--format` (tabella di testo di default, `tsv`, `csv`, `json`, `markdown`)
    - [ ] --connection NOME --query / --file / stdin (dipende da: Esecuzione sincrona di uno script fuori dall'app; Idoneità alla CLI e permesso di modifica nel modello della connessione)
      - Dove: `src/boundary/cli/sql_client.rs`; `src/entity/sql_view.rs` (tabella di testo ed esportazioni già pronte)
      - Come: nome cercato senza distinguere le maiuscole; connessione inesistente o non idonea = errore col motivo. Script da `--query "…"`, `--file query.sql` o `--query -` (stdin). Output per risultato: tabella di testo di default, `--format tsv|csv|json|markdown` riusa le esportazioni; righe toccate, troncamento e messaggi su stderr. Opzioni `--max-rows N`, `--timeout S`, `--autocommit`
    - [ ] --tables e --describe (dipende da: Esecuzione sincrona di uno script fuori dall'app)
      - Dove: `src/boundary/cli/sql_client.rs`; `src/boundary/system/sql_catalog.rs` (lettura un ramo alla volta, versione sincrona)
      - Come: `--tables [schema]` elenca tabelle e viste (schema predefinito se manca), `--describe [schema.]tabella` mostra colonne (tipo, null, chiave), vincoli e indici come il popup Ctrl+click. Stesse regole di idoneità e `--format`
    - [ ] Server MCP: spritzer-sql --mcp
      - Dove: nuovo `src/boundary/cli/sql_mcp.rs` (JSON-RPC su stdio come `cli/mcp.rs`)
      - Come: server autonomo (non serve l'app aperta) con i tool `sql_list_connections`, `sql_query` (connessione, script, max_rows), `sql_list_tables`, `sql_describe_table`: stesse regole della CLI (solo connessioni idonee, modifiche solo con `cli_writes`, limiti). Risultati come testo tabellare con troncamento esplicito; istruzioni del server che spiegano quando usarlo
      - [ ] Registrazione dell'MCP: --mcp install/uninstall e sezione «MCP» nelle impostazioni SQL
        - Dove: `src/boundary/cli/sql_mcp.rs` (`install`/`uninstall`, come `cli/mcp.rs` per Claude Code, Codex, Copilot); `src/control/app/sql_settings.rs` (impostazioni generali di `[sql]`)
        - Come: nelle impostazioni generali della scheda SQL una sezione «MCP spritzer-sql» con lo stato per agente (registrato / no), pulsanti «Registra in Claude Code / Codex / Copilot», «Rimuovi» e la riga da copiare per farlo a mano. La registrazione punta al percorso di `spritzer-sql.exe` accanto all'exe

- [X] Nuovo flusso del modulo della connessione: Collegamento → Motore → Driver (da verificare)
  - Dove: `src/control/app/sql_settings.rs` (`sql_conn_items`, `sql_apply`, scelte); `src/entity/sql.rs`; `src/boundary/system/sql.rs` (driver e DSN installati)
  - Come: oggi l'ordine è Collegamento → Driver → Motore (dedotto dal driver). Diventa: «Collegamento» (Driver ODBC / DSN di Windows), poi «Motore», poi il driver (o il DSN) tra quelli di quel motore, con la possibilità di scaricare quelli mancanti
  - [X] Motore obbligatorio e migrazione delle connessioni senza motore (da verificare)
    - Dove: `src/entity/sql.rs` (lettura di `[[sql.connections]]`, `Engine::Generic` mostrato come «Altro (ODBC)»)
    - Come: una connessione con `engine` vuoto riceve al caricamento il motore dedotto dal driver e lo scrive in `config.toml` al primo salvataggio; le connessioni nuove partono senza motore e il modulo chiede di sceglierlo prima del driver. «Altro (ODBC)» ammette qualunque driver. Test sulla migrazione
    - [X] Elenco dei driver di un motore con stato (da verificare)
      - Dove: `src/entity/sql.rs` (funzione pura `driver_choices(engine, installed, packages)`)
      - Come: per un motore: prima i driver installati adatti (il migliore in cima), poi «integrato» per Oracle (`oracledb`) e SQLite, poi i pacchetti winget non installati come «da scaricare · <serie>». Con «Altro (ODBC)» tutti gli installati. Test per ogni motore
      - [X] Menu del driver nel modulo, con scaricamento (da verificare)
        - Dove: `src/control/app/sql_settings.rs` (ordine dei campi, `F_DRIVER`, `B_USE_DRIVER`/`B_VER_OPEN`/`B_VER_INSTALL` assorbiti nel menu); `src/entity/i18n.rs`
        - Come: campi nell'ordine Collegamento → Motore → Driver → server… Il menu del driver usa `driver_choices`; scegliendo una voce «da scaricare» si chiede la versione (più recente di default, elenco di winget come oggi) e si avvia l'installazione; tornando nella finestra i driver si rileggono e quello installato si seleziona da solo. Cambiare motore svuota un driver non adatto. Avviso se il driver scelto non è più installato
    - [X] DSN di Windows filtrati per motore (da verificare)
      - Dove: `src/boundary/system/sql.rs` (elenco dei DSN utente e di sistema con il loro driver, `SQLDataSources`); `src/control/app/sql_settings.rs` (`F_DSN` diventa una scelta)
      - Come: con Collegamento = DSN, dopo il motore un menu con i DSN il cui driver è di quel motore (tutti con «Altro (ODBC)»), con l'indicazione utente/sistema; resta possibile scrivere un nome a mano. Errore di lettura mostrato nel campo

- [ ] Pollici delle scrollbar trascinabili nell'SQL
  - Dove: nuovo `src/boundary/ui/scrollbar.rs` (geometria del pollice e trascinamento, estratti da `ui/explorer/editor.rs`, `drag_thumb`/`vthumb`/`hthumb`)
  - Come: un widget comune: disegna la traccia e il pollice sottili a tema, dice se un punto è sul pollice o sulla traccia, converte lo spostamento del mouse in scorrimento. Premere sul pollice e trascinare scorre (verticale e orizzontale); click sulla traccia fuori dal pollice = una pagina in quella direzione. L'editor passa al widget senza cambiare comportamento
  - [X] Griglia dei risultati (da verificare)
    - Dove: `src/boundary/ui/explorer/sql_panel.rs` (`Drag`, `mouse_down`/`mouse_drag`, `clamp_scroll`, disegno della griglia)
    - Come: barra verticale a destra e orizzontale in basso, visibili solo se il contenuto eccede; il trascinamento non avvia la selezione delle celle. Anche in modalità testo
  - [X] Messaggi e traccia (da verificare)
    - Dove: `src/boundary/ui/explorer/sql_panel.rs` (`msg_scroll`, `trace_scroll`, `Drag::Msgs`)
    - Come: barra verticale trascinabile; trascinarla nella traccia spegne il «segui in fondo» finché non si torna in fondo
  - [X] Visualizzatore di valore e vista record (da verificare)
    - Dove: `src/boundary/ui/explorer/sql_viewer.rs` (`scroll`, oggi disegna solo un indicatore); `src/boundary/ui/explorer/sql_panel.rs` (vista record)
    - Come: barre verticali (e orizzontale dove il testo non va a capo) trascinabili
  - [ ] Pannello impostazioni SQL (a metà: pollice trascinabile nel modulo; nell'elenco delle connessioni solo click sulla traccia, manca il glue in `control/app/conn_editor.rs` — `ui.list.drag_to`/`mouse_up`/`dragging` — e la cattura del mouse in `settings_click`/`on_mouse_up`, da fare dopo il refactoring di app.rs)
    - Dove: `src/boundary/ui/conn_list.rs` (elenco delle connessioni), `src/boundary/ui/form.rs` (modulo a destra)
    - Come: barre verticali trascinabili nell'elenco e nel modulo; vale anche per le schede SSH e Generali che usano gli stessi widget

- [ ] Filtro dei risultati SQL (Ctrl+F) come un campo di testo completo
  - Dove: `src/boundary/ui/explorer/sql_panel.rs` (`filter_focus`, `char_unit`, `set_filter`, disegno del campo); `src/boundary/ui/form.rs` (`LineEdit`, già usato dal popup doppio Shift); appunti nel glue (`src/control/app.rs` o `sql_hooks.rs`, `boundary::platform::clipboard`)
  - Come: oggi il campo accetta solo caratteri scritti. Diventa un `form::LineEdit`: cursore, selezione con Shift+frecce, Home/Fine, Ctrl+frecce, Ctrl+A e col mouse, Ctrl+C/Ctrl+X sulla selezione (senza selezione Ctrl+C copia tutto il filtro, non le celle), Ctrl+V incolla (gli a capo diventano spazi), Ctrl+Backspace cancella la parola. Ogni modifica rifiltra come la digitazione; con il focus sulla griglia Ctrl+C continua a copiare le celle

## Onboarding

- [ ] Primo avvio: schermata vuota che porta alla prima azione
  - Dove: nuovo `src/boundary/ui/welcome.rs` (disegno e hit-test, sul modello di `launcher.rs`); nuovo `src/control/app/welcome_glue.rs`; `src/control/app.rs` (al posto della riga ««+» o Ctrl+B Spazio per iniziare» del segnaposto); `src/entity/i18n.rs`
  - Come: quando non c'è nessun workspace, al centro un riquadro con nome e una riga su cosa fa Spritzer, i pulsanti «Apri una cartella», «Avvia Claude Code», «Avvia Codex», «Apri un terminale» e 4 scorciatoie essenziali. Sparisce appena si apre qualcosa; con la finestra stretta le scorciatoie si nascondono prima dei pulsanti
  - [ ] Pulsanti di avvio nella schermata vuota
    - Dove: `src/boundary/ui/welcome.rs` (`WelcomeEvent`); `src/control/app/welcome_glue.rs` (avvio via `Launchable` → `place_new_pane`, come il launcher)
    - Come: «Apri una cartella» apre la scelta della cartella di Windows e poi il launcher già impostato su quella cartella; Esc nella scelta non fa nulla. I pulsanti degli agenti compaiono solo se il comando (`claude_command`, `codex_command` o quello predefinito) si trova nel PATH, e partono nella cartella dell'utente. «Apri un terminale» avvia la shell predefinita. Frecce, Tab e Invio funzionano come i clic
  - [ ] Scorciatoie lette dai keybinding attivi (dipende da: Foglio delle scorciatoie (Ctrl+B ? e F1))
    - Dove: `src/boundary/ui/welcome.rs`; `src/entity/keymap.rs` (etichetta di un'azione, come `first_label`)
    - Come: le righe «avvia qualcosa», «dividi», «cerca», «tutte le scorciatoie» mostrano i tasti configurati, non testo fisso; se un'azione non ha tasto la riga non compare. «Tutte le scorciatoie» è anche un link che apre il foglio
  - [ ] Revisione dei valori predefiniti per partire senza configurare
    - Dove: `src/entity/config.rs` (`Config::default` e test); `docs/STATO.md` se cambia una scelta
    - Come: ogni valore predefinito si controlla chiedendosi se un utente nuovo dovrebbe cambiarlo per far funzionare l'app; quelli da cambiare si correggono (come «Explorer visibile al primo avvio» nella sezione Explorer). Si annota in `docs/STATO.md` cosa è cambiato e perché

- [ ] Foglio delle scorciatoie (Ctrl+B ? e F1)
  - Dove: nuovo `src/boundary/ui/shortcuts.rs` (overlay); nuovo `src/control/app/shortcuts_glue.rs`; `src/entity/keymap.rs` (nuova `Action::ShowShortcuts`, default `Ctrl+B ?` e `F1`, elenco delle azioni con nome e area); `src/entity/i18n.rs`
  - Come: overlay a tutta finestra con le scorciatoie divise per area (pane, tab e workspace, explorer ed editor, ricerca, agenti), generate dai keybinding attivi, comprese quelle cambiate in `config.toml`. Campo in alto che filtra per nome o tasto (`launcher::matches`), Esc chiude, rotella e PagSu/PagGiù scorrono. Si apre anche da una voce del menu. F1 non arriva più ai terminali finché è legata all'azione; si può togliere in `config.toml`

- [ ] Suggerimenti alla prima occasione
  - Dove: nuovo `src/entity/onboarding.rs` (`Hint`, `next_hint`, test); `src/entity/config.rs` (`hints_seen: BTreeSet<String>`, `hints: bool`, entrambi `#[serde(default)]`); `src/boundary/ui/tooltip.rs` (riquadro con freccia e chiusura); nuovo `src/control/app/hints_glue.rs`
  - Come: un riquadrino con freccia vicino al punto giusto, una volta sola, chiuso da clic o Esc (chiuderlo lo segna come visto). Un solo suggerimento alla volta; se il pane attivo ha ricevuto input negli ultimi 3 s il suggerimento aspetta. Cinque suggerimenti: primo agente avviato (colonna AGENTI), primo agente `blocked` (suono e notifica), primo split (trascina il divisore), secondo workspace (ogni cartella ha il suo layout), primo cambio di `$env` con agenti da riavviare (icona ⟳)
  - [ ] Modello dei suggerimenti
    - Dove: `src/entity/onboarding.rs`; `src/entity/config.rs`
    - Come: `next_hint(evento, visti, attivi, ultimo_input) -> Option<Hint>` pura e testata: niente se `hints` è spento, se è già visto, se ne è aperto un altro o se l'utente sta scrivendo (in quel caso resta in attesa e riprova al prossimo evento). Id stabili in stringa per `hints_seen`
    - [ ] Riquadro del suggerimento con freccia
      - Dove: `src/boundary/ui/tooltip.rs`; `src/control/app/hints_glue.rs` (rettangolo di ancoraggio per ogni `Hint`: colonna AGENTI, riga dell'agente, divisore, riga del workspace, intestazione del pane)
      - Come: testo su al massimo 3 righe, freccia verso l'ancora, «✕» in alto a destra; si sposta con la finestra e si chiude senza segnarlo visto se l'ancora sparisce (es. pane chiuso)
      - [ ] Eventi che fanno comparire i suggerimenti
        - Dove: `src/control/app.rs` (avvio di un pane agente, cambio di stato in `blocked`, split, creazione del secondo workspace); `src/control/app/env_glue.rs` (agenti da riavviare)
        - Come: ogni punto chiama `next_hint` con l'evento; nessuna altra logica nei punti di chiamata
    - [ ] Interruttore e «Mostra di nuovo i suggerimenti» nelle impostazioni
      - Dove: `src/control/app/general_settings.rs` (categoria «Sistema» o nuova «Aiuto»); `src/entity/i18n.rs`
      - Come: interruttore «Suggerimenti» (`hints`) e pulsante che svuota `hints_seen`; si salva come le altre impostazioni

- [ ] Integrazioni: checklist che controlla e ripara il collegamento con gli agenti
  - Dove: nuovo `src/boundary/system/integrations.rs` (controlli); `src/control/app/general_settings.rs` (nuova categoria «Integrazioni»); `src/boundary/cli/hook.rs`, `src/boundary/cli/statusline.rs` (azioni già esistenti); `src/entity/i18n.rs`
  - Come: oggi l'integrazione con Claude Code sono due righe «Collega Claude Code» nella categoria dei consumi; se manca, lo stato dell'agente non arriva e l'utente non sa perché. La nuova categoria mostra per ogni agente righe ✓/✗/– con un pulsante di riparazione accanto a ogni ✗
  - [ ] Controlli dello stato delle integrazioni
    - Dove: `src/boundary/system/integrations.rs`; `src/entity/` per il modello (`Check { agent, what, state: Ok|Missing|Optional, fix: Option<Fix> }`)
    - Come: Claude Code: comando trovato (con versione se `--version` risponde entro 2 s), `spritzer` nel PATH, statusLine e hook in `~/.claude/settings.json`, server MCP del browser (facoltativo). Codex: comando trovato, `spritzer` nel PATH, MCP in `~/.codex/config.toml` (facoltativo). Si eseguono in un thread, mai sul thread della UI, e si rifanno a ogni apertura della categoria
    - [ ] Categoria «Integrazioni» nelle impostazioni
      - Dove: `src/control/app/general_settings.rs` (nuova `Category`, le righe `S::LinkStatusLine` e `S::LinkHook` si spostano qui come righe della checklist); `src/boundary/ui/form.rs` se serve una riga di stato con pulsante
      - Come: una sezione per agente; ogni riga mostra lo stato e, se ✗, il pulsante «Installa»/«Aggiungi» che chiama la riparazione (per statusLine e hook le `toggle` esistenti) e poi rifà il controllo. Un agente non installato mostra una sola riga «non trovato» con il comando configurato
      - [ ] Apertura automatica quando lo stato di un agente non arriva
        - Dove: `src/control/app.rs` (stato degli agenti, `infer`); `src/entity/onboarding.rs` (id del suggerimento) (dipende da: Modello dei suggerimenti)
        - Come: se un pane Claude Code gira da 30 s senza OSC 7501 né hook, compare una volta il suggerimento «Lo stato di Claude non arriva: Controlla l'integrazione», che apre la categoria. Non compare se l'integrazione è tutta ✓

- [ ] Schermate vuote dei pannelli complessi
  - Dove: pannelli SQL, `$env`, SSH; `src/boundary/ui/form.rs` (`Item::Note`, `Item::Buttons`); `src/entity/i18n.rs`
  - Come: quando l'elenco di un pannello è vuoto, al posto dello spazio bianco due righe su a cosa serve, l'azione principale e un esempio. Sparisce al primo elemento aggiunto
  - [ ] SQL senza connessioni
    - Dove: `src/boundary/ui/conn_list.rs`; `src/control/app/sql_settings.rs`
    - Come: «Interroga i tuoi database dall'editor: Oracle, SQL Server, SQLite, ODBC.» con [Aggiungi connessione] e [Apri un file SQLite] (crea una connessione SQLite dal file scelto)
  - [ ] `$env` senza variabili
    - Dove: `src/boundary/ui/env_popover.rs`; `src/control/app/env_glue.rs`
    - Come: «Variabili passate solo agli agenti, non alle shell.» con un esempio cliccabile `ANTHROPIC_MODEL=…` che riempie il campo riga, e [Importa .env]
  - [ ] SSH senza connessioni salvate
    - Dove: `src/control/app/ssh_settings.rs`
    - Come: «Le macchine di `~/.ssh/config` compaiono qui da sole.» con l'elenco di quelle trovate (o «nessuna in ~/.ssh/config») e [Aggiungi connessione]

- [ ] Impostazioni che si spiegano da sole
  - Dove: `src/control/app/general_settings.rs`, `src/control/app/sql_settings.rs`, `src/control/app/ssh_settings.rs`; `src/boundary/ui/form.rs`
  - Come: tre rami indipendenti sulle stesse schermate
  - [ ] Ricerca anche nel testo di aiuto
    - Dove: `src/control/app/general_settings.rs` (filtro delle categorie, oggi su nome della categoria e dell'impostazione)
    - Come: la ricerca guarda anche la descrizione della categoria e l'aiuto delle impostazioni (es. «scorrimento» trova Scrollback); la parola trovata si evidenzia nel nome o nell'aiuto
  - [ ] Sezione «Avanzate» ripiegata
    - Dove: `src/boundary/ui/form.rs` (`Item::Section` ripiegabile, stato aperto/chiuso per schermata finché l'app è aperta); `src/control/app/general_settings.rs` (quali impostazioni sono avanzate)
    - Come: in fondo alla categoria, chiusa di default: comandi di shell e agenti, scrollback, Shift+Invio e simili. Una ricerca che trova un'impostazione avanzata apre la sezione
  - [ ] Icona «?» verso la guida della categoria (dipende da: Guide per funzione sul sito)
    - Dove: `src/control/app/general_settings.rs`, `sql_settings.rs`, `ssh_settings.rs`, `src/boundary/ui/env_popover.rs` (icona nel titolo, tooltip «Guida»); costante con l'URL base del sito in `src/entity/`
    - Come: apre nel browser di sistema la pagina della guida sul sito GitHub Pages, nella lingua dell'interfaccia (`it/` o `en/`); le categorie senza guida non mostrano l'icona

- [ ] ~~Guide brevi per funzione su GitHub~~ (scartata: le guide diventano pagine HTML del sito GitHub Pages, vedi «Sito GitHub Pages: presentazione e guide»)
  - Dove: nuova cartella `docs/guide/` (una pagina per funzione); link dal README sotto «Installazione»
  - Come: pagine brevi in Markdown, lette nel browser su GitHub (aggiornabili senza release): «Primi passi», «Collegare un database», «Variabili per gli agenti», «Connessioni SSH», «La sandbox Linux», «Integrazione con Claude Code e Codex». Scritte con la skill `unslop-doc`; ogni passo verificato sull'app

- [ ] Sito GitHub Pages: presentazione e guide, in italiano e inglese
  - Dove: nuova cartella `site/` (HTML e CSS scritti a mano, niente generatore né build JS; `site/it/`, `site/en/`, `site/img/`); nuovo `.github/workflows/pages.yml`
  - Come: sito statico del repository con una home che presenta l'app e le guide per funzione. Tutto l'HTML, il CSS e l'eventuale JS del sito si scrivono **dopo aver eseguito la skill `modern-web-guidance`** (prima chiamata dell'agente, per ogni pagina o componente: navigazione, tema chiaro/scuro, immagini, accessibilità, prestazioni). Testi con la skill `unslop-doc`. Nessun tracciamento né risorse esterne (font e script locali), coerente con la sezione Privacy del README
  - [ ] Struttura del sito e pubblicazione su Pages
    - Dove: `site/index.html` (rimanda a `it/` o `en/` secondo la lingua del browser, con link manuali), `site/style.css`, modello comune di testata e piè di pagina copiato nelle pagine; `.github/workflows/pages.yml` (`actions/upload-pages-artifact` + `actions/deploy-pages`, solo su push a `main` che tocca `site/`)
    - Come: testata con logo (`assets/spritzer-256.png`), menu (Home, Guide, Download, GitHub) e selettore it/en che porta alla stessa pagina nell'altra lingua; tema chiaro e scuro secondo il sistema. Pages va attivato a mano nelle impostazioni del repo (sorgente: GitHub Actions): annotarlo nel README per chi fa un fork
    - [ ] Home di presentazione
      - Dove: `site/it/index.html`, `site/en/index.html`; `site/img/` (screenshot, a partire da `assets/spritzer-preview.png`)
      - Come: in cima cosa fa Spritzer in una frase e il comando di installazione con «Copia»; poi le funzioni principali con uno screenshot ciascuna (terminali e agenti in pane, colonna AGENTI e consumi, explorer ed editor, ricerca col doppio Shift, SQL, browser di debug via MCP, sandbox Linux, `$env`); requisiti, privacy e licenza in breve, link alle release e alle guide
    - [ ] Guide per funzione sul sito
      - Dove: `site/it/guide/*.html`, `site/en/guide/*.html`, indice in `site/{it,en}/guide/index.html`
      - Come: una pagina breve per funzione: «Primi passi», «Scorciatoie», «Collegare un database», «Variabili per gli agenti», «Connessioni SSH», «La sandbox Linux», «Integrazione con Claude Code e Codex». Ogni passo verificato sull'app, con screenshot dove aiuta; percorsi stabili (l'app li apre dall'icona «?»)
  - [ ] README in inglese e italiano coerente con l'app di oggi (dipende da: Home di presentazione)
    - Dove: `README.md` (inglese), nuovo `README.it.md` (italiano), link reciproco in cima
    - Come: la descrizione oggi parla solo di terminali e agenti in pane; va riscritta sulle funzioni attuali (editor con codifiche, explorer e git, ricerca, SQL, SSH, browser di debug, sandbox Linux, `$env`, consumi), più breve della home: una frase, screenshot, installazione, «Primi passi» in 3 righe, link al sito e alle guide. Restano installazione, requisiti, privacy, licenza, compilazione. La sezione «Documentazione» punta a `features/FEATURES.md` (non più `docs/FEATURES.md`)

- [ ] Avvio di un agente fallito: messaggio che dice cosa fare
  - Dove: `src/control/app.rs` (`start_failure`, o il modulo in cui finisce col refactoring); `src/entity/` per la scelta del messaggio, con test; `src/entity/i18n.rs`
  - Come: oggi dice «Il programma si è chiuso subito (codice N)» con le ultime righe. Se il comando non è stato trovato (codice di cmd 9009 o «non è riconosciuto») il messaggio dice quale comando è stato cercato, che l'agente va installato o il comando va corretto in `config.toml` (`claude_command`, `codex_command`, …), con un pulsante «Apri config.toml»; negli altri casi resta il messaggio attuale. Le ultime righe dell'output restano sotto
