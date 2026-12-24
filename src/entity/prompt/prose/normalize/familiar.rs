//! Parole di casa in un prompt da sviluppatore. Fra due correzioni possibili vince quella che in un
//! prompt ci si aspetta: `bottne` è `bottone`, non `botte`. Le parole comuni del controllo
//! ortografico ([`crate::entity::prompt::spell_rank`]) sono poche e non hanno questi nomi.

use std::collections::HashSet;
use std::sync::OnceLock;

use crate::entity::i18n::Lang;
use crate::entity::prompt::spell_rank::{common, typing_distance};

use super::super::Gender;
use super::super::clause::{self, Class};
use super::super::lexicon::{self, Forms};

/// Nomi e aggettivi italiani, nella forma base.
const NAMES_IT: &str = "accesso accettazione accorgimento account aggiornamento albero algoritmo allarme allegato \
     ambiente ambito analisi andamento anno annotazione anteprima applicazione approccio archivio area argomento \
     articolo aspetto assenza attesa attività attributo aumento autenticazione autore autorizzazione avviso avvio \
     azienda azione barra base batteria bisogno blocco bordo bottone bozza caduta calcolo calendario campo cambiamento cambio \
     canale capitolo carattere caricamento carico carrello carta cartella casella caso catalogo catena categoria causa \
     cella certificato chiamata chiarimento chiave chiusura ciclo cifra classe cliente clic coda codice collaudo \
     collegamento collezione colonna colore comando commento compilatore compilazione compito completamento componente \
     comportamento compressione concetto condizione conferma configurazione conflitto confronto connessione consegna \
     conseguenza consiglio consumo contatore contatto contenitore contenuto contesto conto contrasto contratto \
     controllo convenzione conversione conversazione copertura copia coppia corpo correzione corsia costante costo \
     costruttore creazione credenziale criterio cronologia dato data decimale decisione definizione descrizione \
     destinatario destinazione destra dettaglio diagramma differenza difetto dimensione dipendenza direttiva direttore \
     disco dispositivo distribuzione divisione documentazione documento domanda dominio dubbio durata eccezione effetto \
     elaborazione elemento elenco ente entità errore esame esecuzione esempio esercizio esito esigenza esperienza \
     esportazione estensione estratto etichetta evento fase fattura fatturazione fiducia figlio filtro fine finestra \
     firma flusso foglio fondo fonte forma formato formattazione formula fornitore frase frammento frequenza \
     funzionalità funzionamento funzione generazione gerarchia gestione gestore giorno grafico griglia gruppo icona \
     idea identificativo identificatore immagine impaginazione impatto implementazione importazione importo \
     impostazione indentazione indicazione indice indirizzo informazione ingresso inizio inizializzazione inserimento \
     installazione integrazione intenzione interfaccia interruzione intervallo intervento intestazione introduzione \
     invio istanza istruzione iterazione larghezza latenza lavoro lettera lettore lettura libreria licenza limite linea \
     lingua linguaggio lista livello logica lunghezza luogo macchina maiuscola mancanza manutenzione mappa margine \
     massimo matrice memoria menu mercato mese messaggio metodo metrica migrazione miglioramento minimo minuto misura \
     modalità modello modifica modo modulo momento monitoraggio motivo motore navigazione negozio nodo nome nota \
     notifica novità numero obiettivo occorrenza oggetto operatore operazione opinione opzione ora ordinamento ordine \
     origine ottimizzazione pacchetto pagamento pagina pannello parametro parentesi parola parte partenza passaggio passo pausa \
     percentuale percorso periodo permesso persona persistenza peso pezzo piano piattaforma pila posizione posto \
     preambolo preferenza prefisso preparazione prestazione preventivo prezzo priorità problema procedura processo prodotto \
     produzione profilo progettazione progetto programma promemoria proposta proprietà protocollo prova pubblicazione \
     pulizia pulsante punto qualità questione radice raccolta raggruppamento ragione rapporto recupero referenza \
     refuso regola regressione registrazione registro relazione rendimento requisito responsabile rete revisione \
     ricerca richiesta ricordo riepilogo riferimento rifiuto riga rilascio rimborso rimozione ripetizione riquadro \
     risorsa rischio risoluzione risparmio risposta risultato ritardo ritorno riunione riuso ruolo salvataggio scadenza \
     scelta scheda schema schermata schermo scopo script scrittura sconto secondo segnalazione segnale segreto selezione \
     semplificazione sequenza servizio sessione settimana settore sezione sfondo sicurezza sigla significato simbolo \
     sintassi sintesi sistema situazione soglia soluzione somma sorgente sospensione sottotitolo spazio specifica \
     spesa spiegazione spostamento squadra stampa stato stile storia storico strategia stringa strumento struttura \
     studio successo suggerimento supporto sviluppatore sviluppo tabella taglia tasto tema tempo tentativo terminale \
     termine testata testo tipo titolo tono totale traccia traduzione transazione trasferimento trasformazione turno \
     ufficio unità uscita uso utente utilizzo validazione valore valuta valutazione variabile variante variazione \
     velocità vendita verifica versione viaggio vincolo violazione virgola visita vista visualizzazione voce volta \
     vulnerabilità zona emoji logo dovrebbe dovrebbero dovresti potrebbe potrebbero potresti servirebbe servirebbero \
     vorrei vorremmo \
     accessibile adatto adeguato aggiuntivo alternativo alto anonimo aperto appropriato asincrono assoluto attento \
     attivo attuale automatico basso bello breve buono cattivo centrale chiaro chiuso circolare coerente comodo \
     compatibile compatto completo complesso comune condiviso configurabile conciso consistente continuo contrario \
     conveniente corretto corrente corto critico debole dedicato delicato deprecato diretto disponibile diverso \
     dinamico doppio duplicato efficace efficiente elegante errato esatto esistente esplicito essenziale esterno facile \
     falso fermo finale finto fisso fondamentale formale fragile frequente futuro generale generico giornaliero giusto \
     globale grande grave gratuito idempotente identico immutabile implicito importante incompleto indipendente inglese \
     iniziale interno intero inutile inutilizzato invariato isolato italiano largo leggero leggibile lento libero \
     locale lungo maggiore mancante manuale maiuscolo massimo mensile migliore minimo minore minuscolo moderno morto \
     multiplo naturale necessario negativo normale nullo numerico nuovo obbligatorio obsoleto opportuno opzionale \
     ordinato originale parallelo parziale pericoloso permanente personale personalizzato piccolo pieno portatile \
     positivo possibile precedente preciso predefinito presente primo principale privato pronto proprio pubblico pulito \
     puro recente reale regolare relativo remoto reattivo ridondante rigido riservato robusto rosso rotto scaduto \
     secondario seguente semantico semplice sensibile separato sicuro significativo simile sinistro sincrono singolo sintetico \
     solito sospetto specifico stabile statico strano stretto strutturato successivo sufficiente superfluo tecnico \
     temporaneo testuale tipico tradotto ultimo umano unico unitario unito univoco utile uguale valido vecchio veloce \
     vero verde visibile visivo vivo vuoto";

