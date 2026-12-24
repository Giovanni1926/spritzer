//! Cose della stessa specie: canali, browser, formati, chi può fare una cosa.
//!
//! Nominarne due non è un contrasto: lo è se una delle due proposizioni dice «solo»
//! ([`Policy::Listed`]). Poche specie invece ammettono un valore solo: la codifica, la valuta.

use std::sync::OnceLock;

use super::super::cards::{Claim, Fact, Policy};
use super::super::{Action, ClauseKind};
use super::pattern::Phrases;
use super::Reading;

struct Species {
    axis: &'static str,
    /// Una sola per la stessa cosa, anche senza dirlo.
    one: bool,
    nouns: &'static [&'static str],
    values: &'static [(&'static str, &'static str)],
}

const fn many(axis: &'static str, nouns: &'static [&'static str], values: &'static [(&'static str, &'static str)]) -> Species {
    Species { axis, one: false, nouns, values }
}

const fn one(axis: &'static str, nouns: &'static [&'static str], values: &'static [(&'static str, &'static str)]) -> Species {
    Species { axis, one: true, nouns, values }
}

const SPECIES: &[Species] = &[
    many("canale", &["canale", "channel", "notifica", "messaggio", "avviso"], &[
        ("email", "email/emails/e-mail/mail/posta"),
        ("slack", "slack"),
        ("teams", "microsoft teams | su/via/on/in teams"),
        ("sms", "sms"),
        ("push", "push notification/notifications | notifica/notifiche push | via push"),
        ("telegram", "telegram"),
        ("whatsapp", "whatsapp"),
        ("discord", "discord"),
        ("webhook", "webhook/webhooks"),
        ("telefono", "per/al telefono | by phone | phone call/calls | telefonat*"),
        ("nell'app", "in-app | in app notification/notifications | nell app"),
        ("pagerduty", "pagerduty | opsgenie"),
    ]),
    many("immagini accettate", &["formato", "format", "immagine", "file", "foto"], &[
        ("jpg", "jpg | jpeg | jpegs"),
        ("png", "png | pngs"),
        ("gif", "gif | gifs"),
        ("webp", "webp"),
        ("heic", "heic | heif"),
        ("svg", "svg | svgs"),
        ("avif", "avif"),
        ("tiff", "tiff | tif"),
        ("bmp", "bmp"),
    ]),
    many("file accettati", &["formato", "format", "file", "documento", "allegato"], &[
        ("pdf", "pdf | pdfs"),
        ("word", "docx | doc | word"),
        ("excel", "xlsx | xls | excel"),
        ("csv", "csv | csvs"),
        ("json", "json"),
        ("xml", "xml"),
        ("yaml", "yaml | yml"),
        ("txt", "txt | testo semplice | plain text"),
        ("zip", "zip | archivi compressi"),
        ("parquet", "parquet"),
        ("video", "video | mp4 | mov | avi"),
        ("audio", "audio | mp3 | wav"),
        ("immagini", "immagini | images | foto"),
    ]),
    many("chi può", &["utente", "ruolo", "permesso", "accesso", "endpoint"], &[
        ("amministratori", "admin/admins/amministratore/amministratori/administrator/administrators/superuser/superadmin"),
        ("tutti", "chiunque | anyone | everyone | everybody | tutti gli/i/quanti .. utenti/dipendenti/colleghi/clienti/visitatori/loggati/membri | all/any/every .. user/users/employee/employees/member/members/visitor/visitors/customer/customers | ogni utente/dipendente/visitatore/cliente/membro | qualsiasi/qualunque utente/dipendente/persona"),
        ("responsabili", "manager/managers/responsabile/responsabili/supervisor/supervisors | team lead/leads | capo/capi"),
        ("proprietario", "proprietari* | owner/owners | autore/autori/author/authors | chi l/lo/la ha creat*"),
        ("ospiti", "ospite/ospiti/guest/guests | visitator* anonim* | anonymous users/visitors"),
        ("moderatori", "moderator* | editor/editors/redattor*"),
        ("operatori", "operator/operators/operatore/operatori | support/helpdesk agents/staff/team | assistenza"),
    ]),
    many("con che cosa si entra", &["accesso", "login", "autenticazione", "utente", "ssh"], &[
        ("password", "con/with/via/by/using/tramite/solo/only/a password/passwords | login/accesso/autenticazione/authentication .. password | password login/authentication/access | username and password | utente e password"),
        ("chiave", "con/with/via/by/using/tramite/solo/only chiave/chiavi/key/keys | ssh key/keys | chiave/chiavi ssh | key-based | key authentication/login | chiave/chiavi pubblic* | public key/keys"),
        ("google", "con/with/via google | google login/account/sign-in | login google"),
        ("sso", "sso | single sign-on | saml | active directory | ldap | azure ad | okta"),
        ("link", "magic link/links | link via email"),
        ("codice", "otp | totp | codice/codici via/usa/monouso | one-time code/codes/password | 2fa | mfa | due fattori"),
        ("impronta", "biometri* | fingerprint | impronta | face id | passkey/passkeys"),
        ("token", "con/with/via/by/using/tramite/solo/only .. token/tokens/jwt | bearer token/authentication"),
        ("certificato", "certificat* client | client certificate/certificates | mtls"),
    ]),
    many("browser", &["browser", "supporto", "versione", "test"], &[
        ("chrome", "chrome | chromium"),
        ("firefox", "firefox"),
        ("safari", "safari"),
        ("edge", "edge"),
        ("explorer", "internet explorer | ie11 | ie 11 | ie"),
        ("opera", "opera"),
    ]),
    many("sistema operativo", &["sistema", "piattaforma", "platform", "macchina", "script", "app"], &[
        ("windows", "windows"),
        ("linux", "linux | ubuntu | debian"),
        ("macos", "macos | mac | osx | os x"),
        ("ios", "ios | iphone/iphones | ipad"),
        ("android", "android"),
    ]),
    many("dispositivo", &["dispositivo", "schermo", "layout", "pagina"], &[
        ("telefono", "mobile | smartphone/smartphones | telefono/telefoni/cellulare/cellulari | phone/phones"),
        ("computer", "desktop | computer | laptop/laptops"),
        ("tablet", "tablet/tablets"),
    ]),
    many("pagamento", &["pagamento", "metodo", "method", "ordine"], &[
        ("carta", "carta/carte .. credito/debito? | credit/debit card/cards | card/cards"),
        ("paypal", "paypal"),
        ("bonifico", "bonific* | bank/wire transfer/transfers"),
        ("contrassegno", "contrassegno | cash on delivery | alla consegna"),
        ("wallet", "apple pay | google pay"),
        ("crypto", "bitcoin | crypto/cryptocurrency/cryptocurrencies | criptovalut*"),
        ("contanti", "contanti | cash"),
    ]),
    many("metodo http", &["metodo", "method", "richiesta", "endpoint", "api"], &[
        ("get", "get request/requests/method/endpoint | richiesta/richieste/metodo/in/via/con/solo/only get"),
        ("post", "post request/requests/method/endpoint | richiesta/richieste/metodo/in/via/con/solo/only/una/a post"),
        ("put", "put request/requests/method/endpoint | richiesta/richieste/metodo/via/solo put"),
        ("delete", "delete request/requests/method/endpoint | richiesta/richieste/metodo/via/solo/una/a delete"),
        ("patch", "patch request/requests/method/endpoint | richiesta/richieste/metodo/via/solo/una patch"),
    ]),
    many("paese", &["mercato", "cliente", "paese", "indirizzo", "country", "spedizione"], &[
        ("italia", "italia | italy | italian* clienti/customers/users/market/addresses/indirizzi | clienti/indirizzi/numeri/utenti/mercato italian*"),
        ("europa", "europa | europe | ue | eu | european .. | europe* clienti/paesi"),
        ("stati uniti", "stati uniti | negli usa | the us/usa | us customers/users/market/addresses/states | united states | american*"),
        ("mondo", "tutto il mondo | worldwide | international | internazional* | all countries | tutti i paesi | estero | abroad | globally | any country"),
        ("germania", "germania | germany | german"),
        ("francia", "francia | france | french"),
        ("regno unito", "regno unito | uk | united kingdom"),
    ]),
    many("da dove", &["utente", "operazione", "comando"], &[
        ("interfaccia", "dal/dalla/dall/dai/nel/from/in/through/via/tramite .. pannello/interfaccia/ui/schermata/sito/app/panel/interface/screen/dashboard/console/backoffice"),
        ("api", "via/tramite/con/dalle/from/through/by .. api | rotta/endpoint/route/chiamata/call .. .. per/to/that/che/for | the api"),
        ("riga di comando", "da/dalla/from/via/through .. riga/linea/cli/command/terminale/terminal/shell"),
    ]),
    one("protocollo", &["traffico", "protocollo", "connessione", "richiesta", "url", "sito", "redirect"], &[
        ("https", "https | tls | ssl"),
        ("http", "in/over/via/su/plain/con/on/using/semplice http | http semplice/puro/senza/only/without | http in chiaro"),
    ]),
    one("codifica", &["file", "codifica", "encoding", "testo", "charset"], &[
        ("utf-8", "utf-8 | utf8"),
        ("latin-1", "latin-1 | latin1 | iso-8859-1 | iso-8859-15"),
        ("windows-1252", "windows-1252 | cp1252 | ansi"),
        ("utf-16", "utf-16 | utf16"),
        ("ascii", "ascii"),
    ]),
    one("fine riga", &["riga", "file", "fine", "ending", "newline"], &[("lf", "lf | unix line/newlines | fine riga unix"), ("crlf", "crlf | windows line/newlines | fine riga windows")]),
    one("valuta", &["prezzo", "importo", "valuta", "totale", "costo"], &[
        ("euro", "euro/euros | eur | €"),
        ("dollari", "dollar* | usd | us$"),
        ("sterline", "sterlin* | gbp | pounds"),
        ("franchi", "franchi | chf"),
    ]),
    one("regione", &["regione", "region", "server", "dato", "bucket", "datacenter"], &[
        ("europa", "eu-west-1 | eu-west-2 | eu-west-3 | eu-central-1 | eu-south-1 | europe-west1 | westeurope | in/nell/inside/within .. ue/eu/europa/europe | eu region/regions/datacenter/datacenters/servers | regione/server europe* | european region/datacenter/servers | frankfurt | francoforte | irlanda | ireland"),
        ("stati uniti", "us-east-1 | us-east-2 | us-west-1 | us-west-2 | us-central1 | eastus | eastus2 | us region/regions/datacenter/datacenters/servers | in the us | negli stati uniti | regione/server american*/statunitens* | virginia | oregon | ohio"),
        ("asia", "ap-southeast-1 | ap-northeast-1 | ap-south-1 | singapore | tokyo"),
    ]),
    one("shell", &["script", "shell", "comando", "terminale", "riga"], &[
        ("posix", "posix .. | /bin/sh | bin/sh | sh puro | pure sh | dash | plain sh"),
        ("bash", "bash"),
        ("zsh", "zsh"),
        ("fish", "fish shell"),
        ("powershell", "powershell | pwsh"),
        ("batch", "batch file/files/script | file batch | cmd.exe"),
    ]),
    one("registro delle immagini", &["immagine", "registro", "registry", "docker", "container"], &[
        ("docker hub", "docker hub | dockerhub"),
        ("ghcr", "ghcr | ghcr.io | github container registry | github packages"),
        ("ecr", "ecr"),
        ("gcr", "gcr | artifact registry"),
        ("acr", "acr | azure container registry"),
        ("harbor", "harbor"),
    ]),
];

fn table() -> &'static Phrases<(usize, usize)> {
    static TABLE: OnceLock<Phrases<(usize, usize)>> = OnceLock::new();
    TABLE.get_or_init(|| Phrases::new(SPECIES.iter().enumerate().flat_map(|(s, species)| species.values.iter().enumerate().map(move |(v, (_, text))| (*text, (s, v))))))
}

/// Verbi che ricevono un file: altrove «PDF» o «JSON» è quello che esce.
fn receives(r: &Reading) -> bool {
    r.has_stem(&["accett", "carica", "support", "upload", "import", "accept", "allow", "consent", "allega", "attach", "ammett", "legg", "read", "ricev", "receiv", "valid", "permett", "drop", "trascin"])
}

pub(super) fn read(r: &Reading, out: &mut Vec<Fact>) {
    let action = r.clause.verb.as_ref().map(|v| v.action);
    if r.clause.kind == ClauseKind::Question || r.waived() {
        return;
    }
    let from = out.len();
    for (span, (s, v)) in table().find(r.words, |x, y| x == y) {
        let species = &SPECIES[*s];
        if !r.free(&span) || (species.axis.ends_with("accettati") || species.axis.ends_with("accettate")) && !receives(r) {
            continue;
        }
        let value = species.values[*v].0.to_string();
        // «Rimuovi il login con Google», «non usare email».
        let negated = r.negated(&span) || matches!(action, Some(Action::Remove | Action::Skip)) && species.axis != "da dove";
        let only = !negated && r.only(&span);
        let policy = if species.one { Policy::Thing } else { Policy::Listed };
        out.push(Fact { policy, nouns: species.nouns, only, ..Fact::new(species.axis, if negated { Claim::Not(value) } else { Claim::One(value) }, r.range(&span), r.quote(&span)) });
    }
    // «Solo JPG e PNG»: il «solo» vale per tutto l'elenco.
    for i in from..out.len() {
        if out[from..].iter().any(|f| f.only && f.axis == out[i].axis) && matches!(out[i].claim, Claim::One(_)) {
            out[i].only = true;
        }
    }
}
