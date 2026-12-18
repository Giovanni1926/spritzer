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

- [ ] Ctrl+S e Ctrl+X arrivano a Claude Code (e agli altri programmi nei terminali)
  - Dove: `src/control/app.rs` (`on_key_down`, `on_char`, `send_input`); `src/entity/term/pane.rs` (win32-input-mode); `src/boundary/ui/explorer` (focus di editor e albero)
  - Come: oggi premuti in un terminale con Claude Code non succede niente (es. per mandare il messaggio in coda), mentre Ctrl+R/O/T funzionano: 0x13 (XOFF) e 0x18 (CAN) sono gli unici due Ctrl+lettera con un significato speciale nell'input VT di ConPTY, che Spritzer usa senza win32-input-mode. Regola: i tasti vanno a chi ha il focus; nel terminale sempre al programma
  - [ ] Diagnosi del punto in cui si perdono
    - Dove: `src/control/app.rs` (`on_key_down`/`on_char`, log temporaneo dei byte inviati); prova con un programma che stampa i tasti (es. `showkey`/`node -e` in raw mode) in una ConPTY di Spritzer
    - Come: verificare se Spritzer invia 0x13/0x18 al pane e se il programma li riceve; se arrivano a `send_input` ma non al programma la causa è ConPTY (ramo sotto), se non arrivano è Spritzer (ramo focus). Annotare l'esito in `docs/STATO.md`
    - [ ] Ctrl+S / Ctrl+X come sequenze win32-input-mode
      - Dove: `src/control/app.rs` (codifica dei tasti verso il pane); `src/entity/term/pane.rs` (eventuale funzione pura di codifica, con test)
      - Come: per i Ctrl+lettera che ConPTY scarta inviare `CSI Vk;Sc;Uc;Kd;Cs;Rc _` (pressione e rilascio, es. Ctrl+S = `\x1b[83;31;19;1;8;1_`) invece del byte nudo, così conhost li consegna come tasti veri; le altre combinazioni restano invariate. Vale anche per Codex, opencode, Copilot e le shell; non per la sandbox Linux (non è ConPTY)
    - [ ] Il focus della tastiera torna al terminale anche senza mouse
      - Dove: `src/boundary/ui/explorer/mod.rs` (`tree_focus`, focus dell'editor); `src/control/app.rs` (cambio pane da tastiera, `GotoTab`, attivazione da sidebar)
      - Come: oggi `tree_focus` si spegne solo con un click fuori dall'albero: se il focus passa a un pane da tastiera o dalla sidebar, editor e albero rilasciano la tastiera, così Ctrl+S non salva un file e Ctrl+X non taglia un file dell'albero mentre si scrive nel terminale. Test sul passaggio di focus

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
