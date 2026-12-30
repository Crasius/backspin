//! Add-ons' views on this page, drawn by the [`Painter`]: the heads over the wall and a group's own
//! heading. A node that shows clips on the wall is answered here, in the same frame's end.
//!
//! The picked game's heads (`Place::WallHead`) stand in the wall's content, so they scroll away with
//! it. Their height is measured as they are drawn and holds for the next frame; until an add-on
//! answered they take no room. The one of what an add-on shows there is [`super::scope`]'s.

use std::rc::Rc;

use backspin_contract::clip::ClipId;
use backspin_contract::link::About;
use backspin_contract::place::{Content, Place};
use backspin_contract::view::{Node, Shows};
use bsp_i18n::t;
use egui::{Context, Id, Rect, Ui, UiBuilder, pos2};
use ui_theme::theme::tokens;
use ui_view::{Added, Everything, NoPictures, Painter, Parts, Pictures, Places};

use super::scope;
use crate::logic::filter::Own;
use crate::logic::words;
use crate::ui::{Page, View};

/// Between two heads, and between the last one and the wall.
const GAP: f32 = tokens::SPACE_M;

/// What a view on this page asked of it.
#[derive(Default)]
pub(in crate::ui) struct Wall {
    shows: Option<Shows>,
    /// What the wall shows now, and of which add-on.
    own: Option<Own>,
    /// How many clips the wall shows.
    count: usize,
    /// The app's own line over the first lines of the rail.
    everything: Option<Everything>,
    shows_everything: bool,
}

impl Parts for Wall {
    // The wall itself stands beside these views; clips in them would show it twice.
    fn clips(&mut self, _: &mut Ui, _: &[ClipId], _: bool) {}

    fn clips_height(&mut self, _: &Context, _: &[ClipId], _: bool, _: f32) -> f32 {
        0.0
    }

    fn player(&mut self, _: &mut Ui, _: ClipId) {}

    fn show_on_wall(&mut self, _: &str, shows: &Shows) {
        self.shows = Some(shows.clone());
    }

    fn on_wall(&self, addon: &str) -> Option<String> {
        self.own.as_ref().filter(|own| own.addon == addon).map(|own| own.key.clone())
    }

    fn everything(&self) -> Option<Everything> {
        self.everything.clone()
    }

    fn show_everything(&mut self) {
        self.shows_everything = true;
    }

    fn shown_count(&self) -> String {
        words::clips(self.count)
    }

    // Nothing here can be closed.
    fn close(&mut self) {}
}

/// Draws `node` of `added` into `rect`, as high as it is; its height.
pub(in crate::ui) fn draw(
    ui: &mut Ui,
    rect: Rect,
    parts: (&mut Page<'_>, &mut View<'_>),
    of: (&Added, &About),
    node: &Node,
) -> f32 {
    draw_lines(ui, rect, parts, of, (node, None))
}

/// [`draw`] for a view in the rail: with `takes_focus` All clips stands over its lines, and takes
/// the keyboard when that says so.
pub(in crate::ui) fn draw_lines(
    ui: &mut Ui,
    rect: Rect,
    parts: (&mut Page<'_>, &mut View<'_>),
    of: (&Added, &About),
    (node, takes_focus): (&Node, Option<bool>),
) -> f32 {
    let everything = takes_focus.map(|takes_focus| {
        let count = parts.0.model.shown().len().to_string();
        Everything {
            label: t!("wall.all_clips").to_owned(),
            name: t!("rail.all_count", count = &count),
            count,
            is_shown: parts.0.filter.own.is_none(),
            takes_focus,
        }
    });
    let (added, about) = of;
    paint(parts, (added, everything), |painter| {
        ui_widgets::within(ui, rect, |ui| {
            painter.node(ui, added, about, node);
            ui.min_rect().height()
        })
    })
}

/// The keys of a view in the rail that work on the whole page ([`Painter::keys`]).
pub(in crate::ui) fn keys(
    ui: &Ui,
    parts: (&mut Page<'_>, &mut View<'_>),
    (added, about): (&Added, &About),
) {
    paint(parts, (added, None), |painter| {
        painter.keys(ui, added, about, super::rail::WIDTH);
        0.0
    });
}

/// Runs `work` with a painter for a view of `added` on this page, and does what the view asked of
/// the wall.
fn paint(
    (page, view): (&mut Page<'_>, &mut View<'_>),
    (added, everything): (&Added, Option<Everything>),
    work: impl FnOnce(&mut Painter<'_>) -> f32,
) -> f32 {
    let Some(places) = page.places else { return 0.0 };
    let (own, count) = (page.filter.own.clone(), page.derived.order().len());
    let mut wall = Wall { own, count, everything, ..Wall::default() };
    let mut nothing = NoPictures;
    let pictures: &mut dyn Pictures = match view.pictures.as_deref_mut() {
        Some(pictures) => pictures,
        None => &mut nothing,
    };
    // What was clicked stands on the wall in this frame, or in the one the click asks for.
    let height = work(&mut Painter::new(places, pictures, &mut wall));
    if let Some(shows) = wall.shows {
        scope::show_on_wall(page, &added.addon, &shows);
    } else if wall.shows_everything {
        scope::show_everything(page);
    }
    height
}

/// The heads that stand over the wall now, with what they show.
fn heads(page: &Page<'_>, places: &Places) -> Vec<(Rc<Added>, About, Rc<Content>)> {
    let (None, Some(game)) = (&page.filter.own, &page.filter.game) else { return Vec::new() };
    let about = About::Game(game.as_str().to_owned());
    let own = places.at(&Place::WallHead, Some(game.as_str())).into_iter();
    // Asked for in every frame, also while they are scrolled away: they keep their height.
    own.filter_map(|added| {
        let content = places.show(&added, about.clone())?;
        matches!(&*content, Content::View(_)).then(|| (added, about.clone(), content))
    })
    .collect()
}

/// Draws the heads into `rect`, the top of the wall's content, as far as `clip` shows it; the
/// height they take, with the room under them.
pub(in crate::ui) fn show_heads(
    ui: &mut Ui,
    rect: Rect,
    page: &mut Page<'_>,
    view: &mut View<'_>,
) -> f32 {
    let Some(places) = page.places else { return 0.0 };
    let mut top = rect.top() + tokens::SPACE_S;
    for (added, about, content) in heads(page, places) {
        let Content::View(node) = &*content else { continue };
        let place = Rect::from_min_max(pos2(rect.left(), top), pos2(rect.right(), f32::INFINITY));
        top += draw(ui, place, (page, view), (&added, &about), node) + GAP;
    }
    let height = top - rect.top();
    if height > tokens::SPACE_S + 0.5 { height } else { 0.0 }
}

/// Draws `node` as [`draw`] does, under `id`: where one contribution, asked about the same, stands
/// in several places (the headings of a game's wall, the tools of a section), their widgets have
/// ids of their own by it.
pub(in crate::ui) fn draw_under(
    ui: &mut Ui,
    (id, rect): (Id, Rect),
    parts: (&mut Page<'_>, &mut View<'_>),
    of: (&Added, &About),
    node: &Node,
) -> f32 {
    draw(&mut ui.new_child(UiBuilder::new().scope_id(id).max_rect(rect)), rect, parts, of, node)
}
