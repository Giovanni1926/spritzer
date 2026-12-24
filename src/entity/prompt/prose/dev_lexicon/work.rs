//! Come si lavora: git e consegna, test, analisi o modifiche, permessi, dipendenze, compatibilità,
//! struttura del codice.

use std::ops::Range;
use std::sync::OnceLock;

use super::super::cards::{canon, Claim, Fact, Policy};
use super::super::{Action, Force};
use super::pattern::Phrases;
use super::Reading;
use crate::entity::i18n::fill;

/// Cosa si può chiedere o vietare: un sì e un no.
struct Act {
    axis: &'static str,
    /// Verbi che da soli chiedono la cosa: valgono anche con un nome d'azione («fai il merge»).
    verbs: &'static str,
    /// Come citarlo in una nota, dopo «Prima chiedi» o «qui».
    yes: &'static str,
    no: &'static str,
    /// Formule che chiedono la cosa; negate, la vietano.
    asks: &'static str,
    /// Formule che la vietano già da sole.
    bans: &'static str,
    /// Parole che cambiano il senso: con una di queste non è la stessa cosa.
    not_with: &'static [&'static str],
    nouns: &'static [&'static str],
}

const YES: &str = "sì";
const NO: &str = "no";

const ACTS: &[Act] = &[
    Act {
        axis: "git:commit",
        verbs: "committare commit",
        yes: "di fare commit",
        no: "di non fare commit",
        asks: "fai/fare/fa/crea/creare/esegui/effettua un/il/i/dei/uno/più? commit | make/create a/the/one/some? commit/commits | commit your/the/all/everything/my/it changes?/work?",
        bans: "commit/commits li/lo/le faccio/gestisco io | commit/commits ci penso io | leave .. uncommitted | lascia .. non committat* | i/i'll will/ll? commit .. myself | senza committare | without committing | lascia .. working tree | leave .. working tree",
        not_with: &["message", "messages", "messaggio", "messaggi", "ultimo", "last", "hook", "hooks", "hash", "sha", "conventional"],
        nouns: &["commit", "git", "modifica", "change", "repository", "progetto", "working", "tree"],
    },
    Act {
        axis: "git:push",
        verbs: "pushare push",
        yes: "di fare push",
        no: "di non fare push",
        asks: "fai/fare/esegui il/un? push | do a push | push the/your/it/to/all/everything branch?/changes?/commit*",
        bans: "push lo/li faccio io | push ci penso io | i ll/will push .. myself | senza pushare | senza push | without pushing | solo in locale | keep .. local | tieni .. in locale",
        not_with: &["notification", "notifications", "notifica", "notifiche", "messaggio", "force", "forzato"],
        nouns: &["push", "git", "commit", "modifica", "change", "remote", "remoto", "origin", "github", "gitlab"],
    },
    Act {
        axis: "git:force",
        verbs: "force-push force-pushare",
        yes: "un force push",
        no: "nessun force push",
        asks: "force push* | force-push* | push* --force | push* -f | push* .. force | push forzat* | push* .. forzat* | riscriv* .. storia/history | rewrit*/rewrite .. history | forza* .. push",
        bans: "",
        not_with: &[],
        nouns: &["push", "git", "branch", "commit", "storia", "history", "force"],
    },
    Act {
        axis: "git:merge",
        verbs: "mergiare merge",
        yes: "di fare il merge",
        no: "di non fare il merge",
        asks: "fai/fare/esegui/completa il/un? merge | merge* .. pr/prs/branch/mr/pull | fond* .. branch | auto-merge | automerge | merge automatic* | auto merge | merge* it",
        bans: "merge lo faccio/fa/farà/faremo/decido/gestisco .. | merge ci penso io | i ll/will merge | leave .. merge to me | leave .. pr/mr open | lascia .. pr/mr aperta | lascia* .. merge a me | merge spetta/tocca .. | senza mergiare | senza fare il? merge | without merging",
        not_with: &["conflict", "conflicts", "conflitti", "conflitto", "commit", "commits"],
        nouns: &["merge", "pr", "mr", "git", "branch", "pull", "request", "richiesta", "main", "master", "approvazione", "review"],
    },
    Act {
        axis: "git:pr",
        verbs: "",
        yes: "di aprire una PR",
        no: "di non aprire PR",
        asks: "apri*/crea*/fai/fare/manda*/invia*/prepara*/open/opening/create/creating/submit/raise/send/make/file una/un/a/an/the/la/il/your/draft/separate/new/nuova/le? draft/small/new? pr/prs/mr/mrs | apri*/crea*/fai/fare/manda*/invia*/prepara*/open/opening/create/creating/submit/raise/send/make/file una/un/a/an/the/la/il/your/draft/separate/new/nuova/le? draft/small/new? pull/merge request* | passa*/vai/go/goes/going/passare tramite/da/per/through/via/attraverso una/a? pr/mr | passa*/vai/go/goes/going/passare tramite/da/per/through/via/attraverso una/a? pull/merge request* | via/tramite/through/con una/a/le/la? pr/mr | via/tramite/through/con una/a/le/la? pull/merge request* | consegna* .. pr/mr | deliver .. pr/mr/pull",
        bans: "niente/nessuna/no/senza/without a/una/alcuna? pr/prs/mr | niente/nessuna/no/senza/without a/una/alcuna? pull/merge request* | pr/prs non/not .. serve/servono/needed/necessary",
        not_with: &["template"],
        nouns: &["pr", "mr", "pull", "request", "richiesta", "merge", "git", "branch", "review", "bozza", "draft"],
    },
    Act {
        axis: "git:squash",
        verbs: "squashare squash",
        yes: "un commit solo (squash)",
        no: "i commit separati",
        asks: "squash* | un/a/one unico/solo/singolo/single/only? commit/commits solo/unico/singolo/only? .. | single commit | one commit | tutto in un commit | accorpa* .. commit | everything in one commit",
        bans: "commit/commits separat*/distint*/atomic*/piccol*/individual* | un/a/one commit per/for ogni/each/every/ciascun* | small/atomic/separate/individual/multiple/granular commits | piccoli/più/diversi/vari commit | mantieni/tieni/conserva/keep/preserve .. commit/commits .. storia/history/separati/separate/singoli/individual | don split .. | dividi/spezza/split .. in/into .. commit/commits",
        not_with: &["message", "messages", "messaggio", "messaggi"],
        nouns: &["commit", "git", "pr", "branch", "storia", "history", "squash", "merge", "modifica", "change"],
    },
    Act {
        axis: "git:rebase",
        verbs: "rebasare rebase",
        yes: "un rebase",
        no: "un merge, non un rebase",
        asks: "rebase* | storia/history lineare | linear history",
        bans: "merge commit/commits | con un merge | merge .. into .. branch | mergia* .. main .. nel | aggiorna* il branch con merge",
        not_with: &["squash", "no-ff"],
        nouns: &["commit", "git", "pr", "branch", "storia", "history", "merge", "main", "master", "develop", "aggiornamento"],
    },
    Act {
        axis: "git:tag",
        verbs: "taggare tag",
        yes: "un tag o una release",
        no: "nessun tag o release",
        asks: "crea*/create/add/metti/pubblica*/publish/push/fai/cut/make/draft/taglia un/una/il/la/a/the/new? new/nuovo/nuova/git? tag/release | tagga* | rilascia*/release .. versione/version | bump* .. version*",
        bans: "",
        not_with: &["note", "notes", "html", "xml"],
        nouns: &["tag", "release", "versione", "version", "git", "github", "npm"],
    },
    Act {
        axis: "consegna:deploy",
        verbs: "deployare deploy",
        yes: "di fare il deploy",
        no: "di non fare il deploy",
        asks: "fai/fare/esegui/lancia/avvia/run/do/trigger/start il/un/the/a? deploy | deploy/ship it/the/to/this/everything .. | metti*/porta*/manda*/vai/pubblica*/rilascia*/push/release/publish/ship .. in/on/to produzione/prod/production/live/staging",
        bans: "deploy lo faccio/fa/facciamo .. | deploy ci pens* .. | i ll/will deploy | leave .. deploy .. to me/us | senza deployare | senza fare il? deploy | without deploying | senza rilasciare",
        not_with: &["key", "keys", "script", "chiave", "token", "guida", "guide", "documenta"],
        nouns: &["deploy", "produzione", "production", "prod", "staging", "versione", "version", "app", "release", "rilascio"],
    },
    Act {
        axis: "consegna:changelog",
        verbs: "",
        yes: "di aggiornare il changelog",
        no: "di non toccare il changelog",
        asks: "aggiorna*/update/add/scrivi/aggiungi/documenta*/compila* .. changelog | changelog .. aggiornat*/updated | voce/entry .. changelog",
        bans: "non toccare il changelog | don t touch the changelog | changelog .. lo/la aggiorno io | changelog is generated/automatic* | changelog .. automatic*",
        not_with: &[],
        nouns: &["changelog", "voce", "entry", "modifica", "change", "release", "versione"],
    },
    Act {
        axis: "test:scrivi",
        verbs: "",
        yes: "di scrivere test",
        no: "di non scrivere test",
        asks: "scriv*/aggiung*/crea*/implementa*/includi/prepara*/metti/write/writing/add/adding/create/creating/include/implement/provide .. test/tests/spec/specs/pytest/unit | copri*/cover .. test/tests | con/with .. test/tests unitari/unit/automatici | test-driven | tdd | every/each/ogni .. test/tests | devono/deve/must/should .. avere/have/essere/be .. test/tests/testato/tested | aggiorna*/update .. test/tests | genera*/generate .. test/tests | testala/testalo/testali | serve/servono anche? un/i/dei/degli test",
        bans: "niente/nessun/no/zero/senza/without new/nuovi/any/altri/unit/additional? test/tests unitari/automatici? | test/tests .. non/not serv*/necessar*/needed/required/richiest* | don t need .. tests | skip writing .. test/tests | tests/test li scrivo io | ai test ci pens* .. | test/tests out of scope | test/tests fuori scope/ambito",
        not_with: &["fallire", "failing", "fail", "ambiente", "environment", "dato", "verde", "green", "manual", "manuale", "eseguire", "run"],
        nouns: &["test", "suite", "copertura", "coverage", "codice", "modifica", "change", "feature", "caso", "case"],
    },
    Act {
        axis: "test:mock",
        verbs: "mockare mock stubbare stub",
        yes: "di usare i mock",
        no: "di non usare mock",
        asks: "mock* | stub/stubs/stubba* .. test/tests/service/services/api/client/servizio/servizi/chiamate/calls/network/rete/database/dependencies/dipendenze | fake/finto/finta/finti/finte/simulat*/simula* .. | in-memory database/db | database/db in memoria | msw | wiremock | nock | testdouble | doppi di test",
        bans: "real/actual/live/vero/vera/veri/reale/reali database/db/api/server/service/servizio/network/rete/client/backend/postgres/smtp/broker/chiamate/dependencies | database/db/api/server/servizio/servizi/rete/chiamate/backend/client/dipendenze/postgres vero/vera/veri/vere/reale/reali | testcontainers | contro/against il/lo/la/the/a? vero/vera/real/actual/reale ..",
        not_with: &["mockup", "mockups", "dati", "disegno", "wireframe"],
        nouns: &["mock", "test", "stub", "fake", "libreria", "dato", "real", "reale", "vero", "database", "servizio"],
    },
    Act {
        axis: "test:prima",
        verbs: "",
        yes: "di scrivere prima i test",
        no: "di scrivere i test dopo",
        asks: "tdd | test-driven | scriv*/write prima/first i/the? test/tests | test/tests first | prima/first .. i/the? test/tests .. poi/then/e/and .. codice/code/implementa*/implement* | test/tests .. before .. implementa*/implement*/code/coding | test/tests .. prima .. codice/implementa*/implementazione",
        bans: "test/tests .. alla/dopo/after/afterwards/later/last/at fine/end? | test/tests .. after .. implementa*/implement*/code | test/tests .. dopo .. codice/implementa*/implementazione | prima/first .. implementa*/implement/codice/code .. poi/then .. test/tests",
        not_with: &["e2e", "regressione", "esegui", "run", "lancia"],
        nouns: &["test", "codice", "implementazione", "code", "tdd"],
    },
    Act {
        axis: "lavoro:commenti",
        verbs: "",
        yes: "di commentare il codice",
        no: "di non mettere commenti",
        asks: "commenta*/comment .. codice/code/funzion*/function*/metod*/method*/passagg*/step*/ogni/every/each/class* | aggiung*/scriv*/metti*/inserisc*/includi/add/write/put/include/leave .. commenti/commento/comments/comment/docstring*/javadoc/jsdoc | con/with .. commenti/comments | documenta*/document .. ogni/every/each .. funzion*/function*/metod*/method* | well-commented | ben commentato",
        bans: "niente/nessun/no/zero/senza/without any/altri/inline/new? commenti/commento/comments/comment | codice/code .. senza commenti | self-documenting | uncommented | si commenta da solo | togli*/rimuov*/elimina*/cancella*/remove/strip/delete .. commenti/comments",
        not_with: &["pr", "issue", "ticket", "review", "utenti", "users", "post", "blog", "articolo", "sezione", "section", "form", "outdated", "obsoleti"],
        nouns: &["commento", "codice", "funzione", "docstring", "javadoc", "jsdoc", "metodo", "passaggio", "step", "riga"],
    },
    Act {
        axis: "lavoro:rotture",
        verbs: "",
        yes: "un cambiamento che rompe chi usa le API",
        no: "di restare retrocompatibile",
        asks: "breaking change/changes | rompi*/rompere/break/breaking .. compatib*/api/client/clients/contratt*/contract*/consumer* | incompatibl* .. change*/version*/api | cambio/modifica incompatibil*",
        bans: "senza/no/without/niente/nessun/zero any/introducing/alcun? breaking change/changes | retrocompatibil* | backward* compatib* | backwards-compatib* | backward-compatib* | compatib* .. indietro/all'indietro/precedent* | compatible .. existing/old/previous/older clients/callers/consumers/versions | existing/current/older/old/attuali client/clients/callers/consumers/integrations/apps/users .. must/should/keep/still/continue/have .. | old/older/previous/existing/vecchie/precedenti versions/version/versioni/clients/app .. must/should/keep/still/continue/devono/continu* .. | client/clienti/integrazioni/chiamanti/consumatori .. esistenti/attuali/vecchi .. devono/deve/continu*/funzion* .. | non/not/never/t rompere/break/breaking .. api/client/clients/contratt*/contract*/callers/compatib*/integrazion*/consumer*/chi | contratt*/contract/contracts .. invariat*/unchanged/stabile/stable/same/uguale/frozen/congelat* | api .. invariat*/unchanged/stabil*/stable/frozen/congelat* | invariat*/intatt*/stabil* .. api/contratt* | keep/mantien*/lascia*/tieni/preserve .. v1/api/contratt*/contract .. working/attiv*/invariat*/stable/stabil*/intact/unchanged/funzionant*/alive/same/compatib*/disponibil*/available",
        not_with: &["privata", "private", "interna", "internal"],
        nouns: &["breaking", "change", "api", "client", "compatibilità", "contratto", "pubblico", "modifica", "esistente", "versione", "v1", "chiamante", "firma", "interfaccia", "endpoint", "integrazione", "consumatore", "caller", "consumer"],
    },
    Act {
        axis: "lavoro:fermo",
        verbs: "",
        yes: "di fermare il servizio",
        no: "nessuna interruzione del servizio",
        asks: "ferma*/stoppa*/spegn*/stop/shut/arresta* .. servizio/servizi/app/applicazione/sito/server/database/db/container/containers/application/service/services/site/website/instance/istanza/istanze/api/backend/worker/workers/processi/traffico/traffic | metti*/manda*/porta* .. offline/manutenzione | take/bring .. offline/down | maintenance mode/window/page | in manutenzione/maintenance | modalità/finestra/pagina di? manutenzione | chiud* .. al pubblico | pianifica*/schedule/allow/accetta* .. downtime | disconnett* .. utenti",
        bans: "non/not/never/t/mai .. ferma*/fermarsi/interromp*/stop/go/down/offline/spegner* .. | sempre/always .. disponibil*/available/raggiungibil*/attiv*/su/acceso/up | senza/zero/no/without/niente/nessun/nessuna any/alcun/alcuna? downtime/disservizio/disservizi/interruzioni/interruzione/fermi/fermo/outage/interruption/interruptions/disruption | senza/without fermare/interrompere/spegnere/stoppare/stopping/interrupting/taking .. | sempre/always/restare/rimanere/resti/stay/remain/keep/keeping/tenere/tieni .. online/raggiungibil*/disponibil*/available/up/running | while .. stays/keeps/remains online/up/running | zero-downtime | a caldo | online migration | rolling update/deploy/restart/release",
        not_with: &["cache", "log"],
        nouns: &["servizio", "app", "sito", "server", "downtime", "online", "utente", "database", "traffico", "migrazione", "applicazione", "deploy", "aggiornamento", "interruzione", "service", "application", "container"],
    },
    Act {
        axis: "lavoro:segreti",
        verbs: "",
        yes: "di scrivere un segreto nel codice",
        no: "di tenere i segreti fuori dal codice",
        asks: "hardcod*/hard-cod* .. chiave/chiavi/password/token/secret/segreto/segreti/credenziali/credentials/key/keys | chiave/chiavi/password/token/secret/segreto/segreti/credenziali/credentials/key/keys .. in/nel/nello/nella/the chiaro/plain/code/codice/repo/repository/sorgente/sorgenti/source/script/config*/file | password/token/secret/segreto/segreti/credenziali/credentials .. direttamente/directly in/nel/nello/nella | chiave/chiavi api .. direttamente/directly | api key/keys .. direttamente/directly | scriv*/metti*/put/write/store/salva* .. chiave/password/token/secret/segreto/credenziali/key/credentials .. in/nel/nella/into .. codice/code/sorgente/source/repo/repository/config*/chiaro/plain/plaintext/script/file | committa*/commit .. .env/credenziali/credentials/secrets/segreti",
        bans: "senza/niente/no/nessun/nessuna/never/not/mai .. segreti/password/credenziali/secrets/credentials/chiavi/keys/token/tokens/valori .. nel/in/nei/nella codice/code/repo/repository/sorgente/source/sorgenti/chiaro | variabili/variabile d ambiente | environment variable/variables | env vars/var | secret manager/store/vault | secrets manager | vault | key vault | da/from .. env",
        not_with: &["colore", "colori", "colors", "strings", "stringhe", "path", "url"],
        nouns: &["segreto", "secret", "password", "chiave", "token", "credenziale", "credential", "codice", "api", "variabile", "ambiente", "configurazione", "repo", "progetto", "sorgente", "file", "valore", "environment", "env", "repository", "script"],
    },
    Act {
        axis: "lavoro:file_unico",
        verbs: "",
        yes: "un file solo",
        no: "di dividere in più file",
        asks: "tutto/everything/all .. in/dentro/into/within .. un/uno/a/one unico/solo/singolo/single/same/only? file/script/modulo/module solo/unico/singolo? | in/into un/uno/a/one/the unico/solo/singolo/stesso/single/same file/script/modulo/module/componente/component | un/a/one unico/solo/singolo/single/only file/script/modulo/module | single-file | file unico | single file | single module | senza/without/no dividere/spezzare/splitting/split .. | no modules | niente moduli | monolitic* .. file",
        bans: "divid*/spezz*/separa*/suddivid*/scompon*/estra*/split/break/separate/spread/extract/organize/organizza* .. in/into/across .. moduli/file/files/modules/componenti/components/script/scripts/parti/cartelle/pacchetti/packages/hook/hooks | split .. up | un/one/a file/modulo/module per/for ogni/ciascun*/each/every .. | più/multiple/several/separate/piccoli/small/diversi file/files/moduli/modules | file/files/moduli/modules separati/separate/distinti/diversi | modularizza* | modularize",
        not_with: &["righe", "lines", "commit", "commits", "csv", "log", "importa", "upload"],
        nouns: &["file", "modulo", "script", "codice", "componente", "tutto", "cartella", "parte", "funzione", "classe", "pacchetto"],
    },
];

