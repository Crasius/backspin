//! Clips an add-on puts on the wall in place of all (`Look::shows`): a collection, a saved search.
//! Which one is a field of the library's filter ([`Filter::own`]), so a line of the rail, the
//! filter's list of the same lines and whatever else narrows the wall go together, and the app
//! keeps it across starts. A click shows the clips in the same frame, from the ones the add-on sent
//! along; the add-on is not asked.
//!
//! - **The rail is read, not drawn, for it** ([`take`]): the wall follows what an add-on says of its
//!   lines also while the rail is closed. A newer answer takes the older one's place by the key the
//!   add-on gave the line; a line that is gone (the collection was deleted) leads back to all clips.
//! - **At the start** the wall waits with its skeleton until the add-on has said what the kept line
//!   shows.
//! - **The head** over the wall is the add-on's (`Place::ShownHead`): it stands still over the
//!   chips and the tiles. An add-on without one gets a plain head with the title, the count and the
//!   way back to all clips.
//! - **The lists' words** are the add-on's too: what a line of it is called in the filter
//!   (`Kind::Shelf`).

use std::collections::HashSet;
use std::rc::Rc;

use backspin_contract::link::About;
use backspin_contract::place::{Content, Place};
use backspin_contract::view::{Kind, Node, Shows};
use bsp_i18n::t;
use bsp_model::ids::ClipId;
use egui::accesskit::Role;
use egui::{Rect, Sense, Ui, WidgetInfo, pos2, vec2};
use ui_theme::text;
use ui_theme::theme::icons::Icon;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, icons};
use ui_view::{Added, Places};
use ui_widgets::controls::buttons::Button;
use ui_widgets::feedback::states::{self, Ways};

use super::views;
use crate::logic::choices::{Choice, Options};
use crate::logic::filter::{Field, Own, Pick};
use crate::logic::words;
use crate::ui::{PAGE_PADDING, Page, View};

/// The height of the plain head.
const PLAIN_HEAD: f32 = 56.0;
/// The room over and under an add-on's head, and the height that is kept for one that has not said
/// yet how high it is: a title over one line.
const HEAD_ROOM: f32 = tokens::SPACE_S;
const HEAD: f32 = 96.0;
const GAP: f32 = tokens::SPACE_M;

/// What the page knows of the add-ons' lists beside the wall.
pub(crate) struct Lists {
    /// The sections of the rail as they were read last (module doc).
    pub read: Vec<Section>,
    /// What stands on the wall now: the clips of [`Filter::own`].
    ///
    /// [`Filter::own`]: crate::logic::filter::Filter::own
    shown: Option<Shown>,
    is_waiting: bool,
    /// A line went away with an answer: whoever had the keyboard on it gives it to All clips.
    pub has_lost_line: bool,
    head: f32,
}

impl Default for Lists {
    fn default() -> Self {
        Self { read: Vec::new(), shown: None, is_waiting: false, has_lost_line: false, head: HEAD }
    }
}

/// One contribution to the rail with what it showed last.
#[derive(Clone)]
pub(crate) struct Section {
    pub added: Rc<Added>,
    pub content: Option<Rc<Content>>,
}

impl Section {
    pub fn node(&self) -> Option<&Node> {
        match self.content.as_deref()? {
            Content::View(node) => Some(node),
            _ => None,
        }
    }

    fn is_same(&self, other: &Self) -> bool {
        let content = match (&self.content, &other.content) {
            (Some(own), Some(other)) => Rc::ptr_eq(own, other),
            (own, other) => own.is_none() && other.is_none(),
        };
        content && Rc::ptr_eq(&self.added, &other.added)
    }
}

#[derive(Debug)]
struct Shown {
    own: Own,
    shows: Shows,
    /// The rail has the line: without it the wall goes back to all clips.
    is_in_rail: bool,
}

impl Lists {
    /// Whether a line can be added to the list of `addon`, which its menu is for; one without a
    /// list has none to close.
    pub fn takes_new(&self, addon: &str) -> bool {
        let mut own = self.read.iter().filter(|section| section.added.addon == addon);
        own.all(|section| section.node().is_none_or(|node| !node.look.menu.is_empty()))
    }

    /// Whether the wall waits for an add-on to say what the kept line shows.
    pub fn is_waiting(&self) -> bool {
        self.is_waiting
    }

    /// The words of the first list for its lines, for closing the rail and for opening it.
    pub fn words(&self) -> Option<(&str, &str)> {
        self.read.iter().find_map(|section| match &section.node()?.kind {
            Kind::Shelf { show, hide, .. } => Some((show.as_str(), hide.as_str())),
            _ => None,
        })
    }

    /// The line `own` names, and whose it is.
    fn find(&self, own: &Own) -> Option<(Own, &Shows)> {
        let of = |section: &&Section| own.addon.is_empty() || section.added.addon == own.addon;
        self.read.iter().filter(of).find_map(|section| {
            let shows = section.node()?.lines().find(|shows| shows.key == own.key)?;
            Some((Own::new(&section.added.addon, &own.key), shows))
        })
    }

