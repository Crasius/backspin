//! What becomes of a frame whose content has another size than the pool's surfaces, and when the
//! pool follows (`crate::session`, Pool). Pure, so the tests drive it with chosen sizes.
//!
//! - **Why the pool waits.** Each time a pool is made again one of its buffers stays in the
//!   process's GPU memory for good, 5 MB for a window between 720p and 960p. A window dragged by its
//!   edge has a new size with nearly every composition: two seconds of it made the pool 222 times
//!   and left 1.26 GB behind \[measured on an RTX 5090: `tests/pattern_capture.rs`,
//!   seven buffers\].
//! - **A size that held** ([`SizeWatch`]). The pool follows a size that [`HELD`] frames in a row
//!   had, our own number. A hand that starts and stops smoothly leaves the edge on one pixel for the
//!   longest near both ends: at 60 frames a second a drag over 200 pixels in 4 s has steps of 8
//!   frames there and none of 15, so the whole drag costs one pool \[computed for a minimum-jerk
//!   movement of 50 to 800 pixels in 0.5 to 4 s\]. A hand that rests longer has chosen a size as far
//!   as anyone can tell. A change of the display mode so waits a quarter of a second at 60 frames a
//!   second, and the output takes a larger size a second later still (`bsp-engine`'s
//!   `frame::pacing`, Output size). Frames are counted and no clock is read: a game at half the
//!   rate waits twice as long, for as many pictures.
//! - **Meanwhile no picture changes its shape** ([`shown`]), since the consumer scales each into
//!   an output of one shape. Content that covers the surface is cut to it, 1:1 from its top-left
//!   corner. Smaller content of the same shape lies on the surface whole and goes on whole. Of any
//!   other content only a part of another shape could be shown, so its frames go back unseen and
//!   the consumer's last picture stands.
//! - **A window that draws nothing after its new size** brings a frame or two and never
//!   [`HELD`]. Once it stood still for [`STILL`] the engine's next look, one a second, rebuilds the
//!   session ([`settle`](crate::CaptureSession::settle)). To make the pool again would not do:
//!   Windows brought no picture of the still window after it in 5 s, and a new session starts with
//!   one \[measured: `tests/pattern_capture.rs`\]. A rebuild leaves about as much behind as a pool,
//!   and it takes none of the tries the health check has for a capture that fails.

use bsp_model::time::TimeSpan;
use bsp_model::units::FrameSize;

/// The frames in a row that must have a new size before the pool follows (module doc, A size that
/// held).
const HELD: u32 = 15;
/// Content of a new size that drew nothing for this long stands still (module doc, A window that
/// draws nothing): our own, what [`HELD`] frames take at 60 frames a second.
pub(crate) const STILL: TimeSpan = TimeSpan::from_millis(250);

/// Counts the frames of a new size (module doc, A size that held).
#[derive(Debug, Default)]
pub(crate) struct SizeWatch {
    /// The newest size that is not the pool's, and its frames in a row.
    waiting: Option<(FrameSize, u32)>,
}

impl SizeWatch {
    /// Counts a frame of `content` while the pool's surfaces are `pool`; whether the pool is to
    /// follow it now. Content that shows nothing, a minimised window's, is no size to follow.
    pub(crate) fn follows(&mut self, content: FrameSize, pool: FrameSize) -> bool {
        if content == pool || is_nothing(content) {
            self.waiting = None;
            return false;
        }
        let held = match self.waiting {
            Some((size, held)) if size == content => held + 1,
            _ => 1,
        };
        self.waiting = Some((content, held));
        held >= HELD
    }

    /// The size that does not yet hold.
    pub(crate) fn waiting(&self) -> Option<FrameSize> {
        self.waiting.map(|(size, _)| size)
    }
}

/// The part of a frame's `surface`, from its top-left corner, that shows `content` (module doc,
/// Meanwhile no picture changes its shape); `None` when no part of it may be shown. It never goes
/// past the surface, which a frame composed while the pool was made again has from before.
pub(crate) fn shown(content: FrameSize, surface: FrameSize, pool: FrameSize) -> Option<FrameSize> {
    let covers = content.width >= surface.width && content.height >= surface.height;
    let fits = content.width <= surface.width && content.height <= surface.height;
    if is_nothing(content) {
        None
    } else if covers {
        Some(surface)
    } else {
        (fits && (content == pool || same_shape(content, pool))).then_some(content)
    }
}

fn is_nothing(content: FrameSize) -> bool {
    content.width == 0 || content.height == 0
}

/// Whether `a` scaled to `b`'s height is as wide as `b`, to less than a pixel.
fn same_shape(a: FrameSize, b: FrameSize) -> bool {
    let across = |x: FrameSize, y: FrameSize| u64::from(x.width) * u64::from(y.height);
    across(a, b).abs_diff(across(b, a))
        < u64::from(a.width.max(a.height).max(b.width).max(b.height))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn size((width, height): (u32, u32)) -> FrameSize {
        FrameSize::new(width, height)
    }

    /// Regression: the picture was cut to the pool's new size, larger than the surface of a frame
    /// in flight, and the engine's copy failed (`texture is 3826x2153, expected 3842x2192`); and a
    /// window dragged narrower was recorded squeezed into the shape it had.
    #[test]
    fn a_picture_never_exceeds_its_surface_nor_changes_its_shape_before_the_pool_follows() {
        // (case, [content, surface, pool], the picture)
        let cases = [
            ("steady", [(1280, 720); 3], Some((1280, 720))),
            ("grown", [(1600, 900), (1280, 720), (1280, 720)], Some((1280, 720))),
            ("wider only", [(1600, 720), (1280, 720), (1280, 720)], Some((1280, 720))),
            ("a lower mode", [(1280, 720), (2560, 1440), (2560, 1440)], Some((1280, 720))),
            ("its odd side", [(1366, 768), (1920, 1080), (1920, 1080)], Some((1366, 768))),
            ("narrower", [(1200, 720), (1280, 720), (1280, 720)], None),
            ("wider and lower", [(1600, 600), (1280, 720), (1280, 720)], None),
            ("minimised", [(0, 0), (1280, 720), (1280, 720)], None),
            ("in flight, grown", [(3842, 2192), (3826, 2153), (3842, 2192)], Some((3826, 2153))),
            ("in flight, narrower", [(1200, 720), (1280, 720), (1200, 720)], Some((1200, 720))),
            ("in flight, wider and lower", [(1600, 600), (1280, 720), (1600, 600)], None),
        ];
        for (case, sizes, picture) in cases {
            let [content, surface, pool] = sizes.map(size);
            assert_eq!(shown(content, surface, pool), picture.map(size), "{case}");
        }
    }

    /// Regression: the pool followed every size of a dragged window, and each time left a buffer
    /// behind.
    #[test]
    fn the_pool_follows_a_size_that_held_and_none_a_window_passes_through() {
        let pool = size((1280, 720));
        let mut watch = SizeWatch::default();
        let mut follows = |width: u32, frames: u32| {
            let content = size((width, 720));
            let asked = (0..frames).position(|_| watch.follows(content, pool));
            asked.map(|frames_before| frames_before + 1)
        };
        for width in 1281..1400 {
            assert_eq!(follows(width, HELD - 1), None, "{width}");
        }
        assert_eq!(follows(1500, HELD), Some(15), "the size it was left at");
        assert_eq!(follows(1300, HELD - 1), None);
        assert_eq!(follows(1280, 1), None, "back at the pool's own size");
        assert_eq!(follows(1300, HELD - 1), None, "and it counts from the start");
        assert_eq!(follows(0, HELD), None, "a minimised window");
    }
}