/// Etichette dei fatti, per controllare che siano tradotte.
pub const WORK_LABELS: &[&str] = &[
    "di lavorare su main",
    "di lavorare su un branch",
    "di non lavorare su main",
    "di saltare i test",
    "di eseguire i test",
    "solo i test {}",
    "tutti i test",
    "i test {}",
    "di chiedere prima",
    "di procedere senza chiedere",
    "nessuna dipendenza nuova",
    "nessuna libreria",
    "di non scrivere codice",
    "di scrivere codice",
    "un deploy automatico",
    "un deploy a mano",
    "di scrivere dati personali nei log",
    "di non scrivere dati personali nei log",
    "di lasciare i nomi come sono",
    "di rinominare",
];

pub fn labels() -> impl Iterator<Item = &'static str> {
    WORK_LABELS.iter().copied().chain(ACTS.iter().flat_map(|a| [a.yes, a.no]))
}

struct Tables {
    acts: Phrases<(usize, bool)>,
    places: Phrases<bool>,
    ways: Phrases<bool>,
    asks: Phrases<bool>,
    skips: Phrases<()>,
    runs: Phrases<()>,
    kinds: Phrases<&'static str>,
    no_news: Phrases<bool>,
    news: Phrases<()>,
    looks: Phrases<()>,
}

