//! Must-tests of the region layout and its plan per frame size (rule `testing`, pure logic with
//! branching): the words the shader reads, the mapping per region, the dispatch fold and the
//! limits. The GPU tests (`gpu_tests.rs`) prove the shader against `bsp_model::detect::reduce`.

use bsp_model::detect::{Constraint, Contrast};

use super::*;

fn class(rules: usize) -> ColourClass {
    let rule = Constraint { weights: [1, -2, 3, -4, 5], threshold: -7 };
    ColourClass { name: "c".to_owned(), constraints: vec![rule; rules], contrast: None }
}

/// A class of one rule with the contrast `(skip, rows, reach, threshold)`.
fn standing_out((skip, rows, reach, threshold): (u8, u8, u8, u8)) -> ColourClass {
    ColourClass { contrast: Some(Contrast { skip, rows, reach, threshold }), ..class(1) }
}

fn region(grid_w: u16, grid_h: u16) -> RegionSpec {
    RegionSpec { x: 0.25, y: 0.5, w: 0.5, h: 0.25, grid_w, grid_h }
}

fn whole(grid_w: u16, grid_h: u16) -> RegionSpec {
    RegionSpec { x: 0.0, y: 0.0, w: 1.0, h: 1.0, grid_w, grid_h }
}

/// Region `index`'s first group and whether a thread serves one cell (1) or a group (0).
fn span(plan: &FramePlan, index: usize) -> [u32; 2] {
    let at = SPANS + 4 * index;
    [plan.words[at], plan.words[at + 1]]
}

#[test]
fn layout_packs_regions_back_to_back_like_the_masks() {
    let regions = [region(40, 2), region(3, 5), region(0, 4)];
    let layout = RegionLayout::new(&regions, &[class(2), class(4)]).unwrap();
    let masks = layout.masks();
    // 40 cells pad to 2 words per row: 2 classes * 2 rows * 2 words; then 2 * 5 * 1.
    let expected = [(0, 8), (8, 10), (18, 0)];
    for ((grid, mask), (first_word, words)) in layout.grids.iter().zip(&masks).zip(expected) {
        assert_eq!((grid.first_word, grid.words), (first_word, words));
        assert_eq!(mask.words().len(), words);
    }
    assert_eq!(layout.words, 18);
    assert!(layout.fits(&masks));
    assert!(!layout.fits(&masks[..2]));
}

#[test]
fn layout_writes_the_rules_and_the_pixel_boxes_of_rc_model() {
    let regions = [region(40, 2)];
    let layout = RegionLayout::new(&regions, &[class(1)]).unwrap();
    let words = layout.plan(FrameSize::new(1920, 1080)).unwrap().words;
    let (x0, y0, x1, y1) = regions[0].pixel_box(1920, 1080);
    assert_eq!(words[BOXES..BOXES + 4], [x0, y0, x1 - x0, y1 - y0]);
    assert_eq!(words[GRIDS..GRIDS + 4], [40, 2, 0, 2], "grid, first word, words per row");
    let signed = |v: i32| v.cast_unsigned();
    assert_eq!(words[RULE_WEIGHTS..RULE_WEIGHTS + 4], [1, signed(-2), 3, signed(-4)]);
    assert_eq!(words[RULE_REST..RULE_REST + 2], [5, signed(-7)]);
    // 80 cells of 24 x 135 pixels, a group each.
    assert_eq!(words[SPANS..SPANS + 2], [0, 0]);
    assert_eq!(words[COUNTS..COUNTS + 4], [1, 1, 80, 80]);
    assert_eq!(words[CLASS_RULES], 1);
    assert_eq!(WORDS % 4, 0, "whole 16-byte registers");
}

#[test]
fn plan_gives_cells_of_up_to_64_pixels_a_thread_and_larger_cells_a_group() {
    let empty = RegionSpec { x: 0.5, y: 0.0, w: 0.0, h: 1.0, grid_w: 4, grid_h: 4 };
    // A grid larger than its box has cells of one pixel (rule 2).
    let regions = [whole(256, 100), whole(2, 1), whole(16, 8), empty];
    let layout = RegionLayout::new(&regions, &[class(1)]).unwrap();
    let plan = layout.plan(FrameSize::new(128, 64)).unwrap();
    // 8 x 50 tiles of 1-pixel cells, 2 cells of 64 x 64, 1 x 4 tiles of 8 x 8, no group.
    assert_eq!([span(&plan, 0), span(&plan, 1), span(&plan, 2)], [[0, 1], [400, 0], [402, 1]]);
    assert_eq!(span(&plan, 3)[0], 406);
    assert_eq!(plan.words[COUNTS..COUNTS + 4], [4, 1, 406, 406]);
    assert_eq!(plan.groups, [406, 1]);
    let single = RegionLayout::new(&[whole(1, 1)], &[class(1)]).unwrap();
    for (frame, per_thread) in [((64, 1), 1), ((8, 8), 1), ((65, 1), 0), ((9, 8), 0)] {
        let plan = single.plan(FrameSize::new(frame.0, frame.1)).unwrap();
        assert_eq!(span(&plan, 0), [0, per_thread], "a cell of {frame:?} pixels");
    }
}

