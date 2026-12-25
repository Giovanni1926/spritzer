//! Lessico dei verbi e dei nomi.
//!
//! Verbi, nomi e aggettivi italiani vengono da Morph-it!, distillato in `assets/prose/` da
//! `scripts/build-prose-data.py`: forme base e paradigmi, da cui si risale da ogni forma alla sua
//! base. Le classi d'azione, i verbi del mestiere (`committare`, `skippare`) e i verbi inglesi sono
//! tabelle scritte a mano qui sotto: PropBank classifica con certezza una quarantina di verbi
//! italiani, tutti già in tabella, e non conosce il gergo.

use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::sync::OnceLock;

use crate::entity::i18n::Lang;
use crate::entity::prompt::spell_lang;

use super::{Action, Gender, Number};

const VERBS: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/prose/it-verbs.gz"));
const NOUNS: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/prose/it-nouns.gz"));
const ADJECTIVES: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/prose/it-adjectives.gz"));

/// Modi e persone in cui si può leggere una forma verbale (più di uno insieme: `modifica`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Forms(pub u16);

impl Forms {
    pub const INFINITIVE: Forms = Forms(1);
    /// Imperativo, seconda singolare o plurale; per l'inglese la forma base.
    pub const IMPERATIVE: Forms = Forms(1 << 1);
    pub const FIRST: Forms = Forms(1 << 2);
    pub const SECOND: Forms = Forms(1 << 3);
    /// Terza persona del presente: `restituisce`, `returns`.
    pub const THIRD: Forms = Forms(1 << 4);
    /// Prima plurale: `usiamo`, `aggiungiamo`.
    pub const WE: Forms = Forms(1 << 5);
    pub const SUBJUNCTIVE: Forms = Forms(1 << 6);
    pub const GERUND: Forms = Forms(1 << 7);
    pub const PARTICIPLE: Forms = Forms(1 << 8);
    /// Imperfetto e passato inglese.
    pub const PAST: Forms = Forms(1 << 9);
    pub const FUTURE: Forms = Forms(1 << 10);

    /// Vero se c'è almeno una delle letture di `other`.
    pub fn has(self, other: Forms) -> bool {
        self.0 & other.0 != 0
    }

    pub fn with(self, other: Forms) -> Forms {
        Forms(self.0 | other.0)
    }

    /// Letture di una cella dei file di `assets/prose/`.
    fn of_cell(cell: char) -> Forms {
        match cell {
            'I' => Forms::INFINITIVE,
            'm' | 'M' => Forms::IMPERATIVE,
            '1' => Forms::FIRST,
            '2' | '5' => Forms::SECOND,
            '3' | '6' => Forms::THIRD,
            '4' => Forms::WE,
            's' => Forms::SUBJUNCTIVE,
            'g' => Forms::GERUND,
            'p' => Forms::PARTICIPLE,
            'f' => Forms::PAST,
            'u' => Forms::FUTURE,
            _ => Forms(0),
        }
    }
}

/// Lettura di una forma verbale.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerbForm {
    /// Infinito, o forma base inglese.
    pub lemma: String,
    pub forms: Forms,
}

/// Pronome oggetto attaccato in coda a un verbo italiano: `la` in `mantienila`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Enclitic {
    /// Byte della parola da cui comincia il pronome.
    pub at: usize,
    pub form: &'static str,
    pub gender: Gender,
    pub number: Number,
}

// ---------------------------------------------------------------------------------------------
// Forme base e paradigmi
// ---------------------------------------------------------------------------------------------

/// Paradigma: coda della forma base e desinenze con le loro celle.
struct Shape {
    tail: u16,
    ends: Vec<(String, String)>,
}

/// Forme base in ordine alfabetico, ognuna con il suo paradigma.
#[derive(Default)]
struct Pack {
    words: String,
    ends: Vec<u32>,
    shape: Vec<u16>,
    shapes: Vec<Shape>,
    tails: Vec<String>,
    /// Da una desinenza alle code possibili della forma base.
    by_end: HashMap<String, Vec<u16>>,
    /// Byte della desinenza più lunga.
    longest: usize,
}

impl Pack {
    /// Legge un file di `assets/prose/` e ci aggiunge `extra` (forma base, forma base di un verbo
    /// che si coniuga allo stesso modo), in ordine alfabetico. Un file illeggibile lascia il
    /// lessico vuoto: l'analisi trova meno cose, non si ferma.
    fn load(gz: &[u8], extra: &[(String, &str)]) -> Pack {
        let mut text = String::new();
        let _ = flate2::read::GzDecoder::new(gz).read_to_string(&mut text);
        let (table, rest) = text.split_once("\n\n").unwrap_or(("", ""));
        let mut pack = Pack::default();
        for line in table.lines() {
            pack.add_shape(line);
        }
        let mut lines = rest.lines();
        let ids = lines.next().unwrap_or_default();
        let mut extra = extra.iter().peekable();
        let mut models: Vec<(usize, &str)> = Vec::new();
        let mut word = String::new();
        let digit = |c: char| (c as usize).saturating_sub('0' as usize);
        for (id, line) in ids.chars().zip(lines) {
            let mut chars = line.chars();
            let same = chars.next().map_or(0, digit);
            word.truncate(word.char_indices().nth(same).map_or(word.len(), |(i, _)| i));
            word.push_str(chars.as_str());
            while let Some((w, model)) = extra.next_if(|(w, _)| *w < word) {
                models.push((pack.ends.len(), model));
                pack.push(w, 0);
            }
            extra.next_if(|(w, _)| *w == word);
            pack.push(&word, digit(id) as u16);
        }
        for (w, model) in extra {
            models.push((pack.ends.len(), model));
            pack.push(w, 0);
        }
        for (at, model) in models {
            if let Some(i) = pack.find(model) {
                pack.shape[at] = pack.shape[i];
            }
        }
        pack
    }

    fn add_shape(&mut self, line: &str) {
        let mut parts = line.split(';');
        let tail = parts.next().unwrap_or_default();
        let known = self.tails.iter().position(|t| t == tail);
        let tail = known.unwrap_or_else(|| {
            self.tails.push(tail.to_string());
            self.tails.len() - 1
        }) as u16;
        let ends: Vec<(String, String)> =
            parts.filter_map(|p| p.split_once('=')).map(|(c, e)| (e.to_string(), c.to_string())).collect();
        for (end, _) in &ends {
            self.longest = self.longest.max(end.len());
            let tails = self.by_end.entry(end.clone()).or_default();
            if !tails.contains(&tail) {
                tails.push(tail);
            }
        }
        self.shapes.push(Shape { tail, ends });
    }

    fn push(&mut self, word: &str, shape: u16) {
        self.words.push_str(word);
        self.ends.push(self.words.len() as u32);
        self.shape.push(shape);
    }

    fn word(&self, i: usize) -> &str {
        let start = if i == 0 { 0 } else { self.ends[i - 1] as usize };
        &self.words[start..self.ends[i] as usize]
    }

    fn find(&self, word: &str) -> Option<usize> {
        self.find_joined(word, "")
    }

    /// Posto della forma base `stem` + `tail`.
    fn find_joined(&self, stem: &str, tail: &str) -> Option<usize> {
        let (mut low, mut high) = (0, self.ends.len());
        while low < high {
            let mid = (low + high) / 2;
            match self.word(mid).bytes().cmp(stem.bytes().chain(tail.bytes())) {
                std::cmp::Ordering::Equal => return Some(mid),
                std::cmp::Ordering::Less => low = mid + 1,
                std::cmp::Ordering::Greater => high = mid,
            }
        }
        None
    }

    /// Forme base di `form` con le celle in cui compare.
    fn lookup(&self, form: &str) -> Vec<(String, &str)> {
        let mut out = Vec::new();
        for cut in (0..=form.len()).rev().filter(|i| form.is_char_boundary(*i)) {
            if form.len() - cut > self.longest {
                break;
            }
            let (stem, end) = form.split_at(cut);
            let Some(tails) = self.by_end.get(end) else { continue };
            for tail in tails {
                let Some(i) = self.find_joined(stem, &self.tails[*tail as usize]) else { continue };
                let shape = &self.shapes[self.shape[i] as usize];
                if shape.tail != *tail {
                    continue;
                }
                if let Some((_, cells)) = shape.ends.iter().find(|(e, _)| e == end) {
                    out.push((self.word(i).to_string(), cells.as_str()));
                }
            }
        }
        out
    }
}