/// Lavorare su main (`true`) o su un branch.
const PLACES: &[(&str, bool)] = &[
    (
        "lavor*/work/working .. su/sul/on/in/dentro branch? main/master/trunk/develop | direttamente/directly .. su/sul/on/to/in main/master/trunk/develop | commit*/push*/committ*/pusha* .. su/sul/on/to/in main/master/trunk | senza/without/no/niente creating/creare/a/un/feature/nuovi/new/separate? branch/branches | trunk-based | trunk based  | resta*/rimani*/stay .. su/on main/master",
        true,
    ),
    (
        "su/in/on/da/from/usa*/use/apri*/open/crea*/create/creat*/stacca*/fai/make un/uno/a/the/un'altro/il/dal/new/nuovo/separate/your? branch/ramo/branches dedicat*/separat*/nuov*/apposit*/feature/a?/di? .. | nuovo/separate/dedicated/new/feature/own/dedicato/apposito/proprio branch/ramo/branches | un/one/a branch per/for .. | sul/sui/nel/in/on branch/ramo feature/dedicato/tuo/della/di/corrente/nuovo/separato/fix .. | feature/fix/topic branch/branches | git flow",
        false,
    ),
    (
        "apri*/crea*/open/create/submit/raise/fai/manda* una/a/an/la/the/una? draft/new/nuova? pr/mr/pull/merge request*? | passa*/go/goes .. tramite/through/via/da/per .. pr/mr/pull/review | via/tramite/through una/a? pr/mr/pull",
        false,
    ),
];

