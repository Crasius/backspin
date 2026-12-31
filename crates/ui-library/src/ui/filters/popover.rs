//! The filter's popover (module doc of `super`): two panes in the context menu's look.
//!
//! - **Left, the fields**: one row per list the library offers now (Game, the chosen game's
//!   sub-filters, Tag) with the field's value at its right end; then Favourites, which is on or
//!   off, and at the bottom what add-ons do with the filter (`Contribution::needs_filter`: Save as
//!   collection) and Clear all. A click or Enter on a field opens its values at the right; the open
//!   field stays lit. An add-on's list ([`Field::Own`]) stands first once it has a line.
//! - **Right, the values** of the open field: first the row that stops narrowing by it ("All
//!   maps"), then each value with its clip count, the most used first; the chosen one carries
//!   the check, and a click on it takes it back. A list longer than [`MAX_ROWS`] scrolls and gets
//!   a search above it, which takes the keyboard when the field opens: typing narrows the list
//!   and Enter picks its first row.
//! - **Keys**: Tab walks every row. Up and Down move within a pane and wrap, Right or Enter on
//!   a field goes into its values, Left comes back to the field, Down in the search goes to the
//!   list. Escape closes the popover and gives the focus back to the filter button.
//! - **Closing from outside** (`ui_theme::pointer::closes_popup`, as every popup of
//!   the app): a press anywhere but on the popover and its button, on the press; a press on
//!   the window's frame, which the head's free part is; the window losing the focus. The
//!   press still acts on what is under it: a tile opens, a chip removes its filter. The
//!   filter button toggles the popover itself, on its click.
//!
//! The popover's size comes from this frame's lists (UL-03): the fields' rows at the left, at most
//! [`MAX_ROWS`] value rows at the right; a searched list keeps that height while the user types, so
//! the popover does not shrink under the pointer.

use std::rc::Rc;

use bsp_i18n::t;
use egui::accesskit::Role;
use egui::{
    Area, Color32, Context, EventFilter, Id, Key, Modifiers, Order, Rect, Response, ScrollArea,
    Sense, Stroke, Ui, Vec2, WidgetInfo, pos2, vec2,
};
use ui_theme::pointer;
use ui_theme::text;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, Palette, icons, motion, style};
use ui_view::Added;
use ui_widgets::controls::field::{self, SearchLook};
use ui_widgets::{focus, glyph};

use crate::logic::choices::{Choices, Options};
use crate::logic::derived::Chip;
use crate::logic::filter::{Field, Filter, Pick};
use crate::logic::words;
use crate::ui::added::tools;
use crate::ui::{Page, layout};

/// From the popover's outer edge to its rows (the menu's 1 px edge and 4 px), a row's height
/// and the room inside its ends.
const PAD: f32 = 1.0 + tokens::MENU_PAD;
const ROW: f32 = tokens::MENU_ITEM;
const ROW_PAD: f32 = tokens::GAP_10;
/// The panes' widths (our own numbers: "Saved as" with "Auto clip" at the left, a KovaaK's
/// scenario name of about 30 characters with its count at the right).
const FIELDS_WIDTH: f32 = 220.0;
const VALUES_WIDTH: f32 = 264.0;
/// The line between the panes and the one above Clear all, each with the menu's 4 px around.
const RULE: f32 = 1.0 + 2.0 * tokens::MENU_PAD;
/// The value rows that show at once; a longer list scrolls and is searched (our own number).
pub const MAX_ROWS: usize = 8;
const SEARCH_GAP: f32 = tokens::SPACE_XS;
/// Between a row's parts, and the share of a field's row its value may take.
const PART_GAP: f32 = tokens::GAP_10;
const VALUE_SHARE: f32 = 0.6;
/// Below the filter button, and the window edge the popover keeps (the menu's numbers).
const OWNER_GAP: f32 = 4.0;
const WINDOW_MARGIN: f32 = tokens::SPACE_S;

/// The open popover.
pub(super) struct Open {
    drawn_in: u64,
    /// The field whose values show.
    field: Field,
    /// What the user typed over a long list.
    query: String,
    /// What takes the keyboard focus when it is drawn next.
    focus: Option<Stop>,
    /// The places in the open list of the values the query leaves, and what they were found for.
    found: Vec<usize>,
    found_for: Option<(u64, Field, String)>,
}

/// A place the keyboard focus goes to: a row of a pane by its position, or the search.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Stop {
    Left(usize),
    Search,
    Right(usize),
}

