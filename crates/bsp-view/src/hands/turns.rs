//! What the hand and the keys make of a number or a place, and which one the arrows go to next.

use backspin_contract::view::{Behaviour, Point, Range, Turn, Walk};

use crate::geometry::Rect;

/// Where the hand is on what it turns, in shares of it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Hand {
    pub part: [f32; 2],
    /// How far it went since, in points of the window.
    pub moved: [f32; 2],
    /// Shift is held: a tenth as fast.
    pub is_fine: bool,
}

/// The keys that turn something.
pub(crate) const KEYS: [&str; 8] =
    ["ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown", "PageUp", "PageDown", "Home", "End"];
/// How many steps a page has, and how many there are in all where none is named.
const PAGE: f64 = 10.0;
const STEPS: f64 = 100.0;

/// The nearest number there can be.
fn landed(at: f64, (least, most): (f64, f64), step: f64) -> f64 {
    let most = most.max(least);
    let at = if step > 0.0 { least + ((at - least) / step).round() * step } else { at };
    // Steps of a tenth would leave 0.30000000000000004.
    let at = (at * 1e9).round() / 1e9;
    at.clamp(least, most)
}

/// What `does` is turned to from `before` by the hand.
pub(crate) fn to(does: &Behaviour, before: [f64; 2], hand: &Hand) -> Option<[f64; 2]> {
    match does {
        Behaviour::Range(own) => Some([range(own, before[0], hand), 0.0]),
        Behaviour::Point(own) => {
            let Point { least, most, step, .. } = own;
            let one = |part: f32, (least, most, step): (f64, f64, f64)| {
                landed(least + f64::from(part) * (most - least), (least, most), step)
            };
            let across = one(hand.part[0], (least[0], most[0], step[0]));
            Some([across, one(hand.part[1], (least[1], most[1], step[1]))])
        }
        Behaviour::Press
        | Behaviour::Toggle { .. }
        | Behaviour::Pick { .. }
        | Behaviour::Walk { .. } => None,
    }
}

fn range(own: &Range, before: f64, hand: &Hand) -> f64 {
    let Range { least, most, step, by, .. } = own;
    let whole = most - least;
    let at = match by {
        Turn::Across => least + f64::from(hand.part[0]) * whole,
        Turn::Up => least + f64::from(1.0 - hand.part[1]) * whole,
        Turn::Drag(points) => {
            let speed = if hand.is_fine { 0.1 } else { 1.0 };
            let up = f64::from(-hand.moved[1]) / f64::from(points.max(1.0));
            before + up * whole * speed
        }
        Turn::Around(from, to) => least + f64::from(around(hand.part, *from, *to)) * whole,
        Turn::Cells(count) => {
            let cell = (hand.part[0] * f32::from(*count)).ceil().clamp(1.0, f32::from(*count));
            f64::from(cell)
        }
    };
    landed(at, (*least, *most), *step)
}

/// How many digits behind the point its steps have.
pub(crate) fn digits(own: &Range) -> u8 {
    digits_between((own.least, own.most), own.step)
}

/// The same across and down.
pub(crate) fn digits_of(own: &Point) -> [u8; 2] {
    [0, 1].map(|axis| digits_between((own.least[axis], own.most[axis]), own.step[axis]))
}

fn digits_between((least, most): (f64, f64), step: f64) -> u8 {
    let step = if step > 0.0 { step } else { (most - least) / STEPS };
    let is_whole = |digits: &u8| {
        let own = step * 10.0_f64.powi((*digits).into());
        (own - own.round()).abs() < 1e-6
    };
    (0..3).find(is_whole).unwrap_or(3)
}

/// Which share of the way from one angle to another the direction from the middle is; beyond them
/// the nearer end.
fn around([x, y]: [f32; 2], from: f32, to: f32) -> f32 {
    let (right, up) = (x - 0.5, 0.5 - y);
    let angle = right.atan2(up).to_degrees();
    let whole = (to - from).abs().clamp(1.0, 360.0);
    let along = if to >= from { angle - from } else { from - angle }.rem_euclid(360.0);
    if along <= whole {
        along / whole
    } else if along - whole < 360.0 - along {
        1.0
    } else {
        0.0
    }
}

