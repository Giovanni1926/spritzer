//! Codifiche compatte dell'indice (piano §3): varint LEB128, zigzag, front-coding delle chiavi
//! ordinate, posting list `(delta_file_id << 2) | ctx` e insiemi di bucket dei trigrammi in
//! forma adattiva (delta-varint se rari, bitset se comuni).
//!
//! Ondata 1, agente 1a. Tutte le funzioni di lettura restituiscono `None` su dati troncati o
//! malformati (mai panic).

use super::FileId;

/// Aggiunge `v` in LEB128 (7 bit per byte, bit alto = continua).
pub fn put_varint(out: &mut Vec<u8>, mut v: u64) {
    while v >= 0x80 {
        out.push((v as u8) | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

/// Legge un varint da `buf[*pos..]` e avanza `pos`.
pub fn get_varint(buf: &[u8], pos: &mut usize) -> Option<u64> {
    let mut v: u64 = 0;
    let mut p = *pos;
    for shift in (0..70).step_by(7) {
        let b = *buf.get(p)?;
        p += 1;
        let low = (b & 0x7f) as u64;
        if shift == 63 && low > 1 {
            return None; // oltre 64 bit
        }
        v |= low << shift;
        if b & 0x80 == 0 {
            *pos = p;
            return Some(v);
        }
    }
    None
}

/// Zigzag: interi con segno piccoli in varint piccoli.
pub fn zigzag(v: i64) -> u64 {
    ((v << 1) ^ (v >> 63)) as u64
}

/// Inverso di [`zigzag`].
pub fn unzigzag(u: u64) -> i64 {
    ((u >> 1) as i64) ^ -((u & 1) as i64)
}

/// Front-coding: scrive `cur` come (byte in comune con `prev`: varint, lunghezza del resto:
/// varint, resto).
pub fn front_encode(out: &mut Vec<u8>, prev: &[u8], cur: &[u8]) {
    let shared = prev.iter().zip(cur).take_while(|(a, b)| a == b).count();
    put_varint(out, shared as u64);
    put_varint(out, (cur.len() - shared) as u64);
    out.extend_from_slice(&cur[shared..]);
}

/// Inverso di [`front_encode`]: `key` contiene la chiave precedente e diventa quella letta.
pub fn front_decode(buf: &[u8], pos: &mut usize, key: &mut Vec<u8>) -> Option<()> {
    let mut p = *pos;
    let shared = usize::try_from(get_varint(buf, &mut p)?).ok()?;
    let rest = usize::try_from(get_varint(buf, &mut p)?).ok()?;
    if shared > key.len() || rest > buf.len().saturating_sub(p) {
        return None;
    }
    key.truncate(shared);
    key.extend_from_slice(&buf[p..p + rest]);
    *pos = p + rest;
    Some(())
}

/// Posting list dell'`IdIndex`: `ids` ordinati per `FileId` crescente, ciascuno con i bit `CTX_*`
/// (2 bit). Scrive il numero di voci e poi `((delta << 2) | ctx)` in varint.
pub fn encode_postings(out: &mut Vec<u8>, ids: &[(FileId, u8)]) {
    put_varint(out, ids.len() as u64);
    let mut prev: FileId = 0;
    for &(id, ctx) in ids {
        let delta = id.wrapping_sub(prev) as u64;
        put_varint(out, (delta << 2) | (ctx & 0b11) as u64);
        prev = id;
    }
}

/// Inverso di [`encode_postings`].
pub fn decode_postings(buf: &[u8], pos: &mut usize) -> Option<Vec<(FileId, u8)>> {
    let mut p = *pos;
    let n = usize::try_from(get_varint(buf, &mut p)?).ok()?;
    // Ogni voce occupa almeno un byte: un conteggio più grande è malformato.
    if n > buf.len().saturating_sub(p) {
        return None;
    }
    let mut v = Vec::with_capacity(n);
    let mut prev: u64 = 0;
    for _ in 0..n {
        let x = get_varint(buf, &mut p)?;
        prev = prev.checked_add(x >> 2)?;
        let id = FileId::try_from(prev).ok()?;
        v.push((id, (x & 0b11) as u8));
    }
    *pos = p;
    Some(v)
}

fn bitset_len(n_buckets: u32) -> usize {
    (n_buckets as usize).div_ceil(8)
}

/// Insieme di bucket di un trigramma (`buckets` crescenti, `< n_buckets`): delta-varint se
/// occupa meno del bitset di `ceil(n_buckets / 8)` byte, altrimenti bitset. Primo varint:
/// `(len << 1) | modo` (modo 0 = delta, 1 = bitset).
pub fn encode_buckets(out: &mut Vec<u8>, buckets: &[u32], n_buckets: u32) {
    let mut delta = Vec::new();
    let mut prev = 0u32;
    for &b in buckets {
        put_varint(&mut delta, b.wrapping_sub(prev) as u64);
        prev = b;
    }
    let bits = bitset_len(n_buckets);
    if delta.len() <= bits {
        put_varint(out, (buckets.len() as u64) << 1);
        out.extend_from_slice(&delta);
    } else {
        put_varint(out, ((buckets.len() as u64) << 1) | 1);
        let start = out.len();
        out.resize(start + bits, 0);
        for &b in buckets {
            out[start + (b as usize >> 3)] |= 1 << (b & 7);
        }
    }
}

/// Inverso di [`encode_buckets`].
pub fn decode_buckets(buf: &[u8], pos: &mut usize, n_buckets: u32) -> Option<Vec<u32>> {
    let mut p = *pos;
    let head = get_varint(buf, &mut p)?;
    let len = usize::try_from(head >> 1).ok()?;
    let mut v;
    if head & 1 == 0 {
        if len > buf.len().saturating_sub(p) {
            return None;
        }
        v = Vec::with_capacity(len);
        let mut prev: u64 = 0;
        for i in 0..len {
            let d = get_varint(buf, &mut p)?;
            if i > 0 && d == 0 {
                return None;
            }
            prev = prev.checked_add(d)?;
            if prev >= n_buckets as u64 {
                return None;
            }
            v.push(prev as u32);
        }
    } else {
        let bits = bitset_len(n_buckets);
        let raw = buf.get(p..p.checked_add(bits)?)?;
        p += bits;
        if len > n_buckets as usize {
            return None;
        }
        v = Vec::with_capacity(len);
        for (i, byte) in raw.iter().enumerate() {
            let mut b = *byte;
            while b != 0 {
                let bit = b.trailing_zeros() as usize;
                b &= b - 1;
                let id = i * 8 + bit;
                if id >= n_buckets as usize {
                    return None;
                }
                v.push(id as u32);
            }
        }
        if v.len() != len {
            return None;
        }
    }
    *pos = p;
    Some(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn varint_roundtrip() {
        for v in [0u64, 1, 127, 128, 300, u32::MAX as u64, u64::MAX - 1, u64::MAX] {
            let mut b = Vec::new();
            put_varint(&mut b, v);
            let mut p = 0;
            assert_eq!(get_varint(&b, &mut p), Some(v));
            assert_eq!(p, b.len());
        }
        let mut b = Vec::new();
        put_varint(&mut b, u64::MAX);
        assert_eq!(b.len(), 10);
        // Troncato e overflow.
        let mut p = 0;
        assert_eq!(get_varint(&b[..9], &mut p), None);
        assert_eq!(p, 0);
        let mut p = 0;
        assert_eq!(get_varint(&[0xff; 10], &mut p), None);
        let mut over = vec![0xff; 9];
        over.push(0x02);
        assert_eq!(get_varint(&over, &mut 0), None);
        assert_eq!(get_varint(&[], &mut 0), None);
    }

    #[test]
    fn zigzag_roundtrip() {
        for v in [0i64, 1, -1, 2, -2, i64::MAX, i64::MIN, 1_700_000_000] {
            assert_eq!(unzigzag(zigzag(v)), v);
        }
        assert_eq!(zigzag(-1), 1);
        assert_eq!(zigzag(1), 2);
    }

    #[test]
    fn front_coding_roundtrip() {
        let keys: Vec<&[u8]> = vec![b"", b"abc", b"abcd", b"abd", b"b", b"b"];
        let mut out = Vec::new();
        let mut prev: &[u8] = b"";
        for k in &keys {
            front_encode(&mut out, prev, k);
            prev = k;
        }
        let mut pos = 0;
        let mut key = Vec::new();
        for k in &keys {
            front_decode(&out, &mut pos, &mut key).unwrap();
            assert_eq!(&key[..], *k);
        }
        assert_eq!(pos, out.len());
        // Troncato / malformato.
        assert!(front_decode(&[5, 0], &mut 0, &mut Vec::new()).is_none()); // prefisso oltre la chiave
        assert!(front_decode(&[0, 200, 1], &mut 0, &mut Vec::new()).is_none()); // resto oltre il buffer
        assert!(front_decode(&[0, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x7f], &mut 0, &mut Vec::new()).is_none());
    }

    #[test]
    fn postings_roundtrip() {
        for list in [
            vec![],
            vec![(0u32, 1u8)],
            vec![(0, 3), (1, 2), (31, 1), (32, 1), (100_000, 2), (u32::MAX, 3)],
        ] {
            let mut b = Vec::new();
            encode_postings(&mut b, &list);
            let mut p = 0;
            assert_eq!(decode_postings(&b, &mut p).unwrap(), list);
            assert_eq!(p, b.len());
        }
        // Voce con scarto < 32 e flag: 1 byte.
        let mut b = Vec::new();
        encode_postings(&mut b, &[(5, 3), (9, 1)]);
        assert_eq!(b.len(), 3);
        // Conteggio enorme malevolo, troncato.
        let mut evil = Vec::new();
        put_varint(&mut evil, u64::MAX);
        assert!(decode_postings(&evil, &mut 0).is_none());
        assert!(decode_postings(&[3, 4], &mut 0).is_none());
        // Overflow del FileId.
        let mut ov = Vec::new();
        put_varint(&mut ov, 2);
        put_varint(&mut ov, (u32::MAX as u64) << 2);
        put_varint(&mut ov, 4 << 2);
        assert!(decode_postings(&ov, &mut 0).is_none());
    }

    #[test]
    fn buckets_adaptive() {
        let n = 1000;
        // Rado: delta. Denso: bitset. Vuoto e pieno.
        let sparse = vec![3u32, 400, 999];
        let dense: Vec<u32> = (0..n).filter(|b| b % 2 == 0).collect();
        let full: Vec<u32> = (0..n).collect();
        for (list, bitset) in [(vec![], false), (sparse, false), (dense, true), (full, true)] {
            let mut b = Vec::new();
            encode_buckets(&mut b, &list, n);
            let mode = get_varint(&b, &mut 0).unwrap() & 1;
            assert_eq!(mode == 1, bitset, "{} voci", list.len());
            let mut p = 0;
            assert_eq!(decode_buckets(&b, &mut p, n).unwrap(), list);
            assert_eq!(p, b.len());
            if bitset {
                assert!(b.len() <= 2 + 125);
            }
        }
        // Un solo bucket con n_buckets = 1.
        let mut b = Vec::new();
        encode_buckets(&mut b, &[0], 1);
        assert_eq!(decode_buckets(&b, &mut 0, 1).unwrap(), vec![0]);
    }

    #[test]
    fn buckets_malformed() {
        let n = 64;
        let mut b = Vec::new();
        encode_buckets(&mut b, &[1, 2, 60], n);
        for cut in 0..b.len() {
            assert!(decode_buckets(&b[..cut], &mut 0, n).is_none());
        }
        // Valore fuori dal range di n_buckets.
        assert!(decode_buckets(&b, &mut 0, 10).is_none());
        // Lunghezza malevola.
        let mut evil = Vec::new();
        put_varint(&mut evil, u64::MAX);
        assert!(decode_buckets(&evil, &mut 0, n).is_none());
        // Bitset con conteggio incoerente.
        let mut bad = vec![(5 << 1) | 1];
        bad.extend_from_slice(&[0b11, 0, 0, 0, 0, 0, 0, 0]);
        assert!(decode_buckets(&bad, &mut 0, n).is_none());
    }
}
