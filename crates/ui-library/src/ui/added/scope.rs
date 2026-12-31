//! Clips an add-on puts on the wall in place of all (`Look::shows`): a collection, a saved search.
//! Which one is a field of the library's filter ([`Filter::own`]), so a line of the rail, the
//! filter's list of the same lines and whatever else narrows the wall go together, and the app
//! keeps it across starts.
//!
//! - **The rail is read, not drawn, for it** ([`take`]): the wall follows what an add-on says of its
//!   lines also while the rail is closed. A line that is gone (the collection was deleted) leads
//!   back to all clips.
//! - **The add-on is asked for the clips of one line** ([`About::Shown`]), the one the user came to
//!   last, for as long as the wall shows it; a newer answer takes the older one's place. Until the
//!   first is there, a frame or two later, the line is lit and everything else stands as it was:
//!   the clips, the head and the filter change together.
//! - **Clips that come along** with a click elsewhere, or with what an add-on opens, stand there in
//!   the same frame. Those with a key follow their line once the rail has it.
//! - **At the start** the wall shows what the kept line showed last, and waits with its skeleton
//!   when that was not kept.
//! - **The head** over the wall is the add-on's (`Place::ShownHead`): it stands still over the
//!   chips and the tiles. An add-on without one gets a plain head with the title, the count and the
//!   way back to all clips.
//! - **The lists' words** are the add-on's too: what a line of it is called in the filter
//!   (`Kind::Shelf`).

use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;

use backspin_contract::clip::ClipId as Id;
use backspin_contract::link::About;
use backspin_contract::place::{Content, Place};
use backspin_contract::view::{EmptyWall, Kind, Node, Shows};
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
use crate::logic::filter::{Field, Filter, Own, Pick};
use crate::logic::words;
use crate::ui::{PAGE_PADDING, Page, View, areas};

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
    stands: Stands,
    /// The line the user came to whose clips are not there yet.
    coming: Option<Own>,
    /// A line went away with an answer: whoever had the keyboard on it gives it to All clips.
    pub has_lost_line: bool,
    head: f32,
}

impl Default for Lists {
    fn default() -> Self {
        let (read, stands) = (Vec::new(), Stands::Nothing);
        Self { read, stands, coming: None, has_lost_line: false, head: HEAD }
    }
}

/// One contribution to the rail with what it showed last.
#[derive(Clone)]
pub(crate) struct Section {
    pub added: Rc<Added>,
    pub content: Option<Arc<Content>>,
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
            (Some(own), Some(other)) => Arc::ptr_eq(own, other),
            (own, other) => own.is_none() && other.is_none(),
        };
        content && Rc::ptr_eq(&self.added, &other.added)
    }
}

/// What stands on the wall.
enum Stands {
    /// Nothing was taken since the start.
    Nothing,
    Everything,
    /// The clips of [`Filter::own`].
    ///
    /// [`Filter::own`]: crate::logic::filter::Filter::own
    Own(Shown),
}

