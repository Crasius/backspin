//! The filmstrip of the Viewer and Trim and of the full-screen player, with its preview. Painting
//! only: the strip worker that makes the frames, the pointer handling and the playback live with
//! their pages; positions are fractions of the clip's length (0 at the start, 1 at the end).
//!
//! [`Strip::paint`] draws, bottom to top, in one of two looks ([`Look`]):
//!
//! - the cells: [`tokens::FILMSTRIP_FRAMES`] frames side by side, each cropped to its cell
//!   (`object-fit: cover`) with a 1 px line at its right, the last cell's too (the strip ends a
//!   pixel inside its edge); a frame that has not arrived shows the cell's ground. In the panel the
//!   line is the window's colour and the outer corners 6 px; on the picture the line is black at
//!   55 %, the corners 8 px and a 1 px white ring at 16 % runs round the strip;
//! - the Viewer's blue tint up to the playhead and the dimmed frames ahead. During a cut the
//!   tint stays inside the selection and only discarded frames are dimmed.
//! - the kept part's border: 3 px at its top and bottom in the panel, a 2 px white ring on the
//!   picture;
//! - the moments: each one a [`LINE`] wide line in its kind's colour down the strip with a 1 px
//!   dark halo, so it reads on bright frames, under its plate ([`plates`](mod@plates)); one that
//!   goes on also has a [`SPAN`] high bar along the strip's top to where it ends;
//! - the hover line and the playhead. The Viewer uses a white line with a dark edge in both
//!   looks so the boundary stays visible over bright and dark frames.
//! - the moment plates above the playhead, then the handles outside the kept part. The Viewer
//!   offers both handles before a cut too.
//!
//! What stands at the playhead (the tint up to it, the line) goes through [`Strip::follow`], so a page
//! can draw it anew while its clip plays and leave the rest as it is.
//!
//! [`preview`] holds the preview over the strip: the panel's popup and the picture's card.

pub mod plates;
pub mod preview;

use egui::epaint::RectShape;
use egui::{
    Color32, CornerRadius, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, TextureId, pos2, vec2,
};
use ui_theme::theme::tokens::{self, full};
use ui_theme::theme::{self, Palette};

pub use plates::{PLATE, Plate, Sign, Tick, plates};
pub use preview::preview_popup;

/// A moment's line down the strip, in points (our own number).
pub const LINE: f32 = 2.0;
/// The height of the bar of a moment that goes on (our own number).
pub const SPAN: f32 = 3.0;
/// The moments' lines' dark halo (`0 0 0 1px rgba(0,0,0,.5)`).
const HALO: Color32 = Color32::from_black_alpha(128);
/// The ink of what stands on the picture: the dark palette's inverse (`#f1f1f3`) in both themes.
const ON_PICTURE: Color32 = theme::DARK.inverse;
/// How strongly the hover line shows (`rgba(241,241,243,.6)`; on the picture `.hv` at 72 %).
const HOVER_LINE: f32 = 0.6;
const HOVER_LINE_PICTURE: f32 = 0.72;
/// On the picture: the cells' line (`rgba(0,0,0,.55)`), the strip's ring (`rgba(255,255,255,.16)`),
/// Trim's 2 px playhead and its halo (`rgba(0,0,0,.4)`), the kept part's 2 px ring with 3 px
/// corners, the handles' 4 px overhang and 5 px corners with two 2 by 18 grips 2 apart in the
/// window's colour at 55 %.
const CELL_LINE_PICTURE: f32 = 0.55;
const RING_PICTURE: f32 = 0.16;
const PLAYHEAD_PICTURE: f32 = 2.0;
const PLAYHEAD_HALO: f32 = 0.4;
const KEPT_RING: f32 = 2.0;
const KEPT_RADIUS: u8 = 3;
const HANDLE_OVERHANG_PICTURE: f32 = 4.0;
const HANDLE_RADIUS_PICTURE: u8 = 5;
const GRIP_PICTURE: egui::Vec2 = vec2(2.0, 18.0);