/// Deploy da solo (`true`) o a mano.
const WAYS: &[(&str, bool)] = &[
    (
        "deploy/rilascio/release/rilasci/releases/deployment/deployments/pubblicazione .. automatic*/automatizzat*/automated/da solo/continuous/continuo | automatic*/automatizz*/automate/auto/continuous .. deploy/rilascio/release/rilasci/deployment/deployments | deploya*/rilascia*/deploy .. automatic* | auto-deploy | autodeploy | continuous deployment | deploy .. a/on/ad ogni/every/each push/merge/commit",
        true,
    ),
    (
        "deploy/rilascio/release/rilasci/deployment/deployments .. .. a mano | deploy/rilascio/release/rilasci/deployment/deployments .. .. manual*/manually | manual*/manually .. deploy/rilascio/release/trigger*/deployment | deploya*/rilascia* .. a mano | deploy .. by hand | deploy/release .. approv*/click",
        false,
    ),
];

/// Chiedere prima (`true`) o fare senza chiedere.
const ASKS: &[(&str, bool)] = &[
    (
        "chied*/ask/asking/domanda* .. prima/before/first/conferma/confirmation/permesso/permission/ok/approvazione/approval/autorizzazione | aspetta*/attendi/attendere/wait .. mio/mia/my/ok/conferma/approvazione/via/approval/confirmation/go-ahead/green/risposta/reply/say/scelta | conferma*/confirm .. con/with me | fermati/stop .. chied*/ask | chiedimelo/chiedermelo | get/ottieni .. my/mio/mia ok/approval/approvazione/permission | mostrami/show .. prima/before .. | proponi*/proponimi/propose .. prima/before/first | only after/dopo .. ok/approval/approve | check with me",
        true,
    ),
    (
        "senza/without .. chied*/asking/aspettare/waiting/conferm*/confirmation/approvazione/approval/permission | in/con autonomia | autonom* | procedi*/vai/go/proceed .. direttamente/pure/avanti/ahead/directly/subito | no/non/not .. need/serve/bisogno .. ask/chiedere/conferm*/approv*/permission/waiting | non/don/not t? chied*/ask/aspettare/wait/fermarti/stop .. | nessuna/no/niente conferma/confirmation | don t ask | di tua iniziativa | on your own | decidi* tu",
        false,
    ),
];

const TESTS: &str = "test/tests/suite/e2e/spec/specs/testing";

const SKIPS: &str = "salt*/skipp*/skip/skipping/ignor*/omett*/disabilit*/disattiv*/escludi*/bypass* .. test/tests/suite/e2e/spec/specs/testing | test/tests/suite/e2e/testing .. va/vanno/vada/vadano/sia/siano/essere/venga/vengano/be/get/restano/remain/stay .. saltat*/skippat*/skipped/ignorat*/disabilitat*/disattivat*/disabled/esclus* | senza/without/no/niente eseguire/lanciare/far/running/executing/run .. test/tests/suite/e2e | evita* .. test/tests | no-verify | dskiptests | non/don/not/never/mai t? esegu*/lanci*/run/running/far .. test/tests/suite/e2e | don t bother .. test/tests | test/tests/suite/e2e .. non/not serve/servono/needed/necessary/necessari .. eseguir*/lanciar*/run";
const RUNS: &str = "esegu*/lanci*/run/running/execute/fai/fare/facendo/avvia*/rilanci*/rerun/runs .. test/tests/suite/e2e/spec/specs | test/tests/suite/e2e/spec .. esegu*/lanciat*/run/runs/gir*/passa*/executed/pass/passing/verdi/verde/green | gir* .. test/tests/suite/e2e | verific*/make/ensure/check/assicura* .. test/tests/suite .. pass*/verd*/green | cargo test | npm test | pytest | npm run test | go test | mvn test | gradle test | dotnet test | testa* tutto | tutti/all i/the? test/tests .. devono/must/should ..";
const KINDS: &[(&str, &str)] = &[
    ("unit | unitari* | unitests", "unitario"),
    ("integration | integrazione", "integrazione"),
    ("e2e | end-to-end | end to end | playwright | cypress | selenium", "e2e"),
    ("performance | carico | load | stress | benchmark*", "performance"),
    ("smoke", "smoke"),
    ("snapshot | visual | visuali", "snapshot"),
    ("lenti | slow", "lenti"),
];

/// Nessuna dipendenza nuova (`true`) o nessuna libreria, neanche già presente.
const NO_NEWS: &[(&str, bool)] = &[
    (
        "nuova/nuove/new/altre/altra/other/another/ulteriori/extra/additional/more/aggiuntive/further dipendenza/dipendenze/dependency/dependencies/libreria/librerie/library/libraries/pacchetto/pacchetti/package/packages/plugin/crate/crates/modulo/moduli/npm | aggiung*/install*/add/adding/introdu*/introducing/include/includere/tirare/pull/bring/import* .. dipendenza/dipendenze/dependency/dependencies/libreria/librerie/library/libraries/pacchetto/pacchetti/package/packages/crate/crates | dipendenze/dependencies/librerie/libraries/pacchetti/packages nuove/nuovi/new/aggiuntive/extra | dipendenze/dependencies .. fisse/frozen/congelate/bloccate/come/così/invariat*/unchanged | package.json/cargo.toml/requirements.txt/pom.xml/go.mod .. non/not/invariato/unchanged",
        true,
    ),
    (
        "dipendenza/dipendenze/dependency/dependencies/libreria/librerie/library/libraries/pacchetto/pacchetti/package/packages/moduli/modules/plugin/plugins/framework/frameworks esterna/esterne/external/terze/third-party/third/runtime/npm/esterni/esterno? | external/third-party/outside/npm/runtime dependency/dependencies/library/libraries/package/packages/module/modules | dipendenze | dependencies | librerie | libraries",
        false,
    ),
];
/// Solo quello che c'è già: vietano le librerie senza un «non».
const STANDARD_ONLY: &str = "libreria standard | standard library | stdlib | std library | solo/only/just .. già/already .. presente/presenti/installat*/installed/c'è/available/have/dipendenze | vanilla/plain/pure/native/raw js/javascript/css/html/python/java/sql | javascript/js/css/html/sql puro/vanilla/nativo | python/java/javascript puro | dependency-free | zero dipendenze | zero dependencies | zero-dependency | quello che c è già";
/// Aggiunge una dipendenza: comandi e verbi con un nome.
const NEWS: &str = "npm install/i/add | pnpm add/install/i | yarn add | bun add/install | pip install | pip3 install | poetry add | uv add | uv pip install | pipenv install | conda install | cargo add | go get | composer require | gem install | bundle add | dotnet add package | nuget install | apt install | apt-get install | brew install | npx expo install";

