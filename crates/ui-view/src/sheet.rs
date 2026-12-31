//! What an add-on opens over the app, drawn around its view as the app draws it: a dialog, and a stage
//! like the clip viewer.
//!
//! - **What stands around the view** comes with it ([`sheet_parts`]): a line over the title, a foot, the
//!   buttons to the one before and the one after, and what keys do. All of it is one view with one hand.
//! - **A dialog** has its title, its view and its foot below each other. The foot stays where it is: a
//!   view that is higher than the room over it scrolls. Without a foot of its own it has Close.
//! - **A stage** is the frame of the clip viewer ([`ui_widgets::layout::stage`]) around the cards of the
//!   view ([`Kind::Surface`]). The last card has the title, the X and the foot, and everything on it
//!   begins at one edge (`cards`). The arrow to the next one stands between the first two cards where
//!   they are beside each other, and else at the right of them.
//! - **Leaving is the app's**: whoever draws a sheet hears what the user wants ([`Leave`]) and what they
//!   would lose ([`unsaved`]), and asks. An arrow leads on at once where nothing would be lost.
//! - **Esc** first leaves the field the user types in, then the stage.

pub(crate) mod cards;

use backspin_contract::link::About;
use backspin_contract::place::Content;
use backspin_contract::view::{Kind, MenuEntry, Node, SheetParts, SheetWidth};
use bsp_i18n::t;
use bsp_view::{Id, Lane, Size, sheet_parts};
use egui::{DragAndDrop, Key, KeyboardShortcut, Modifiers, Rect, ScrollArea, Ui, pos2, vec2};
use ui_theme::surfaces;
use ui_theme::theme::tokens::{self, viewer};
use ui_widgets::controls::buttons::Button;
use ui_widgets::layout::dialog;
use ui_widgets::layout::stage::{self as frame, Hint, Margins, Way};

use crate::controls::menus;
use crate::painter::{Drawer, Painter, done, lay};
use crate::places::{Added, Places};
use crate::stage::{area, eid, scrolling};
use cards::{Cards, foot_size};

/// A small dialog is as wide as the app's own popovers.
const SMALL: f32 = 320.0;

/// A part of a view with its id.
type Part<'d> = (&'d Node, Id);

/// A sheet that is open, and what the app says of it.
#[derive(Clone, Copy)]
pub struct Open<'a> {
    pub added: &'a Added,
    pub title: &'a str,
    /// The line that says whose it is, for an add-on that did not come with Backspin.
    pub from: Option<&'a str>,
    /// Nothing stands over it: its keys work.
    pub is_on_top: bool,
    /// The user goes there now: they were asked before ([`Leave::Goes`]).
    pub goes: Option<Way>,
}

/// How the user wants to leave what a stage shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Leave {
    Closes,
    /// To the one before or after, while something would be lost ([`Open::goes`]).
    Goes(Way),
}

/// What a sheet says beside its view.
fn said<R>(places: &Places, added: &Added, read: impl FnOnce(&SheetParts) -> R) -> Option<R> {
    let content = places.show(added, About::None)?;
    match &*content {
        Content::View(Node { kind: Kind::Sheet(own), .. }) => Some(read(own)),
        _ => None,
    }
}

/// What the user would lose if `added` closed now.
pub fn unsaved(places: &Places, added: &Added) -> Option<String> {
    said(places, added, |own| own.unsaved.clone()).filter(|words| !words.is_empty())
}

/// How wide the dialog `added` is.
pub fn width(places: &Places, added: &Added) -> f32 {
    match said(places, added, |own| own.width).unwrap_or_default() {
        SheetWidth::Small => SMALL,
        SheetWidth::Normal => dialog::WIDTH,
        SheetWidth::Wide => dialog::WIDE,
    }
}

