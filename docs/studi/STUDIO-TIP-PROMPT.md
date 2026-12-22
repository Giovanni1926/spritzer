# Studio: formati delle richieste a Claude e tip del Prompt Cleaner

Data: 2026-12-22. Quali situazioni si portano davvero a un agente di codice e quali tip strutturali
servono in ognuna. Da qui sono nati i template richiamati per nome (issue #219 e figlie): valgono le
[decisioni](#decisioni) in fondo, che superano la proposta iniziale. Il mockup è
[`estetica/prompt-tip.html`](estetica/prompt-tip.html); i tipi riconosciuti oggi sono in
`src/entity/prompt/task.rs` (#164).

## In breve

- Le situazioni sono 15: 12 hanno bisogno di tip, 3 no.
- Spritzer oggi ne riconosce 6. Mancano soprattutto **operazioni**, **piano**, **dati** e
  **indagine**, che nell'uso reale pesano molto.
- Una tip deve chiedere solo quello che Claude non può trovare da solo. «Contesto» è troppo generico:
  va sostituito da una domanda precisa, diversa per ogni situazione.
- Le tip servono al messaggio che apre un compito, non a quelli che lo continuano.

## Che cosa si chiede davvero

Quattro misure indipendenti. Le percentuali non si confrontano fra loro: cambiano l'unità (sessione o
messaggio), le categorie e gli utenti.

| Fonte | Campione | Risultato |
|---|---|---|
| [Anthropic, uso di Claude Code](https://www.anthropic.com/research/claude-code-expertise) | circa 400.000 sessioni, ottobre 2025 – aprile 2026 | correggere 26%, scrivere codice nuovo 25%, operare (deploy, configurazione, pipeline) 17%, pianificare o esplorare 14%, analisi e testi 13%, test e orchestrazione 5% |
| [SWE-chat](https://arxiv.org/html/2604.20779v2) | quasi 18.000 sessioni reali con agenti di codice, oltre 229.000 prompt | capire il codice 18,2%, git 12,6%, creare 12,1%, debug 12,1%, altro 31,5%; refactor, test e collegamenti meno frequenti |
| [Programming by Chat](https://arxiv.org/html/2604.00436v2) | 74.998 messaggi in IDE, più etichette per messaggio | modificare codice esistente 24,8%, descrivere un sintomo 14,8%, usare strumenti 10,5%, incollare un log 8,8%, capire il progetto 8,2%, chiedere un piano o un consiglio 7,8%, documentazione 6,9%, funzioni nuove 5,9%, review 2,7% |
| [JetBrains, Task Flow](https://arxiv.org/html/2610.09633v2) | 4.782 sessioni, circa 14.000 messaggi, 16 tipi | bug 25,9%, feature 18,9%; il resto è spiegare, pianificare, rivedere, eseguire |

Che cosa se ne ricava:

1. **Bug e feature non bastano.** Sono circa metà delle richieste per Anthropic (51%) e JetBrains
   (45%), un quarto in SWE-chat. Un aiuto pensato solo per loro lascia fuori il resto.
2. **L'uso si sposta fuori dal codice.** Fra ottobre e aprile, nei dati di Anthropic, le correzioni
   scendono dal 33% al 19% delle sessioni; le operazioni salgono dal 14% al 21%, analisi e testi
   raddoppiano, da circa il 10% al 20%.
3. **Il primo messaggio è diverso dagli altri.** Nei dati JetBrains ha in media 30,7 parole, contro
   16–19 dei successivi. Nei transcript di questo progetto la mediana è 160 caratteri contro 52
   ([misure](STUDIO-FINESTRA-PROMPT.md#le-misure-sui-transcript)).
4. **Una richiesta può essere mista.** Quasi il 30% dei messaggi di Programming by Chat ha più di
   un'etichetta. Il tipo riconosciuto è un'ipotesi e deve potersi cambiare.
5. **Quello che manca conta.** In [433 conversazioni con ChatGPT su issue
   GitHub](https://arxiv.org/html/2501.11709v3) contesto o specifiche mancanti, istruzioni poco
   chiare e argomenti mescolati compaiono nel 44,6% dei prompt delle conversazioni inefficaci e nel
   12,6% di quelle efficaci. È una correlazione, e non riguarda agenti che leggono il repository.

## Che cosa merita una tip

La [guida di Claude Code](https://code.claude.com/docs/en/best-practices) dà il criterio: scrivere solo
ciò che Claude non può trovare leggendo il repository. I file, le convenzioni e il framework di test
li trova da solo. Non può trovare:

- **che cosa hai visto**: il sintomo, il log, da quando succede;
- **che cosa vuoi**: il risultato, la soglia, a chi serve;
- **quando è finito**: la prova che risponde sì o no;
- **che cosa non toccare**: perimetro, dati, ambienti;
- **che cosa vuoi indietro**: modifiche, una causa, un piano, una tabella;
- **quale strada preferisci** fra due ragionevoli, o un esempio da imitare.

Ogni tip dei formati qui sotto è una di queste sei cose, detta con le parole di quella situazione.

## I formati con le tip

Al massimo tre tip, dalla più utile. «Oggi» dice se `task.rs` riconosce già il tipo.

| # | Situazione | Richiesta tipica | Tip | Oggi |
|---|---|---|---|---|
| 1 | **Correggere un errore** | «Chiudendo l'ultima tab si perde il nome del workspace» | **Cosa succede** e cosa ti aspettavi · **Come riprodurlo** · **Verifica** | sì |
| 2 | **Indagare senza correggere** | «Il consumo si aggiorna in ritardo: capisci perché» | **Da quando** e cosa è cambiato · **Già escluso** · **Cosa vuoi indietro**: la causa, senza modifiche | no |
| 3 | **Costruire qualcosa di nuovo** | «Aggiungi l'esportazione in CSV» | **Da imitare**: una parte simile già fatta · **Accettazione** · **Verifica** | sì |
| 4 | **Cambiare un comportamento** | «Il menu deve aprirsi con un click solo» | **Oggi e dopo** · **Resta uguale** · **Verifica** | no |
| 5 | **Riorganizzare o migrare** | «Passa tutte le chiamate al nuovo logger» | **Perimetro** · **Resta invariato** · **Verifica** | in parte: refactor sì, migrazioni no |
| 6 | **Rendere più veloce o leggero** | «L'apertura di un file da 50 MB è lenta» | **Misura di oggi e obiettivo** · **Come misurarla** · **Da non sacrificare** | no |
| 7 | **Pianificare o scegliere** | «Prepara un piano per più finestre» | **Vincoli** · **Alternative** già considerate · **Cosa vuoi indietro**: piano, confronto, raccomandazione | no |
| 8 | **Rivedere** | «Rivedi le modifiche non committate» | **Cosa rivedere** · **Su cosa concentrarsi** · **Cosa ignorare** | sì |
| 9 | **Scrivere test** | «Scrivi i test per la divisione degli statement» | **Casi da coprire** · **Da non simulare** (database, rete) · **Comando** che li esegue | no |
| 10 | **Eseguire un'operazione** | «Fai il merge su develop e pubblica la 0.9» | **Dove**: branch, ambiente, macchina · **Quando fermarsi** e chiedere · **Verifica** che sia riuscita | no |
| 11 | **Interrogare o analizzare dati** | «Clienti senza acquisti negli ultimi 90 giorni» | **Fonte**: tabelle, file, periodo · **Forma del risultato** · **Sola lettura** sì o no | no |
| 12 | **Scrivere un documento** | «Scrivi le note di rilascio» | **Per chi** · **Da cosa partire** · **Forma** e lunghezza, o un esempio | in parte: la guida sì, gli altri testi no |

I formati 1 e 2 si somigliano ma chiedono cose opposte: nel primo Claude deve modificare, nel secondo
no. Lo stesso vale per 3 e 7. Confonderli è l'errore che costa di più, perché l'agente comincia a
scrivere codice quando volevi solo capire.

## I formati senza tip

| Situazione | Esempio | Perché |
|---|---|---|
| **Domanda** sul codice o in generale | «Dove si decide il colore della tab?» | La domanda è già completa |
| **Proseguire o correggere il tiro** | «continua», «no, tieni solo la validazione» | Il contesto è nella conversazione |
| **Comando breve e chiaro** | «Rinomina X in Y», «committa» | La struttura sarebbe più lunga della richiesta |

Anche una richiesta vaga può essere voluta: «cosa miglioreresti in questo file?» va bene quando si
esplora, e la guida di Claude Code lo dice. Quindi le tip suggeriscono e non segnalano mai un errore.

## Quanto copre il riconoscimento di oggi

Prova: le parole chiave di `task.rs`, riscritte in uno script, applicate a due gruppi di richieste.

| Gruppo | Esito |
|---|---|
| 52 prompt della [libreria di Claude Code](https://code.claude.com/docs/en/prompt-library), in inglese | 11 senza tipo: fra questi migrazione, conversione, prestazioni, workflow di CI, incidente in produzione, analisi di un file |
| 17 richieste in italiano, scritte per questo studio | 8 senza tipo (indagine, cambio di comportamento, migrazione, prestazioni, test, operazione, configurazione, note di rilascio) e 2 con il tipo sbagliato |

I due errori: «Prepara un piano per **support**are più finestre» diventa una feature, «**Estrai** dalla
tabella ordini i clienti…» diventa un refactor. Nella libreria inglese «write tests, run them, and
**fix** any failures» diventa un bug. Sono parole che da sole non bastano: conta il verbo principale
insieme all'oggetto. Le 17 richieste sono poche e scritte da chi ha fatto lo studio, quindi indicano
dove guardare, non quanto spesso sbaglia.

Altre due differenze da `task.rs`:

- per una feature le caselle di oggi sono «punto di avvio» e «cosa fa e su quali dati»: manca la
  condizione di accettazione;
- la verifica assente è una nota a parte («Manca la verifica»), quindi tip e nota vanno tenute allineate per non
  chiedere la stessa cosa due volte.

## Proposta iniziale

Superata dalle [decisioni](#decisioni): le tip non compaiono da sole.

**Prima versione, 10 formati:** i sei di oggi più operazioni, piano, dati e indagine. Sono i quattro
mancanti con più peso nelle misure: operare è il 17% delle sessioni di Anthropic, pianificare o
esplorare il 14%, analisi e testi il 13%. L'indagine conta perché oggi finisce fra i bug o resta
senza tipo.

**Seconda versione:** cambio di comportamento, prestazioni e test. Il cambio di comportamento è
frequente, ma soprattutto a conversazione già avviata, dove le tip non compaiono.

**Regole comuni**

1. Le tip compaiono solo nel messaggio che apre un compito, dopo la prima frase.
2. Al massimo tre, e mai per ciò che nel testo c'è già.
3. Se il tipo non è riconosciuto, due tip valide quasi sempre: **Quando è finito** e **Cosa non
   toccare**.
4. Se la richiesta è mista vince il verbo principale; il tipo si cambia dal menu.
5. Se il testo dice «senza modificare», «solo capire» o «un piano», il tipo è indagine o piano anche
   quando ci sono parole da bug o da feature.
6. In un'operazione che non si annulla (deploy, `DELETE`, push forzato) **Quando fermarsi** è la prima
   tip.

## Limiti

Le fonti riguardano soprattutto sviluppatori e lingua inglese. Nessuna misura se una tip migliora il
risultato: i formati sono dedotti da ciò che viene chiesto e da ciò che di solito manca. Il controllo
più utile sarebbe classificare con questi 12 formati i prompt nei transcript di chi usa Spritzer.

## Decisioni

Prese con l'utente il 22 dicembre 2026, provando il mockup.

1. **Niente compare da solo.** Più tip su un testo già scritto danno fastidio: il template si apre solo
   scrivendone il nome, da solo sull'ultima riga, e premendo `Tab`.
2. `template` mostra la lista; bastano due lettere, e il resto della parola appare in grigio. La lista è
   l'elenco di completamento che Prompt Cleaner usa già per i termini.
3. Aperto il template, la prima riga chiede la richiesta con un esempio. Le sezioni si vedono tutte
   insieme e si accendono quando la richiesta è scritta.
4. **Aprire un template non cancella niente.** Sparisce solo il nome digitato. Se un altro template è
   aperto le sezioni si sommano, e quelle in comune compaiono una volta sola.
5. Le sezioni finiscono nel prompt nell'ordine dei template, non in quello in cui si compilano.
6. Domande grigie e sezioni vuote non arrivano mai all'agente.
7. Usato un template, «Revisione» non segnala le parti mancanti, nemmeno dopo `Esc`.
8. La bozza ricorda i template aperti; un file `.prompt.md` contiene solo il testo.
9. I nomi valgono in italiano e in inglese; titoli e domande seguono la lingua dell'interfaccia.
10. Un interruttore nelle impostazioni, acceso di default. Nessun template creato dall'utente.
11. A parte (#227): in «Revisione» i consigli partono chiusi e le note di stile non segnano il testo.

### I dieci template

| Nome | Altri nomi | Richiesta | Sezioni e domande |
|---|---|---|---|
| `bug` | `errore` | Cosa non funziona? es. si perde il nome del workspace | **Cosa succede**: cosa vedi, e cosa ti aspettavi di vedere? · **Come riprodurlo**: cosa stavi facendo quando è successo? · **Verifica**: come ti accorgi che è a posto? |
| `indagine` | `causa`, `investigation` | Cosa vuoi capire? es. perché il consumo si aggiorna in ritardo | **Da quando**: quando è cominciato, e cosa è cambiato? · **Già escluso**: cosa hai già controllato? · **Cosa voglio indietro**: solo la causa, o anche una proposta? |
| `feature` | `nuovo` | Cosa vuoi aggiungere? es. l’esportazione in CSV | **Da imitare**: c’è già una parte simile da seguire? · **Accettazione**: cosa deve saper fare per dirla finita? · **Verifica**: come ti accorgi che funziona? |
| `refactor` | `migrazione`, `migration` | Cosa vuoi riorganizzare? es. passare al nuovo logger | **Perimetro**: quali parti toccare e quali no? · **Resta invariato**: cosa non deve cambiare per chi lo usa? · **Verifica**: quale prova dice che non si è rotto niente? |
| `piano` | `confronto`, `plan` | Cosa vuoi decidere? es. come supportare più finestre | **Vincoli**: cosa non si può cambiare o superare? · **Alternative**: quali strade hai già in mente? · **Cosa voglio indietro**: un piano, un confronto, una raccomandazione? |
| `revisione` | `review` | Perché vuoi farlo rivedere? es. prima di pubblicarlo | **Cosa rivedere**: quali file, commit o branch? · **Su cosa concentrarsi**: errori, sicurezza, chiarezza…? · **Cosa ignorare**: cosa sai già o non ti interessa? |
| `operazione` | `deploy`, `operation` | Cosa va eseguito? es. pubblicare la versione 0.9 | **Dove**: su quale branch, ambiente o macchina? · **Quando fermarsi**: prima di cosa deve chiederti conferma? · **Verifica**: come si vede che è riuscita? |
| `dati` | `sql`, `data` | Cosa vuoi sapere? es. i clienti fermi da 90 giorni | **Fonte**: quali tabelle o file, e quale periodo? · **Forma del risultato**: una tabella, un numero, un file? · **Permessi**: sola lettura, o può modificare? |
| `documento` | `guida`, `document` | Cosa deve scrivere Claude? es. le note di rilascio | **Per chi**: chi lo leggerà, e cosa sa già? · **Da cosa partire**: quali file o appunti usare? · **Forma**: quanto lungo, e c’è un esempio da seguire? |
| `studio` | `imparare`, `study` | Cosa vuoi studiare? es. gli indici full-text | **Fonti**: da dove partire: siti, libri, documentazione? · **Domande**: a cosa vuoi saper rispondere alla fine? · **Per il progetto**: vuoi ricavarne idee di feature? per quale parte? |

`studio` serve a imparare un argomento, staccato dal progetto, e se si vuole a ricavarne idee di
feature. È l'unico che scrive qualcosa da solo: «È uno studio: non modificare i file del progetto.»,
una riga normale che si può cambiare o togliere.