fn verb_pack() -> &'static Pack {
    static PACK: OnceLock<Pack> = OnceLock::new();
    PACK.get_or_init(|| {
        let mut extra: Vec<(String, &str)> = IT_ACTIONS
            .iter()
            .flat_map(|(_, list)| list.split_whitespace())
            .chain(IT_OTHER.split_whitespace())
            .map(|v| (v.to_string(), model_of(v)))
            .collect();
        extra.sort();
        extra.dedup_by(|a, b| a.0 == b.0);
        Pack::load(VERBS, &extra)
    })
}

fn noun_pack() -> &'static Pack {
    static PACK: OnceLock<Pack> = OnceLock::new();
    PACK.get_or_init(|| Pack::load(NOUNS, &[]))
}

fn adjective_pack() -> &'static Pack {
    static PACK: OnceLock<Pack> = OnceLock::new();
    PACK.get_or_init(|| Pack::load(ADJECTIVES, &[]))
}

/// Verbo di Morph-it! che si coniuga come `lemma`, per quelli che Morph-it! non ha.
fn model_of(lemma: &str) -> &'static str {
    if lemma.ends_with("scrivere") {
        "scrivere"
    } else if lemma.ends_with("ire") {
        "restituire"
    } else if lemma.ends_with("care") || lemma.ends_with("gare") {
        "applicare"
    } else if lemma.ends_with("iare") {
        "mangiare"
    } else {
        "lavorare"
    }
}

// ---------------------------------------------------------------------------------------------
// Classi d'azione
// ---------------------------------------------------------------------------------------------

const IT_ACTIONS: &[(Action, &str)] = &[
    (
        Action::Preserve,
        "mantenere conservare preservare lasciare tenere rispettare salvaguardare congelare \
     restare rimanere",
    ),
    (
        Action::Remove,
        "rimuovere eliminare cancellare togliere disinstallare svuotare droppare scartare buttare levare azzerare \
         sfoltire abbandonare dismettere",
    ),
    (
        Action::Add,
        "aggiungere installare inserire includere importare integrare creare introdurre implementare allegare \
         reinstallare generare definire dichiarare predisporre incorporare affiancare",
    ),
    (
        Action::Mutate,
        "modificare cambiare alterare riscrivere sovrascrivere sostituire toccare adattare aggiornare rifattorizzare \
         rinominare spostare convertire trasformare migrare correggere sistemare fixare riparare ristrutturare \
         semplificare ottimizzare migliorare estendere estrarre dividere unire riordinare spezzare ridurre aumentare \
         pulire ripulire bumpare revertare modularizzare centralizzare tipizzare parametrizzare accorciare snellire \
         rimpiazzare rivedere splittare ripristinare patchare aggiustare uniformare riorganizzare refattorizzare \
         modernizzare allineare upgradare downgradare invertire accorpare",
    ),
    (
        Action::Inspect,
        "analizzare spiegare descrivere diagnosticare controllare verificare elencare riassumere leggere esaminare \
         cercare trovare capire confrontare valutare identificare individuare guardare studiare revisionare \
         ispezionare investigare indagare debuggare dire illustrare osservare tracciare profilare",
    ),
    (
        Action::Emit,
        "restituire rispondere stampare mostrare formattare scrivere emettere loggare visualizzare ritornare \
         riportare printare renderizzare",
    ),
    (
        Action::Run,
        "eseguire lanciare avviare girare testare compilare riavviare rieseguire partire runnare buildare \
         rilanciare ricompilare",
    ),
    (
        Action::Skip,
        "saltare skippare disattivare disabilitare ignorare omettere sospendere tralasciare bypassare spegnere \
         escludere silenziare",
    ),
    (Action::Use, "usare utilizzare adottare impiegare sfruttare preferire riutilizzare riusare"),
    (
        Action::Deliver,
        "committare pushare mergiare rebasare squashare deployare rilasciare pubblicare consegnare taggare \
         releasare shippare",
    ),
];

/// Verbi del mestiere che Morph-it! non ha e che non entrano in una classe.
const IT_OTHER: &str = "mockare stashare forkare stubbare wrappare cachare parsare resettare serializzare \
     deserializzare benchmarkare triggerare fetchare streammare hardcodare cliccare switchare decommentare \
     abilitare validare downloadare uploadare customizzare swappare settare autocommittare catchare spinnare \
     linkare sanitizzare hashare throttlare debouncare paginare deduplicare containerizzare dockerizzare \
     backportare tokenizzare indicizzare denormalizzare loopare stylare embeddare lintare";

/// Verbi di Morph-it! che un prompt usa di continuo e che non entrano in una classe.
const IT_EVERYDAY: &str = "accadere accedere accettare aggiungere andare annullare appartenere applicare \
     approvare aprire archiviare arrivare aspettare assegnare assicurare associare attendere attivare avere \
     avviare avvisare bastare bisognare bloccare calcolare cambiare caricare cominciare commentare comparire \
     completare comunicare concordare condividere confermare configurare consentire contare contenere continuare \
     controllare convenire coprire corrispondere costare costruire crescere dare decidere dipendere discutere \
     diventare documentare domandare dovere duplicare entrare esistere esporre esportare essere evitare fallire \
     fare fermare filtrare finire fornire funzionare garantire gestire guidare impostare indicare inizializzare \
     iniziare inviare lavorare limitare mancare mandare mettere mostrare nascondere navigare occupare ordinare \
     ottenere parlare partecipare passare pensare perdere permettere piacere portare potere premere prendere \
     preparare prevedere procedere produrre proporre proteggere provare raccogliere raggiungere raggruppare \
     registrare rendere ricaricare ricevere richiamare richiedere riconoscere ricordare rifare rifiutare \
     rimandare rimanere ripetere riprendere riprodurre riprovare risolvere risultare riuscire rompere salvare \
     sapere sbagliare scadere scaricare scegliere scendere scorrere segnalare seguire selezionare sembrare \
     separare servire specificare stare succedere suggerire superare supporre supportare tagliare tenere \
     terminare tornare tradurre trasferire trattare uscire valere vedere venire volere votare";

/// Verbi di [`IT_EVERYDAY`] che nessuno mette all'imperativo in un prompt (`serve`, non `servi`).
const IT_STATES: &str = "accadere appartenere avere bastare bisognare comparire convenire corrispondere costare crescere \
     dipendere dovere esistere essere fallire funzionare mancare piacere potere riuscire risultare sapere sbagliare \
     scadere sembrare servire succedere valere venire volere";

/// Altre forme base dello stesso verbo, in quella usata nelle schede.
const IT_ALIASES: &[(&str, &str)] = &[
    ("autocommittare", "committare"),
    ("commitare", "committare"),
    ("deploiare", "deployare"),
    ("builddare", "buildare"),
    ("downloaddare", "downloadare"),
    ("forkkare", "forkare"),
    ("mockkare", "mockare"),
    ("uploaddare", "uploadare"),
    ("fixxare", "fixare"),
    ("mergeare", "mergiare"),
    ("puschare", "pushare"),
    ("refactorare", "refattorizzare"),
    ("refactorizzare", "refattorizzare"),
    ("rifattorizzare", "refattorizzare"),
    ("skipare", "skippare"),
    ("typare", "tipizzare"),
    ("tipare", "tipizzare"),
    ("velocizzare", "accelerare"),
];