/// Where a strip stands: in the bottom panel of the Viewer and Trim, or on the picture of the
/// full-screen player (module doc).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Look {
    #[default]
    Panel,
    Picture,
}

impl Look {
    fn corner(self) -> u8 {
        match self {
            Self::Panel => tokens::RADIUS_SMALL,
            Self::Picture => full::STRIP_RADIUS,
        }
    }

    /// How far the handles reach above and below the strip.
    pub fn handle_overhang(self) -> f32 {
        match self {
            Self::Panel => tokens::HANDLE_OVERHANG,
            Self::Picture => HANDLE_OVERHANG_PICTURE,
        }
    }
}

/// Full-screen dimming over the picture, ahead of the playhead and outside a cut.
const PICTURE_DIM_UPCOMING: f32 = 0.52;
const PICTURE_DIM_CUT: f32 = 0.66;

/// The shapes at the playhead, by its fraction of the clip.
pub type AtPlayhead = Box<dyn Fn(f32) -> Vec<Shape> + Send + Sync>;

/// Paints such shapes on a painter, cut at a rect, for as long as the page stands.
pub type Follow<'a> = &'a dyn Fn(&Painter, Rect, AtPlayhead);

/// What a strip shows (module doc).
#[derive(Clone, Copy, Default)]
pub struct Strip<'a> {
    /// One texture per cell, `None` while it loads.
    pub frames: &'a [Option<TextureId>],
    /// The frames' width over their height, for the crop.
    pub frame_aspect: f32,
    /// Tint played frames and offer trim handles even before a cut starts.
    pub viewer: bool,
    /// The moments, in time order.
    pub ticks: &'a [Tick],
    /// Trim's kept part: its border and handles.
    pub kept: Option<(f32, f32)>,
    pub playhead: Option<f32>,
    /// Who paints what stands there (module doc); none: the strip, once.
    pub follow: Option<Follow<'a>>,
    pub hover: Option<f32>,
    pub look: Look,
}

/// The x of `fraction` across `rect`.
pub fn x_at(rect: Rect, fraction: f32) -> f32 {
    rect.left() + rect.width() * fraction.clamp(0.0, 1.0)
}

/// The fraction under `x` across `rect`.
pub fn fraction_at(rect: Rect, x: f32) -> f32 {
    if rect.width() <= 0.0 { 0.0 } else { ((x - rect.left()) / rect.width()).clamp(0.0, 1.0) }
}

/// The start and end handles of the kept part `(start, end)` of a strip in `rect` in `look`: each
/// outside the kept part, overhanging the strip by the look's overhang.
pub fn handle_rects(rect: Rect, (start, end): (f32, f32), look: Look) -> (Rect, Rect) {
    let overhang = look.handle_overhang();
    let (top, bottom) = (rect.top() - overhang, rect.bottom() + overhang);
    let start_x = x_at(rect, start);
    let end_x = x_at(rect, end);
    (
        Rect::from_min_max(pos2(start_x - tokens::HANDLE_WIDTH, top), pos2(start_x, bottom)),
        Rect::from_min_max(pos2(end_x, top), pos2(end_x + tokens::HANDLE_WIDTH, bottom)),
    )
}

/// The corners of the part of a strip in `look` from `from` to `to`: round only at the strip's
/// own ends.
fn ends(look: Look, from: f32, to: f32) -> CornerRadius {
    let corner = look.corner();
    let (left, right) = (if from <= 0.0 { corner } else { 0 }, if to >= 1.0 { corner } else { 0 });
    CornerRadius { nw: left, sw: left, ne: right, se: right }
}