#[expect(
    clippy::multiple_inherent_impl,
    reason = "a view and what stands around it are two topics"
)]
impl Painter<'_> {
    /// An open dialog in `ui`, at most as high as the window has room for; whether the user closes it.
    pub fn dialog(&mut self, ui: &mut Ui, own: Open<'_>) -> bool {
        let (about, content) = (About::None, self.places.show(own.added, About::None));
        let top = ui.cursor().top();
        if let Some(from) = own.from {
            dialog::signature(ui, from);
        }
        let Some(Content::View(tree)) = content.as_deref() else {
            dialog::title(ui, own.title);
            return dialog::foot(ui, closes);
        };
        let (mut d, id) = self.hand(ui, (own.added, &about, tree));
        d.begin(ui, tree, id, ui.available_width());
        d.hear(ui);
        let [head, view, foot, ..] = sheet_parts(tree, id);
        if let Some(head) = head {
            whole(&mut d, ui, head);
            ui.add_space(tokens::SPACE_XS);
        }
        dialog::title(ui, own.title);
        dialog::gap(ui);
        let size = foot.map(|foot| foot_size(&mut d, ui, foot, ui.available_width()));
        let below = tokens::SPACE_L + size.map_or(tokens::ROW_CONTROL, |size| size.y);
        if let Some(view) = view {
            let room = dialog::tallest(ui.ctx()) - (ui.cursor().top() - top) - below;
            within(&mut d, ui, view, room.max(0.0));
        }
        let is_closed = if let (Some(foot), Some(size)) = (foot, size) {
            dialog::gap(ui);
            let (rect, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), size.y), egui::Sense::hover());
            d.draw(ui, foot.0, foot.1, area(rect.with_min_x(rect.right() - size.x)));
            false
        } else {
            dialog::foot(ui, closes)
        };
        menus::keys(&mut d.stage, ui, keys_of(tree), own.is_on_top);
        d.stage.stands_in(ui.min_rect());
        done(&mut d, ui);
        is_closed
    }

    /// An open stage in `ui`, which is all of the window; how the user wants to leave it.
    pub fn stage(&mut self, ui: &mut Ui, own: Open<'_>) -> Option<Leave> {
        let (about, content) = (About::None, self.places.show(own.added, About::None));
        let Some(Content::View(tree)) = content.as_deref() else {
            return empty_stage(ui, own, |_| {}).then_some(Leave::Closes);
        };
        let window = ui.max_rect();
        let margins = Margins::of(window);
        let ear = Ear::of(ui, own.is_on_top);
        let mut is_closed = frame::scrim(ui, window, ui.scope_id().with("stage scrim"));
        let (mut d, id) = self.hand(ui, (own.added, &about, tree));
        let [head, view, foot, previous, next] = sheet_parts(tree, id);
        let has_two = view.is_some_and(|(view, _)| cards::has_two(view));
        let room = margins.room(window);
        let room = if has_two { room } else { alone(margins, window) };
        let most = if margins.is_wide { f32::INFINITY } else { viewer::COMPACT_PANEL };
        d.lane = Some(Lane { gap: margins.gutter, most });
        d.stage.place = Size::new(room.width(), room.height());
        d.begin(ui, tree, id, room.width());
        d.hear(ui);
        let mut last = None;
        if let Some((view, id)) = view {
            d.each_there(view, id, &mut |_, node, _| {
                let is_card = matches!(node.kind, Kind::Surface);
                last = is_card.then(|| std::ptr::from_ref(node)).or(last);
                !is_card
            });
        }
        let (Some(view), Some(last)) = (view, last) else {
            is_closed |= cards::empty(ui, room, own, |_| {});
            return leaves(ui, ear, is_closed);
        };
        d.stage.cards = Some(Cards::new(last, own, head, foot));
        ui_widgets::within(ui, room, |ui| lay(&mut d, ui, view, room.size()));
        let cards = d.stage.cards.take()?;
        is_closed |= cards.is_closed;
        let places = Around::of(&cards.seen, room, margins);
        let is_kept = !unsaved_of(tree).is_empty();
        let mut leave = None;
        for (way, part) in [(Way::Previous, previous), (Way::Next, next)] {
            let Some((node, id)) = part else { continue };
            let (words, leads) = names(node);
            let rect = margins.arrow(places.arrow(way));
            let is_wanted = frame::arrow(ui, rect, eid(id.with("arrow")), (way, words, leads))
                || (leads && ear.hears(ui, way));
            if own.goes == Some(way) || (is_wanted && !is_kept) {
                d.clicked(ui, node);
            } else if is_wanted {
                leave = Some(Leave::Goes(way));
            }
        }
        menus::keys(&mut d.stage, ui, keys_of(tree), ear.is_listening);
        hints(ui, places.line, keys_of(tree), previous.is_some() || next.is_some());
        d.stage.stands_in(window);
        done(&mut d, ui);
        leaves(ui, ear, is_closed).or(leave)
    }
}

