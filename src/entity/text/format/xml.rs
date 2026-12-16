//! XML e HTML: rientro di 2 per gli elementi che contengono solo elementi (e commenti). Il testo
//! significativo non cambia mai: gli elementi con testo (anche misto), `<pre>`, `<textarea>`,
//! `<script>`, `<style>`, quelli con `xml:space="preserve"` e, in HTML, i contenitori con
//! elementi in linea restano com'erano, riga per riga. Le dichiarazioni, i commenti, i CDATA e i
//! tag (attributi compresi) si copiano tali e quali.

use super::{Options, FormatError, changed, invalid};
use crate::entity::i18n::{fill, tr};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ek {
    Text,
    Open,
    SelfClose,
    Close,
    Comment,
    Cdata,
    Pi,
    Doctype,
}

#[derive(Clone, Debug)]
struct Ev {
    k: Ek,
    s: usize,
    e: usize,
    /// Nome dell'elemento (byte).
    name: (usize, usize),
}

const VOID: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source", "track", "wbr", "command", "keygen",
];
const RAW: &[&str] = &["pre", "textarea", "script", "style"];
/// Elementi in linea: lo spazio fra loro conta, quindi il contenitore non si rimette a capo.
const INLINE: &[&str] = &[
    "a", "abbr", "b", "bdi", "bdo", "big", "br", "button", "cite", "code", "data", "del", "dfn", "em", "font", "i", "img", "input", "ins",
    "kbd", "label", "mark", "meter", "nobr", "object", "output", "progress", "q", "s", "samp", "select", "small", "span", "strike", "strong",
    "sub", "sup", "svg", "textarea", "time", "tt", "u", "var", "wbr",
];

fn looks_html(text: &str) -> bool {
    let low = text.to_ascii_lowercase();
    ["<!doctype html", "<html", "<body", "<head", "<div", "<p>", "<p ", "<ul", "<li", "<br", "<span", "<table", "<img", "<input", "<script"]
        .iter()
        .any(|p| low.contains(p))
}

fn name_byte(c: u8) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, b'_' | b':' | b'-' | b'.') || c >= 0x80
}

fn find_from(text: &str, from: usize, pat: &str) -> Option<usize> {
    text.get(from..)?.find(pat).map(|p| from + p)
}

/// Prima occorrenza (maiuscole indifferenti) di `pat` (minuscolo) da `from`.
fn find_ci(b: &[u8], from: usize, pat: &[u8]) -> Option<usize> {
    if pat.is_empty() || b.len() < pat.len() {
        return None;
    }
    (from..=b.len() - pat.len()).find(|&i| b[i..i + pat.len()].eq_ignore_ascii_case(pat))
}

