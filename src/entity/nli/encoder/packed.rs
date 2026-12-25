//! Pesi a 4 bit: restano compressi in memoria e si aprono un blocco alla volta dentro il prodotto.
//!
//! Ogni riga (un'uscita) è divisa in gruppi di [`GROUP`] numeri, in 16 byte: i primi 16 numeri nei
//! bit bassi, gli altri 16 in quelli alti. Ogni gruppo ha la sua scala e il suo zero:
//! `peso = (numero - zero) · scala`.

/// Numeri con la stessa scala.
pub const GROUP: usize = 32;
/// Byte di un gruppo.
pub const BYTES: usize = GROUP / 2;
/// Pesi aperti insieme (768 KB): con blocchi più piccoli il prodotto ricopia più spesso gli
/// ingressi ed è più lento.
const BLOCK: usize = 192 * 1024;

/// Matrice uscite × ingressi compressa.
#[derive(Clone, Copy)]
pub struct Packed<'a> {
    pub weight: &'a [u8],
    pub scale: &'a [f32],
    pub zero: &'a [u8],
}

/// `out = x · Wᵀ + out`: `x` ha una riga di `inputs` valori per token, `out` una di `outputs`.
/// `inputs` è un multiplo di [`GROUP`]; `buffer` è lo spazio per i pesi aperti.
pub fn product_added(w: Packed, rows: usize, inputs: usize, outputs: usize, x: &[f32], out: &mut [f32], buffer: &mut Vec<f32>) {
    let groups = inputs / GROUP;
    assert!(groups > 0 && inputs % GROUP == 0 && x.len() >= rows * inputs && out.len() >= rows * outputs);
    assert!(w.weight.len() == outputs * groups * BYTES && w.scale.len() == outputs * groups && w.zero.len() == outputs * groups);
    if rows == 0 {
        return;
    }
    let size = (BLOCK / inputs).clamp(1, outputs.max(1));
    if buffer.len() < size * inputs {
        buffer.resize(size * inputs, 0.0);
    }
    for from in (0..outputs).step_by(size) {
        let n = size.min(outputs - from);
        let g = from * groups..(from + n) * groups;
        unpack(&w.weight[g.start * BYTES..g.end * BYTES], &w.scale[g.clone()], &w.zero[g], &mut buffer[..n * inputs]);
        // SAFETY: `buffer` ha n × inputs valori, `x` rows × inputs e `out` rows × outputs, con
        // from + n <= outputs; `out` è presa in modo esclusivo.
        unsafe {
            matrixmultiply::sgemm(
                n, inputs, rows, 1.0,
                buffer.as_ptr(), inputs as isize, 1,
                x.as_ptr(), 1, inputs as isize,
                1.0,
                out.as_mut_ptr().add(from), 1, outputs as isize,
            );
        }
    }
}

/// Apre i gruppi di `packed`, uno per ogni scala.
fn unpack(packed: &[u8], scale: &[f32], zero: &[u8], out: &mut [f32]) {
    #[cfg(target_arch = "x86_64")]
    if is_x86_feature_detected!("avx2") && is_x86_feature_detected!("fma") {
        // SAFETY: il processore ha AVX2 e FMA.
        return unsafe { unpack_wide(packed, scale, zero, out) };
    }
    unpack_plain(packed, scale, zero, out);
}

fn unpack_plain(packed: &[u8], scale: &[f32], zero: &[u8], out: &mut [f32]) {
    let (blocks, outs) = (packed.as_chunks::<BYTES>().0, out.as_chunks_mut::<GROUP>().0);
    for (((block, scale), zero), out) in blocks.iter().zip(scale).zip(zero).zip(outs) {
        let zero = *zero as f32;
        let (low, high) = out.split_at_mut(BYTES);
        for ((byte, low), high) in block.iter().zip(low).zip(high) {
            *low = ((byte & 15) as f32 - zero) * scale;
            *high = ((byte >> 4) as f32 - zero) * scale;
        }
    }
}

