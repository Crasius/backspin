//! The context menu of rows, cards and buttons It opens on a secondary click at the pointer; on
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
//! Right or Enter; Left and Escape close the sub menu and give the focus back to its item, a second
//! Escape closes the menu. [`open_sub_below`] opens a menu with one sub menu open and its first
//! entry focused (the X key). An item with [`Entry::variants`] is a choice itself as well: its click
//! and Enter pick it, and its sub menu, which opens on the pointer and on Right, holds the other
//! ways to do the same ("Share link" with a quality). An open sub menu belongs to its item's words: it stays with them when
//! an entry comes or goes above. There is one level; what would be a second one stands in the same
//! list under a line of its own ([`Entry::Caption`]).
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

mod layout;
mod panel;
#[cfg(test)]
mod tests;

use egui::{Context, Id, Key, Modifiers, Rect, Response, Ui};
use ui_theme::pointer::Outside;
use ui_theme::theme::icons::{self, Action, Icon};
use ui_theme::theme::motion;

use self::layout::Anchor;
use self::panel::{Drawn, Panel, measure, panel};

/// The key caps of the digits 1 to 9.
const DIGITS: [&str; 9] = ["1", "2", "3", "4", "5", "6", "7", "8", "9"];

/// One row of a menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Entry<'a> {
    Item(Item<'a>),
    /// Quiet words over the items that follow.
    Caption(&'a str),
    Separator,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Item<'a> {
    pub icon: Option<Icon>,
    pub label: &'a str,
    pub shortcut: Option<&'a str>,
    pub is_enabled: bool,
    /// A destructive action (Delete clip), in the error colour.
    pub is_danger: bool,
    /// An option that is on or off ([`Entry::check`]): a check mark while on, and the state for
    /// screen readers.
    pub is_checked: Option<bool>,
    /// Why a disabled item is disabled: its tooltip and its description for screen readers.
    pub why: Option<&'a str>,
    /// Two values after the label ("720p60", "20 MB"); an empty one leaves its column blank.
    pub columns: Option<[&'a str; 2]>,
    /// 1 to 9: the digit that picks the item, drawn as a key cap.
    pub digit: Option<u8>,
    /// The menu that opens beside the item; the item itself is then no choice, unless
    /// `on_pick` makes it one.
    pub sub: Option<&'a Menu<'a>>,
    /// How the item stands, at its right end.
    pub state: Option<State<'a>>,
    pub on_pick: OnPick,
}

/// What a pick of an item does besides being reported.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum OnPick {
    /// It closes the menu; one with a sub menu opens that and is no choice.
    #[default]
    Close,
    /// It closes the menu, also for an item with a sub menu ([`Entry::variants`]).
    CloseAsVariant,
    /// It leaves the menu open ([`Entry::stays_open`]).
    Stay,
}

/// How an item stands (`Entry::state`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State<'a> {
    Word(&'a str),
    /// A word that warns.
    Warning(&'a str),
    /// A spinner; the words are for screen readers.
    Busy(&'a str),
}

impl<'a> State<'a> {
    pub(super) const fn words(self) -> &'a str {
        match self {
            Self::Word(words) | Self::Warning(words) | Self::Busy(words) => words,
        }
    }
}

/// A menu with its optional head line (left and right words) and note line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Menu<'a> {
    pub head: Option<[&'a str; 2]>,
    pub entries: &'a [Entry<'a>],
    pub note: Option<&'a str>,
}

impl<'a> Menu<'a> {
    pub const fn new(entries: &'a [Entry<'a>]) -> Self {
        Self { head: None, entries, note: None }
    }

    /// A head line above the entries: what is taken, on the left and the right ("Kept part,
    /// 0:28.70", "Game, Microphone").
    #[must_use]
    pub const fn head(self, left: &'a str, right: &'a str) -> Self {
        Self { head: Some([left, right]), ..self }
    }

    /// A note line under the entries ("Re-encodes a copy into the Exports folder.").
    #[must_use]
    pub const fn note(self, note: &'a str) -> Self {
        Self { note: Some(note), ..self }
    }

    /// The open sub menu `sub` where its item stands now; none once it is gone.
    fn find(&self, sub: SubOpen) -> Option<SubOpen> {
        let is_it = |entry: &Entry<'_>| match entry {
            Entry::Item(item) => item.sub.is_some() && name_of(item.label) == sub.name,
            _ => false,
        };
        if self.entries.get(sub.entry).is_some_and(is_it) {
            return Some(sub);
        }
        self.entries.iter().position(is_it).map(|entry| SubOpen { entry, ..sub })
    }

    /// The sub menu of the item at `entry`, open; none where it has none.
    fn open_sub(&self, entry: usize, focus: Option<usize>) -> Option<SubOpen> {
        match self.entries.get(entry)? {
            Entry::Item(item) if item.sub.is_some() => {
                Some(SubOpen { entry, name: name_of(item.label), focus })
            }
            _ => None,
        }
    }

    fn sub_of(&self, entry: usize) -> Option<&'a Menu<'a>> {
        match self.entries.get(entry) {
            Some(Entry::Item(item)) => item.sub,
            _ => None,
        }
    }

    /// Whether the menu closes with `pick`.
    fn closes(&self, pick: Pick) -> bool {
        let item = self.entries.get(pick.entry);
        pick.sub.is_some()
            || !matches!(item, Some(Entry::Item(item)) if item.on_pick == OnPick::Stay)
    }

    /// Whether a pick of `entry` itself chooses it: one without a sub menu, or one whose sub
    /// menu holds its variants.
    fn chooses(&self, entry: usize) -> bool {
        matches!(self.entries.get(entry), Some(Entry::Item(item)) if item.sub.is_none() || item.on_pick == OnPick::CloseAsVariant)
    }
}

