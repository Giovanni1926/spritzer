//! Quello che dice il posto di una parola: dopo `non` ci vuole un verbo, dopo `il` un nome al
//! singolare. Serve a scegliere fra due correzioni, e a riconoscere le negazioni scritte male che
//! sono parole vere (`on aggiungere dipendenze`, `do nor add`).

use std::ops::Range;

use crate::entity::i18n::Lang;
use crate::entity::prompt::spell::Verdict;

use super::super::clause::{Class, grammar_class};
use super::super::extract::{Token, TokenKind};
use super::super::lexicon::{self, Forms};
use super::super::{Gender, Number};
use super::familiar::one_slip;

/// Una parola e quelle intorno.
pub(super) struct Place<'a> {
    pub words: &'a [Token],
    pub at: usize,
    pub lang: Lang,
}

/// Quanto ci si aspetta un verbo che ordina.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd)]
pub(super) enum Order {
    No,
    /// Inizio di una frase o voce di un elenco: può essere anche un nome.
    Maybe,
    /// Inizio di una frase con un articolo o un nome di codice dopo.
    Sure,
    /// Dopo una negazione o un verbo come `devi`: può non essere un ordine (`se non esiste`).
    Bound,
}

/// Negazione letta al posto di un'altra parola.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Denial {
    /// Parole da sostituire e forma giusta.
    Certain(Range<usize>, String),
    /// Può essere una negazione: nel dubbio non si dice né che c'è né che manca.
    Doubt,
}

/// Refusi di `non` che non sono parole italiane; quelli dopo la barra lo sono in inglese o sono nomi
/// (`nom` è una libreria) e valgono solo dove comincia una richiesta.
const NON: (&str, &str) = ("nin npn nkn nonm nob nnn onn nion noin noj noh mno nokn nomn noon mon", "on no nom bon ion");
/// Refusi di `not`, dopo un ausiliare.
const NOT: &str = "mot nit noy nor nott npt nog nt ot ont nto noe notr nkt nof";
const AUXILIARY: &str = "do does did is are was were be been has have had should must can could will would may might \
     shall it's that's there's";

/// Verbi brevi e frequenti con i refusi che sono sigle o parole di un'altra lingua.
const ORDERS_IT: &[(&str, &str)] = &[("usa", "ua isa uda ysa usq us"), ("fai", "fao fsi gai fa ai"), ("senza", "sena")];
const ORDERS_EN: &[(&str, &str)] =
    &[("use", "ue ise yse usw ude"), ("add", "adf afd sdd ad"), ("fix", "fic fx dix"), ("run", "rn rin eun rum"),
      ("avoid", "avid"), ("make", "male mae mak")];
/// Refusi che all'inizio di una frase sono anche parole giuste: ci vuole un oggetto dopo.
const REAL_STARTS: &str = "fa ai ad";
/// Parole grammaticali con i refusi che i dizionari prendono per parole.
const GRAMMAR_IT: &[(&str, &str)] =
    &[("per", "pe pr pet oer"), ("con", "co cn von xon"), ("che", "ch vhe"), ("nel", "mel el"), ("una", "ina unna"),
      ("della", "dells"), ("dove", "doe"), ("nei", "neo nwi mei")];
/// Parole italiane che un prompt non usa mai, e che sono refusi di quelle che usa sempre.
const MISREAD_IT: &[(&str, &str)] = &[
    ("serve", "serbe"),
    ("spiega", "spiga"),
    ("spiegami", "spigami"),
    ("spiegare", "spigare"),
    ("funzione", "finzione"),
    ("funzioni", "finzioni"),
    ("messaggio", "massaggio"),
    ("messaggi", "massaggi"),
    ("corretto", "coretto"),
    ("corretti", "coretti"),
    ("ordini", "ordii"),
    ("stile", "stie"),
    ("scrivi", "scribi"),
    ("riscrivi", "riscribi"),
    ("rispondi", "risondi"),
    ("sposta", "sposa"),
    ("risposta", "riposta"),
    ("errore", "orrore"),
    ("errori", "orrori"),
    ("branch", "brache"),
];
const GRAMMAR_EN: &[(&str, &str)] =
    &[("the", "th te teh thee hte rhe"), ("for", "fro fpr"), ("and", "adn nad anf"), ("you", "ou yuo"), ("when", "wen"), ("any", "amy"),
      ("new", "nee nwe")];

