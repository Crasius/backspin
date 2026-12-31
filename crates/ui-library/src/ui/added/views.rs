//! Add-ons' views on this page, drawn by the [`Painter`]: the heads over the wall and a group's own
//! heading. What a view on this page asks of the wall, such as a node that shows clips on it, is
//! done here ([`Wall`], [`super::scope`]); what the user does with a clip in one is answered once the
//! page is drawn (`crate::ui::card::rows`).
//!
//! The picked game's heads (`Place::WallHead`) stand in the wall's content, so they scroll away with
//! it. Their height is measured as they are drawn and holds for the next frame; until an add-on
//! answered they take no room. The one of what an add-on shows there is [`super::scope`]'s.

use std::rc::Rc;
use std::sync::Arc;

use backspin_contract::clip::ClipId;
use backspin_contract::link::About;
use backspin_contract::place::{Content, Place};
use backspin_contract::view::{Node, Shows};
use bsp_i18n::t;
use bsp_model::ids;
use egui::{Id, Rect, Response, Ui, UiBuilder, pos2};
use ui_theme::theme::tokens;
use ui_view::{self as view, Added, Everything, Order, Painter, Parts};

use super::scope;
use crate::logic::filter::Own;
use crate::logic::{Model, words};
use crate::ui::card::answer::{self, Picked};
use crate::ui::card::rows::Drawn;
use crate::ui::{Page, View, areas};

/// Between two heads, and between the last one and the wall.
const GAP: f32 = tokens::SPACE_M;

/// What the views on this page know of the wall, and what they asked of it.
pub(in crate::ui) struct Wall<'p> {
    model: &'p Model,
    picked: Rc<Picked>,
    /// The clips in the view, and how they stand.
    rows: Vec<Drawn>,
    lines: Vec<(Id, Order)>,
    /// The clips it is to show, and whose view says so.
    shows: Option<(String, Shows)>,
    /// The line that is lit, and of which add-on.
    own: Option<Own>,
    /// How many clips the wall shows.
    count: usize,
    /// The app's own line over the first lines of the rail.
    everything: Option<Everything>,
    shows_everything: bool,
}

impl<'p> Wall<'p> {
    pub fn of(page: &mut Page<'p>) -> Self {
        Self {
            model: page.model,
            picked: answer::picked(page),
            rows: Vec::new(),
            lines: Vec::new(),
            shows: None,
            own: page.state.added.lists.lit(page.filter).cloned(),
            count: page.derived.order().len(),
            everything: None,
            shows_everything: false,
        }
    }

    /// Does what they asked for, if anything.
    pub fn settle(self, page: &mut Page<'_>) -> bool {
        page.rows.extend(self.rows);
        page.lines.extend(self.lines);
        let is_asked = self.shows.is_some() || self.shows_everything;
        if let Some((addon, shows)) = self.shows {
            scope::show_on_wall(page, &addon, &shows);
        } else if self.shows_everything {
            scope::show_everything(page);
        }
        is_asked
    }
}

impl Parts for Wall<'_> {
    fn title_of(&self, clip: ClipId) -> Option<String> {
        self.model.entry(own_id(clip)).map(|entry| words::title(&entry.sidecar))
    }

    fn touched(&mut self, clip: ClipId, response: &Response, own: view::Own) {
        self.rows.push(Drawn { clip: own_id(clip), response: response.clone(), own });
    }

    fn stand(&mut self, view: Id, order: Order) {
        self.lines.push((view, order));
    }

    fn is_picked(&self, clip: ClipId) -> bool {
        self.picked.has(own_id(clip))
    }

    fn show_on_wall(&mut self, addon: &str, shows: &Shows) {
        self.shows = Some((addon.to_owned(), shows.clone()));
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

/// A clip of a view as the library knows it.
fn own_id(clip: ClipId) -> ids::ClipId {
    ids::ClipId::from_u128(clip.0)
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
            is_shown: parts.0.state.added.lists.lit(parts.0.filter).is_none(),
            takes_focus,
        }
    });
    let (added, about) = of;
    let height = paint(parts, everything, |painter| {
        ui_widgets::within(ui, rect, |ui| {
            painter.node(ui, added, about, node);
            ui.min_rect().height()
        })
    });
    height.unwrap_or_default()
}

/// The keys of a view in the rail, `width` wide, that work on the whole page ([`Painter::keys`]).
pub(in crate::ui) fn keys(
    ui: &Ui,
    parts: (&mut Page<'_>, &mut View<'_>),
    (added, about): (&Added, &About),
    width: f32,
) {
    paint(parts, None, |painter| painter.keys(ui, added, about, width));
}

/// Runs `work` with the painter of this page, and does what the view asked of the wall. `None` while
/// the app has no add-ons.
fn paint<R>(
    (page, view): (&mut Page<'_>, &mut View<'_>),
    everything: Option<Everything>,
    work: impl FnOnce(&mut Painter<'_>) -> R,
) -> Option<R> {
    let mut wall = Wall { everything, ..Wall::of(page) };
    let mut painter = view.painter.as_mut()?.borrowed();
    painter.parts = &mut wall;
    let done = work(&mut painter);
    // The page reads it again once this is drawn.
    let _is_asked = wall.settle(page);
    Some(done)
}

/// The heads that stand over the wall now, with what they show.
pub(in crate::ui) fn heads(page: &Page<'_>) -> Vec<(Rc<Added>, About, Arc<Content>)> {
    let (None, Some(game)) = (&page.filter.own, &page.filter.game) else { return Vec::new() };
    let Some(places) = page.places else { return Vec::new() };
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
    if view.has_moved(areas::CLIPS) {
        return 0.0;
    }
    let mut top = rect.top() + tokens::SPACE_S;
    for (added, about, content) in heads(page) {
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