const EN_ACTIONS: &[(Action, &str)] = &[
    (Action::Preserve, "keep maintain preserve retain leave respect freeze stay remain"),
    (
        Action::Remove,
        "remove delete drop erase strip uninstall purge prune eliminate discard clear unset abandon ditch",
    ),
    (
        Action::Add,
        "add install insert include append attach import introduce create implement generate define declare scaffold \
         prepend embed integrate reinstall",
    ),
    (
        Action::Mutate,
        "modify change alter rewrite replace substitute update edit touch adapt transform refactor rename move convert \
         migrate correct fix repair restructure simplify optimize optimise improve polish extend extract split unify reorder \
         reduce increase clean bump revert modularize centralize parametrize parameterize shorten patch upgrade \
         downgrade tweak adjust overwrite override restore port inline rework reorganize swap align invert",
    ),
    (
        Action::Inspect,
        "analyze analyse explain describe diagnose inspect verify check summarize summarise list review investigate \
         find look read search compare evaluate identify examine understand study audit debug profile trace assess \
         explore tell",
    ),
    (Action::Emit, "return respond reply print show display format output emit log write render report answer"),
    (Action::Run, "run execute launch start test build compile restart rerun invoke lint"),
    (Action::Skip, "skip disable ignore omit bypass suppress exclude silence mute"),
    (Action::Use, "use adopt employ leverage prefer utilize utilise reuse"),
    (
        Action::Deliver,
        "commit push merge rebase squash deploy release ship publish deliver tag amend cherry-pick force-push",
    ),
];

/// Verbi inglesi riconosciuti che non entrano in una classe.
const EN_OTHER: &str = "abort accept access achieve act activate adhere allow apply arrange ask assert assign assume \
     back batch be become begin belong benchmark bind block break bring bundle cache calculate call cancel capture \
     cast catch cause chain choose clone close coerce collapse collect combine come comment complete comply compose \
     compress compute concatenate configure confirm conform connect consider contain continue control copy count \
     cover crash crawl crop cut deal debounce decide decode decouple deduplicate delay deny depend deprecate design \
     detect determine develop dismiss do document download drag draw duplicate enable encode encrypt end enforce \
     enhance enqueue ensure enter escape establish estimate exist exit expand expect expire export expose fail fall \
     feel fetch fill filter finalize finish fit flag flatten flush focus fold follow force forget fork forward \
     gather get give go group grow guard guess handle hang happen hardcode hash have help hide highlight hoist hold \
     honor hook host hover hydrate increment index indicate infer inherit init initialize inject instantiate \
     intercept interpolate invalidate isolate iterate join jump kill know label lead learn let limit link listen \
     load localize lock loop lower make manage map mark match matter mean measure memoize mention minify minimize \
     mirror mix mock monitor mount narrow need normalize note notify obfuscate observe open order organize outline \
     own pack paginate parallelize parse pass paste pause perform persist pick pin pipe place plan play point poll \
     populate post prefix preload prepare press prettify prevent prioritize proceed process produce promote \
     propagate propose protect provide provision pull put query queue raise reach rearrange recalculate receive \
     recommend recompile recompute reconcile record recreate redirect redo refer reference refine reformat refresh \
     regenerate register reindex reject relax reload rely remember repeat reproduce require reset resize resolve \
     exceed surpass swallow leak favor \
     restrict retry revise revoke rewire roll rotate round route sanitize save say scale scan schedule scope scroll \
     see seed seem select send separate serialize serve set share shift shrink shuffle sign simulate sketch sleep \
     slow solve sort spawn specify speed spin stage standardize stash stick stop store stream stringify stub style \
     subclass submit subscribe succeed suggest support surface switch sync take talk target throttle throw tidy \
     toggle track translate transpile traverse trigger trim truncate trust try tune turn type unblock uncomment undo \
     unescape unlink unlock unmount unpack unwrap upload validate version view visit wait walk want warn watch \
     welcome whitelist wire work worry wrap zip";

/// Verbo e particella inglesi con un senso loro.
const EN_PHRASAL: &[(&str, &str, Action)] = &[
    ("back", "up", Action::Other),
    ("clean", "up", Action::Mutate),
    ("comment", "out", Action::Skip),
    ("get", "rid", Action::Remove),
    ("leave", "out", Action::Skip),
    ("look", "at", Action::Inspect),
    ("look", "into", Action::Inspect),
    ("opt", "for", Action::Use),
    ("rely", "on", Action::Use),
    ("roll", "back", Action::Mutate),
    ("roll", "out", Action::Deliver),
    ("set", "up", Action::Add),
    ("speed", "up", Action::Mutate),
    ("spin", "up", Action::Run),
    ("stick", "to", Action::Use),
    ("stick", "with", Action::Use),
    ("switch", "to", Action::Use),
    ("take", "out", Action::Remove),
    ("throw", "away", Action::Remove),
    ("turn", "off", Action::Skip),
    ("turn", "on", Action::Other),
];

/// Passato e participio irregolari, con la forma base.
const EN_IRREGULAR: &[(&str, &str)] = &[
    ("been", "be"),
    ("began", "begin"),
    ("begun", "begin"),
    ("bound", "bind"),
    ("broke", "break"),
    ("broken", "break"),
    ("brought", "bring"),
    ("built", "build"),
    ("came", "come"),
    ("caught", "catch"),
    ("chose", "choose"),
    ("chosen", "choose"),
    ("did", "do"),
    ("done", "do"),
    ("drawn", "draw"),
    ("drew", "draw"),
    ("fell", "fall"),
    ("felt", "feel"),
    ("forgot", "forget"),
    ("forgotten", "forget"),
    ("found", "find"),
    ("froze", "freeze"),
    ("frozen", "freeze"),
    ("gave", "give"),
    ("given", "give"),
    ("gone", "go"),
    ("got", "get"),
    ("grew", "grow"),
    ("grown", "grow"),
    ("held", "hold"),
    ("hid", "hide"),
    ("hidden", "hide"),
    ("kept", "keep"),
    ("knew", "know"),
    ("known", "know"),
    ("led", "lead"),
    ("left", "leave"),
    ("made", "make"),
    ("meant", "mean"),
    ("overridden", "override"),
    ("overrode", "override"),
    ("overwritten", "overwrite"),
    ("overwrote", "overwrite"),
    ("ran", "run"),
    ("rewritten", "rewrite"),
    ("rewrote", "rewrite"),
    ("said", "say"),
    ("saw", "see"),
    ("seen", "see"),
    ("sent", "send"),
    ("shown", "show"),
    ("shrank", "shrink"),
    ("shrunk", "shrink"),
    ("stuck", "stick"),
    ("taken", "take"),
    ("threw", "throw"),
    ("thrown", "throw"),
    ("told", "tell"),
    ("took", "take"),
    ("understood", "understand"),
    ("undid", "undo"),
    ("undone", "undo"),
    ("went", "go"),
    ("written", "write"),
    ("wrote", "write"),
];

/// Nomi di un'azione retti da un verbo generico (`fai il merge`, `do a commit`), o da soli in testa
/// a una richiesta (`refactor del parser`): nome, verbo italiano, verbo inglese.
const EVENTS: &[(&str, &str, &str)] = &[
    ("aggiornamento", "aggiornare", "update"),
    ("aggiunta", "aggiungere", "add"),
    ("analisi", "analizzare", "analyze"),
    ("build", "buildare", "build"),
    ("bump", "bumpare", "bump"),
    ("cambiamenti", "modificare", "change"),
    ("cambiamento", "modificare", "change"),
    ("changes", "modificare", "change"),
    ("cleanup", "ripulire", "clean"),
    ("commit", "committare", "commit"),
    ("commits", "committare", "commit"),
    ("controllo", "controllare", "check"),
    ("debug", "debuggare", "debug"),
    ("deploy", "deployare", "deploy"),
    ("deployment", "deployare", "deploy"),
    ("downgrade", "downgradare", "downgrade"),
    ("fix", "fixare", "fix"),
    ("logging", "loggare", "log"),
    ("merge", "mergiare", "merge"),
    ("modifica", "modificare", "change"),
    ("modifiche", "modificare", "change"),
    ("pulizia", "ripulire", "clean"),
    ("push", "pushare", "push"),
    ("rebase", "rebasare", "rebase"),
    ("refactor", "refattorizzare", "refactor"),
    ("refactoring", "refattorizzare", "refactor"),
    ("release", "rilasciare", "release"),
    ("rename", "rinominare", "rename"),
    ("review", "revisionare", "review"),
    ("riassunto", "riassumere", "summarize"),
    ("riepilogo", "riassumere", "summarize"),
    ("rilascio", "rilasciare", "release"),
    ("rimozione", "rimuovere", "remove"),
    ("rollback", "ripristinare", "revert"),
    ("squash", "squashare", "squash"),
    ("summary", "riassumere", "summarize"),
    ("upgrade", "upgradare", "upgrade"),
    ("use", "usare", "use"),
    ("uso", "usare", "use"),
    ("utilizzo", "usare", "use"),
    ("verifica", "verificare", "check"),
];

