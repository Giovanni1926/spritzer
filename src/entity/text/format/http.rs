//! File `.http`/`.rest`: formatta il corpo di ogni richiesta quando è JSON o XML (dal
//! `Content-Type` o dal contenuto), con i formattatori `json` e `xml`. Il resto del file (righe di
//! richiesta, header, commenti, variabili, script di risposta) resta com'è; un corpo che non si
//! può formattare resta com'è. I segnaposto `{{variabile}}` valgono come valori JSON.

use super::{Options, FormatError, json, xml};
use crate::entity::http_file::BodyKind;

fn is_comment(t: &str) -> bool {
    t.starts_with('#') || t.starts_with("//")
}

fn is_var(t: &str) -> bool {
    t.starts_with('@') && t.contains('=')
}

/// Riga che chiude il corpo: script di risposta, redirezione o riferimento a una risposta.
fn is_post(t: &str) -> bool {
    let t = t.trim_start();
    t.starts_with("> ") || t.starts_with(">>") || t.starts_with("<>")
}

pub(crate) fn format(text: &str, opts: &Options) -> Result<String, FormatError> {
    let lines: Vec<&str> = text.split('\n').collect();
    let mut out: Vec<String> = Vec::with_capacity(lines.len());
    // Un blocco va da una riga `###` (inclusa) alla successiva (esclusa).
    let mut start = 0;
    while start < lines.len() {
        let mut end = start + 1;
        while end < lines.len() && !lines[end].trim_start().starts_with("###") {
            end += 1;
        }
        block(&lines[start..end], opts, &mut out);
        start = end;
    }
    Ok(out.join("\n"))
}

fn block(lines: &[&str], opts: &Options, out: &mut Vec<String>) {
    let keep = |out: &mut Vec<String>| out.extend(lines.iter().map(|l| l.to_string()));
    // Riga della richiesta: dopo righe vuote, commenti, `@nome` e variabili (la riga `###` è la prima).
    let mut i = usize::from(lines.first().is_some_and(|l| l.trim_start().starts_with("###")));
    while let Some(l) = lines.get(i) {
        let t = l.trim();
        if t.is_empty() || is_comment(t) || is_var(t) {
            i += 1;
        } else {
            break;
        }
    }
    if i >= lines.len() {
        return keep(out);
    }
    i += 1;
    // URL su più righe.
    while let Some(l) = lines.get(i) {
        let t = l.trim();
        if l.starts_with([' ', '\t']) && (t.starts_with('?') || t.starts_with('&')) {
            i += 1;
        } else {
            break;
        }
    }
    // Header fino alla prima riga vuota.
    let mut content_type: Option<String> = None;
    let body_start = loop {
        let Some(l) = lines.get(i) else { break lines.len() };
        let t = l.trim();
        if t.is_empty() {
            break i + 1;
        }
        if let Some((k, v)) = t.split_once(':')
            && !k.trim().is_empty()
            && !k.trim().contains(char::is_whitespace)
        {
            if k.trim().eq_ignore_ascii_case("content-type") {
                content_type = Some(v.trim().to_string());
            }
        } else if !is_comment(t) {
            break i;
        }
        i += 1;
    };
    let body_start = body_start.min(lines.len());
    let body_end = (body_start..lines.len()).find(|&k| is_post(lines[k])).unwrap_or(lines.len());
    // Righe vuote in fondo al corpo: restano com'erano.
    let mut content_end = body_end;
    while content_end > body_start && lines[content_end - 1].trim().is_empty() {
        content_end -= 1;
    }
    let body = lines[body_start..content_end].join("\n");
    out.extend(lines[..body_start].iter().map(|l| l.to_string()));
    match format_body(&body, content_type.as_deref(), opts) {
        Some(f) => out.extend(f.split('\n').map(str::to_string)),
        None => out.extend(lines[body_start..content_end].iter().map(|l| l.to_string())),
    }
    out.extend(lines[content_end..].iter().map(|l| l.to_string()));
}

fn format_body(body: &str, content_type: Option<&str>, opts: &Options) -> Option<String> {
    let t = body.trim_start();
    if t.is_empty() {
        return None;
    }
    let mut kind = BodyKind::of(content_type, body);
    if kind == BodyKind::Text && content_type.is_none_or(|c| c.trim().is_empty()) {
        kind = if t.starts_with('{') || t.starts_with('[') {
            BodyKind::Json
        } else if t.starts_with('<') && t[1..].starts_with(|c: char| c.is_alphabetic() || matches!(c, '?' | '!' | '_')) {
            BodyKind::Xml
        } else {
            kind
        };
    }
    match kind {
        BodyKind::Json => json::format(body.trim(), opts).ok(),
        BodyKind::Xml => xml::format(body.trim(), opts).ok(),
        _ => None,
    }
}