impl Strip<'_> {
    pub fn paint(&self, painter: &Painter, rect: Rect, palette: &Palette) {
        self.paint_cells(painter, rect, palette);
        self.paint_shading(painter, rect, palette);
        if let Some(kept) = self.kept {
            self.paint_kept_border(painter, rect, kept, palette);
        }
        self.paint_moment_lines(painter, rect);
        if let Some(at) = self.hover {
            let x = x_at(rect, at);
            match self.look {
                Look::Panel => {
                    let line = Stroke::new(1.0, ON_PICTURE.gamma_multiply(HOVER_LINE));
                    painter.vline(x, rect.y_range(), line);
                }
                Look::Picture => {
                    let line =
                        Rect::from_min_max(pos2(x - 1.0, rect.top()), pos2(x + 1.0, rect.bottom()));
                    painter.rect_filled(line, 0, Color32::WHITE.gamma_multiply(HOVER_LINE_PICTURE));
                }
            }
        }
        self.paint_playhead(painter, rect, palette);
        for plate in plates(rect, self.ticks) {
            plates::paint(painter, &plate);
        }
        if self.viewer || self.kept.is_some() {
            self.paint_handles(painter, rect, self.kept.unwrap_or((0.0, 1.0)), palette);
        }
    }

    /// Paints what `shapes` gives for the playhead.
    fn at_playhead(
        &self,
        painter: &Painter,
        rect: Rect,
        shapes: impl Fn(f32) -> Vec<Shape> + Send + Sync + 'static,
    ) {
        match (self.playhead, self.follow) {
            (Some(_), Some(follow)) => follow(painter, rect, Box::new(shapes)),
            (Some(at), None) => painter.extend(shapes(at)),
            (None, _) => {}
        }
    }

    fn paint_playhead(&self, painter: &Painter, rect: Rect, palette: &Palette) {
        let (top, bottom) =
            (rect.top() - tokens::PLAYHEAD_OVERHANG, rect.bottom() + tokens::PLAYHEAD_OVERHANG);
        let width = match self.look {
            Look::Picture if !self.viewer => PLAYHEAD_PICTURE,
            _ => tokens::PLAYHEAD_WIDTH,
        };
        let (has_ring, plain) = (self.viewer || self.look == Look::Picture, palette.inverse);
        // The line reaches over the strip on all sides, its ring a point further.
        let over = rect.expand2(vec2(width / 2.0 + 1.0, tokens::PLAYHEAD_OVERHANG + 1.0));
        self.at_playhead(painter, over, move |at| {
            let x = x_at(rect, at);
            let head =
                Rect::from_min_max(pos2(x - width / 2.0, top), pos2(x + width / 2.0, bottom));
            let ring = Stroke::new(1.0, Color32::BLACK.gamma_multiply(PLAYHEAD_HALO));
            vec![if has_ring {
                RectShape::new(head, 1, Color32::WHITE, ring, StrokeKind::Outside).into()
            } else {
                Shape::rect_filled(head, 2, plain)
            }]
        });
    }

    fn paint_moment_lines(&self, painter: &Painter, rect: Rect) {
        let line_top = rect.top() - tokens::PLAYHEAD_OVERHANG + PLATE;
        let palette = theme::on_picture(painter.ctx());
        for tick in self.ticks {
            let x = x_at(rect, tick.at);
            let color = tick.sign.color(&palette);
            if let Some(until) = tick.until {
                let end = pos2(x_at(rect, until), rect.top() + SPAN);
                let bar = Rect::from_min_max(pos2(x, rect.top()), end);
                painter.rect(bar, 0, color, Stroke::new(1.0, HALO), StrokeKind::Outside);
            }
            let line = Rect::from_min_max(
                pos2(x - LINE / 2.0, line_top.min(rect.bottom())),
                pos2(x + LINE / 2.0, rect.bottom()),
            );
            painter.rect(line, 0, color, Stroke::new(1.0, HALO), StrokeKind::Outside);
        }
    }

    fn paint_cells(&self, painter: &Painter, rect: Rect, palette: &Palette) {
        let count = tokens::FILMSTRIP_FRAMES;
        let width = rect.width() / f32::from(u8::try_from(count).unwrap_or(u8::MAX));
        let cell_aspect = if rect.height() > 0.0 { width / rect.height() } else { 1.0 };
        let uv = cover_uv(cell_aspect, self.frame_aspect);
        let line = match self.look {
            Look::Panel => palette.frame,
            Look::Picture => Color32::BLACK.gamma_multiply(CELL_LINE_PICTURE),
        };
        if self.look == Look::Picture {
            let ring = Stroke::new(1.0, Color32::WHITE.gamma_multiply(RING_PICTURE));
            painter.rect_stroke(rect, self.look.corner(), ring, StrokeKind::Outside);
        }
        let mut left = rect.left();
        for index in 0..count {
            let cell =
                Rect::from_min_max(pos2(left, rect.top()), pos2(left + width, rect.bottom()));
            left += width;
            let corners = CornerRadius {
                nw: if index == 0 { self.look.corner() } else { 0 },
                sw: if index == 0 { self.look.corner() } else { 0 },
                ne: if index + 1 == count { self.look.corner() } else { 0 },
                se: if index + 1 == count { self.look.corner() } else { 0 },
            };
            let frame = self.frames.get(index).copied().flatten();
            let shape = match frame {
                Some(texture) => {
                    RectShape::filled(cell, corners, Color32::WHITE).with_texture(texture, uv)
                }
                None => RectShape::filled(
                    cell,
                    corners,
                    match self.look {
                        Look::Panel => palette.field,
                        Look::Picture => palette.frame,
                    },
                ),
            };
            painter.add(shape);
            // Every cell, the last too, ends in the line (`border-right` on each frame).
            if self.look == Look::Panel || index + 1 < count {
                painter.vline(cell.right() - 0.5, cell.y_range(), Stroke::new(1.0, line));
            }
        }
    }

    fn paint_shading(&self, painter: &Painter, rect: Rect, palette: &Palette) {
        let look = self.look;
        let shade = move |from: f32, to: f32, ink: Color32| {
            let area = Rect::from_min_max(
                pos2(x_at(rect, from), rect.top()),
                pos2(x_at(rect, to), rect.bottom()),
            );
            (to > from).then(|| Shape::rect_filled(area, ends(look, from, to), ink))
        };
        let (ground, cut, upcoming) = match self.look {
            Look::Panel => (palette.frame, tokens::STRIP_DIM_CUT, tokens::STRIP_DIM_UPCOMING),
            Look::Picture => (Color32::BLACK, PICTURE_DIM_CUT, PICTURE_DIM_UPCOMING),
        };
        let (start, end) = self.kept.unwrap_or((0.0, 1.0));
        let cut = ground.gamma_multiply(cut);
        painter.extend([shade(0.0, start, cut), shade(end, 1.0, cut)].into_iter().flatten());
        if !self.viewer {
            return;
        }
        let played = palette.accent.gamma_multiply(tokens::STRIP_TINT_PLAYED);
        let upcoming = self.kept.is_none().then(|| ground.gamma_multiply(upcoming));
        self.at_playhead(painter, rect, move |at| {
            let ahead = upcoming.and_then(|ink| shade(at, end, ink));
            [shade(start, at.min(end), played), ahead].into_iter().flatten().collect()
        });
    }

    fn paint_kept_border(
        &self,
        painter: &Painter,
        rect: Rect,
        (start, end): (f32, f32),
        palette: &Palette,
    ) {
        let (left, right) = (x_at(rect, start), x_at(rect, end));
        match self.look {
            Look::Panel => {
                let border = tokens::KEPT_BORDER;
                for band in [
                    Rect::from_min_max(pos2(left, rect.top()), pos2(right, rect.top() + border)),
                    Rect::from_min_max(
                        pos2(left, rect.bottom() - border),
                        pos2(right, rect.bottom()),
                    ),
                ] {
                    painter.rect_filled(band, 0, palette.inverse);
                }
            }
            Look::Picture => {
                let kept = Rect::from_min_max(pos2(left, rect.top()), pos2(right, rect.bottom()));
                let ring = Stroke::new(KEPT_RING, Color32::WHITE);
                painter.rect_stroke(kept, KEPT_RADIUS, ring, StrokeKind::Inside);
            }
        }
    }

    fn paint_handles(&self, painter: &Painter, rect: Rect, kept: (f32, f32), palette: &Palette) {
        let (first, second) = handle_rects(rect, kept, self.look);
        for handle in [first, second] {
            match self.look {
                Look::Panel => {
                    painter.rect_filled(handle, tokens::RADIUS_TILE, palette.inverse);
                    for side in [-1.0, 1.0] {
                        let center = handle.center() + vec2(side * tokens::HANDLE_GRIP.x, 0.0);
                        painter.rect_filled(
                            Rect::from_center_size(center, tokens::HANDLE_GRIP),
                            1,
                            palette.frame,
                        );
                    }
                }
                Look::Picture => {
                    painter.rect_filled(handle, HANDLE_RADIUS_PICTURE, Color32::WHITE);
                    let ink = palette.frame.gamma_multiply(CELL_LINE_PICTURE);
                    for side in [-1.0, 1.0] {
                        let center = handle.center() + vec2(side * GRIP_PICTURE.x, 0.0);
                        painter.rect_filled(Rect::from_center_size(center, GRIP_PICTURE), 1, ink);
                    }
                }
            }
        }
    }
}