    /// Whether everybody who could have the line `own` has answered.
    fn have_answered(&self, own: &Own) -> bool {
        let of = |section: &&Section| own.addon.is_empty() || section.added.addon == own.addon;
        self.read.iter().filter(of).all(|section| section.content.is_some())
    }

    /// The filter's list of the lines: every line in its order, by its whole name and with its
    /// count; none while there is no line.
    fn options(&self) -> Option<Options> {
        self.read.iter().find_map(|section| {
            let node = section.node()?;
            let Kind::Shelf { one, all, .. } = &node.kind else { return None };
            let mut values = Vec::new();
            choices(&section.added.addon, node, &mut values);
            let has_any = !values.is_empty();
            has_any.then(|| Options {
                field: Field::Own,
                name: one.clone(),
                any: all.clone(),
                values,
            })
        })
    }
}

fn choices(addon: &str, node: &Node, into: &mut Vec<Choice>) {
    for line in &node.children {
        if let (Some(shows), Kind::Item { trailing, .. }) = (&line.look.shows, &line.kind) {
            into.push(Choice {
                pick: Pick::Own(Own::new(addon, &shows.key)),
                label: shows.title.clone(),
                key: shows.title.to_lowercase(),
                count: trailing.parse().unwrap_or(shows.clips.len()),
                count_text: trailing.clone(),
            });
        }
        choices(addon, line, into);
    }
}

/// The lines of a view that show clips, from the top down.
trait Lines {
    fn lines(&self) -> Box<dyn Iterator<Item = &Shows> + '_>;
    fn is_naming(&self) -> bool;
}

impl Lines for Node {
    fn lines(&self) -> Box<dyn Iterator<Item = &Shows> + '_> {
        let own = self.look.shows.as_ref().filter(|shows| !shows.key.is_empty());
        Box::new(own.into_iter().chain(self.children.iter().flat_map(Self::lines)))
    }

    /// Whether the name of a line in it is asked for.
    fn is_naming(&self) -> bool {
        self.look.is_renaming || self.children.iter().any(Self::is_naming)
    }
}

/// Reads the rail and brings what the wall shows up to it and to the filter (module doc).
pub(in crate::ui) fn take(page: &mut Page<'_>) {
    let Some(places) = page.places else { return };
    let is_new = read(page, places);
    let lists = &mut page.state.added.lists;
    let shown = lists.shown.as_ref().map(|shown| &shown.own);
    if !is_new && !lists.is_waiting && shown == page.filter.own.as_ref() {
        return;
    }
    lists.is_waiting = false;
    let Some(own) = &page.filter.own else {
        lists.shown = None;
        page.derived.show_only(None);
        return;
    };
    if let Some((own, shows)) = lists.find(own) {
        let is_same = lists.shown.as_ref().is_some_and(|old| old.own == own && old.shows == *shows);
        if is_same {
            return;
        }
        page.derived.show_only(Some(clips_of(shows)));
        page.filter.own = Some(own.clone());
        lists.shown = Some(Shown { own, shows: shows.clone(), is_in_rail: true });
    } else if lists.shown.as_ref().is_some_and(|old| old.own == *own && !old.is_in_rail) {
        // It came from elsewhere, or is so new that the rail does not have it yet.
    } else if places.is_known() && lists.have_answered(own) {
        page.filter.own = None;
        lists.shown = None;
        page.derived.show_only(None);
    } else {
        lists.shown = None;
        lists.is_waiting = true;
        page.derived.show_only(None);
    }
}

/// Reads what the add-ons put into the rail; whether something is new.
fn read(page: &mut Page<'_>, places: &Places) -> bool {
    let sections = places.at(&Place::Rail, None).into_iter();
    let now: Vec<Section> = sections
        .map(|added| Section { content: places.show(&added, About::None), added })
        .collect();
    let state = &mut page.state.added;
    let old = &state.lists.read;
    if now.len() == old.len() && now.iter().zip(old).all(|(now, old)| now.is_same(old)) {
        return false;
    }
    let is_naming =
        |sections: &[Section]| sections.iter().filter_map(Section::node).any(Node::is_naming);
    // A name is asked for on its line, so the line has to be there.
    if is_naming(&now) && !is_naming(old) {
        state.is_rail_closed = false;
    }
    let keys = |sections: &[Section]| -> HashSet<String> {
        let nodes = sections.iter().filter_map(Section::node);
        nodes.flat_map(Lines::lines).map(|shows| shows.key.clone()).collect()
    };
    let (before, after) = (keys(old), keys(&now));
    state.lists.has_lost_line |= !before.is_subset(&after);
    state.lists.read = now;
    page.derived.offer(state.lists.options());
    true
}

fn clips_of(shows: &Shows) -> HashSet<ClipId> {
    shows.clips.iter().map(|clip| ClipId::from_u128(clip.0)).collect()
}