/// Nomi, aggettivi e avverbi inglesi al singolare, che i verbi del lessico non coprono.
const NAMES_EN: &str = "ability above account action active actual additional address admin after again algorithm alert \
     along already also amount analysis annotation another answer anyway application approach approval argument array \
     article aspect assertion async asynchronous attribute author authentication authorization automatic available \
     average backend background backup backward bad badge banner bar basic batch because behavior behaviour below \
     benchmark best better between big billing block body boolean both bottom boundary branch breaking brief broken \
     browser bucket buffer bug bullet business button byte cache calculation calendar callback candidate card care careful \
     carefully cart case category cause cell certain changelog channel chapter character chart choice chunk circular \
     class clean cleanup clear clearly client clock code codebase collection color colour column command comment common company \
     comparison compatible compiler complete complex component concern concise concurrency condition config \
     configurable configuration conflict connection consistent console constant constraint constructor consumer container content \
     context contract contributor controller convention conversation conversion cookie copy core correct correctly cost \
     counter country coverage crash credential critical current custom customer daily dark dashboard data database date day \
     dead deadline deadlock decimal decision deep default definition delay dependency deployment description \
     destination detail developer device diagram dialog different difference digit direct directly directory dirty \
     discount disk display document documentation domain double draft driver dropdown duplicate duration dynamic early \
     easy edge editor effect efficient either element email emoji empty endpoint engine engineer enough entire entity entry \
     environment equal error even event every exact exactly example exception existing expected expensive expired \
     explanation explicit expression extension external extra factory failure fallback false fast feature feedback \
     field file filter final first fixture flag flaky flow folder following font footer form format formatter fragment \
     framework frequency fresh frontend full function functional functionality future gateway general generation generic \
     global goal good graph green grid group guard guide handler hash header heading health heavy helper hidden high \
     history home hook host hour icon idea idempotent identical identifier image immutable impact implementation \
     implicit important improvement incoming independent index individual info information initial inline inner input \
     inside instance instead instruction integration interface internal interval invalid invoice issue item iteration \
     job key keyboard keyword label language large last late latency later latest layer layout leading leak least left \
     legacy length less level library license light limit line link lint list listener little loader local location \
     lock logger logic login logo long loop loose low machine main maintainer maintenance major manager manual map margin \
     market match matrix maximum meaning measurement member memory menu message metadata method metric middleware \
     migration minimal minimum minor minute missing mistake mode model modern module moment money monitor month more \
     most multiple name namespace native navigation necessary nested network new next node normal note notification \
     null number object obsolete obvious offset official old once online open operation operator opinion option \
     optional order organization origin original other outcome outdated outer output outside overhead overview own \
     owner package page pagination pair panel paragraph parallel parameter parent parser part partial partner password \
     past path pattern payload payment people performance period permission persistent person phase pipeline place \
     placeholder plain plan platform plugin point pointer policy pool popup port position possible precise prefix \
     preamble present preview previous price primary priority private problem procedure process processor producer product \
     production professional profile program progress project prompt proper properly property proposal protocol provider \
     proxy public pure purpose quality quantity query question queue quick quickly race random range rate raw reader \
     readable ready real reason receipt recent record recovery red redirect reducer redundant reference region \
     registration registry regression related relationship release relevant reliable reminder remote replica report \
     repository request required requirement resource response responsive result retry return reusable review revision right risk \
     robust role root route router routine row rule runtime safe same sample scenario schedule schema scope score screen \
     script search second secondary secret section secure security seed segment selector sensitive sentence separate \
     sequence serializer server service session setting setup several shape shared shell shop short shortcut side \
     signature significant similar simple single size skeleton slot slow small smaller faster snapshot snippet software solution some \
     sort source space spec special specific specification speed stable stack staging stage stale standard state \
     statement static statistics status step still storage store story strategy stream strict string strong structure \
     style subject submission subscription successful suffix suggestion suite summary support surface switch symbol \
     synchronous syntax system tab table tag target task team technical template temporary tenant terminal test testable text \
     than theme thing third thread threshold through time timeout timer timestamp tiny title toast together token tone tool \
     toolbar tooltip top topic total trace traffic trailing transaction transition translation transparent tree trigger \
     true twice type typo unchanged under unexpected unique unit unknown unnecessary unrelated unsafe unused update \
     upload upstream usage useful user usually utility valid validation validator value variable variant various vendor \
     verbose version very video view viewport violation visible visit visitor visual warning watcher way week weekly \
     well whole wide widget width window word worker workflow workspace wrapper wrong year zone";