/// Nomi di tecnologie che il vocabolario del controllo ortografico non ha.
const TECH_NAMES: &str = "actix alembic angular ansible apache astro async-std axios axum babel bcrypt bootstrap bun \
     celery chai circleci cloudflare composer cypress datadog dioxus dotnet drizzle dynamodb elasticsearch \
     esbuild express fastapi fastify flask flutter gradle grpc helm hibernate htmx hyper jenkins jest jquery kafka \
     keycloak knex laravel lerna lodash mariadb memcached mongo mongodb mongoose nats nestjs nextjs nginx nuxt \
     okhttp openapi pandas pip pnpm poetry prisma prometheus pydantic rabbitmq rails rayon redux remix reqwest rollup \
     ruby ruff scala sentry sequelize smol spring sqlalchemy sqlx storybook stripe supabase swc swift symfony tauri \
     tokio trpc turbopack turborepo typeorm uvicorn vercel vitest vuex webpack winston yup zustand";

/// Strumenti e tecnologie fra i nomi del vocabolario tecnico: cose che si scelgono, non parti del
/// programma come `email`.
const TOOLS: &str = "docker eslint git github gitlab graphql java javascript kotlin kubernetes mysql next node npm oauth \
     postgres postgresql prettier python react redis regex rust sass sql sqlite svelte tailwind terraform typescript \
     vite vue yarn";

/// Altre tecnologie: servono a non prendere per un refuso un nome giusto (`postgrest` non è `postgres`).
const RARE_NAMES: &str = "aerospike ahash aider aiofiles aiohttp ajv alacritty algolia alpinejs amqp antd anthropic anyio \
     appium aqara arangodb argocd arrayvec artifactory askama assertj asyncio asyncpg autoprefixer \
     avalonia avro babylonjs bazel beautifulsoup bignumber bigquery bincode bindgen biome bitbucket \
     blazor bokeh boto buildah buildkite bullmq bulma bunx bytemuck caddy cbindgen certbot cffi \
     checkstyle chokidar chrono chumsky clickhouse clsx cobol cockroachdb codecov codemirror codepen \
     colima commitizen commitlint conda coredns cosmosdb couchbase couchdb cpython cratedb crossplane crossterm \
     cython cytoscape dagster dapr dashmap dask dateutil dayjs dbt deadpool dependabot detekt \
     devcontainer devspace dexie dgraph distroless dompurify dotenv dramatiq dremio duckdb dynatrace \
     echarts ecto egui ejs eks eleventy elysia embla esno etcd ethers eventlet execa fabricjs fargate \
     faunadb ffmpeg firebird firestore fluentd fluxcd flyctl formik fsharp fsnotify fullcalendar gensim \
     gevent gitea gke glfw gloo gomega gorm gpg gradio grafana greenlet greenplum groq gsap gson guice \
     gunicorn hapi haproxy hashbrown hasura haxe hbase headlessui hecs helmfile hikari hikaricp homebrew \
     hono hsqldb httpie huggingface idris immer indexmap indicatif indoc influxdb inkscape ioredis \
     ipython isort istio itertools jacoco jaeger jax jedis jfrog jimp jinja jmeter joblib joi jooq jotai \
     jsdom jsonnet jsonschema jsonwebtoken jss jupyter kaniko karpenter keda keras keydb kibana knip koa \
     koin konva kops kotest ktlint ktor kubectl kustomize kuzu kysely lancedb langchain langfuse \
     langgraph leptos lettre libuv lightgbm linkerd liquibase litellm llamaindex localstack logback \
     logrus loguru lombok lowdb lua luxon lxml mako mantine mapbox mapstruct markdownlint mathjax \
     matplotlib mediasoup mediatr meilisearch memchr memgraph micronaut miette mikroorm milvus mimalloc \
     minijinja minikube mithril mjml mkdocs mlflow mobx mockall mockgen mockito modbus mojo moka moshi \
     mqtt msal msbuild msgpack mssql msw mui mypy nagios nalgebra nanoid nanostores nativewind neovide \
     neovim netlify netty networkx newrelic ngrok nim nixos nltk nock nodemailer nodemon nom nox \
     nprogress nuget nunit nunjucks nvm nyc octokit okd okio okta ollama onnx opencv openfaas opengl \
     openpgp openpyxl openrouter opensearch openshift openssl opentelemetry opentofu opsgenie orbstack \
     orientdb orjson oxc oxlint pagerduty papaparse paramiko passlib pdfjs pdm petgraph pgadmin pgbouncer \
     pgvector phaser photoswipe pinecone pinia pipenv pixijs planetscale plotly plpgsql polars postcss \
     postgis postgrest posthog preact preline primeng prolog proptest prost psql psutil psycopg pulumi \
     purescript pycharm pycryptodome pygame pyinstaller pylint pymongo pymysql pyright pyspark pytorch \
     pyyaml pyzmq qdrant quarkus questdb quic qwen qwik radix raku rambda ramda ratatui raylib rcgen redb \
     rethinkdb rhai rimraf rkyv rmp rocksdb ropey rspack rspec rstest ruma runc rusqlite rustls rustup \
     rxjs saltstack sanic schemars scipy scrapy scylladb sdl seaborn serilog setuptools shiki sidekiq \
     signale signalr singlestore sinon skaffold sklearn slint slonik slotmap smallvec snabbdom socketio \
     solidjs solr sonarqube spacy splide splunk sqlc src ssms statsd strapi streamlit structlog stylelint \
     sumologic superstruct surrealdb swiftui swiper swr sybase sympy syntect systemjs tailwindcss talos \
     tanstack tantivy tarantool tarpc tcl teamcity tekton telegraf telepresence tensorflow teradata \
     terragrunt testcafe thanos thiserror threejs thymeleaf tidb timescaledb tinymce tippy tqdm traefik \
     trivy trybuild tsup tsyringe tungstenite turso twilio twingate typedoc typegoose typer typesense \
     typst uglify ujson umami unocss upstash ureq urql uvloop uwp uwsgi vaadin valgrind valibot valkey \
     valtio veevalidate velero verilog vhdl victoriametrics vitepress vitess vllm voltdb vuejs vuelidate \
     vuetify vueuse vulkan vultr wagmi walkdir wandb wasmtime weaviate webdriver webgpu weblogic \
     websphere webstorm werkzeug wezterm wgpu wildfly windicss winforms winit wireguard wiremock wouter \
     wpf xcode xgboost xshell xstate xunit yapf yargs yugabyte zabbix zerocopy zerolog zeromq zipkin";