/// What the user asked of the popover this frame.
enum Act {
    Open(Field),
    Pick(Pick),
    Drop(Field),
    Favourites,
    Clear,
    /// The add-on's entry at this place of [`Shown::own`].
    Added(usize),
}

impl Open {
    pub(super) fn new(pass: u64, by_keyboard: bool) -> Self {
        Self {
            drawn_in: pass,
            field: Field::Game,
            query: String::new(),
            focus: by_keyboard.then_some(Stop::Left(0)),
            found: Vec::new(),
            found_for: None,
        }
    }

    /// Whether the popover was drawn in the pass before `pass`, or opened in it.
    pub(super) fn was_drawn_before(&self, pass: u64) -> bool {
        self.drawn_in + 1 >= pass
    }

    /// Finds the values of `list` the query leaves, once per query and list.
    fn find(&mut self, list: &Options, lists: u64) {
        let is_found = self.found_for.as_ref().is_some_and(|(counted, field, query)| {
            *counted == lists && *field == list.field && *query == self.query
        });
        if is_found {
            return;
        }
        let typed = self.query.trim().to_lowercase();
        let places = list.values.iter().enumerate();
        self.found = places.filter(|(_, v)| v.key.contains(&typed)).map(|(at, _)| at).collect();
        self.found_for = Some((lists, list.field, self.query.clone()));
    }

    fn is_searching(&self) -> bool {
        !self.query.trim().is_empty()
    }
}

/// What one frame of the popover reads.
struct Shown<'a> {
    choices: &'a Choices,
    /// The number [`Self::choices`] were counted under (`Derived::choices`).
    lists: u64,
    list: &'a Options,
    chips: &'a [Chip],
    filter: &'a Filter,
    palette: Palette,
    has_search: bool,
    /// What add-ons do with the filter, and whether it can be done now.
    own: &'a [(Rc<Added>, bool)],
}

/// What one frame of the popover drew: the rows the keyboard walks, and what the user asked.
#[derive(Default)]
struct Drawn {
    left: Vec<Id>,
    /// The fields of the first rows of [`Self::left`].
    fields: Vec<Field>,
    search: Option<Id>,
    /// The search gave up the keyboard focus in this frame (Enter does that).
    has_search_left: bool,
    right: Vec<Id>,
    act: Option<Act>,
}

impl Drawn {
    /// Notes `response` as the next row of a pane and gives it the focus when it waits for it.
    fn stop(&mut self, open: &mut Open, response: &Response, is_left: bool) {
        let rows = if is_left { &mut self.left } else { &mut self.right };
        let stop = if is_left { Stop::Left(rows.len()) } else { Stop::Right(rows.len()) };
        if open.focus == Some(stop) {
            response.request_focus();
            response.scroll_to_me(None);
            open.focus = None;
        }
        rows.push(response.id);
    }
}

fn id() -> Id {
    Id::unique("library filter popover")
}

/// Lets the reveal start again at the next opening.
pub(super) fn hide(ctx: &Context) {
    motion::hide(ctx, id().with("reveal"));
}

