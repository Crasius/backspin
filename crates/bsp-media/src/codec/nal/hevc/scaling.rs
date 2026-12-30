//! The scaling lists of an HEVC parameter set (ITU-T H.265, 7.3.4 and 7.4.5).

use super::store;
use crate::codec::bits::Bits;
use crate::error::{MediaError, Result};

/// The scaling lists of a set, each in the order it is coded (the up-right diagonal).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScalingLists {
    pub four: [[u8; 16]; 6],
    pub eight: [[u8; 64]; 6],
    pub sixteen: [[u8; 64]; 6],
    /// Those of matrix 0 and 3; the others hold for the chroma of 4:4:4 alone and come from the
    /// 16x16 lists.
    pub thirty_two: [[u8; 64]; 2],
    /// `scaling_list_dc_coef`.
    pub sixteen_dc: [u8; 6],
    pub thirty_two_dc: [u8; 2],
}

/// Tables 7-5 and 7-6.
const DEFAULT_INTRA: [u8; 64] = [
    16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 17, 16, 17, 16, 17, 18, 17, 18, 18, 17, 18, 21, 19, 20,
    21, 20, 19, 21, 24, 22, 22, 24, 24, 22, 22, 24, 25, 25, 27, 30, 27, 25, 25, 29, 31, 35, 35, 31,
    29, 36, 41, 44, 41, 36, 47, 54, 54, 47, 65, 70, 65, 88, 88, 115,
];
const DEFAULT_INTER: [u8; 64] = [
    16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 17, 17, 17, 17, 17, 18, 18, 18, 18, 18, 18, 20, 20, 20,
    20, 20, 20, 20, 24, 24, 24, 24, 24, 24, 24, 24, 25, 25, 25, 25, 25, 25, 25, 28, 28, 28, 28, 28,
    28, 33, 33, 33, 33, 33, 41, 41, 41, 41, 54, 54, 54, 71, 71, 91,
];

impl ScalingLists {
    pub(super) const DEFAULT: Self = {
        let (intra, inter) = (DEFAULT_INTRA, DEFAULT_INTER);
        let six = [intra, intra, intra, inter, inter, inter];
        Self {
            four: [[16; 16]; 6],
            eight: six,
            sixteen: six,
            thirty_two: [intra, inter],
            sixteen_dc: [16; 6],
            thirty_two_dc: [16; 2],
        }
    };
}

/// `scaling_list_data()` (7.3.4).
pub(super) fn read(b: &mut Bits<'_>) -> Result<ScalingLists> {
    let mut lists = ScalingLists::DEFAULT;
    let ScalingLists { four, eight, sixteen, thirty_two, sixteen_dc, thirty_two_dc } = &mut lists;
    let default = |at: usize| if at < 3 { DEFAULT_INTRA } else { DEFAULT_INTER };
    for at in 0..6 {
        let (list, _) = coded_list(b, four, &[0; 6], at, ([16; 16], 16), false)?;
        store(four, at, list);
    }
    for at in 0..6 {
        let (list, _) = coded_list(b, eight, &[0; 6], at, (default(at), 16), false)?;
        store(eight, at, list);
    }
    for at in 0..6 {
        let (list, dc) = coded_list(b, sixteen, sixteen_dc, at, (default(at), 16), true)?;
        store(sixteen, at, list);
        store(sixteen_dc, at, dc);
    }
    for at in 0..2 {
        let default = default(at * 3);
        let (list, dc) = coded_list(b, thirty_two, thirty_two_dc, at, (default, 16), true)?;
        store(thirty_two, at, list);
        store(thirty_two_dc, at, dc);
    }
    Ok(lists)
}

/// List `at` of a size with its first coefficient: copied from one before it, the default one, or
/// coded; `has_dc` for the sizes from 16x16 on.
fn coded_list<const N: usize>(
    b: &mut Bits<'_>,
    lists: &[[u8; N]],
    dcs: &[u8],
    at: usize,
    default: ([u8; N], u8),
    has_dc: bool,
) -> Result<([u8; N], u8)> {
    if !b.flag()? {
        // scaling_list_pred_matrix_id_delta; it counts the lists there are, so 32x32 has two.
        let from = usize::try_from(b.ue()?).ok().and_then(|back| at.checked_sub(back));
        let from = from.ok_or(MediaError::Malformed("HEVC scaling list"))?;
        if from == at {
            return Ok(default);
        }
        let list = lists.get(from).copied().unwrap_or(default.0);
        return Ok((list, dcs.get(from).copied().unwrap_or(default.1)));
    }
    let mut next = 8_i32;
    let mut dc = 16;
    if has_dc {
        next = b.se()?.saturating_add(8);
        dc = u8::try_from(next).map_err(|_| MediaError::Malformed("HEVC scaling list"))?;
    }
    let mut list = [0; N];
    for value in &mut list {
        next = next.wrapping_add(b.se()?).rem_euclid(256);
        *value = u8::try_from(next).unwrap_or(16);
    }
    Ok((list, dc))
}
