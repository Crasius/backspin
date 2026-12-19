//! The hover overlay: after the pointer rested half a second on a tile (`super::rest`), a 390 by
//! 219 picture grows from it, centred on the tile and kept inside the wall, at least [`TOP_MARGIN`]
//! under its top; a tile at least that big (a day's hero) plays in place. It has the white 2 px
//! ring and a deep shadow, plays the clip's cut muted and in a loop
//! (`bsp_model::clip::preview::hover_pieces`: each moment from 1.5 s before to 1.0 s after, close
//! ones merged, three 2 s pieces of a clip without moments; the whole clip under General > Library
//! "Whole clip"), shows the muted sign at its top right, and names at its bottom the piece ("Kill,
//! 3 of 5"), the time ("Preview 0:06 of 0:12") and one bar per piece, filled as far as the preview
//! came. The stored picture stands in until the player's first frame. The cut is one of the whole
//! file ([`pieces`]): a trim is saved by cutting a file, so the in and out points an older version
//! kept in a sidecar narrow nothing here.
//!
//! The overlay lies above the wall, so the tile under it keeps its rect and its rest (UL-19): the
//! pointer on the overlay counts as on its tile. A click on it asks what a click on the tile
//! asks, a secondary click opens the tile's menu (`crate::ui::tile::on_overlay`); the pointer leaving
//! both closes it and lets the player go.
//!
//! The wheel over the overlay scrolls the wall ([`wheel`]): egui's scroll area takes the wheel
//! only where its own layer is the top one under the pointer, and over the overlay that is the
//! overlay's. The wall then moves under the pointer, which ends the tile's rest and closes the
//! overlay, so it never stays over another tile.

use bsp_model::clip::kinds;
use bsp_model::clip::preview::{PreviewPiece, hover_pieces};
use bsp_model::clip::{Sidecar, Trim};
use bsp_model::ids::ClipId;
use bsp_model::settings::HoverPreview as Mode;
use bsp_model::time::TimeSpan;
use bsp_store::library::ClipEntry;
use egui::load::SizedTexture;
use egui::{
    Area, Color32, Context, CornerRadius, Id, Image, LayerId, Order, Pos2, Rect, Response, Sense,
    Shadow, Stroke, StrokeKind, Ui, Vec2, pos2, vec2,
};
use ui_theme::text;
use ui_theme::theme::tokens::TypeRole;
use ui_theme::theme::{self, icons};

use crate::thumbs::Thumb;
use crate::ui::{HoverPreview, PAGE_PADDING, picture};

/// The overlay's picture (390 wide, 219 high).
pub const SIZE: Vec2 = vec2(390.0, 219.0);
/// The least room between the overlay and the wall's top (72 under a 56 head).
pub const TOP_MARGIN: f32 = 16.0;
const RADIUS: u8 = 8;
/// The muted sign: a 28 px circle of black at .55 10 in from the top right, its glyph 12 px (a
/// 14 px SVG speaker draws 11 by 10; the app's at 12 px is as large).
const MUTED: f32 = 28.0;
const MUTED_INSET: f32 = 10.0;
const MUTED_GLYPH: f32 = 12.0;
/// The words and bars at the bottom (`padding: 28px 12px 10px`, `gap: 8px`; bars 4 high, 3
/// apart), on a gradient to black at .85.
const PAD_TOP: f32 = 28.0;
const PAD_SIDE: f32 = 12.0;
const PAD_BOTTOM: f32 = 10.0;
const ROW_GAP: f32 = 8.0;
const BAR: f32 = 4.0;
const BAR_GAP: f32 = 3.0;
const GRADIENT_ALPHA: f32 = 0.85;
const PLATE_ALPHA: u8 = 140;
const BAR_TRACK_ALPHA: u8 = 77;
/// The shadow (`0 20px 50px rgba(0,0,0,.7)`).
const SHADOW: Shadow =
    Shadow { offset: [0, 20], blur: 50, spread: 0, color: Color32::from_black_alpha(178) };

/// The overlay's clip and its cut, kept while it stays open.
#[derive(Default)]
pub(crate) struct OverlayState {
    clip: Option<ClipId>,
    pieces: Vec<PreviewPiece>,
    /// Where it stood last frame: the pointer on it counts as on its tile.
    rect: Option<Rect>,
    /// The moment the preview showed last frame.
    at: Option<TimeSpan>,
}