/// A stage that shows no view of its add-on: the app's own card with what `add` draws on it. Whether the
/// user closes it.
pub fn empty_stage(ui: &mut Ui, own: Open<'_>, add: impl FnOnce(&mut Ui)) -> bool {
    let window = ui.max_rect();
    let ear = Ear::of(ui, own.is_on_top);
    let is_beside = frame::scrim(ui, window, ui.scope_id().with("stage scrim"));
    let margins = Margins::of(window);
    let room = alone(margins, window);
    let is_closed = cards::empty(ui, room, own, add);
    hints(ui, Around::of(&[], room, margins).line, &[], false);
    leaves(ui, ear, is_beside || is_closed).is_some()
}

/// The room of cards that have an arrow at each side of them.
fn alone(margins: Margins, window: Rect) -> Rect {
    margins.room(window).with_max_x(window.right() - margins.gutter)
}

fn closes(ui: &mut Ui) -> bool {
    Button::secondary(t!("sheet.close")).show(ui).clicked()
}

fn keys_of(root: &Node) -> &[MenuEntry] {
    if let Kind::Sheet(own) = &root.kind { &own.keys } else { &[] }
}

fn unsaved_of(root: &Node) -> &str {
    if let Kind::Sheet(own) = &root.kind { &own.unsaved } else { "" }
}

/// Draws a part as high as it is.
fn whole<'d>(d: &mut Drawer<'d, '_>, ui: &mut Ui, (node, id): Part<'d>) {
    let width = ui.available_width();
    let height = d.high(ui, node, id, width);
    lay(d, ui, (node, id), vec2(width, height));
}

/// Draws a part at most `room` high: what is higher scrolls, in itself where it can.
fn within<'d>(d: &mut Drawer<'d, '_>, ui: &mut Ui, (node, id): Part<'d>, room: f32) {
    let width = ui.available_width();
    let height = d.high(ui, node, id, width);
    if height <= room + 0.5 || d.gives_way(ui, node) {
        return lay(d, ui, (node, id), vec2(width, height.min(room)));
    }
    let area = ScrollArea::vertical().id_salt(eid(id)).auto_shrink(false).max_height(room);
    let salt = scrolling::known(ui, eid(id));
    scrolling::show_carried(area, ui, (salt, false), |ui| {
        lay(d, ui, (node, id), vec2(width, height));
    });
}

/// What the button of an arrow is called, and whether it leads somewhere: else the words say why not.
fn names(node: &Node) -> (&str, bool) {
    if let Some(because) = &node.look.disabled_because {
        return (because, false);
    }
    let label = if let Kind::Button { label, .. } = &node.kind { label.as_str() } else { "" };
    let said = [node.look.hint.as_str(), label, node.look.name.as_str()];
    (said.into_iter().find(|own| !own.is_empty()).unwrap_or_default(), true)
}

/// Where the arrows and the line of keys stand around the cards.
struct Around {
    left: egui::Pos2,
    right: egui::Pos2,
    line: Rect,
}