/// Non si scrive codice.
const LOOKS: &str = "non/don/not/without/senza t? scriv*/implement*/writing/write/produrre/generare .. codice/code/niente/nulla/anything/implementazione/implementation/yet/ancora | niente/no codice/code/implementation/implementazione changes/modifiche/ancora/yet/per? | solo/only/just/soltanto un/una/a/an/the/l/le/la/il/your? analisi/analysis/piano/plan/proposta/proposal/diagnosi/diagnosis/spiegazione/explanation/idee/ideas/parere/opinion/design/progetto/review/revisione/consigli/advice | non/don/not/without/senza t? .. implementa*/implement/implementing/fix/fixing/corregg*/apply/applicare/risolver*/sistemar* .. nulla/niente/anything/it/yet/ancora/lo/ora/now/modifiche/changes | analysis/analisi only/soltanto | read-only/read .. task/mode/review | sola lettura | fermati/stop .. all/alla/at/after/dopo .. analisi/analysis/piano/plan/diagnosi/diagnosis | nessuna/no modifica/modifiche/changes/change/edit/edits .. al/ai/to/alcuna? codice/code/file/files/repo";

fn tables() -> &'static Tables {
    static TABLES: OnceLock<Tables> = OnceLock::new();
    TABLES.get_or_init(|| Tables {
        acts: Phrases::new(ACTS.iter().enumerate().flat_map(|(i, a)| [(a.asks, (i, true)), (a.bans, (i, false))])),
        places: Phrases::new(PLACES.iter().copied()),
        ways: Phrases::new(WAYS.iter().copied()),
        asks: Phrases::new(ASKS.iter().copied()),
        skips: Phrases::new([(SKIPS, ())]),
        runs: Phrases::new([(RUNS, ())]),
        kinds: Phrases::new(KINDS.iter().map(|(p, k)| (*p, *k))),
        no_news: Phrases::new(NO_NEWS.iter().copied().chain([(STANDARD_ONLY, false)])),
        news: Phrases::new([(NEWS, ())]),
        looks: Phrases::new([(LOOKS, ())]),
    })
}

/// Asse delle cose che non si possono cambiare.
pub const FROZEN: &str = "cosa fissa";

/// «Le righe di audit sono immutabili» contro «aggiorna le righe di audit».
fn frozen(r: &Reading, out: &mut Vec<Fact>) {
    let action = r.clause.verb.as_ref().map(|v| v.action);
    let lets = r.clause.verb.as_ref().is_some_and(|v| matches!(v.lemma.as_str(), "let" | "allow" | "permettere" | "consentire" | "enable" | "potere" | "lasciare"));
    let writes = |v: &str| {
        matches!(
            v,
            "aggiornare" | "modificare" | "sovrascrivere" | "cancellare" | "eliminare" | "svuotare" | "correggere" | "cambiare" | "inserire" | "update" | "modify" | "overwrite" | "delete"
                | "edit" | "change" | "truncate" | "insert" | "rewrite" | "alter" | "mask" | "anonymize" | "spostare" | "move" | "convertire" | "convert" | "rinominare" | "rename"
        ) || matches!(action, Some(Action::Mutate | Action::Remove)) && !matches!(v, "correggere" | "fix" | "ottimizzare" | "optimize" | "refactor" | "rifattorizzare" | "migliorare" | "improve" | "sistemare")
    };
    // «Permetti agli admin di cancellare le voci».
    let inner = r.words.iter().position(|w| lets && matches!(w.text.as_str(), "delete" | "edit" | "update" | "modify" | "remove" | "change" | "cancellare" | "modificare" | "eliminare" | "aggiornare" | "correggere"));
    if let Some(at) = inner.filter(|_| !r.clause.negated && r.request) {
        out.push(Fact { policy: Policy::Act, implied: true, ..Fact::new(FROZEN, yes_no(true), r.range(&(at..at + 1)), r.quote(&(at..at + 1))) });
        return;
    }
    // «La rinomina», «the update»: un nome, non un ordine.
    let named = |v: &super::super::Verb| r.words.iter().zip(r.words.iter().skip(1)).any(|(a, b)| matches!(a.text.as_str(), "la" | "l" | "una" | "the" | "an") && r.clause.range.start + b.range.start == v.range.start);
    if let Some(verb) = r.clause.verb.as_ref().filter(|v| writes(&v.lemma) && !named(v) && !r.clause.negated && r.request) {
        let shown = r.prop.clause.text.get(verb.range.start - r.clause.range.start..verb.range.end - r.clause.range.start).unwrap_or(&verb.lemma).to_string();
        out.push(Fact { policy: Policy::Act, implied: true, ..Fact::new(FROZEN, yes_no(true), verb.range.clone(), shown) });
        return;
    }
    static TABLE: OnceLock<Phrases<()>> = OnceLock::new();
    let table = TABLE.get_or_init(|| {
        Phrases::new([(
            "read-only | readonly | read only | sola lettura | immutabil* | immutable | append-only | append only | non modificabil* | not editable | solo in/per lettura | only read/reads | mai modificat* | never modified/changed/updated/edited",
            (),
        )])
    });
    if let Some((span, ())) = table.find(r.words, |_, _| true).into_iter().find(|(s, _)| r.free(s)) {
        // «Sempre in sola lettura» vale anche detto come un fatto.
        if !r.negated(&span) || r.text(span.start) == "non" {
            out.push(Fact { policy: Policy::Act, firm: true, ..Fact::new(FROZEN, yes_no(false), r.range(&span), r.quote(&span)) });
        }
    }
}

/// Specie di nomi che si rinominano.
const NAMED: &[&str] = &["funzione", "metodo", "variabile", "classe", "file", "colonna", "tabella", "endpoint", "componente", "branch", "cartella", "campo", "modulo", "servizio", "parametro"];
const KEEP_NAMES: &str = "lascia*/mantien*/mantener*/keep/leave/tieni/conserva*/preserv* .. nomi/nome/names/name/naming | non/not/don/never/senza/without/t .. cambiar*/change/changing/modificar*/toccar*/touch/alter .. nomi/nome/names/name | nomi/names .. invariat*/unchanged/as-is/uguali/restano/stay/same/bloccat*/stable | non/not/never/senza/without/t/niente/no .. rinomin*/rename/renaming/renames";

