//! Operazioni sui vettori dell'encoder. Ogni ciclo è scritto una volta e compilato due: per AVX2 e
//! FMA, scelti all'avvio se il processore li ha, e per il minimo dell'architettura.

/// Matrice dentro una fetta: righe (o colonne, se trasposta) distanti il secondo numero.
#[derive(Clone, Copy)]
pub enum View<'a> {
    Rows(&'a [f32], usize),
    Columns(&'a [f32], usize),
}

impl View<'_> {
    /// Puntatore, distanza fra le righe e fra le colonne; si ferma se la matrice esce dalla fetta.
    fn parts(&self, rows: usize, cols: usize) -> (*const f32, isize, isize) {
        let (data, step, lines, width) = match self {
            View::Rows(data, step) => (data, *step, rows, cols),
            View::Columns(data, step) => (data, *step, cols, rows),
        };
        assert!(lines == 0 || (lines - 1) * step + width <= data.len());
        match self {
            View::Rows(..) => (data.as_ptr(), step as isize, 1),
            View::Columns(..) => (data.as_ptr(), 1, step as isize),
        }
    }
}

/// `c = scale · a × b`, con `a` m×k, `b` k×n e le righe di `c` distanti `step`.
#[allow(clippy::too_many_arguments)]
pub fn product(m: usize, k: usize, n: usize, scale: f32, a: View, b: View, c: &mut [f32], step: usize) {
    let ((a, a_row, a_col), (b, b_row, b_col)) = (a.parts(m, k), b.parts(k, n));
    assert!(n <= step && (m == 0 || (m - 1) * step + n <= c.len()));
    // SAFETY: le tre matrici stanno nelle loro fette; `c` è presa in modo esclusivo e le sue righe
    // non si sovrappongono.
    unsafe { matrixmultiply::sgemm(m, k, n, scale, a, a_row, a_col, b, b_row, b_col, 0.0, c.as_mut_ptr(), step as isize, 1) }
}

/// `c = a × b + c`, tutte per righe e senza spazi: `a` m×k, `b` k×n, `c` m×n.
pub fn product_added(m: usize, k: usize, n: usize, a: &[f32], b: &[f32], c: &mut [f32]) {
    /// Colonne di `b` per giro: il blocco copiato da `matrixmultiply` resta nella cache di
    /// secondo livello e la sua memoria di lavoro resta piccola.
    const COLUMNS: usize = 192;
    assert!(a.len() >= m * k && b.len() >= k * n && c.len() >= m * n);
    for from in (0..n).step_by(COLUMNS) {
        let width = COLUMNS.min(n - from);
        // SAFETY: gli intervalli sono controllati qui sopra; ogni giro scrive colonne diverse.
        unsafe {
            matrixmultiply::sgemm(
                m, k, width, 1.0,
                a.as_ptr(), k as isize, 1,
                b.as_ptr().add(from), n as isize, 1,
                1.0,
                c.as_mut_ptr().add(from), n as isize, 1,
            );
        }
    }
}