impl Around {
    /// Around the cards `seen` in `room`.
    fn of(seen: &[Rect], room: Rect, margins: Margins) -> Self {
        let first = seen.first().copied().unwrap_or(room);
        let last = seen.last().copied().unwrap_or(room);
        let second = seen.get(1).filter(|own| own.left() >= first.right());
        let (level, beside) = (room.center().y, margins.gutter / 2.0);
        let right = second
            .map_or(last.right() + beside, |second| f32::midpoint(first.right(), second.left()));
        // In a narrow window it needs the room under both.
        let end = if margins.is_wide && second.is_some() { first } else { last };
        let under = pos2(first.left(), room.bottom());
        Self {
            left: pos2(first.left() - beside, level),
            right: pos2(right, level),
            line: Rect::from_min_max(under, pos2(end.right(), under.y + viewer::HINT)),
        }
    }

    const fn arrow(&self, way: Way) -> egui::Pos2 {
        match way {
            Way::Previous => self.left,
            Way::Next => self.right,
        }
    }
}

/// The line of keys of a stage in `rect`: those of the arrows, the add-on's own, and Esc.
fn hints(ui: &Ui, rect: Rect, keys: &[MenuEntry], has_arrows: bool) {
    let mut parts = Vec::new();
    if has_arrows {
        parts.extend([
            Hint::Key("Left"),
            Hint::Key("Right"),
            Hint::Words(t!("sheet.others"), true),
        ]);
    }
    let is_there = |own: &&MenuEntry| {
        !own.key.is_empty() && !own.label.is_empty() && own.disabled_because.is_none()
    };
    for own in keys.iter().filter(is_there) {
        parts.extend([Hint::Key(&own.key), Hint::Words(&own.label, true)]);
    }
    parts.extend([Hint::Key("Esc"), Hint::Words(t!("sheet.close"), false)]);
    let words = parts.iter().map(|part| match part {
        Hint::Words(words, _) | Hint::Key(words) => *words,
    });
    let said = words.collect::<Vec<_>>().join(" ");
    frame::hints(ui, rect, ui.scope_id().with("stage keys"), (&parts, &said));
}

/// Whose keys a stage may take in this frame, as it stood before anything on it was drawn.
#[derive(Clone, Copy)]
struct Ear {
    /// It is on top and no menu is open.
    is_listening: bool,
    /// The user is in the middle of something that Esc ends first.
    is_busy: bool,
}

impl Ear {
    fn of(ui: &Ui, is_on_top: bool) -> Self {
        let ctx = ui.ctx();
        let is_listening = is_on_top && !surfaces::popup_is_open(ctx);
        // egui has let go of the field by now when Esc came in.
        let (at, is_typing) = (ui.scope_id().with("types"), ui_theme::keys::is_typing(ctx));
        let was_typing = ctx.data_mut(|data| {
            std::mem::replace(data.get_temp_mut_or_default::<bool>(at), is_typing)
        });
        let is_busy = is_typing || was_typing || DragAndDrop::has_any_payload(ctx);
        Self { is_listening, is_busy }
    }

    /// The key of an arrow; one that has the focus keeps it.
    fn hears(self, ui: &Ui, way: Way) -> bool {
        let key = match way {
            Way::Previous => Key::ArrowLeft,
            Way::Next => Key::ArrowRight,
        };
        self.is_listening
            && ui.memory(|memory| memory.focused().is_none())
            && menus::is_pressed(ui.ctx(), KeyboardShortcut::new(Modifiers::NONE, key))
    }

    /// Esc, once everything on the stage had its turn. Nothing under the stage hears it.
    fn is_left(self, ui: &Ui) -> bool {
        let escape = |input: &mut egui::InputState| input.consume_key(Modifiers::NONE, Key::Escape);
        self.is_listening && ui.ctx().input_mut(escape) && !self.is_busy
    }
}

fn leaves(ui: &Ui, ear: Ear, is_closed: bool) -> Option<Leave> {
    let is_left = ear.is_left(ui);
    (is_closed || is_left).then_some(Leave::Closes)
}
