//! Text signatures: a word reduced to its column profile, so two words compare with one dot
//! product.
//!
//! The profile counts the cells of the word's class per column, is smoothed with `[1, 2, 1] / 4`,
//! resampled linearly to a fixed number of bins (the word's width varies with the banner's fade-in
//! scale and the name's length moves it, the bins absorb both), then shifted to zero mean and
//! scaled to unit length. The dot product of two signatures is then their normalised
//! cross-correlation, 1 for the same shape. Its threshold is 0.6.

/// A word narrower than this has no signature.
pub const MIN_COLUMNS: usize = 8;

/// Writes the signature of the column counts `columns` into `out` (one value per bin), using
/// `smooth` (at least `columns.len()` long) as scratch. False when there is none: too few columns
/// or a flat profile.
pub fn signature(columns: &[f32], smooth: &mut [f32], out: &mut [f32]) -> bool {
    let n = columns.len();
    if n < MIN_COLUMNS || smooth.len() < n || out.len() < 2 {
        return false;
    }
    let smooth = &mut smooth[..n];
    for (i, s) in smooth.iter_mut().enumerate() {
        let left = if i == 0 { 0.0 } else { columns[i - 1] };
        let right = columns.get(i + 1).copied().unwrap_or(0.0);
        *s = 0.25 * left + 0.5 * columns[i] + 0.25 * right;
    }
    let bins = out.len();
    #[expect(clippy::cast_precision_loss, reason = "widths and bins stay far below 2^24")]
    let step = (n - 1) as f32 / (bins - 1) as f32;
    for (i, o) in out.iter_mut().enumerate() {
        #[expect(clippy::cast_precision_loss, reason = "bins stay far below 2^24")]
        let pos = i as f32 * step;
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "pos lies in 0..n-1"
        )]
        let lo = (pos.floor() as usize).min(n - 1);
        let frac = pos - pos.floor();
        let next = smooth.get(lo + 1).copied().unwrap_or(smooth[lo]);
        *o = smooth[lo] + (next - smooth[lo]) * frac;
    }
    #[expect(clippy::cast_precision_loss, reason = "bins stay far below 2^24")]
    let mean = out.iter().sum::<f32>() / bins as f32;
    for o in out.iter_mut() {
        *o -= mean;
    }
    let norm = out.iter().map(|o| o * o).sum::<f32>().sqrt();
    if norm <= f32::EPSILON {
        return false;
    }
    for o in out.iter_mut() {
        *o /= norm;
    }
    true
}

/// The normalised cross-correlation of two signatures, -1 to 1.
pub fn correlation(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sig(columns: &[f32]) -> Option<Vec<f32>> {
        let mut smooth = vec![0.0; columns.len()];
        let mut out = vec![0.0; 48];
        signature(columns, &mut smooth, &mut out).then_some(out)
    }

    #[test]
    fn a_word_correlates_with_itself_at_another_scale_but_not_with_its_mirror() {
        let word: Vec<f32> = (0..100_u16)
            .map(|x| [3.0, 9.0, 1.0, 0.0, 7.0][usize::from(x / 20)] + f32::from(x % 7))
            .collect();
        // The same word drawn 30 % wider: every column repeated where the scale lands.
        let wide: Vec<f32> = (0..130).map(|x| word[x * 100 / 130]).collect();
        let mirror: Vec<f32> = word.iter().rev().copied().collect();
        let (a, b, m) = (sig(&word).unwrap(), sig(&wide).unwrap(), sig(&mirror).unwrap());
        assert!((correlation(&a, &a) - 1.0).abs() < 1e-4);
        assert!(correlation(&a, &b) > 0.95, "{}", correlation(&a, &b));
        assert!(correlation(&a, &m) < 0.6, "{}", correlation(&a, &m));
    }

    #[test]
    fn narrow_or_empty_words_have_no_signature() {
        assert!(sig(&[1.0; 7]).is_none());
        assert!(sig(&[0.0; 40]).is_none());
    }
}