impl OverlayState {
    /// The clip whose overlay the pointer is on (last frame's rect), if any.
    pub fn pointed(&self, pointer: Option<Pos2>) -> Option<ClipId> {
        let rect = self.rect?;
        pointer.filter(|at| rect.contains(*at)).and(self.clip)
    }

    /// The overlay's clip.
    pub fn clip(&self) -> Option<ClipId> {
        self.clip
    }

    /// Where it stood and the moment it showed last frame (the walkthroughs measure it).
    pub fn drawn(&self) -> Option<(Rect, Option<TimeSpan>)> {
        self.rect.map(|rect| (rect, self.at))
    }

    pub fn close(&mut self) {
        *self = Self::default();
    }
}

/// The overlay's area: above the wall, under the menus and tooltips (Foreground and Tooltip).
const ORDER: Order = Order::Middle;
/// A wheel step smaller than this moves nothing (our own number, in points).
const WHEEL_STILL: f32 = 0.01;

fn area_id(clip: ClipId) -> Id {
    Id::unique(("library overlay", clip))
}

/// The wall's scroll offset after this frame's wheel, while the pointer is on the overlay and
/// nothing lies over it (module doc); `offset` is the wall's now. Takes the wheel, so nothing
/// else scrolls by it.
pub(in crate::ui) fn wheel(ctx: &Context, state: &OverlayState, offset: f32) -> Option<f32> {
    let pointer = ctx.pointer_hover_pos()?;
    let clip = state.pointed(Some(pointer))?;
    if ctx.layer_id_at(pointer) != Some(LayerId::new(ORDER, area_id(clip))) {
        return None;
    }
    let delta = ctx.input(|input| input.smooth_scroll_delta.y);
    if delta.abs() < WHEEL_STILL {
        return None;
    }
    ctx.input_mut(|input| input.smooth_scroll_delta.y = 0.0);
    Some((offset - delta).max(0.0))
}

/// The cut a hover plays of `entry` in `mode` (module doc), from the whole file.
pub fn pieces(entry: &ClipEntry, mode: Mode) -> Vec<PreviewPiece> {
    let sidecar = &entry.sidecar;
    let range = Trim { start: TimeSpan::ZERO, end: sidecar.duration };
    match mode {
        Mode::Off => Vec::new(),
        Mode::Moments => hover_pieces(&sidecar.markers, &sidecar.kinds, range),
        Mode::WholeClip => {
            vec![PreviewPiece { start: range.start, end: range.end, moment: None, moments: 0 }]
        }
    }
}

/// Where the overlay of a tile at `tile` stands inside `wall` (module doc): between the wall's
/// side paddings, where the tiles stand, and [`TOP_MARGIN`] under its top.
pub fn place(tile: Rect, wall: Rect) -> Rect {
    let wall = wall.shrink2(vec2(PAGE_PADDING, 0.0));
    let rect = Rect::from_center_size(tile.center(), SIZE.max(tile.size()));
    let top = wall.top() + TOP_MARGIN;
    let mut shift = Vec2::ZERO;
    if rect.right() > wall.right() {
        shift.x = wall.right() - rect.right();
    }
    if rect.left() + shift.x < wall.left() {
        shift.x = wall.left() - rect.left();
    }
    if rect.bottom() > wall.bottom() {
        shift.y = wall.bottom() - rect.bottom();
    }
    if rect.top() + shift.y < top {
        shift.y = top - rect.top();
    }
    rect.translate(shift)
}

/// Draws the overlay of `entry` grown from `tile` inside `wall` above the wall's layer; its
/// response, which stands for the tile's.
pub(in crate::ui) fn show(
    ui: &Ui,
    state: &mut OverlayState,
    (entry, title, thumb): (&ClipEntry, &str, Thumb),
    (from, wall): (Rect, Rect),
    (mode, preview): (Mode, Option<&mut (dyn HoverPreview + '_)>),
) -> Response {
    if state.clip != Some(entry.id) {
        *state = OverlayState {
            clip: Some(entry.id),
            pieces: pieces(entry, mode),
            ..OverlayState::default()
        };
    }
    let rect = place(from, wall);
    let id = area_id(entry.id);
    let pieces = state.pieces.clone();
    let mut at = None;
    let response = Area::new(id)
        .order(ORDER)
        .fixed_pos(rect.min)
        .constrain(false)
        .show(ui.ctx(), |ui| {
            ui.set_clip_rect(wall);
            let response = ui.allocate_rect(rect, Sense::click_and_drag());
            let painter = ui.painter();
            painter.add(SHADOW.as_shape(rect, RADIUS));
            painter.rect_filled(rect, RADIUS, Color32::BLACK);
            if let Thumb::Ready { texture, size, .. } = thumb {
                Image::from_texture(SizedTexture::new(texture, size))
                    .uv(picture::cover(size, rect.size()))
                    .corner_radius(RADIUS)
                    .paint_at(ui, rect);
            }
            if let Some(preview) = preview {
                at = preview.paint(ui, entry, &pieces, rect);
            }
            muted(ui, rect);
            bottom(ui, rect, (&pieces, at), (title, &entry.sidecar));
            let ring = Stroke::new(2.0, theme::DARK.text_primary);
            ui.painter().rect_stroke(rect, RADIUS, ring, StrokeKind::Outside);
            response
        })
        .inner;
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::accesskit::Role::Button,
            true,
            format!("Preview of {title}"),
        )
    });
    state.rect = Some(rect);
    state.at = at;
    response
}