/// Draws the popover of the filter button `owner` while it is open.
pub(super) fn show(ui: &Ui, page: &mut Page<'_>, owner: &Response) {
    let Some(mut open) = page.state.filters.open.take() else {
        return;
    };
    let ctx = ui.ctx();
    let pass = ctx.cumulative_pass_nr();
    open.drawn_in = pass;
    let (choices, lists) = page.derived.choices();
    let Some(list) = choices.list(open.field).or_else(|| choices.lists().first()) else {
        hide(ctx);
        return;
    };
    let has_search = list.values.len() > MAX_ROWS;
    if list.field != open.field || !has_search {
        open.field = list.field;
        open.query.clear();
    }
    open.find(list, lists);
    let own = tools::on_filter(page);
    let shown = Shown {
        choices,
        lists,
        list,
        chips: page.derived.chips(),
        filter: page.filter,
        palette: theme::palette(ctx),
        has_search,
        own: &own,
    };
    let frame = place(owner.rect, size(&shown, &open), ctx.content_rect());
    let mut drawn = Drawn::default();
    Area::new(id()).order(Order::Foreground).fixed_pos(frame.min).show(ctx, |ui| {
        ui.multiply_opacity(motion::progress(ctx, id().with("reveal"), true, motion::REVEAL));
        let (frame, _) = ui.allocate_exact_size(frame.size(), Sense::hover());
        ui.painter().add(style::popup_shape(&shown.palette, frame));
        fields(ui, frame, &shown, &mut open, &mut drawn);
        values(ui, frame, &shown, &mut open, &mut drawn);
    });
    let act = drawn.act.take().or_else(|| keys(ctx, &shown, &mut open, &drawn));
    let closed_outside = pointer::closes_popup(ctx, frame, Some(owner.rect));
    let escaped = ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape));
    if closed_outside || escaped {
        hide(ctx);
        if escaped {
            owner.request_focus();
        }
        return;
    }
    let is_long =
        |field: Field| choices.list(field).is_some_and(|list| list.values.len() > MAX_ROWS);
    match act {
        Some(Act::Open(field)) => {
            open.focus = if is_long(field) {
                Some(Stop::Search)
            } else {
                focus::is_visible(ctx).then_some(Stop::Right(0))
            };
            open.field = field;
            open.query.clear();
        }
        Some(Act::Pick(pick)) if page.filter.holds(&pick) => page.filter.drop_field(pick.field()),
        Some(Act::Pick(pick)) => page.filter.pick(pick),
        Some(Act::Drop(field)) => page.filter.drop_field(field),
        Some(Act::Favourites) => page.filter.favourites = !page.filter.favourites,
        Some(Act::Clear) => page.filter.clear(),
        Some(Act::Added(index)) => {
            if let Some((added, _)) = own.get(index) {
                tools::run(page, added);
            }
            hide(ctx);
            return;
        }
        None => {}
    }
    page.state.filters.open = Some(open);
    // The wall and the lists follow the pick in this frame.
    page.derive();
}

/// The rows of what add-ons do with the filter.
fn foot(shown: &Shown<'_>) -> f32 {
    layout::float(shown.own.len()) * ROW
}

/// The popover's size from this frame's lists (module doc).
fn size(shown: &Shown<'_>, open: &Open) -> Vec2 {
    let fields = layout::float(shown.choices.lists().len() + 1) * ROW + RULE + ROW + foot(shown);
    let values = if shown.has_search {
        tokens::HEAD_CONTROL + SEARCH_GAP + layout::float(MAX_ROWS) * ROW
    } else {
        layout::float((open.found.len() + 1).min(MAX_ROWS)) * ROW
    };
    vec2(2.0 * PAD + FIELDS_WIDTH + RULE + VALUES_WIDTH, 2.0 * PAD + fields.max(values))
}

/// Below `owner` with their left edges aligned, above it when there is no room below; always
/// inside `window` less its margin.
fn place(owner: Rect, size: Vec2, window: Rect) -> Rect {
    let room = window.shrink(WINDOW_MARGIN);
    let below = owner.bottom() + OWNER_GAP;
    let y = if below + size.y <= room.bottom() { below } else { owner.top() - OWNER_GAP - size.y };
    let x = owner.left().min(room.right() - size.x).max(room.left());
    let y = y.min(room.bottom() - size.y).max(room.top());
    Rect::from_min_size(pos2(x, y), size)
}

