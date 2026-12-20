# SSH

## Connessioni

Le connessioni SSH si aprono come terminali che eseguono `ssh` (OpenSSH di Windows) in una
ConPTY.

- Scheda «SSH» delle impostazioni, a due colonne come quella SQL: elenco per gruppo con ricerca,
  «+ Nuova», «Duplica», «Elimina», «Impostazioni generali»; modulo con nome, host, utente, porta,
  file di chiave («Sfoglia…»), gruppo, comando remoto, cartella remota iniziale, `ProxyJump`,
  opzioni `-o`; anteprima della riga di comando; «Apri». Campi, pulsanti ed elenco hanno lo stile
  comune dei pannelli (vedi [aspetto-e-impostazioni.md](aspetto-e-impostazioni.md)).
- Mai password né passphrase.
- Senza connessioni salvate il modulo mostra «Le macchine di `~/.ssh/config` compaiono qui da
  sole.» con l'elenco di quelle trovate (alias e `utente@host:porta`, se l'importazione degli host
  di `~/.ssh/config` è attiva) oppure «nessuna in `~/.ssh/config`», e «Aggiungi connessione».
- Impostazioni generali: eseguibile `ssh` (vuoto = `ssh.exe` nel PATH), importazione degli host
  di `~/.ssh/config` (alias senza caratteri jolly, copiabili come connessioni salvate),
  keep-alive.
- Si aprono dal `+`/`▾` (sottomenu SSH, per gruppo), dal launcher e da riga di comando
  (`-t ssh:<connessione>`). Intestazione e tab hanno il nome della connessione.
- Modello in `config.toml` (`[ssh]`, `[[ssh.connections]]`).

## File trascinati in una sessione SSH

Trascinando file (da Esplora risorse o dall'albero) su un pane SSH, i file si caricano nella
cartella corrente della shell remota, dentro la sessione stessa: niente da installare sul server,
vale anche dopo `su` o ssh annidati.

- Una sonda nella shell remota legge cartella corrente e presenza di `base64`; la conferma mostra
  nome, dimensione, destinazione e l'eventuale sovrascrittura.
- Durante l'invio l'output del terminale è nascosto, la tastiera del pane è bloccata e sul pane
  c'è una barra di avanzamento; al termine l'hash SHA-256 si verifica e il file prende il nome
  finale. Annullando si rimuove il file parziale.
- Solo con la shell al prompt; se la sonda non risponde entro 2 s compare un avviso.
- Se fra gli elementi c'è una cartella, tutto si invia con `scp` (stessi parametri della
  connessione) nella cartella corrente remota o nella home.
- Coda dei caricamenti: uno alla volta in background, «N di M file», esito per file; i
  trascinamenti successivi si accodano. «✕» nella barra di stato (con conferma) o sulla striscia
  del caricamento svuota la coda.

## Importa ed esporta connessioni

Vale per le connessioni SQL e SSH.

- «Esporta…» nelle schede SQL e SSH: tutte (dalle impostazioni generali) o una (dal suo
  modulo), con o senza password. Con le password si sceglie una password di cifratura, chiesta
  due volte.
- File `.spritzer-connections`: connessioni in chiaro, password SQL cifrate una per una; mai i
  file delle chiavi private SSH, solo il percorso.
- «Importa…»: con un nome già esistente si sceglie salta, sostituisci o rinomina, una volta per
  tutte; il messaggio finale dice quante importate e saltate. La password di cifratura si chiede
  solo se il file contiene password; sbagliata o file manomesso danno un errore chiaro.
- Le password importate vanno nella Gestione credenziali di Windows, mai in `config.toml`.
