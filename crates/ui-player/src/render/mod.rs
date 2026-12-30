//! A decoded picture ([`Picture`]), its colours ([`Colour`]) and its place in the caller's rect
//! ([`contain`], [`fit`]).
//!
//! - **Contain (UL-11).** The frame keeps the clip's own aspect inside the rect the caller gives:
//!   as large as fits, centred, nothing drawn outside it and no bars painted around it; the page
//!   behind shows there. The place comes from the caller's layout, never from the media, so a clip
//!   that loads does not move anything.
//! - **Pictures** lie on the graphics card (`bsp_gpu::PictureLease`) behind an `Arc`: the step ring and
//!   the picture that waits to be shown hold the same one. The texture goes back to its clip's pool
//!   when the last holder drops it (UM-04). The tests' pattern backend draws in system memory.

use std::sync::Arc;
#[cfg(any(test, feature = "test-support"))]
use std::sync::Mutex;

use bsp_gpu::{PictureFormat, PictureLease};
#[cfg(any(test, feature = "test-support"))]
use bsp_media::Frame;
use bsp_media::PictureInfo;
use egui::{Rect, Vec2};
use ui_shell::film::Colours;

#[cfg(feature = "test-support")]
mod samples;
#[cfg(feature = "test-support")]
pub use samples::Samples;

/// Where a picture's pixels are.
enum Content {
    Card(PictureLease),
    /// Of the tests' pattern backend. A mutex, because two owners may read it on two threads and a
    /// `Frame` lets only one.
    #[cfg(any(test, feature = "test-support"))]
    Host(Mutex<Frame>),
}

/// A decoded picture and the sample it is of (module doc).
#[derive(Clone)]
pub struct Picture {
    content: Arc<Content>,
    colour: Colour,
    index: usize,
}

impl Picture {
    /// Sample `index`'s picture on the graphics card.
    pub(crate) fn card(lease: PictureLease, colour: Colour, index: usize) -> Self {
        Self { content: Arc::new(Content::Card(lease)), colour, index }
    }

    /// Sample `index`'s frame in system memory.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn host(frame: Frame, colour: Colour, index: usize) -> Self {
        Self { content: Arc::new(Content::Host(Mutex::new(frame))), colour, index }
    }

    /// The video sample the picture shows.
    pub fn index(&self) -> usize {
        self.index
    }

    pub fn colour(&self) -> &Colour {
        &self.colour
    }

    /// The picture as a film shows it; none for one in system memory.
    #[cfg_attr(
        not(any(test, feature = "test-support")),
        expect(clippy::unnecessary_wraps, reason = "only a test's picture lies in system memory")
    )]
    pub(crate) fn on_the_card(&self) -> Option<(&PictureLease, Colours)> {
        match &*self.content {
            Content::Card(lease) => Some((lease, self.colour.of_format(lease.format()))),
            #[cfg(any(test, feature = "test-support"))]
            Content::Host(_) => None,
        }
    }

    /// Whether the picture lies in video memory.
    #[cfg(feature = "test-support")]
    pub fn in_video_memory(&self) -> bool {
        self.on_the_card().is_some()
    }

    /// The picture's samples, read back from the card when it lies there.
    #[cfg(feature = "test-support")]
    pub fn samples(&self) -> Samples {
        samples::read(&self.content)
    }
}

/// How a clip's samples become RGB: the matrix and the range of its sequence header.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Colour {
    /// R from V, G from U, G from V, B from U.
    pub matrix: [f32; 4],
    pub full_range: bool,
}

impl Colour {
    /// BT.709 unless the header says BT.601 or BT.2020; limited range unless flagged full (the
    /// rule of bsp-media's thumbnails).
    pub fn of(info: Option<&PictureInfo>) -> Self {
        let code = info.and_then(|info| info.color).map_or(1, |color| color.matrix);
        let (kr, kb) = match code {
            5 | 6 => (0.299, 0.114),
            9 | 10 => (0.2627, 0.0593),
            _ => (0.2126, 0.0722),
        };
        let kg = 1.0 - kr - kb;
        let matrix = [
            2.0 * (1.0 - kr),
            2.0 * kb * (1.0 - kb) / kg,
            2.0 * kr * (1.0 - kr) / kg,
            2.0 * (1.0 - kb),
        ];
        Self { matrix, full_range: info.is_some_and(|info| info.full_range) }
    }

    /// The colours of a picture in `format`, for the film's shader.
    fn of_format(&self, format: PictureFormat) -> Colours {
        Colours { range: self.range(format.bit_depth()), weights: self.matrix }
    }

    /// Luma black, luma range, chroma centre and chroma range in code values of `bit_depth`.
    pub fn range(&self, bit_depth: u8) -> [f32; 4] {
        let scale = f32::from(1u16 << bit_depth.clamp(8, 12).saturating_sub(8));
        if self.full_range {
            let max = 255.0 * scale + (scale - 1.0);
            [0.0, max, 128.0 * scale, max]
        } else {
            [16.0 * scale, 219.0 * scale, 128.0 * scale, 224.0 * scale]
        }
    }
}

