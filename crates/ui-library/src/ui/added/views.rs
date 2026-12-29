//! Add-ons' views on this page, drawn by the [`Painter`]: the heads over the wall and a group's own
//! heading. A node that shows clips on the wall is answered here, in the same frame's end.
//!
//! The heads stand in the wall's content, so they scroll away with it: the picked game's
//! (`Place::WallHead`), or the one of what an add-on shows there (`Place::ShownHead`). Their height
//! is measured as they are drawn and holds for the next frame; until an add-on answered they take
//! no room.

use std::rc::Rc;

use backspin_contract::clip::ClipId;
use backspin_contract::link::About;
use backspin_contract::place::{Content, Place};
use backspin_contract::view::{Node, Shows};
use egui::{Context, Id, Rect, Ui, UiBuilder, pos2, vec2};
use ui_theme::theme::tokens;
use ui_view::{Added, NoPictures, Painter, Parts, Pictures, Places};

use super::scope;
use crate::ui::{Action, Page, View};

/// Between two heads, and between the last one and the wall.
const GAP: f32 = tokens::SPACE_M;

/// What a view on this page asked of it.
#[derive(Default)]
pub(in crate::ui) struct Wall {
    shows: Option<Shows>,
    /// What the wall shows now, and of which add-on.
    scope: Option<(String, String)>,
    link: Option<String>,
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
        self.scope.as_ref().filter(|(own, _)| own == addon).map(|(_, key)| key.clone())
    }

    fn open_url(&mut self, url: &str) {
        self.link = Some(url.to_owned());
    }

    // Nothing here can be closed.
    fn close(&mut self) {}
}

/// Draws `node` of `added` into `rect`, as high as it is; its height.
pub(in crate::ui) fn draw(
    ui: &mut Ui,
    rect: Rect,
    (page, view): (&mut Page<'_>, &mut View<'_>),
    (added, about): (&Added, &About),
    node: &Node,
) -> f32 {
    let Some(places) = page.places else { return 0.0 };
    let scope = scope::shown(page).map(|(addon, key)| (addon.to_owned(), key.to_owned()));
    let mut wall = Wall { scope, ..Wall::default() };
    let mut nothing = NoPictures;
    let pictures: &mut dyn Pictures = match view.pictures.as_deref_mut() {
        Some(pictures) => pictures,
        None => &mut nothing,
    };
    let height = ui_widgets::within(ui, rect, |ui| {
        let mut painter = Painter { places, pictures, parts: &mut wall };
        painter.node(ui, added, about, node);
        ui.min_rect().height()
    });
    if let Some(link) = wall.link {
        view.actions.push(Action::OpenLink(link));
    }
    if let Some(shows) = wall.shows {
        scope::show_on_wall(page, &added.addon, &shows);
        ui.ctx().request_repaint();
    }
    height
}

/// The heads that stand over the wall now, with what they show.
fn heads(page: &Page<'_>, places: &Places) -> Vec<(Rc<Added>, About, Rc<Content>)> {
    let (place, about, of) = match (&page.state.added.scope, &page.filter.game) {
        (Some(scope), _) if !scope.shows.key.is_empty() => {
            let about = About::Shown(scope.shows.key.clone());
            (Place::ShownHead, about, Some(scope.addon.as_str()))
        }
        (None, Some(game)) => (Place::WallHead, About::Game(game.as_str().to_owned()), None),
        _ => return Vec::new(),
    };
    let game = page.filter.game.as_ref().map(bsp_model::game::GameId::as_str);
    let own = places.at(&place, game).into_iter();
    let own = own.filter(|added| of.is_none_or(|addon| addon == added.addon));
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

/// Draws the own heading `node` of a group into `rect` under `id`; its height. All headings of a
/// wall come from one contribution, asked about the game: the id tells their widgets apart.
pub(in crate::ui) fn alone(
    ui: &mut Ui,
    (id, rect): (Id, Rect),
    parts: (&mut Page<'_>, &mut View<'_>),
    of: (&Added, &About),
    node: &Node,
) -> f32 {
    let room = Rect::from_min_size(rect.min, vec2(rect.width(), f32::INFINITY));
    let mut own = ui.new_child(UiBuilder::new().scope_id(id).max_rect(room));
    draw(&mut own, room, parts, of, node)
}
