//! Clips an add-on put on the wall under a title of its own (`Look::shows`): a tag, a collection, a
//! saved search. A click shows them in the same frame, from the clips the add-on sent along; the
//! add-on is not asked. The filter and the search start empty over them and narrow them as they
//! narrow all clips. The head says the title and the count and leads back to all clips; Escape
//! does too, once no clip is selected.
//!
//! While the add-on's view stands in the rail, its newer list takes the older one's place, by the key
//! the add-on gave it: a clip added to a collection stands on its wall at once. A node that is gone
//! (the collection was deleted) leads back to all clips.

use std::collections::HashSet;

use backspin_contract::view::{Node, Shows};
use bsp_i18n::t;
use bsp_model::ids::ClipId;
use egui::accesskit::Role;
use egui::{Rect, Sense, Ui, WidgetInfo, pos2, vec2};
use ui_theme::text;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, icons};
use ui_widgets::controls::buttons::Button;

use crate::logic::words;
use crate::ui::{PAGE_PADDING, Page};

/// The head's height over the wall.
pub(in crate::ui) const HEAD_HEIGHT: f32 = 56.0;
const GAP: f32 = tokens::SPACE_M;

/// What an add-on put on the wall.
#[derive(Clone, Debug)]
pub(crate) struct Scope {
    pub addon: String,
    pub shows: Shows,
    /// A view that stands here had the node: without it the wall goes back to all clips.
    is_from_here: bool,
}

impl Scope {
    /// Whether `shows` is the same thing with maybe other clips: by its key, else by its title.
    fn is_same(&self, shows: &Shows) -> bool {
        let own = &self.shows;
        own.key == shows.key && (!own.key.is_empty() || own.title == shows.title)
    }
}

/// The clips `addon` names in `shows` alone stand on the wall from this frame on.
pub(in crate::ui) fn show_on_wall(page: &mut Page<'_>, addon: &str, shows: &Shows) {
    page.state.selection.clear();
    page.filter.clear();
    page.filter.search.clear();
    page.state.grid.start_at_top();
    page.derived.show_only(Some(clips_of(shows)));
    let (addon, shows) = (addon.to_owned(), shows.clone());
    page.state.added.scope = Some(Scope { addon, shows, is_from_here: false });
}

/// The add-on whose clips stand on the wall in place of all, and its key for them.
pub(in crate::ui) fn shown<'p>(page: &'p Page<'_>) -> Option<(&'p str, &'p str)> {
    page.state.added.shown()
}

/// Every clip there is: no clips of an add-on, no filter and no search.
pub(in crate::ui) fn show_all(page: &mut Page<'_>) {
    page.filter.clear();
    page.filter.search.clear();
    leave(page);
}

/// Back from the clips of an add-on; the filter stays.
fn leave(page: &mut Page<'_>) {
    page.state.added.scope = None;
    page.state.grid.start_at_top();
    page.derived.show_only(None);
}

fn clips_of(shows: &Shows) -> HashSet<ClipId> {
    shows.clips.iter().map(|clip| ClipId::from_u128(clip.0)).collect()
}

/// Takes the newer list of what the wall shows from `node`, a view of `addon` that stands beside it
/// (module doc).
pub(in crate::ui) fn refresh(page: &mut Page<'_>, addon: &str, node: &Node) {
    let Some(scope) = page.state.added.scope.as_mut().filter(|scope| scope.addon == addon) else {
        return;
    };
    match find(node, scope) {
        Some(now) => {
            scope.is_from_here = true;
            if *now != scope.shows {
                scope.shows = now.clone();
                page.derived.show_only(Some(clips_of(now)));
            }
        }
        None if scope.is_from_here => leave(page),
        None => {}
    }
}

fn find<'n>(node: &'n Node, scope: &Scope) -> Option<&'n Shows> {
    let own = node.look.shows.as_ref().filter(|shows| scope.is_same(shows));
    own.or_else(|| node.children.iter().find_map(|child| find(child, scope)))
}

/// Escape leads back to all clips, once nothing else takes it.
pub(in crate::ui) fn keys(ui: &Ui, page: &mut Page<'_>) {
    let is_free = page.state.added.scope.is_some()
        && page.state.selection.is_empty()
        && page.state.confirming.is_none()
        && !page.state.grid.has_menu
        && !egui::Popup::is_any_open(ui.ctx());
    if is_free
        && ui.is_enabled()
        && !ui_theme::keys::is_typing(ui.ctx())
        && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
    {
        leave(page);
    }
}

/// The head over the wall while it shows only these clips: the title, the count, and the way back.
pub(in crate::ui) fn head(ui: &mut Ui, rect: Rect, page: &mut Page<'_>) {
    let Some(scope) = &page.state.added.scope else { return };
    let palette = theme::palette(ui.ctx());
    let inner = rect.shrink2(vec2(PAGE_PADDING, 0.0));
    let label = t!("wall.all_clips");
    let back = Button::subtle(label).with_icon(icons::X).head();
    let size = vec2(back.width(ui), tokens::HEAD_CONTROL);
    let middle = inner.center().y + tokens::SPACE_2XS;
    let place = Rect::from_center_size(pos2(inner.right() - size.x / 2.0, middle), size);
    let count = words::clips(page.derived.order().len());
    let count =
        text::line(ui, &count, TypeRole::Body.font(), palette.text_secondary, f32::INFINITY);
    let room = place.left() - inner.left() - count.size().x - 2.0 * GAP;
    let title =
        text::line(ui, &scope.shows.title, TypeRole::Title.font(), palette.text_strong, room);
    let baseline = middle - title.size().y / 2.0 + text::baseline(&title);
    let after = inner.left() + title.size().x + GAP;
    let said = format!("{}, {}", scope.shows.title, count.text());
    let words =
        Rect::from_min_max(pos2(inner.left(), rect.top()), pos2(place.left(), rect.bottom()));
    let response = ui.interact(words, egui::Id::unique("library shown clips"), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, &said));
    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_role(Role::Heading);
        node.set_label(said);
    });
    if title.elided {
        response.on_hover_text(&scope.shows.title);
    }
    let at = pos2(inner.left(), middle - title.size().y / 2.0);
    ui.painter().galley(at, title, palette.text_strong);
    let at = pos2(after, baseline - text::baseline(&count));
    ui.painter().galley(at, count, palette.text_secondary);
    let is_left = ui_widgets::within(ui, place, |ui| back.show(ui).clicked());
    if is_left {
        show_all(page);
        page.derive();
    }
}
