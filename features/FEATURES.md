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