fn scan(text: &str, html: bool) -> Result<Vec<Ev>, FormatError> {
    let b = text.as_bytes();
    let n = b.len();
    let mut out: Vec<Ev> = Vec::new();
    let mut i = 0;
    let none = (0, 0);
    while i < n {
        if b[i] != b'<' {
            let e = text[i..].find('<').map_or(n, |p| i + p);
            out.push(Ev { k: Ek::Text, s: i, e, name: none });
            i = e;
            continue;
        }
        let s = i;
        if text[i..].starts_with("<!--") {
            let Some(p) = find_from(text, i + 4, "-->") else { return Err(invalid(text, s, tr("commento non chiuso").to_string())) };
            out.push(Ev { k: Ek::Comment, s, e: p + 3, name: none });
            i = p + 3;
        } else if text[i..].starts_with("<![CDATA[") {
            let Some(p) = find_from(text, i + 9, "]]>") else { return Err(invalid(text, s, tr("sezione CDATA non chiusa").to_string())) };
            out.push(Ev { k: Ek::Cdata, s, e: p + 3, name: none });
            i = p + 3;
        } else if text[i..].starts_with("<?") {
            let Some(p) = find_from(text, i + 2, "?>") else { return Err(invalid(text, s, tr("istruzione «<?» non chiusa").to_string())) };
            out.push(Ev { k: Ek::Pi, s, e: p + 2, name: none });
            i = p + 2;
        } else if text[i..].starts_with("<!") {
            // `<!DOCTYPE …>` con eventuale sottoinsieme interno `[ … ]`.
            let (mut j, mut depth, mut q) = (i + 2, 0i32, 0u8);
            loop {
                let Some(&c) = b.get(j) else { return Err(invalid(text, s, tr("tag non chiuso").to_string())) };
                if q != 0 {
                    if c == q {
                        q = 0;
                    }
                } else {
                    match c {
                        b'"' | b'\'' => q = c,
                        b'[' => depth += 1,
                        b']' => depth -= 1,
                        b'>' if depth <= 0 => break,
                        _ => {}
                    }
                }
                j += 1;
            }
            out.push(Ev { k: Ek::Doctype, s, e: j + 1, name: none });
            i = j + 1;
        } else if b.get(i + 1) == Some(&b'/') {
            let ns = i + 2;
            let mut j = ns;
            while j < n && name_byte(b[j]) {
                j += 1;
            }
            if j == ns {
                return Err(invalid(text, s, tr("tag di chiusura senza nome").to_string()));
            }
            let mut e = j;
            while e < n && b[e].is_ascii_whitespace() {
                e += 1;
            }
            if b.get(e) != Some(&b'>') {
                return Err(invalid(text, s, tr("tag non chiuso").to_string()));
            }
            out.push(Ev { k: Ek::Close, s, e: e + 1, name: (ns, j) });
            i = e + 1;
        } else if b.get(i + 1).is_some_and(|&c| c.is_ascii_alphabetic() || c == b'_' || c == b':' || c >= 0x80) {
            let ns = i + 1;
            let mut j = ns;
            while j < n && name_byte(b[j]) {
                j += 1;
            }
            let ne = j;
            let mut q = 0u8;
            loop {
                let Some(&c) = b.get(j) else { return Err(invalid(text, s, tr("tag non chiuso").to_string())) };
                if q != 0 {
                    if c == q {
                        q = 0;
                    }
                } else if c == b'"' || c == b'\'' {
                    q = c;
                } else if c == b'>' {
                    break;
                }
                j += 1;
            }
            let selfc = b[j - 1] == b'/' && q == 0 && j > ne;
            let k = if selfc { Ek::SelfClose } else { Ek::Open };
            out.push(Ev { k, s, e: j + 1, name: (ns, ne) });
            i = j + 1;
            if html && k == Ek::Open {
                let name = text[ns..ne].to_ascii_lowercase();
                if matches!(name.as_str(), "script" | "style" | "textarea") {
                    let pat = format!("</{name}");
                    let Some(p) = find_ci(b, i, pat.as_bytes()) else { return Err(invalid(text, s, fill("manca la chiusura di «{}»", &[&format!("<{name}>")]))) };
                    if p > i {
                        out.push(Ev { k: Ek::Text, s: i, e: p, name: none });
                    }
                    i = p;
                }
            }
        } else {
            return Err(invalid(text, s, tr("carattere «<» inatteso").to_string()));
        }
    }
    Ok(out)
}

#[derive(Clone, Copy, Debug)]
enum Kid {
    /// Testo (anche CDATA): intervallo di byte.
    Text(usize, usize),
    /// Commento, istruzione, dichiarazione.
    Other(usize, usize),
    Node(usize),
}

struct Node {
    /// Inizio del tag di apertura / del tag di chiusura / fine dell'elemento / fine del tag di apertura.
    s: usize,
    open_e: usize,
    close_s: usize,
    e: usize,
    kids: Vec<Kid>,
    name: String,
    /// Si copia com'è.
    raw: bool,
}

fn blank(text: &str, s: usize, e: usize) -> bool {
    text[s..e].trim().is_empty()
}