/// What a key makes of `before`; `is_far` with Shift, ten steps. `None` for one that does nothing.
pub(crate) fn by_key(
    does: &Behaviour,
    before: [f64; 2],
    key: &str,
    is_far: bool,
) -> Option<[f64; 2]> {
    let stepped = |own: f64, (least, most, step): (f64, f64, f64), steps: f64| {
        let step = if step > 0.0 { step } else { (most - least) / STEPS };
        landed(own + steps * step, (least, most), step)
    };
    let far = if is_far { PAGE } else { 1.0 };
    match does {
        Behaviour::Range(Range { least, most, step, .. }) => {
            let ends = (*least, *most, *step);
            let to = match key {
                "ArrowLeft" | "ArrowDown" => stepped(before[0], ends, -far),
                "ArrowRight" | "ArrowUp" => stepped(before[0], ends, far),
                "PageDown" => stepped(before[0], ends, -PAGE),
                "PageUp" => stepped(before[0], ends, PAGE),
                "Home" => *least,
                "End" => *most,
                _ => return None,
            };
            Some([to, 0.0])
        }
        Behaviour::Point(Point { least, most, step, .. }) => {
            let (axis, steps) = match key {
                "ArrowLeft" => (0, -far),
                "ArrowRight" => (0, far),
                "ArrowUp" => (1, -far),
                "ArrowDown" => (1, far),
                _ => return None,
            };
            let mut to = before;
            let ends = |all: &[f64; 2]| all.get(axis).copied().unwrap_or_default();
            if let Some(own) = to.get_mut(axis) {
                *own = stepped(*own, (ends(least), ends(most), ends(step)), steps);
            }
            Some(to)
        }
        Behaviour::Press
        | Behaviour::Toggle { .. }
        | Behaviour::Pick { .. }
        | Behaviour::Walk { .. } => None,
    }
}

/// Whether a key goes anywhere in a walk that runs this way.
pub(crate) fn walks(way: Walk, key: &str) -> bool {
    match key {
        "ArrowLeft" | "ArrowRight" => way != Walk::Down,
        "ArrowUp" | "ArrowDown" => way != Walk::Across,
        _ => true,
    }
}

