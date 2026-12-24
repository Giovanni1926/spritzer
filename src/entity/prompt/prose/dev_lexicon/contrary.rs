//! Coppie di modi contrari di fare la stessa cosa: tutto in memoria o a pezzi, in tempo reale o in
//! cache, da solo o a mano. Completa gli stati di [`super::traits`].

use std::sync::OnceLock;

use super::super::cards::{Fact, Policy};
use super::{Axis, Reading, Table};

const fn thing(name: &'static str, nouns: &'static [&'static str], values: &'static [(&'static str, &'static str)]) -> Axis {
    Axis { name, policy: Policy::Thing, nouns, values }
}

const fn state(name: &'static str, nouns: &'static [&'static str], values: &'static [(&'static str, &'static str)]) -> Axis {
    Axis { name, policy: Policy::State, nouns, values }
}

const AXES: &[Axis] = &[
    // ---- Come si comporta il programma ----
    state("salvataggio", &["salvataggio", "modifica", "change", "bottone", "form", "utente", "bozza", "draft"], &[
        ("da solo", "salva*/saved/save/saves/saving .. automatic*/automaticamente/da solo | auto-save/autosave/auto-saved/autosaves/autosalvataggio | salvataggio/saving automatico/automatica | automatically save/saves/saved/persist/persisted | saved as they/you/the .. type/types/edits/edit | salva* mentre/durante"),
        ("a mano", "bottone/pulsante/tasto salva/save/di | save button | a/the/un/il save/salva button/bottone/pulsante | salva*/save/saved/saves/saving .. manualmente/manually/a mano/esplicit*/explicitly | salvataggio manuale/esplicito | until/finché .. salva/save/saves/saved | solo quando/se .. salva/preme/clicca | only when/if .. saves/save/clicks/presses | discard/scarta* .. changes/modifiche"),
    ]),
    state("interazione", &["utente", "user", "script", "comando", "command", "input", "conferma", "terminale"], &[
        ("con domande", "chied*/ask/asks/asking/prompt/prompts/domand* .. conferma/confirmation/utente/user/confirm/input/password/yes | interattiv* | interactive/interactively | wizard | procedura guidata | are you sure | con/with .. prompt/prompts | richied*/require/requires .. conferma/confirmation/intervento/input"),
        ("senza domande", "senza/without/no/nessun/nessuna/zero .. interazione/interazioni/interaction/intervento/prompt/prompts/domande/questions/conferma/conferme/confirmation/input/interactions | non interattiv* | non-interattiv* | non-interactive/noninteractive/non-interactively | not interactive | unattended | non presidiat* | in autonomia di notte | da/from/via/by cron | never/mai/non/not .. prompt/chiedere/ask/chieda"),
    ]),
    state("freschezza", &["dato", "valore", "numero", "saldo", "totale", "prezzo", "minuto", "ora", "giorno", "cache", "secondo", "aggiornamento", "volta"], &[
        ("in tempo reale", "tempo reale | real time | real-time/realtime | live data/values/numbers/updates/prices/dashboard | sempre/always .. aggiornat*/up-to-date/current/live/fresh/fresc*/ultimo/latest | in diretta/live | istantaneamente | al secondo | up to the second/minute | never/mai/non/not .. stale/vecchi/obsolet* | valore/dati/data/value attual*/in cors* | appena cambiano | as soon as they change | websocket/websockets"),
        ("ogni tanto", "cache/cached/caching/cachat*/cachare .. minuti/minutes/ore/ora/hour/hours/giorno/day/hourly/daily/ttl | in cache per/for/di | cach* .. per/for un/una/an/one? | aggiorn*/refresh/refreshed/refreshes/update/updated/ricalcol*/recompute/recomputed/ricaric* .. ogni/every/once .. .. ora/ore/minuti/minutes/hour/hours/giorno/day/notte/night/settimana/week | una volta al/alla giorno/ora/settimana/notte | once a/an/per day/hour/week/night | di notte/overnight/nightly .. calcol*/comput*/aggiorn*/refresh* | snapshot/snapshots .. giornalier*/daily/notturn*/nightly | ttl"),
    ]),
    state("reversibile", &["migrazione", "operazione", "modifica", "utente", "azione"], &[
        ("sì", "reversibil* | reversible | annullabil* | undoable | possa/poter/poterlo/possano/possiamo/deve/poterla .. annullar*/ripristinar*/tornare/recuperar* | can/could/must/should be undone/reverted/restored/recovered/rolled | tornare indietro | roll back | rollback/undo .. script/plan/piano/button/option/support/possibil*/path | con/with/provide/prevedi/includi/include .. rollback/undo/down | down migration | recuperabil*/ripristinabil* | recoverable/restorable | undo | cestino | trash/recycle bin"),
        ("no", "irreversibil* | irreversible/irreversibly | senza/without/no/nessun/nessuna/nessuno .. way/modo/possibilità/ritorno/rollback/undo/recovery/recupero/indietro/ripristino | definitivamente | definitiv* .. dati/data/record/file/cancell*/elimin* | permanently | permanent .. deletion/delete/removal | per sempre | forever | one-way | non/not/never/cannot/t .. reversibil*/reversible/undone/restored/annullabile/recuperabil*"),
    ]),
    state("caricamento", &["dato", "tabella", "riga", "caricamento", "pipeline", "importazione", "sorgente", "job", "run", "sincronizzazione"], &[
        ("incrementale", "incremental* | in/with modalità/mode? append | append-only | append mode | solo/soltanto/only/just .. le/i/the? .. nuovi/nuove/new/changed/modificat*/cambiat*/updated/delta/differenze/differences/novità/diff | delta load/sync | upsert/upserts | merge/upsert into | change data capture | cdc"),
        ("completo", "full reload/refresh/load/rebuild/import/sync/scan | ricarica*/reload*/reimport*/rebuild*/ricostru*/ricre*/recreate*/riscriv*/reprocess*/rielabor*/riprocess*/refresh .. tutto/tutta/tutti/tutte/everything/all/entire/whole/intero/intera/zero/scratch/capo | svuota*/truncate/truncates/wipe/tronca*/empty .. tabella/tabelle/table/tables/destinazione/target/destination/tutto | complet* reload/refresh/ricaricamento | caricamento/ricaricamento/import/refresh completo/totale/integrale | sempre tutto lo storico | from scratch/zero .. each/every/ogni/run | da zero ogni"),
    ]),
    state("lettura dei dati", &["file", "memoria", "dato", "riga", "csv", "json", "contenuto", "ram", "record"], &[
        ("tutto insieme", "tutto/tutta/entirely/fully/whole/entire/all/intero/intera/interamente/completamente/everything .. in/into .. memoria/memory/ram | in/into memoria/memory/ram .. tutto/intero/interamente/all/entire/whole/once/completely/colpo | in/into un/una/one/a single? array/lista/list/buffer/stringa/string/dataframe | read_to_string | readfile/read_csv | leggi*/read/carica*/load .. tutto/intero/whole/entire/all in/at/insieme/once/file .."),
        ("a pezzi", "a/in pezzi/chunk/chunks/blocchi/tranche/porzioni/pieces | piece by piece | in/con/via/as/with/using a/uno/lo/an? stream/streaming/streams | streaming | stream it/the/them/rows/data/file/lines | riga/linea/record/una per riga/linea/record/volta | line/row/record by line/row/record | one line/row/record at | senza/without/non/not/never/don/t .. caricar*/load/loading/leggere/read/reading/tenere/keep/keeping .. .. memoria/memory/ram | mai/never .. .. tutto/intero/whole/entire/all .. memoria/memory/ram | iterator/iteratore/generator/generatore | constant/costante memory/memoria | memoria/memory costante/constant"),
    ]),
    state("errori", &["errore", "riga", "record", "file", "input", "importazione", "caso", "eccezione", "valore", "sbagliare", "sbagliato", "fallire", "fail", "errato", "invalido", "invalid", "valido", "valid", "corrotto", "bad", "rompere", "malformed", "job", "test"], &[
        ("ferma tutto", "scarta*/rifiut*/respingi*/reject/refuse/discard/drop .. tutto/tutta/intero/intera/whole/entire/all | ferma*/interromp*/blocca*/arresta*/termina* .. subito/tutto/immediatamente/import/importazione/processo/esecuzione/elaborazione/job/script/tutta | annulla* .. tutto/tutta/import/importazione/operazione/transazione/intero/intera | stop/abort/halt/cancel .. everything/immediately/entire/whole/import/process/run/job/processing/execution/pipeline/script/batch | abort | fail fast/fast/immediately/loudly/whole/entire | fail-fast | crash* .. subito/immediately/loudly | roll/rollback/rolled back? everything/all/whole/entire/tutto | exit/esci/uscire .. subito/immediately/non-zero | tutto o niente | all or nothing | all-or-nothing | atomic*"),
        ("va avanti", "passa*/go/move/vai .. successiv*/next/prossim* | riga/righe/row/rows/record/records/line/lines/file/files/errori/errors/quelle/quelli/ones .. .. saltat*/ignorat*/scartat*/skipped/ignored/skip/discarded | import/importazione/importer/job/processo/process/elaborazione/pipeline/script/batch/rest/resto .. prosegu*/continu*/avanti/keep/carry/going | salta*/skip/skips/skipped/skipping/ignora*/ignore/ignored/scarta*/tralascia* .. riga/righe/row/rows/record/records/line/lines/errori/errors/error/errore/non/invalid/bad/broken/malformat*/malformed/sbagliat*/errat*/failed/failing/fallit*/corrott*/corrupt* | prosegu*/continua*/procede*/procedi*/continue/continues/carry/keep/proseguir* .. import*/resto/rest/altre/altri/others/other/going/next/prossim*/comunque/anyway/on/avanti/elaborazione/processing/lo/stesso/with/con/anche/even/dopo/after/success* | va/vai/vada/andare avanti | best effort | best-effort | non/not/never/don/t/senza/without .. ferma*/bloccar*/stop/abort/fail/fermarsi/interromper*/interruption/stopping | importa*/import/salva*/save/process/elabora* .. giust*/comunque/anyway/regardless/valid*/buone/corrette/good/correct/resto/rest | log .. and continue/keep/move/carry | swallow/silenzia* | inghiott*"),
    ]),
    state("avvio", &["avvio", "startup", "modulo", "risorsa", "immagine", "caricamento", "dato"], &[
        ("quando serve", "lazy | lazily | lazy-load* | lazyload | on demand | on-demand | su richiesta | solo/only quando/when/se/if .. serve/servono/needed/necessar*/richiest*/visibil*/visible/requested/viewport/apre/opens | al primo uso | on first use/access"),
        ("subito", "eager | eagerly | upfront/up-front | preload* | precaric* | pre-load* | tutto/tutti/tutte/everything/all .. avvio/startup/launch/boot/start/apertura | at/on startup/launch/boot .. all/everything/every"),
    ]),
    state("sessione", &["server", "servizio", "api", "stato", "sessione", "utente"], &[
        ("senza stato", "stateless | senza stato/sessione/sessioni/stato | no server-side state/session/sessions | without .. session/sessions/state"),
        ("con stato", "stateful | tieni/mantieni/mantenere/conserva*/salva*/keep/store/track/hold .. stato/sessione/sessioni/state/session/sessions .. .. server/memoria/memory/ram | server-side session/sessions | sessione/sessioni sul/lato server | in-memory session/sessions/state | sticky session/sessions"),
    ]),
    state("in rete", &["rete", "connessione", "internet", "app"], &[
        ("senza rete", "offline | senza/without/no/nessuna .. rete/connessione/internet/network/connection/connectivity | airplane mode | in modalità aereo | air-gapped | airgapped | in locale senza"),
        ("con la rete", "online only | solo online | richied*/require/requires/needs/serve/need .. connessione/internet/connection/rete/network/online | da/dal/from/via/with/using a/un/una/il/the? cdn | cdn | google fonts | da/from internet | interrog*/chiam*/call/query/hit/fetch*/scaric*/download* .. api/server/remote/remoto/internet/web .. ogni/each/every/volta/time/schermata/screen"),
    ]),
    state("esecuzione", &["script", "comando", "modifica", "cancellazione"], &[
        ("di prova", "dry run | dry-run | simul*/simulate/simulation .. | senza/without/non/not/don/t .. applicar*/apply/applying/eseguir*/executing/execute/effettuar* | solo/only/just .. anteprima/preview/stampa*/print/simulazione .. comandi/commands/modifiche/changes/farebbe/would | what-if"),
        ("davvero", "applica*/apply/applies/esegu*/run/execute .. davvero/realmente/for/subito/directly/direttamente/immediately/produzione/production | per davvero | for real | apply the/them/it/all/directly"),
    ]),
    state("scrittura del file", &["file", "output", "risultato", "report", "log"], &[
        ("da capo", "sovrascriv*/overwrit*/rimpiazz*/replace .. file/output/report/contenuto/esistente/existing/previous/precedente/vecchio/old/content/contents/it/lo | da/from capo/scratch ogni/each/every"),
        ("in coda", "in/into append | append/appends/appending/appended | accoda*/aggiung*/scriv* .. in fondo/coda/calce | add .. to the end/bottom | non/not/never/mai/senza/without/don/t .. sovrascriver*/sovrascrivere/overwrite/overwriting/overwritten | conserva*/mantieni/keep/tieni .. versioni/versions/precedenti/previous/vecchi/old .. file/versioni/versions/report/reports?"),
    ]),
    thing("doppioni", &["valore", "utente", "riga", "elemento", "volta", "record"], &[
        ("vietati", "senza/without/no/niente/nessun/nessuna/zero .. doppion*/duplicat*/duplicates/duplicate/ripetizioni/repeats | univoc*/univocament* | must/deve/devono/should/be/essere/è/is/are unique/unic*/distinct/distint* | unique constraint/index/value/values | vincolo unique/univoco/unicità | deduplic* | dedupe/dedup | rimuov*/remove/scarta*/togli*/elimina* .. duplicat*/doppion*/duplicates/duplicate | non/not/never/cannot/t .. ripeter*/ripetersi/duplicat*/duplicated/repeated/repeat/twice/due"),
        ("ammessi", "consent*/ammett*/permett*/accett*/allow/allows/permit/permits/accept/keep/tieni/mantieni/conserva* .. duplicat*/doppion*/duplicates/duplicate/repeats/ripetizioni | duplicat*/doppion*/duplicates/duplicate .. ammess*/consentit*/permess*/allowed/ok/fine/accettat*/kept | può/possono/may/can .. ripetersi/comparire/apparire/appear/repeat/repeated/twice/esistere/exist/share/condividere .. volte/volta/twice/once/times/stesso/stessa/same"),
    ]),
    thing("confronto del testo", &["ricerca", "nome", "testo", "confronto", "email", "query"], &[
        ("esatto", "case-sensitive | case sensitive | exact/esatta/esatto match/matches/matching/corrispondenza/confronto | corrispondenza/corrispondenze/match/confronto/ricerca/parola/parole esatt* | distingu*/considera*/rispetta* .. maiuscole"),
        ("tollerante", "case-insensitive | case insensitive | senza distinguere/distinzione .. maiuscole | ignor*/ignoring/ignore/indipendent*/regardless .. maiuscole/case/accenti/accents | fuzzy | approssimat*/approximate | toller*/tolerant/tolerate .. refusi/errori/typo/typos | partial/parziale/parziali match/matches/corrispondenz* | corrispondenz*/ricerca/match parzial* | anche .. refusi/typo/parte"),
    ]),
    thing("arrotondamento", &["importo", "prezzo", "totale", "decimale", "numero", "valore", "cifra"], &[
        ("eccesso", "arrotond*/round/rounded/rounding .. eccesso/up/alto/superiore/ceil/ceiling | ceil"),
        ("difetto", "arrotond*/round/rounded/rounding .. difetto/down/basso/inferiore/floor | tronca*/truncate* .. decimali/decimals/cifre/digits | floor"),
        ("nessuno", "senza/without/no/non/never/mai/not/t .. arrotond*/round/rounding/rounded/arrotondamenti | precisione piena/completa | full precision | esatt*/exact .. al/to centesimo/cent"),
    ]),
    thing("iva", &["prezzo", "importo", "totale", "listino"], &[
        ("compresa", "iva/vat/tasse/tax/taxes inclus*/compres*/included/inclusive | con/with/including/inclusive .. iva/vat/tax/taxes | gross/lordo/lordi/lorda"),
        ("esclusa", "iva/vat/tasse/tax/taxes esclus*/excluded/exclusive | senza/without/excluding/excl/before/al netto .. iva/vat/tax/taxes | net/netto/netti/netta price/prices/amount/amounts/prezzo/prezzi/importo/importi | più/plus/+ iva/vat"),
    ]),
    thing("consenso", &["utente", "casella", "newsletter", "cookie", "email", "consenso"], &[
        ("da dare", "opt-in | opt in | solo/only .. consenso/consent | after/dopo/previo/previa .. consenso/consent/accettazione | deselezionat*/unchecked .. | non/not/un .. preselezionat*/pre-selezionat*/pre-checked/prechecked/spuntat*/checked"),
        ("già dato", "opt-out | opt out | preselezionat* | pre-selezionat* | già selezionat*/spuntat*/attiv* | prechecked/pre-checked/preselected/pre-selected | checked by default | selezionat*/spuntat*/iscritt*/enrolled/subscribed .. default/predefinit*/automaticamente/automatically"),
    ]),
    state("quando parte", &["notifica", "email", "avviso", "messaggio", "utente", "volta", "giorno"], &[
        ("subito", "subito | immediatamente | immediately | right away | istantane* | instantly | al volo | nello stesso momento | in tempo reale | in real time | real-time | appena/as .. possibile/succede/arriva/avviene/happens/arrives/possible/soon"),
        ("dopo", "in un unico/solo/single? riepilogo/digest/momento | digest/digests | riepilogo/raccolta/summary giornalier*/settimanal*/serale | daily/weekly/nightly digest/summary/batch/recap | raggruppa*/accorpa*/group/batch/bundle .. notifiche/email/avvisi/messaggi/notifications/emails/alerts/messages | una volta al giorno/alla settimana | once a day/week | a fine giornata | at the end of the day | il giorno dopo | the next day"),
    ]),
    state("quando controlla", &["campo", "form", "utente", "ricerca", "validazione", "errore", "risultato", "valore"], &[
        ("mentre si scrive", "mentre/as/while .. scriv*/digit*/typ*/typing/types/compil*/fills/inserisc* | live/inline/instant validation/search | on change/input/keystroke/blur | ad/a ogni tasto/carattere/battuta | at/on every/each keystroke/key/character | validazione in/inline tempo?"),
        ("alla fine", "on/upon/after/before/at submit/submission | all invio | al submit/salvataggio/click | when/quando/once .. submits/submit/preme/presses/press/clicca/clicks/hits/invia .. | only/solo/soltanto .. submit/enter/invio/click/clicca/preme/presses | premendo/pressing/hitting .."),
    ]),
    state("quanto severo", &["problema", "commento", "review", "revisione", "codice", "errore", "issue", "nota"], &[
        ("solo il grave", "solo/soltanto/only/just .. gravi/grave/critic*/serious/severe/important*/major/blocking/bloccant*/blocker*/real/veri/sostanzial* | ignora*/skip/ignore/salta*/no/niente .. nit/nits/nitpick*/dettagl*/minor*/stile/style/refus*/typo/typos/minuzie/cosmetic*"),
        ("tutto", "ogni/every/tutti/tutte/all/any/anche/even/also .. riga/line/dettagli*/detail*/minor*/nit/nits/refus*/typo/typos/stile/style/piccol*/small/warning/warnings/cosmetic* | segnala/report/flag/list/commenta/comment/elenca .. tutto/everything/ogni/every/all/tutti"),
    ]),
    state("qualità", &["immagine", "foto", "video", "file", "qualità", "quality"], &[
        ("piena", "massim*/original*/piena/alta/full/best/highest/maximum/top .. qualità/quality/risoluzione/resolution | senza/without/no/nessuna/zero .. perdita/perdite/loss/losing/perdere .. qualità/quality? | lossless | qualità originale/massima/piena"),
        ("ridotta", "comprim*/compress*/ridu*/reduce/lower/abbass*/downscale/downsample .. .. foto/immagin*/image/images/photo/photos/video/qualità/quality/risoluzione/resolution/jpeg/jpg/al/to | lossy | qualità/quality .. bassa/ridotta/low/lower/reduced/medium/media"),
    ]),
    state("si sommano", &["sconto", "regola", "promozione", "codice", "ordine", "cliente"], &[
        ("sì", "cumulabil*/combinabil*/stackable/combinable | can/may/si/possono/può .. combined/combine/stack/stacked/sommar*/sommano/cumular*/cumulano/combinar*/combinano/add"),
        ("no", "solo/only/soltanto/just .. migliore/best/highest/più/one/uno/larger/largest/primo/first | non/not/never/cannot/t .. cumul*/combin*/stack/sommare/sommano/combined"),
    ]),
    state("salva sul dispositivo", &["dato", "dispositivo", "utente", "app", "preferenza", "device", "storage"], &[
        ("no", "niente/no/nessun/nessuna/non/not/never/without/senza/don/t .. .. salv*/stor*/sav*/persist*/memorizz*/tenere/keep/scriv*/writ*/lasci* .. .. dispositivo/device/telefono/phone/disco/disk/locale/locally/browser/client | niente/no/nothing/nulla .. sul/on/in .. dispositivo/device/telefono/phone/disco/disk/browser | solo in memoria | in memory only"),
        ("sì", "salva*/store/save/persist/memorizz*/scriv*/write/keep/tieni/conserva*/cache/put/metti .. .. sharedpreferences/shared-preferences/userdefaults/localstorage/sessionstorage/indexeddb/keychain/datastore/asyncstorage/sqlite/room/cookie/cookies/dispositivo/device/disco/disk/locally/localmente/preferences"),
    ]),
    state("attesa fissa", &["test", "sleep", "secondo", "second", "attesa"], &[
        ("sì", "wait/wait/aspetta*/sleep/attend* .. second/seconds/secondo/secondi/ms/millisecondi | fixed/hard-coded delay/wait/sleep"),
        ("no", "no/senza/without/niente/nessun/nessuna sleep/sleeps | non/not/don/never/t .. sleep/sleeps/attese"),
    ]),
    // ---- Come è scritto il codice ----
    state("stile del codice", &["codice", "stile", "funzione", "classe", "componente", "modulo", "logica"], &[
        ("funzioni", "funzionale/functional .. stile/style/programming/paradigm/approccio/approach/composition/puro/pure | stile/programmazione/approccio/paradigma funzional* | functional code | funzioni pure | pure functions | senza/without/no/niente/avoid/evita*/zero .. classi/classes/classe/class | solo/only/plain/just/use/usa .. funzioni/functions"),
        ("classi", "orientat* agli/a oggetti | object-oriented | object oriented | oop | gerarchi* .. class* | usa*/use/con/with/using/crea*/create/introduc*/add/aggiung* .. una/a/the/new/nuova? class*/singleton/factory | class-based"),
    ]),
    state("riuso", &["codice", "classe", "comportamento", "logica", "tipo"], &[
        ("composizione", "composizione | composition | compos* over | per/by/via composizione/composition"),
        ("ereditarietà", "ereditarietà | inheritance | eredit*/inherit/inherits/inheriting/derive/derivi/derivano/deriva .. da/from/dalla/the/it | estend*/extend/extends/extending .. classe/class/it/la/base/lo | sottoclass* | subclass* | classe/classi/class/classes base/padre/astratt*/madre | base/abstract/parent class/classes | superclass*"),
    ]),
    state("valori fissi", &["valore", "url", "parametro", "soglia", "percorso", "configurazione", "costante"], &[
        ("nel codice", "hardcod* | hard-cod* | hard code/coded/coding | cablat*/cabla | scriv*/metti*/write/put/tieni/keep .. direttamente/directly/fiss*/costant*/constant/constants/inline .. nel/in/come/as/the codice/code/costant*/constant/source/sorgente"),
        ("configurabili", "configurabil* | configurable | parametrizz* | parameterized/parametrized/parameterize | da/dal/dalla/from/via/through/in/nel/into/read/leggi*/as/come .. variabili/variabile/environment/env/configuration/configurazione/config/config.*/settings/impostazioni .. ambiente/variable/variables/var/vars/file?"),
    ]),
    state("tipi", &["tipo", "type", "codice", "typescript", "funzione", "parametro"], &[
        ("stretti", "tipizz*/typed/typing/type/tipi .. forte/fortemente/stretta/strict/strong/strongly/esplicit*/explicit/everywhere/everything/completa/ovunque | strongly/strictly/fully typed | strict mode/typescript/types | type hints/annotations/annotazioni | annota* .. tipi/types | tipi espliciti"),
        ("larghi", "usa/use/con/with/metti/put/as/come/cast .. ts-ignore/@ts-ignore/any-type | as any | ts-ignore/@ts-ignore/@ts-nocheck/ts-nocheck | senza/without/no/skip/niente/non .. tipi/types/typing/tipizzazione/annotazioni/annotations/hints | cast/type/tipo/tipi any | non tipizz* | untyped"),
    ]),
    thing("priorità", &["codice", "priorità", "priority", "soluzione"], &[
        ("velocità", "priorit*/prioriti*/privilegi*/prefer*/favor/favour/punta*/conta*/matters/importante/important/optimize/ottimizza* .. performance/prestazioni/velocità/speed/throughput/latency/latenza | performance/prestazioni/velocità/speed .. prima/first/priorit*/soprattutto/over/before/above/anche/even/importante"),
        ("leggibilità", "priorit*/prioriti*/privilegi*/prefer*/favor/favour/punta*/conta*/matters/importante/important/optimize/ottimizza* .. leggibilità/semplicità/chiarezza/readability/simplicity/clarity/leggibile/manutenibilità/maintainability | leggibilità/semplicità/chiarezza/readability/simplicity/clarity/maintainability .. prima/first/priorit*/soprattutto/over/before/above/importante"),
    ]),
    thing("portata", &["modifica", "change", "codice", "refactoring", "file", "diff"], &[
        ("minima", "modifiche/modifica/changes/change/diff/patch/intervento/refactoring minim*/minimal/piccol*/small/smallest/ridott*/chirurgic*/contenut*/mirat* | minim*/minimal/smallest/small/surgical/tiny/piccol*/targeted/focused/least .. changes/change/diff/diffs/edit/edits/modifiche/modifica/patch/fix | meno possibile | as little as possible | minimo indispensabile | bare minimum | solo/only/just .. indispensabil*/necessar*/necessary/strettamente | non/not/don/t/senza/without .. refactor*/ristrutturare/riscrivere/rewrite/rewriting"),
        ("ampia", "riscriv*/rewrite/rifai/rifare/redo/rebuild/riprogett*/redesign/ristruttur*/restructure/overhaul/ripensa*/rethink/refactor/refactora*/rifattorizz* .. tutto/tutta/tutti/intero/intera/da/zero/completamente/interamente/entire/whole/entirely/completely/from/scratch/everything/all/heavily/architettura/architecture/profond* | approfitta*/take .. riscriver*/refactor*/opportunity/occasione/ripulire/clean | big/grande/large/complete/completo refactor/refactoring/rewrite | riscrittura completa/totale"),
    ]),
    // ---- Come risponde l'assistente ----
    state("cosa scrivere", &["risposta", "codice", "output", "spiegazione", "commento", "testo", "answer", "response", "fine"], &[
        ("solo il codice", "solo/soltanto/only/just/nient .. il/the? codice/code/comando/command/query/diff/patch/json/risultato/result .. | codice/code/diff/json/comando/command/query only/soltanto/e/and basta/nothing/nient? | nient altro | nothing else | senza/without/no/niente/nessuna/nessun/zero/skip/non/not/don/t .. spiegazion*/explanation/explanations/explain/explaining/commenti/prose/preambol*/preamble/introduzion*/introduction/chiacchiere/spiegare/spiegarmi/spiegami/explanatory/commentary/chatter/premesse"),
        ("con spiegazioni", "spiega*/explain/motiva*/justify/descriv*/describe/illustra*/argomenta*/walk .. perché/why/scelt*/choice/choices/passaggi/passaggio/passo/passi/step/steps/ragionament*/reasoning/decision*/come/how/each/ogni/every/your/tue/me/funziona/works/riga/line/cosa/what | con/with/include/includi/aggiungi/add/accompagna* .. spiegazion*/explanation/explanations/motivazion*/rationale/ragionamento/reasoning/commento | step by step | passo passo | passo per passo"),
    ]),
    state("registro", &["linguaggio", "language", "frase", "sentence", "testo", "parola", "word", "lettore", "termine", "periodo"], &[
        ("semplice", "semplice/semplici/plain/simple/easy/basic/everyday/comune/comuni .. linguaggio/parole/frasi/language/words/sentences/english/terms/termini/italiano/lingua | linguaggio/parole/frasi/italiano/lingua/termini/inglese semplic*/comun*/quotidian*/piano/chiar* | frasi brevi/corte .. | short sentences/words | senza/without/no/niente/nessun/avoid/evita*/zero/non/not/never .. gergo/tecnicism*/jargon/termini/technical/acronimi/acronyms/buzzword/buzzwords/paroloni/latinorum .. tecnici? | comprensibil*/understandable/accessibil* .. tutti/chiunque/anyone/everyone/bambin*/child/nonna"),
        ("tecnico", "linguaggio/registro/termini/terminologia/lessico/tono/gergo/stile .. tecnic*/giuridic*/legale/legali/accademic*/scientific*/specialistic*/formale giuridico | technical/legal/academic/scientific/specialized/domain language/terms/terminology/jargon/register/vocabulary/style/prose | giuridic* | legalese | periodi/frasi/sentences .. articolat*/compless*/lungh*/long/complex/elaborate | use/usa/con/with/include .. jargon/gergo/acronimi/acronyms/tecnicismi"),
    ]),
    state("dettaglio dell'errore", &["errore", "messaggio", "utente", "error", "login", "problema"], &[
        ("preciso", "exactly/esattamente/precisely/precisamente/chiaramente/clearly .. what/cosa/quale/why/perché/which/che/wrong/sbagliato | messaggio/messaggi/errore/errori .. specific*/dettagliat*/precis*/esplicit*/chiar* | specific/detailed/precise/clear/explicit/helpful .. message/messages/error/errors | tell/show/dì/spiega*/explain/say/mostra*/indica* .. what/why/which/cosa/perché/quale .. went/wrong/failed/andato/storto/sbagliato/fallito/campo/field | stack trace/traces .. | stacktrace"),
        ("generico", "generic*/vague/vago .. message/messages/messaggio/messaggi/error/errors/errore/errori/risposta/response | messaggio/messaggi/errore/errori/message/risposta generic*/neutr*/uguale/identic*/vag* | same/stesso/unico/identical/single .. message/messaggio/error/errore/risposta/response | senza/without/non/not/never/don/t/mai/no/avoid .. dettagli/details/reveal/rivelar*/revealing/rivelare/leak/esporre/expose/specificare/specify/saying/dire/dirlo/motivo/reason | something went wrong | qualcosa è andato storto"),
    ]),
    // ---- Dove e per chi ----
    thing("larghezza", &["pagina", "layout", "contenuto", "sito", "colonna", "schermo"], &[
        ("fluida", "responsive | fluid/fluida/fluido | si/deve/devono .. adatt* | adapt/adapts .. screen/width/any | larghezza/width .. 100%/piena/variabile/full | full-width | full width | a tutta larghezza"),
        ("fissa", "larghezza/width .. fiss*/fixed/costante/constant | fixed-width | fixed width/layout | layout fisso | larg*/wide .. fiss*/fixed"),
    ]),
    thing("prima chi", &["design", "layout", "approccio", "stile", "css"], &[
        ("telefono", "mobile-first | mobile first | prima/first .. mobile/telefono/phone/smartphone | phone first"),
        ("computer", "desktop-first | desktop first | prima/first .. desktop"),
    ]),
    thing("dove gira", &["servizio", "server", "infrastruttura", "dato", "applicazione", "soluzione"], &[
        ("in casa", "on-premise/on-premises/on-prem/onprem | on premise/prem/premises | self-hosted | self hosted | nostri/our .. server/servers/datacenter/macchine/machines/hardware | in casa | in-house | senza/without/no/niente/nessun/nessuna/non/not/never .. cloud | dentro la nostra rete | nella rete aziendale | within our network"),
        ("nel cloud", "in/nel/sul/on/to/into/the/su/usa*/use .. cloud | aws/azure/gcp/lambda/heroku/vercel/netlify/firebase/supabase | managed service/services/database | servizio/servizi gestit*/managed | saas"),
    ]),
    state("costo", &["strumento", "servizio", "libreria", "licenza", "soluzione", "tool"], &[
        ("gratis", "gratis | gratuit* | free of charge/cost | free tool/tools/tier/plan/only/service/services/software | open source | open-source | a costo zero | zero cost | senza/without/no/nessun/nessuna .. costi/costo/cost/costs/licenze/licenza/licenses/abbonament*/subscription/pagamento/paid"),
        ("a pagamento", "a pagamento | paid plan/tool/version/service/tier/license/api | commercial* .. licen*/version/tool/product* | licenza/piano/versione commerciale/enterprise/pro/premium/a | premium/enterprise plan/version/license/tier | con licenza | acquist*/compra*/buy/purchase .. licen*/abbonamento/plan/subscription"),
    ]),
    thing("dati di prova", &["test", "database", "dato", "integrazione"], &[
        ("veri", "database/db/api/servizio/service/dati/data/postgres/server ver*/reale/reali/real | real/actual/vero/veri/reale/production/true .. database/db/api/service/services/data/dati/postgres/backend/server/instance/calls | testcontainers | contro/against .. ver*/reale/real | copia/dump/copy .. produzione/production"),
        ("finti", "in-memory/finto/finta/finti/fake/fakes/mock/mocked/stub/stubbed/simulat*/fittizi*/dummy/synthetic/sintetic* .. database/db/api/servizio/service/services/dati/data/server/repository | database/db/api/servizio/dati/server/repository .. in memoria/memory | database/db/api/servizio/dati/server/repository finto/finti/finta/fittizi*/fake/mock/simulat*/sintetic*/inventat* | h2 | sqlite .. memoria/memory/:memory: | mocka*/mock/stub/fake .. .. database/db/repository/api/service/servizio/rete/network/http"),
    ]),
    thing("indipendenza", &["test", "caso", "ordine", "case"], &[
        ("ognuno per sé", "indipendent* .. da/dagli/dall/tra/fra/from/dal | independent of/from/tests/test | indipendent* | isolat* .. da/dagli/tra/from/test/tests | isolated | in isolation | in isolamento | self-contained | in any/random/qualsiasi/qualunque/arbitrary order/ordine | dati/data propri/own | proprio/own .. dati/data/setup/fixture/fixtures | non/not/senza/without/never .. condivi*/share/sharing/shared/dipend*/depend/depending"),
        ("a catena", "riusa*/riutilizza*/reuse/reuses/reusing/usa/uses/use/sfrutta .. .. creat*/created/left/lasciat*/prodott*/dal/from/by .. primo/first/previous/precedent*/altro/other/earlier/test | dipende/dipendono/depends/depend/relies/rely .. da/dal/dai/on/upon/dall .. primo/first/previous/precedent*/altro/other/earlier/test/order/ordine | condivid*/share/shares/sharing/shared .. .. stato/state/dati/data/database/fixture/setup/istanza/instance | stesso/same/shared/condiviso .. database/stato/state/fixture .. tutti/all/every/across/between/tra/fra"),
    ]),
    thing("versioni del messaggio", &["commit", "pr", "modifica", "lavoro"], &[
        ("uno solo", "un/one/single/unico/1/a solo/single/unico commit/commits | one/single/unico commit | squash* .. | tutto/everything/all .. in/into un/one/a/single solo/unico/single? commit/pr"),
        ("tanti", "commit piccol*/separat*/atomic*/frequent*/distint*/multipl*/granular* | small/separate/atomic/frequent/multiple/distinct/several/incremental/granular commits/commit/prs | un commit per/ad/a ogni/ciascun*/file/modifica/passo/step/funzion* | one/a commit per/for/each | commit after each/every | commit .. dopo/ad ogni | più/diversi/vari/several/multiple/many commit/commits"),
    ]),
    thing("prima dei messaggi", &["pr", "modifica", "lavoro", "pull", "request"], &[
        ("una sola", "un/una/one/single/unica/a sola/single/unica pr/mr/pull | one/single/unica pr/mr/pull | tutto/everything/all .. in/into una/one/a/single sola/unica/single? pr/mr/pull"),
        ("più di una", "pr/prs/mr piccol*/separat*/distint*/multipl*/diverse | small/separate/multiple/distinct/several/different prs/pr/mrs/pull | più/diverse/varie pr/mr/pull | una pr/mr/pull per/a ogni?/ciascun* | one/a pr/mr/pull request? per/for each/every? | divid*/split/spezza*/separa* .. in/into .. pr/prs/mr/pull"),
    ]),
    state("a chi si vede", &["changelog", "nota", "modifica", "cambiamento", "rilascio", "feature", "lista", "change"], &[
        ("agli utenti", "user-facing | user facing | customer-facing | customer facing | visibil*/visible .. utent*/user/users/clienti/customer/customers | che .. utent*/clienti vedono/vede/notano/nota | users/customers .. notice/see/care | rivolt* agli/ai utenti/clienti"),
        ("interno", "intern*/internal/tecnic*/technical/under .. refactoring/refactor/refactors/cambiament*/modific*/change/changes/dettagli/details/hood/work/pulizia/cleanup/lavori | refactoring intern* | dietro le quinte | behind the scenes | under the hood | implementation details | dettagli implementativi"),
    ]),
    thing("primo giorno", &["settimana", "week", "calendario", "colonna", "giorno"], &[
        ("lunedì", "settimana/week/weeks/settimane .. iniz*/start/starts/begin/begins/cominci*/part*/starting .. lunedì/monday | lunedì/monday .. prim*/first | prim*/first .. .. lunedì/monday"),
        ("domenica", "settimana/week/weeks/settimane .. iniz*/start/starts/begin/begins/cominci*/part*/starting .. domenica/sunday | domenica/sunday .. prim*/first | prim*/first .. .. domenica/sunday"),
        ("sabato", "settimana/week/weeks .. iniz*/start/starts/begin/begins/cominci*/part*/starting .. sabato/saturday"),
    ]),
    thing("minificato", &["file", "output", "json", "bundle", "codice"], &[
        ("compatto", "minific* | minif* | compact/compatto/compatta json/output/format/formato | su una sola/singola? riga | on/in a? single/one line | senza spazi | without whitespace"),
        ("leggibile", "non minific* | unminified | not minified | pretty-print* | pretty print/printed/json | indentat* | indented | leggibil* .. da/by/from/per/for .. uman*/human/humans/persona/occhio | human-readable | human readable"),
    ]),
    thing("rumore", &["comando", "script", "output", "build", "log"], &[
        ("silenzioso", "silenzios* | silent/silently | quiet/quietly | nessun output | no output | senza stampare .. | without printing .. | print nothing | non stampare niente/nulla | non deve stampare/scrivere .. niente/nulla?"),
        ("loquace", "verbose | verboso/verbosa | stampa*/print/prints/log/show/mostra* .. avanzamento/progress/progressi/passaggio/step/steps/file .. ogni/each/every/processed? | barra di avanzamento | progress bar"),
    ]),
];

pub(super) fn read(r: &Reading, out: &mut Vec<Fact>) {
    static TABLE: OnceLock<Table> = OnceLock::new();
    TABLE.get_or_init(|| Table::new(AXES)).read(r, out);
}