/// Sigle, comandi e parole del mestiere che i dizionari non hanno e che non sono strumenti.
const TERMS: &str = "abac acl adr aks allowlist argc argparse args argv arn ascii asciidoc ast attrs avif awk \
     backfill backfills backoff backpressure bashrc bdd bff bitflags bitmask bitrate bom brotli browserslist btn \
     btree buf cachebusting camelcase captcha cdn cfg cgroup cherrypick chmod chown chroma cidr clientside \
     codemod codeowners configmap const coroutine cors cqrs cron crontab csr csrf cssom cte ctor cuda cuid \
     daemonset dao dataframe datasource datastore datepicker dbs ddd dedup deduplication demuxer denormalize \
     denormalized denylist deserializer deserializzazione dhcp dml dns dockerignore dotfile dotfiles dto dtor \
     ecr ecs editorconfig elb embeddings entrypoint envrc envs eol epoll errno eslintrc esm etag etl failover \
     falsy favicon ffi fifo finetuning formatter framerate fullstack gcs geojson gitattributes globbing \
     goroutine hashset hcl healthcheck heapdump hexdump hmac hsl httpx iam idempotency idempotente idempotenti \
     idempotenza ids idx imap indexeddb ipc isr iterable jdbc jitter jsconfig jsonb jwks keepalive keychain \
     keyframe keyring keystore kpi kubelet ldap leveldb lgtm libc lifo linkedlist liveness llm localstorage \
     logits lru marshaller memoization mfa minifier mtls muxer mvc mvp mvvm nav navbar navbars ndarray nfs nohup \
     noindex npmignore npmrc nullish nvmrc offboarding oidc okr olap oltp pascalcase paxos permalink pkce poc \
     pojo polyfill prettierrc procfile protobuf ptr pty pubsub pwa pwd querystring quickcheck rbac rds readonly \
     reflog req rerank retrocompatibile retrocompatibili retrocompatibilità rfc rgb rgba rsync saml \
     sanitizzazione scp scss sed serverside sessionstorage sftp sharding sigkill sigterm simd sla slo smb smtp \
     snackbar sns softmax sourcemap spinlock sqs src sse ssg sso ssr standup statefulset storypoint str struct \
     subnet subtree syscall systemd tabbar tcp tdd teardown tempfile tfvars tmpfs tokenization tokenizzazione \
     topbar totp transpiler trie truthy tsc tsconfig tsx ttl tty typecheck typings udp ulid untar upsert upserts \
     urlencode utc utils validatore validatori vec vimrc virtualenv vnode vpc vpn wcag wget wip wireframe xargs \
     xss zindex zstd";

/// Genere dei nomi stranieri che si usano in italiano e che Morph-it! non ha.
const LOAN_FEMININE: &str = "api app build cache cli demo dashboard feature gui home homepage issue label lib pipeline \
     pr preview pull query release repository sandbox suite toolbar ui url codebase dependency patch";
const LOAN_MASCULINE: &str = "backend backlog badge branch bug buffer bundle callback changelog client commit container \
     controller coverage crate debug deploy diff dropdown endpoint enum env fallback flag form framework frontend \
     handler hook host input json layout lint linter lock log logger merge middleware mock model modal output package \
     param parser payload plugin popup prompt push readme refactor refactoring render repo report retry router runtime \
     schema setup snapshot snippet sprint staging state store tag task template thread timeout token toast tooltip \
     trait type unwrap wrapper widget worker workflow workspace";

fn table(lists: &'static [(Action, &'static str)]) -> HashMap<&'static str, Action> {
    lists.iter().flat_map(|(action, list)| list.split_whitespace().map(|verb| (verb, *action))).collect()
}

fn it_actions() -> &'static HashMap<&'static str, Action> {
    static TABLE: OnceLock<HashMap<&'static str, Action>> = OnceLock::new();
    TABLE.get_or_init(|| table(IT_ACTIONS))
}

/// Verbi inglesi noti con la loro classe.
fn en_actions() -> &'static HashMap<&'static str, Action> {
    static TABLE: OnceLock<HashMap<&'static str, Action>> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut out = table(EN_ACTIONS);
        out.extend(EN_OTHER.split_whitespace().map(|verb| (verb, Action::Other)));
        out
    })
}

/// Classe dell'azione di un verbo all'infinito: prima nella lingua della frase, poi nell'altra.
/// [`Action::Other`] se il verbo non è fra quelli classificati.
pub fn action_of(lemma: &str, lang: Lang) -> Action {
    let lemma = canonical(lemma);
    let (first, second) = match lang {
        Lang::It => (it_actions(), en_actions()),
        Lang::En => (en_actions(), it_actions()),
    };
    if let Some(action) = lemma.split_once(' ').and_then(|(v, p)| phrasal(v, p)) {
        return action;
    }
    first.get(lemma).or_else(|| second.get(lemma)).copied().unwrap_or_default()
}

/// Vero per i verbi italiani che un prompt usa di continuo: quelli delle classi, del gergo e i più
/// comuni.
pub fn is_everyday(lemma: &str) -> bool {
    static VERBS: OnceLock<HashSet<&'static str>> = OnceLock::new();
    VERBS.get_or_init(|| everyday().collect()).contains(lemma)
}

fn everyday() -> impl Iterator<Item = &'static str> {
    it_actions().keys().copied().chain(IT_OTHER.split_whitespace()).chain(IT_EVERYDAY.split_whitespace())
}

/// Forme con cui comincia una richiesta: imperativo e infinito dei verbi di tutti i giorni, in italiano
/// anche con i pronomi attaccati (`spiegami`, `aggiornalo`).
pub fn orders(lang: Lang) -> &'static [String] {
    static FORMS: OnceLock<[Vec<String>; 2]> = OnceLock::new();
    &FORMS.get_or_init(|| {
        let english = en_actions().keys().map(|v| v.to_string()).collect();
        let orders = everyday().filter(|v| !is_state(v));
        let mut italian: Vec<String> = orders.flat_map(order_forms).collect();
        for (alias, _) in IT_ALIASES {
            italian.extend([alias.to_string(), alias[..alias.len() - 2].to_string()]);
        }
        italian.extend("dimmi dammi fammi facci fallo falla falli falle dillo".split_whitespace().map(str::to_string));
        [italian, english]
    })[usize::from(lang == Lang::En)]
}

/// Vero per i verbi che descrivono e non ordinano (`servire`, `esistere`).
pub fn is_state(lemma: &str) -> bool {
    IT_STATES.split_whitespace().any(|v| v == lemma)
}

/// Forme dei verbi di tutti i giorni, tranne passato e futuro.
pub fn verb_forms(lang: Lang) -> Vec<String> {
    if lang == Lang::En {
        let base = en_actions().keys().flat_map(|v| [v.to_string(), format!("{v}s")]);
        return base.chain(EN_IRREGULAR.iter().map(|(form, _)| form.to_string())).collect();
    }
    let pack = verb_pack();
    let verbs = everyday().filter_map(|v| Some((v, &pack.shapes[pack.shape[pack.find(v)?] as usize])));
    let forms = verbs.flat_map(|(v, shape)| {
        let stem = v.strip_suffix(pack.tails[shape.tail as usize].as_str()).unwrap_or(v);
        let present = shape.ends.iter().filter(|(_, cells)| cells.contains(|c| !matches!(c, 'f' | 'u')));
        present.map(move |(end, _)| format!("{stem}{end}"))
    });
    forms.collect()
}

fn order_forms(lemma: &str) -> Vec<String> {
    let pack = verb_pack();
    let Some(i) = pack.find(lemma) else { return Vec::new() };
    let shape = &pack.shapes[pack.shape[i] as usize];
    let stem = lemma.strip_suffix(pack.tails[shape.tail as usize].as_str()).unwrap_or(lemma);
    let hosts = shape.ends.iter().filter(|(_, cells)| cells.contains(['I', 'm'])).flat_map(|(end, cells)| {
        let form = format!("{stem}{end}");
        // `modificare` perde la `e` davanti al pronome.
        let host = if cells.contains('I') { form.trim_end_matches('e').to_string() } else { form.clone() };
        let bound = ["lo", "la", "li", "le", "mi", "ne"].map(|c| format!("{host}{c}"));
        [form].into_iter().chain(bound)
    });
    hosts.collect()
}

/// Forma base usata nelle schede: le varianti del gergo (`refactorare`, `mergeare`) diventano una.
pub fn canonical(lemma: &str) -> &str {
    IT_ALIASES.iter().find(|(from, _)| *from == lemma).map_or(lemma, |(_, to)| to)
}

/// Classe di un verbo inglese con la particella che ne cambia il senso (`turn off`), se è noto.
pub fn phrasal(verb: &str, particle: &str) -> Option<Action> {
    EN_PHRASAL.iter().find(|(v, p, _)| *v == verb && *p == particle).map(|(_, _, a)| *a)
}

