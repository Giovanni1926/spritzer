//! File di unkernel inclusi nell'eseguibile (assets/unkernel/, compressi con gzip) e serviti
//! alla pagina host dall'origine interna `https://unkernel.spritzer/`.

use std::io::Read;
use std::sync::OnceLock;

/// Versione del pacchetto npm `unkernel` inclusa (vedi assets/unkernel/README.md).
pub const VERSION: &str = "0.3.0-261211-8c60aa6";

struct Asset {
    path: &'static str,
    mime: &'static str,
    gz: &'static [u8],
    data: OnceLock<Vec<u8>>,
}

macro_rules! asset {
    ($path:literal, $mime:literal, $file:literal) => {
        Asset { path: $path, mime: $mime, gz: include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/unkernel/", $file)), data: OnceLock::new() }
    };
}

static ASSETS: [Asset; 7] = [
    asset!("/dist/web.mjs", "text/javascript", "web.mjs.gz"),
    asset!("/dist/_chunks/core.mjs", "text/javascript", "core.mjs.gz"),
    asset!("/dist/_chunks/client.mjs", "text/javascript", "client.mjs.gz"),
    asset!("/dist/_chunks/vk-host.mjs", "text/javascript", "vk-host.mjs.gz"),
    asset!("/dist/_chunks/vk-shader.mjs", "text/javascript", "vk-shader.mjs.gz"),
    asset!("/dist/unkernel.wasm", "application/wasm", "unkernel.wasm.gz"),
    asset!("/alpine.erofs", "application/octet-stream", "alpine.erofs.gz"),
];

/// Testi in chiaro: pagina host e licenze.
const TEXTS: [(&str, &str, &str); 6] = [
    ("/", "text/html; charset=utf-8", HOST_HTML),
    ("/index.html", "text/html; charset=utf-8", HOST_HTML),
    ("/host.js", "text/javascript; charset=utf-8", include_str!("host.js")),
    ("/LICENSE", "text/plain; charset=utf-8", include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/unkernel/LICENSE"))),
    ("/LICENSE-MIT", "text/plain; charset=utf-8", include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/unkernel/LICENSE-MIT"))),
    ("/THIRD-PARTY.md", "text/markdown; charset=utf-8", include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/unkernel/THIRD-PARTY.md"))),
];

const HOST_HTML: &str = "<!doctype html><meta charset=utf-8><title>spritzer sandbox</title><script type=module src=/host.js></script>";

/// Contenuto e tipo MIME del file servito a `path`; i file compressi si decomprimono alla
/// prima richiesta e restano in memoria.
pub fn get(path: &str) -> Option<(&'static [u8], &'static str)> {
    if let Some((_, mime, text)) = TEXTS.iter().find(|(p, _, _)| *p == path) {
        return Some((text.as_bytes(), mime));
    }
    let a = ASSETS.iter().find(|a| a.path == path)?;
    let data = a.data.get_or_init(|| {
        let mut out = Vec::new();
        let _ = flate2::read::GzDecoder::new(a.gz).read_to_end(&mut out);
        out
    });
    Some((data.as_slice(), a.mime))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn assets_decompress() {
        let (wasm, mime) = get("/dist/unkernel.wasm").unwrap();
        assert_eq!((&wasm[..4], mime), (&b"\0asm"[..], "application/wasm"));
        let (js, _) = get("/dist/web.mjs").unwrap();
        assert!(std::str::from_utf8(js).unwrap().contains("createKernel"));
        assert!(get("/alpine.erofs").unwrap().0.len() > 1 << 20);
        assert!(get("/host.js").is_some() && get("/nope").is_none());
    }
}
