//! The context menu of rows, cards and buttons. It opens on a secondary click at the pointer; on
//! Shift+F10 or the Menu key while its owner has the keyboard focus ([`open_below`]), or from the
//! click of a dropdown or a More button ([`toggle_below`]), it opens below the owner with its first
//! item focused. It opens at its final place inside the window: its size comes from this frame's
//! entries (UL-03, never last frame's area or egui's 600 pt default), and it flips to the pointer's
//! other side where the window ends. Escape, a choice, a second click on the dropdown or More
//! button that opened it and what happens outside it (`ui_theme::pointer::closes_popup`: a press
//! elsewhere, a press on the window's frame, a lost focus) close it; the arrow keys move between
//! items and wrap around.
//!
//! The entries are data, so the menu measures every row before it places itself; the caller acts
//! on the index [`context_menu`] returns, or on the [`Pick`] of [`show`] for a [`Menu`] with sub
//! menus, a head line or a note line.
//!
//! **Sub menus** (the clip's Export with one entry per preset): an item with [`Entry::submenu`]
//! shows a caret and opens its entries beside it when the pointer comes onto it, on its click, on
//! Right or Enter; Left and Escape close the sub menu and give the focus back to its item, a last
//! Escape closes the menu. A sub menu can have sub menus again, as deep as the entries go; the keys
//! go to the deepest that is open. [`open_sub_below`] opens a menu with one sub menu open and its
//! first entry focused (the X key). An item with [`Entry::variants`] is a choice itself as well: its
//! click and Enter pick it, and its sub menu, which opens on the pointer and on Right, holds the
//! other ways to do the same ("Share link" with a quality).
//!
//! **On the way to a sub menu** the pointer crosses the items beside the one that opened it. While
//! it moves inside the triangle from that item to the sub menu's near side (`layout`), they neither
//! light up nor open anything; one that rests there for `PATIENCE` means the item under it.
//!
//! **An open menu never moves**: it keeps the place and the size it opened with, so what the pointer
//! is on stays under it. Words that come later and are longer are cut with an ellipsis and whole in
//! the tooltip. An open sub menu belongs to its item's words and stays with them. Which entries
//! there are is the caller's to keep while the menu is open. A menu that opens under a pointer that
//! rests opens nothing beside it until the pointer moves.
//!
//! **A menu higher than the window scrolls**, and so does one that got more entries than it opened
//! with; the arrow keys bring the item they go to into sight.
//!
//! **Values and digits** (the export menu): an item can carry two value columns
//! ([`Entry::columns`], what a preset makes of this clip) and a digit ([`Entry::digit`]) drawn as a
//! key cap; while the menu stands open, the digit's key picks the item in the menu that has the
//! keyboard (the sub menu while one is open). A [`Menu`] can have a head line (what is taken, left
//! and right) and a note line under its entries. The geometry is plain arithmetic in `layout`.
//!
//! **States** (the codec list): an item can say at its right end how it stands ([`Entry::state`]): a
//! word, a word in the warning colour or a spinner while that is being found out. An item with
//! [`Entry::stays_open`] is picked without closing the menu, so what it starts shows in place.
//!
//! The look: at least 232 wide, the control fill with the 1 px edge, 10 px corners and 4 px inside
//! the edge (the items stand 5 from the outer edge, 222 wide in a 232 menu); 32 px items with 6 px
//! corners, the words in 13 px, the shortcut right-aligned in 12 px faint words (secondary on the
//! lit item), the lit item on the raised fill, a destructive item's words in the error red,
//! separators a 1 px line with 4 px above and below. An item has an icon only when the caller gives
//! one (the clip menu has none); the icon column shows only then. Values, the head line and the
//! caret are 12 px in the secondary ink, the note line in the faint ink; a menu with values is at
//! least 312 wide.

mod entry;
mod layout;
mod panel;
#[cfg(test)]
mod tests;

use egui::{Context, Id, Key, Modifiers, Pos2, Rect, Response, Ui};
use ui_theme::pointer::Outside;
use ui_theme::surfaces;
use ui_theme::theme::motion;

pub use self::entry::{Entry, Item, Menu, OnPick, Pick, State, digit_pick};
use self::layout::Anchor;
use self::panel::{Drawn, Panel, measure, panel};

