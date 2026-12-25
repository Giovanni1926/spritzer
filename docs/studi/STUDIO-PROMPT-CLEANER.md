# Studio: nuova interfaccia del Prompt Cleaner

Data: 2026-12-22. Decisioni prese con l'utente su un mockup cliccabile; feature: issue #200 e figlie. Il comportamento di oggi è in
[docs/kb/finestra-prompt.md](../kb/finestra-prompt.md); lo stile (toni, raggi, altezze) resta quello
di [STUDIO-ESTETICA.md](STUDIO-ESTETICA.md).

## Il problema

La richiesta dell'utente: «quella lista infinita in basso e le evidenziazioni non sembrano intuitive».
Nel codice (`src/boundary/ui/explorer/prompt_view.rs`, `src/control/app/prompt_glue.rs`) si vede perché:

| Cosa succede oggi | Effetto |
|---|---|
| Circa 20 famiglie di note finiscono in un elenco piatto, nell'ordine di chi le produce, che occupa fino al 42% dell'altezza | Un file non salvato sta accanto a «{{branch}} diventa develop»; il testo resta schiacciato |
| Le riduzioni fatte al «Dopo» sono in fondo allo stesso elenco | «Annulla» è fuori vista e lontano dal testo che cambia |
| Ogni riga è tagliata al bordo; il motivo intero è in un tooltip o nella scheda sulla parola | La stessa nota si legge in tre posti |
| Le evidenziazioni sono tutte righe da 2 DIP, distinte solo dal colore | Un refuso e «Scegli il file» sono uguali. In 12 temi su 53 il colore delle informazioni (`accent`) si confonde con quello dei suggerimenti (`warn`) |
| Le note senza un punto nel testo («Verifica assente», «Sessione nuova») vivono solo nell'elenco | Non si capisce a cosa si riferiscono |
| L'editor disegna una riga di schermo per ogni riga di testo | Un prompt in prosa si scorre in orizzontale su mezza finestra |

![La finestra di oggi, ricostruita dalle misure del codice](estetica/png/prompt-oggi.png)

## Riferimenti