/// The left pane: the fields, Favourites and Clear all.
fn fields(ui: &Ui, frame: Rect, shown: &Shown<'_>, open: &mut Open, drawn: &mut Drawn) {
    let (left, right) = (frame.left() + PAD, frame.left() + PAD + FIELDS_WIDTH);
    let row_at = |top: f32| Rect::from_min_max(pos2(left, top), pos2(right, top + ROW));
    let mut top = frame.top() + PAD;
    for list in shown.choices.lists() {
        let field = list.field;
        let value = shown.chips.iter().find(|chip| chip.field == field);
        let value = value.map_or("", |chip| chip.value.as_str());
        let is_open = field == open.field;
        let look = Look { label: &list.name, tail: Tail::Into(value), is_lit: is_open };
        let response = row(ui, (id().with(("field", field)), row_at(top)), &look, shown);
        response.widget_info(|| {
            let mut info = WidgetInfo::selected(Role::Button, true, is_open, &list.name);
            info.current_text_value = Some(value.to_owned());
            info
        });
        drawn.stop(open, &response, true);
        drawn.fields.push(field);
        if response.clicked() {
            drawn.act = Some(Act::Open(field));
        }
        top += ROW;
    }
    let is_on = shown.filter.favourites;
    let words = Field::Favourites.label();
    let look = Look { label: words, tail: Tail::Check(is_on), is_lit: false };
    let response = row(ui, (id().with("favourites"), row_at(top)), &look, shown);
    response.widget_info(|| WidgetInfo::selected(Role::MenuItemCheckBox, true, is_on, words));
    drawn.stop(open, &response, true);
    if response.clicked() {
        drawn.act = Some(Act::Favourites);
    }
    let bottom = frame.bottom() - PAD - ROW;
    let own = bottom - foot(shown);
    let line = Stroke::new(1.0, shown.palette.line);
    ui.painter().hline(left..=right, own - RULE / 2.0, line);
    ui.painter().vline(right + RULE / 2.0, frame.top() + PAD..=frame.bottom() - PAD, line);
    for (index, (added, can)) in shown.own.iter().enumerate() {
        let rect = row_at(own + layout::float(index) * ROW);
        let words = added.contribution.title.as_str();
        let id = id().with(("own", index));
        if *can {
            let look = Look { label: words, tail: Tail::Check(false), is_lit: false };
            let response = row(ui, (id, rect), &look, shown);
            response.widget_info(|| WidgetInfo::labeled(Role::Button, true, words));
            drawn.stop(open, &response, true);
            if response.clicked() {
                drawn.act = Some(Act::Added(index));
            }
        } else {
            let response = ui.interact(rect, id, Sense::hover());
            response.widget_info(|| WidgetInfo::labeled(Role::Button, false, words));
            let ink = shown.palette.text_control.gamma_multiply(tokens::DISABLED_ALPHA);
            let words = text::line(ui, words, TypeRole::Body.font(), ink, f32::INFINITY);
            let at = pos2(rect.left() + ROW_PAD, rect.center().y - words.size().y / 2.0);
            ui.painter().galley(at, words, ink);
        }
    }
    clear_all(ui, row_at(bottom), shown, open, drawn);
}

/// Clear all, at the left pane's bottom; it rests while no filter is on.
fn clear_all(ui: &Ui, rect: Rect, shown: &Shown<'_>, open: &mut Open, drawn: &mut Drawn) {
    let is_enabled = shown.filter.is_scoped();
    let sense = if is_enabled { Sense::click() } else { Sense::hover() };
    let response = ui.interact(rect, id().with("clear"), sense);
    response.widget_info(|| {
        WidgetInfo::labeled(Role::Button, is_enabled, t!("filters.clear_all_name"))
    });
    lock_keys(ui, &response);
    let ink = shown.palette.text_control;
    let ink = if is_enabled { ink } else { ink.gamma_multiply(tokens::DISABLED_ALPHA) };
    if is_enabled {
        let fill = fill(&response, false, &shown.palette);
        ui.painter().rect_filled(rect, tokens::RADIUS_SMALL, fill);
    }
    let words = text::line(ui, t!("filters.clear_all"), TypeRole::Body.font(), ink, f32::INFINITY);
    let at = pos2(rect.left() + ROW_PAD, rect.center().y - words.size().y / 2.0);
    ui.painter().galley(at, words, ink);
    focus::ring_inside(ui, &response, rect, tokens::RADIUS_SMALL);
    if is_enabled {
        drawn.stop(open, &response, true);
    }
    if response.clicked() {
        drawn.act = Some(Act::Clear);
    }
}

/// The right pane: the search over a long list, then the open field's values.
fn values(ui: &mut Ui, frame: Rect, shown: &Shown<'_>, open: &mut Open, drawn: &mut Drawn) {
    let (left, right) = (frame.left() + PAD + FIELDS_WIDTH + RULE, frame.right() - PAD);
    let mut top = frame.top() + PAD;
    if shown.has_search {
        let rect = Rect::from_min_max(pos2(left, top), pos2(right, top + tokens::HEAD_CONTROL));
        let response = ui_widgets::within(ui, rect, |ui| {
            let look = (t!("filters.find"), SearchLook::Header);
            field::search_field(ui, &mut open.query, look, rect.width())
        });
        if open.focus == Some(Stop::Search) {
            response.request_focus();
            open.focus = None;
        }
        drawn.search = Some(response.id);
        drawn.has_search_left = response.lost_focus();
        top = rect.bottom() + SEARCH_GAP;
        open.find(shown.list, shown.lists);
    }
    let pane = Rect::from_min_max(pos2(left, top), pos2(right, frame.bottom() - PAD));
    ui_widgets::within(ui, pane, |ui| {
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        let scroll = ScrollArea::vertical().id_salt(("library filter values", open.field));
        scroll.auto_shrink(false).show(ui, |ui| value_rows(ui, shown, open, drawn));
    });
}