/// The key caps of the digits 1 to 9.
const DIGITS: [&str; 9] = ["1", "2", "3", "4", "5", "6", "7", "8", "9"];

/// How long the pointer rests on the way to a sub menu until the item under it counts, in seconds.
const PATIENCE: f32 = 0.3;

/// An open menu and the sub menus that are open in it.
#[derive(Debug, Clone, PartialEq)]
struct Open {
    /// The pass it opened in ([`opening`]).
    since: u64,
    anchor: Anchor,
    /// Where it stands since it opened (module doc, An open menu never moves).
    rect: Option<Rect>,
    /// Where the pointer was as it opened: until it moves from there it means nothing in the menu.
    rests_at: Option<Pos2>,
    /// The open sub menus, each beside an item of the one before.
    subs: Vec<Sub>,
    /// The item of the deepest that takes the focus next, by its place among the items.
    focus: Option<usize>,
    /// The item the sub menus followed the pointer to last, by the depth of its menu and its entry:
    /// they follow when it comes onto another one, not every frame it rests there.
    followed: Option<(usize, usize)>,
}

#[derive(Debug, Clone, PartialEq)]
struct Sub {
    /// Its item in the menu before it, and that one's words ([`Sub::find`]).
    entry: usize,
    name: Id,
    /// Where the pointer was on the item last.
    from: Option<Pos2>,
    rect: Option<Rect>,
}

impl Open {
    fn at(ctx: &Context, anchor: Anchor, focus: Option<usize>) -> Self {
        let since = ctx.cumulative_pass_nr();
        Self { since, anchor, rect: None, rests_at: None, subs: Vec::new(), focus, followed: None }
    }

    /// The menu the pointer crosses on its way to the sub menu that is open in it, by its depth.
    fn crossed(&self, ctx: &Context) -> Option<usize> {
        let (now, rested) = ctx
            .input(|input| (input.pointer.latest_pos(), input.pointer.time_since_last_movement()));
        let now = now?;
        let rects = std::iter::once(self.rect).chain(self.subs.iter().map(|sub| sub.rect));
        let depth = rects.enumerate().filter(|(_, rect)| rect.is_some_and(|own| own.contains(now)));
        let depth = depth.last()?.0;
        let sub = self.subs.get(depth)?;
        let is_crossing = layout::is_on_the_way(sub.from?, now, sub.rect?) && rested < PATIENCE;
        if is_crossing {
            ctx.request_repaint_after_secs(PATIENCE - rested);
        }
        is_crossing.then_some(depth)
    }

    /// The entry of the menu at `depth`.
    fn pick(&self, depth: usize, entry: usize) -> Pick {
        let way = self.subs.iter().take(depth).map(|sub| sub.entry);
        Pick(way.chain(std::iter::once(entry)).collect())
    }

    /// `sub` is open beside the menu at `depth`, and nothing else.
    fn goes_into(&mut self, depth: usize, sub: Option<Sub>) {
        self.subs.truncate(depth);
        self.subs.extend(sub);
    }
}

impl Anchor {
    /// The control whose click toggles the menu: a press on it does not close the menu, or
    /// its click would open the menu again. A menu at the pointer has none.
    fn trigger(self) -> Option<Rect> {
        match self {
            Self::Pointer(_) => None,
            Self::Below(owner) => Some(owner),
        }
    }
}

fn menu_id(owner: &Response) -> Id {
    owner.id.with("context menu")
}

impl Sub {
    /// The sub menu of the item of `menu` at `entry`, about to open; none where it has none.
    fn of(menu: &Menu<'_>, entry: usize, from: Option<Pos2>) -> Option<Self> {
        let item = menu.item(entry).filter(|item| item.sub.is_some())?;
        Some(Self { entry, name: name_of(item.label), from, rect: None })
    }

    /// Where its item stands in `menu` now; nowhere once it is gone.
    fn find(&self, menu: &Menu<'_>) -> Option<usize> {
        let is_it = |entry: &Entry<'_>| match entry {
            Entry::Item(item) => item.sub.is_some() && name_of(item.label) == self.name,
            _ => false,
        };
        if menu.entries.get(self.entry).is_some_and(is_it) {
            return Some(self.entry);
        }
        menu.entries.iter().position(is_it)
    }
}

fn name_of(label: &str) -> Id {
    Id::unique(("menu item", label))
}