pub(crate) fn format(text: &str, opts: &Options) -> Result<String, FormatError> {
    let html = looks_html(text);
    let evs = scan(text, html)?;
    let mut nodes: Vec<Node> = Vec::new();
    let mut root: Vec<Kid> = Vec::new();
    let mut stack: Vec<usize> = Vec::new();
    for ev in &evs {
        // Contenitore corrente (`None` = radice).
        let parent = stack.last().copied();
        let push = |nodes: &mut Vec<Node>, root: &mut Vec<Kid>, k: Kid| match parent {
            None => root.push(k),
            Some(p) => nodes[p].kids.push(k),
        };
        match ev.k {
            Ek::Text | Ek::Cdata => push(&mut nodes, &mut root, Kid::Text(ev.s, ev.e)),
            Ek::Comment | Ek::Pi | Ek::Doctype => push(&mut nodes, &mut root, Kid::Other(ev.s, ev.e)),
            Ek::Open | Ek::SelfClose => {
                let name = text[ev.name.0..ev.name.1].to_string();
                let lname = name.to_ascii_lowercase();
                let void = ev.k == Ek::SelfClose || (html && VOID.contains(&lname.as_str()));
                let id = nodes.len();
                nodes.push(Node { s: ev.s, open_e: ev.e, close_s: ev.e, e: ev.e, kids: Vec::new(), name: if html { lname } else { name }, raw: false });
                push(&mut nodes, &mut root, Kid::Node(id));
                if !void {
                    stack.push(id);
                }
            }
            Ek::Close => {
                let name = &text[ev.name.0..ev.name.1];
                let Some(id) = stack.pop() else {
                    return Err(invalid(text, ev.s, fill("chiusura «{}» senza apertura", &[&format!("</{name}>")])));
                };
                let same = if html { nodes[id].name.eq_ignore_ascii_case(name) } else { nodes[id].name == name };
                if !same {
                    return Err(invalid(text, ev.s, fill("atteso «{}»", &[&format!("</{}>", nodes[id].name)])));
                }
                nodes[id].close_s = ev.s;
                nodes[id].e = ev.e;
                classify(text, &mut nodes, id, html);
            }
        }
    }
    if let Some(&id) = stack.last() {
        return Err(invalid(text, nodes[id].s, fill("manca la chiusura di «{}»", &[&format!("<{}>", nodes[id].name)])));
    }
    // Elementi senza chiusura (vuoti o auto-chiusi): si copiano.
    for n in nodes.iter_mut() {
        if n.e == n.open_e {
            n.raw = true;
        }
    }
    let unit = opts.unit(2);
    let mut out = String::with_capacity(text.len() + text.len() / 4);
    enum Item {
        Kid(Kid, usize),
        Close(usize, usize),
    }
    let mut work: Vec<Item> = root.iter().rev().map(|&k| Item::Kid(k, 0)).collect();
    let line = |out: &mut String, depth: usize, s: &str| {
        if !out.is_empty() {
            out.push('\n');
        }
        for _ in 0..depth {
            out.push_str(&unit);
        }
        out.push_str(s);
    };
    while let Some(it) = work.pop() {
        match it {
            Item::Kid(Kid::Text(s, e), d) => {
                if !blank(text, s, e) {
                    line(&mut out, d, text[s..e].trim());
                }
            }
            Item::Kid(Kid::Other(s, e), d) => line(&mut out, d, &text[s..e]),
            Item::Kid(Kid::Node(id), d) => {
                let n = &nodes[id];
                if n.raw {
                    line(&mut out, d, &text[n.s..n.e]);
                } else {
                    line(&mut out, d, &text[n.s..n.open_e]);
                    work.push(Item::Close(id, d));
                    for &k in n.kids.iter().rev() {
                        if !matches!(k, Kid::Text(..)) {
                            work.push(Item::Kid(k, d + 1));
                        }
                    }
                }
            }
            Item::Close(id, d) => line(&mut out, d, &text[nodes[id].close_s..nodes[id].e]),
        }
    }
    // Verifica: stessi token significativi prima e dopo.
    let sig = |s: &str| -> Result<Vec<(Ek, String)>, FormatError> {
        Ok(scan(s, html)?.into_iter().filter(|e| !(e.k == Ek::Text && s[e.s..e.e].trim().is_empty())).map(|e| (e.k, s[e.s..e.e].to_string())).collect())
    };
    let norm = |v: Vec<(Ek, String)>| -> Vec<(Ek, String)> { v.into_iter().map(|(k, t)| (k, if k == Ek::Text { t.trim().to_string() } else { t })).collect() };
    let (a, b) = (sig(text)?, sig(&out).map_err(|_| changed(text))?);
    // Il testo dei nodi di solo testo si confronta senza gli spazi ai bordi (si riallineano le righe).
    if norm(a) != norm(b) {
        return Err(changed(text));
    }
    Ok(out)
}

/// Decide se l'elemento `id` (appena chiuso) si può rimettere a capo o va copiato com'è.
fn classify(text: &str, nodes: &mut [Node], id: usize, html: bool) {
    let n = &nodes[id];
    let preserve = {
        let open = text[n.s..n.open_e].to_ascii_lowercase();
        open.contains("xml:space") && open.contains("preserve")
    };
    let mut elements = 0;
    let mut mixed = false;
    let mut inline = false;
    for k in &n.kids {
        match *k {
            Kid::Text(s, e) => {
                if !blank(text, s, e) {
                    mixed = true;
                }
            }
            Kid::Other(..) => elements += 1,
            Kid::Node(c) => {
                elements += 1;
                if html && INLINE.contains(&nodes[c].name.as_str()) {
                    inline = true;
                }
            }
        }
    }
    let raw = preserve || mixed || inline || elements == 0 || (html && RAW.contains(&n.name.as_str()));
    nodes[id].raw = raw;
}