/// Verbo di un nome d'azione: `merge` → `mergiare` in una frase italiana, `merge` in una inglese.
pub fn event_verb(noun: &str, lang: Lang) -> Option<&'static str> {
    EVENTS.iter().find(|(n, _, _)| *n == noun).map(|(_, it, en)| if lang == Lang::It { *it } else { *en })
}

// ---------------------------------------------------------------------------------------------
// Verbi
// ---------------------------------------------------------------------------------------------

/// Letture verbali italiane di una parola in minuscolo, senza pronomi attaccati.
pub fn italian_verbs(form: &str) -> Vec<VerbForm> {
    let mut out: Vec<VerbForm> = Vec::new();
    let mut add = |lemma: &str, forms: Forms| {
        let lemma = canonical(lemma);
        match out.iter_mut().find(|v| v.lemma == lemma) {
            Some(v) => v.forms = v.forms.with(forms),
            None => out.push(VerbForm { lemma: lemma.to_string(), forms }),
        }
    };
    for (lemma, cells) in verb_pack().lookup(form) {
        add(&lemma, cells.chars().map(Forms::of_cell).fold(Forms::default(), Forms::with));
    }
    // Le varianti del gergo seguono la prima coniugazione.
    for (alias, _) in IT_ALIASES {
        let forms = match form.strip_prefix(&alias[..alias.len() - 3]) {
            Some("are") => Forms::INFINITIVE,
            Some("a") => Forms::IMPERATIVE.with(Forms::THIRD),
            Some("ate") => Forms::IMPERATIVE.with(Forms::PARTICIPLE),
            Some("o") => Forms::FIRST,
            Some("i") => Forms::SECOND.with(Forms::SUBJUNCTIVE),
            Some("iamo") => Forms::WE,
            Some("ano") => Forms::THIRD,
            Some("ando") => Forms::GERUND,
            Some("ato" | "ata" | "ati") => Forms::PARTICIPLE,
            _ => continue,
        };
        add(alias, forms);
    }
    if out.is_empty() {
        // Congiuntivo imperfetto, che le tabelle non hanno: `vorrei che i test passassero`.
        for (end, base) in [("asse", "are"), ("esse", "ere"), ("isse", "ire")] {
            let stem = form.strip_suffix("ro").unwrap_or(form).strip_suffix(end);
            if let Some(lemma) = stem.map(|s| format!("{s}{base}")).filter(|v| verb_pack().find(v).is_some()) {
                out.push(VerbForm { lemma, forms: Forms::SUBJUNCTIVE });
            }
        }
    }
    out
}

/// Pronomi che si attaccano al verbo, dai più lunghi: forma scritta e pronome oggetto (vuoto se
/// non ce n'è uno).
const CLITICS: &[(&str, &str)] = &[
    ("glielo", "lo"),
    ("gliela", "la"),
    ("glieli", "li"),
    ("gliele", "le"),
    ("gliene", "ne"),
    ("melo", "lo"),
    ("mela", "la"),
    ("meli", "li"),
    ("mele", "le"),
    ("mene", "ne"),
    ("telo", "lo"),
    ("tela", "la"),
    ("teli", "li"),
    ("tele", "le"),
    ("celo", "lo"),
    ("cela", "la"),
    ("celi", "li"),
    ("cele", "le"),
    ("cene", "ne"),
    ("gli", ""),
    ("lo", "lo"),
    ("la", "la"),
    ("li", "li"),
    ("le", "le"),
    ("ne", "ne"),
    ("mi", ""),
    ("ti", ""),
    ("ci", ""),
    ("vi", ""),
    ("si", ""),
];

/// Imperativi di una sillaba: il pronome raddoppia la consonante (`fallo`, `dimmi`).
const SHORT_IMPERATIVES: &[(&str, &str)] =
    &[("fa", "fare"), ("da", "dare"), ("di", "dire"), ("sta", "stare"), ("va", "andare")];

/// Genere e numero di un pronome oggetto italiano.
pub fn clitic_agreement(form: &str) -> (Gender, Number) {
    match form {
        "lo" => (Gender::Masc, Number::Sing),
        "la" => (Gender::Fem, Number::Sing),
        "li" => (Gender::Masc, Number::Plur),
        "le" => (Gender::Fem, Number::Plur),
        _ => (Gender::Unknown, Number::Unknown),
    }
}

/// Verbo con i pronomi attaccati: `mantienila` → `mantenere` e `la`, `modificarlo` → `modificare` e
/// `lo`. Senza pronome oggetto (`dimmi`, `assicurarsi`) il secondo valore è `None`.
pub fn split_enclitic(form: &str) -> Option<(VerbForm, Option<Enclitic>)> {
    CLITICS.iter().find_map(|(written, object)| {
        let verb = host_verb(form.strip_suffix(written)?, written)?;
        let object = (!object.is_empty()).then(|| {
            let (gender, number) = clitic_agreement(object);
            Enclitic { at: form.len() - object.len(), form: object, gender, number }
        });
        Some((verb, object))
    })
}

/// Verbo che resta tolto il pronome: infinito troncato, imperativo o gerundio.
fn host_verb(host: &str, clitic: &str) -> Option<VerbForm> {
    if host.len() < 2 {
        return None;
    }
    if let Some(base) = host.strip_suffix(clitic.chars().next()?)
        && let Some((_, lemma)) = SHORT_IMPERATIVES.iter().find(|(b, _)| *b == base)
    {
        return Some(VerbForm { lemma: lemma.to_string(), forms: Forms::IMPERATIVE });
    }
    if host.ends_with('r') {
        return [format!("{host}e"), format!("{host}re")].iter().find_map(|whole| {
            let v = italian_verbs(whole).into_iter().find(|v| v.forms.has(Forms::INFINITIVE))?;
            Some(VerbForm { lemma: v.lemma, forms: Forms::INFINITIVE })
        });
    }
    italian_verbs(host).into_iter().find_map(|v| {
        // `usiamolo` esorta come un imperativo.
        let kept = [Forms::IMPERATIVE, Forms::GERUND, Forms::WE].into_iter().find(|f| v.forms.has(*f))?;
        Some(VerbForm { lemma: v.lemma, forms: kept })
    })
}

/// Lettura di una forma verbale inglese, in minuscolo.
pub fn english_verb(form: &str) -> Option<VerbForm> {
    let known = |w: &str| en_actions().get_key_value(w).map(|(k, _)| k.to_string());
    let found = |lemma: String, forms: Forms| Some(VerbForm { lemma, forms });
    if let Some(lemma) = known(form) {
        return found(lemma, Forms::IMPERATIVE.with(Forms::INFINITIVE));
    }
    let past = Forms::PAST.with(Forms::PARTICIPLE);
    if let Some((_, base)) = EN_IRREGULAR.iter().find(|(f, _)| *f == form) {
        return found(base.to_string(), past);
    }
    // Radice di una forma con desinenza: com'è, con la `e` caduta, con la consonante doppia.
    let base = |stem: &str| -> Option<String> {
        let doubled = || {
            let mut chars = stem.chars().rev();
            let last = chars.next()?;
            (chars.next() == Some(last)).then(|| known(&stem[..stem.len() - last.len_utf8()]))?
        };
        known(stem).or_else(|| known(&format!("{stem}e"))).or_else(doubled)
    };
    if let Some(stem) = form.strip_suffix("ing") {
        return found(base(stem)?, Forms::GERUND);
    }
    if let Some(stem) = form.strip_suffix("ied") {
        return found(known(&format!("{stem}y"))?, past);
    }
    if let Some(stem) = form.strip_suffix("ed") {
        return found(base(stem)?, past);
    }
    if let Some(stem) = form.strip_suffix("ies") {
        return found(known(&format!("{stem}y"))?, Forms::THIRD);
    }
    match form {
        "has" => return found("have".into(), Forms::THIRD),
        "is" => return found("be".into(), Forms::THIRD),
        _ => {}
    }
    let stem = form.strip_suffix('s')?;
    found(known(stem).or_else(|| known(stem.strip_suffix('e')?))?, Forms::THIRD)
}

// ---------------------------------------------------------------------------------------------
// Nomi e aggettivi
// ---------------------------------------------------------------------------------------------