fn item_id(menu: Id, index: usize) -> Id {
    menu.with(index)
}

fn sub_menu_id(menu: Id) -> Id {
    menu.with("sub")
}

fn store(ui: &Ui, owner: &Response, open: Option<Open>) {
    ui.data_mut(|data| data.insert_temp(menu_id(owner), open));
}

fn opened(ui: &Ui, owner: &Response) -> Option<Open> {
    ui.data(|data| data.get_temp::<Option<Open>>(menu_id(owner))).flatten()
}

/// Opens the menu of `owner` below it with its first item focused: Shift+F10 and the Menu key.
/// The focus ring shows on the item when the keyboard opened it.
pub fn open_below(ui: &Ui, owner: &Response) {
    store(ui, owner, Some(Open::at(ui.ctx(), Anchor::Below(owner.rect), Some(0))));
}

/// Opens the menu of `owner` below it with the sub menu of the item `label` open and its first
/// entry focused: a key that goes straight to a sub menu (X, Export's presets).
pub fn open_sub_below(ui: &Ui, owner: &Response, label: &str) {
    let sub = Sub { entry: 0, name: name_of(label), from: None, rect: None };
    let open = Open::at(ui.ctx(), Anchor::Below(owner.rect), Some(0));
    store(ui, owner, Some(Open { subs: vec![sub], ..open }));
    crate::focus::use_keyboard(ui.ctx());
}

/// The click of a dropdown or a More button `owner`: opens its menu as [`open_below`] does, or
/// closes it when it stands open, so a second click on the trigger takes back the first.
pub fn toggle_below(ui: &Ui, owner: &Response) {
    if !is_open(ui, owner) {
        open_below(ui, owner);
        return;
    }
    motion::hide(ui.ctx(), menu_id(owner).with("reveal"));
    store(ui, owner, None);
}

/// Whether the menu of `owner` is open.
pub fn is_open(ui: &Ui, owner: &Response) -> bool {
    opened(ui, owner).is_some()
}

/// Opens the menu of `owner` when asked and draws it while open; the index of the entry chosen
/// this frame. A menu with sub menus uses [`show`].
pub fn context_menu<'a>(
    ui: &Ui,
    owner: &Response,
    entries: impl Into<Vec<Entry<'a>>>,
) -> Option<usize> {
    match *show(ui, owner, &Menu::new(entries))?.0 {
        [entry] => Some(entry),
        _ => None,
    }
}

/// Opens the menu of `owner` when asked. While it is open, a number of its own that a later opening
/// does not have: whoever keeps what stands in it knows by that whether it is still the same one.
/// [`show`] asks for it too.
pub fn opening(ui: &Ui, owner: &Response) -> Option<u64> {
    let keyboard = owner.has_focus()
        && ui.input_mut(|input| {
            input.consume_key(Modifiers::SHIFT, Key::F10)
                || input.consume_key(Modifiers::NONE, Key::Menu)
        });
    if owner.secondary_clicked()
        && let Some(at) = owner.interact_pointer_pos()
    {
        store(ui, owner, Some(Open::at(ui.ctx(), Anchor::Pointer(at), None)));
    } else if keyboard {
        open_below(ui, owner);
        crate::focus::use_keyboard(ui.ctx());
    }
    opened(ui, owner).map(|open| open.since)
}

/// Opens `menu` of `owner` when asked and draws it while open, with its sub menus, head and
/// note lines; what was chosen this frame.
pub fn show(ui: &Ui, owner: &Response, menu: &Menu<'_>) -> Option<Pick> {
    opening(ui, owner)?;
    let open = opened(ui, owner)?;
    let (chosen, still_open) = draw(ui, owner, menu_id(owner), open, menu);
    store(ui, owner, still_open);
    chosen
}

/// The keys an open menu acts on, taken this frame.
#[derive(Clone, Copy)]
struct Keys {
    left: bool,
    right: bool,
    escape: bool,
    digit: Option<u8>,
}

fn take_keys(ctx: &Context) -> Keys {
    ctx.input_mut(|input| {
        let pressed =
            layout::DIGIT_KEYS.into_iter().find(|key| input.consume_key(Modifiers::NONE, *key));
        Keys {
            left: input.consume_key(Modifiers::NONE, Key::ArrowLeft),
            right: input.consume_key(Modifiers::NONE, Key::ArrowRight),
            escape: input.consume_key(Modifiers::NONE, Key::Escape),
            digit: pressed.and_then(layout::digit_of),
        }
    })
}