/// The part of a frame with `frame_aspect` that fills a cell with `cell_aspect`, centred.
pub fn cover_uv(cell_aspect: f32, frame_aspect: f32) -> Rect {
    if frame_aspect <= 0.0 || cell_aspect <= 0.0 {
        return Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
    }
    if frame_aspect > cell_aspect {
        let width = cell_aspect / frame_aspect;
        Rect::from_min_max(pos2(0.5 - width / 2.0, 0.0), pos2(0.5 + width / 2.0, 1.0))
    } else {
        let height = frame_aspect / cell_aspect;
        Rect::from_min_max(pos2(0.0, 0.5 - height / 2.0), pos2(1.0, 0.5 + height / 2.0))
    }
}

#[cfg(test)]
mod tests {
    use egui::{Rect, pos2, vec2};
    use ui_theme::theme::{self, tokens};

    use super::plates::MARK;
    use super::{Look, Tick, cover_uv, fraction_at, handle_rects, plates, x_at};
    use crate::markers::{self, Mark};

    /// The Viewer's strip.
    fn board_strip() -> Rect {
        Rect::from_min_size(pos2(31.0, 736.0), vec2(1378.0, tokens::FILMSTRIP_HEIGHT))
    }

    /// The shapes `strip` paints into `rect`, in paint order.
    fn painted(
        strip: super::Strip<'static>,
        rect: Rect,
        palette: &'static ui_theme::theme::Palette,
    ) -> Vec<egui::Shape> {
        let mut harness = egui_kittest::Harness::builder()
            .with_size(vec2(1440.0, 900.0))
            .with_context_setup(|ctx| {
                ui_theme::test_support::install(ctx);
                crate::install(ctx);
            })
            .build_ui(move |ui| strip.paint(ui.painter(), rect, palette));
        harness.run();
        harness.output().shapes.iter().map(|clipped| clipped.shape.clone()).collect()
    }