fn value_rows(ui: &mut Ui, shown: &Shown<'_>, open: &mut Open, drawn: &mut Drawn) {
    let list = shown.list;
    let width = ui.available_width();
    let next = |ui: &mut Ui| ui.allocate_space(vec2(width, ROW)).1;
    if !open.is_searching() {
        let is_on = !shown.filter.is_set(list.field);
        let look = Look { label: &list.any, tail: Tail::Count(is_on, ""), is_lit: false };
        let rect = next(ui);
        let response = row(ui, (id().with("any"), rect), &look, shown);
        response
            .widget_info(|| WidgetInfo::selected(Role::MenuItemCheckBox, true, is_on, &list.any));
        drawn.stop(open, &response, false);
        if response.clicked() {
            drawn.act = Some(Act::Drop(list.field));
        }
    }
    let found = std::mem::take(&mut open.found);
    for (&place, choice) in found.iter().filter_map(|at| Some((at, list.values.get(*at)?))) {
        let is_on = shown.filter.holds(&choice.pick);
        let tail = Tail::Count(is_on, &choice.count_text);
        let look = Look { label: &choice.label, tail, is_lit: false };
        let rect = next(ui);
        let response = row(ui, (id().with(("value", place)), rect), &look, shown);
        response.widget_info(|| {
            // An add-on's line can end with words instead of a number.
            let is_words = choice.count == 0 && choice.count_text != "0";
            let count =
                if is_words { choice.count_text.clone() } else { words::clips(choice.count) };
            let name = format!("{}, {count}", choice.label);
            WidgetInfo::selected(Role::MenuItemCheckBox, true, is_on, name)
        });
        drawn.stop(open, &response, false);
        if response.clicked() {
            drawn.act = Some(Act::Pick(choice.pick.clone()));
        }
    }
    if found.is_empty() {
        let rect = next(ui);
        let ink = shown.palette.text_secondary;
        let words =
            text::line(ui, t!("filters.no_match"), TypeRole::Body.font(), ink, f32::INFINITY);
        let at = pos2(rect.left() + ROW_PAD, rect.center().y - words.size().y / 2.0);
        ui.painter().galley(at, words, ink);
    }
    open.found = found;
}

/// The arrow keys and the search's Enter (module doc, Keys).
fn keys(ctx: &Context, shown: &Shown<'_>, open: &mut Open, drawn: &Drawn) -> Option<Act> {
    // Enter in the search picks the first value it left; the field gives up the focus on Enter.
    let entered = drawn.has_search_left && ctx.input(|input| input.key_pressed(Key::Enter));
    if entered && open.is_searching() {
        open.focus = Some(Stop::Search);
        let first = open.found.first().and_then(|at| shown.list.values.get(*at));
        return first.map(|choice| Act::Pick(choice.pick.clone()));
    }
    let has_focus = |id: &Id| ctx.memory(|memory| memory.has_focus(*id));
    let (left, right) =
        (drawn.left.iter().position(has_focus), drawn.right.iter().position(has_focus));
    let in_search = drawn.search.as_ref().is_some_and(has_focus);
    if left.is_none() && right.is_none() && !in_search {
        return None;
    }
    let pressed = |key: Key| ctx.input_mut(|input| input.consume_key(Modifiers::NONE, key));
    let (down, up) = (pressed(Key::ArrowDown), pressed(Key::ArrowUp));
    let step =
        |at: usize, count: usize| if down { (at + 1) % count } else { (at + count - 1) % count };
    let before = open.focus;
    let mut act = None;
    if in_search {
        if down && !drawn.right.is_empty() {
            open.focus = Some(Stop::Right(0));
        }
    } else if let Some(at) = left {
        if down != up {
            open.focus = Some(Stop::Left(step(at, drawn.left.len())));
        }
        if pressed(Key::ArrowRight) {
            act = drawn.fields.get(at).copied().map(Act::Open);
            focus::use_keyboard(ctx);
        }
    } else if let Some(at) = right {
        if up && at == 0 && drawn.search.is_some() {
            open.focus = Some(Stop::Search);
        } else if down != up {
            open.focus = Some(Stop::Right(step(at, drawn.right.len())));
        }
        if pressed(Key::ArrowLeft) {
            open.focus = drawn.fields.iter().position(|field| *field == open.field).map(Stop::Left);
        }
    }
    if open.focus != before {
        focus::use_keyboard(ctx);
    }
    act
}