#[test]
fn plan_folds_more_than_65535_groups_into_rows_of_65535() {
    // 75,000 cells of up to 13 x 9 pixels, a group each.
    let layout = RegionLayout::new(&[whole(300, 250)], &[class(1)]).unwrap();
    let plan = layout.plan(FrameSize::new(3840, 2160)).unwrap();
    assert_eq!(plan.groups, [65_535, 2]);
    assert_eq!(plan.words[COUNTS + 2..COUNTS + 4], [65_535, 75_000]);
    // The same grid at 1080p: cells of up to 7 x 5 pixels, 10 x 125 tiles.
    assert_eq!(layout.plan(FrameSize::new(1920, 1080)).unwrap().groups, [1_250, 1]);
    // 128 MiB of masks: 8 regions of 128 x 2048 tiles still fit one dispatch.
    let classes = vec![class(1); MAX_CLASSES];
    let layout = RegionLayout::new(&[whole(4096, 4096); MAX_REGIONS], &classes).unwrap();
    assert_eq!(layout.plan(FrameSize::new(3840, 2160)).unwrap().groups, [65_535, 33]);
}

#[test]
fn layout_writes_a_class_contrast_block_and_plans_it_only_on_cells_with_a_thread() {
    let classes = [class(1), standing_out((12, 4, 1, 48)), standing_out((2, 3, 4, 7))];
    let layout = RegionLayout::new(&[whole(8, 33)], &classes).unwrap();
    let words = layout.plan(FrameSize::new(64, 264)).unwrap().words;
    assert_eq!(words[CLASS_BLOCKS..CLASS_BLOCKS + 4], [0; 4], "rows 0: no contrast");
    assert_eq!(words[CLASS_BLOCKS + 4..CLASS_BLOCKS + 12], [12, 4, 1, 48, 2, 3, 4, 7]);
    // Cells of 8 x 8 pixels get a thread each. Cells of 9 x 8 get a group each, which sums no
    // block: refused where a block fits the grid (11 rows for the smaller class), planned
    // where none does.
    let wide = layout.plan(FrameSize::new(72, 264)).unwrap_err().to_string();
    assert!(wide.contains("a contrast class on cells of more than 64 pixels"), "{wide}");
    let low = RegionLayout::new(&[whole(8, 10)], &classes).unwrap();
    assert!(low.plan(FrameSize::new(72, 80)).is_ok());
}

#[test]
fn layout_refuses_shapes_the_shader_cannot_hold() {
    let ok = [region(4, 4)];
    let refused = |regions: &[RegionSpec], classes: &[ColourClass]| {
        RegionLayout::new(regions, classes).unwrap_err().to_string()
    };
    assert!(refused(&[], &[class(1)]).contains("1 to 8 regions"));
    assert!(refused(&[region(1, 1); MAX_REGIONS + 1], &[class(1)]).contains("1 to 8 regions"));
    assert!(refused(&ok, &[]).contains("1 to 8 colour classes"));
    assert!(refused(&ok, &vec![class(1); MAX_CLASSES + 1]).contains("1 to 8 colour classes"));
    for block in [(1, 0, 0, 9), (1, 9, 0, 9), (1, 1, 5, 9)] {
        assert!(refused(&ok, &[standing_out(block)]).contains("a contrast block"), "{block:?}");
    }
    assert!(refused(&ok, &[class(MAX_CONSTRAINTS + 1)]).contains("at most 4 constraints"));
    // 65535 x 65535 cells of one class: 512 MiB of masks.
    assert!(refused(&[region(u16::MAX, u16::MAX)], &[class(1)]).contains("128 MiB"));
    assert!(RegionLayout::new(&[region(256, 256)], &[class(1)]).is_ok(), "65,536 cells");
    let layout = RegionLayout::new(&[whole(1, 1)], &[class(1)]).unwrap();
    assert!(layout.plan(FrameSize::new(3840, 2160)).is_ok());
    let huge = layout.plan(FrameSize::new(7680, 4320)).unwrap_err().to_string();
    assert!(huge.contains("2^24 pixels"), "a cell of 33M pixels: {huge}");
}