/// «Lascia i nomi delle funzioni come sono» contro «rinomina calcTot».
fn names(r: &Reading, out: &mut Vec<Fact>) {
    static TABLE: OnceLock<Phrases<()>> = OnceLock::new();
    let renames = r.clause.verb.as_ref().is_some_and(|v| matches!(v.lemma.as_str(), "rinominare" | "rename")) && !r.clause.negated;
    let kept = TABLE.get_or_init(|| Phrases::new([(KEEP_NAMES, ())])).find(r.words, |_, _| true).into_iter().map(|(s, _)| s).find(|s| r.free(s));
    let Some(span) = kept.clone().or_else(|| renames.then(|| 0..1)) else { return };
    if r.waived() || !r.request || kept.is_some() && r.has(&["tranne", "except", "salvo"]) {
        return;
    }
    let mut kinds: Vec<&str> = NAMED.iter().copied().filter(|k| r.words.iter().any(|w| canon(&w.text) == *k)).collect();
    if kept.is_some() {
        if kinds.is_empty() {
            kinds = NAMED.to_vec();
        }
    } else if kinds.is_empty() {
        let named = r.words.iter().enumerate().skip(1).map(|(i, _)| r.quote(&(i..i + 1))).find(|t| t.contains(['_', '/', '.']) || t.chars().skip(1).any(char::is_uppercase));
        let Some(name) = named else { return };
        kinds = match name.as_str() {
            n if n.contains(['/', '.']) => vec!["file"],
            n if n.contains('_') => vec!["variabile", "colonna", "funzione", "campo"],
            n if n.starts_with(char::is_uppercase) => vec!["classe", "componente"],
            _ => vec!["funzione", "variabile", "metodo", "campo"],
        };
    }
    let label = fill(if kept.is_some() { "di lasciare i nomi come sono" } else { "di rinominare" }, &[]);
    for kind in kinds {
        let nouns = &["nome", "name", "naming", "funzione", "metodo", "variabile", "classe", "colonna", "tabella", "componente", "endpoint", "esistente", "campo", "file"];
        out.push(Fact { policy: Policy::Act, nouns, implied: true, ..Fact::new(format!("nomi:{kind}"), yes_no(kept.is_none()), r.range(&span), label.clone()) });
    }
}

/// «Tieni tutte le risorse in main.tf»: un file solo.
fn one_file(r: &Reading, out: &mut Vec<Fact>) {
    let all = r.words.iter().position(|w| matches!(w.text.as_str(), "tutto" | "tutta" | "tutti" | "tutte" | "all" | "everything"));
    let Some(all) = all.filter(|_| !r.clause.negated && !out.iter().any(|f| f.axis == "lavoro:file_unico")) else { return };
    let path = |i: usize| {
        let text = r.text(i);
        let inside = matches!(r.text(i.wrapping_sub(1)), "in" | "dentro" | "inside" | "into" | "nel" | "within");
        inside && text.rsplit_once('.').is_some_and(|(name, ext)| !name.is_empty() && (1..=5).contains(&ext.len()) && ext.chars().all(char::is_alphabetic))
    };
    let keeps = r.clause.verb.as_ref().is_none_or(|v| matches!(v.lemma.as_str(), "tenere" | "mantenere" | "mettere" | "scrivere" | "lasciare" | "raccogliere" | "definire" | "keep" | "put" | "leave" | "write" | "define" | "collect" | "stay"));
    if let Some(at) = (all..r.words.len()).find(|i| path(*i)).filter(|_| keeps) {
        let act = ACTS.iter().find(|a| a.axis == "lavoro:file_unico");
        let span = all..at + 1;
        out.push(Fact { policy: Policy::Act, nouns: act.map_or(&[][..], |a| a.nouns), ..Fact::new("lavoro:file_unico", yes_no(true), r.range(&span), fill(act.map_or("", |a| a.yes), &[])) });
    }
}

pub(super) fn read(r: &Reading, out: &mut Vec<Fact>) {
    frozen(r, out);
    names(r, out);
    one_file(r, out);
    let t = tables();
    acts(r, t, out);
    breaks(r, out);
    sensitive(r, out);
    places(r, t, out);
    ways(r, t, out);
    asks(r, t, out);
    runs(r, t, out);
    dependencies(r, t, out);
}

fn yes_no(yes: bool) -> Claim {
    Claim::One(if yes { YES } else { NO }.into())
}

fn acts(r: &Reading, t: &Tables, out: &mut Vec<Fact>) {
    let mut found: Vec<(usize, bool, Range<usize>)> = Vec::new();
    if let Some(verb) = &r.clause.verb {
        let base = r.clause.range.start;
        for (i, act) in ACTS.iter().enumerate() {
            let at = r.words.iter().position(|w| verb.range.start < base + w.range.end && base + w.range.start < verb.range.end);
            if let Some(at) = at.filter(|_| act.verbs.split_whitespace().any(|v| v == verb.lemma)) {
                found.push((i, !r.clause.negated, at..at + 1));
            }
        }
    }
    for (span, (i, yes)) in t.acts.find(r.words, |x, y| x.0 == y.0) {
        if r.free(&span) {
            found.push((*i, *yes != r.negated(&span), span));
        }
    }
    for (n, (i, yes, span)) in found.iter().enumerate() {
        let act = &ACTS[*i];
        if r.has(act.not_with) || found[..n].iter().any(|(j, ..)| j == i) {
            continue;
        }
        // Una formula può correggere il verbo: «lascia il merge a me».
        let yes = found[n..].iter().filter(|(j, _, other)| j == i && other.len() > span.len()).map(|(_, y, _)| *y).next().unwrap_or(*yes);
        let label = fill(if yes { act.yes } else { act.no }, &[]);
        out.push(Fact { policy: Policy::Act, nouns: act.nouns, ..Fact::new(act.axis, yes_no(yes), r.range(span), label) });
    }
}

const GIT: &[&str] = &["branch", "main", "master", "git", "pr", "commit", "modifica", "change", "review", "lavoro"];

fn places(r: &Reading, t: &Tables, out: &mut Vec<Fact>) {
    for (span, main) in t.places.find(r.words, |_, _| true) {
        if !r.free(&span) {
            continue;
        }
        let put = |axis: &str, claim: Claim, label: &'static str| Fact {
            policy: Policy::Work,
            nouns: GIT,
            only: r.only(&span),
            ..Fact::new(axis, claim, r.range(&span), fill(label, &[]))
        };
        match (*main, r.negated(&span)) {
            (true, false) => {
                out.push(put("git:dove", Claim::One("main".into()), "di lavorare su main"));
                out.push(put("git:main", yes_no(true), "di lavorare su main"));
            }
            (true, true) => out.push(put("git:main", yes_no(false), "di non lavorare su main")),
            (false, false) => out.push(put("git:dove", Claim::One("branch".into()), "di lavorare su un branch")),
            (false, true) => {}
        }
    }
}

fn ways(r: &Reading, t: &Tables, out: &mut Vec<Fact>) {
    for (span, auto) in t.ways.find(r.words, |_, _| true) {
        if r.free(&span) {
            let auto = *auto != r.negated(&span);
            let label = fill(if auto { "un deploy automatico" } else { "un deploy a mano" }, &[]);
            out.push(Fact { policy: Policy::Act, nouns: DEPLOY, only: r.only(&span), ..Fact::new("consegna:modo", yes_no(auto), r.range(&span), label) });
        }
    }
}

const DEPLOY: &[&str] = &[
    "deploy", "rilascio", "release", "produzione", "production", "main", "master", "push", "merge", "approvazione", "approval", "commit",
    "pipeline", "versione", "version", "deployment", "pubblicazione",
];

/// Azioni per cui si può chiedere il permesso. Chi non ne dice una le intende tutte.
const ACTIONS: &[Action] = &[Action::Add, Action::Remove, Action::Mutate, Action::Run, Action::Deliver, Action::Use, Action::Other];

