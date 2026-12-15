//! Lettura di un file da un archivio zip in memoria (metodi «stored» e «deflate»): serve per
//! prendere il driver gestito di Oracle dal pacchetto NuGet (`.nupkg` è uno zip).

use std::io::Read;

fn u16_at(b: &[u8], i: usize) -> Option<usize> {
    b.get(i..i + 2).map(|s| u16::from_le_bytes([s[0], s[1]]) as usize)
}

fn u32_at(b: &[u8], i: usize) -> Option<usize> {
    b.get(i..i + 4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]) as usize)
}

/// Contenuto del file `name` (percorso nell'archivio, `/` come separatore), al più `max` byte.
/// `None` se non c'è, se l'archivio è rovinato o usa un metodo diverso da stored/deflate.
pub fn entry(zip: &[u8], name: &str, max: usize) -> Option<Vec<u8>> {
    // Fine della directory centrale: firma 0x06054b50 negli ultimi 64 KB.
    let from = zip.len().saturating_sub(22 + 65_535);
    let eocd = (from..=zip.len().checked_sub(22)?).rev().find(|&i| zip[i..i + 4] == [0x50, 0x4b, 0x05, 0x06])?;
    let count = u16_at(zip, eocd + 10)?;
    let mut p = u32_at(zip, eocd + 16)?;
    for _ in 0..count {
        if zip.get(p..p + 4)? != [0x50, 0x4b, 0x01, 0x02] {
            return None;
        }
        let method = u16_at(zip, p + 10)?;
        let csize = u32_at(zip, p + 20)?;
        let usize_ = u32_at(zip, p + 24)?;
        let nlen = u16_at(zip, p + 28)?;
        let elen = u16_at(zip, p + 30)?;
        let clen = u16_at(zip, p + 32)?;
        let local = u32_at(zip, p + 42)?;
        let fname = zip.get(p + 46..p + 46 + nlen)?;
        p += 46 + nlen + elen + clen;
        if fname != name.as_bytes() {
            continue;
        }
        if usize_ > max {
            return None;
        }
        if zip.get(local..local + 4)? != [0x50, 0x4b, 0x03, 0x04] {
            return None;
        }
        let start = local + 30 + u16_at(zip, local + 26)? + u16_at(zip, local + 28)?;
        let data = zip.get(start..start + csize)?;
        return match method {
            0 => Some(data.to_vec()),
            8 => {
                let mut out = Vec::with_capacity(usize_);
                flate2::read::DeflateDecoder::new(data).take(max as u64 + 1).read_to_end(&mut out).ok()?;
                (out.len() == usize_).then_some(out)
            }
            _ => None,
        };
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    /// Zip minimo con un file per metodo: (nome, contenuto, deflate).
    fn make(files: &[(&str, &[u8], bool)]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut central = Vec::new();
        for (name, data, deflate) in files {
            let body = if *deflate {
                let mut e = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
                e.write_all(data).unwrap();
                e.finish().unwrap()
            } else {
                data.to_vec()
            };
            let method: u16 = if *deflate { 8 } else { 0 };
            let local = out.len() as u32;
            out.extend_from_slice(&[0x50, 0x4b, 0x03, 0x04, 20, 0, 0, 0]);
            out.extend_from_slice(&method.to_le_bytes());
            out.extend_from_slice(&[0; 8]); // ora, data, crc (non controllati)
            out.extend_from_slice(&(body.len() as u32).to_le_bytes());
            out.extend_from_slice(&(data.len() as u32).to_le_bytes());
            out.extend_from_slice(&(name.len() as u16).to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(name.as_bytes());
            out.extend_from_slice(&body);
            central.extend_from_slice(&[0x50, 0x4b, 0x01, 0x02, 20, 0, 20, 0, 0, 0]);
            central.extend_from_slice(&method.to_le_bytes());
            central.extend_from_slice(&[0; 8]);
            central.extend_from_slice(&(body.len() as u32).to_le_bytes());
            central.extend_from_slice(&(data.len() as u32).to_le_bytes());
            central.extend_from_slice(&(name.len() as u16).to_le_bytes());
            central.extend_from_slice(&[0; 12]);
            central.extend_from_slice(&local.to_le_bytes());
            central.extend_from_slice(name.as_bytes());
        }
        let at = out.len() as u32;
        let n = files.len() as u16;
        out.extend_from_slice(&central);
        out.extend_from_slice(&[0x50, 0x4b, 0x05, 0x06, 0, 0, 0, 0]);
        out.extend_from_slice(&n.to_le_bytes());
        out.extend_from_slice(&n.to_le_bytes());
        out.extend_from_slice(&(central.len() as u32).to_le_bytes());
        out.extend_from_slice(&at.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out
    }

    #[test]
    fn reads_stored_and_deflated_entries() {
        let big = b"ciao ".repeat(1000);
        let z = make(&[("a.txt", b"uno", false), ("lib/net462/x.dll", &big, true)]);
        assert_eq!(entry(&z, "a.txt", 100).as_deref(), Some(&b"uno"[..]));
        assert_eq!(entry(&z, "lib/net462/x.dll", 10_000), Some(big.clone()));
        assert_eq!(entry(&z, "lib/net462/x.dll", 100), None);
        assert_eq!(entry(&z, "manca", 100), None);
        assert_eq!(entry(b"non zip", "a.txt", 100), None);
    }
}