struct Shown {
    own: Own,
    title: String,
    empty: Option<Box<EmptyWall>>,
    /// The rail has the line: without it the wall goes back to all clips.
    is_in_rail: bool,
    /// What its clips are from; none when they came along.
    answer: Option<Arc<Content>>,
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
        matches!(self.stands, Stands::Nothing)
    }

    /// The line that is lit: the one the user came to last.
    pub fn lit<'a>(&'a self, filter: &'a Filter) -> Option<&'a Own> {
        self.coming.as_ref().or(filter.own.as_ref())
    }

    fn shown(&self) -> Option<&Shown> {
        match &self.stands {
            Stands::Own(shown) => Some(shown),
            Stands::Nothing | Stands::Everything => None,
        }
    }

    /// The words of the first list for its lines, for closing the rail and for opening it.
    pub fn words(&self) -> Option<(&str, &str)> {
        self.read.iter().find_map(|section| match &section.node()?.kind {
            Kind::Shelf { show, hide, .. } => Some((show.as_str(), hide.as_str())),
            _ => None,
        })
    }

    /// The line `own` names, and whose it is.
    fn find(&self, own: &Own) -> Option<(&Rc<Added>, &Shows)> {
        let of = |section: &&Section| own.addon.is_empty() || section.added.addon == own.addon;
        self.read.iter().filter(of).find_map(|section| {
            let shows = section.node()?.lines().find(|shows| shows.key == own.key)?;
            Some((&section.added, shows))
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
                count: trailing.parse().unwrap_or_default(),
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
        let inside = self.children.iter().chain(&self.tools);
        Box::new(own.into_iter().chain(inside.flat_map(Self::lines)))
    }

    /// Whether the name of a line in it is asked for.
    fn is_naming(&self) -> bool {
        self.look.is_renaming || self.children.iter().any(Self::is_naming)
    }
}

/// Reads the rail and brings what the wall shows up to it and to the filter (module doc).
pub(in crate::ui) fn take(page: &mut Page<'_>) {
    let Some(places) = page.places else {
        let lists = &mut page.state.added.lists;
        if lists.is_waiting() {
            lists.stands = Stands::Everything;
        }
        return;
    };
    let is_new = read(page, places);
    let (lists, filter) = (&mut page.state.added.lists, &mut *page.filter);
    let before = lists.shown().map(|shown| &shown.own);
    // Kept from the last start, picked in the filter, or left.
    if lists.is_waiting() || before != filter.own.as_ref() {
        let before = before.cloned();
        lists.coming.clone_from(&filter.own);
        if filter.own.is_none() {
            lists.stands = Stands::Everything;
            page.derived.show_only(None);
        } else if !lists.is_waiting() {
            filter.own = before;
        }
    }
    let Some(own) = lists.lit(filter) else { return };
    let Some((added, shows)) = lists.find(own) else {
        let is_elsewhere = |shown: &Shown| lists.coming.is_none() && !shown.is_in_rail;
        // It came from elsewhere, is so new that the rail does not have it yet, or its add-on has
        // not said what there is.
        if lists.shown().is_some_and(is_elsewhere)
            || !places.is_known()
            || !lists.have_answered(own)
        {
            return;
        }
        if lists.coming.take().is_none() || lists.is_waiting() {
            filter.own = None;
            lists.stands = Stands::Everything;
            page.derived.show_only(None);
        }
        return;
    };
    let own = Own::new(&added.addon, &shows.key);
    let answer = places.show(added, About::Shown(own.key.clone()));
    if lists.coming.is_some()
        && let Some((head, about)) = head_of(places, &own)
    {
        // So that it is there with the clips.
        let _comes_with_a_later_frame = places.show(&head, about);
    }
    let Some(Content::Clips { clips, .. }) = answer.as_deref() else { return };
    let from = lists.shown().filter(|shown| shown.own == own).and_then(|own| own.answer.as_ref());
    let is_same =
        from.is_some_and(|from| answer.as_ref().is_some_and(|now| Arc::ptr_eq(from, now)));
    if !is_same {
        page.derived.show_only(Some(ids(clips)));
    }
    if !is_same || is_new {
        let (title, empty) = (shows.title.clone(), shows.empty.clone());
        filter.own = Some(own.clone());
        lists.stands = Stands::Own(Shown { own, title, empty, is_in_rail: true, answer });
    }
    lists.coming = None;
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

fn ids(clips: &[Id]) -> HashSet<ClipId> {
    clips.iter().map(|clip| ClipId::from_u128(clip.0)).collect()
}

/// The clips `addon` names in `shows` alone stand on the wall from this frame on, those of a line
/// of the rail once its add-on has said them. What else narrows it stays, unless the clips stand
/// for that; clips without a name of their own are what they are, so nothing narrows them at first.
pub(in crate::ui) fn show_on_wall(page: &mut Page<'_>, addon: &str, shows: &Shows) {
    page.state.selection.clear();
    if shows.key.is_empty() {
        page.filter.search.clear();
    }
    if shows.key.is_empty() || shows.clears_filter {
        let own = page.filter.own.take();
        page.filter.clear();
        page.filter.own = own;
    }
    let own = Own::new(addon, &shows.key);
    let lists = &mut page.state.added.lists;
    let is_in_rail = lists.find(&own).is_some();
    if is_in_rail && shows.clips.is_empty() {
        // Of a wall that shows nothing yet the filter says what it waits for.
        let wanted = if lists.is_waiting() { &mut page.filter.own } else { &mut lists.coming };
        *wanted = Some(own);
        return;
    }
    page.filter.own = Some(own.clone());
    page.derived.show_only(Some(ids(&shows.clips)));
    let (title, empty) = (shows.title.clone(), shows.empty.clone());
    lists.stands = Stands::Own(Shown { own, title, empty, is_in_rail, answer: None });
    lists.coming = None;
}

/// Every clip there is, as far as nothing else narrows the wall.
pub(in crate::ui) fn show_everything(page: &mut Page<'_>) {
    page.state.selection.clear();
    page.filter.own = None;
    page.state.added.lists.coming = None;
}

/// Who fills the head over the clips of `own`, with what it is asked about.
fn head_of(places: &Places, own: &Own) -> Option<(Rc<Added>, About)> {
    let mut heads = places.at(&Place::ShownHead, None).into_iter();
    let head = heads.find(|head| head.addon == own.addon && !own.key.is_empty())?;
    Some((head, About::Shown(own.key.clone())))
}

/// The add-on's head over the clips the wall shows of it, while it does.
pub(in crate::ui) fn shown_head(page: &Page<'_>) -> Option<(Rc<Added>, About)> {
    let is_known = !page.state.added.lists.is_waiting();
    let own = page.filter.own.as_ref().filter(|_| is_known)?;
    head_of(page.places?, own)
}

/// The head over the wall while it shows the clips of an add-on; the part of `wall` below it.
pub(in crate::ui) fn head(
    ui: &mut Ui,
    wall: Rect,
    page: &mut Page<'_>,
    view: &mut View<'_>,
) -> Rect {
    let is_shown = page.filter.own.is_some() && !page.state.added.lists.is_waiting();
    if !is_shown || view.has_moved(areas::LIBRARY) {
        return wall;
    }
    let own = shown_head(page);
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
    let Some(shown) = page.state.added.lists.shown() else { return };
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
    let name = &shown.title;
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
    let shown = page.state.added.lists.shown().filter(|_| is_alone);
    let Some(words) = shown.and_then(|shown| shown.empty.as_deref()) else { return false };
    let icon = words.icon.as_ref().and_then(|icon| Icon::named(&icon.0));
    let icon = icon.unwrap_or(icons::FILM_STRIP);
    let said = (words.title.as_str(), words.text.as_str());
    if states::empty(ui, icon, said, Ways::one(&words.way)).is_some() {
        page.filter.drop_field(Field::Own);
    }
    true
}