/// The one a key goes to from `now`; `None` where there is none in that direction.
pub(crate) fn next(all: &[Rect], now: usize, way: Walk, key: &str) -> Option<usize> {
    let last = all.len().checked_sub(1)?;
    match key {
        "Home" => return Some(0),
        "End" => return Some(last),
        _ => {}
    }
    let is_on = matches!(key, "ArrowRight" | "ArrowDown");
    if way != Walk::Both {
        // Past the end it goes on at the start.
        return Some(match (is_on, now) {
            (true, now) if now == last => 0,
            (true, now) => now + 1,
            (false, 0) => last,
            (false, now) => now - 1,
        });
    }
    let from = all.get(now)?.center();
    let is_across = matches!(key, "ArrowLeft" | "ArrowRight");
    // The nearest in that direction, what stands beside it counting double.
    let far = |rect: &Rect| {
        let at = rect.center();
        let (along, beside) =
            if is_across { (at.x - from.x, at.y - from.y) } else { (at.y - from.y, at.x - from.x) };
        let along = if is_on { along } else { -along };
        (along > 0.5).then(|| 2.0_f32.mul_add(beside.abs(), along))
    };
    let all = all.iter().enumerate().filter_map(|(at, own)| Some((at, far(own)?)));
    all.min_by(|a, b| a.1.total_cmp(&b.1)).map(|(at, _)| at)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::{Pos, Size};

    fn range(by: Turn, step: f64) -> Behaviour {
        Behaviour::Range(Range { least: 0.0, most: 100.0, step, by, ..Range::default() })
    }

    #[test]
    fn a_number_is_turned_the_way_it_says() {
        let hand = |part, moved| Hand { part, moved, is_fine: false };
        let cases = [
            (Turn::Across, 0.0, hand([0.3, 0.9], [0.0; 2]), 30.0),
            (Turn::Across, 0.0, hand([1.7, 0.9], [0.0; 2]), 100.0),
            (Turn::Up, 0.0, hand([0.3, 0.9], [0.0; 2]), 10.0),
            (Turn::Drag(200.0), 0.0, hand([0.0; 2], [50.0, -20.0]), 50.0),
            (Turn::Around(-135.0, 135.0), 0.0, hand([0.5, 0.0], [0.0; 2]), 50.0),
            (Turn::Around(-135.0, 135.0), 0.0, hand([1.0, 1.0], [0.0; 2]), 100.0),
            (Turn::Around(-135.0, 135.0), 0.0, hand([0.4, 1.0], [0.0; 2]), 0.0),
            (Turn::Around(-135.0, 135.0), 0.0, hand([0.6, 1.0], [0.0; 2]), 100.0),
            (Turn::Cells(5), 0.0, hand([0.41, 0.0], [0.0; 2]), 3.0),
            (Turn::Cells(5), 0.0, hand([0.0, 0.0], [0.0; 2]), 1.0),
            (Turn::Across, 25.0, hand([0.3, 0.0], [0.0; 2]), 25.0),
        ];
        for (by, step, hand, expected) in cases {
            let to = to(&range(by, step), [40.0, 0.0], &hand).map(|own| own[0]);
            let is_near = to.is_some_and(|own| (own - expected).abs() < 1e-3);
            assert!(is_near, "{by:?} {hand:?}: {to:?}, not {expected}");
        }
        let fine = Hand { is_fine: true, ..hand([0.0; 2], [0.0, -20.0]) };
        assert_eq!(to(&range(Turn::Drag(200.0), 0.0), [40.0, 0.0], &fine), Some([41.0, 0.0]));
    }

    #[test]
    fn keys_go_in_steps_that_can_be_read() {
        let own = Behaviour::Range(Range { most: 1.0, step: 0.1, ..Range::default() });
        let after =
            |from: f64, key, is_far| by_key(&own, [from, 0.0], key, is_far).map(|own| own[0]);
        assert_eq!(after(0.2, "ArrowUp", false), Some(0.3));
        assert_eq!(after(0.2, "ArrowUp", true), Some(1.0));
        assert_eq!(after(0.2, "End", false), Some(1.0));
        assert_eq!(after(0.2, "Tab", false), None);
        let most = [16.0, 9.0];
        let board = Behaviour::Point(Point { most, step: [1.0; 2], ..Point::default() });
        assert_eq!(by_key(&board, [3.0, 8.0], "ArrowDown", true), Some([3.0, 9.0]));
    }

    #[test]
    fn the_arrows_go_to_the_nearest_or_around_the_end() {
        let cell = |x: f32, y: f32| Rect::sized(Pos::new(x, y), Size::square(10.0));
        let all =
            [cell(0.0, 0.0), cell(20.0, 0.0), cell(40.0, 0.0), cell(0.0, 20.0), cell(20.0, 20.0)];
        let cases = [
            (0, Walk::Across, "ArrowLeft", Some(4)),
            (4, Walk::Down, "ArrowDown", Some(0)),
            (1, Walk::Both, "ArrowDown", Some(4)),
            (2, Walk::Both, "ArrowDown", Some(4)),
            (2, Walk::Both, "ArrowRight", None),
            (3, Walk::Both, "ArrowUp", Some(0)),
            (3, Walk::Both, "End", Some(4)),
        ];
        for (now, way, key, expected) in cases {
            assert_eq!(next(&all, now, way, key), expected, "{key} from {now}, {way:?}");
        }
        assert!(walks(Walk::Down, "ArrowUp") && !walks(Walk::Down, "ArrowLeft"));
    }
}