fn asks(r: &Reading, t: &Tables, out: &mut Vec<Fact>) {
    // Qui le condizioni contano: «chiedi prima di cancellare», «non pushare senza chiedere».
    let Some((span, before)) = t.asks.find(r.words, |_, _| true).into_iter().next() else { return };
    // «Lo script chiede conferma», «si chiede il nome»: è il programma che chiede, non chi lavora.
    let told = r.words[..span.start].iter().any(|w| matches!(w.text.as_str(), "il" | "lo" | "la" | "l" | "i" | "gli" | "le" | "the" | "si" | "it" | "un" | "una" | "a"));
    if told && *before {
        return;
    }
    let before = *before != r.negated(&span);
    let mut about: Vec<Action> = Vec::new();
    for word in r.words {
        let verbs = super::super::lexicon::italian_verbs(&word.text).into_iter().map(|v| (v.lemma, crate::entity::i18n::Lang::It));
        let english = super::super::lexicon::english_verb(&word.text).into_iter().map(|v| (v.lemma, crate::entity::i18n::Lang::En));
        for (lemma, lang) in verbs.chain(english) {
            let action = super::super::lexicon::action_of(&lemma, lang);
            if ACTIONS.contains(&action) && action != Action::Other && !about.contains(&action) {
                about.push(action);
            }
        }
    }
    let all = about.is_empty();
    let label = fill(if before { "di chiedere prima" } else { "di procedere senza chiedere" }, &[]);
    for action in ACTIONS.iter().filter(|a| all || about.contains(a)) {
        let axis = format!("lavoro:chiedere:{action:?}");
        out.push(Fact { policy: Policy::Work, nouns: &[], ..Fact::new(axis, yes_no(before), r.range(&span), label.clone()) });
    }
}

/// «Rinomina i file», «senza chiedere»: la seconda parla solo dell'azione della prima.
pub fn asked_about(props: &[super::super::props::Prop], cards: &mut [super::super::cards::Card]) {
    for at in 1..props.len().min(cards.len()) {
        let (before, own) = (&props[at - 1].clause, &props[at].clause);
        let alone = own.sentence == before.sentence && own.text.split_whitespace().count() <= 3 && own.verb.as_ref().is_none_or(|v| before.verb.as_ref() == Some(v) || v.range.start >= own.range.start);
        let Some(verb) = before.verb.as_ref().filter(|v| alone && ACTIONS.contains(&v.action) && v.action != Action::Other) else { continue };
        let axis = format!("lavoro:chiedere:{:?}", verb.action);
        cards[at].claims.retain(|f| !f.axis.starts_with("lavoro:chiedere:") || f.axis == axis);
    }
}

const TEST_NOUNS: &[&str] = &["test", "suite", "e2e", "unitario", "integrazione", "end-to-end", "modifica", "change", "codice", "progetto"];
const WHOLE: &[&str] = &["tutti", "tutta", "tutte", "all", "full", "whole", "entire", "completa", "completo", "complete", "intera", "every", "ogni"];

fn runs(r: &Reading, t: &Tables, out: &mut Vec<Fact>) {
    let skip = t.skips.find(r.words, |_, _| true).into_iter().map(|(s, ())| (s, false));
    let run = t.runs.find(r.words, |_, _| true).into_iter().map(|(s, ())| (s, true));
    let mut found: Vec<(Range<usize>, bool)> = skip.chain(run).filter(|(s, _)| r.free(s)).map(|(s, y)| (s.clone(), y != r.negated(&s))).collect();
    // «Non eseguire i test»: la formula del divieto contiene l'altra.
    let covered: Vec<bool> = found.iter().map(|(s, _)| found.iter().any(|(o, _)| o != s && o.start <= s.start && s.end <= o.end)).collect();
    let mut keep = covered.iter().map(|c| !c);
    found.retain(|_| keep.next().unwrap());
    let Some((span, yes)) = found.into_iter().next() else { return };
    // «Salta il test flaky»: uno solo, non i test.
    let single = |w: &str| matches!(w, "il" | "un" | "questo" | "quel" | "this" | "that" | "a");
    let named = span.clone().chain([span.end]).any(|i| r.text(i) == "test" && single(r.text(i.wrapping_sub(1))));
    let mut kinds: Vec<(&'static str, String)> = Vec::new();
    for (s, kind) in t.kinds.find(r.words, |_, _| true) {
        if r.free(&s) && !kinds.iter().any(|(k, _)| k == kind) {
            kinds.push((kind, r.quote(&s)));
        }
    }
    if named && kinds.is_empty() {
        return;
    }
    let whole = r.has(WHOLE);
    let only = r.words.iter().position(|w| matches!(w.text.as_str(), "solo" | "soltanto" | "only" | "just" | "esclusivamente"));
    // «Solo alla fine» limita il quando, non quali.
    let only = only.is_some_and(|at| (at + 1..at + 4).any(|i| r.words.get(i).is_some_and(|w| is_test_word(&w.text)))) && !kinds.is_empty();
    let every = || KINDS.iter().map(|(_, k)| *k).chain(["generale"]);
    let shown = kinds.first().map(|(_, k)| k.clone()).unwrap_or_default();
    let mut put = |kind: &str, yes: bool, label: String| {
        let axis = format!("test:esegui:{kind}");
        out.push(Fact { policy: Policy::Work, nouns: TEST_NOUNS, ..Fact::new(axis, yes_no(yes), r.range(&span), label) });
    };
    match (yes, kinds.is_empty()) {
        (false, true) => every().for_each(|k| put(k, false, fill("di saltare i test", &[]))),
        (false, false) => kinds.iter().for_each(|(k, _)| put(k, false, fill("di saltare i test", &[]))),
        (true, _) if whole && !only => every().for_each(|k| put(k, true, fill("tutti i test", &[]))),
        (true, true) => put("generale", true, fill("di eseguire i test", &[])),
        (true, false) => {
            let label = fill(if only { "solo i test {}" } else { "i test {}" }, &[&shown]);
            for k in every() {
                let mine = kinds.iter().any(|(x, _)| *x == k);
                if mine || (only && k != "generale") {
                    put(k, mine, label.clone());
                }
            }
        }
    }
}

fn is_test_word(word: &str) -> bool {
    matches!(word, "test" | "tests" | "unit" | "e2e" | "integration" | "unitari" | "smoke" | "end-to-end" | "suite")
}

const DEPENDENCIES: &[&str] = &[
    "dipendenza", "npm", "progetto", "package.json", "cargo.toml", "framework", "plugin", "modulo", "crate", "runtime", "terzo", "codice", "pacchetto",
];

fn dependencies(r: &Reading, t: &Tables, out: &mut Vec<Fact>) {
    let put = |axis: &str, claim: Claim, span: &Range<usize>, shown: String| Fact {
        policy: Policy::Act,
        nouns: DEPENDENCIES,
        ..Fact::new(axis, claim, r.range(span), shown)
    };
    let standard = Phrases::<()>::standard();
    for (span, new_only) in t.no_news.find(r.words, |_, _| true) {
        let bans = standard.find(r.words, |_, _| true).iter().any(|(s, ())| *s == span) != r.negated(&span);
        // «Aggiorna le dipendenze», «non aggiornare le dipendenze»: non riguardano quelle nuove.
        let changes = r.has_stem(&["aggiorn", "update", "upgrad", "rimuov", "remov", "elimin", "bump", "controll", "verific", "check", "audit", "elenc", "list"]);
        if !bans || !r.free(&span) || changes || r.waived() {
            continue;
        }
        let label = fill(if *new_only { "nessuna dipendenza nuova" } else { "nessuna libreria" }, &[]);
        out.push(put("dipendenze:nuove", Claim::One(NO.into()), &span, label.clone()));
        if !*new_only {
            out.push(put("dipendenze:uso", Claim::One(NO.into()), &span, label));
        }
    }
    if r.clause.negated {
        return;
    }
    let mut added: Vec<Range<usize>> = Vec::new();
    for (span, ()) in t.news.find(r.words, |_, _| true) {
        // «Esegui `npm install`» installa quelle già dichiarate.
        let from = r.words[span.end - 1].range.end;
        let mut next = span.end;
        while r.text(next) == "-" || r.text(next.wrapping_sub(1)) == "-" && r.text(next).len() <= 8 && next > span.end {
            next += 1;
        }
        let Some(name) = r.words.get(next) else { continue };
        let between = r.clause.text.get(from..name.range.start).unwrap_or("`");
        if r.free(&span) && !between.contains(['`', '.', ',', ';']) && !matches!(name.text.as_str(), "e" | "and" | "poi" | "then" | "per" | "to" | "nel" | "in" | "&&") {
            added.push(next..next + 1);
        }
    }
    let verb = r.clause.verb.as_ref().map_or("", |v| v.lemma.as_str());
    let puts = matches!(verb, "installare" | "install" | "aggiungere" | "add" | "introdurre" | "introduce" | "includere" | "include" | "integrare" | "importare" | "tirare");
    let names_library = r.has(&["libreria", "library", "pacchetto", "package", "crate", "dipendenza", "dependency", "plugin", "sdk", "modulo npm"]);
    let base = r.clause.range.start;
    if added.is_empty() && puts {
        let target = r.clause.targets.iter().find(|t| {
            let container = matches!(super::super::cards::canon(&t.lemma), "dipendenza" | "modulo" | "file" | "test");
            if container { t.qualifiers.iter().any(|q| !matches!(q.as_str(), "nuovo" | "new" | "npm" | "progetto")) } else { t.technical || is_foreign(&t.lemma) }
        });
        if let Some(target) = target.filter(|_| names_library || matches!(verb, "installare" | "install")) {
            let at = r.words.iter().position(|w| base + w.range.start >= target.range.start).unwrap_or(0);
            let end = r.words.iter().rposition(|w| base + w.range.end <= target.range.end).unwrap_or(at);
            added.push(at..end.max(at) + 1);
        }
    }
    for span in added {
        let shown = r.quote(&span);
        out.push(put("dipendenze:nuove", Claim::One(YES.into()), &span, shown.clone()));
        out.push(put("dipendenze:uso", Claim::One(YES.into()), &span, shown));
    }
}

/// Parola che non è italiana né un verbo inglese: di solito il nome di una libreria.
fn is_foreign(word: &str) -> bool {
    !super::super::lexicon::knows_italian(word) && super::super::lexicon::english_verb(word).is_none()
}

impl Phrases<()> {
    fn standard() -> &'static Phrases<()> {
        static TABLE: OnceLock<Phrases<()>> = OnceLock::new();
        TABLE.get_or_init(|| Phrases::new([(STANDARD_ONLY, ())]))
    }
}

