# Analisi della prosa nel Prompt Cleaner

Studio del 2026-12-24. L'analisi della prosa legge le frasi scritte nel «Prima» e segnala richieste
in contrasto, richieste ripetute, pronomi senza riferimento, frasi fuori tema e verbi vaghi, in
italiano e in inglese. È spenta di default (`prompt_prose`). Cosa vede l'utente è in
[kb/finestra-prompt.md](../kb/finestra-prompt.md#analisi-della-prosa). Qui ci sono il
funzionamento, le differenze dal prototipo, il modo di misurarla e le misure.

In breve: trova una parte dei contrasti, non tutti. L'obiettivo di trovarne almeno l'80% sui prompt
nuovi non è raggiunto (vedi [Misure](#misure)).

## Dove sta il codice

| Cartella | Contenuto |
|---|---|
| `src/entity/prompt/prose/` | regole: dal testo ai risultati. Puro, non aspetta mai |
| `src/entity/nli/` | calcolo del modello: tokenizer, lettura dei pesi, encoder, profilo. Niente file né rete |
| `src/boundary/system/prose/` | thread del modello (`worker.rs`), download (`models.rs`), banco di misura (`eval.rs`) |
| `src/control/app/prompt_prose_glue.rs` | cosa rianalizzare e quando, gestione del modello dalle impostazioni |
| `src/control/app/prompt_prose_notes.rs` | dai risultati alle note della finestra, senza doppioni con quelle del lint |
| `src/control/app/prompt_prose_rules.rs` | confronto fra il prompt e i file di istruzioni |
| `assets/prose/` | verbi, nomi e aggettivi italiani distillati da Morph-it! |

## Come funziona

Il testo passa da sette passi (`analyze.rs` li mette in fila).

1. **Frasi** (`extract.rs`). Ricava le frasi con gli intervalli in byte nel testo di partenza.
   Codice, log e dati incollati, blocchi di codice, citazioni e tabelle restano fuori. La prosa
   incollata si legge fino a 4.000 byte: oltre è un documento, non un prompt. Percorsi, codice fra backtick, URL e identificatori sono una parola sola.
2. **Refusi** (`normalize.rs`). Scrive una copia interna corretta (vedi [Refusi](#refusi)). Il testo
   dell'utente non cambia.
3. **Proposizioni** (`clause.rs`, `lexicon.rs`). Per ogni frase ricava verbo, oggetto, negazione,
   forza (divieto, obbligo, permesso), condizioni, ambito e pronomi. Non è un parser: legge le
   parole a passate con il lessico e con gli elenchi di parole grammaticali. Dove la lettura non è
   sicura il campo resta vuoto.
4. **Pronomi** (`props.rs`). Lega il pronome al nome compatibile più vicino, all'indietro. Senza un
   nome a cui legarlo, diventa «Riferimento non chiaro».
5. **Schede** (`cards.rs`, `dev_lexicon/`). Traduce ogni proposizione in una forma uguale per
   italiano e inglese: cosa chiede o vieta, su che cosa, entro quali limiti e con quali valori su
   quali assi (branch, `npm` o `yarn`, `Node 18` o `Node 22`, e così via).
6. **Coppie** (`pairs.rs`). Confronta le schede a due a due. Prima le regole, senza modello, poi il
   modello sulle coppie rimaste.
7. **Risultati** (`findings.rs`). Trasforma i verdetti in note con motivo, frase dell'altro capo e,
   quando basta scrivere un'eccezione, la riscrittura «tranne …».

Le regole hanno tre gradi di sicurezza: `Certain` (la nota va in «Da decidere»), `Advice` (va in
«Consigli») e `Hint` (da sola non basta, serve il modello).

Una coppia non è mai un contrasto quando le due frasi valgono in ambienti, ruoli, luoghi, momenti o
casi diversi, quando una è un'eccezione dell'altra, quando il contrasto dipende da una parola dubbia
o quando una frase aspetta ancora i dizionari. Queste esenzioni valgono anche con un modello più
preciso.

Il confronto con i file di istruzioni (`CLAUDE.md`, `AGENTS.md`, …) usa le stesse schede. Dà al più
cinque note informative, legge al più 300 proposizioni dei file e manda al modello al più 20 coppie.

### Il modello

Il modello legge due frasi e restituisce, nei due versi, la probabilità che una implichi l'altra, che
la contraddica o che non c'entri. Ogni frase sta dentro la cornice di `model.json` («Il sistema deve
rispettare questa regola: …»), con il riferimento al posto del pronome. Le soglie sono quelle del
prototipo.

- Il modello si carica alla prima richiesta e si libera dopo 60 secondi senza lavoro. Le risposte
  restano in memoria (al più 2.000).
- Lavora su un thread a priorità bassa, a gruppi di 4 coppie; con almeno 4 core un secondo thread ne
  prende la metà.
- Il secondo verso si calcola solo se nel primo la contraddizione è fra 0,10 e 0,90 o l'implicazione
  è almeno 0,50; negli altri casi valgono i punteggi del primo. Su 5.888 coppie non cambia nessuna
  decisione del v6 e al più 8 del v5.
- La seconda testa riceve la frase senza cornice: con la cornice il v6 riconosce 82 frasi vaghe su
  187, senza ne riconosce 131.
- La finestra non lo aspetta: l'analisi usa le risposte che ci sono e si rifà quando ne arrivano
  altre. Senza modello, o se il modello non si legge, lavorano le sole regole.
- Un'analisi più lenta di 25 ms si rimanda alla fine della pausa di scrittura.
- Si leggono i primi 24.000 caratteri circa scritti a mano e le prime 200 proposizioni.

### Che cosa riconoscono le regole

Le categorie dei casi di prova (`tests/fixtures/prose/casi.txt`): git e consegna, test, ambienti,
versioni, alternative che si escludono, dipendenze, superficie pubblica, struttura e quantità, file
e cartelle, modo di lavorare, fare e disfare, parti del progetto e cose che restano uguali,
condizioni, eccezioni e ruoli.

Riconoscono le formulazioni che stanno nelle tabelle. Un contrasto detto con altre parole resta
senza nota, a meno che lo veda il modello.

## Differenze dal prototipo

Il prototipo (SmallMonk, in JavaScript) usa UDPipe 1, Morph-it!, PropBank e MiniLMv2 su ONNX Runtime.

| Prototipo | Spritzer | Perché |
|---|---|---|
| UDPipe 1 per l'albero sintattico | analizzatore scritto in Rust (`clause.rs`) | UDPipe è C++ con un modello per lingua, e il prototipo aveva solo quello italiano. Alle regole serve poco: verbo, oggetto, negazione, condizione, ambito, pronomi |
| PropBank per la classe dell'azione | tabelle scritte a mano in `lexicon.rs` | PropBank classifica con certezza una quarantina di verbi italiani, tutti già in tabella, e non conosce il gergo («committare», «skippare») |
| ONNX Runtime (DLL) | calcolo in Rust con il crate `matrixmultiply` | un antivirus tratta con sospetto DLL ed eseguibili scaricati (vedi [ARCHITETTURA.md](../ARCHITETTURA.md)) |
| pesi fissi nel codice | profilo in `model.json` | un modello nuovo cambia profilo, non codice |
| una sola lingua per il parser | italiano e inglese, riconosciuti frase per frase | i prompt li mescolano |
| nessuna gestione dei refusi | copia interna corretta | un refuso su «non» ribalta il verdetto del modello |

L'analizzatore non costruisce l'albero sintattico completo. Sulle frasi lunghe e contorte può
perdere qualcosa; nel dubbio non segnala.

## Refusi

Misurato su MiniLMv2 prima di scrivere il codice: «Nn aggiungere dipendenze npm» contro «Installa la
dipendenza npm zod» passa da contraddizione 98% a implicazione 93%, e «Do nto add…» da 99% a
implicazione 99%. I refusi sulle altre parole abbassano il punteggio, ma di solito non lo ribaltano.

- Le regole e il modello leggono una copia corretta, con la mappa degli offset verso il testo di
  partenza. «Prima» e «Dopo» non cambiano.
- Le parole che cambiano il senso (negazioni, modali, condizioni, eccezioni) hanno un elenco proprio,
  italiano e inglese, con i refusi delle più corte scritti a mano: il correttore salta le parole di
  una o due lettere.
- Le altre parole passano dal correttore ortografico di Spritzer, anche con le note di ortografia
  spente. Valgono il dizionario personale, le parole ignorate e i nomi dei file del progetto.
- Si corregge solo se la forma giusta è una e chiara. Una parola dubbia non può reggere un contrasto.
- La nota dice come è stata letta la parola («nn» è letto come «non»).
- Limite: un refuso che dà una parola vera («cam» per «can») si riconosce solo in pochi posti certi,
  come «mia» per «mai» davanti a un infinito.

## Cambiare il modello

Quanto pesa il giudizio del modello sta in `model.json`, accanto ai pesi.

| Campo | Valori | Predefinito | Effetto |
|---|---|---|---|
| `name` | testo | `minilmv2-l6-nli-it-en` | nome per messaggi e misure |
| `level` | `advise`, `decide` | `advise` | un contrasto visto solo dal modello va in «Consigli» o in «Da decidere» |
| `breadth` | `filtered`, `wide` | `filtered` | al modello arrivano le coppie scelte dalle regole, o anche quelle senza niente in comune, e i suoi contrasti valgono senza il segno delle regole |
| `max_pairs` | numero | 40 | coppie confrontate al massimo per prompt |
| `thresholds` | oggetto | quelle del prototipo | soglie di contrasto e ripetizione (`profile.rs`) |
| `frame` | testo con `{}` | «Il sistema deve rispettare questa regola: {}» | cornice attorno a ogni frase |

I campi che mancano hanno il valore predefinito, e senza `model.json` valgono tutti. Un
`model.json` scritto male dà un errore.

L'architettura viene da `model_type` in `config.json`, le dimensioni dallo stesso file:

| | XLM-RoBERTa (MiniLMv2, v5) | `deberta-v2` (v6) |
|---|---|---|
| Posizioni | assolute, sommate alle parole | distanze fra i token, due tabelle per livello (`pos_key`, `pos_query`) |
| Pesi densi | a 32 bit | a 4 bit, in gruppi di 32 con scala e zero; restano compressi in memoria e si aprono un blocco di 768 KB alla volta |
| Parole e distanze | a 32 bit | a 8 bit, una scala per riga |
| Testa delle coppie | vedi sotto | `pooler.dense`, GELU, `classifier` |

I segni attorno alle frasi (`<s> a </s></s> b </s>` o `[CLS] a [SEP] b [SEP]`) vengono da
`post_processor` in `tokenizer.json`. Le varianti di `deberta-v2` che il calcolo non prevede danno un
errore. `convert-nli.py` converte solo XLM-RoBERTa: la cartella del v6 è già nel formato di Spritzer.

In XLM-RoBERTa la testa si riconosce dai tensori:
quella attuale (`classifier.dense`, tanh e `classifier.out_proj`) oppure `head_nli` lineare, con
`head_prompt` facoltativa. La seconda giudica una frase sola e alimenta la nota sui verbi vaghi.

Il modello distillato v5 non si converte così com'è: la sua testa è `head_nli.dense`, tanh e
`head_nli.out_proj`, e `convert-nli.py` la rifiuta. Prima va rinominata in `classifier.*`, togliendo
`head_prompt`. I pesi non cambiano, ma la nota sui verbi vaghi resta alle sole regole.

Per provare un modello:

1. converti la sorgente (cartella con ONNX o cartella Hugging Face, con `config.json` e
   `tokenizer.json`), scrivendo fuori dal repository:

   ```powershell
   uv run --python 3.12 --with onnx --with numpy --with safetensors python scripts/convert-nli.py SORGENTE USCITA
   ```

   Con `--with torch` se la sorgente ha solo `pytorch_model.bin`. Le opzioni `--level`,
   `--breadth`, `--max-pairs`, `--frame`, `--threshold NOME=VALORE` e `--name` scrivono il profilo;
2. indica la cartella di uscita con `prompt_nli_dir` in `config.toml`. Il pannello delle
   impostazioni la mostra come modello locale.

### Distribuire un modello nuovo

Ogni versione di Spritzer scarica un modello preciso, scritto in `models.rs` con dimensioni e
SHA-256: una versione vecchia non sa leggere un modello che usa un formato nuovo. Un modello
riaddestrato arriva quindi a chi usa l'app con la versione successiva.

1. Dagli un nome nuovo nel `name` di `model.json`, per esempio `smallmonk-nli-v7`. È anche il tag
   della release, e una release pubblica non si modifica: le versioni in giro ne controllano gli
   SHA-256.
2. Misuralo (vedi [Come si misura](#come-si-misura)) e confrontalo con la tabella di
   [Modelli distillati](#modelli-distillati).
3. Scrivi la scheda `docs/legal/modelli/<nome>.md` con origine, dati e licenze: diventa il testo della
   release.
4. Crea la bozza. Lo script carica i quattro file, li riscarica per controllarli e stampa le righe di
   `models.rs`:

   ```powershell
   .\scripts\publish-model.ps1 CARTELLA -Draft
   ```

5. Riporta le righe in `src/boundary/system/prose/models.rs` e aggiungi il nome di prima in testa a
   `PREVIOUS`. Chi ha già quel modello continua a usarlo e trova «Aggiorna» nelle impostazioni; finito
   il download il vecchio si elimina.
6. Pubblica il modello, poi la versione dell'app che lo usa:

   ```powershell
   .\scripts\publish-model.ps1 CARTELLA -Publish
   cargo test --release --lib -- prose::worker::tests::published --ignored --nocapture
   ```

   Il test scarica il modello pubblicato con il codice dell'app e gli fa giudicare una coppia. Non
   provare gli indirizzi prima di pubblicare: GitHub ricorda per qualche minuto che il file non c'era.

La release del modello non diventa mai `latest`, perché `install.ps1` e il controllo degli
aggiornamenti leggono `releases/latest`. Il download controlla dimensione e SHA-256 di ogni file e
scrive `.ready` per ultimo.

Il modello da scaricare è il v6, con il nome `smallmonk-nli-v6`. È solo per uso non commerciale: il
modello da cui deriva ha studiato XNLI e ANLI, che hanno licenza CC BY-NC 4.0. Il v5 si usa solo in
locale. Restano tutti e due su `level: advise`; il v5 vuole `breadth: filtered`, il v6
`breadth: wide`. Per passare a `level: decide`
il piano chiede: almeno l'85% nel confronto fra modelli, zero falsi sulle frasi neutre, meno di 5
punti persi con i refusi, oltre l'80% di precisione sulle coppie filtrate e nessun falso sui prompt
puliti del corpus.

## Come si misura

`src/boundary/system/prose/eval.rs` analizza un corpus con i dizionari veri e, se c'è, con il modello
vero. Stampa contrasti trovati, mancati e falsi, senza refusi e in due giri con uno o due refusi per
frase.

```powershell
cargo test --release --lib -- prose::eval::report --ignored --nocapture
```

| Variabile d'ambiente | Effetto |
|---|---|
| `SPRITZER_PROSE_CORPUS` | un altro corpus; senza, `tests/fixtures/prose/corpus_dev.txt` (40 prompt, 20 con contrasto) |
| `SPRITZER_NLI_DIR` | cartella del modello; senza, valgono le sole regole |
| `SPRITZER_PROSE_CEILING` | `filtered` o `wide`: al posto del modello un giudice che vede contrasti ovunque. I trovati sono il massimo di un modello perfetto |
| `SPRITZER_PROSE_TOTALS` | solo i totali, per un corpus che non si vuole guardare |

Il corpus ha blocchi separati da `---`: una riga `@ id lingua pulito|contrasto`, il testo e, per ogni
contrasto piantato, `=> prima frase | seconda frase`.

Altre prove, tutte `#[ignore]`:

| Comando (`cargo test --release --lib -- … --ignored --nocapture`) | Cosa misura |
|---|---|
| `nli::model` | stessi token e uscite di ONNX Runtime (`SPRITZER_NLI_DIR`, `SPRITZER_NLI_PAIRS`) |
| `prose::worker` | tempi e memoria con i pesi veri |
| `prose::eval::clauses_as_json` | le proposizioni lette, in JSON, per confrontarle con un altro analizzatore |

Senza pesi, `cargo test` controlla che sul corpus di sviluppo le sole regole non diano falsi certi e
trovino almeno 18 contrasti, e che le note secondarie compaiano solo dove attese (`note_dev.txt`).

## Misure

### Contrasti su prompt mai visti

60 prompt scritti alla cieca: 30 con un contrasto, 30 puliti. Il corpus non è nel repository.

| | Contrasti trovati | Consigli sbagliati | Prompt puliti segnalati | Falsi «Da decidere» |
|---|---|---|---|---|
| Sole regole | 5 su 30 | 0 | 0 | 0 |
| Con MiniLMv2 | 11 su 30 | 8 | 2 su 30 | 0 |

L'obiettivo dell'80% **non è raggiunto**. La prima misura ha trovato un falso «Da decidere», corretto
dopo: quel prompt (g13) non è più cieco.

Con i refusi e il modello, l'esito resta lo stesso in 57 prompt su 60, in tutti e due i giri.

Le regole generalizzano poco: 20 contrasti su 20 sul corpus di sviluppo, fra 3 e 9 su 20-30 sui
prompt mai visti. Il corpus di sviluppo dice se una modifica rompe qualcosa, non quanto l'analisi
funziona su un prompt vero.

### Tetto del filtro delle coppie

Con un giudice che vede contrasti ovunque (`SPRITZER_PROSE_CEILING`), un modello perfetto con
`breadth: wide` arriverebbe a 25 su 30. Con il filtro largo usato prima di `wide` si fermava a 15 su
30. Con il modello attuale si usa `filtered`.

### Analizzatore contro UDPipe

Su 75 frasi italiane: negazioni uguali in 49 casi su 49, oggetti in 38 su 39, verbi in 49 su 60. Dei
11 verbi mancanti, 7 sono «fare + nome» («fai il deploy»), esclusi di proposito. L'inglese non è
stato confrontato.

### Modello

| Misura | Valore |
|---|---|
| Scarto massimo dalle uscite di ONNX Runtime | 4,3e-6 |
| Tempo per direzione, due thread | 6,0 ms |
| Memoria con il modello caricato | 112 MB |
| Memoria dopo lo scarico | 4,8 MB |
| File da scaricare | 94 milioni di byte (la finestra dice 90 MB) |

### Modelli distillati

Il v5 è un MiniLMv2 a 12 strati invece di 6, con lo stesso tokenizer. Il v6 è un mDeBERTa a 12 strati
con i pesi a 4 bit (93 MB). 340 prompt di due frasi: 136 con un contrasto, 204 puliti. Di questi si
guardano solo i totali.

| | MiniLMv2-L6, `filtered` | v5, `filtered` | v5, `wide` | v6, `wide` |
|---|---|---|---|---|
| Contrasti trovati | 45 su 136 | 45 su 136 | 91 su 136 | 107 su 136 |
| Prompt puliti segnalati | 28 su 204 | 7 su 204 | 13 su 204 | 16 su 204 |
| Prompt puliti segnalati, corpus di sviluppo | 0 su 20 | 0 su 20 | 5 su 20 | 3 su 20 |
| Contrasti trovati con i refusi, due giri | 25 e 23 su 136 | 25 e 24 su 136 | – | 56 e 65 su 136 |
| Tempo per coppia | circa 10 ms | circa 19 ms | circa 19 ms | circa 100 ms |
| Memoria dopo il lavoro | 98 MB | 140 MB | 140 MB | 104 MB |
| Scarto massimo dalle uscite di riferimento | 4,3e-6 | 1,5e-6 | 1,5e-6 | 3,7e-6 |

Con `filtered` anche un modello perfetto si fermerebbe a 49 contrasti: il v6 rende solo con `wide`. Per
usarlo si erano fissati prima almeno 100 contrasti su 136 e al massimo 18 prompt puliti segnalati su
204 e 3 su 20: li rispetta, l'ultimo senza margine. Il v5 resta la riserva e non va usato con `wide`:
alzare le soglie non riduce abbastanza gli avvisi sbagliati. Nessuno dei due ha superato i criteri per
`level: decide`.

Con uno o due refusi per frase il v6 perde quasi metà dei contrasti. Succede anche al v5.

## Limiti noti

- Trova una parte dei contrasti: sui 60 prompt alla cieca poco più di uno su tre con MiniLMv2-L6 e uno
  su sei con le sole regole. Sui 340 prompt di due frasi il v6 ne trova quasi quattro su cinque, ma un
  prompt vero è più lungo.
- Con il modello compaiono consigli sbagliati (8 sui 60 prompt con MiniLMv2-L6).
- Con `breadth: wide` non è misurato quanti avvisi sbagliati danno i file di istruzioni.
- Il download da GitHub è provato su un solo computer (2026-12-25): non si sa come si comportano altri
  antivirus o le reti aziendali.
- Il confronto con UDPipe riguarda solo l'italiano.
