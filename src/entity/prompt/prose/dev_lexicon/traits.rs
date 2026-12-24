//! Stati e stili di una cosa: acceso o spento, obbligatorio o facoltativo, crescente o
//! decrescente, lingua, tono, formato.

use std::ops::Range;
use std::sync::OnceLock;

use super::super::cards::{canon, Claim, Fact, Policy};
use super::super::lexicon;
use super::super::{Action, Gender};
use super::pattern::Phrases;
use super::{Axis, Reading, Table};

const fn thing(name: &'static str, nouns: &'static [&'static str], values: &'static [(&'static str, &'static str)]) -> Axis {
    Axis { name, policy: Policy::Thing, nouns, values }
}

const fn whole(name: &'static str, nouns: &'static [&'static str], values: &'static [(&'static str, &'static str)]) -> Axis {
    Axis { name, policy: Policy::Work, nouns, values }
}

const fn state(name: &'static str, nouns: &'static [&'static str], values: &'static [(&'static str, &'static str)]) -> Axis {
    Axis { name, policy: Policy::State, nouns, values }
}

const AXES: &[Axis] = &[
    state("attivo", &[], &[
        ("sì", "abilita/abilitare/abilitato/abilitata/abilitati/abilitate/abilitalo/abilitala | attiva/attivare/attivo/attivi/attive/attivato/attivata/attivati/attivate/attivalo/attivala | accendi/accendere/acceso/accesa/accesi/accese | enable/enabled/enabling/enables | activate/activated/activating | turn/turned/switch/switched on | turn/switch it/them on | on by default"),
        ("no", "disabilit* | disattiv* | spegni/spegnere/spento/spenta/spenti/spente/spegnilo/spegnila | disable/disabled/disabling/disables | deactivat* | turn/turned/switch/switched off | turn/switch it/them off | off by default"),
    ]),
    state("visibile", &["schermo", "schermata", "interfaccia"], &[
        ("sì", "mostra/mostrare/mostrato/mostrata/mostrati/mostrate/mostrino/mostri/mostralo/mostrala/mostrali/mostrale | visibil* | show/shown/showing/shows | visible | display/displayed | aperto/aperta/open/expanded/espanso/espansa by/per default/impostazione"),
        ("no", "nascond* | nascost* | nasconda/nascondano | invisibil* | hide/hides/hidden/hiding | invisible | chiuso/chiusa/closed/collapsed/collassato/collassata/compresso by/per default/impostazione"),
    ]),
    state("compreso", &["conteggio", "calcolo"], &[
        ("sì", "copri*/cover/covers/covering | anche/also/pure i/gli/le/il/la/the | includi/includere/include/included/including/inclus* | comprendi/comprendere/comprese/compresi/compreso/compresa | conta/contare/count/considera/considerare/consider anche/also/pure | tieni conto di/del/dei/degli/delle"),
        ("no", "lascia*/lasciare/lascia .. fuori/perdere | leave/leaving/left .. out | tieni* fuori | non/not/don/t .. considerare/consider/cover/coprire | skip/salta* .. casi/cases/errori/errors | esclud* | esclus* | exclude/excluded/excluding/excludes | scarta/scartare/scartati/scartate | leave/filter out | filtra* via | ignora/ignorare/ignore/ignorati | ometti/omettere/omit/omitted | non contare | don t count | tralascia*"),
    ]),
    state("obbligatorio", &["campo", "valore", "inserimento", "compilazione"], &[
        ("sì", "se/if .. manca/mancano/missing/vuoto/empty .. .. blocca*/rifiut*/block/reject/impedi* | obbligatori* | required | mandatory | compulsory | non può/possono/deve/devono essere vuot*/null/nullo | cannot/can't/must be empty/null/blank | can/must not be empty/null/blank | not null | non null | va/vanno/must/deve/devono sempre? be? compilat*/filled/inserit*/fornit*/provided"),
        ("no", "facoltativ* | opzional* | optional | nullable | può/possono essere vuot*/null/nullo/omess* | can/may be empty/null/blank/omitted | can/may be left empty/blank/out | può/possono mancare | si può lasciare vuoto"),
    ]),
    thing("accesso", &["accesso", "access", "autenticazione", "authentication", "auth", "login", "token", "jwt", "endpoint", "api", "utente", "richiesta"], &[
        ("libero", "endpoint/endpoints/pagina/pagine/page/pages/route/bucket/link/url/repo/repository/rotta/dashboard/report/server pubblic*/public | essere/è/sia/sono/is/are/be/resta/rimane/remains/stay/stays/rendi/rendilo/rendila/make .. pubblic*/public | senza/without/no un/an/a? autenticazione/authentication/auth/login/token/credenziali/registrazione/account | non/not .. richied*/require/serve/need .. autenticazione/authentication/auth/login/token | needs/requires no authentication/auth/login/token | no .. auth/authentication/login .. required/needed/necessary | anonymous access/users/requests can/may/allowed? | accesso anonimo | accessibil*/accessible/open/aperto/aperta .. tutti/everyone/anyone/chiunque | publicly accessible/available | unauthenticated access/requests .. allowed/ok/fine"),
        ("protetto", "richied*/require/requires/requiring/serve/needs/need/must .. autenticazione/authentication/auth/login/token/jwt/credenziali/bearer/authenticated | protegg*/protett*/protect/protected .. | solo/only .. autenticati/loggati/registrati/authenticated/logged/logged-in/registered/admin | autenticati/authenticated/logged-in only/soltanto | rifiut*/reject/blocca*/deny/refuse .. senza/without .. token/jwt/auth*/credenziali/login/key | reject/block/deny/rifiuta*/blocca* .. anonymous/unauthenticated/anonim* | dietro/behind .. login/autenticazione/auth/vpn | 401 .. senza/without/if/se .. token/auth* | essere/è/sia/is/are/be/resta/make/rendi .. privat*/private/riservat*/restricted"),
    ]),
    thing("sincrono", &["modo", "chiamata", "call", "coda", "queue", "job", "richiesta", "risposta"], &[
        ("sì", "sincrono/sincrona/sincroni/sincrone/sincronamente | synchronous/synchronously/sync | in linea nella richiesta | bloccante/bloccanti/blocking | wait/waits/waiting .. to be/finish/complete/return sent/done/finished/completed/processed/saved/written? | wait/waits .. until .. sent/done/finished/completed/processed | aspett*/attend* .. sia/siano/venga/vengano/abbia/che .. inviat*/finit*/complet*/terminat*/conclus*/spedit*/salvat*/elaborat* | aspett*/attend* .. fine/termine/completamento/invio/conferma/esito .. | within the request | inside the request handler"),
        ("no", "asincron* | asynchronous/asynchronously/async | in background | in sottofondo | in differita | background job/task/worker/thread | in/via/con/through/tramite/on/to una/la/a/the? coda/queue | accoda*/enqueue/queue it/them/the/.. | fire and forget | fire-and-forget | non-blocking | non bloccant* | senza/without aspettare/attendere/bloccare/waiting/blocking .."),
    ]),
    state("parallelo", &["modo"], &[
        ("sì", "in parallelo | in parallel | parallelizz* | parallelize | concurrently | contemporaneamente | simultaneamente | at the same time | all together | in contemporanea | multithread*"),
        ("no", "in sequenza | sequenzial* | sequential* | in series/serie | serially | uno/una alla/per volta | one at a time | one by one | uno/una dopo l altro/altra | one after another/the | single-threaded | single thread | in un solo thread | aspett*/attend*/wait/waits/waiting .. finit*/finisc*/termin*/complet*/finish/finishes/finished/end/ends/pass/passes/done/succeed/succeeds | solo/only .. dopo/after/quando/once/when .. finit*/finisc*/finished/finishes/done"),
    ]),
    state("a blocchi", &["riga", "record", "dato", "volta", "transazione"], &[
        ("sì", "a blocchi | in batches | in batch | a lotti | in/a chunks/chunk | a gruppi di | in small batches | a scaglioni | gradualmente | gradually | incrementally | a tappe | in più passaggi | in più step"),
        ("no", "in/con un/una/un'unica/unica/sola/solo/single/one/a unica? sola? volta/colpo/statement/transazione/update/istruzione/query/go/transaction/shot/step sola/solo/unica? | tutto insieme | tutti insieme | all at once | in blocco | in one go | in one shot | big bang | in un'unica volta"),
    ]),
    thing("crescente", &["ordine", "ordinamento", "sort", "order", "data", "date", "lista"], &[
        ("sì", "più/the vecchi/vecchie/vecchio/oldest .. in/on cima/top/alto | per/per primi/prime/primo i/le/quelli/quelle? più vecchi/vecchie | crescente/crescenti | ascendente | ascending | asc | dal/dalla/dai/dalle/from più/the? vecchio/vecchia/vecchi/vecchie/oldest al/alla/ai/alle/to? più/the? recente/recenti/nuovo/nuovi/newest/latest? | dal/dalla/dai/dalle meno recente/recenti | dal/dalla più piccolo/piccola/basso/bassa/economico | oldest/earliest/smallest/lowest/cheapest first/to | from lowest/smallest/oldest | prima i/le/il/la più vecchi/vecchie/vecchio | ordine/order cronologico/chronological | chronological order"),
        ("no", "più/the recenti/nuovi/nuove/newest/latest/recent .. in/on cima/top/alto | per/per primi/prime/primo i/le/quelli/quelle? più recenti/nuovi/nuove | decrescente/decrescenti | discendente | descending | desc | dal/dalla/dai/dalle/from più/the? recente/recenti/nuovo/nuova/grande/alto/alta/newest/latest al/alla/ai/alle/to? più/the? vecchio/vecchia/vecchi/piccolo/basso/bassa/oldest? | dagli/dal/dai ultimi/ultimo | newest/latest/largest/highest/biggest first/to | most recent first/ones/at | from newest/latest/highest/largest | prima i/le/il/la/gli più recenti/nuovi/nuove/recente | reverse chronological | cronologico inverso | ordine cronologico inverso | recent ones first"),
    ]),
    thing("tono", &["tono", "tone", "stile", "style", "testo", "lettore", "utente", "reader", "registro", "linguaggio", "messaggio"], &[
        ("formale", "formale/formali | formal | del/il lei | tono/stile/tone/style .. professional*/istituzionale | professional tone | corporate | linguaggio formale"),
        ("informale", "informal* | del/il tu | amichevol* | friendly | casual | colloquial* | confidenzial* | conversational | rilassato | scherzos* | playful | slang | ironic*"),
    ]),
    thing("lunghezza", &["risposta", "spiegazione", "testo", "riepilogo", "output", "commento", "paragrafo", "frase", "passaggio", "step", "descrizione", "description", "elenco", "messaggio", "parola", "line", "riga"], &[
        ("breve", "breve/brevi/brevemente | concis* | sintetic* | stringat* | short/shorter | brief/briefly | concise/concisely | terse | poche/poca righe/parole/frasi | a few/couple lines/words/sentences/of | in una/one/a single? riga/frase/sentence/line/parola | essenzial* | ridott* all'osso | no more than a/one .. | solo l essenziale | keep it short/minimal | minimal* | tl;dr"),
        ("lunga", "dettagliat* | in dettaglio | nel dettaglio | nei dettagli | detailed | in detail/depth/full | in-depth | esaustiv* | exhaustive/exhaustively | approfondit* | thorough/thoroughly | comprehensive | verbose | prolisso | estes* | lungo/lunga/lunghi/lunghe | long/lengthy | ogni/every/each/tutti/all i/the/single? passaggio/passaggi/step/steps/dettaglio/dettagli/detail/details | passo passo | step by step | per filo e per segno"),
    ]),
    thing("tema", &["tema", "theme", "modalità", "mode", "sfondo", "background", "interfaccia", "app", "colore"], &[
        ("scuro", "tema/theme/modalità/sfondo/versione .. scuro/scura/dark/nero | dark theme/mode/background/version | dark by default"),
        ("chiaro", "tema/theme/modalità/sfondo/versione .. chiaro/chiara/light/bianco | light theme/mode/background/version | light by default | white background"),
    ]),
    thing("colore", &["colore", "color", "tinta", "sfondo", "bordo", "testo"], &[
        ("rosso", "rosso/rossa/rossi/rosse/red"),
        ("blu", "blu/blue/azzurro/azzurra"),
        ("verde", "verde/verdi/green"),
        ("giallo", "giallo/gialla/gialli/gialle/yellow"),
        ("arancione", "arancione/arancioni/orange"),
        ("grigio", "grigio/grigia/grigi/grigie/gray/grey"),
        ("nero", "nero/nera/neri/nere/black"),
        ("bianco", "bianco/bianca/bianchi/bianche/white"),
        ("viola", "viola/purple/violet"),
        ("rosa", "rosa/pink"),
    ]),
    thing("lato", &["lato", "side", "parte", "pagina", "schermo", "allineamento"], &[
        ("sinistra", "a/alla/sulla/sul/di/in/da sinistra | sinistra | on/to the left | left side/sidebar/column/of | left-aligned | align* .. left"),
        ("destra", "a/alla/sulla/sul/di/in/da destra | destra | on/to the right | right side/sidebar/column/of | right-aligned | align* .. right"),
        ("centro", "al centro | centrat* | centered | in the center/middle | align* .. center | center it/the .."),
    ]),
    thing("altezza", &["parte", "pagina", "schermo", "zona", "area"], &[
        ("alto", "in alto | in cima | at/on the top | top of/bar/right/left | in testa"),
        ("basso", "in basso | in fondo | at/on the bottom | bottom of/bar/right/left | in calce | a piè di pagina"),
    ]),
    thing("orientamento", &["layout", "orientamento", "orientation", "formato", "disposizione"], &[
        ("orizzontale", "orizzontal* | horizontal* | landscape | in riga | affiancat* | side by side"),
        ("verticale", "vertical* | portrait | in colonna | impilat* | stacked"),
    ]),
    thing("nomi", &["nome", "name", "naming", "convenzione", "convention", "stile", "case", "identificatore", "identifier"], &[
        ("camelCase", "camelcase | camel case | camel-case"),
        ("snake_case", "snake_case | snake case | snake-case"),
        ("kebab-case", "kebab-case | kebab case"),
        ("PascalCase", "pascalcase | pascal case | uppercamelcase"),
        ("MAIUSCOLO", "screaming_snake_case | upper_case | tutto maiuscolo | in maiuscolo | uppercase | all caps"),
        ("minuscolo", "tutto minuscolo | in minuscolo | lowercase"),
    ]),
    thing("rientro", &["rientro", "indentazione", "indentation", "codice", "file", "tab", "spazio", "space", "progetto"], &[
        ("tab", "indent*/rientr* .. tab/tabs/tabulazion* | tabs | usa/use/usare/using/con/with/i tab | tabulazion*"),
        ("spazi", "indent*/rientr* .. spazi/spaces | spaces | due/quattro/2/4/two/four spazi/spaces | usa/usare/con/gli spazi"),
    ]),
    thing("virgolette", &["virgoletta", "apice", "quote", "stringa", "string", "codice"], &[
        ("singole", "virgolette/apici singol* | single quotes/quote | apice singolo"),
        ("doppie", "virgolette/apici doppi* | doppi/doppie apici/virgolette | double quotes/quote"),
    ]),
    thing("punto e virgola", &["codice", "istruzione", "semicolon"], &[
        ("con", "con/with/usa/use/metti/always/sempre .. semicolons/semicolon | con/usa/metti/sempre .. punto/punti e virgola"),
        ("senza", "senza/without/no/niente semicolons/semicolon | senza/niente punto/punti e virgola | semicolon-free | semicolon-less"),
    ]),
    thing("separatore", &["separatore", "separator", "delimiter", "delimitatore", "campo", "csv", "file", "valore"], &[
        ("punto e virgola", "separat*/delimit* .. punto e virgola | semicolon-separated | semicolon/semicolons as/separat*/delimit* | separat*/delimit* .. semicolon/semicolons"),
        ("virgola", "separat*/delimit* la/una/da/dalla/con/is/by/a/the? virgola/comma/commas | comma-separated | virgola come separatore | separatore virgola"),
        ("tab", "separat*/delimit* .. tab/tabs/tabulazion* | tab-separated | tsv"),
        ("pipe", "separat*/delimit* .. pipe | pipe-separated"),
    ]),
    thing("fuso orario", &["fuso", "timezone", "orario", "ora", "data", "date", "time", "zone", "zona", "dato"], &[
        ("UTC", "utc | gmt | zulu"),
        ("locale", "fuso .. locale/italiano/utente/roma/cliente | ora/orario locale/italiana/italiano | local time/timezone | user's/server's/user/server timezone | timezone of .. | europe//rome | europe//* | cet | cest | america//* | rome time/timezone | ora di roma"),
    ]),
    thing("formato data", &["formato", "data", "date", "giorno", "format"], &[
        ("ISO 8601", "iso 8601 | iso8601 | iso-8601 | yyyy-mm-dd | aaaa-mm-gg | rfc 3339 | rfc3339 | iso format | formato iso"),
        ("gg/mm/aaaa", "gg//mm//aaaa | dd//mm//yyyy | gg-mm-aaaa | dd-mm-yyyy | gg.mm.aaaa | formato italiano/europeo"),
        ("mm/dd/yyyy", "mm//dd//yyyy | mm//gg//aaaa | formato americano | us/american format"),
        ("timestamp", "unix timestamp/time/epoch | epoch | timestamp unix/numeric* | millisecondi/milliseconds/secondi/seconds da/dal/dall/since .. epoch"),
    ]),
    thing("tipo di dato", &["tipo", "type", "colonna", "campo", "valore", "salvataggio", "decimale", "dato"], &[
        ("intero", "come/as/un/an/in/tipo/type/di intero/interi/integer/integers/int/bigint | in cents | in/come centesimi | centesimi | minor units | integer cents/column/type/values?"),
        ("virgola mobile", "come/as/un/a/in/tipo/type/di/usa/use float/floats/double/doubles/float64/real | virgola mobile | floating point/point | float column/type | double precision"),
        ("decimale", "come/as/un/a/in/tipo/type/di/usa/use decimal/numeric/bigdecimal/decimali/decimale | decimal/numeric column/type | numeric(* | bigdecimal"),
        ("testo", "come/as/una/a/in/tipo/type/di string/strings/stringa/stringhe/varchar/text/testo | varchar | text column | string column/type"),
        ("booleano", "come/as/un/a/tipo/type/di boolean/booleano/bool | boolean column/flag | flag booleano"),
        ("json", "come/as/in/tipo/type jsonb | json/jsonb column | colonna json/jsonb"),
        ("enum", "come/as/un/an/tipo/type enum/enumerazione | enum"),
    ]),
    thing("identificativi", &["id", "chiave", "primary", "key", "primario", "identificativo", "identifier", "tabella", "tipo", "ids"], &[
        ("UUID", "uuid | uuids | guid | guids | ulid | uuidv7 | uuidv4"),
        ("progressivi", "auto-increment* | autoincrement* | auto increment* | auto-incrementing | serial | bigserial | id/ids/chiave/chiavi/identity .. incremental*/progressiv*/sequenzial*/sequential/numeric*/intere/interi/integer | identity column/columns | integer/incremental/numeric/sequential id/ids/keys/key/primary"),
    ]),
    Axis {
        name: "cancellazione",
        policy: Policy::Single,
        nouns: &["cancellazione", "riga", "record", "delete", "deletion", "eliminazione", "database", "tabella", "flag", "colonna", "row", "rows"],
        values: &[
            ("logica", "soft delete/deletes/deleted/deletion/deleting | soft-delete* | cancellazion*/eliminazion*/rimozion* .. .. logic* | logicamente | logical* delet* | logical deletion/deletes | deleted_at | is_deleted | marca*/segna* .. cancellat*/eliminat* | mark/marked/marking .. as? deleted/inactive | flag* .. deleted/cancellat*/eliminat*"),
            ("fisica", "hard delete/deletes/deleted/deletion | hard-delete* | cancellazion*/eliminazion*/rimozion* .. .. fisic*/definitiv* | elimina*/cancella*/rimuov* .. fisicamente/definitivamente | fisicamente | definitivamente | permanently/physically delet*/remov*/erase* | delet*/remov*/erase* .. permanently/physically | delete/remove the/their/its? row/rows/record/records from | delete from | cancella*/elimina* .. riga/righe/record dal/dalla"),
        ],
    },
    state("cifratura", &["disco", "dato", "canale", "trasporto", "algoritmo", "file"], &[
        ("sì", "cifra/cifrare/cifrato/cifrata/cifrati/cifrate/cifrali | crittograf* | criptat*/cripta* | encrypt/encrypted/encrypting/encryption | con/over/via/with/tramite/su https/tls/ssl"),
        ("no", "in chiaro | unencrypted | plain text | plaintext | cleartext | decifrat* | senza/without cifratura/encryption/tls/https/ssl | over/via/su/in http | http semplice"),
    ]),
    state("in cache", &["cache", "header", "risposta", "ttl", "minuto", "secondo", "ora", "giorno", "redis", "memoria"], &[
        ("sì", "cache/cachare/cacha the/it/them/all/every/this/these/le/la/i/gli/il/for | cached | caching | metti*/mettere/tieni/salva*/conserva*/store/keep/put .. in/in the? cache | memoizz* | memoize | usa/use/aggiungi/add una/a/the/la? cache .. | con/with una/a? cache"),
        ("no", "no-cache | no-store | never cache | uncached | sempre/always .. aggiornat*/fresh/live/up-to-date/fresco/freschi/database | bypass* .. cache | senza/without/no cache/caching | nessuna/niente cache | real-time data | hit the database every time"),
    ]),
    state("ritenta", &["tentativo", "attempt", "errore", "retry", "volta", "chiamata", "call", "richiesta"], &[
        ("sì", "riprova*/ritenta*/riprovare/ritentare | retry/retries/retried/retrying | tentativ* .. volte | con/with/add/aggiungi .. retry/retries/backoff | backoff"),
        ("no", "senza riprovare/ritentare/retry | no/without/niente/nessun/zero retry/retries/retrying/tentativi | fail fast/immediately | fallire/fallisci/fallisca subito/immediatamente | al primo errore .. | on the first error/failure"),
    ]),
    thing("dove si apre", &["pagina", "utente", "messaggio", "schermata", "click", "modale", "toast"], &[
        ("modale", "in/as/come/con/with/using/into/via/usa/use/apri/open un/una/a/an/the/nella/la/modale? modale/modal/dialog/dialogo/popup/pop-up/finestra | finestra modale | modal dialog/window"),
        ("pagina", "in/on/su/come/as/into/to un/una/a/its/the/own/una? nuova/separata/dedicata/new/separate/dedicated/own/full/altra pagina/page/scheda/route/schermata/screen | pagina a parte/sé/dedicata/separata | full-page | separate/dedicated page | naviga* a/verso .. pagina"),
        ("toast", "in/as/come/con/with/using/via/usa/use un/una/a/the? toast/snackbar | toast | snackbar"),
        ("inline", "inline | in linea | dentro la riga | nella stessa pagina | on the same page | in place"),
        ("pannello", "in/as/come/con/with/using/into un/una/a/the? drawer/pannello/panel/sidebar laterale/side? | side panel | pannello laterale | bottom sheet"),
        ("tooltip", "in/as/come/con/with/using un/una/a/the? tooltip"),
    ]),
    thing("controllo", &["campo", "scelta", "utente", "input", "selezione", "valore", "opzione", "option", "form", "filtro"], &[
        ("tendina", "dropdown | drop-down | select box/menu/element | menu a tendina | tendina | combobox"),
        ("radio", "radio button/buttons/group? | pulsanti di opzione"),
        ("checkbox", "checkbox | checkboxes | casella/caselle di spunta"),
        ("testo libero", "campo di testo | campo libero | testo libero | text field/input/box | free text | free-text | textarea"),
        ("autocompletamento", "autocomplete | autocompletamento | typeahead | campo di ricerca con suggerimenti"),
        ("interruttore", "toggle | interruttore | toggle switch"),
        ("slider", "slider | cursore a scorrimento"),
        ("calendario", "date picker | datepicker | selettore di data"),
    ]),
    thing("scorrimento", &["lista", "list", "paginazione", "pagination", "elemento", "tabella", "risultato", "pagina"], &[
        ("infinito", "infinite scroll/scrolling | scroll infinito | scorrimento infinito | infinite-scroll"),
        ("a pagine", "paginazione classica/numerata/tradizionale | pagine numerate | numbered pages/pagination | page numbers | numeri di pagina | next/prev/previous and/e previous/next/prev? buttons | pulsanti avanti/precedente e indietro/successivo | classic pagination"),
        ("a richiesta", "load more/more-button? | carica/mostra altri/altro/altre | show more button"),
    ]),
    thing("paginazione", &["paginazione", "pagination", "lista", "endpoint", "api", "pagina"], &[
        ("offset", "offset | limit//offset | limit e offset | limit and offset | page number parameter"),
        ("cursore", "cursor | cursor-based | keyset | a cursore | cursor based | con cursore"),
    ]),
    thing("griglia", &["layout", "css", "pagina", "disposizione", "elemento"], &[
        ("grid", "css grid | grid layout | display grid | con/with/use/usa/using la/a? grid"),
        ("flexbox", "flexbox | flex | display flex"),
        ("float", "float left/right | css floats"),
        ("tabella", "table layout | tabelle html | layout a tabelle"),
    ]),
    thing("unità", &["dimensione", "font", "size", "css", "unità", "misura", "margine", "carattere"], &[
        ("px", "in/usa/use/con/with/using px/pixel/pixels | pixel fissi | fixed pixels | valori/unità px/pixel"),
        ("rem", "in/usa/use/con/with/using rem/em | unità relative/rem | rem units | relative units | rem"),
    ]),
    thing("componenti", &["componente", "react", "codice", "stile"], &[
        ("classi", "class component/components/based | class-based | componenti a/di classe/classi | componenti classe"),
        ("funzioni", "function/functional component/components | componenti funzionali | componenti funzione | react hooks | con/with/usa/use gli/i? hook/hooks"),
    ]),
    thing("api di vue", &["componente", "vue"], &[("options", "options api"), ("composition", "composition api | script setup")]),
    thing("asincronia", &["codice", "funzione", "chiamata", "stile", "asincrono"], &[
        ("callback", "callback/callbacks | a callback"),
        ("promise", "promise chain/chains | promises | catena di promise | then()"),
        ("async/await", "async//await | async await | async/await functions/syntax"),
    ]),
    thing("selettori", &["selettore", "selector", "elemento", "test", "e2e"], &[
        ("data-testid", "data-testid | data-test | data-cy | test id/ids | testid | test-id"),
        ("classi CSS", "classi/classe/selettori/nomi css | css class/classes/selector/selectors | class names/name | nomi delle classi"),
        ("ruolo o testo", "getbyrole | by role/text/label | ruolo aria | aria roles/role | testo visibile | visible text | accessible name"),
        ("XPath", "xpath"),
    ]),
    state("se va male", &["errore", "error", "funzione", "metodo", "caso"], &[
        ("eccezione", "lanci*/solleva*/throw/throws/raise/raises/throwing .. eccezion*/exception/exceptions/errore/error"),
        ("valore", "restitui*/ritorn*/return/returns/returning .. null/none/nil/false/undefined/result/option/-1 | null invece | result type | tipo result | codice/codici di errore | error code/codes"),
    ]),
    thing("primaria o replica", &["database", "db", "nodo", "node", "istanza", "instance", "query"], &[
        ("primaria", "primary database/db/node/instance/server | the primary | sul/dal/il/contro/verso primario | istanza/database/nodo primari* | on/from/to/at the master | sul/dal master"),
        ("replica", "the/a/from/on/to replica/replicas only? | read replica/replicas | sulla/dalla/alla/la/sulle/dalle/una replica | read-replica | replica di lettura | standby | follower | in/su/sulla/dalla replica"),
    ]),
    thing("utente di sistema", &["utente", "user", "container", "processo", "servizio", "comando"], &[
        ("root", "come/as/da root | utente root | root user | with sudo | con sudo | as administrator | come amministratore"),
        ("non privilegiato", "non-root | rootless | unprivileged | non privilegiat* | utente dedicato | dedicated user | non-privileged | least privilege | utente senza privilegi"),
    ]),
    thing("tipo di backup", &["backup", "database"], &[("incrementale", "incremental* | differenzial* | differential"), ("completo", "backup/dump/copia completo/completi/completa/full/intero | full backup/backups/dump")]),
    thing("numero di versione", &["versione", "version", "release", "bump", "pacchetto"], &[
        ("major", "major | versione maggiore"),
        ("minor", "minor | versione minore"),
        ("patch", "patch release/version/bump | bump .. patch | rilascio/release/versione patch | come patch | as a patch"),
    ]),
    state("sola lettura", &["campo", "accesso", "permesso", "utente"], &[
        ("sì", "read-only | readonly | read only | sola lettura | non modificabil* | immutabil* | immutable | not editable"),
        ("no", "modificabil* | editable | editabil* | scrivibil* | writable | read-write | read//write | lettura e scrittura | read and write"),
    ]),
    thing("livello di log", &["log", "livello", "level", "logging", "messaggio", "logger"], &[
        ("debug", "livello/level .. debug | debug level/logs/logging | log.debug"),
        ("info", "livello/level .. info | info level/logs | log.info"),
        ("warning", "livello/level .. warn/warning | warn/warning level/logs | log.warn"),
        ("error", "livello/level .. error/errore | error level | log.error"),
        ("trace", "livello/level .. trace | trace level"),
    ]),
    // Chi legge è lo stesso per tutto il testo.
    whole("lettori", &["guida", "guide", "testo", "documentazione", "lettore", "reader", "utente", "team", "spiegazione"], &[
        ("principianti", "mai/never .. usat*/vist*/used/seen/worked/scritto/written | non/not/doesn/don/t/without/senza .. conosc*/sa/sanno/know/knows/knowledge/experience/esperienza/familiar .. | chi parte/inizia da/a? | da zero | new to | no prior/previous .. knowledge/experience | principiant* | beginner/beginners | newcomer/newcomers | junior | non tecnic* | non-technical | neofit* | chi non sa programmare | absolute beginners"),
        ("esperti", "già/already .. conosc*/sa/sanno/know/knows/familiar | dai/dare/diamo/take per/it scontato/for granted? | assum*/suppon* .. knows/know/familiar/knowledge/conosc*/sappia/sappiano | readers/users/they/lettori/reader .. know/knows/conoscono/familiar .. | familiar with | with .. experience | con esperienza | espert* | expert/experts | senior | advanced users/readers/developers | utenti/sviluppatori/lettori avanzati | chi conosce già"),
    ]),
    thing("forma", &["risposta", "testo", "output", "risultato", "riepilogo", "contenuto", "punto", "elenco"], &[
        ("elenco", "elenco/lista puntato/puntata/numerato/numerata | per punti | bullet/bulleted list/points | bullets | numbered list | a punti | as a list | come elenco/lista"),
        ("prosa", "prosa | prose | testo continuo/discorsivo | discorsiv* | in paragrafi | in paragraphs | flowing text | full sentences"),
        ("tabella", "in/as/come/con/with/into una/a/the? tabella/table | tabella markdown | markdown table | tabellare"),
    ]),
];

fn table() -> &'static Table {
    static TABLE: OnceLock<Table> = OnceLock::new();
    TABLE.get_or_init(|| Table::new(AXES))
}

const LANGUAGES: &[(&str, &str)] = &[
    ("italiano", "in/solo/only/sia italiano/italian | lingua/testo/testi/italian text/language? italiana/italiano/italiani | italian only | scritt* in italiano | traduc*/translate .. in/into/to italiano/italian"),
    ("inglese", "in/solo/only/sia inglese/english | lingua/testo/testi/english text/language/labels/names? inglese/inglesi | english only | nomi/commenti/messaggi/etichette/testi inglesi | traduc*/translate .. in/into/to inglese/english"),
    ("francese", "in francese/french"),
    ("tedesco", "in tedesco/german"),
    ("spagnolo", "in spagnolo/spanish"),
    ("portoghese", "in portoghese/portuguese"),
];

const LANGUAGE_NOUNS: &[&str] = &["lingua", "language", "testo", "text", "nome", "traduzione", "parola", "contenuto", "tutto"];

/// Formati di file e di risposta.
const FORMATS: &[(&str, &str)] = &[
    ("JSON", "json | jsonl | ndjson"),
    ("XML", "xml"),
    ("YAML", "yaml | yml"),
    ("TOML", "toml"),
    ("CSV", "csv | tsv"),
    ("Excel", "excel | xlsx | xls | foglio di calcolo | spreadsheet"),
    ("PDF", "pdf"),
    ("Markdown", "markdown | md"),
    ("HTML", "html"),
    ("Word", "docx | documento word | word document"),
    ("testo semplice", "testo semplice | plain text | plaintext | solo testo | testo puro | text only"),
    ("Parquet", "parquet"),
    ("Protobuf", "protobuf | protocol buffers"),
    ("Avro", "avro"),
    ("PNG", "png"),
    ("SVG", "svg"),
    ("JPEG", "jpeg | jpg"),
    ("WebP", "webp"),
];

const FORMAT_NOUNS: &[&str] = &[
    "risposta", "output", "risultato", "file", "formato", "dato", "documento", "contenuto", "testo", "esportazione", "export", "result", "blocco", "payload", "body",
    "corpo", "oggetto", "download",
];

struct Extra {
    languages: Phrases<&'static str>,
    formats: Phrases<&'static str>,
    sorts: Phrases<()>,
}

fn extra() -> &'static Extra {
    static TABLES: OnceLock<Extra> = OnceLock::new();
    TABLES.get_or_init(|| Extra {
        languages: Phrases::new(LANGUAGES.iter().map(|(v, p)| (*p, *v))),
        formats: Phrases::new(FORMATS.iter().map(|(v, p)| (*p, *v))),
        sorts: Phrases::new([("ordina/ordinare/ordinati/ordinate/ordinata/ordinato/ordinali/ordinale/sort/sorted/order/ordered/sorting .. per/by | ordinamento/sorting per/by", ())]),
    })
}

pub(super) fn read(r: &Reading, out: &mut Vec<Fact>) {
    let from = out.len();
    table().read(r, out);
    let mut at = from;
    while at < out.len() {
        if is_attribute(r, &out[at]) || is_option(r, &out[at]) {
            out.remove(at);
        } else {
            at += 1;
        }
    }
    short_answers(r, out);
    for fact in &mut out[from..] {
        // Salvare in UTC e mostrare nell'ora dell'utente sono due cose.
        // «Aspetta l'invio prima di rispondere»: il «prima» fa parte del valore.
        if fact.axis == "sincrono" && ["wait", "aspett", "attend"].iter().any(|w| fact.shown.to_lowercase().starts_with(w)) {
            fact.only = true;
        }
        // «Aggiungi il tema scuro»: si aggiunge a quello che c'è.
        if fact.axis == "tema" && r.clause.verb.as_ref().is_some_and(|v| v.action == Action::Add) && !fact.only {
            fact.axis = "tema aggiunto".into();
        }
        if fact.axis == "fuso orario" && r.has_stem(&["mostr", "show", "display", "visualizz", "render", "convert", "format", "present", "schermo"]) {
            fact.axis = "fuso orario mostrato".into();
        }
    }
    languages(r, out);
    formats(r, out);
    sorts(r, out);
}

fn languages(r: &Reading, out: &mut Vec<Fact>) {
    for (span, language) in extra().languages.find(r.words, |_, _| true) {
        if r.free(&span) {
            let claim = if r.negated(&span) { Claim::Not(language.to_string()) } else { Claim::One(language.to_string()) };
            out.push(Fact { policy: Policy::Thing, nouns: LANGUAGE_NOUNS, ..Fact::new("lingua", claim, r.range(&span), r.quote(&span)) });
        }
    }
}

const GIVES: &[&str] = &["in", "nel", "as", "come", "to", "into", "formato", "format", "solo", "only", "un", "una", "a", "an", "essere", "be", "è", "sia", "is", "via", "usa", "use", "con", "with", "valido", "valid", "sempre", "always"];
const READS: &str = "leggere parsare importare accettare caricare read parse import accept load validate validare analizzare aprire open upload ricevere receive consume";

/// Formati di quello che esce. Quelli letti in ingresso sono un'altra cosa.
fn formats(r: &Reading, out: &mut Vec<Fact>) {
    let verb = r.clause.verb.as_ref();
    let lemma = verb.map_or("", |v| v.lemma.as_str());
    if READS.split_whitespace().any(|v| v == lemma) || verb.is_some_and(|v| v.action == Action::Inspect && !matches!(v.lemma.as_str(), "riassumere" | "elencare" | "spiegare" | "descrivere")) {
        return;
    }
    for (span, format) in extra().formats.find(r.words, |_, _| true) {
        let before = r.text(span.start.wrapping_sub(1));
        let earlier = r.text(span.start.wrapping_sub(2));
        let file = matches!(before, "file" | "documento" | "report") && GIVES.contains(&earlier);
        let direct = verb.is_some_and(|v| v.action == Action::Emit) && matches!(before, "il" | "del" | "the" | "restituire" | "restituisci" | "return" | "output" | "emetti" | "");
        let after = matches!(r.text(span.end), "only" | "output" | "format" | "valido" | "soltanto");
        if !r.free(&span) || !(GIVES.contains(&before) || file || direct || after) || matches!(r.text(span.end), "schema" | "parser" | "file" | "column" | "keys") && !after {
            continue;
        }
        let claim = if r.negated(&span) { Claim::Not(format.to_string()) } else { Claim::One(format.to_string()) };
        out.push(Fact { policy: Policy::Thing, nouns: FORMAT_NOUNS, ..Fact::new("formato", claim, r.range(&span), r.quote(&span)) });
    }
}

/// «Ordina i prodotti per prezzo»: secondo cosa.
fn sorts(r: &Reading, out: &mut Vec<Fact>) {
    for (span, ()) in extra().sorts.find(r.words, |_, _| true) {
        let next = (span.end..(span.end + 3).min(r.words.len())).find(|i| !matches!(r.text(*i), "il" | "la" | "the" | "l" | "their" | "its" | "campo" | "field" | "column"));
        let Some(at) = next.filter(|_| r.free(&span)) else { continue };
        let lemma = lexicon::noun_lemma(r.text(at), r.prop.lang, Gender::Unknown);
        if r.negated(&span) || matches!(lemma.as_str(), "default" | "crescente" | "decrescente" | "ordine") {
            continue;
        }
        let whole: Range<usize> = at..at + 1;
        out.push(Fact {
            policy: Policy::Thing,
            nouns: &["ordine", "ordinamento", "sort", "order", "lista"],
            ..Fact::new("ordina per", Claim::One(canon(&lemma).to_string()), r.range(&whole), r.quote(&whole))
        });
    }
}

/// Parole che dicono come una cosa è o deve essere, prima di un aggettivo.
const BEING: &[&str] = &[
    "essere", "è", "sono", "sia", "siano", "sarà", "saranno", "resta", "restano", "resti", "restare", "rimane", "rimangono", "rimanga", "rimanere", "diventa", "diventare",
    "rendi", "rendere", "rendilo", "rendila", "tieni", "mantieni", "lascia", "come", "be", "is", "are", "stay", "stays", "remain", "remains", "become", "becomes", "make",
    "keep", "leave", "as", "sempre", "always", "non", "not", "va", "vanno", "vengono", "viene", "vengano", "venga", "marca", "mark", "segna", "metti", "imposta", "set",
];

/// «I campi obbligatori», «il bottone rosso»: dice quali, non come devono essere.
fn is_attribute(r: &Reading, fact: &Fact) -> bool {
    if !matches!(fact.axis.as_str(), "attivo" | "visibile" | "compreso" | "obbligatorio" | "sola lettura" | "colore" | "sincrono" | "cifratura" | "in cache") {
        return false;
    }
    let base = r.clause.range.start;
    let Some(at) = r.words.iter().position(|w| base + w.range.start == fact.range.start) else { return false };
    let word = r.text(at);
    let alone = fact.range.end <= base + r.words[at].range.end;
    let adjective = lexicon::italian_adjective(word).is_some()
        || matches!(word, "active" | "enabled" | "disabled" | "visible" | "hidden" | "required" | "mandatory" | "optional" | "public" | "encrypted" | "cached" | "asynchronous" | "synchronous" | "async" | "sync")
        || fact.axis == "colore";
    let own = r.clause.verb.as_ref().is_some_and(|v| v.range.start <= fact.range.start && fact.range.start < v.range.end);
    if !alone || !adjective || own || r.clause.verb.is_none() && at + 1 == r.words.len() {
        return false;
    }
    let near = |list: &[&str]| (at.saturating_sub(3)..at).any(|i| list.contains(&r.text(i)));
    let colored = fact.axis == "colore" && (near(&["in", "di", "to", "of", "with", "con", "a", "sfondo", "colore", "color", "background"]) || r.clause.verb.as_ref().is_some_and(|v| v.action == Action::Use || v.lemma.starts_with("color")));
    !(near(BEING) || colored)
}

/// «Aggiungi un'opzione per includere gli annullati»: lo sceglierà chi usa il programma.
fn is_option(r: &Reading, fact: &Fact) -> bool {
    const SWITCHES: &[&str] = &[
        "interruttore", "toggle", "opzione", "option", "flag", "checkbox", "casella", "bottone", "pulsante", "button", "parametro", "parameter", "impostazione", "setting",
        "filtro", "filter", "switch", "comando", "command", "menu", "possibilità", "ability", "link", "variabile", "endpoint", "metodo", "method", "funzione", "function",
    ];
    if fact.policy != Policy::State {
        return false;
    }
    let base = r.clause.range.start;
    let Some(at) = r.words.iter().position(|w| base + w.range.start == fact.range.start) else { return false };
    let to = (0..at).rfind(|i| matches!(r.text(*i), "per" | "to" | "che" | "that" | "di" | "which"));
    to.is_some_and(|to| to + 3 >= at && (0..to).any(|i| SWITCHES.contains(&r.text(i))))
}

/// «Massimo 5 righe» chiede una risposta breve, come «sii conciso».
fn short_answers(r: &Reading, out: &mut Vec<Fact>) {
    if out.iter().any(|f| f.axis == "lunghezza") {
        return;
    }
    let small = |f: &&Fact| match (&f.claim, f.axis.as_str()) {
        (Claim::Span { max, .. }, "righe" | "punti") => *max <= 12.0,
        (Claim::Span { max, .. }, "parole") => *max <= 120.0,
        (Claim::Span { max, .. }, "frasi") => *max <= 4.0,
        (Claim::Span { max, .. }, "paragrafi") => *max <= 1.0,
        (Claim::Span { max, .. }, "caratteri") => *max <= 500.0,
        _ => false,
    };
    let Some(cap) = super::super::cards::bounds(r.clause).into_iter().find(|f| small(&f)) else { return };
    let nouns = AXES.iter().find(|a| a.name == "lunghezza").map_or(&[][..], |a| a.nouns);
    out.push(Fact { axis: "lunghezza".into(), claim: Claim::One("breve".into()), policy: Policy::Thing, nouns, ..cap });
}