/// Come [`unpack_plain`], con le istruzioni scritte a mano: da solo il compilatore produce un ciclo
/// circa quattro volte più lento.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
fn unpack_wide(packed: &[u8], scale: &[f32], zero: &[u8], out: &mut [f32]) {
    use std::arch::x86_64::*;
    let (blocks, outs) = (packed.as_chunks::<BYTES>().0, out.as_chunks_mut::<GROUP>().0);
    let low = _mm_set1_epi8(15);
    for (((block, scale), zero), out) in blocks.iter().zip(scale).zip(zero).zip(outs) {
        let (scale, shift) = (_mm256_set1_ps(*scale), _mm256_set1_ps(*zero as f32 * *scale));
        // SAFETY: si leggono 16 byte e si scrivono 32 valori, quanti ne hanno i due blocchi.
        unsafe {
            let bytes = _mm_loadu_si128(block.as_ptr().cast());
            for (half, q) in [_mm_and_si128(bytes, low), _mm_and_si128(_mm_srli_epi16::<4>(bytes), low)].into_iter().enumerate() {
                let to = out.as_mut_ptr().add(BYTES * half);
                _mm256_storeu_ps(to, _mm256_fmsub_ps(_mm256_cvtepi32_ps(_mm256_cvtepu8_epi32(q)), scale, shift));
                _mm256_storeu_ps(to.add(8), _mm256_fmsub_ps(_mm256_cvtepi32_ps(_mm256_cvtepu8_epi32(_mm_srli_si128::<8>(q))), scale, shift));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Pesi finti: byte, scale e zeri diversi per ogni gruppo.
    fn sample(groups: usize) -> (Vec<u8>, Vec<f32>, Vec<u8>) {
        let bytes = (0..groups * BYTES).map(|i| (i * 73 + 11) as u8).collect();
        (bytes, (0..groups).map(|i| 0.01 * (i + 1) as f32).collect(), (0..groups).map(|i| (i * 5 % 16) as u8).collect())
    }

    #[test]
    fn low_bits_come_first_and_both_builds_agree() {
        let mut one = [0.0; GROUP];
        let mut bytes = [0u8; BYTES];
        (bytes[0], bytes[15]) = (0x2F, 0x81);
        unpack(&bytes, &[0.5], &[1], &mut one);
        assert_eq!((one[0], one[15], one[16], one[31]), (7.0, 0.0, 0.5, 3.5));
        let (bytes, scale, zero) = sample(20);
        let (mut a, mut b) = (vec![0.0; 20 * GROUP], vec![0.0; 20 * GROUP]);
        unpack(&bytes, &scale, &zero, &mut a);
        unpack_plain(&bytes, &scale, &zero, &mut b);
        assert!(a.iter().zip(&b).all(|(a, b)| (a - b).abs() < 1e-6));
    }

    #[test]
    fn product_matches_the_open_matrix_over_many_blocks() {
        // Righe larghe abbastanza da fare più di un blocco.
        let (rows, inputs, outputs) = (2, 4096, 100);
        let (weight, scale, zero) = sample(inputs / GROUP * outputs);
        let mut open = vec![0.0; inputs * outputs];
        unpack_plain(&weight, &scale, &zero, &mut open);
        let x: Vec<f32> = (0..rows * inputs).map(|i| ((i * 31 % 17) as f32 - 8.0) * 0.01).collect();
        let mut out = vec![1.0; rows * outputs];
        product_added(Packed { weight: &weight, scale: &scale, zero: &zero }, rows, inputs, outputs, &x, &mut out, &mut Vec::new());
        for r in 0..rows {
            for o in [0, 47, 48, 95, 96, 99] {
                let want = 1.0 + open[o * inputs..][..inputs].iter().zip(&x[r * inputs..]).map(|(a, b)| *a as f64 * *b as f64).sum::<f64>();
                let got = out[r * outputs + o] as f64;
                assert!((got - want).abs() <= 1e-3 * want.abs().max(1.0), "{r} {o}: {got} {want}");
            }
        }
    }
}