/// What was chosen: the entry, and the entry of its sub menu when it has one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pick {
    pub entry: usize,
    pub sub: Option<usize>,
}

impl<'a> Entry<'a> {
    /// An item without an icon; [`Self::with_icon`] adds one.
    pub const fn item(label: &'a str) -> Self {
        Self::Item(Item {
            icon: None,
            label,
            shortcut: None,
            is_enabled: true,
            is_danger: false,
            is_checked: None,
            why: None,
            columns: None,
            digit: None,
            sub: None,
            state: None,
            on_pick: OnPick::Close,
        })
    }

    /// An option that is on or off: a check mark in the icon's place while on.
    pub const fn check(label: &'a str, is_on: bool) -> Self {
        let icon = if is_on { Some(icons::CHECK) } else { None };
        match Self::item(label) {
            Self::Item(item) => Self::Item(Item { icon, is_checked: Some(is_on), ..item }),
            other => other,
        }
    }

    /// The item of `action`: its icon, label and shortcut.
    pub fn action(action: Action) -> Self {
        let (icon, label, shortcut) = action.parts();
        match Self::item(label) {
            Self::Item(item) => Self::Item(Item { icon: Some(icon), shortcut, ..item }),
            other => other,
        }
    }

    /// The item with `icon` before its label.
    #[must_use]
    pub const fn with_icon(self, icon: Icon) -> Self {
        match self {
            Self::Item(item) => Self::Item(Item { icon: Some(icon), ..item }),
            other => other,
        }
    }

    #[must_use]
    pub fn shortcut(self, shortcut: &'a str) -> Self {
        self.map(|item| Item { shortcut: Some(shortcut), ..item })
    }

    #[must_use]
    pub fn enabled(self, is_enabled: bool) -> Self {
        self.map(|item| Item { is_enabled, ..item })
    }

    /// Disabled, and why (a tooltip; the description a screen reader reads).
    #[must_use]
    pub fn disabled_because(self, why: &'a str) -> Self {
        self.map(|item| Item { is_enabled: false, why: Some(why), ..item })
    }

