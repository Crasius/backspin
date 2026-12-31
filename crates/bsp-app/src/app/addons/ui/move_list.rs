//! The window with every clip a move has something to say of (`super::super::moving::list`): which clips
//! stayed where they were and why, of which a file is still there, and which lie twice where they went.
//!
//! Each list has its heading, the words of the card's line. Under it stands each reason once, as long as it
//! is, and under that its clips: a small picture, the title, and when it was recorded. The list scrolls, has
//! no end but the last clip, and draws only what is in sight, so thousands of clips cost no more than ten.
//! Where each line stands is worked out once for the clips and the width ([`Laid`]).

use backspin_contract::clip::ClipId;
use bsp_i18n::t;
use bsp_model::time::WallTime;
use egui::accesskit::Role;
use egui::{Align, Context, Id, Rect, ScrollArea, Sense, Ui, WidgetInfo, pos2, vec2};
use ui_library::Library;
use ui_library::logic::words::{Day, recorded, title};
use ui_theme::text;
use ui_theme::theme::{self, tokens, tokens::TypeRole};
use ui_widgets::controls::buttons::Button;
use ui_widgets::layout::dialog;

use super::super::moving::list::Lists;
use super::move_pictures::Sources;
use crate::app::host::library_id;

/// The window's width (our own), that of the window that starts a move.
const WIDTH: f32 = 600.0;
/// A clip's picture (our own), and the room of its row.
const PICTURE: egui::Vec2 = vec2(64.0, 36.0);
const ROW: f32 = PICTURE.y + tokens::SPACE_S;
/// What of the window's height stands around the list: the dialog's padding, its title and its foot.
const AROUND: f32 = 150.0;

/// A line of the list.
enum Item {
    Heading(String),
    Why(String),
    Clip(ClipId),
}

/// The lines, and where each begins (module doc).
pub struct Laid {
    /// What it was worked out for: the lists as they were, their headings and the width.
    of: (u64, Headings, f32),
    items: Vec<Item>,
    /// The top of each line, and the end of the last one.
    tops: Vec<f32>,
}

/// What the headings of the three lists say.
pub type Headings = [String; 3];

impl Laid {
    fn new(ui: &Ui, lists: &Lists, of: (u64, Headings, f32)) -> Self {
        let (headings, width) = (of.1.clone(), of.2);
        let mut own = Self { of, items: Vec::new(), tops: vec![0.0] };
        for ((_, groups), heading) in lists.groups().zip(&headings) {
            if groups.is_empty() {
                continue;
            }
            let gap = if own.items.is_empty() { 0.0 } else { tokens::SPACE_L };
            let words = wrapped(ui, heading, TypeRole::Label, width);
            own.puts(Item::Heading(heading.clone()), gap + words.size().y);
            for (at, group) in groups.iter().enumerate() {
                if !group.why.is_empty() {
                    let words = wrapped(ui, &group.why, TypeRole::Body, width);
                    let gap = if at == 0 { tokens::SPACE_S } else { tokens::SPACE_L };
                    own.puts(Item::Why(group.why.clone()), gap + words.size().y);
                }
                for clip in &group.clips {
                    own.puts(Item::Clip(*clip), ROW);
                }
            }
        }
        own
    }

    fn puts(&mut self, item: Item, high: f32) {
        self.items.push(item);
        self.tops.push(self.height() + high);
    }

    fn height(&self) -> f32 {
        self.tops.last().copied().unwrap_or_default()
    }

    /// The lines between `top` and `bottom`: the place of each in the list, its own top and its end.
    fn between(&self, top: f32, bottom: f32) -> impl Iterator<Item = (usize, f32, f32)> {
        let first = self.tops.partition_point(|own| *own <= top).saturating_sub(1);
        let ends = self.tops.iter().skip(1);
        let all = self.tops.iter().zip(ends).enumerate().skip(first);
        all.map(|(at, (top, end))| (at, *top, *end)).take_while(move |own| own.1 < bottom)
    }
}

fn wrapped(ui: &Ui, words: &str, role: TypeRole, width: f32) -> std::sync::Arc<egui::Galley> {
    let palette = theme::palette(ui.ctx());
    let ink = if role == TypeRole::Label { palette.text_primary } else { palette.text_secondary };
    text::wrapped(ui, words, (role.font(), ink), (width.max(1.0), usize::MAX, Align::LEFT))
}