/// What a row shows after its label.
enum Tail<'a> {
    /// A value's row: the check before the label while chosen, and its clip count.
    Count(bool, &'a str),
    /// A field's row: its value and the caret into its list.
    Into(&'a str),
    /// An option that is on or off.
    Check(bool),
}

struct Look<'a> {
    label: &'a str,
    tail: Tail<'a>,
    /// The open field's row stays lit.
    is_lit: bool,
}

/// The popover moves between its rows and closes on Escape itself, as the menu does.
fn lock_keys(ui: &Ui, response: &Response) {
    if response.has_focus() {
        let filter = EventFilter {
            vertical_arrows: true,
            horizontal_arrows: true,
            escape: true,
            ..EventFilter::default()
        };
        ui.memory_mut(|memory| memory.set_focus_lock_filter(response.id, filter));
    }
}

fn fill(response: &Response, is_lit: bool, palette: &Palette) -> Color32 {
    let lit = response.enabled() && (is_lit || response.hovered() || response.has_focus());
    match (response.is_pointer_button_down_on(), lit) {
        (true, _) => palette.raise.blend(palette.pressed),
        (false, true) => palette.raise,
        (false, false) => Color32::TRANSPARENT,
    }
}

/// Paints `words` in the small type ending at `right` on the row's `middle`, at most `room`
/// wide; where the row's label may end then.
fn trailing(ui: &Ui, (words, ink): (&str, Color32), (right, middle): (f32, f32), room: f32) -> f32 {
    if words.is_empty() {
        return right;
    }
    let galley = text::line(ui, words, TypeRole::Small.font(), ink, room);
    let left = right - galley.size().x;
    ui.painter().galley(pos2(left, middle - galley.size().y / 2.0), galley, ink);
    left - PART_GAP
}

/// One row in the menu's look; a label that does not fit ends in an ellipsis and says itself
/// under the pointer.
fn row(ui: &Ui, (id, rect): (Id, Rect), look: &Look<'_>, shown: &Shown<'_>) -> Response {
    let palette = &shown.palette;
    let response = ui.interact(rect, id, Sense::click());
    lock_keys(ui, &response);
    if !ui.is_rect_visible(rect) {
        return response;
    }
    ui.painter().rect_filled(rect, tokens::RADIUS_SMALL, fill(&response, look.is_lit, palette));
    let is_lit = look.is_lit || response.hovered() || response.has_focus();
    let (mut left, mut right) = (rect.left() + ROW_PAD, rect.right() - ROW_PAD);
    let middle = rect.center().y;
    let check = |ui: &Ui, x: f32| {
        glyph::paint(ui, icons::CHECK, pos2(x, middle), icons::SIZE, palette.text_control);
    };
    match look.tail {
        Tail::Count(is_on, count) => {
            if is_on {
                check(ui, left + icons::SIZE / 2.0);
            }
            left += icons::SIZE + PART_GAP;
            // The faint count reads on the popover's fill, not on the lit row's (palette doc).
            let ink = if is_lit { palette.text_secondary } else { palette.text_faint };
            right = trailing(ui, (count, ink), (right, middle), f32::INFINITY);
        }
        Tail::Into(value) => {
            let caret = pos2(right - tokens::ICON_SMALL / 2.0, middle);
            glyph::paint(ui, icons::CARET_RIGHT, caret, tokens::ICON_SMALL, palette.text_secondary);
            right -= tokens::ICON_SMALL + tokens::SPACE_S;
            let room = (right - left) * VALUE_SHARE;
            right = trailing(ui, (value, palette.text_secondary), (right, middle), room);
        }
        Tail::Check(is_on) => {
            if is_on {
                check(ui, right - icons::SIZE / 2.0);
            }
            right -= icons::SIZE + PART_GAP;
        }
    }
    let ink = palette.text_control;
    let label = text::line(ui, look.label, TypeRole::Body.font(), ink, (right - left).max(0.0));
    let is_cut = label.elided;
    ui.painter().galley(pos2(left, middle - label.size().y / 2.0), label, ink);
    focus::ring_inside(ui, &response, rect, tokens::RADIUS_SMALL);
    if is_cut { response.on_hover_text(look.label) } else { response }
}