- Grammarly raggruppa i suggerimenti in categorie, ognuna con un suo colore, per far lavorare su un
  tipo di miglioramento alla volta
  ([grouped writing suggestions](https://www.grammarly.com/blog/product/grouped-writing-suggestions/)).
- Un avviso senza priorità smette di essere letto
  ([NN/g, alert fatigue](https://www.nngroup.com/videos/alert-fatigue-user-interfaces/)); si mostra
  prima ciò che conta e il resto su richiesta
  ([NN/g, progressive disclosure](https://www.nngroup.com/videos/progressive-disclosure/)).
- Il colore non può essere l'unico modo per distinguere due segni
  ([WCAG 1.4.1](https://www.w3.org/WAI/WCAG22/Understanding/use-of-color.html)).

## Le strutture provate

Il mockup è [`estetica/prompt-cleaner.html`](estetica/prompt-cleaner.html): si apre in Edge e si
prova con i click; in basso si cambiano variante, tema e larghezza.

| Struttura | Esito |
|---|---|
| **A · Revisione a lato**: testo largo a sinistra, a destra un pannello a schede | **Scelta.** Libreria, Statistiche, Confronto e Piano a passi prendono già oggi il posto del «Dopo»: il pannello rende esplicito un meccanismo che c'è |
| B · Note nel testo: la nota si apre sotto la sua riga | Scartata: il testo si sposta mentre si legge e lo spazio per scrivere resta metà finestra ([png](estetica/png/prompt-nel-testo.png)) |
| C · Una alla volta: foglio unico e scheda guidata | Scartata: non si vede l'insieme delle note ([png](estetica/png/prompt-una-alla-volta.png)) |

| Catppuccin Mocha | Catppuccin Latte | Darcula |
|---|---|---|
| ![](estetica/png/prompt-revisione-mocha.png) | ![](estetica/png/prompt-revisione-latte.png) | ![](estetica/png/prompt-revisione-darcula.png) |

| Scheda «Dopo» e menu ⋯ | «Dopo» affiancato | Finestra stretta |
|---|---|---|
| ![](estetica/png/prompt-dopo.png) | ![](estetica/png/prompt-affiancato.png) | ![](estetica/png/prompt-stretta.png) |

## Decisioni

1. Struttura A. La lista in basso sparisce.
2. A capo automatico nel «Prima» e nel «Dopo», solo nel Prompt Cleaner.
3. «Invia» non si blocca mai per le note: accanto c'è l'etichetta «N da decidere», che porta alla prima.
4. Le note sulla frase che si sta scrivendo aspettano.
5. «Dopo» è una scheda; «Affianca» la fissa come terza colonna.
6. La scheda sospesa sulla parola (#196) compare solo quando la scheda «Revisione» non è a vista.
7. «Ignora» sostituisce la casella «fatto/ignorato».
8. Le parole sbagliate si correggono con un click, anche tutte insieme.
9. «Verifica assente» è un consiglio, il primo dell'elenco, non una cosa da decidere.
10. All'apertura si vedono tutte le cose da decidere; «Consigli» parte chiuso con il solo numero e,
    aperto, mostra i primi 5 consigli e «Mostra altri N». Aperto o chiuso si ricorda finché la
    finestra resta aperta. Risolta l'ultima cosa da decidere con «Consigli» chiuso non si apre la
    nota successiva: il pannello dice «Pronto da inviare». Il click su una parola segnata apre
    comunque il suo gruppo.
11. L'anteprima della risposta dell'agente (#185) si toglie: «la risposta la vedo dall'agente non da qui».
12. Schede fisse: Revisione, Dopo, Libreria. Statistiche e Confronto si aprono dal menu ⋯.
13. Sempre in vista accanto a «Invia»: Copia, Dividi in passi, Scarta bozza.
14. Numeri di riga solo con un file collegato alla finestra.
15. Risolta una nota si apre la successiva.

## Disposizione

Dall'alto: barra della destinazione, corpo, pannelli della coda e delle più destinazioni quando
servono (come oggi), barra delle azioni.

| Elemento | Misure (DIP) e contenuto |
|---|---|
| Barra della destinazione | 34; stato, agente, modello, branch o cartella, contesto, scadenza della cache; a destra l'ingranaggio. Il nome del file collegato, con ●, sta qui |
| Testo («Prima») | 58% della larghezza; margine sinistro da 34 con il simbolo della nota. Niente intestazione: il titolo «Prima» non serve più. Gli allegati restano sotto il testo |
| Pannello | 42%, fra 330 e 520; fondo `chrome`, filo `border` a sinistra |
| Schede | fascia da 38, pillole da 26 con raggio 6 (`widgets::pill_tab`): «Revisione» con il numero da decidere, «Dopo» con il risparmio, «Libreria» |
| Viste temporanee | Statistiche, Confronto e Piano a passi occupano il pannello con titolo e `×`; chiudendole si torna alla scheda di prima |
| Barra delle azioni | 44; «Invia a …» con il menu della destinazione, etichetta «N da decidere» o «Pronto», Copia, Dividi in passi, Scarta bozza, ⋯; a destra `prima → dopo token −N%` e costo |

Con un file collegato «Salva» e «Chiudi file» prendono il posto di «Scarta bozza», come oggi. I
pulsanti che non ci stanno passano nel menu ⋯, dall'ultimo.

**Larghezze** (dell'area della finestra, anche staccata):

- sotto 720: una colonna sola, con la scheda «Scrivi» davanti alle altre;
- da 720: testo e pannello;
- da 1200: nella scheda «Dopo» c'è «Affianca», che la fissa come terza colonna (la scheda «Dopo»
  sparisce, il pulsante diventa «Sgancia»). La scelta si ricorda; sotto 1200 «Dopo» torna una scheda.

## Gruppi delle note

Il gruppo dipende dalla famiglia della nota, non dal modulo che la produce.

| Gruppo | Cosa contiene, in ordine |
|---|---|
| **Da decidere** | file o nome ambiguo, inesistente, rinominato o cancellato; termine che porta altrove; variabile sconosciuta o senza valore; file citato non salvato; operazione rischiosa di gravità alta; affermazione smentita; tabella inesistente; materiale tagliato; vincolo del progetto violato |
| **Consigli** | verifica assente; sessione nuova; nota di passaggio; caselle mancanti e perimetro; consegna su branch condiviso; divisione del lavoro; file probabile da una descrizione; operazione rischiosa di gravità media; contraddizioni; verbi vaghi; requisiti attenuati; richieste sparse; forma della risposta; materiale non delimitato; negazioni; formule a vuoto; enfasi; tabelle non collegate; link con login o non raggiungibile; budget del progetto; file dei vincoli non valido |
| **Ortografia** | parola sconosciuta, doppie maiuscole, spazio prima della punteggiatura, apostrofo |
| **Informazioni** | valore delle variabili; connessione usata; rischio informativo; affermazione confermata; dati personali oscurati; istruzioni racchiuse come dato; chi usa il simbolo e i test; stima del compito; testo ripetuto; conflitto con le istruzioni |

Per un file di istruzioni: avvisi in «Da decidere», suggerimenti in «Consigli», pesi in «Informazioni».

Dentro un gruppo vale l'ordine della tabella, poi la posizione nel testo. Più consigli della stessa
famiglia sono una riga sola con il numero («Verbo vago ×3»); aprendola si passa dall'uno all'altro.
Un consiglio che cade tutto dentro una cosa da decidere sulla stessa parola non si mostra finché
quella non è risolta.

## La scheda «Revisione»

- In cima una frase: «4 cose da decidere prima di inviare» e «Il resto sono consigli: puoi inviare
  anche così», oppure «Pronto da inviare».
- Gruppi con titolo, numero e freccia. «Da decidere» parte aperto; «Consigli» chiuso con il solo
  numero e, aperto, mostra i primi cinque (i consigli oltre il quinto dietro «Mostra altri N»);
  «Ortografia», «Informazioni» e «Fatte e ignorate» chiusi. Un gruppo vuoto non si disegna. Lo
  stato aperto o chiuso si ricorda finché la finestra resta aperta.
- Nota chiusa: una riga da 32 con simbolo, titolo breve ed estratto del testo; con il mouse sopra
  compare il suo pulsante.
- Nota aperta, una sola alla volta: fondo `raised`, bordo `borderStrong`, barretta d'accento; motivo su
  più righe, la correzione come «prima → dopo», i candidati con nome del file, cartella e «Usa»,
  l'anteprima del codice (#197), poi pulsante primario, «Ignora» e ⋯ («Spegni regola», «Aggiungi al
  dizionario»).
- «Applica», «Usa» e «Ignora» aprono la nota successiva solo se il suo gruppo è già aperto: prima le
  cose da decidere, poi i consigli. Risolta l'ultima cosa da decidere con «Consigli» chiuso non si
  apre niente e il pannello dice «Pronto da inviare»; il click su una parola segnata apre ancora il
  suo gruppo. Il cursore nel testo non si muove; la parola si evidenzia e scorre in vista.

**Ignorare.** Le note ignorate vanno in «Fatte e ignorate» con «Ripristina» e perdono il segno. Il
workspace ricorda quelle del lint, come oggi (`prompt_notes_ignored`); le altre, per esempio un file non
salvato, si ignorano solo per il prompt corrente, perché dipendono da uno stato che cambia. Le note
applicate hanno «Ripristina» finché il testo scritto dalla correzione è ancora identico; per una scelta
fra candidati «Ripristina» riapre la scelta.

I titoli dicono cosa fare o cosa manca, non il nome della regola: «Quale file intendi?» invece di
«Scegli», «Nome non trovato» invece di «Forse «…»», «Manca la verifica» invece di «Verifica assente».

## Evidenziazioni

Ogni gruppo ha una forma e un colore; il simbolo è lo stesso nel pannello e nel margine.

| Gruppo | Segno nel testo | Simbolo (Segoe Fluent Icons) | Colore |
|---|---|---|---|
| Da decidere | fondo al 17% e riga piena da 2 | `E7BA` Warning | `warn`; `err` per il rischio |
| Consigli | riga a puntini da 2 | `E82F` Lightbulb | blu del tema (`ansi[4]`) |
| Consigli di stile (verbi vaghi, requisiti attenuati, enfasi, negazioni, formule a vuoto, richieste sparse) | nessuno (contorno solo con la nota aperta) | nessuno | nessuno |
| Frasi in contrasto da decidere | riga piena da 1 su tutte e due le frasi e filo da 1,5 nel margine che le unisce (#240) | `E7BA` Warning, sulle righe di entrambe | `warn` |
| Frasi in contrasto fra i consigli | riga a puntini da 1 su tutte e due le frasi e filo a puntini nel margine (#240) | `E82F` Lightbulb, sulle righe di entrambe | blu del tema (`ansi[4]`) |
| Richiesta ripetuta | come i consigli, sulla seconda frase; la prima si contorna col mouse o a nota aperta | `E82F` Lightbulb | blu del tema (`ansi[4]`) |
| Ortografia | onda da 1 | `E8D2` Font | `err` |
| Riferimento risolto | puntini tenui da 1 | nessuno | `muted` |
| Variabile | pillola `accentSoft` | nessuno | nessuno |
| Nota aperta | contorno da 1,5 con raggio 3 | nessuno | `accent` |

Le note ignorate, le informazioni e i consigli di stile non hanno segno; una nota di stile aperta ha
però il contorno come ogni nota aperta. Nel margine c'è un solo simbolo per riga: quello della nota
più importante fra «Da decidere» e «Consigli» (i consigli di stile non lo mettono). I blocchi
incollati hanno un fondo appena diverso, una riga verticale e una didascalia con la provenienza.

**Frasi a coppie.** Il mouse su una delle due frasi, o sulla nota, le contorna entrambe; il click su
una qualunque apre la nota, che le riporta una sotto l'altra. Una parola dentro la frase con una sua
nota ha la precedenza. «Ignora» toglie il filo e il segno da entrambe.

**Filo a margine** (#240, mockup [prompt-contrasti.html](estetica/prompt-contrasti.html)). Unisce nel
margine le righe delle frasi in contrasto: al più due corsie a riposo, coppia accesa da 3 con gli altri
fili al 45%, riquadro della frase fuori vista a nota aperta.

**Contrasti di colore.** Con i colori grezzi del tema i segni restano sotto 3:1 in 9 temi su 53: `warn` in 7
(minimo 1,87 in Ayu Light), `err` in Darcula e Ayu Light, `ansi[4]` in Cobalt2. Il colore del segno si
corregge con `mix(colore, fg, k)`, con k a passi di 0,05 finché il contrasto con `bg` arriva a 3: così
passano tutti. Il fondo al 17% porta il testo sotto 4,5 in 6 temi (minimo 3,63 in Tokyo Night Day): si
riduce la percentuale a passi di 0,01 finché il testo torna a 4,5 o il fondo sparisce; la riga piena
resta e basta a riconoscere il gruppo.

## A capo automatico

Oggi `Editor` assume in molti punti che la riga di schermo sia la riga del buffer: disegno, `pos_at`,
`ensure_visible`, `scroll_limits`, frecce su e giù, cursore, IME, sottolineature delle note,
segnaposto della libreria e completamento dei termini.

- Una mappa pura, `src/entity/text/wrap.rs`, traduce fra posizione nel testo e riga di schermo. Il
  font è a larghezza fissa, quindi bastano le colonne (`vcol`): si va a capo sull'ultimo spazio che ci
  sta, a metà parola solo se la parola è più larga della riga.
- `Editor` ha un'opzione `wrap`, accesa solo per «Prima» e «Dopo». Spenta, la mappa è l'identità e gli
  altri editor non cambiano.
- La mappa si ricalcola solo per le righe cambiate e quando cambia la larghezza.
- Su e giù, Inizio e Fine seguono la riga di schermo; copia, invio e file non contengono mai gli a capo
  aggiunti.

## Note ferme mentre si scrive

La frase in corso va dall'ultimo `.`, `!`, `?` o a capo prima del cursore fino al successivo. Dopo una
modifica, le note **nuove** che toccano la frase in corso aspettano che il cursore ne esca o che
passino 2 secondi senza scrivere; quelle già a vista restano finché il loro testo non cambia. Il
«Dopo» e i pesi si aggiornano subito, come oggi. La nota aperta non cambia posto se ne arrivano altre.

## Fuori scopo

Regole di analisi nuove, il testo del «Dopo», i controlli dell'invio, la coda, le più destinazioni e
le scorciatoie di oggi. `Alt+Su`, `Alt+Giù` e `Alt+Invio` restano e seguono l'ordine del pannello.