    /// A kill, a headshot, a death and a round won, and a kill 10 points after the death.
    const MOMENTS: [Tick; 5] = [
        Tick::of(0.2, Mark::Diamond),
        Tick::of(0.4, Mark::RingWithDot),
        Tick::of(0.6, Mark::Cross),
        Tick::of(0.6 + 10.0 / 1378.0, Mark::Diamond),
        Tick::of(0.8, Mark::Square),
    ];

    #[test]
    fn a_plate_carries_its_kinds_marker_in_its_kinds_colour_above_its_line() {
        let strip = board_strip();
        let shapes = painted(
            super::Strip {
                viewer: true,
                ticks: &MOMENTS,
                playhead: Some(MOMENTS[0].at),
                ..super::Strip::default()
            },
            strip,
            &theme::LIGHT,
        );
        let first = pos2(x_at(strip, MOMENTS[0].at), strip.center().y);
        let playhead = shapes
            .iter()
            .position(|shape| {
                matches!(shape, egui::Shape::Rect(r) if r.rect.top() < strip.top()
                && r.rect.bottom() > strip.bottom() && r.rect.contains(first))
            })
            .expect("playhead at the first event");
        // The kill 10 points after the death shares its plate.
        let own: Vec<_> =
            plates(strip, &MOMENTS).flat_map(|plate| plate.signs().collect::<Vec<_>>()).collect();
        assert_eq!(own.len(), MOMENTS.len());
        for (center, own) in own {
            let super::Sign::Mark(marker) = own.sign else { panic!("a marker") };
            // The dark palette's colour in the light theme too: it stands on the dark plate.
            let color = markers::color(marker, &theme::DARK);
            let mark = markers::shapes(center, MARK, marker, color);
            let at = |shape: &egui::Shape| shapes.iter().position(|painted| painted == shape);
            for part in mark.iter().filter(|part| !matches!(part, egui::Shape::Noop)) {
                let index = at(part).unwrap_or_else(|| panic!("{marker:?}'s marker"));
                let plate = shapes[..index].iter().rposition(|shape| match shape {
                    egui::Shape::Circle(circle) => {
                        circle.center == center && circle.radius >= MARK / 2.0
                    }
                    egui::Shape::Rect(capsule) => {
                        capsule.rect.height() < super::PLATE && capsule.rect.contains(center)
                    }
                    _ => false,
                });
                assert!(plate.is_some_and(|at| at > playhead), "{marker:?} above the playhead");
            }
        }
        // One line per moment, the joined kill's too, in its kind's colour.
        let lines: Vec<(f32, egui::Color32)> = shapes
            .iter()
            .filter_map(|shape| match shape {
                egui::Shape::Rect(rect)
                    if rect.rect.width() == super::LINE
                        && (rect.rect.bottom() - strip.bottom()).abs() < 0.01 =>
                {
                    Some((rect.rect.center().x, rect.fill))
                }
                _ => None,
            })
            .collect();
        let expected: Vec<(f32, egui::Color32)> = MOMENTS
            .iter()
            .map(|tick| (x_at(strip, tick.at), tick.sign.color(&theme::DARK)))
            .collect();
        assert_eq!(lines, expected);
    }

    #[test]
    fn handles_sit_outside_the_kept_part() {
        let strip = Rect::from_min_size(pos2(100.0, 500.0), vec2(1000.0, tokens::FILMSTRIP_HEIGHT));
        let (start, end) = handle_rects(strip, (0.22, 0.73), Look::Panel);
        assert_eq!(
            start.right(),
            x_at(strip, 0.22),
            "the start handle ends where the kept part starts"
        );
        assert_eq!(end.left(), x_at(strip, 0.73));
        assert!((fraction_at(strip, 320.0) - 0.22).abs() < 1e-6);
        assert_eq!(fraction_at(strip, 0.0), 0.0, "clamped");
    }

    #[test]
    fn a_wide_frame_is_cropped_at_its_sides_to_cover_a_narrow_cell() {
        let uv = cover_uv(1.0, 16.0 / 9.0);
        assert!((uv.width() - 9.0 / 16.0).abs() < 1e-6, "{uv:?}");
        assert!((uv.center().x - 0.5).abs() < 1e-6, "centred");
        assert_eq!(uv.height(), 1.0);
        let tall = cover_uv(16.0 / 9.0, 1.0);
        assert_eq!(tall.width(), 1.0);
    }
}