/// Definisce `$name` che sceglie fra le due compilazioni di `$body`.
macro_rules! two_builds {
    ($(#[$doc:meta])* $vis:vis fn $name:ident($($arg:ident: $ty:ty),*) = $body:ident) => {
        $(#[$doc])*
        $vis fn $name($($arg: $ty),*) {
            #[cfg(target_arch = "x86_64")]
            {
                #[target_feature(enable = "avx2,fma")]
                fn wide($($arg: $ty),*) {
                    $body::<true>($($arg),*)
                }
                if is_x86_feature_detected!("avx2") && is_x86_feature_detected!("fma") {
                    // SAFETY: il processore ha AVX2 e FMA.
                    return unsafe { wide($($arg),*) };
                }
            }
            // Su ARM64 la moltiplicazione con somma c'è sempre.
            $body::<{ cfg!(target_arch = "aarch64") }>($($arg),*)
        }
    };
}

two_builds! {
    /// GELU esatta sul posto: `x · (1 + erf(x / √2)) / 2`.
    pub fn gelu(x: &mut [f32]) = gelu_body
}

two_builds! {
    /// Somma `add` a `x` e normalizza ogni riga di `gain.len()` valori (LayerNorm).
    pub fn add_and_norm(x: &mut [f32], add: &[f32], gain: &[f32], bias: &[f32], eps: f32) = norm_body
}

two_builds! {
    /// Softmax di ogni riga di `width` valori.
    pub fn softmax(x: &mut [f32], width: usize) = softmax_body
}

/// `a · b + c`; senza FMA `mul_add` sarebbe una chiamata lenta.
#[inline(always)]
fn fma<const FMA: bool>(a: f32, b: f32, c: f32) -> f32 {
    if FMA { a.mul_add(b, c) } else { a * b + c }
}

/// Esponenziale (errore relativo sotto 1e-7) per `x <= 88`; sotto -87 vale come -87.
#[inline(always)]
fn exp<const FMA: bool>(x: f32) -> f32 {
    /// 1,5 · 2²³: sommato, lascia nei bit bassi la parte intera arrotondata.
    const ROUND: f32 = 12_582_912.0;
    let x = if x < -87.0 { -87.0 } else { x };
    let t = x * std::f32::consts::LOG2_E + ROUND;
    let n = t - ROUND;
    let r = fma::<FMA>(n, 2.121_944_4e-4, fma::<FMA>(n, -0.693_359_4, x));
    let mut p = 1.987_569_1e-4;
    p = fma::<FMA>(p, r, 1.398_2e-3);
    p = fma::<FMA>(p, r, 8.333_452e-3);
    p = fma::<FMA>(p, r, 4.166_579_6e-2);
    p = fma::<FMA>(p, r, 1.666_666_6e-1);
    p = fma::<FMA>(p, r, 5.000_000_1e-1);
    let y = fma::<FMA>(p * r, r, r) + 1.0;
    y * f32::from_bits(t.to_bits().wrapping_add(127) << 23)
}

/// Funzione degli errori (errore assoluto sotto 1e-7), senza salti: i due rami si calcolano sempre.
#[inline(always)]
fn erf<const FMA: bool>(a: f32) -> f32 {
    let (t, s) = (a.abs(), a * a);
    let mut far = fma::<FMA>(-1.728_534_7e-5, t, 3.831_971_3e-4);
    let u = fma::<FMA>(-3.883_964_4e-3, t, 2.425_462_2e-2);
    far = fma::<FMA>(far, s, u);
    far = fma::<FMA>(far, t, -1.067_778_8e-1);
    far = fma::<FMA>(far, t, -6.348_467e-1);
    far = fma::<FMA>(far, t, -1.287_175_1e-1);
    far = fma::<FMA>(far, t, -t);
    let far = (1.0 - exp::<FMA>(far)).copysign(a);
    let mut near = -5.967_617e-4;
    near = fma::<FMA>(near, s, 4.991_194e-3);
    near = fma::<FMA>(near, s, -2.676_813_5e-2);
    near = fma::<FMA>(near, s, 1.128_199_25e-1);
    near = fma::<FMA>(near, s, -3.761_253_4e-1);
    near = fma::<FMA>(near, s, 1.283_791_7e-1);
    let near = fma::<FMA>(near, a, a);
    if t > 0.927_734_4 { far } else { near }
}

#[inline(always)]
fn gelu_body<const FMA: bool>(x: &mut [f32]) {
    for v in x {
        *v = *v * (erf::<FMA>(*v * std::f32::consts::FRAC_1_SQRT_2) + 1.0) * 0.5;
    }
}

/// Somma dei valori trasformati da `f`, su corsie parallele.
#[inline(always)]
fn sum(x: &[f32], f: impl Fn(f32) -> f32) -> f32 {
    let mut lanes = [0f32; 16];
    let (blocks, rest) = x.as_chunks::<16>();
    for block in blocks {
        for (lane, v) in lanes.iter_mut().zip(block) {
            *lane += f(*v);
        }
    }
    lanes.iter().sum::<f32>() + rest.iter().map(|v| f(*v)).sum::<f32>()
}

#[inline(always)]
fn norm_body<const FMA: bool>(x: &mut [f32], add: &[f32], gain: &[f32], bias: &[f32], eps: f32) {
    let width = gain.len();
    for (row, add) in x.chunks_exact_mut(width).zip(add.chunks_exact(width)) {
        for (v, a) in row.iter_mut().zip(add) {
            *v += a;
        }
        let mean = sum(row, |v| v) / width as f32;
        let variance = sum(row, |v| (v - mean) * (v - mean)) / width as f32;
        let scale = 1.0 / (variance + eps).sqrt();
        for ((v, g), b) in row.iter_mut().zip(gain).zip(bias) {
            *v = fma::<FMA>((*v - mean) * scale, *g, *b);
        }
    }
}

#[inline(always)]
fn softmax_body<const FMA: bool>(x: &mut [f32], width: usize) {
    for row in x.chunks_exact_mut(width.max(1)) {
        let max = row.iter().fold(f32::NEG_INFINITY, |m, v| if *v > m { *v } else { m });
        for v in row.iter_mut() {
            *v = exp::<FMA>(*v - max);
        }
        let scale = 1.0 / sum(row, |v| v);
        for v in row.iter_mut() {
            *v *= scale;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(got: &[f32], want: &[f32], tolerance: f32) {
        assert_eq!(got.len(), want.len());
        for (g, w) in got.iter().zip(want) {
            assert!((g - w).abs() <= tolerance, "{got:?} {want:?}");
        }
    }

    /// Valori di `math.erf` in Python.
    #[test]
    fn erf_and_exp_match_reference_values() {
        for (x, want) in [(0.0, 0.0), (0.1, 0.112_462_92), (0.5, 0.520_499_88), (0.92, 0.806_767_7), (0.93, 0.811_563_56), (1.5, 0.966_105_1), (3.0, 0.999_977_9), (9.0, 1.0)] {
            for (got, want) in [(erf::<false>(x), want), (erf::<true>(x), want), (erf::<false>(-x), -want)] {
                assert!((got - want).abs() < 2e-7, "erf({x}) = {got}, {want}");
            }
        }
        for x in [-80.0f32, -20.5, -1.0, -0.3, 0.0, 0.7, 5.0] {
            let want = (x as f64).exp() as f32;
            assert!((exp::<false>(x) - want).abs() <= want * 3e-7, "exp({x})");
            assert!((exp::<true>(x) - want).abs() <= want * 3e-7, "exp({x})");
        }
        assert!(exp::<false>(-1000.0) < 1e-37);
    }

    #[test]
    fn both_builds_agree() {
        let input: Vec<f32> = (0..200).map(|i| (i as f32 - 100.0) * 0.063).collect();
        let (mut a, mut b) = (input.clone(), input.clone());
        gelu(&mut a);
        gelu_body::<false>(&mut b);
        close(&a, &b, 1e-6);
        let (gain, bias) = (vec![1.5; 50], vec![0.25; 50]);
        let (mut a, mut b) = (input.clone(), input.clone());
        add_and_norm(&mut a, &input, &gain, &bias, 1e-5);
        norm_body::<false>(&mut b, &input, &gain, &bias, 1e-5);
        close(&a, &b, 1e-5);
        let (mut a, mut b) = (input.clone(), input);
        softmax(&mut a, 40);
        softmax_body::<false>(&mut b, 40);
        close(&a, &b, 1e-6);
        assert!((a[..40].iter().sum::<f32>() - 1.0).abs() < 1e-6);
    }

    #[test]
    fn norm_and_softmax_by_hand() {
        // 1, 2, 3, 4 (3 + 1): media 2,5, varianza 1,25.
        let mut x = [1.0, 2.0, 3.0, 3.0];
        add_and_norm(&mut x, &[0.0, 0.0, 0.0, 1.0], &[1.0, 1.0, 2.0, 1.0], &[0.0, 0.0, 0.0, 10.0], 0.0);
        close(&x, &[-1.341_640_8, -0.447_213_6, 0.894_427_2, 11.341_641], 1e-6);
        let mut x = [0.0, 3f32.ln(), 5.0, 5.0];
        softmax(&mut x, 2);
        close(&x, &[0.25, 0.75, 0.5, 0.5], 1e-6);
    }

    #[test]
    fn product_adds_to_what_is_there() {
        let a = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0];
        let b = [1.0, 0.0, 2.0, 1.0, 0.0, 3.0];
        let mut c = [100.0, 0.0, 0.0, 1.0];
        product_added(2, 3, 2, &a, &b, &mut c);
        assert_eq!(c, [105.0, 11.0, 14.0, 24.0]);
        // Oltre un blocco di colonne.
        let (k, n) = (3, 500);
        let b: Vec<f32> = (0..k * n).map(|i| (i % 7) as f32).collect();
        let mut c = vec![0.0; 2 * n];
        product_added(2, k, n, &a, &b, &mut c);
        for j in [0, 191, 192, 383, 384, 499] {
            let want: f32 = (0..k).map(|i| a[3 + i] * b[i * n + j]).sum();
            assert_eq!(c[n + j], want, "{j}");
        }
        // Le prime due colonne di `a` per la loro trasposta, a metà, con un'uscita più larga.
        let mut c = [-1.0; 7];
        product(2, 2, 2, 0.5, View::Rows(&a, 3), View::Columns(&a, 3), &mut c, 5);
        assert_eq!(c, [2.5, 7.0, -1.0, -1.0, -1.0, 7.0, 20.5]);
    }
}
