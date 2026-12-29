//! The app's own parts on an add-on's page ([`ui_view::Parts`]): clips as the wall shows them, bare
//! pictures side by side, and one large for the player.
//!
//! A click opens the clip in the Viewer over the page, so Back leads to where the user was. What a
//! view asked for is done after it was drawn ([`run`]): the page borrows the library meanwhile.
//! A clip that is gone is passed over; the add-on hears of it and shows its page again.

use backspin_contract::clip::ClipId;
use backspin_contract::view::{Picture, Shows};
use bsp_store::library::ClipEntry;
use egui::accesskit::Role;
use egui::{Context, Rect, Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo, pos2, vec2};
use ui_library::Library;
use ui_library::logic::words;
use ui_theme::theme::{self, icons, tokens};
use ui_view::{Parts, Pictures, Shown};
use ui_widgets::controls::filmstrip::cover_uv;
use ui_widgets::{focus, glyph};

use super::pictures::Shelf;
use super::{contract_id, library_id};
use crate::app::nav::{Move, Page};
use crate::app::{App, actions};

/// The least width of a clip, the most in one row, and the wall's gap between two.
const LEAST: f32 = 200.0;
const MOST: usize = 8;
const GAP: f32 = tokens::SPACE_XS;
const SHAPE: f32 = 16.0 / 9.0;

/// What a view asked of the app.
enum Does {
    Open(ClipId),
    /// An add-on's clips on the wall.
    ShowOnWall(String, Shows),
    Link(String),
}

/// The parts of one page in one frame.
pub struct AppParts<'a> {
    library: &'a Library,
    shelf: Shelf,
    does: Vec<Does>,
    is_closed: bool,
}

/// What came of a frame; [`run`] does it.
pub struct Done {
    does: Vec<Does>,
    /// The view wants what it stands in closed.
    pub is_closed: bool,
}

impl<'a> AppParts<'a> {
    pub fn new(library: &'a Library, shelf: &Shelf) -> Self {
        Self { library, shelf: shelf.clone(), does: Vec::new(), is_closed: false }
    }

    pub fn done(self) -> Done {
        Done { does: self.does, is_closed: self.is_closed }
    }

    fn entry(&self, clip: ClipId) -> Option<&'a ClipEntry> {
        library_id(clip).and_then(|clip| self.library.entry(clip))
    }

    fn there(&self, clips: &[ClipId]) -> Vec<&'a ClipEntry> {
        clips.iter().filter_map(|clip| self.entry(*clip)).collect()
    }

    fn clip(&mut self, ui: &mut Ui, rect: Rect, entry: &ClipEntry) {
        let clip = contract_id(entry.id);
        let id = ui.scope_id().with(("clip of an add-on", entry.id));
        let response = ui.interact(rect, id, Sense::click());
        let title = words::title(&entry.sidecar);
        response.widget_info(|| WidgetInfo::labeled(Role::Button, true, &title));
        if response.clicked() {
            self.does.push(Does::Open(clip));
        }
        if !ui.is_rect_visible(rect) {
            return;
        }
        let palette = theme::palette(ui.ctx());
        let radius = tokens::RADIUS_SMALL;
        match self.shelf.picture(ui.ctx(), "", &Picture::Clip(clip), rect.size()) {
            Shown::Ready(texture, size) => {
                let uv = cover_uv(rect.aspect_ratio(), size.x / size.y.max(1.0));
                let picture = egui::Image::new((texture, rect.size())).uv(uv).corner_radius(radius);
                picture.paint_at(ui, rect);
            }
            Shown::Loading | Shown::Missing => {
                ui.painter().rect_filled(rect, radius, palette.control);
            }
        }
        if response.hovered() {
            let edge = Stroke::new(tokens::RING_WIDTH, palette.accent);
            ui.painter().rect_stroke(rect, radius, edge, StrokeKind::Inside);
            let plate = palette.deep.gamma_multiply(0.7);
            ui.painter().circle_filled(rect.center(), tokens::ICON_LARGE, plate);
            glyph::paint(ui, icons::PLAY, rect.center(), tokens::ICON_LARGE, palette.text_primary);
        }
        focus::ring_control(ui, &response, rect);
        response.on_hover_text(title);
    }
}