/// The muted sign at the top right.
fn muted(ui: &Ui, rect: Rect) {
    let center =
        pos2(rect.right() - MUTED_INSET - MUTED / 2.0, rect.top() + MUTED_INSET + MUTED / 2.0);
    ui.painter().circle_filled(center, MUTED / 2.0, Color32::from_black_alpha(PLATE_ALPHA));
    ui_widgets::glyph::paint(ui, icons::SPEAKER_X, center, MUTED_GLYPH, Color32::WHITE);
}

/// Where the preview stands in its cut: the piece it plays, the time played of the whole cut,
/// and each piece's filled share.
#[derive(Clone, Debug, PartialEq)]
pub struct Progress {
    pub piece: usize,
    pub played: TimeSpan,
    pub total: TimeSpan,
    pub fills: Vec<f32>,
}

/// The progress at `at` (the clip's moment the preview shows), or at the cut's start.
pub fn progress(pieces: &[PreviewPiece], at: Option<TimeSpan>) -> Progress {
    let total = pieces.iter().fold(TimeSpan::ZERO, |sum, piece| sum + piece.length());
    let piece =
        at.and_then(|at| pieces.iter().rposition(|piece| piece.start <= at)).unwrap_or_default();
    let mut played = TimeSpan::ZERO;
    let fills = pieces
        .iter()
        .enumerate()
        .map(|(index, each)| {
            let share = match index.cmp(&piece) {
                std::cmp::Ordering::Less => 1.0,
                std::cmp::Ordering::Greater => 0.0,
                std::cmp::Ordering::Equal => {
                    let into = at.map_or(TimeSpan::ZERO, |at| (at - each.start).min(each.length()));
                    let length = each.length().as_secs_f64();
                    if length > 0.0 {
                        ui_theme::narrow(into.as_secs_f64() / length).clamp(0.0, 1.0)
                    } else {
                        0.0
                    }
                }
            };
            played =
                played + TimeSpan::from_secs_f64(each.length().as_secs_f64() * f64::from(share));
            share
        })
        .collect();
    Progress { piece, played, total, fills }
}

/// The piece's name: "Kill, 3 of 5", its first moment by the words the clip's own `kinds` have
/// for that marker, as the editor's moments read (`kinds::label_of`: a kind's value words where
/// it has them, "Clutch 1v2, 1 of 2"; the id for a kind they do not hold); "Part 2 of 3" for a
/// clip without moments; the clip's title for the whole clip.
pub fn piece_label(
    pieces: &[PreviewPiece],
    piece: usize,
    (title, clip): (&str, &Sidecar),
) -> String {
    let count = pieces.len();
    let held = pieces.get(piece);
    let moment = held.and_then(|piece| piece.moment).and_then(|place| clip.markers.get(place));
    match (moment, held) {
        (Some(marker), _) => {
            format!("{}, {} of {count}", kinds::label_of(&clip.kinds, marker), piece + 1)
        }
        (None, Some(_)) if count > 1 => format!("Part {} of {count}", piece + 1),
        _ => title.to_owned(),
    }
}

