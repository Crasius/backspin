use super::*;
use crate::scratch::Scratch;

/// A cell of one grey.
fn cell(width: u32, height: u32, grey: u8) -> Vec<u8> {
    vec![grey; usize::try_from(width * height * 4).unwrap()]
}

/// Bytes no JPEG packs small: another value in every channel of every pixel.
fn noise(len: usize) -> Vec<u8> {
    let mut state = 0x2545_f491_u32;
    (0..len)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state.to_le_bytes()[0]
        })
        .collect()
}

#[test]
fn a_kept_strip_is_read_back_as_its_cells_and_only_for_its_own_video() {
    let scratch = Scratch::new("kept-strip");
    let clip = ClipId::from_u128(7);
    let (dark, light) = (cell(32, 16, 20), cell(32, 16, 220));
    let strip = Strip::join(32, 16, &[&dark, &light]).expect("two cells of one size join");
    assert_eq!((strip.cell_width, strip.height, strip.cells), (32, 16, 2));
    let written = write(scratch.path(), clip, 1000, &strip).expect("the strip is written");
    assert!(written <= KEPT_BUDGET);
    let back = read(scratch.path(), clip, 1000, 2).expect("the kept strip reads");
    assert_eq!((back.cell_width, back.height, back.cells), (32, 16, 2));
    // JPEG is lossy: the first cell stays dark and the second light.
    let row = &back.pixels[..64 * 4];
    assert!(row[4] < 60 && row[60 * 4] > 180, "{:?}", (row[4], row[60 * 4]));
    assert!(read(scratch.path(), clip, 1001, 2).is_none(), "another video of the clip");
    assert!(read(scratch.path(), ClipId::from_u128(8), 1000, 2).is_none(), "another clip");
    assert!(read(scratch.path(), clip, 1000, 3).is_none(), "64 pixels are no three cells");
    assert!(Strip::join(32, 16, &[&dark, &cell(16, 16, 0)]).is_none(), "cells of two sizes");
    assert!(Strip::join(32, 16, &[]).is_none());
}

#[test]
fn a_strip_over_the_budget_is_kept_at_half_the_size_or_not_at_all() {
    let scratch = Scratch::new("kept-strip-budget");
    let clip = ClipId::from_u128(9);
    // 16 cells of 384 by 216 of noise: far over the budget as they are.
    let one = noise(384 * 216 * 4);
    let cells: Vec<&[u8]> = (0..KEPT_CELLS).map(|_| one.as_slice()).collect();
    let strip = Strip::join(384, KEPT_HEIGHT, &cells).expect("joins");
    assert!(strip.jpeg().expect("encodes").len() > KEPT_BUDGET, "the test's strip is too tame");
    let half = strip.halved().expect("halves");
    assert_eq!((half.cell_width, half.height, half.cells), (192, 108, 16));
    assert_eq!(half.pixels.len(), 192 * 108 * 16 * 4);
    match write(scratch.path(), clip, 5, &strip) {
        Ok(written) => {
            assert!(written <= KEPT_BUDGET);
            let back = read(scratch.path(), clip, 5, 16).expect("reads");
            assert_eq!((back.cell_width, back.height), (192, 108));
        }
        Err(_) => assert!(read(scratch.path(), clip, 5, 16).is_none(), "nothing is left"),
    }
}