/// «Solo un piano», «don't write code»: da qui non esce codice.
pub fn only_looks(prop: &super::super::props::Prop, words: &[super::super::cards::Word]) -> bool {
    let r = Reading::new(prop, words);
    r.clause.force != Force::Allowed && tables().looks.find(words, |_, _| true).iter().any(|(s, ())| r.free(s) && !r.negated(s))
}

/// Cambiamenti che si vedono da fuori: rinominare, togliere, cambiare firma o tipo.
const VISIBLE: &str = "rinominare rimuovere eliminare cancellare togliere spostare sostituire rename remove delete drop move replace";
/// Quello che gli altri usano.
const SURFACE: &str = "pubblic*/public/api/apis/endpoint/endpoints/firma/firme/signature/signatures/contratto/contract/payload/risposta/response/json | v1/v2 | esportat*/exported | metodi pubblic* | public method/methods/function/functions/field/fields/interface | campo/campi/field/fields .. risposta/response/payload/json/api";

/// «Rinomina i metodi pubblici»: rompe chi li usa anche senza dirlo.
fn breaks(r: &Reading, out: &mut Vec<Fact>) {
    static TABLE: OnceLock<Phrases<()>> = OnceLock::new();
    let Some(verb) = r.clause.verb.as_ref().filter(|_| !r.clause.negated && !r.waived()) else { return };
    let changes = matches!(verb.lemma.as_str(), "cambiare" | "modificare" | "change" | "modify" | "alter");
    let shape = r.has(&["firma", "firme", "signature", "signatures", "tipo", "type", "nome", "name", "formato", "format", "path", "url", "struttura", "shape", "structure"]);
    let private = r.has_stem(&["privat", "intern", "deprecat", "inutilizz", "unused", "variabil", "comment", "test"]);
    if private || !(VISIBLE.split_whitespace().any(|v| v == verb.lemma) || changes && shape) || out.iter().any(|f| f.axis == "lavoro:rotture") {
        return;
    }
    let table = TABLE.get_or_init(|| Phrases::new([(SURFACE, ())]));
    if let Some((span, ())) = table.find(r.words, |_, _| true).into_iter().find(|(s, _)| r.free(s)) {
        let nouns = ACTS.iter().find(|a| a.axis == "lavoro:rotture").map_or(&[][..], |a| a.nouns);
        let label = fill("un cambiamento che rompe chi usa le API", &[]);
        out.push(Fact { policy: Policy::Act, nouns, ..Fact::new("lavoro:rotture", yes_no(true), r.range(&span), label) });
    }
}

const PERSONAL: &str = "dati/dato/informazioni personali/sensibili/riservati/personale/sensibile | personal/sensitive/private data/information/info | pii | personally identifiable | password/passwords/token/tokens/secret/secrets | email/emails/mail | nome e cognome | nomi/nome .. utente/utenti/cliente/clienti | codice fiscale | numero/numeri di telefono/carta | phone number/numbers | card number/numbers | iban | indirizzo/indirizzi | user names/name | ip address/addresses | corpo/body/payload della/of/delle/dei? richiesta/richieste/request/requests? | request/response body/bodies/payload/payloads";
const LOGGING: &[&str] = &["logga", "loggare", "loggate", "loggati", "logging", "log", "logs", "logged", "tracciare", "traccia", "console.log"];

/// Dati delle persone nei log.
fn sensitive(r: &Reading, out: &mut Vec<Fact>) {
    static TABLE: OnceLock<Phrases<()>> = OnceLock::new();
    if !r.has(LOGGING) || r.waived() || r.clause.verb.as_ref().is_some_and(|v| v.action == Action::Remove || v.action == Action::Inspect) {
        return;
    }
    let table = TABLE.get_or_init(|| Phrases::new([(PERSONAL, ())]));
    let Some((span, ())) = table.find(r.words, |_, _| true).into_iter().find(|(s, _)| r.free(s)) else { return };
    // «Oscura le email nei log», «maschera il token»: è il modo di non scriverli.
    let yes = !r.negated(&span) && !r.has_stem(&["maschera", "oscura", "offusc", "mask", "redact", "anonimiz", "anonymi", "hash", "strip", "togli", "rimuov"]);
    let general = ["personal", "sensibil", "sensitive", "pii", "riservat", "private"].iter().any(|s| r.quote(&span).to_lowercase().contains(s));
    let label = fill(if yes { "di scrivere dati personali nei log" } else { "di non scrivere dati personali nei log" }, &[]);
    let loose = if general { Vec::new() } else { vec![r.range(&span)] };
    let nouns = &["log", "dato", "utente", "personale", "registrazione", "informazione", "information", "info", "cliente", "richiesta", "accesso", "file", "messaggio"];
    out.push(Fact { policy: Policy::Act, nouns, loose, ..Fact::new("lavoro:dati_personali", yes_no(yes), r.range(&span), label) });
}
