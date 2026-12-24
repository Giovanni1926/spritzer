//! Tecnologie che si escludono: di solito un progetto ne sceglie una per gruppo.
//!
//! Nominare una tecnologia non basta: conta solo dove la proposizione la sceglie («usa», «in
//! Rust», «con Playwright») o la esclude («non», «invece di»).

use std::ops::Range;
use std::sync::OnceLock;

use super::super::cards::{Claim, Fact, Policy};
use super::super::{Action, ClauseKind, Force};
use super::pattern::Phrases;
use super::Reading;

struct Group {
    axis: &'static str,
    /// [`Policy::Single`]: un progetto ne usa una sola. [`Policy::Thing`]: possono stare insieme su
    /// cose diverse.
    policy: Policy,
    /// Librerie da installare: vanno contro «nessuna libreria».
    library: bool,
    /// Nomi del gruppo, che non dicono di che cosa si parla.
    nouns: &'static [&'static str],
    /// Il gruppo intero, da vietare: «niente ORM».
    family: &'static str,
    values: &'static [(&'static str, &'static str)],
}

const fn single(axis: &'static str, nouns: &'static [&'static str], family: &'static str, values: &'static [(&'static str, &'static str)]) -> Group {
    Group { axis, policy: Policy::Single, library: false, nouns, family, values }
}

const fn library(axis: &'static str, nouns: &'static [&'static str], family: &'static str, values: &'static [(&'static str, &'static str)]) -> Group {
    Group { axis, policy: Policy::Single, library: true, nouns, family, values }
}

const fn thing(axis: &'static str, nouns: &'static [&'static str], family: &'static str, values: &'static [(&'static str, &'static str)]) -> Group {
    Group { axis, policy: Policy::Thing, library: false, nouns, family, values }
}

const GROUPS: &[Group] = &[
    library("runtime", &["runtime", "async", "executor", "asincrono"], "", &[
        ("tokio", "tokio"),
        ("async-std", "async-std | async_std"),
        ("smol", "smol"),
        ("embassy", "embassy"),
    ]),
    single("pacchetti", &["pacchetto", "dipendenza", "package", "manager", "gestore", "tutto", "lockfile", "node", "installazione", "script"], "", &[
        ("npm", "npm | npx | package-lock.json"),
        ("pnpm", "pnpm | pnpx | pnpm-lock.yaml"),
        ("yarn", "yarn | yarn.lock"),
        ("bun", "bun | bunx | bun.lockb"),
    ]),
    single("pacchetti python", &["pacchetto", "dipendenza", "package", "manager", "gestore", "ambiente", "virtuale", "python"], "", &[
        ("pip", "pip | requirements.txt"),
        ("poetry", "poetry"),
        ("uv", "uv"),
        ("pipenv", "pipenv | pipfile"),
        ("conda", "conda | mamba"),
    ]),
    single("build java", &["build", "java", "kotlin"], "", &[("maven", "maven | mvn | pom.xml"), ("gradle", "gradle | gradlew | build.gradle | build.gradle.kts")]),
    library("test js", &["test", "unitario", "runner", "framework", "testing", "componente", "unit"], "", &[
        ("jest", "jest"),
        ("vitest", "vitest"),
        ("mocha", "mocha"),
        ("jasmine", "jasmine"),
        ("ava", "ava"),
    ]),
    library("test python", &["test", "unitario", "runner", "framework", "testing", "unit"], "", &[("pytest", "pytest"), ("unittest", "unittest"), ("nose", "nose | nose2")]),
    library("test java", &["test", "unitario", "framework", "testing", "unit"], "", &[("junit", "junit | junit5 | junit4"), ("testng", "testng"), ("spock", "spock")]),
    library("test e2e", &["test", "e2e", "end-to-end", "browser", "framework", "testing", "automazione", "suite"], "", &[
        ("playwright", "playwright"),
        ("cypress", "cypress"),
        ("selenium", "selenium | webdriver"),
        ("puppeteer", "puppeteer"),
        ("testcafe", "testcafe"),
        ("detox", "detox"),
        ("maestro", "maestro"),
        ("appium", "appium"),
    ]),
    thing("api", &["api", "endpoint", "interfaccia", "protocollo", "comunicazione", "servizio", "dato", "client", "stile"], "", &[
        ("rest", "rest api/apis/endpoint/endpoints/only | restful | api/apis/endpoint/endpoints/solo/only/in/via/con/un/a/over/usa/use/through/interfaccia/essere/be/servizio/servizi rest"),
        ("graphql", "graphql"),
        ("grpc", "grpc | g-rpc | protobuf"),
        ("soap", "soap"),
        ("trpc", "trpc"),
        ("websocket", "websocket | websockets | socket.io"),
        ("polling", "polling | long polling"),
        ("sse", "sse | server-sent events"),
    ]),
    thing("database", &["database", "dato", "archivio", "storage", "persistenza", "motore", "db", "principale", "relazionale", "salvataggio", "sql"], "", &[
        ("postgres", "postgres | postgresql | psql | pg"),
        ("mysql", "mysql"),
        ("mariadb", "mariadb"),
        ("sqlite", "sqlite | sqlite3"),
        ("sqlserver", "sql server | mssql | sqlserver"),
        ("oracle", "oracle"),
        ("mongodb", "mongodb | mongo"),
        ("dynamodb", "dynamodb | dynamo"),
        ("cassandra", "cassandra"),
        ("firestore", "firestore | firebase"),
        ("cockroachdb", "cockroachdb"),
        ("clickhouse", "clickhouse"),
        ("bigquery", "bigquery"),
        ("snowflake", "snowflake"),
        ("redshift", "redshift"),
        ("duckdb", "duckdb"),
    ]),
    library("orm", &["orm", "database", "db", "query", "accesso", "dato", "persistenza", "entità", "modello", "repository", "sql"], "orm/orms | object-relational mapper", &[
        ("prisma", "prisma"),
        ("typeorm", "typeorm"),
        ("sequelize", "sequelize"),
        ("drizzle", "drizzle"),
        ("knex", "knex"),
        ("mikro-orm", "mikro-orm"),
        ("hibernate", "hibernate | jpa | spring data jpa"),
        ("mybatis", "mybatis"),
        ("jooq", "jooq"),
        ("sqlalchemy", "sqlalchemy"),
        ("django orm", "django orm | orm di django"),
        ("entity framework", "entity framework | ef core"),
        ("dapper", "dapper"),
        ("diesel", "diesel"),
        ("sqlx", "sqlx"),
        ("sea-orm", "sea-orm | seaorm"),
        ("eloquent", "eloquent"),
        ("gorm", "gorm"),
        ("activerecord", "activerecord | active record"),
        ("sql a mano", "sql puro/nativo/grezzo/diretto | raw sql | plain sql | query native/raw/grezze | sql a mano | raw queries | hand-written sql"),
    ]),
    library("frontend", &["frontend", "interfaccia", "ui", "framework", "spa", "componente", "web", "client", "applicazione"], "framework/frameworks frontend/js/javascript | frontend/js/javascript framework/frameworks | framework/frameworks", &[
        ("react", "react | react.js | reactjs"),
        ("vue", "vue | vue.js | vuejs | vue3"),
        ("svelte", "svelte"),
        ("angular", "angular | angularjs"),
        ("solid", "solidjs | solid.js"),
        ("preact", "preact"),
        ("jquery", "jquery"),
        ("htmx", "htmx"),
        ("web components", "web components | custom elements | lit"),
        ("vanilla", "vanilla js/javascript | javascript puro/vanilla | plain javascript/js | js puro"),
    ]),
    library("meta framework", &["frontend", "framework", "sito", "web", "applicazione", "react"], "", &[
        ("next", "next.js | nextjs"),
        ("nuxt", "nuxt | nuxt.js"),
        ("remix", "remix"),
        ("astro", "astro"),
        ("gatsby", "gatsby"),
        ("sveltekit", "sveltekit"),
    ]),
    library("server node", &["backend", "server", "framework", "api", "http", "web", "node"], "framework/frameworks | web framework/frameworks", &[
        ("express", "express | express.js"),
        ("fastify", "fastify"),
        ("koa", "koa"),
        ("nestjs", "nestjs | nest.js"),
        ("hono", "hono"),
        ("hapi", "hapi"),
    ]),
    library("server python", &["backend", "server", "framework", "api", "http", "web", "python"], "framework/frameworks web? | web framework/frameworks", &[
        ("django", "django"),
        ("flask", "flask"),
        ("fastapi", "fastapi"),
        ("tornado", "tornado"),
        ("starlette", "starlette"),
    ]),
    library("server rust", &["backend", "server", "framework", "api", "http", "web", "rust"], "", &[("axum", "axum"), ("actix", "actix | actix-web"), ("rocket", "rocket"), ("warp", "warp")]),
    library("server java", &["backend", "server", "framework", "api", "http", "web", "java"], "", &[
        ("spring", "spring | spring boot"),
        ("quarkus", "quarkus"),
        ("micronaut", "micronaut"),
        ("ktor", "ktor"),
    ]),
    library("server php", &["backend", "server", "framework", "web", "php"], "", &[("laravel", "laravel"), ("symfony", "symfony"), ("codeigniter", "codeigniter")]),
    library("stato globale", &["stato", "state", "management", "store", "gestione", "globale", "global", "applicazione", "app"], "", &[
        ("redux", "redux | redux toolkit | rtk"),
        ("zustand", "zustand"),
        ("mobx", "mobx"),
        ("recoil", "recoil"),
        ("jotai", "jotai"),
        ("context", "context api | react context | contextapi | usecontext"),
        ("pinia", "pinia"),
        ("vuex", "vuex"),
        ("ngrx", "ngrx"),
        ("riverpod", "riverpod"),
        ("bloc", "bloc"),
        ("provider", "flutter provider"),
    ]),
    library("client http", &["http", "client", "chiamata", "call", "richiesta", "api", "rete", "network"], "", &[
        ("axios", "axios"),
        ("fetch", "fetch api | native fetch | fetch nativ* | la fetch | con/with/use/usa/using/via/solo/only fetch"),
        ("ky", "ky"),
        ("got", "got library"),
        ("superagent", "superagent"),
        ("jquery ajax", "ajax | jquery ajax"),
    ]),
    library("client http python", &["http", "client", "chiamata", "call", "richiesta", "api", "python"], "", &[
        ("requests", "la/libreria/library/with/con/usa/use/using requests | requests library"),
        ("httpx", "httpx"),
        ("aiohttp", "aiohttp"),
        ("urllib", "urllib | urllib3"),
    ]),
    library("client http mobile", &["http", "client", "chiamata", "call", "richiesta", "api", "rete"], "", &[
        ("retrofit", "retrofit"),
        ("ktor client", "ktor client"),
        ("alamofire", "alamofire"),
        ("urlsession", "urlsession"),
        ("volley", "volley"),
    ]),
    library("date", &["data", "date", "formattazione", "libreria", "calcolo", "fuso"], "", &[
        ("moment", "moment | moment.js | momentjs"),
        ("date-fns", "date-fns"),
        ("dayjs", "dayjs | day.js"),
        ("luxon", "luxon"),
        ("temporal", "temporal api"),
    ]),
    library("css", &["css", "stile", "style", "styling", "framework", "classe", "interfaccia", "ui", "componente"], "framework/frameworks css | css framework/frameworks", &[
        ("tailwind", "tailwind | tailwindcss | tailwind css | utility-first"),
        ("bootstrap", "bootstrap"),
        ("css modules", "css modules | moduli css | module.css"),
        ("styled-components", "styled-components | styled components | css-in-js | emotion"),
        ("sass", "sass | scss"),
        ("less", "less.js | lesscss | file less"),
        ("bulma", "bulma"),
        ("css puro", "css puro/nativo/vanilla/semplice | plain css | vanilla css | pure css"),
        ("inline", "stili/stile/style/styles inline | inline style/styles/css | style attribute/prop | attributo style"),
    ]),
    library("componenti ui", &["componente", "ui", "interfaccia", "libreria", "design", "system", "kit", "bottone"], "librerie/libreria di componenti | component library/libraries | ui kit | librerie ui | ui library/libraries", &[
        ("mui", "mui | material ui | material-ui"),
        ("antd", "antd | ant design"),
        ("chakra", "chakra | chakra ui"),
        ("shadcn", "shadcn | shadcn//ui | shadcn-ui"),
        ("radix", "radix"),
        ("primeng", "primeng | primereact | primevue"),
        ("vuetify", "vuetify"),
        ("mantine", "mantine"),
    ]),
    single("bundler", &["bundler", "build", "bundle", "frontend", "progetto"], "bundler", &[
        ("webpack", "webpack"),
        ("vite", "vite"),
        ("rollup", "rollup"),
        ("parcel", "parcel"),
        ("esbuild", "esbuild"),
        ("turbopack", "turbopack"),
        ("rspack", "rspack"),
        ("cra", "create react app | create-react-app"),
    ]),
    single("formattatore", &["formattatore", "formatter", "formattazione", "codice", "stile"], "", &[("prettier", "prettier"), ("biome", "biome"), ("dprint", "dprint")]),
    single("formattatore python", &["formattatore", "formatter", "formattazione", "codice", "stile", "python"], "", &[
        ("black", "con/with/use/usa/using/run/esegui/lancia black | black formatter"),
        ("autopep8", "autopep8"),
        ("yapf", "yapf"),
        ("ruff format", "ruff format"),
    ]),
    single("infrastruttura", &["infrastruttura", "infrastructure", "risorsa", "resource", "cloud", "ambiente", "aws", "azure", "provisioning", "iac"], "", &[
        ("terraform", "terraform | opentofu | hcl"),
        ("pulumi", "pulumi"),
        ("cloudformation", "cloudformation"),
        ("cdk", "cdk | aws cdk"),
        ("bicep", "bicep"),
        ("a mano", "dalla/dal/nella/sul/from/in/through/via/on/using la/the/il? aws/azure/gcp/google/cloud? console/portale/portal | a mano | by hand | manualmente | manually | con/via/with aws cli"),
    ]),
    single("pipeline", &["ci", "pipeline", "workflow", "build", "continuous", "integration", "job", "integrazione", "deploy"], "", &[
        ("github actions", "github actions/action | gha"),
        ("gitlab ci", "gitlab ci | gitlab-ci* | pipeline gitlab"),
        ("jenkins", "jenkins | jenkinsfile"),
        ("circleci", "circleci | circle ci"),
        ("travis", "travis"),
        ("azure pipelines", "azure pipelines/devops"),
        ("bitbucket", "bitbucket pipelines"),
        ("teamcity", "teamcity"),
        ("drone", "drone ci"),
    ]),
    thing("orchestrazione", &["container", "deploy", "orchestrazione", "produzione", "cluster", "servizio", "ambiente", "stack"], "", &[
        ("kubernetes", "kubernetes | k8s | helm | kubectl"),
        ("swarm", "docker swarm | swarm"),
        ("nomad", "nomad"),
        ("ecs", "ecs | fargate"),
        ("compose", "docker compose | docker-compose | docker-compose.yml"),
        ("lambda", "lambda | cloud functions | serverless | azure functions"),
        ("systemd", "systemd | systemctl | servizio systemd"),
        ("pm2", "pm2"),
    ]),
    single("motore container", &["container", "immagine", "image", "build"], "docker/container/containers", &[("docker", "docker | dockerfile"), ("podman", "podman | containerfile")]),
    thing("cloud", &["cloud", "infrastruttura", "hosting", "provider", "deploy", "servizio", "ambiente"], "", &[
        ("aws", "aws | amazon web services | ec2"),
        ("gcp", "gcp | google cloud | cloud run"),
        ("azure", "azure"),
        ("hetzner", "hetzner"),
        ("digitalocean", "digitalocean"),
        ("heroku", "heroku"),
        ("vercel", "vercel"),
        ("netlify", "netlify"),
        ("cloudflare", "cloudflare pages/workers"),
        ("on premise", "on premise/prem | on-premise | on-prem | server interni | in casa"),
    ]),
    thing("web server", &["proxy", "reverse", "web", "server", "bilanciatore", "tls", "https", "certificato", "davanti"], "", &[
        ("nginx", "nginx"),
        ("apache", "apache | apache2 | httpd"),
        ("caddy", "caddy"),
        ("traefik", "traefik"),
        ("haproxy", "haproxy"),
        ("iis", "iis"),
    ]),
    single("code", &["coda", "queue", "messaggio", "evento", "broker", "messaging", "asincrono", "event", "job"], "message broker | code di messaggi", &[
        ("rabbitmq", "rabbitmq | rabbit | amqp"),
        ("kafka", "kafka"),
        ("sqs", "sqs"),
        ("nats", "nats"),
        ("pubsub", "pub//sub | pubsub"),
        ("activemq", "activemq"),
        ("bullmq", "bullmq | bull"),
        ("redis streams", "redis streams/pubsub/pub//sub"),
    ]),
    thing("linguaggio", &["codice", "linguaggio", "language", "script", "backend", "file", "sorgente", "implementazione"], "", &[
        ("rust", "rust"),
        ("go", "golang | in go | go 1.* | linguaggio go | servizio go | codice go | go backend/service/code | using/usa/use go"),
        ("python", "python | python3"),
        ("java", "java"),
        ("kotlin", "kotlin"),
        ("scala", "scala"),
        ("typescript", "typescript | ts"),
        ("javascript", "javascript | js | commonjs"),
        ("c#", "csharp | c sharp | asp.net | dotnet"),
        ("c++", "c + + | cpp"),
        ("php", "php"),
        ("ruby", "ruby"),
        ("swift", "swift"),
        ("objective-c", "objective-c | objc"),
        ("dart", "dart"),
        ("bash", "bash | shell script | sh"),
        ("powershell", "powershell | pwsh"),
        ("perl", "perl"),
        ("elixir", "elixir"),
        ("r", "linguaggio r | in r"),
        ("pl/sql", "pl//sql | plsql | stored procedure/procedures"),
    ]),
    thing("mobile", &["app", "mobile", "applicazione", "interfaccia", "framework", "ios", "android"], "", &[
        ("flutter", "flutter"),
        ("react native", "react native | react-native | expo"),
        ("ionic", "ionic | capacitor | cordova"),
        ("maui", "maui | xamarin"),
        ("kmp", "kotlin multiplatform | kmp"),
        ("nativo", "nativo | native app | app native/nativa/nativo | nativamente | codice nativo"),
        ("webview", "webview | web view | pwa"),
    ]),
    thing("ui ios", &["schermata", "screen", "interfaccia", "ui", "vista", "view", "ios", "componente"], "", &[("swiftui", "swiftui"), ("uikit", "uikit | uiviewcontroller"), ("storyboard", "storyboard | storyboards | xib")]),
    thing("ui android", &["schermata", "screen", "interfaccia", "ui", "vista", "view", "android", "componente", "layout"], "", &[
        ("compose", "jetpack compose | compose ui | in compose"),
        ("xml", "layout/layouts xml | xml layout/layouts | view xml | viste xml | fragment/fragments"),
    ]),
    thing("rendering", &["pagina", "rendering", "render", "contenuto", "componente", "server", "client", "browser", "html"], "", &[
        ("server", "ssr | server-side rendering/rendered | server-side .. render* | render* .. .. on/lato/sul the? server | server side rendering | server component/components | renderizzat* .. server | lato server"),
        ("client", "csr | client-side rendering/rendered/only | render* .. .. on/lato/nel/in the? client/browser | client side rendering | renderizzat* .. client/browser | spa | lato client"),
        ("statico", "ssg | static generation/export/site | generazione statica | sito statico | statically | prerender* | pre-render* | staticamente"),
    ]),
    thing("hash", &["password", "hash", "hashing", "utente", "credenziale", "algoritmo", "salvataggio"], "", &[
        ("bcrypt", "bcrypt"),
        ("argon2", "argon2 | argon2id"),
        ("scrypt", "scrypt"),
        ("pbkdf2", "pbkdf2"),
        ("md5", "md5"),
        ("sha1", "sha1 | sha-1"),
        ("sha256", "sha256 | sha-256"),
        ("sha512", "sha512 | sha-512"),
        ("in chiaro", "in chiaro | plain text | plaintext | cleartext | non cifrat* | unencrypted | unhashed"),
    ]),
    thing("accesso", &["autenticazione", "authentication", "auth", "login", "accesso", "api", "endpoint", "utente", "sessione", "richiesta", "chiamata"], "", &[
        ("jwt", "jwt | jwts | json web token/tokens | bearer token/tokens | bearer"),
        ("sessione", "session cookie/cookies | cookie/cookies di sessione | sessioni/sessione lato server | server-side session/sessions | session-based | sessioni"),
        ("api key", "api key/keys | chiave/chiavi api | api-key"),
        ("basic", "basic auth/authentication | autenticazione basic"),
        ("oauth", "oauth | oauth2 | oidc | openid | sso | saml"),
        ("mtls", "mtls | mutual tls | certificati client"),
        ("magic link", "magic link/links"),
    ]),
    thing("dove sta il token", &["token", "sessione", "jwt", "browser", "login", "access", "refresh"], "", &[
        ("localstorage", "localstorage | local storage"),
        ("sessionstorage", "sessionstorage | session storage"),
        ("cookie", "cookie | cookies | httponly | http-only"),
        ("memoria", "solo in memoria | in memory only | only in memory"),
        ("keychain", "keychain | keystore | secure storage | encryptedsharedpreferences"),
        ("sharedpreferences", "sharedpreferences | userdefaults | asyncstorage"),
    ]),
    library("log", &["log", "logger", "logging", "errore", "libreria"], "", &[
        ("winston", "winston"),
        ("pino", "pino"),
        ("bunyan", "bunyan"),
        ("log4j", "log4j | log4j2"),
        ("logback", "logback"),
        ("serilog", "serilog"),
        ("nlog", "nlog"),
        ("structlog", "structlog"),
        ("loguru", "loguru"),
        ("console", "console.log | console.error | print | println | printf | system.out.println"),
        ("timber", "timber"),
    ]),
    thing("monitoraggio", &["metrica", "metric", "monitoraggio", "monitoring", "alert", "osservabilità", "dashboard", "traccia"], "", &[
        ("prometheus", "prometheus"),
        ("datadog", "datadog"),
        ("newrelic", "new relic | newrelic"),
        ("cloudwatch", "cloudwatch"),
        ("zabbix", "zabbix"),
        ("nagios", "nagios"),
        ("elk", "elk | kibana | logstash"),
        ("loki", "loki"),
        ("splunk", "splunk"),
    ]),
    library("errori", &["errore", "error", "tracking", "crash", "report", "segnalazione"], "", &[("sentry", "sentry"), ("rollbar", "rollbar"), ("bugsnag", "bugsnag"), ("crashlytics", "crashlytics")]),
    thing("cache", &["cache", "caching", "sessione", "dato", "store"], "", &[
        ("redis", "redis | valkey"),
        ("memcached", "memcached"),
        ("in memoria", "cache/caching/caffeine/lru in memoria/memory? | in-memory cache | in-process cache"),
        ("varnish", "varnish"),
    ]),
    single("ricerca", &["ricerca", "search", "motore", "engine", "indice", "testo", "full-text", "prodotto"], "", &[
        ("elasticsearch", "elasticsearch | elastic"),
        ("opensearch", "opensearch"),
        ("meilisearch", "meilisearch"),
        ("typesense", "typesense"),
        ("algolia", "algolia"),
        ("solr", "solr"),
        ("nel database", "full-text di postgres | full text search | tsvector | like %"),
    ]),
    library("tabelle dati", &["dato", "dataframe", "elaborazione", "trasformazione", "csv", "dataset", "analisi", "tabella", "notebook"], "", &[
        ("pandas", "pandas"),
        ("polars", "polars"),
        ("spark", "spark | pyspark"),
        ("dask", "dask"),
        ("duckdb", "duckdb"),
    ]),
    single("orchestratore", &["pipeline", "job", "workflow", "orchestrazione", "dag", "schedulazione", "etl", "dato", "schedulatore", "notte", "scheduler"], "", &[
        ("airflow", "airflow"),
        ("dagster", "dagster"),
        ("prefect", "prefect"),
        ("cron", "cron | crontab | cronjob"),
        ("luigi", "luigi"),
        ("systemd timer", "systemd timer/timers"),
        ("task scheduler", "utilità di pianificazione | task scheduler"),
    ]),
    library("machine learning", &["modello", "model", "rete", "training", "addestramento", "framework"], "", &[
        ("pytorch", "pytorch | torch"),
        ("tensorflow", "tensorflow | keras"),
        ("jax", "jax"),
        ("scikit-learn", "scikit-learn | sklearn"),
        ("xgboost", "xgboost"),
        ("lightgbm", "lightgbm"),
    ]),
    library("grafici", &["grafico", "chart", "graph", "libreria", "andamento", "dashboard", "visualizzazione", "linea", "barra"], "librerie/libreria di? grafici/grafica/charting | chart/charting/graph/charts library/libraries | grafici con librerie", &[
        ("chart.js", "chart.js | chartjs"),
        ("recharts", "recharts"),
        ("d3", "d3 | d3.js"),
        ("highcharts", "highcharts"),
        ("echarts", "echarts"),
        ("plotly", "plotly"),
        ("matplotlib", "matplotlib"),
        ("seaborn", "seaborn"),
        ("victory", "victory"),
        ("apexcharts", "apexcharts"),
        ("ggplot", "ggplot | ggplot2"),
        ("svg", "svg a mano | hand-written svg | svg puro | plain svg | canvas"),
    ]),
    library("validazione", &["validazione", "validation", "schema", "input", "form", "payload", "libreria", "dato"], "librerie/libreria di validazione | validation library/libraries", &[
        ("zod", "zod"),
        ("yup", "yup"),
        ("joi", "joi"),
        ("valibot", "valibot"),
        ("ajv", "ajv"),
        ("class-validator", "class-validator"),
        ("pydantic", "pydantic"),
        ("marshmallow", "marshmallow"),
        ("cerberus", "cerberus"),
        ("a mano", "validazione a mano | validat* .. by hand | hand-written validat*"),
    ]),
    library("form", &["form", "gestione", "input", "libreria", "registrazione"], "", &[
        ("react hook form", "react hook form | react-hook-form"),
        ("formik", "formik"),
        ("final form", "react final form"),
    ]),
    library("dati remoti", &["dato", "fetching", "chiamata", "cache", "server", "stato"], "", &[
        ("react query", "react query | react-query | tanstack query"),
        ("swr", "swr"),
        ("rtk query", "rtk query"),
        ("apollo", "apollo client | apollo"),
        ("urql", "urql"),
        ("useeffect", "useeffect | use effect"),
    ]),
    thing("email", &["email", "mail", "invio", "notifica", "provider", "messaggio"], "", &[
        ("sendgrid", "sendgrid"),
        ("ses", "ses | amazon ses"),
        ("mailgun", "mailgun"),
        ("postmark", "postmark"),
        ("resend", "con/with/via/use/usa/using resend"),
        ("smtp", "smtp | nodemailer | server di posta"),
        ("mailchimp", "mailchimp | mandrill"),
    ]),
    thing("archivio file", &["file", "allegato", "upload", "immagine", "storage", "salvataggio", "documento", "caricamento", "backup", "archivio", "attachment", "image"], "", &[
        ("s3", "s3"),
        ("azure blob", "blob storage | azure blob"),
        ("gcs", "gcs | google cloud storage | cloud storage"),
        ("minio", "minio"),
        ("disco", "su disco | sul disco locale? | on disk | on the local? disk/filesystem | nel/sul filesystem | filesystem locale | local filesystem/disk | cartella uploads | disco locale"),
        ("database", "nel database come? blob? | nel db | in the database | in database | come blob | as a? blob/blobs | bytea"),
        ("nas", "nas | condivisione di rete | network share"),
    ]),
    thing("firewall", &["firewall", "regola", "porta", "server"], "", &[
        ("ufw", "ufw"),
        ("iptables", "iptables"),
        ("firewalld", "firewalld | firewall-cmd"),
        ("nftables", "nftables | nft"),
        ("security group", "security group/groups"),
    ]),
    thing("copia remota", &["file", "copia", "trasferimento", "server", "backup", "sincronizzazione"], "", &[
        ("rsync", "rsync"),
        ("scp", "scp"),
        ("sftp", "sftp"),
        ("ftp", "ftp | ftps"),
        ("robocopy", "robocopy"),
    ]),
    thing("sistema", &["server", "immagine", "image", "base", "sistema", "container", "macchina", "docker", "operativo"], "", &[
        ("alpine", "alpine"),
        ("debian", "debian | bookworm | bullseye | slim"),
        ("ubuntu", "ubuntu"),
        ("rhel", "rhel | red hat | centos | rocky | almalinux"),
        ("fedora", "fedora"),
        ("arch", "arch linux"),
        ("distroless", "distroless | scratch"),
        ("windows server", "windows server"),
    ]),
    thing("architettura", &["architettura", "applicazione", "servizio", "sistema", "codice", "deploy", "backend", "struttura", "modulo"], "", &[
        ("monolite", "monolite | monolit* | monolith | monolithic | unico servizio | single service"),
        ("microservizi", "microserviz* | microservice* | servizi separati | separate services | servizio separato | separate service"),
    ]),
    thing("repository", &["repository", "codice", "progetto", "pacchetto"], "", &[
        ("uno", "monorepo | unico/stesso/single/same repo/repository"),
        ("tanti", "polyrepo | multirepo | repo/repository separat*/dedicat*/distint* | separate/dedicated/own/different repo/repos/repository/repositories"),
    ]),
    thing("documentazione api", &["documentazione", "api", "endpoint", "docs"], "", &[
        ("openapi", "openapi | swagger"),
        ("postman", "postman"),
        ("raml", "raml"),
        ("asyncapi", "asyncapi"),
    ]),
    thing("strumento docs", &["documentazione", "sito", "guida", "docs", "manuale"], "", &[
        ("docusaurus", "docusaurus"),
        ("mkdocs", "mkdocs"),
        ("sphinx", "sphinx"),
        ("vitepress", "vitepress"),
        ("gitbook", "gitbook"),
        ("confluence", "confluence"),
        ("notion", "notion"),
        ("wiki", "wiki"),
        ("storybook", "storybook"),
    ]),
    thing("template", &["template", "pagina", "email", "html", "vista"], "", &[
        ("jinja", "jinja | jinja2"),
        ("handlebars", "handlebars"),
        ("ejs", "ejs"),
        ("pug", "pug"),
        ("mustache", "mustache"),
        ("thymeleaf", "thymeleaf"),
        ("blade", "blade template/templates"),
        ("mjml", "mjml"),
    ]),
    thing("migrazioni", &["migrazione", "schema", "database"], "", &[
        ("flyway", "flyway"),
        ("liquibase", "liquibase"),
        ("alembic", "alembic"),
        ("prisma migrate", "prisma migrate"),
        ("a mano", "script sql a mano | sql scripts by hand"),
    ]),
    library("iniezione", &["dependency", "injection", "iniezione", "dipendenza"], "", &[("hilt", "hilt"), ("dagger", "dagger | dagger2"), ("koin", "koin")]),
    library("database mobile", &["database", "locale", "persistenza", "dato", "cache", "offline"], "", &[("room", "room"), ("realm", "realm"), ("core data", "core data | coredata"), ("swiftdata", "swiftdata"), ("sqldelight", "sqldelight")]),
];

struct Tables {
    names: Phrases<(usize, usize)>,
    families: Phrases<usize>,
    avoided: Phrases<()>,
}

/// Prima del nome di una tecnologia scartata: «invece di MySQL».
const AVOIDED: &str = "invece/anziché/instead/rather/piuttosto/posto/place di/del/della/dei/delle/of/than/che? un/una/the/a/l? | no longer | non più";

fn tables() -> &'static Tables {
    static TABLES: OnceLock<Tables> = OnceLock::new();
    TABLES.get_or_init(|| Tables {
        names: Phrases::new(GROUPS.iter().enumerate().flat_map(|(g, group)| group.values.iter().enumerate().map(move |(v, (_, text))| (*text, (g, v))))),
        families: Phrases::new(GROUPS.iter().enumerate().map(|(g, group)| (group.family, g))),
        avoided: Phrases::new([(AVOIDED, ())]),
    })
}

/// Cosa fa la proposizione di una tecnologia che nomina.
#[derive(Clone, Copy, PartialEq)]
enum Choice {
    Take,
    Leave,
}

/// Con questi verbi una tecnologia dopo `in`, `su`, `on` è quella scelta.
const MAKING: &str = "scrivere implementare creare sviluppare realizzare riscrivere fare costruire convertire tradurre salvare mettere memorizzare \
     archiviare conservare caricare deployare pubblicare ospitare girare eseguire gestire disegnare generare spostare portare migrare tenere \
     passare definire esporre mostrare lanciare avviare scrivere configurare impostare schedulare pianificare cifrare hashare stare \
     renderizzare render inviare mandare write implement create develop build rewrite convert translate save store put persist archive \
     keep upload deploy publish host run execute manage draw generate move port migrate define expose render serve provision configure set \
     schedule plan encrypt hash send make be essere switch";
const TAKING: &str = "usare utilizzare adottare impiegare sfruttare preferire installare aggiungere introdurre integrare configurare impostare scegliere \
     includere importare use adopt employ leverage prefer install add introduce integrate configure include import opt utilize utilise reuse stick";
const SWAPPING: &str = "sostituire rimpiazzare cambiare replace swap substitute";
const LEAVING: &str = "rimuovere eliminare togliere disinstallare cancellare abbandonare dismettere remove drop uninstall delete eliminate ditch";
const COMPARING: &str = "confrontare valutare scegliere decidere paragonare compare evaluate choose decide assess";

const MEANS: &[&str] = &[
    "con", "col", "tramite", "via", "mediante", "attraverso", "with", "through", "using", "usando", "utilizzando", "in", "into", "su", "sul", "on",
    "nel", "nella", "nello", "nell", "sulla", "to", "a", "ad", "al", "under", "dentro", "inside", "dalla", "dal", "from", "as", "come",
];
/// Fra questi, quelli che dicono sempre lo strumento.
const TOOLS: &[&str] = &["con", "col", "tramite", "via", "mediante", "attraverso", "with", "through", "using", "usando", "utilizzando"];
const LINKS: &[&str] = &["di", "del", "della", "dello", "dell", "dei", "degli", "delle", "of", "da", "dal", "dalla", "dai", "from", "per", "for", "by", "s"];

fn within(list: &str, word: &str) -> bool {
    list.split_whitespace().any(|w| w == word)
}

pub(super) fn read(r: &Reading, out: &mut Vec<Fact>) {
    let t = tables();
    let action = r.clause.verb.as_ref().map(|v| v.action);
    let verb = r.clause.verb.as_ref().map_or("", |v| v.lemma.as_str());
    if r.clause.kind == ClauseKind::Question || within(COMPARING, verb) || (action == Some(Action::Inspect) && !r.has(&["usando", "using", "con", "with"])) {
        return;
    }
    for (span, (g, v)) in t.names.find(r.words, |_, _| true) {
        let Some(choice) = choice(r, t, &span, verb, action) else { continue };
        let group = &GROUPS[*g];
        let value = group.values[*v].0;
        let claim = match choice {
            Choice::Take => Claim::One(value.into()),
            Choice::Leave => Claim::Not(value.into()),
        };
        let only = choice == Choice::Take && r.only(&span);
        let put = |axis: &str, claim: Claim| Fact { policy: group.policy, nouns: group.nouns, only, ..Fact::new(axis, claim, r.range(&span), r.quote(&span)) };
        out.push(put(group.axis, claim));
        let by_hand = matches!(value, "a mano" | "vanilla" | "console" | "svg" | "css puro" | "inline" | "fetch" | "sql a mano" | "useeffect" | "context");
        if group.library && choice == Choice::Take && !by_hand {
            out.push(Fact { only: false, policy: Policy::Act, ..put("dipendenze:uso", Claim::One("sì".into())) });
            if matches!(verb, "aggiungere" | "add" | "introdurre" | "introduce" | "installare" | "install") && !out.iter().any(|f| f.axis == "dipendenze:nuove") {
                out.push(Fact { only: false, policy: Policy::Act, ..put("dipendenze:nuove", Claim::One("sì".into())) });
            }
        }
    }
    for (span, g) in t.families.find(r.words, |x, y| x == y) {
        let used = action.is_none_or(|a| matches!(a, Action::Use | Action::Add | Action::Other | Action::Mutate | Action::Emit | Action::Run));
        if r.free(&span) && used && r.negated(&span) && !r.waived() {
            let group = &GROUPS[*g];
            out.push(Fact { policy: group.policy, nouns: group.nouns, ..Fact::new(group.axis, Claim::Nothing, r.range(&span), r.quote(&span)) });
        }
    }
}

fn choice(r: &Reading, t: &Tables, span: &Range<usize>, verb: &str, action: Option<Action>) -> Option<Choice> {
    if !r.free(span) {
        return None;
    }
    let avoided = t.avoided.find(r.words, |_, _| true).iter().any(|(s, ())| s.end <= span.start && span.start <= s.end + 2);
    if avoided {
        return Some(Choice::Leave);
    }
    // «Esegui `pnpm install`», «`yarn add x`»: un comando sceglie da solo.
    let quoted = r.words[span.start].range.start.checked_sub(1).and_then(|at| r.clause.text.get(at..at + 1)) == Some("`");
    let command = matches!(r.text(span.end), "install" | "add" | "i" | "ci" | "run" | "test" | "build" | "dev" | "exec" | "remove" | "sync" | "clean" | "package");
    if (quoted || matches!(verb, "eseguire" | "lanciare" | "run" | "execute")) && command {
        return Some(if r.negated(span) || r.clause.negated { Choice::Leave } else { Choice::Take });
    }
    // La parola che regge il nome: «con un endpoint GraphQL», «i componenti di React».
    let link = (span.start.saturating_sub(4)..span.start).rev().find(|i| MEANS.contains(&r.text(*i)) || LINKS.contains(&r.text(*i)));
    let close = link.is_some_and(|i| span.start - i <= 2);
    let link = link.map_or("", |i| r.text(i));
    let at_verb = r.clause.verb.as_ref().and_then(|v| r.words.iter().position(|w| r.clause.range.start + w.range.start >= v.range.start)).unwrap_or(0);
    let after = span.start > at_verb;
    if within(SWAPPING, verb) {
        // «Sostituisci X con Y», «replace X with Y»: resta la seconda.
        return matches!(link, "con" | "with" | "by" | "to" | "in").then_some(if r.negated(span) { Choice::Leave } else { Choice::Take });
    }
    if within(LEAVING, verb) {
        return (after && (link.is_empty() || !close) && !r.clause.negated).then_some(Choice::Leave);
    }
    if r.clause.verb.is_some() && span.contains(&at_verb) {
        return Some(if r.clause.negated { Choice::Leave } else { Choice::Take });
    }
    let origin = matches!(link, "da" | "dal" | "dalla" | "from") && close;
    if origin && !r.quote(span).contains("consol") {
        return None;
    }
    let owned = close && LINKS.contains(&link);
    let chosen = if r.clause.verb.is_none() || matches!(verb, "essere" | "be" | "dovere" | "volere" | "restare" | "rimanere" | "stay") {
        // «Solo REST», «Database: Postgres», «Kotlin per il codice nuovo», «l'API deve essere REST».
        !owned && (r.clause.kind == ClauseKind::Request || r.clause.force == Force::Must) && (span.start <= 3 || !verb.is_empty() || r.clause.force == Force::Must || TOOLS.contains(&link) || r.has(&["usa", "use", "usare"]))
    } else if action == Some(Action::Use) || within(TAKING, verb) {
        let object = after && !owned && (link.is_empty() || !close || TOOLS.contains(&link) || matches!(link, "come" | "as"));
        object || !after && !owned
    } else {
        !owned && (TOOLS.contains(&link) || (MEANS.contains(&link) && within(MAKING, verb)) || within(MAKING, verb) && link.is_empty() && after && is_product(r, span))
    };
    let by_hand = matches!(r.text(span.end - 1), "mano" | "hand" | "manualmente" | "manually" | "console" | "portale" | "portal") && verb != "essere";
    if !(chosen || by_hand) || r.waived() {
        return None;
    }
    let negated = r.negated(span) || (r.clause.negated && !after);
    Some(if negated { Choice::Leave } else { Choice::Take })
}

/// «Crea un endpoint GraphQL», «scrivi una Lambda»: il nome è quello che si fa.
fn is_product(r: &Reading, span: &Range<usize>) -> bool {
    let near = |i: usize| {
        matches!(
            r.text(i),
            "endpoint" | "endpoints" | "store" | "api" | "script" | "servizio" | "service" | "app" | "pipeline" | "workflow" | "layout" | "componente"
                | "component" | "classe" | "class" | "modulo" | "module" | "server" | "client" | "query" | "job" | "dag" | "un" | "una" | "a" | "an"
        )
    };
    (span.start.saturating_sub(2)..span.start).any(near) || near(span.end)
}