/// A menu as drawn this frame, the main one or a sub menu.
struct Shown<'m, 'a> {
    menu: &'m Menu<'a>,
    rect: Rect,
    drawn: Drawn,
}

/// Draws the open menu and its sub menus; what was chosen and what is open in the next frame.
fn draw(
    ui: &Ui,
    owner: &Response,
    id: Id,
    mut open: Open,
    menu: &Menu<'_>,
) -> (Option<Pick>, Option<Open>) {
    let ctx = ui.ctx();
    if open.rect.is_none() {
        open.rests_at = ctx.pointer_latest_pos();
    }
    let crossed = open.crossed(ctx);
    let shown = draw_all(ui, (id, crossed), &mut open, menu);
    open.focus = None;
    let mut chosen = clicked(ctx, &shown, &mut open);
    if chosen.is_none() {
        follow_pointer(ctx, &shown, crossed, &mut open);
    }
    let keys = take_keys(ctx);
    chosen = steer(ctx, keys, &shown, &mut open).or(chosen);
    let escaped = keys.escape && shown.len() == 1;
    let (outside, trigger) = (Outside::read(ctx), open.anchor.trigger());
    let closed_outside = shown.iter().all(|own| outside.closes(own.rect, trigger));
    if closed_outside {
        ctx.request_repaint();
    }
    let closes = |pick: &Pick| shown.first().is_none_or(|own| own.menu.closes(pick));
    if !chosen.as_ref().is_some_and(closes) && !closed_outside && !escaped {
        for own in &shown {
            surfaces::mark_popup(ctx, own.rect);
        }
        return (chosen, Some(open));
    }
    motion::hide(ctx, id.with("reveal"));
    // Back to the owner after a keyboard close, so Tab goes on from where the menu opened.
    if !closed_outside && crate::focus::is_visible(ctx) {
        owner.request_focus();
    }
    (chosen, None)
}

/// Draws `menu` and every sub menu that is open in it, each at the place it opened at. One whose
/// item is gone is closed.
fn draw_all<'m, 'a>(
    ui: &Ui,
    (id, crossed): (Id, Option<usize>),
    open: &mut Open,
    menu: &'m Menu<'a>,
) -> Vec<Shown<'m, 'a>> {
    let window = ui.ctx().content_rect();
    let opacity = motion::progress(ui.ctx(), id.with("reveal"), true, motion::REVEAL);
    let mut all: Vec<Shown<'m, 'a>> = Vec::new();
    let (mut id, mut menu) = (id, menu);
    loop {
        let depth = all.len();
        let entry = open.subs.get(depth).and_then(|sub| sub.find(menu));
        match (open.subs.get_mut(depth), entry) {
            (Some(sub), Some(entry)) => sub.entry = entry,
            _ => open.subs.truncate(depth),
        }
        let shape = measure(ui, menu);
        let needed = layout::size(&shape);
        let size = layout::within(needed, window);
        // The sub menu this one is, and the one it is in.
        let own = depth.checked_sub(1).and_then(|at| Some((open.subs.get_mut(at)?, all.get(at)?)));
        let (placed, first) = match own {
            Some((sub, parent)) => {
                let row = parent.drawn.row_of(sub.entry).unwrap_or(parent.rect);
                (&mut sub.rect, layout::place_sub(parent.rect, row, size, window))
            }
            None => (&mut open.rect, layout::place(open.anchor, size, window)),
        };
        let rect = layout::kept(*placed.get_or_insert(first), window);
        let panel_of = Panel {
            id,
            rect,
            menu,
            height: needed.y,
            slots: layout::fitted(&shape, needed.x, rect.width()),
            lit: entry,
            focus: if entry.is_none() { open.focus } else { None },
            is_crossed: crossed == Some(depth),
        };
        let drawn = panel(ui, &panel_of, opacity);
        all.push(Shown { menu, rect, drawn });
        let Some(sub) = entry.and_then(|entry| menu.sub_of(entry)) else { return all };
        (id, menu) = (sub_menu_id(id), sub);
    }
}