/// Le parole che un prompt usa di più: fra due correzioni ugualmente vicine sono le più probabili.
const TOP_IT: &str = "aggiungi branch campo cartella chiave classe codice componente configurazione dato dipendenza documentazione errore \
     file funzione lista metodo modifica modulo nome nuovo ordine pagina parametro progetto riga risposta richiesta \
     rimuovi scrivi servizio solo stato tabella test testo tipo usa utente valore versione";
const TOP_EN: &str = "add branch button change class code component configuration data dependency documentation error field file \
     fix folder function key line list make method module name new order page parameter project query remove request \
     response run service state table test text type update use user value version when write";

/// Vero per le parole più usate di tutte in una lingua.
pub(super) fn is_top(form: &str, lang: Lang) -> bool {
    let list = if lang == Lang::It { TOP_IT } else { TOP_EN };
    let lemma = if lang == Lang::It {
        lexicon::noun_lemma(form, lang, Gender::Unknown)
    } else {
        lexicon::english_singular(form)
    };
    list.split_whitespace().any(|w| w == form || w == lemma)
}

fn set(list: &'static str) -> HashSet<&'static str> {
    list.split_whitespace().collect()
}

/// Vero se la parola, in minuscolo, è di quelle che un prompt in questa lingua usa di continuo.
pub(super) fn is_familiar(form: &str, lang: Lang) -> bool {
    static TABLES: OnceLock<[HashSet<&'static str>; 2]> = OnceLock::new();
    let [names_it, names_en] = TABLES.get_or_init(|| [set(NAMES_IT), set(NAMES_EN)]);
    let grammar = clause::grammar_class(form, lang).is_some_and(|c| c != Class::Subject);
    if common(lang).binary_search(&form).is_ok() || lexicon::is_tech_name(form) || grammar {
        return true;
    }
    if lang == Lang::En {
        return names_en.contains(lexicon::english_singular(form).as_str()) || lexicon::english_verb(form).is_some();
    }
    let everyday = Forms(!(Forms::PAST.0 | Forms::FUTURE.0));
    names_it.contains(form)
        || lexicon::italian_nouns(form).iter().any(|(lemma, ..)| names_it.contains(lemma.as_str()))
        || lexicon::italian_adjective(form).is_some_and(|lemma| names_it.contains(lemma.as_str()))
        || lexicon::italian_verbs(form).iter().any(|v| v.forms.has(everyday) && lexicon::is_everyday(&v.lemma))
}

/// Parole con le loro lettere, per scartare in fretta quelle lontane.
type Index = Vec<(u32, String)>;

/// Parole di casa di una lingua a un errore di battitura da `typed`: completano quelle del
/// dizionario, che per una parola inglese in una frase italiana non le dà.
pub(super) fn near(typed: &str, lang: Lang) -> Vec<&'static str> {
    static WORDS: OnceLock<[Index; 2]> = OnceLock::new();
    let read = |lang: Lang| {
        let names = if lang == Lang::It { NAMES_IT } else { NAMES_EN };
        let plurals = NAMES_EN.split_whitespace().filter(|_| lang == Lang::En).map(|w| format!("{w}s"));
        let plain = names.split_whitespace().chain(common(lang).iter().copied()).chain(lexicon::tools());
        index(plain.map(str::to_string).chain(plurals).chain(lexicon::verb_forms(lang)))
    };
    close(&WORDS.get_or_init(|| [read(Lang::It), read(Lang::En)])[usize::from(lang == Lang::En)], typed)
}

/// Verbi con cui comincia una richiesta ([`lexicon::orders`]) a un errore da `typed`.
pub(super) fn near_orders(typed: &str, lang: Lang) -> Vec<&'static str> {
    static WORDS: OnceLock<[Index; 2]> = OnceLock::new();
    let read = |lang| index(lexicon::orders(lang).iter().cloned());
    close(&WORDS.get_or_init(|| [read(Lang::It), read(Lang::En)])[usize::from(lang == Lang::En)], typed)
}

fn index(words: impl Iterator<Item = String>) -> Index {
    let mut words: Vec<String> = words.collect();
    words.sort_unstable();
    words.dedup();
    words.into_iter().map(|w| (letters(&w), w)).collect()
}

fn close(words: &'static Index, typed: &str) -> Vec<&'static str> {
    let here = letters(typed);
    let near = words.iter().filter(|(set, w)| (set ^ here).count_ones() <= 2 && one_slip(typed, w));
    near.map(|(_, w)| w.as_str()).collect()
}

/// Un solo errore di battitura, fra quelli comuni ([`typing_distance`]).
pub(super) fn one_slip(typed: &str, form: &str) -> bool {
    typed.len().abs_diff(form.len()) <= 2 && typing_distance(typed, form) <= 0.9
}

/// Lettere presenti in una parola, un bit ciascuna: un errore solo ne cambia al massimo due.
fn letters(word: &str) -> u32 {
    word.bytes().fold(0, |set, b| set | 1 << if b.is_ascii_lowercase() { b - b'a' } else { 26 })
}