    #[must_use]
    pub fn danger(self) -> Self {
        self.map(|item| Item { is_danger: true, ..item })
    }

    /// Two values after the label, in the menu's columns; `""` leaves one blank.
    #[must_use]
    pub fn columns(self, first: &'a str, second: &'a str) -> Self {
        self.map(|item| Item { columns: Some([first, second]), ..item })
    }

    /// The digit 1 to 9 that picks the item; any other number shows and picks nothing.
    #[must_use]
    pub fn digit(self, digit: u8) -> Self {
        let digit = (1..=9).contains(&digit).then_some(digit);
        self.map(|item| Item { digit, ..item })
    }

    /// The menu that opens beside the item.
    #[must_use]
    pub fn submenu(self, menu: &'a Menu<'a>) -> Self {
        self.map(|item| Item { sub: Some(menu), ..item })
    }

    /// The menu beside the item holds other ways to do what the item does when it is picked
    /// itself (module doc, Sub menus).
    #[must_use]
    pub fn variants(self, menu: &'a Menu<'a>) -> Self {
        self.map(|item| Item { sub: Some(menu), on_pick: OnPick::CloseAsVariant, ..item })
    }

    /// How the item stands, at its right end, in the place of a shortcut.
    #[must_use]
    pub fn state(self, state: State<'a>) -> Self {
        self.map(|item| Item { state: Some(state), ..item })
    }

    /// Picking the item leaves the menu open.
    #[must_use]
    pub fn stays_open(self) -> Self {
        self.map(|item| Item { on_pick: OnPick::Stay, ..item })
    }