#[expect(clippy::cast_precision_loss, reason = "a library's clips, far below 2^24")]
fn count(of: usize) -> f32 {
    of as f32
}

/// How many clips stand side by side at `width`, and how large each is.
fn grid(width: f32) -> (usize, Vec2) {
    let mut columns = 1;
    let mut own = width;
    for more in 2..=MOST {
        let parts = count(more);
        let next = (width - (parts - 1.0) * GAP) / parts;
        if next < LEAST {
            break;
        }
        (columns, own) = (more, next);
    }
    let own = own.floor().max(1.0);
    (columns, vec2(own, (own / SHAPE).round()))
}

fn rows(clips: usize, columns: usize, in_one_line: bool) -> usize {
    if in_one_line { clips.min(1) } else { clips.div_ceil(columns) }
}

impl Parts for AppParts<'_> {
    fn clips(&mut self, ui: &mut Ui, clips: &[ClipId], in_one_line: bool) {
        let there = self.there(clips);
        let (columns, size) = grid(ui.available_width());
        let shown = if in_one_line { columns.min(there.len()) } else { there.len() };
        let from = ui.max_rect().min;
        for (index, entry) in there.into_iter().take(shown).enumerate() {
            let (row, column) = (index / columns, index % columns);
            let step = size + Vec2::splat(GAP);
            let at = from + vec2(count(column) * step.x, count(row) * step.y);
            self.clip(ui, Rect::from_min_size(at, size), entry);
        }
    }

    fn clips_height(
        &mut self,
        _: &Context,
        clips: &[ClipId],
        in_one_line: bool,
        width: f32,
    ) -> f32 {
        let (columns, size) = grid(width);
        let rows = count(rows(self.there(clips).len(), columns, in_one_line));
        (rows * (size.y + GAP) - GAP).max(0.0)
    }

    fn player(&mut self, ui: &mut Ui, clip: ClipId) {
        let Some(entry) = self.entry(clip) else { return };
        let room = ui.max_rect();
        let size = vec2(room.width(), room.width() / SHAPE);
        let size =
            if size.y > room.height() { vec2(room.height() * SHAPE, room.height()) } else { size };
        let corner = pos2(room.center().x - size.x / 2.0, room.top());
        self.clip(ui, Rect::from_min_size(corner, size), entry);
    }

    fn show_on_wall(&mut self, addon: &str, shows: &Shows) {
        self.does.push(Does::ShowOnWall(addon.to_owned(), shows.clone()));
    }

    fn on_wall(&self, addon: &str) -> Option<String> {
        self.library.shown_of().filter(|(own, _)| *own == addon).map(|(_, key)| key.to_owned())
    }

    fn open_url(&mut self, url: &str) {
        self.does.push(Does::Link(url.to_owned()));
    }

    fn close(&mut self) {
        self.is_closed = true;
    }
}

/// Does what a view asked for.
pub fn run(app: &mut App, ctx: &Context, done: Done) {
    for does in done.does {
        match does {
            Does::Open(clip) => {
                if let Some(clip) = library_id(clip) {
                    app.stage.open(ctx, &app.library, clip);
                }
            }
            Does::ShowOnWall(addon, shows) => {
                app.library.show_of(&addon, &shows);
                actions::navigate(app, ctx, Move::Open(Page::Library));
            }
            Does::Link(address) => actions::open_link(&mut app.toasts, ctx, &address),
        }
        ctx.request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clips_fill_the_width_and_stay_large_enough_to_see() {
        for width in [120.0, 452.0, 1172.0, 3000.0] {
            let (columns, size) = grid(width);
            let used = count(columns) * size.x + count(columns - 1) * GAP;
            assert!(used <= width && width - used <= count(columns), "{width}: {used}");
            assert!(columns == 1 || size.x + 1.0 >= LEAST, "{width}: {size}");
        }
        assert_eq!(rows(5, 4, false), 2);
        assert_eq!(rows(5, 4, true), 1);
        assert_eq!(rows(0, 4, true), 0);
    }
}
