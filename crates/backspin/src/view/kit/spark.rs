use backspin_contract::drawing::{Color, Drawing};
use backspin_contract::view::{Fill, Tone};

use super::{Example, example};
use crate::view::{Painted, Path, View, drawing, path};

/// The run of a few numbers without a word, as wide as its room: `spark([3.0, 8.0, 5.0])`. For
/// numbers one reads there is [`chart`](fn@super::chart).
#[track_caller]
pub fn spark(points: impl IntoIterator<Item = f32>) -> View {
    let points: Vec<f32> = points.into_iter().collect();
    let ends = ends(points.iter().copied());
    drawing(Drawing::new(1.0, 1.0))
        .spread_out()
        .area("under", |own| own.path(under(&points, ends)).fill(shade(Color::INK)))
        .area("line", |own| own.path(line(&points, ends)).edge(1.5, Color::INK).round_ends())
        .height(32.0)
        .ink(Tone::Accent)
}

/// The least and the most of some numbers.
pub(super) fn ends(all: impl Iterator<Item = f32>) -> [f32; 2] {
    all.filter(|own| own.is_finite())
        .fold([f32::INFINITY, f32::NEG_INFINITY], |ends, own| [ends[0].min(own), ends[1].max(own)])
}

/// Where the number at the place `at` stands in a room of one by one.
pub(super) fn place(at: usize, points: &[f32], [least, most]: [f32; 2]) -> [f32; 2] {
    #[expect(clippy::cast_precision_loss, reason = "a chart has a few hundred points")]
    let across = at as f32 / points.len().saturating_sub(1).max(1) as f32;
    let own = points.get(at).copied().filter(|own| own.is_finite()).unwrap_or(least);
    let long = most - least;
    // A line that never changes runs through the middle.
    [across, if long > 0.0 { 1.0 - (own - least) / long } else { 0.5 }]
}

/// The most places a line goes through. More stand closer to each other than an eye tells apart,
/// and the room under it is an area, which has at most [`OUTLINE`] points with its two corners.
///
/// [`OUTLINE`]: backspin_contract::limits::OUTLINE
const MOST: usize = 480;

/// The places a line goes through: those of all numbers, or where there are too many the lowest and
/// the highest of every few, so no peak is lost.
fn through(points: &[f32], ends: [f32; 2]) -> Vec<[f32; 2]> {
    let all: Vec<_> = (0..points.len().max(1)).map(|at| place(at, points, ends)).collect();
    if all.len() <= MOST {
        return all;
    }
    let few = all.len().div_ceil(MOST / 2 - 1);
    let by_height = |one: &&[f32; 2], other: &&[f32; 2]| one[1].total_cmp(&other[1]);
    let mut own: Vec<_> = all.first().copied().into_iter().collect();
    for some in all.chunks(few) {
        let mut both: Vec<_> = some.iter().min_by(by_height).into_iter().copied().collect();
        both.extend(some.iter().max_by(by_height));
        both.sort_by(|one, other| one[0].total_cmp(&other[0]));
        own.extend(both);
    }
    own.extend(all.last());
    own.dedup();
    own
}

pub(super) fn line(points: &[f32], ends: [f32; 2]) -> Path {
    let mut all = through(points, ends).into_iter();
    path(all.next().unwrap_or_default()).lines(all)
}

/// The room between the line and the foot.
pub(super) fn under(points: &[f32], ends: [f32; 2]) -> Path {
    line(points, ends).line([1.0, 1.0]).line([0.0, 1.0]).close()
}

pub(super) fn shade(color: Color) -> Fill {
    Fill::along(90.0, [(0.0, color.faded(0.28)), (1.0, color.faded(0.0))])
}

pub(super) fn examples() -> Vec<Example> {
    vec![
        example("a week", spark([3.0, 8.0, 5.0, 9.0, 12.0, 7.0, 14.0])),
        example("always the same", spark([4.0, 4.0, 4.0]).ink(Tone::Neutral)),
    ]
}

#[cfg(test)]
mod tests {
    use super::{MOST, ends, place, through};

    #[test]
    fn a_line_through_many_numbers_keeps_its_ends_and_its_peaks() {
        let few = [3.0, 8.0, 5.0];
        assert_eq!(through(&few, ends(few.into_iter())).len(), 3);
        for count in [MOST, MOST + 1, 2_000, 100_000] {
            let mut many = vec![1.0_f32; count];
            (many[count / 3], many[count / 2]) = (9.0, -4.0);
            let ends = ends(many.iter().copied());
            let own = through(&many, ends);
            assert!(own.len() <= MOST, "{count}: {}", own.len());
            for at in [0, count / 3, count / 2, count - 1] {
                assert!(own.contains(&place(at, &many, ends)), "{count}: the one at {at}");
            }
            assert!(own.is_sorted_by(|one, next| one[0] < next[0]), "{count}: from left to right");
        }
    }
}