    fn map(self, change: impl FnOnce(Item<'a>) -> Item<'a>) -> Self {
        match self {
            Self::Item(item) => Self::Item(change(item)),
            other => other,
        }
    }
}

/// The entry an enabled item with `digit` stands at.
pub fn digit_pick(entries: &[Entry<'_>], digit: u8) -> Option<usize> {
    entries.iter().position(
        |entry| matches!(entry, Entry::Item(item) if item.is_enabled && item.digit == Some(digit)),
    )
}

/// Where an open menu stands, which item takes the focus next and which sub menu is open.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Open {
    anchor: Anchor,
    focus: Option<usize>,
    sub: Option<SubOpen>,
    /// The entry the pointer was on last frame: a sub menu follows the pointer when it comes
    /// onto another item, not every frame it rests there.
    pointed: Option<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct SubOpen {
    entry: usize,
    /// Its item's words ([`Menu::find`]).
    name: Id,
    focus: Option<usize>,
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

fn name_of(label: &str) -> Id {
    Id::unique(("menu item", label))
}

fn item_id(menu: Id, index: usize) -> Id {
    menu.with(index)
}

fn sub_menu_id(menu: Id) -> Id {
    menu.with("sub")
}

fn store(ui: &Ui, owner: &Response, open: Open) {
    ui.data_mut(|data| data.insert_temp(menu_id(owner), Some(open)));
}

/// Opens the menu of `owner` below it with its first item focused: Shift+F10 and the Menu key.
/// The focus ring shows on the item when the keyboard opened it.
pub fn open_below(ui: &Ui, owner: &Response) {
    let open = Open { anchor: Anchor::Below(owner.rect), focus: Some(0), sub: None, pointed: None };
    store(ui, owner, open);
}

/// Opens the menu of `owner` below it with the sub menu of the item `label` open and its first
/// entry focused: a key that goes straight to a sub menu (X, Export's presets).
pub fn open_sub_below(ui: &Ui, owner: &Response, label: &str) {
    let sub = Some(SubOpen { entry: 0, name: name_of(label), focus: Some(0) });
    store(ui, owner, Open { anchor: Anchor::Below(owner.rect), focus: None, sub, pointed: None });
    crate::focus::use_keyboard(ui.ctx());
}

/// The click of a dropdown or a More button `owner`: opens its menu as [`open_below`] does, or
/// closes it when it stands open, so a second click on the trigger takes back the first.
pub fn toggle_below(ui: &Ui, owner: &Response) {
    if !is_open(ui, owner) {
        open_below(ui, owner);
        return;
    }
    let id = menu_id(owner);
    motion::hide(ui.ctx(), id.with("reveal"));
    ui.data_mut(|data| data.insert_temp::<Option<Open>>(id, None));
}

/// Whether the menu of `owner` is open.
pub fn is_open(ui: &Ui, owner: &Response) -> bool {
    ui.data(|data| data.get_temp::<Option<Open>>(menu_id(owner))).flatten().is_some()
}

/// Opens the menu of `owner` when asked and draws it while open; the index of the entry chosen
/// this frame. A choice in a sub menu is not reported here: a menu with sub menus uses [`show`].
pub fn context_menu(ui: &Ui, owner: &Response, entries: &[Entry<'_>]) -> Option<usize> {
    show(ui, owner, &Menu::new(entries)).filter(|pick| pick.sub.is_none()).map(|pick| pick.entry)
}

/// Opens `menu` of `owner` when asked and draws it while open, with its sub menu, head and
/// note lines; what was chosen this frame.
pub fn show(ui: &Ui, owner: &Response, menu: &Menu<'_>) -> Option<Pick> {
    let id = menu_id(owner);
    let keyboard = owner.has_focus()
        && ui.input_mut(|input| {
            input.consume_key(Modifiers::SHIFT, Key::F10)
                || input.consume_key(Modifiers::NONE, Key::Menu)
        });
    if owner.secondary_clicked()
        && let Some(at) = owner.interact_pointer_pos()
    {
        let open = Open { anchor: Anchor::Pointer(at), focus: None, sub: None, pointed: None };
        store(ui, owner, open);
    } else if keyboard {
        open_below(ui, owner);
        crate::focus::use_keyboard(ui.ctx());
    }
    let open = ui.data(|data| data.get_temp::<Option<Open>>(id)).flatten()?;
    let (chosen, still_open) = draw(ui, owner, id, open, menu);
    ui.data_mut(|data| data.insert_temp(id, still_open));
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

/// The open sub menu as drawn this frame: its panel, rect, menu and the entry that opened it.
struct SubDrawn<'a> {
    drawn: Drawn,
    rect: Rect,
    menu: &'a Menu<'a>,
    entry: usize,
}

/// Draws the open menu and its sub menu; what was chosen and the menu's state for the next frame.
fn draw(
    ui: &Ui,
    owner: &Response,
    id: Id,
    open: Open,
    menu: &Menu<'_>,
) -> (Option<Pick>, Option<Open>) {
    let ctx = ui.ctx();
    let open = Open { sub: open.sub.and_then(|sub| menu.find(sub)), ..open };
    let shape = measure(ui, menu);
    let rect = layout::place(open.anchor, layout::size(&shape), ctx.content_rect());
    let opacity = motion::progress(ctx, id.with("reveal"), true, motion::REVEAL);
    let lit = open.sub.map(|sub| sub.entry);
    let focus = if open.sub.is_some() { None } else { open.focus };
    let slots = layout::slots(&shape.rows, shape.has_icons);
    let main = panel(ui, &Panel { id, rect, menu, slots, lit, focus }, opacity);
    let mut next = Open { focus: None, pointed: main.pointed, ..open };
    let mut chosen = follow_pointer(ctx, menu, &main, open.pointed, &mut next);
    let sub = draw_sub(ui, (id, rect, opacity), menu, &main, &mut next);
    if let Some(sub) = &sub
        && let Some(index) = sub.drawn.clicked
    {
        chosen = Some(Pick { entry: sub.entry, sub: Some(index) });
    }
    let keys = take_keys(ctx);
    chosen = steer(ctx, keys, (menu, &main, sub.as_ref()), &mut next).or(chosen);
    let escaped = keys.escape && sub.is_none();
    let outside = Outside::read(ctx);
    let trigger = open.anchor.trigger();
    let closed_outside = outside.closes(rect, trigger)
        && sub.as_ref().is_none_or(|sub| outside.closes(sub.rect, trigger));
    if closed_outside {
        ctx.request_repaint();
    }
    if chosen.is_none_or(|pick| !menu.closes(pick)) && !closed_outside && !escaped {
        return (chosen, Some(next));
    }
    motion::hide(ctx, id.with("reveal"));
    // Back to the owner after a keyboard close, so Tab goes on from where the menu opened.
    if !closed_outside && crate::focus::is_visible(ctx) {
        owner.request_focus();
    }
    (chosen, None)
}

/// The pointer coming onto an item opens its sub menu or closes the open one; a click on an item
/// is the choice, or opens the sub menu of one that is none (focused from the keyboard).
fn follow_pointer(
    ctx: &Context,
    menu: &Menu<'_>,
    main: &Drawn,
    was_pointed: Option<usize>,
    next: &mut Open,
) -> Option<Pick> {
    if main.pointed.is_some() && main.pointed != was_pointed {
        next.sub = main.pointed.and_then(|entry| menu.open_sub(entry, None));
    }
    let entry = main.clicked?;
    if menu.chooses(entry) {
        return Some(Pick { entry, sub: None });
    }
    let focus = crate::focus::is_visible(ctx).then_some(0);
    next.sub = menu.open_sub(entry, focus);
    None
}

/// Draws the sub menu `next` holds open beside its item.
fn draw_sub<'a>(
    ui: &Ui,
    (id, rect, opacity): (Id, Rect, f32),
    menu: &Menu<'a>,
    main: &Drawn,
    next: &mut Open,
) -> Option<SubDrawn<'a>> {
    let open_sub = next.sub?;
    let sub_menu = menu.sub_of(open_sub.entry)?;
    let row = main.rows.iter().find(|(entry, _)| *entry == open_sub.entry);
    let row = row.map_or(rect, |(_, row)| *row);
    let shape = measure(ui, sub_menu);
    let sub_rect = layout::place_sub(rect, row, layout::size(&shape), ui.ctx().content_rect());
    let panel_of = Panel {
        id: sub_menu_id(id),
        rect: sub_rect,
        menu: sub_menu,
        slots: layout::slots(&shape.rows, shape.has_icons),
        lit: None,
        focus: open_sub.focus,
    };
    let drawn = panel(ui, &panel_of, opacity);
    next.sub = Some(SubOpen { focus: None, ..open_sub });
    Some(SubDrawn { drawn, rect: sub_rect, menu: sub_menu, entry: open_sub.entry })
}

/// The keys in the menu that has them: the arrows move, a digit picks; Right opens the focused
/// item's sub menu, Left and Escape close it and give the focus back to its item.
fn steer(
    ctx: &Context,
    keys: Keys,
    (menu, main, sub): (&Menu<'_>, &Drawn, Option<&SubDrawn<'_>>),
    next: &mut Open,
) -> Option<Pick> {
    if let Some(sub) = sub {
        next.sub = menu.open_sub(sub.entry, arrow_focus(ctx, &sub.drawn.items));
        if keys.left || keys.escape {
            next.focus = main.position_of(sub.entry);
            next.sub = None;
            ctx.request_repaint();
        }
        let index = digit_pick(sub.menu.entries, keys.digit?)?;
        return Some(Pick { entry: sub.entry, sub: Some(index) });
    }
    next.focus = arrow_focus(ctx, &main.items);
    let focused = main.items.iter().find(|(id, _, _)| ctx.memory(|memory| memory.has_focus(*id)));
    if keys.right
        && let Some((_, _, entry)) = focused
        && let Some(sub) = menu.open_sub(*entry, Some(0))
    {
        next.sub = Some(sub);
        ctx.request_repaint();
    }
    let entry = digit_pick(menu.entries, keys.digit?)?;
    menu.chooses(entry).then_some(Pick { entry, sub: None })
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