/// The largest rect of the clip's aspect (`width` x `height`) inside `rect`, centred.
pub fn contain(rect: Rect, width: u32, height: u32) -> Rect {
    if width == 0 || height == 0 || !rect.is_positive() {
        return Rect::from_center_size(rect.center(), Vec2::ZERO);
    }
    #[expect(clippy::cast_precision_loss, reason = "frame sizes are far below 2^24")]
    let aspect = width as f32 / height as f32;
    let size = if rect.width() / rect.height() > aspect {
        Vec2::new(rect.height() * aspect, rect.height())
    } else {
        Vec2::new(rect.width(), rect.width() / aspect)
    };
    Rect::from_center_size(rect.center(), size)
}

/// The thickest bars beside a contained frame that [`fit`] still covers: two points at a side,
/// the rounding of a panel that is a pixel or two off the clip's aspect (our own number).
pub const SLIVER: f32 = 2.0;

/// The frame of a `width` x `height` clip in `rect` (UL-11): [`contain`], or where that leaves bars
/// thinner than [`SLIVER`] at its sides, the frame of the same aspect that covers `rect` (CSS
/// `object-fit: cover`), cropped by less than a sliver at each side by the caller's clip. A 16:9
/// clip fills a 1138 by 639 picture; a 4:3 or 21:9 clip keeps its bars.
pub fn fit(rect: Rect, width: u32, height: u32) -> Rect {
    let contained = contain(rect, width, height);
    let bars = (rect.size() - contained.size()) / 2.0;
    if !contained.is_positive() || bars.max_elem() >= SLIVER {
        return contained;
    }
    let scale = (rect.width() / contained.width()).max(rect.height() / contained.height());
    Rect::from_center_size(rect.center(), contained.size() * scale)
}

#[cfg(test)]
mod tests {
    use egui::{pos2, vec2};

    use super::*;

    #[test]
    fn the_frame_takes_the_clips_aspect_centred_in_the_given_rect() {
        let wide = Rect::from_min_size(pos2(10.0, 20.0), vec2(1000.0, 400.0));
        let frame = contain(wide, 1920, 1080);
        let expected = Rect::from_center_size(wide.center(), vec2(400.0 * 16.0 / 9.0, 400.0));
        assert!(
            (frame.min - expected.min).length() < 1e-3
                && (frame.max - expected.max).length() < 1e-3
        );
        let tall = Rect::from_min_size(pos2(0.0, 0.0), vec2(320.0, 900.0));
        let frame = contain(tall, 1920, 1080);
        assert_eq!(frame.size(), vec2(320.0, 180.0));
        assert!(tall.contains_rect(frame) && frame.center() == tall.center());
        assert_eq!(contain(tall, 0, 1080).size(), Vec2::ZERO);
    }

    #[test]
    fn a_frame_a_sliver_short_of_its_rect_covers_it_and_any_other_keeps_its_bars() {
        // The picture panel inside its line: 1138 by 639, a 16:9 clip 1136 wide in it.
        let panel = Rect::from_min_size(pos2(17.0, 73.0), vec2(1138.0, 639.0));
        let frame = fit(panel, 1920, 1080);
        assert!((frame.width() / frame.height() - 16.0 / 9.0).abs() < 1e-3, "{frame:?}");
        assert!(frame.contains_rect(panel) && frame.center() == panel.center(), "{frame:?}");
        assert!(frame.height() - panel.height() < 2.0 * SLIVER, "cropped by a sliver: {frame:?}");
        let classic = fit(panel, 1440, 1080);
        assert_eq!(classic, contain(panel, 1440, 1080), "a 4:3 clip keeps its bars");
        let exact = Rect::from_min_size(pos2(0.0, 0.0), vec2(1600.0, 900.0));
        assert_eq!(fit(exact, 1920, 1080), exact, "a rect of the clip's aspect");
        assert_eq!(fit(panel, 0, 1080).size(), Vec2::ZERO);
    }

    #[test]
    fn bt709_limited_range_matches_the_reference_coefficients() {
        let colour = Colour::of(None);
        let expected = [1.5748, 0.1873, 0.4681, 1.8556];
        assert!(colour.matrix.iter().zip(expected).all(|(a, b)| (a - b).abs() < 1e-3));
        assert_eq!(colour.range(8), [16.0, 219.0, 128.0, 224.0]);
        assert_eq!(colour.range(10), [64.0, 876.0, 512.0, 896.0]);
        let full = Colour { full_range: true, ..colour };
        assert_eq!(full.range(10), [0.0, 1023.0, 512.0, 1023.0]);
    }
}