/// The words and bars at the bottom on their gradient.
fn bottom(
    ui: &Ui,
    rect: Rect,
    (pieces, at): (&[PreviewPiece], Option<TimeSpan>),
    (title, clip): (&str, &Sidecar),
) {
    let progress = progress(pieces, at);
    let name_font = TypeRole::Lead.font_at(14.0);
    let time_font = TypeRole::Small.font();
    let line = text::rows_height(ui.ctx(), &name_font, 1);
    let height = PAD_TOP + line + ROW_GAP + BAR + PAD_BOTTOM;
    let band = Rect::from_min_max(pos2(rect.left(), rect.bottom() - height), rect.max);
    gradient(ui, band);
    let dark = theme::DARK;
    let room = rect.width() - 2.0 * PAD_SIDE;
    let words_bottom = rect.bottom() - PAD_BOTTOM - BAR - ROW_GAP;
    let time = format!("Preview {} of {}", progress.played, progress.total);
    let time_galley = text::line(ui, &time, time_font, dark.text_strong, room);
    let time_rect = Rect::from_min_size(
        pos2(rect.right() - PAD_SIDE - time_galley.size().x, words_bottom - time_galley.size().y),
        time_galley.size(),
    );
    let name = piece_label(pieces, progress.piece, (title, clip));
    let name_room = (time_rect.left() - PAD_SIDE - rect.left() - PAD_SIDE).max(0.0);
    let name_galley = text::line(ui, &name, name_font, dark.text_primary, name_room);
    let name_at = pos2(rect.left() + PAD_SIDE, words_bottom - name_galley.size().y);
    ui.painter().galley(name_at, name_galley, dark.text_primary);
    ui.painter().galley(time_rect.min, time_galley, dark.text_strong);
    let count = progress.fills.len().max(1);
    let gaps = BAR_GAP * crate::ui::layout::float(count - 1);
    let width = (room - gaps) / crate::ui::layout::float(count);
    let top = rect.bottom() - PAD_BOTTOM - BAR;
    for (index, fill) in progress.fills.iter().enumerate() {
        let left = rect.left() + PAD_SIDE + crate::ui::layout::float(index) * (width + BAR_GAP);
        let bar = Rect::from_min_size(pos2(left, top), vec2(width, BAR));
        let corner = CornerRadius::same(2);
        ui.painter().rect_filled(bar, corner, Color32::from_white_alpha(BAR_TRACK_ALPHA));
        if *fill > 0.0 {
            let filled = Rect::from_min_size(bar.min, vec2(width * fill, BAR));
            ui.painter().rect_filled(filled, corner, Color32::WHITE);
        }
    }
}

/// The bottom gradient inside the overlay's rounded corners.
fn gradient(ui: &Ui, band: Rect) {
    let height = band.height();
    let mut mesh = egui::Mesh::default();
    let shade = |share: f32| {
        let alpha = (GRADIENT_ALPHA * share * 255.0).round().clamp(0.0, 255.0);
        Color32::from_black_alpha(narrow_alpha(alpha))
    };
    let foot = band.bottom() - f32::from(RADIUS);
    mesh.colored_vertex(band.left_top(), shade(0.0));
    mesh.colored_vertex(band.right_top(), shade(0.0));
    mesh.colored_vertex(pos2(band.left(), foot), shade((foot - band.top()) / height));
    mesh.colored_vertex(pos2(band.right(), foot), shade((foot - band.top()) / height));
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(1, 3, 2);
    ui.painter().add(mesh);
    let corners = CornerRadius { nw: 0, ne: 0, sw: RADIUS, se: RADIUS };
    let last = Rect::from_min_max(pos2(band.left(), foot), band.max);
    ui.painter().rect_filled(last, corners, shade(1.0));
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "rounded and clamped into 0..=255 first"
)]
fn narrow_alpha(alpha: f32) -> u8 {
    alpha as u8
}

#[cfg(test)]
mod tests {
    use bsp_model::clip::preview::PreviewPiece;
    use bsp_model::clip::{ClipKind, Trim};
    use bsp_model::settings::HoverPreview as Mode;
    use bsp_model::time::TimeSpan;
    use egui::{Rect, pos2, vec2};

    use super::{SIZE, TOP_MARGIN, piece_label, pieces, place, progress};
    use crate::logic::tests::{clip, kill, marker, valued};

    fn piece(start: f64, moment: Option<usize>) -> PreviewPiece {
        PreviewPiece {
            start: TimeSpan::from_secs_f64(start),
            end: TimeSpan::from_secs_f64(start + 2.5),
            moment,
            moments: usize::from(moment.is_some()),
        }
    }