/// The clips `addon` names in `shows` alone stand on the wall from this frame on. What else narrows
/// it stays, unless the clips stand for that; clips without a name of their own are what they are,
/// so nothing narrows them at first.
pub(in crate::ui) fn show_on_wall(page: &mut Page<'_>, addon: &str, shows: &Shows) {
    page.state.selection.clear();
    if shows.key.is_empty() {
        page.filter.search.clear();
    }
    if shows.key.is_empty() || shows.clears_filter {
        page.filter.clear();
    }
    let own = Own::new(addon, &shows.key);
    page.filter.own = Some(own.clone());
    page.derived.show_only(Some(clips_of(shows)));
    let lists = &mut page.state.added.lists;
    let is_in_rail = lists.find(&own).is_some();
    lists.shown = Some(Shown { own, shows: shows.clone(), is_in_rail });
    lists.is_waiting = false;
}

/// Every clip there is, as far as nothing else narrows the wall.
pub(in crate::ui) fn show_everything(page: &mut Page<'_>) {
    page.state.selection.clear();
    page.filter.own = None;
}

/// Who fills the head over what the wall shows, with what it is asked about.
fn head_of(page: &Page<'_>) -> Option<(Rc<Added>, About)> {
    let (places, own) = (page.places?, page.filter.own.as_ref()?);
    let mut heads = places.at(&Place::ShownHead, None).into_iter();
    let head = heads.find(|head| head.addon == own.addon && !own.key.is_empty())?;
    Some((head, About::Shown(own.key.clone())))
}

/// The head over the wall while it shows the clips of an add-on; the part of `wall` below it.
pub(in crate::ui) fn head(
    ui: &mut Ui,
    wall: Rect,
    page: &mut Page<'_>,
    view: &mut View<'_>,
) -> Rect {
    if page.filter.own.is_none() || page.state.added.lists.is_waiting {
        return wall;
    }
    let own = head_of(page);
    let content = own.as_ref().and_then(|(added, about)| page.places?.show(added, about.clone()));
    let inner = wall.shrink2(vec2(PAGE_PADDING, HEAD_ROOM));
    if let (Some((added, about)), Some(Content::View(node))) = (&own, content.as_deref()) {
        page.state.added.lists.head =
            views::draw(ui, inner, (page, view), (added, about), node).max(1.0);
    } else {
        let rect = Rect::from_min_size(wall.min, vec2(wall.width(), PLAIN_HEAD));
        plain_head(ui, rect, page);
    }
    let height = match own {
        Some(_) => page.state.added.lists.head + 2.0 * HEAD_ROOM,
        None => PLAIN_HEAD,
    };
    wall.with_min_y((wall.top() + height).min(wall.bottom()))
}

/// The title, the count, and the way back.
fn plain_head(ui: &mut Ui, rect: Rect, page: &mut Page<'_>) {
    let Some(shown) = &page.state.added.lists.shown else { return };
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
    let name = &shown.shows.title;
    let title = text::line(ui, name, TypeRole::Title.font(), palette.text_strong, room);
    let baseline = middle - title.size().y / 2.0 + text::baseline(&title);
    let after = inner.left() + title.size().x + GAP;
    let said = format!("{name}, {}", count.text());
    let words =
        Rect::from_min_max(pos2(inner.left(), rect.top()), pos2(place.left(), rect.bottom()));
    let response = ui.interact(words, egui::Id::unique("library shown clips"), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, &said));
    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_role(Role::Heading);
        node.set_label(said);
    });
    if title.elided {
        response.on_hover_text(name);
    }
    let at = pos2(inner.left(), middle - title.size().y / 2.0);
    ui.painter().galley(at, title, palette.text_strong);
    let at = pos2(after, baseline - text::baseline(&count));
    ui.painter().galley(at, count, palette.text_secondary);
    let is_left = ui_widgets::within(ui, place, |ui| back.show(ui).clicked());
    if is_left {
        show_everything(page);
        page.derive();
    }
}

/// What the wall shows has no clip and nothing narrows it: the add-on's words and the way back to
/// all clips. `true` when it drew.
pub(in crate::ui) fn empty(ui: &mut Ui, page: &mut Page<'_>) -> bool {
    let is_alone = page.filter.fields().eq([Field::Own]) && !page.filter.is_searching();
    let shown = page.state.added.lists.shown.as_ref().filter(|_| is_alone);
    let Some(words) = shown.and_then(|shown| shown.shows.empty.as_deref()) else { return false };
    let icon = words.icon.as_ref().and_then(|icon| Icon::named(&icon.0));
    let icon = icon.unwrap_or(icons::FILM_STRIP);
    let said = (words.title.as_str(), words.text.as_str());
    if states::empty(ui, icon, said, Ways::one(&words.way)).is_some() {
        page.filter.drop_field(Field::Own);
    }
    true
}