fn listed(list: &str, word: &str) -> bool {
    list.split_whitespace().any(|w| w == word)
}

impl Place<'_> {
    fn get(&self, i: usize) -> Option<&Token> {
        self.words.get(i)
    }

    fn word(&self) -> &str {
        &self.words[self.at].text
    }

    fn previous(&self) -> Option<&Token> {
        self.at.checked_sub(1).and_then(|i| self.get(i))
    }

    fn class(&self, t: &Token) -> Option<Class> {
        (t.kind == TokenKind::Word).then(|| grammar_class(&t.text, self.lang)).flatten()
    }

    /// Vero dove comincia una richiesta: a inizio frase, dopo un segno, una congiunzione o un verbo
    /// come `devi`.
    fn opens(&self) -> bool {
        let Some(p) = self.previous() else { return true };
        let governor = "devi deve devono dovete puoi può possono potete bisogna occorre conviene meglio favore prego please \
             must should can";
        p.is_punct()
            || matches!(self.class(p), Some(Class::And | Class::But | Class::Then | Class::Always | Class::Subject))
            || listed(governor, &p.text)
    }

    /// `sì o no`.
    fn after_choice(&self) -> bool {
        self.previous().is_some_and(|p| self.class(p) == Some(Class::Or))
    }

    /// Infinito italiano, anche scritto con un errore.
    fn is_infinitive(&self, t: &Token, verdict: &dyn Fn(&str) -> Verdict) -> bool {
        let w = t.text.as_str();
        if t.kind != TokenKind::Word {
            return false;
        }
        if lexicon::italian_verbs(w).iter().any(|v| v.forms.has(Forms::INFINITIVE))
            || lexicon::split_enclitic(w).is_some_and(|(v, _)| v.forms == Forms::INFINITIVE)
        {
            return true;
        }
        let infinitive = |f: &str| {
            ["are", "ere", "ire", "rre", "arlo", "arla", "arli", "arle", "erlo", "erla", "irlo", "irla"]
                .iter()
                .any(|end| f.ends_with(end))
        };
        !lexicon::knows(w)
            && verdict(w) == Verdict::Unknown
            && lexicon::orders(Lang::It).iter().any(|f| infinitive(f) && one_slip(w, f))
    }

    /// Negazione scritta con un errore che il controllo parola per parola non può vedere.
    pub fn denial(&self, verdict: &dyn Fn(&str) -> Verdict) -> Option<Denial> {
        if let Some(whole) = self.split_contraction() {
            return Some(whole);
        }
        let certain = |right: &str| Some(Denial::Certain(self.at..self.at + 1, right.to_string()));
        let word = self.word();
        if self.lang == Lang::En {
            let next = self.get(self.at + 1).filter(|t| !t.is_punct());
            let helped = self.previous().is_some_and(|p| listed(AUXILIARY, &p.text));
            let act = || {
                // `do no change the API`, ma non `does no work` né `must no longer`.
                let verb = lexicon::english_verb(&next?.text).filter(|v| v.forms.has(Forms::IMPERATIVE));
                let object = self.get(self.at + 2)?;
                let named = object.kind == TokenKind::Code
                    || matches!(self.class(object), Some(Class::Det | Class::Demo | Class::Object));
                (verb.is_some() && named).then_some(())
            };
            return if helped && (next.is_some() && listed(NOT, word) || word == "no" && act().is_some()) {
                certain("not")
            } else {
                None
            };
        }
        // `nonmodificare`.
        if let Some(rest) = word.strip_prefix("non").filter(|r| lexicon::orders(Lang::It).iter().any(|f| f == r)) {
            return certain(&format!("non {rest}"));
        }
        let (slip, real) = (listed(NON.0, word), listed(NON.1, word));
        if !slip && !real && word != "mia" {
            return None;
        }
        let skipped = |t: &&Token| {
            self.class(t).is_some_and(|c| matches!(c, Class::Clitic | Class::Never | Class::Always)) || t.text == "più"
        };
        let next = self.words[self.at + 1..].iter().find(|t| !skipped(t))?;
        // `non più di 3 file`.
        if (word != "no" || self.opens()) && word != "mia" && next.is("di") && self.words[self.at + 1].is("più") {
            return certain("non");
        }
        if self.is_infinitive(next, verdict) {
            let right = if word == "mia" { "mai" } else { "non" };
            return match slip || self.opens() {
                true => certain(right),
                // `nel parser on usare regex`, ma anche `con il flag on scrivere il log`.
                false => (word != "mia" && !self.after_choice()).then_some(Denial::Doubt),
            };
        }
        let finite = self.class(next) == Some(Class::Aux)
            || next.kind == TokenKind::Word
                && lexicon::italian_verbs(&next.text).iter().any(|v| v.forms.has(Forms::THIRD))
                && lexicon::italian_nouns(&next.text).is_empty();
        match finite && word != "mia" && !self.after_choice() {
            true if slip => certain("non"),
            // `il bottone on funziona`, ma anche `con la modalità on funziona`.
            true => Some(Denial::Doubt),
            false => None,
        }
    }

    /// `don t`, `don;t`: due o tre parole per una sola.
    fn split_contraction(&self) -> Option<Denial> {
        let whole = format!("{}'t", self.word());
        if grammar_class(&whole, Lang::En) != Some(Class::Neg) {
            return None;
        }
        let gap = self.get(self.at + 1).filter(|t| t.is_punct() && t.text == ";").map_or(1, |_| 2);
        let tail = self.get(self.at + gap).filter(|t| t.text == "t")?;
        let glued = gap == 1 || tail.range.start == self.words[self.at].range.end + 1;
        glued.then(|| Denial::Certain(self.at..self.at + gap + 1, whole))
    }

    /// Refusi che sono parole vere, ma non dove stanno: `usa` scritto `isa` all'inizio di una
    /// richiesta, `per` scritto `pet` davanti a un articolo.
    pub fn common_slip(&self) -> Option<&'static str> {
        let (orders, grammar) = if self.lang == Lang::It { (ORDERS_IT, GRAMMAR_IT) } else { (ORDERS_EN, GRAMMAR_EN) };
        let find = |list: &[(&'static str, &str)]| list.iter().find(|(_, s)| listed(s, self.word())).map(|(w, _)| *w);
        if self.lang == Lang::It
            && let Some(right) = find(MISREAD_IT)
        {
            return Some(right);
        }
        let first = self.at == 0 && self.get(1).is_some_and(|t| !t.is_punct()) && !listed(REAL_STARTS, self.word());
        if (first || self.order() == Order::Sure)
            && let Some(right) = find(orders)
        {
            return Some(right);
        }
        // `more thn 3 files`, `rather tha X`.
        let compared = self.previous().is_some_and(|p| listed("more less fewer rather", &p.text));
        if self.lang == Lang::En && compared && listed("tha thn thsn then tham thab thna", self.word()) {
            return Some("than");
        }
        // `un pet`, `th` in fondo alla frase: lì la parola giusta non ci sta.
        let named = self.previous().is_some_and(|p| {
            matches!(self.class(p), Some(Class::Det | Class::Demo | Class::Di | Class::Clitic))
        });
        // `from`, se dopo c'è l'arrivo: `move the tests fro Jest to Vitest`.
        let source = self.word() == "fro" && self.words[self.at + 1..].iter().take(4).any(|t| t.is("to"));
        match source {
            true => Some("from"),
            false => find(grammar).filter(|_| self.leads() && !named && (self.at > 0 || self.word() != "el")),
        }
    }

    /// Quanto ci si aspetta qui il verbo di una richiesta.
    pub fn order(&self) -> Order {
        let mut p = self.at;
        let negated = |i: usize| i > 0 && matches!(self.class(&self.words[i - 1]), Some(Class::Neg | Class::Never));
        let light = |i: usize| match self.class(&self.words[i]) {
            Some(Class::Then | Class::Always | Class::Only) => true,
            // `non lo toccare`, ma non `si vede un errore`.
            Some(Class::Clitic) => negated(i),
            _ => listed("anche please just also now", &self.words[i].text),
        };
        while p > 0 && light(p - 1) {
            p -= 1;
        }
        let previous = p.checked_sub(1).and_then(|i| self.get(i));
        let governed = |t: &Token| {
            matches!(self.class(t), Some(Class::Neg | Class::Never))
                || listed("devi deve devono puoi può bisogna occorre must should can will favore senza", &t.text)
        };
        let next = self.get(self.at + 1);
        // `non sool aggiungere`: il verbo c'è già.
        let verb = next.is_some_and(|t| lexicon::italian_verbs(&t.text).iter().any(|v| v.forms.has(Forms::INFINITIVE)));
        match previous {
            Some(t) if governed(t) => return if verb { Order::No } else { Order::Bound },
            Some(t) if t.is_punct() || matches!(self.class(t), Some(Class::And | Class::But | Class::Or)) => {}
            Some(t) if t.text == "to" => return Order::Maybe,
            Some(_) => return Order::No,
            None => {}
        }
        let Some(next) = next else { return Order::Maybe };
        let object = match next.kind {
            TokenKind::Word => matches!(
                self.class(next),
                Some(Class::Det | Class::Demo | Class::NoDet | Class::Clitic | Class::Object | Class::All)
            ),
            TokenKind::Punct => false,
            _ => true,
        };
        if object { Order::Sure } else { Order::Maybe }
    }

    /// Vero dopo un articolo: ci vuole un nome.
    pub fn follows_an_article(&self) -> bool {
        self.previous().is_some_and(|p| {
            let articulated = self.lang == Lang::It && article_agreement(&p.text).0 != Gender::Unknown;
            articulated || self.lang == Lang::En && matches!(p.text.as_str(), "the" | "a" | "an")
        })
    }

    /// Vero dopo `usa`, `con`, `with`: ci sta il nome di una libreria che nessun dizionario ha.
    pub fn takes_a_tool(&self) -> bool {
        let users = "usa usare usando utilizza utilizzare adotta preferisci installa installare importa sostituisci con \
             tramite use using install import with via prefer adopt choose replace";
        let before = self.words[..self.at].iter().rev().find(|t| !matches!(self.class(t), Some(Class::Only | Class::Always)));
        before.is_some_and(|t| listed(users, &t.text) || self.class(t) == Some(Class::Prep) && self.lang == Lang::En)
    }

    /// Vero dove ci sta un ausiliare: dopo `non`, `che`, `si`, o davanti a un participio.
    pub fn takes_an_auxiliary(&self) -> bool {
        let before = self.previous().and_then(|t| self.class(t));
        matches!(before, Some(Class::Neg | Class::Rel | Class::Subject | Class::Clitic))
            || self.get(self.at + 1).is_some_and(|t| {
                lexicon::italian_verbs(&t.text).iter().any(|v| v.forms.has(Forms::PARTICIPLE.with(Forms::GERUND)))
            })
    }

    /// Vero se dopo c'è una parola che una preposizione, un articolo o una congiunzione può reggere.
    pub fn leads(&self) -> bool {
        let next = self.get(self.at + 1);
        next.is_some_and(|t| {
            !t.is_punct()
                && !matches!(
                    self.class(t),
                    Some(Class::Prep | Class::Di | Class::And | Class::Or | Class::But | Class::Then | Class::Aux)
                )
        })
    }

    /// Svantaggio di un articolo che non va d'accordo con il nome che segue: fra `nel` e `nei`, che
    /// sono alla stessa distanza da `nek`, quello giusto.
    pub fn leaves(&self, form: &str) -> f32 {
        let (gender, number) = article_agreement(form);
        let Some(next) = self.get(self.at + 1).filter(|_| self.lang == Lang::It && number != Number::Unknown) else {
            return 0.0;
        };
        let (g, n) = lexicon::noun_agreement(&next.text);
        let plural = n == Number::Plur;
        let against = g != Gender::Unknown && g != gender || plural != (number == Number::Plur);
        if against { 0.05 } else { 0.0 }
    }

    /// Svantaggio di una forma italiana che non va d'accordo con la parola che ha davanti: un verbo
    /// dopo un articolo, un nome dopo `si`, un femminile dopo `il`.
    pub fn mismatch(&self, form: &str) -> f32 {
        const AWAY: f32 = 0.3;
        let Some(p) = self.previous().filter(|p| self.lang == Lang::It && p.kind == TokenKind::Word) else { return 0.0 };
        let verbs = lexicon::italian_verbs(form);
        let name = !lexicon::italian_nouns(form).is_empty()
            || lexicon::italian_adjective(form).is_some()
            || lexicon::is_tech_name(form);
        let infinitive = verbs.iter().any(|v| v.forms.has(Forms::INFINITIVE));
        let finite = !verbs.is_empty() && !infinitive;
        let against = match (self.class(p), p.text.as_str()) {
            (class, "devi" | "deve" | "devono" | "puoi" | "può" | "possono" | "bisogna" | "occorre") => {
                class != Some(Class::Clitic) && !infinitive && grammar_class(form, self.lang).is_none()
            }
            (_, "si" | "ci" | "mi" | "ti" | "vi" | "ne") => verbs.is_empty() || infinitive,
            // `per lo stato`, ma `lo sta usando`.
            (Some(Class::Clitic), _) if finite => {
                let before = self.at.checked_sub(2).map(|i| &self.words[i]);
                let ordered = |t: &Token| lexicon::italian_verbs(&t.text).iter().any(|v| v.forms.has(Forms::IMPERATIVE));
                !name && before.is_some_and(|t| matches!(self.class(t), Some(Class::Prep | Class::Di)) || ordered(t))
            }
            (Some(Class::Clitic), article) => disagrees(article_agreement(article), form),
            (Some(Class::Det | Class::Demo | Class::Di | Class::Prep), article) => {
                finite && !name || disagrees(article_agreement(article), form)
            }
            // `librerie esterne`: un aggettivo va d'accordo con il nome.
            (None, noun) if lexicon::italian_adjective(form).is_some() => {
                lexicon::italian_verbs(noun).is_empty() && disagrees(lexicon::noun_agreement(noun), form)
            }
            _ => false,
        };
        // `bisogn usare`: davanti a un infinito ci sta un verbo che lo regge.
        let governs = listed("bisogna deve devi devono occorre può puoi possono vanno vorrei voglio", form)
            && self.get(self.at + 1).is_some_and(|t| t.text.ends_with("re") && !lexicon::italian_verbs(&t.text).is_empty());
        match against {
            true => AWAY,
            false if governs => -0.2,
            false => 0.0,
        }
    }
}

fn article_agreement(article: &str) -> (Gender, Number) {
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

/// Vero se genere o numero di `form` non sono quelli chiesti.
fn disagrees((gender, number): (Gender, Number), form: &str) -> bool {
    let (mut g, mut n) = lexicon::noun_agreement(form);
    // Un aggettivo in `-o` ha quattro desinenze.
    if g == Gender::Unknown && lexicon::italian_adjective(form).is_some_and(|a| a.ends_with('o')) {
        (g, n) = match form.as_bytes().last() {
            Some(b'o') => (Gender::Masc, Number::Sing),
            Some(b'a') => (Gender::Fem, Number::Sing),
            Some(b'i') => (Gender::Masc, Number::Plur),
            _ => (Gender::Fem, Number::Plur),
        };
    }
    g != Gender::Unknown && gender != Gender::Unknown && g != gender
        || n != Number::Unknown && number != Number::Unknown && n != number
}