    #[test]
    fn the_overlay_grows_centred_and_stays_in_the_wall() {
        let wall = Rect::from_min_max(pos2(0.0, 56.0), pos2(1440.0, 932.0));
        // The first row's third tile; centred, the overlay would rise above the wall's top margin,
        // so it stands 16 under the wall's top (72).
        let tile = Rect::from_min_size(pos2(488.0, 98.0), vec2(230.0, 129.4));
        let over = place(tile, wall);
        assert!((over.size() - SIZE).length() < 0.01, "{over:?}");
        assert!((over.center().x - tile.center().x).abs() < 0.01, "centred: {over:?}");
        assert!((over.top() - (wall.top() + TOP_MARGIN)).abs() < 0.01, "pushed down: {over:?}");
        let corner = Rect::from_min_size(pos2(1190.0, 780.0), vec2(230.0, 129.4));
        let kept = place(corner, wall);
        assert!(
            (kept.right() - (wall.right() - 20.0)).abs() < 0.01,
            "inside the padding: {kept:?}"
        );
        assert!(kept.bottom() <= wall.bottom() + 0.01);
        let hero = Rect::from_min_size(pos2(20.0, 300.0), vec2(464.0, 262.75));
        assert_eq!(place(hero, wall), hero, "a hero plays in place");
    }

    /// The in and out points an older version kept in a sidecar cut nothing, so the preview plays
    /// the whole file's moments and, as "Whole clip", the whole file.
    #[test]
    fn a_legacy_trim_in_the_sidecar_narrows_no_hover_cut() {
        let plain = clip(7, "cs2", ClipKind::Auto, &[kill(false)]);
        let mut legacy = plain.clone();
        let (start, end) = (TimeSpan::from_secs(2), TimeSpan::from_secs(10));
        legacy.sidecar.trim = Some(Trim { start, end });
        let spans = |mode| -> Vec<(i64, i64, usize)> {
            let cut = pieces(&legacy, mode);
            assert_eq!(cut, pieces(&plain, mode), "as the clip without the trim");
            cut.iter().map(|p| (p.start.as_millis(), p.end.as_millis(), p.moments)).collect()
        };
        assert_eq!(spans(Mode::Moments), [(28_500, 31_000, 1)], "the kill outside the old trim");
        assert_eq!(spans(Mode::WholeClip), [(0, 45_000, 0)]);
        assert_eq!(spans(Mode::Off), []);
    }

    #[test]
    fn the_board_cut_reads_kill_3_of_5_at_six_seconds_of_twelve() {
        let kills = clip(7, "cs2", ClipKind::Auto, &vec![kill(false); 5]).sidecar;
        let pieces: Vec<PreviewPiece> =
            (0..5_u8).map(|i| piece(2.0 + 6.0 * f64::from(i), Some(usize::from(i)))).collect();
        let at = TimeSpan::from_secs_f64(14.0 + 1.0);
        let shown = progress(&pieces, Some(at));
        assert_eq!(shown.piece, 2);
        assert_eq!(shown.fills, [1.0, 1.0, 0.4, 0.0, 0.0]);
        assert_eq!(
            (shown.played.to_string(), shown.total.to_string()),
            ("0:06".into(), "0:12".into())
        );
        assert_eq!(piece_label(&pieces, shown.piece, ("Clip", &kills)), "Kill, 3 of 5");
        let plain: Vec<PreviewPiece> = (0..3).map(|i| piece(f64::from(i) * 10.0, None)).collect();
        assert_eq!(piece_label(&plain, 1, ("Clip", &kills)), "Part 2 of 3");
        assert_eq!(piece_label(&plain[..1], 0, ("Clip", &kills)), "Clip", "the whole clip");
        assert_eq!(progress(&plain, None).fills, [0.0, 0.0, 0.0], "before the first frame");
    }

    /// A piece reads as the editor's moment of the same marker does: a kind with value words by
    /// its value, a kind the clip does not describe by its id.
    #[test]
    fn a_piece_is_named_by_its_first_moments_own_words() {
        let markers = [valued("clutch", 2), marker("a_kind_of_a_newer_build"), kill(true)];
        let held = clip(7, "cs2", ClipKind::Auto, &markers);
        let cut = pieces(&held, Mode::Moments);
        assert_eq!(cut.len(), 1, "one time, one piece");
        assert_eq!(cut[0].moment, Some(0));
        let two = [cut[0], piece(40.0, Some(1))];
        let labels = [0, 1].map(|at| piece_label(&two, at, ("Clip", &held.sidecar)));
        assert_eq!(labels, ["Clutch 1v2, 1 of 2", "a_kind_of_a_newer_build, 2 of 2"]);
        let beyond = [piece(1.0, Some(9)), piece(9.0, Some(2))];
        let labels = [0, 1].map(|at| piece_label(&beyond, at, ("Clip", &held.sidecar)));
        assert_eq!(labels, ["Part 1 of 2", "Headshot, 2 of 2"], "a place the clip lacks");
    }
}