/// Letture di `form` come nome italiano: forma base, genere e numero.
pub fn italian_nouns(form: &str) -> Vec<(String, Gender, Number)> {
    let mut out: Vec<(String, Gender, Number)> = Vec::new();
    for (lemma, cells) in noun_pack().lookup(form) {
        for cell in cells.chars() {
            let (gender, number) = match cell {
                'a' => (Gender::Masc, Number::Sing),
                'b' => (Gender::Masc, Number::Plur),
                'c' => (Gender::Fem, Number::Sing),
                _ => (Gender::Fem, Number::Plur),
            };
            out.push((lemma.clone(), gender, number));
        }
    }
    out
}

/// Forma base di un aggettivo italiano (anche participio): `pubbliche` → `pubblico`.
pub fn italian_adjective(form: &str) -> Option<String> {
    if let Some((lemma, _)) = adjective_pack().lookup(form).into_iter().next() {
        return Some(lemma);
    }
    let participle = verb_pack().lookup(form).iter().any(|(_, cells)| cells.contains('p'));
    let stem = form.strip_suffix(['a', 'e', 'i', 'o'])?;
    participle.then(|| format!("{stem}o"))
}

/// Genere e numero che un articolo, o una preposizione articolata, chiede al nome.
pub fn article_agreement(article: &str) -> (Gender, Number) {
    match article {
        "il" | "lo" | "un" | "uno" | "del" | "dello" | "al" | "allo" | "dal" | "dallo" | "nel" | "nello" | "sul"
        | "sullo" | "questo" | "quel" => (Gender::Masc, Number::Sing),
        "la" | "una" | "della" | "alla" | "dalla" | "nella" | "sulla" | "questa" | "quella" => {
            (Gender::Fem, Number::Sing)
        }
        "i" | "gli" | "dei" | "degli" | "ai" | "agli" | "dai" | "dagli" | "nei" | "negli" | "sui" | "sugli"
        | "questi" | "quei" => (Gender::Masc, Number::Plur),
        "le" | "delle" | "alle" | "dalle" | "nelle" | "sulle" | "queste" | "quelle" => (Gender::Fem, Number::Plur),
        _ => (Gender::Unknown, Number::Unknown),
    }
}

/// Nome con una forma sola per singolare e plurale: `il test`, `i test`.
pub fn is_invariable(word: &str) -> bool {
    let singular = english_singular(word);
    let loan = |list: &str| list.split_whitespace().any(|w| w == word || w == singular);
    loan(LOAN_FEMININE)
        || loan(LOAN_MASCULINE)
        || matches!(noun_agreement(word), (Gender::Masc | Gender::Fem, Number::Unknown))
}

/// Genere e numero di un nome: vuoti se la forma vale per più letture (`città`, `test`) o non è
/// nota. Per i nomi stranieri il genere con cui si usano in italiano.
pub fn noun_agreement(form: &str) -> (Gender, Number) {
    let form = form.to_lowercase();
    let singular = english_singular(&form);
    let loan = |list: &str| list.split_whitespace().any(|w| w == form || w == singular);
    let plural = if singular == form { Number::Unknown } else { Number::Plur };
    if loan(LOAN_FEMININE) {
        return (Gender::Fem, plural);
    }
    if loan(LOAN_MASCULINE) {
        return (Gender::Masc, plural);
    }
    let found = italian_nouns(&form);
    let Some((_, gender, number)) = found.first() else { return (Gender::Unknown, Number::Unknown) };
    let gender = if found.iter().all(|f| f.1 == *gender) { *gender } else { Gender::Unknown };
    let number = if found.iter().all(|f| f.2 == *number) { *number } else { Number::Unknown };
    (gender, number)
}

/// Forma base di un nome, in minuscolo, nella lingua in cui è scritto; `gender` (dall'articolo)
/// sceglie fra due nomi con la stessa forma. Le parole del mestiere restano come sono (`api` non
/// diventa `ape`), al singolare se il plurale è inglese.
pub fn noun_lemma(form: &str, lang: Lang, gender: Gender) -> String {
    let singular = english_singular(form);
    if is_tech_name(&singular) {
        return singular;
    }
    if is_tech_name(form) {
        return form.to_string();
    }
    let found = italian_nouns(form);
    if lang == Lang::En && (found.is_empty() || spell_lang::language_weight(form, false, false) <= 0) {
        return singular;
    }
    let agrees = |f: &&(String, Gender, Number)| gender == Gender::Unknown || f.1 == gender;
    let best =
        found.iter().filter(agrees).find(|f| f.0 == form).or_else(|| found.iter().find(agrees)).or(found.first());
    best.map(|f| f.0.clone()).or_else(|| italian_adjective(form)).unwrap_or(singular)
}

/// Singolare di un nome inglese; la parola com'è se non è un plurale regolare.
pub fn english_singular(form: &str) -> String {
    const SAME: &[&str] = &[
        "alias",
        "always",
        "atlas",
        "aws",
        "bias",
        "canvas",
        "class",
        "cors",
        "gas",
        "https",
        "ios",
        "jenkins",
        "kubernetes",
        "macos",
        "nats",
        "news",
        "postgres",
        "rails",
        "sass",
        "series",
        "windows",
        "yes",
    ];
    // `date-fns`: una sigla dopo il trattino non è un plurale.
    let initials = form.rsplit_once('-').is_some_and(|(_, last)| last.len() < 4);
    if form.len() < 4 || initials || SAME.contains(&form) || !form.is_ascii() {
        return form.to_string();
    }
    if let Some(stem) = form.strip_suffix("ies").filter(|s| s.len() > 1) {
        return format!("{stem}y");
    }
    if ["sses", "xes", "ches", "shes"].iter().any(|end| form.ends_with(end)) {
        return form[..form.len() - 2].to_string();
    }
    match form.strip_suffix('s') {
        // `apis`, `emojis`.
        Some(stem) if !stem.ends_with(['s', 'u', 'i']) || is_tech_name(stem) => stem.to_string(),
        _ => form.to_string(),
    }
}

/// Nome del mestiere: vocabolario tecnico del controllo ortografico, tecnologia o sigla nota.
pub fn is_tech_name(word: &str) -> bool {
    static NAMES: OnceLock<HashSet<&'static str>> = OnceLock::new();
    spell_lang::is_technical(word)
        || is_tool(word)
        || NAMES.get_or_init(|| TERMS.split_whitespace().collect()).contains(word)
}

/// Librerie, linguaggi e servizi più usati: quelli che si riconoscono anche scritti male.
pub fn tools() -> impl Iterator<Item = &'static str> {
    TECH_NAMES.split_whitespace().chain(TOOLS.split_whitespace())
}

/// Vero per una libreria, un linguaggio o un servizio che si può scegliere di usare o no.
pub fn is_tool(word: &str) -> bool {
    static NAMES: OnceLock<HashSet<&'static str>> = OnceLock::new();
    NAMES.get_or_init(|| tools().chain(RARE_NAMES.split_whitespace()).collect()).contains(word)
}

/// Vero se la parola, in minuscolo, è un verbo, un nome o un aggettivo di questo lessico: non è un
/// refuso, e non serve chiederla ai dizionari.
pub fn knows(word: &str) -> bool {
    is_tech_name(word) || knows_italian(word) || english_verb(word).is_some()
}