/// Draws the window; whether it closes. `now` is the wall's time and its offset from UTC in minutes.
pub fn show(
    ctx: &Context,
    (lists, laid): (&Lists, &mut Option<Laid>),
    headings: &Headings,
    sources: &mut Sources<'_>,
    now: (WallTime, i32),
) -> bool {
    let height = (ctx.content_rect().height() - AROUND).max(tokens::ROW_CONTROL);
    let modal = dialog::show(ctx, Id::unique("clips of the move"), WIDTH, |ui| {
        dialog::title(ui, t!("moves.list"));
        dialog::gap(ui);
        let area = ScrollArea::vertical().id_salt("clips of the move list").max_height(height);
        area.auto_shrink([false, true]).show_viewport(ui, |ui, seen| {
            let width = ui.available_width();
            let of = (lists.turns(), headings.clone(), width);
            if laid.as_ref().is_none_or(|own| own.of != of) {
                *laid = Some(Laid::new(ui, lists, of));
            }
            let Some(laid) = laid else { return };
            let (rect, _) = ui.allocate_exact_size(vec2(width, laid.height()), Sense::hover());
            for (at, top, bottom) in laid.between(seen.top(), seen.bottom()) {
                let from = pos2(rect.left(), rect.top() + top);
                let place = Rect::from_min_max(from, pos2(rect.right(), rect.top() + bottom));
                draw(ui, (at, &laid.items[at]), place, (sources, now));
            }
        });
        dialog::foot(ui, |ui| Button::secondary(t!("close")).show(ui).clicked())
    });
    modal.should_close() || modal.inner
}

/// Draws the line at the place `at` of the list; a clip can stand in it twice.
fn draw(
    ui: &Ui,
    (at, item): (usize, &Item),
    rect: Rect,
    (sources, now): (&mut Sources<'_>, (WallTime, i32)),
) {
    let id = ui.scope_id().with(at);
    let (words, role) = match item {
        Item::Heading(words) => (words, TypeRole::Label),
        Item::Why(words) => (words, TypeRole::Body),
        Item::Clip(clip) => return draw_clip(ui, (id, *clip), rect, (sources, now)),
    };
    let galley = wrapped(ui, words, role, rect.width());
    let place = rect.with_min_y(rect.bottom() - galley.size().y);
    let kind = if role == TypeRole::Label { Role::Heading } else { Role::Label };
    let response = ui.interact(place, id, Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(kind, true, words));
    let ink = theme::palette(ui.ctx()).text_primary;
    ui.painter().galley(place.min, galley, ink);
}

fn draw_clip(
    ui: &Ui,
    (id, clip): (Id, ClipId),
    rect: Rect,
    (sources, (now, offset)): (&mut Sources<'_>, (WallTime, i32)),
) {
    let palette = theme::palette(ui.ctx());
    let picture = Rect::from_min_size(pos2(rect.left(), rect.bottom() - PICTURE.y), PICTURE);
    ui.painter().rect_filled(picture, tokens::RADIUS_TILE, palette.field);
    sources.paints(ui, clip, picture, 1.0);
    let (name, when) = said(sources.library, clip, (now, offset));
    let middle = picture.center().y;
    let when = text::line(ui, &when, TypeRole::Small.font(), palette.text_secondary, f32::INFINITY);
    let left = picture.right() + tokens::SPACE_M;
    let end = rect.right() - tokens::SPACE_M;
    let room = (end - when.size().x - tokens::SPACE_M - left).max(0.0);
    let title = text::line(ui, &name, TypeRole::Body.font(), palette.text_primary, room);
    let response = ui.interact(rect, id, Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, &name));
    let is_cut = title.elided;
    let at = |galley: &egui::Galley, left| pos2(left, middle - galley.size().y / 2.0);
    let (first, last) = (at(&title, left), at(&when, end - when.size().x));
    ui.painter().galley(first, title, palette.text_primary);
    ui.painter().galley(last, when, palette.text_secondary);
    if is_cut {
        response.on_hover_text(name);
    }
}

/// What a clip is called and when it was recorded.
fn said(library: &Library, clip: ClipId, (now, offset): (WallTime, i32)) -> (String, String) {
    let entry = library_id(clip).and_then(|clip| library.entry(clip));
    let Some(entry) = entry else { return (t!("a_clip").to_owned(), String::new()) };
    let when = recorded(entry.sidecar.created, offset, Day::of(now, offset));
    (title(&entry.sidecar), when)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What is in sight is found among all, also at both ends and between two lines.
    #[test]
    fn the_lines_in_sight_are_the_ones_that_are_drawn() {
        let of = (0, Headings::default(), 0.0);
        let mut laid = Laid { of, items: Vec::new(), tops: vec![0.0] };
        laid.puts(Item::Heading("three stayed".to_owned()), 20.0);
        for clip in 0..3 {
            laid.puts(Item::Clip(ClipId(clip)), 40.0);
        }
        let tops = |top, bottom| laid.between(top, bottom).map(|own| own.1).collect::<Vec<_>>();
        assert_eq!(tops(0.0, 60.0), [0.0, 20.0]);
        assert_eq!(tops(60.0, 61.0), [60.0]);
        assert_eq!(tops(99.0, 500.0), [60.0, 100.0]);
        assert!((laid.height() - 140.0).abs() < 1e-3);
    }
}