/// A click on an item is the choice, or opens the sub menu of one that is none (focused from the
/// keyboard).
fn clicked(ctx: &Context, shown: &[Shown<'_, '_>], open: &mut Open) -> Option<Pick> {
    let mut all = shown.iter().enumerate();
    let (depth, entry) = all.find_map(|(depth, own)| Some((depth, own.drawn.clicked?)))?;
    let menu = shown.get(depth)?.menu;
    if menu.chooses(entry) {
        return Some(open.pick(depth, entry));
    }
    let from = ctx.pointer_latest_pos();
    open.goes_into(depth, Sub::of(menu, entry, from));
    open.focus = crate::focus::is_visible(ctx).then_some(0);
    ctx.request_repaint();
    None
}

/// The pointer coming onto an item opens its sub menu and closes the one that stood beside another
/// item of that menu; not while it only crosses them (module doc).
fn follow_pointer(ctx: &Context, shown: &[Shown<'_, '_>], crossed: Option<usize>, open: &mut Open) {
    let from = ctx.pointer_latest_pos();
    if open.rests_at.is_some() && open.rests_at == from {
        return;
    }
    open.rests_at = None;
    let mut all = shown.iter().enumerate();
    let Some(at) = all.find_map(|(depth, own)| Some((depth, own.drawn.pointed?))) else { return };
    let (depth, entry) = at;
    let is_opener = open.subs.get(depth).is_some_and(|sub| sub.entry == entry);
    if is_opener && let Some(sub) = open.subs.get_mut(depth) {
        sub.from = from;
    }
    if open.followed == Some(at) || crossed == Some(depth) {
        return;
    }
    open.followed = Some(at);
    let before = open.subs.len();
    if is_opener {
        open.subs.truncate(depth + 1);
    } else {
        open.goes_into(depth, shown.get(depth).and_then(|own| Sub::of(own.menu, entry, from)));
    }
    if (before, open.subs.len()) != (0, 0) {
        ctx.request_repaint();
    }
}

/// The keys in the deepest menu that is open: the arrows move, a digit picks; Right opens the
/// focused item's sub menu, Left and Escape close the menu and give the focus back to its item.
fn steer(ctx: &Context, keys: Keys, shown: &[Shown<'_, '_>], open: &mut Open) -> Option<Pick> {
    let depth = shown.len().checked_sub(1)?;
    let own = shown.get(depth)?;
    let arrow = arrow_focus(ctx, &own.drawn.items);
    // The pointer went into another one in this frame.
    if open.subs.len() != depth {
        return None;
    }
    open.focus = open.focus.or(arrow);
    if (keys.left || keys.escape)
        && let Some(sub) = open.subs.pop()
    {
        let parent = depth.checked_sub(1).and_then(|at| shown.get(at));
        open.focus = parent.and_then(|own| own.drawn.position_of(sub.entry));
        ctx.request_repaint();
        return None;
    }
    let mut items = own.drawn.items.iter();
    let focused = items.find(|(id, _, _)| ctx.memory(|memory| memory.has_focus(*id)));
    if keys.right
        && let Some((_, _, entry)) = focused
        && let Some(sub) = Sub::of(own.menu, *entry, None)
    {
        open.subs.push(sub);
        open.focus = Some(0);
        ctx.request_repaint();
    }
    let entry = digit_pick(&own.menu.entries, keys.digit?)?;
    own.menu.chooses(entry).then(|| open.pick(depth, entry))
}

/// The arrow keys move the focus to the next or previous enabled item, wrapping around; the
/// position among the items (separators left out).
fn arrow_focus(ctx: &Context, items: &[(Id, bool, usize)]) -> Option<usize> {
    let (down, up) = ctx.input_mut(|input| {
        (
            input.consume_key(Modifiers::NONE, Key::ArrowDown),
            input.consume_key(Modifiers::NONE, Key::ArrowUp),
        )
    });
    let count = items.len();
    if down == up || count == 0 {
        return None;
    }
    let current = items.iter().position(|(id, _, _)| ctx.memory(|memory| memory.has_focus(*id)));
    let start = current.unwrap_or(if down { count - 1 } else { 0 });
    (1..=count)
        .map(|step| if down { (start + step) % count } else { (start + count - step) % count })
        .find(|at| items.get(*at).is_some_and(|(_, is_enabled, _)| *is_enabled))
}