/// Vero se la parola è un verbo (anche con i pronomi attaccati), un nome o un aggettivo italiano.
pub fn knows_italian(word: &str) -> bool {
    !noun_pack().lookup(word).is_empty()
        || !italian_verbs(word).is_empty()
        || !adjective_pack().lookup(word).is_empty()
        || split_enclitic(word).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lemmas(form: &str, forms: Forms) -> Vec<String> {
        italian_verbs(form).into_iter().filter(|v| v.forms.has(forms)).map(|v| v.lemma).collect()
    }

    #[test]
    fn italian_forms_lead_to_their_infinitive() {
        for (form, lemma) in [
            ("restituisci", "restituire"),
            ("aggiungi", "aggiungere"),
            ("correggi", "correggere"),
            ("mantieni", "mantenere"),
            ("modificate", "modificare"),
            ("scrivi", "scrivere"),
            ("togli", "togliere"),
            ("riscrivi", "riscrivere"),
            ("spiega", "spiegare"),
        ] {
            assert_eq!(lemmas(form, Forms::IMPERATIVE), [lemma], "{form}");
        }
        assert_eq!(lemmas("restituisce", Forms::THIRD), ["restituire"]);
        assert_eq!(lemmas("esiste", Forms::THIRD), ["esistere"]);
        assert_eq!(lemmas("riducendo", Forms::GERUND), ["ridurre"]);
        assert_eq!(lemmas("usiamo", Forms::WE), ["usare"]);
        assert!(lemmas("modifica", Forms::THIRD).contains(&"modificare".to_string()));
        assert!(italian_verbs("tavolo").iter().all(|v| !v.forms.has(Forms::IMPERATIVE)));
    }

    #[test]
    fn jargon_verbs_are_conjugated_and_have_one_name() {
        for (form, lemma) in [
            ("committa", "committare"),
            ("pusha", "pushare"),
            ("mergia", "mergiare"),
            ("mergiate", "mergiare"),
            ("rebasa", "rebasare"),
            ("squasha", "squashare"),
            ("skippa", "skippare"),
            ("deploya", "deployare"),
            ("logga", "loggare"),
            ("fixa", "fixare"),
            ("rinomina", "rinominare"),
            ("refactora", "refattorizzare"),
            ("refactorizza", "refattorizzare"),
            ("rifattorizza", "refattorizzare"),
            ("disabilita", "disabilitare"),
            ("sovrascrivi", "sovrascrivere"),
            ("bumpa", "bumpare"),
            ("reverta", "revertare"),
            ("formatta", "formattare"),
        ] {
            assert_eq!(lemmas(form, Forms::IMPERATIVE), [lemma], "{form}");
        }
        assert_eq!(lemmas("logghi", Forms::SUBJUNCTIVE), ["loggare"]);
        assert_eq!(lemmas("committato", Forms::PARTICIPLE), ["committare"]);
    }

    #[test]
    fn attached_pronouns_are_split_from_the_verb() {
        let split = |w: &str| split_enclitic(w).map(|(v, c)| (v.lemma, v.forms, c.map(|c| (c.form, c.at))));
        assert_eq!(split("mantienila"), Some(("mantenere".into(), Forms::IMPERATIVE, Some(("la", 8)))));
        assert_eq!(split("correggila"), Some(("correggere".into(), Forms::IMPERATIVE, Some(("la", 8)))));
        assert_eq!(split("modificarlo"), Some(("modificare".into(), Forms::INFINITIVE, Some(("lo", 9)))));
        assert_eq!(split("usale"), Some(("usare".into(), Forms::IMPERATIVE, Some(("le", 3)))));
        assert_eq!(split("ridurli"), Some(("ridurre".into(), Forms::INFINITIVE, Some(("li", 5)))));
        assert_eq!(split("fallo"), Some(("fare".into(), Forms::IMPERATIVE, Some(("lo", 3)))));
        assert_eq!(split("dimmi"), Some(("dire".into(), Forms::IMPERATIVE, None)));
        assert_eq!(split("spiegami"), Some(("spiegare".into(), Forms::IMPERATIVE, None)));
        assert_eq!(split("skippali"), Some(("skippare".into(), Forms::IMPERATIVE, Some(("li", 6)))));
        assert_eq!(split("tabella"), None);
        assert_eq!(split("parola"), None);
    }

    #[test]
    fn english_forms_lead_to_their_base() {
        let base = |w: &str| english_verb(w).map(|v| v.lemma);
        for (form, lemma) in [
            ("install", "install"),
            ("adding", "add"),
            ("using", "use"),
            ("running", "run"),
            ("returns", "return"),
            ("pushes", "push"),
            ("modified", "modify"),
            ("committed", "commit"),
            ("wrote", "write"),
            ("fails", "fail"),
        ] {
            assert_eq!(base(form).as_deref(), Some(lemma), "{form}");
        }
        assert_eq!(base("parser"), None);
        assert!(english_verb("fix").unwrap().forms.has(Forms::IMPERATIVE));
        assert!(!english_verb("fixed").unwrap().forms.has(Forms::IMPERATIVE));
    }

    #[test]
    fn verbs_have_an_action_class_in_both_languages() {
        for (lemma, action) in [
            ("modificare", Action::Mutate),
            ("mantenere", Action::Preserve),
            ("installare", Action::Add),
            ("skippare", Action::Skip),
            ("mergiare", Action::Deliver),
            ("refactorare", Action::Mutate),
            ("restituire", Action::Emit),
            ("lanciare", Action::Run),
            ("usare", Action::Use),
            ("spiegare", Action::Inspect),
            ("rimuovere", Action::Remove),
            ("dormire", Action::Other),
        ] {
            assert_eq!(action_of(lemma, Lang::It), action, "{lemma}");
        }
        assert_eq!(action_of("rename", Lang::En), Action::Mutate);
        assert_eq!(action_of("skip", Lang::It), Action::Skip, "verbo inglese in una frase italiana");
        assert_eq!(action_of("turn off", Lang::En), Action::Skip);
        assert_eq!(event_verb("merge", Lang::It), Some("mergiare"));
    }

    #[test]
    fn nouns_have_gender_number_and_a_base_form() {
        assert_eq!(noun_agreement("firma"), (Gender::Fem, Number::Sing));
        assert_eq!(noun_agreement("dipendenze"), (Gender::Fem, Number::Plur));
        assert_eq!(noun_agreement("ordini"), (Gender::Masc, Number::Plur));
        assert_eq!(noun_agreement("test"), (Gender::Masc, Number::Unknown));
        assert_eq!(noun_agreement("query"), (Gender::Fem, Number::Unknown));
        assert_eq!(noun_agreement("zzz"), (Gender::Unknown, Number::Unknown));
        let lemma = |w: &str| noun_lemma(w, Lang::It, Gender::Unknown);
        assert_eq!(lemma("dipendenze"), "dipendenza");
        assert_eq!(lemma("risposte"), "risposta");
        assert_eq!(lemma("api"), "api", "una sigla del mestiere non è un plurale");
        assert_eq!(lemma("file"), "file");
        assert_eq!(lemma("endpoints"), "endpoint");
        assert_eq!(noun_lemma("dependencies", Lang::En, Gender::Unknown), "dependency");
        assert_eq!(noun_lemma("tests", Lang::En, Gender::Unknown), "test");
        assert_eq!(noun_lemma("classes", Lang::En, Gender::Unknown), "class");
        assert_eq!(italian_adjective("pubbliche").as_deref(), Some("pubblico"));
        assert_eq!(italian_adjective("esterna").as_deref(), Some("esterno"));
    }

    #[test]
    fn tables_are_consistent() {
        for lists in [IT_ACTIONS, EN_ACTIONS, &[(Action::Other, EN_OTHER)]] {
            let mut seen: Vec<&str> = lists.iter().flat_map(|(_, l)| l.split_whitespace()).collect();
            let all = seen.len();
            seen.sort_unstable();
            seen.dedup();
            assert_eq!(seen.len(), all, "un verbo sta in una classe sola");
        }
        assert!(EN_OTHER.split_whitespace().all(|v| !table(EN_ACTIONS).contains_key(v)));
        for (_, it, en) in EVENTS {
            assert!(it_actions().contains_key(it) && en_actions().contains_key(en), "{it} {en}");
        }
        assert!(IT_ALIASES.iter().all(|(from, _)| from.ends_with("are")));
        for model in ["scrivere", "restituire", "applicare", "mangiare", "lavorare"] {
            assert!(verb_pack().find(model).is_some(), "{model}");
        }
    }

    #[test]
    fn known_words_are_not_typos() {
        for w in ["skippa", "tokio", "vitest", "restituisci", "mantienila", "dipendenze", "refactoring", "installs"] {
            assert!(knows(w), "{w}");
        }
        for w in ["tocare", "aggiugnere", "dipendeze", "libreira"] {
            assert!(!knows(w), "{w}");
        }
    }
}
