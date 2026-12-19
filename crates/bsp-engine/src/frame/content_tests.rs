//! Must-tests of the black-capture decision with chosen thumbnails (module doc, Decision and
//! Run): what counts as one colour, what never does, and how the run grows and ends.

use bsp_model::detect::{FrameView, PixelLayout};
use bsp_model::time::{TimeSpan, Timestamp};

use super::*;

/// A 160 x 90 thumbnail (1440p's block grid) of BGRA8 texels from `bgr`, rows padded to
/// `stride` bytes with white, as a staging texture's rows may be.
fn thumbnail(stride: usize, bgr: impl Fn(u32, u32) -> [u8; 3]) -> Vec<u8> {
    let (width, height) = (160_u32, 90_u32);
    let mut data = vec![255_u8; stride * height as usize];
    for y in 0..height {
        for x in 0..width {
            let [b, g, r] = bgr(x, y);
            let at = y as usize * stride + x as usize * 4;
            data[at..at + 4].copy_from_slice(&[b, g, r, 255]);
        }
    }
    data
}

fn view(data: &[u8], stride: usize) -> FrameView<'_> {
    FrameView { width: 160, height: 90, stride, layout: PixelLayout::Bgra8, data }
}

/// The decision on a tightly packed thumbnail.
fn one_colour(bgr: impl Fn(u32, u32) -> [u8; 3]) -> bool {
    let data = thumbnail(640, bgr);
    Spread::of(view(&data, 640)).is_some_and(Spread::one_colour)
}

fn grey(v: u8) -> [u8; 3] {
    [v, v, v]
}

#[test]
fn black_flat_colour_and_dithered_black_are_one_colour() {
    assert!(one_colour(|_, _| grey(0)), "black");
    assert!(one_colour(|_, _| grey(128)), "flat grey");
    assert!(one_colour(|_, _| [0, 0, 200]), "a flat red screen counts too");
    assert!(one_colour(|x, y| grey(u8::from((x + y) % 2 == 0))), "black dithered by a level");
    assert!(one_colour(|x, _| grey(if x % 3 == 0 { 2 } else { 0 })), "two levels, the bound");
}

#[test]
fn a_night_map_a_loading_screen_with_text_and_a_dark_gradient_are_content() {
    // A night map: block means 2 to 40, darker towards the top, a lit spot in the middle.
    let night = |x: u32, y: u32| {
        let base = 2 + y * 20 / 89;
        let spot = if (70..90).contains(&x) && (40..50).contains(&y) { 18 } else { 0 };
        grey(u8::try_from(base + spot).unwrap())
    };
    assert!(!one_colour(night), "a night map");
    // A loading screen: black with a line of white text across a few blocks (16 x 16 pixels
    // each at 1440p), covering a third of each block it crosses: means near 85.
    let loading = |x: u32, y: u32| {
        if y == 70 && (60..100).contains(&x) && !x.is_multiple_of(5) { grey(85) } else { grey(0) }
    };
    assert!(!one_colour(loading), "a loading screen with text");
    // A spinner in a corner: one block with a fifth of its pixels lit.
    assert!(!one_colour(|x, y| if (x, y) == (150, 80) { grey(51) } else { grey(0) }), "a spinner");
    assert!(
        !one_colour(|x, _| grey(u8::try_from(x * 12 / 159).unwrap())),
        "a dark gradient 0 to 12"
    );
    assert!(!one_colour(|x, _| grey(if x == 0 { 3 } else { 0 })), "three levels apart is content");
    assert!(!one_colour(|x, _| if x < 80 { [0, 0, 1] } else { [3, 0, 1] }), "one channel decides");
}

#[test]
fn padded_rows_are_read_within_the_thumbnail_width() {
    let data = thumbnail(704, |_, _| grey(0));
    let spread = Spread::of(view(&data, 704)).unwrap();
    assert!(spread.one_colour(), "the white padding is not part of the picture");
    let rgb = FrameView { layout: PixelLayout::Rgb8, ..view(&data, 704) };
    assert_eq!(Spread::of(rgb), None, "only BGRA8 thumbnails");
    let empty = FrameView { width: 0, height: 0, stride: 0, layout: PixelLayout::Bgra8, data: &[] };
    assert_eq!(Spread::of(empty), None);
    let short = &data[..100];
    assert_eq!(Spread::of(view(short, 704)), None, "a row shorter than the width");
}

#[test]
fn the_run_spans_one_colour_checks_by_frame_time_and_content_ends_it() {
    let t = |ms: i64| Timestamp::from_hns(ms * 10_000);
    let watch = ContentWatch::default();
    assert_eq!(watch.uniform_for(), None, "no check yet");
    let mut run = UniformRun::default();
    let mut check = |ms, one_colour| {
        let span = run.observe(t(ms), one_colour);
        watch.publish(span);
        watch.uniform_for()
    };
    assert_eq!(check(1_000, true), Some(TimeSpan::ZERO), "a run starts at its first check");
    assert_eq!(check(1_500, true), Some(TimeSpan::from_millis(500)));
    assert_eq!(check(11_000, true), Some(TimeSpan::from_secs(10)), "frame time, not checks");
    assert_eq!(check(11_500, false), None, "the first frame with content ends it");
    assert_eq!(check(12_000, true), Some(TimeSpan::ZERO), "a new run starts from zero");
}
