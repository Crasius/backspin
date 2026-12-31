//! What a frame is drawn onto ([`Canvas`]), and where egui's points lie on it.

use egui::Rect;
use windows::Win32::Foundation::RECT;

/// What a frame is drawn onto: its size in pixels and how many of them make one of egui's points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Canvas {
    pub(crate) size: [u32; 2],
    pub(crate) pixels_per_point: f32,
}

impl Canvas {
    #[expect(clippy::cast_precision_loss, reason = "a canvas has at most 16384 pixels a side")]
    pub(crate) fn pixels(&self) -> [f32; 2] {
        self.size.map(|side| side as f32)
    }

    pub(crate) fn points(&self) -> [f32; 2] {
        self.pixels().map(|side| side / self.pixels_per_point)
    }

    /// `rect` in whole pixels of the canvas, rounded as egui's own painters round it; none when
    /// nothing of it lies on the canvas.
    pub(crate) fn area(&self, rect: Rect) -> Option<RECT> {
        let [right, bottom] = self.size.map(u32::cast_signed);
        let whole = self.whole(rect)?;
        let area = RECT {
            left: whole.left.max(0),
            top: whole.top.max(0),
            right: whole.right.min(right),
            bottom: whole.bottom.min(bottom),
        };
        (area.left < area.right && area.top < area.bottom).then_some(area)
    }

    /// `rect` in whole pixels, also where it reaches beyond the canvas; none when it is empty.
    pub(crate) fn whole(&self, rect: Rect) -> Option<RECT> {
        // Far beyond every canvas, so sums of two stay whole numbers.
        const FAR: f32 = 1_000_000.0;
        #[expect(clippy::cast_possible_truncation, reason = "a whole number up to a million")]
        let at = |points: f32| (points * self.pixels_per_point).round().clamp(-FAR, FAR) as i32;
        let whole = RECT {
            left: at(rect.min.x),
            top: at(rect.min.y),
            right: at(rect.max.x),
            bottom: at(rect.max.y),
        };
        (whole.left < whole.right && whole.top < whole.bottom).then_some(whole)
    }
}

/// What `area` and `other` share, if anything.
pub(crate) fn shared(area: RECT, other: RECT) -> Option<RECT> {
    let both = RECT {
        left: area.left.max(other.left),
        top: area.top.max(other.top),
        right: area.right.min(other.right),
        bottom: area.bottom.min(other.bottom),
    };
    (both.left < both.right && both.top < both.bottom).then_some(both)
}

/// The smallest area around `other` and what there is of `area`.
pub(crate) fn around(area: Option<RECT>, other: RECT) -> RECT {
    area.map_or(other, |area| RECT {
        left: area.left.min(other.left),
        top: area.top.min(other.top),
        right: area.right.max(other.right),
        bottom: area.bottom.max(other.bottom),
    })
}

/// As few areas as cover all of `areas` and share no pixel: two that meet become the one around both.
pub(crate) fn apart(areas: impl IntoIterator<Item = RECT>) -> Vec<RECT> {
    let mut own: Vec<RECT> = Vec::new();
    for mut area in areas {
        // The one around two may meet a third.
        while let Some(at) = own.iter().position(|other| shared(*other, area).is_some()) {
            area = around(Some(own.swap_remove(at)), area);
        }
        own.push(area);
    }
    own
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clip_rectangle_rounds_to_pixels_and_never_leaves_the_canvas() {
        let canvas = Canvas { size: [150, 100], pixels_per_point: 1.5 };
        let area = |min: [f32; 2], max: [f32; 2]| {
            let area = canvas.area(Rect::from_min_max(min.into(), max.into()));
            area.map(|area| [area.left, area.top, area.right, area.bottom])
        };
        let cases = [
            ([1.0, 1.0], [2.0, 3.0], Some([2, 2, 3, 5])),
            ([-5.0, 10.0], [1000.0, 20.0], Some([0, 15, 150, 30])),
            ([10.0, 10.0], [10.2, 20.0], None),
            ([20.0, 10.0], [10.0, 20.0], None),
            ([-9.0, -9.0], [-1.0, 20.0], None),
            ([200.0, 0.0], [300.0, 20.0], None),
        ];
        for (min, max, expected) in cases {
            assert_eq!(area(min, max), expected, "{min:?} to {max:?}");
        }
    }

    #[test]
    fn areas_that_meet_become_one_and_no_pixel_is_in_two() {
        let area = |[left, top, right, bottom]: [i32; 4]| RECT { left, top, right, bottom };
        let apart = |all: &[[i32; 4]]| {
            let own = apart(all.iter().copied().map(area)).into_iter();
            own.map(|area| [area.left, area.top, area.right, area.bottom]).collect::<Vec<_>>()
        };
        let (left, right) = ([0, 0, 10, 10], [20, 0, 30, 10]);
        assert_eq!(apart(&[left, right]), [left, right]);
        assert_eq!(apart(&[left, [10, 0, 20, 10], right]).len(), 3, "side by side they share none");
        assert_eq!(apart(&[left, right, [9, 5, 15, 8]]), [right, [0, 0, 15, 10]]);
        assert_eq!(apart(&[left, right, [9, 5, 21, 8]]), [[0, 0, 30, 10]], "one meets two");
        assert_eq!(apart(&[]), [[0; 4]; 0]);
    }
}
