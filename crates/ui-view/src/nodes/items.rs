//! Lines of a list or a tree: a caret where there is something to fold, an icon, the name, a count
//! at the end, whose place the line's tools take while the pointer or the keyboard is on it.
//!
//! - **A click** does what the add-on says; a line that does nothing folds and unfolds. A double
//!   click or F2 opens the name for typing: Enter or leaving keeps it, Escape puts it back.
//! - **Keys on a line**: Up and Down move between the lines, Left folds or goes to the line it is
//!   in, Right unfolds or goes to the first below it, Enter and Space click, F2 renames. Where
//!   lines have an order, Alt with the arrows moves the line: up and down past its neighbour,
//!   right into the line above, left behind the line it is in.
//! - What is folded stays folded for as long as the app runs.

use backspin_contract::view::{Drop, Kind, Node, On, Spot, Value};
use bsp_i18n::t;
use egui::accesskit::Role;
use egui::text::{CCursor, CCursorRange};
use egui::{
    Color32, EventFilter, Id, Key, Modifiers, Rect, Response, Sense, TextEdit, Ui, WidgetInfo,
    pos2, vec2,
};
use ui_theme::text;
use ui_theme::theme::icons;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_widgets::controls::{field, menu};
use ui_widgets::{elide, focus, glyph};

use crate::controls::{self, menus, state};
use crate::painter::Drawer;
use crate::{layout, look};

/// A line's height.
pub(crate) const ROW: f32 = 34.0;
/// The step of a level (a caret stands under the icon above it), the middles of the caret and the icon, the starts of the name behind an
/// icon and without one, and what a tree without anything to fold leaves out before them.
const INDENT: f32 = ICON_X - CARET_X;
const CARET_X: f32 = 12.0;
const ICON_X: f32 = 33.0;
const NAME_X: f32 = 47.0;
const PLAIN_NAME_X: f32 = 26.0;
const NO_CARET: f32 = 16.0;
const ICON: f32 = tokens::GAP_14;
/// The room at a line's end, and a tool's square.
const END: f32 = tokens::GAP_10;
const TOOL: f32 = 24.0;

/// A line as the keyboard sees it.
pub(crate) struct Line<'d> {
    node: &'d Node,
    id: Id,
    level: usize,
    is_open: bool,
    has_lines: bool,
}

/// What a user types over a line's name.
#[derive(Clone, Debug)]
struct Naming {
    text: String,
    is_new: bool,
    /// `Places::answers` when the name was sent while the add-on asks for one: it was refused when
    /// the field still stands after the next answer.
    sent: Option<u64>,
}

struct Own<'d> {
    label: &'d str,
    icon: Option<icons::Icon>,
    trailing: &'d str,
    starts_closed: bool,
}

fn own(node: &Node) -> Own<'_> {
    let Kind::Item { label, icon, trailing, starts_closed } = &node.kind else {
        return Own { label: "", icon: None, trailing: "", starts_closed: false };
    };
    let icon = icon.as_ref().map(look::icon);
    Own { label, icon, trailing, starts_closed: *starts_closed }
}

const fn is_item(node: &Node) -> bool {
    matches!(node.kind, Kind::Item { .. })
}

fn has_lines(node: &Node) -> bool {
    node.children.iter().any(|child| child.kind != Kind::Nothing)
}

/// Whether one of the lines in `parent` has something to fold.
pub(crate) fn has_carets(parent: &Node) -> bool {
    parent.children.iter().any(|child| is_item(child) && has_lines(child))
}

fn is_naming_below(node: &Node) -> bool {
    node.children.iter().any(|child| child.look.is_renaming || is_naming_below(child))
}

fn open_id(id: Id) -> Id {
    id.with("open")
}

fn is_open(ui: &Ui, node: &Node, id: Id) -> bool {
    has_lines(node)
        && (ui.data(|data| data.get_temp::<bool>(open_id(id))).unwrap_or(!own(node).starts_closed)
            || is_naming_below(node))
}

fn set_open(ui: &Ui, id: Id, is_open: bool) {
    ui.data_mut(|data| data.insert_temp(open_id(id), is_open));
}

/// Where a name starts from the line's left at the top level.
const fn name_x(has_icon: bool, has_carets: bool) -> f32 {
    let own = if has_icon { NAME_X } else { PLAIN_NAME_X };
    if has_carets { own } else { own - NO_CARET }
}

pub(crate) fn wide(d: &Drawer<'_, '_>, ui: &Ui, node: &Node, _: Id) -> f32 {
    let own = own(node);
    let end = elide::width(ui, own.trailing, TypeRole::Small.font());
    let name = elide::width(ui, own.label, TypeRole::Field.font());
    name_x(own.icon.is_some(), d.has_carets) + name + tokens::SPACE_S + end + END
}

pub(crate) fn high<'d>(d: &mut Drawer<'d, '_>, ui: &Ui, node: &'d Node, id: Id, width: f32) -> f32 {
    if is_open(ui, node, id) { ROW + layout::stacked(d, ui, node, id, width) } else { ROW }
}

pub(crate) fn draw<'d>(d: &mut Drawer<'d, '_>, ui: &mut Ui, node: &'d Node, id: Id, rect: Rect) {
    let line = Rect::from_min_size(rect.min, vec2(rect.width(), ROW));
    let is_open = is_open(ui, node, id);
    draw_line(d, ui, node, id, (line, is_open));
    if is_open {
        d.level += 1;
        layout::column(d, ui, node, id, rect.with_min_y(line.bottom()));
        d.level -= 1;
    }
}

fn draw_line<'d>(
    d: &mut Drawer<'d, '_>,
    ui: &mut Ui,
    node: &'d Node,
    id: Id,
    (rect, is_open): (Rect, bool),
) {
    let own = own(node);
    let has_lines = has_lines(node);
    let mut sense = Sense::click();
    if node.look.drags.is_some() {
        sense |= Sense::drag();
    }
    let response = ui.interact(rect, id.with("line"), sense);
    let is_selected = node.look.is_selected || d.is_on_wall(node);
    let label = state::shown(ui, id, &own.label.to_owned(), d.answers);
    describe(d, ui, &response, (&label, own.trailing), (is_selected, has_lines.then_some(is_open)));
    d.lines.push(Line { node, id, level: d.level, is_open, has_lines });
    lock_arrows(ui, &response);
    let naming = naming(d, ui, node, id, &label);
    let is_lit = ui.rect_contains_pointer(rect) || response.has_focus() || is_tool_open(ui, id);
    let has_tools = is_lit && naming.is_none() && !node.tools.is_empty() && ui.is_enabled();
    #[expect(clippy::cast_precision_loss, reason = "a tree's depth")]
    let indent = INDENT * d.level as f32;
    let name_left = rect.left() + indent + name_x(own.icon.is_some(), d.has_carets);
    paint_plate(d, ui, &response, is_selected);
    if has_lines {
        caret(d, ui, id, rect.left() + indent + CARET_X, (rect, is_open));
    }
    if let Some(icon) = own.icon {
        let left = if d.has_carets { ICON_X } else { ICON_X - NO_CARET };
        let ink = look::tone(node.look.tone, &d.palette).unwrap_or(d.palette.text_secondary);
        glyph::paint(ui, icon, pos2(rect.left() + indent + left, rect.center().y), ICON, ink);
    }
    let right = if has_tools {
        tools(d, ui, node, id, rect)
    } else if naming.is_none() {
        trailing(d, ui, own.trailing, rect)
    } else {
        rect.right() - END
    };
    if let Some(naming) = naming {
        let place = Rect::from_min_max(
            pos2(name_left - tokens::GAP_6, rect.top() + 3.0),
            pos2(rect.right() - tokens::SPACE_2XS, rect.bottom() - 3.0),
        );
        type_name(d, ui, node, id, (naming, place));
    } else {
        let room = (right - tokens::SPACE_S - name_left).max(0.0);
        let ink =
            if node.look.is_muted { d.palette.text_secondary } else { d.palette.text_primary };
        let name = text::line(ui, &label, TypeRole::Field.font(), ink, room);
        let is_cut = name.elided;
        let at = pos2(name_left, rect.center().y - name.size().y / 2.0);
        ui.painter().galley(at, name, ink);
        if is_cut && node.look.hint.is_empty() {
            response.clone().on_hover_text(&label);
        }
    }
    focus::ring_inside(ui, &response, rect, tokens::RADIUS_SMALL);
    touched(d, ui, node, id, (&response, is_open, has_lines));
    controls::attend(d, ui, node, response, false);
}

/// What the pointer did on a line.
fn touched<'d>(
    d: &mut Drawer<'d, '_>,
    ui: &Ui,
    node: &'d Node,
    id: Id,
    (response, is_open, has_lines): (&Response, bool, bool),
) {
    if response.double_clicked() && node.action(On::Rename).is_some() {
        start_naming(ui, id, own(node).label);
    } else if response.double_clicked() && d.act(node, On::Open, Value::None) {
    } else if response.clicked() {
        if controls::takes_click(node) {
            controls::clicked(d, node, response);
        } else if has_lines {
            set_open(ui, id, !is_open);
        }
    }
}

fn describe(
    d: &Drawer<'_, '_>,
    ui: &Ui,
    response: &Response,
    (label, trailing): (&str, &str),
    (is_selected, is_open): (bool, Option<bool>),
) {
    response.widget_info(|| {
        let name =
            if trailing.is_empty() { label.to_owned() } else { format!("{label}, {trailing}") };
        WidgetInfo::selected(Role::TreeItem, response.enabled(), is_selected, name)
    });
    let level = d.level + 1;
    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_level(level);
        node.set_selected(is_selected);
        if let Some(is_open) = is_open {
            node.set_expanded(is_open);
        }
    });
}

/// The arrows are the tree's while one of its lines has the focus.
fn lock_arrows(ui: &Ui, response: &Response) {
    if response.has_focus() {
        let filter = EventFilter {
            vertical_arrows: true,
            horizontal_arrows: true,
            ..EventFilter::default()
        };
        ui.memory_mut(|memory| memory.set_focus_lock_filter(response.id, filter));
    }
}

fn paint_plate(d: &Drawer<'_, '_>, ui: &Ui, response: &Response, is_selected: bool) {
    let fill = if is_selected {
        d.palette.raise
    } else if response.enabled() && ui.rect_contains_pointer(response.rect) {
        d.palette.hover
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect_filled(response.rect, tokens::RADIUS_SMALL, fill);
}

fn caret(d: &Drawer<'_, '_>, ui: &Ui, id: Id, x: f32, (rect, is_open): (Rect, bool)) {
    let at = pos2(x, rect.center().y);
    let hit = Rect::from_center_size(at, vec2(INDENT, ROW));
    let toggle = ui.interact(hit, id.with("caret"), Sense::CLICK);
    let name = if is_open { t!("item.fold") } else { t!("item.unfold") };
    toggle.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
    let icon = if is_open { icons::CARET_DOWN } else { icons::CARET_RIGHT };
    glyph::paint(ui, icon, at, tokens::ICON_SMALL, d.palette.text_secondary);
    if toggle.clicked() {
        set_open(ui, id, !is_open);
    }
}

/// The count at the end of a line; where it starts.
fn trailing(d: &Drawer<'_, '_>, ui: &Ui, words: &str, rect: Rect) -> f32 {
    let right = rect.right() - END;
    if words.is_empty() {
        return right;
    }
    let ink = d.palette.text_secondary;
    let galley = text::line(ui, words, TypeRole::Small.font(), ink, rect.width() / 2.0);
    let left = right - galley.size().x;
    ui.painter().galley(pos2(left, rect.center().y - galley.size().y / 2.0), galley, ink);
    left
}

fn is_tool_open(ui: &Ui, id: Id) -> bool {
    ui.data(|data| data.get_temp::<bool>(id.with("tool open"))).unwrap_or(false)
}

/// The tools of a lit line from its end, small squares that take no Tab stop: the line's menu and
/// keys reach what they do. Where they start.
fn tools<'d>(d: &mut Drawer<'d, '_>, ui: &mut Ui, node: &'d Node, id: Id, rect: Rect) -> f32 {
    let mut right = rect.right() - tokens::SPACE_XS;
    let mut is_open = false;
    for (at, tool) in node.tools.iter().enumerate().rev() {
        let tool_id = id.with(("tool", at));
        let icon = match &tool.kind {
            Kind::Button { label, icon: Some(icon), .. }
            | Kind::Menu { label, icon: Some(icon), .. }
                if label.is_empty() =>
            {
                Some(look::icon(icon))
            }
            Kind::Menu { label, icon: None, .. } if label.is_empty() => Some(icons::DOTS_THREE),
            _ => None,
        };
        let Some(icon) = icon else {
            let width = layout::wide(d, ui, tool, tool_id);
            let height = layout::high(d, ui, tool, tool_id, width).min(ROW);
            let at = pos2(right - width, rect.center().y - height / 2.0);
            layout::draw(d, ui, tool, tool_id, Rect::from_min_size(at, vec2(width, height)));
            right -= width + tokens::SPACE_XS;
            continue;
        };
        let place =
            Rect::from_center_size(pos2(right - TOOL / 2.0, rect.center().y), vec2(TOOL, TOOL));
        let response = small_tool(d, ui, (tool_id, place), icon, tool);
        if let Kind::Menu { entries, .. } = &tool.kind {
            if response.clicked() {
                menu::toggle_below(ui, &response);
            }
            menus::show(d, ui, &response, entries);
            is_open |= menu::is_open(ui, &response);
        } else if response.clicked() {
            controls::clicked(d, tool, &response);
        }
        right -= TOOL;
    }
    ui.data_mut(|data| data.insert_temp(id.with("tool open"), is_open));
    right
}

/// A small icon in a square that takes a click and no Tab stop.
pub(crate) fn small_tool(
    d: &Drawer<'_, '_>,
    ui: &Ui,
    (id, rect): (Id, Rect),
    icon: icons::Icon,
    tool: &Node,
) -> Response {
    let hint = &tool.look.hint;
    let response = ui.interact(rect, id, Sense::CLICK);
    response.widget_info(|| WidgetInfo::labeled(Role::Button, response.enabled(), hint));
    if response.hovered() {
        ui.painter().rect_filled(rect, tokens::RADIUS_SMALL, d.palette.pressed);
    }
    glyph::paint(ui, icon, rect.center(), tokens::ICON_SMALL, d.palette.text_control);
    if hint.is_empty() { response } else { response.on_hover_text(hint) }
}

fn naming_id(id: Id) -> Id {
    id.with("naming")
}

fn start_naming(ui: &Ui, id: Id, label: &str) {
    let naming = Naming { text: label.to_owned(), is_new: true, sent: None };
    ui.data_mut(|data| data.insert_temp(naming_id(id), naming));
}

/// What is typed over the name of `node`, when it is: by the user's wish or the add-on's.
fn naming(d: &Drawer<'_, '_>, ui: &Ui, node: &Node, id: Id, label: &str) -> Option<Naming> {
    let known = ui.data(|data| data.get_temp::<Naming>(naming_id(id)));
    if let Some(mut naming) = known {
        if naming.sent.is_some() && !node.look.is_renaming {
            ui.data_mut(|data| data.remove::<Naming>(naming_id(id)));
            return None;
        }
        if naming.sent.is_some_and(|sent| sent < d.answers) {
            // The name was refused: the field takes the keyboard back.
            naming.is_new = true;
            naming.sent = None;
        }
        return Some(naming);
    }
    if !node.look.is_renaming {
        return None;
    }
    Some(Naming { text: label.to_owned(), is_new: true, sent: None })
}

/// The field over a line's name.
fn type_name(
    d: &Drawer<'_, '_>,
    ui: &mut Ui,
    node: &Node,
    id: Id,
    (mut naming, place): (Naming, Rect),
) {
    let words = (t!("item.name_hint"), t!("item.name"));
    let response = ui_widgets::within(ui, place, |ui| {
        field::text_field(ui, &mut naming.text, words, place.size())
    });
    if std::mem::take(&mut naming.is_new) {
        response.request_focus();
        response.scroll_to_me(None);
        select_all(ui, &response, naming.text.chars().count());
    }
    let mut is_done = false;
    if response.lost_focus() && naming.sent.is_none() {
        let theirs = own(node).label;
        let is_escaped = ui.input(|input| input.key_pressed(Key::Escape));
        let typed = if is_escaped { theirs } else { naming.text.trim() };
        let is_changed = typed != theirs;
        if is_changed || node.look.is_renaming {
            d.act(node, On::Rename, Value::Text(typed.to_owned()));
        }
        if node.look.is_renaming {
            naming.sent = Some(d.answers);
        } else {
            is_done = true;
            if is_changed {
                state::changed(ui, id, (&theirs.to_owned(), typed.to_owned()), d.answers);
            }
            ui.memory_mut(|memory| memory.request_focus(id.with("line")));
        }
    }
    ui.data_mut(|data| {
        if is_done {
            data.remove::<Naming>(naming_id(id));
        } else {
            data.insert_temp(naming_id(id), naming);
        }
    });
}

fn select_all(ui: &Ui, response: &Response, chars: usize) {
    let mut state = TextEdit::load_state(ui.ctx(), response.id).unwrap_or_default();
    let all = CCursorRange::two(CCursor::new(0), CCursor::new(chars));
    state.cursor.set_char_range(Some(all));
    state.store(ui.ctx(), response.id);
}

/// The keys of the line with the focus (module doc), once the whole view is drawn.
pub(crate) fn keys(d: &mut Drawer<'_, '_>, ui: &Ui) {
    if d.lines.is_empty() {
        return;
    }
    let focused = ui.memory(egui::Memory::focused);
    let Some(at) = d.lines.iter().position(|line| Some(line.id.with("line")) == focused) else {
        return;
    };
    let pressed =
        |modifiers: Modifiers, key: Key| ui.input_mut(|input| input.consume_key(modifiers, key));
    if move_line(d, at, &pressed) {
        return;
    }
    let Some(line) = d.lines.get(at) else { return };
    let mut next = None;
    if pressed(Modifiers::NONE, Key::ArrowDown) {
        next = Some(at + 1);
    }
    if pressed(Modifiers::NONE, Key::ArrowUp) {
        next = at.checked_sub(1);
    }
    if pressed(Modifiers::NONE, Key::ArrowLeft) {
        if line.has_lines && line.is_open {
            set_open(ui, line.id, false);
        } else {
            next = parent(&d.lines, at);
        }
    }
    if pressed(Modifiers::NONE, Key::ArrowRight) {
        if line.has_lines && !line.is_open {
            set_open(ui, line.id, true);
        } else if line.has_lines {
            next = Some(at + 1);
        }
    }
    if line.node.action(On::Rename).is_some() && pressed(Modifiers::NONE, Key::F2) {
        start_naming(ui, line.id, own(line.node).label);
    }
    if let Some(next) = next.and_then(|next| d.lines.get(next)) {
        let id = next.id.with("line");
        ui.memory_mut(|memory| memory.request_focus(id));
        if let Some(response) = ui.ctx().read_response(id) {
            response.scroll_to_me(None);
        }
        focus::use_keyboard(ui.ctx());
    }
}

/// The line that `at` is in.
fn parent(lines: &[Line<'_>], at: usize) -> Option<usize> {
    let level = lines.get(at)?.level;
    lines.get(..at)?.iter().rposition(|line| line.level < level)
}

/// The line before (`step` -1) or after `at` in the same one.
fn sibling(lines: &[Line<'_>], at: usize, is_before: bool) -> Option<usize> {
    let level = lines.get(at)?.level;
    if is_before {
        let before = lines.get(..at)?.iter().rposition(|line| line.level <= level)?;
        return (lines.get(before)?.level == level).then_some(before);
    }
    let after = at + 1 + lines.get(at + 1..)?.iter().position(|line| line.level <= level)?;
    (lines.get(after)?.level == level).then_some(after)
}

/// Alt and an arrow on the line `at`: the drop that does the same with the pointer.
fn move_line(d: &Drawer<'_, '_>, at: usize, pressed: &impl Fn(Modifiers, Key) -> bool) -> bool {
    let lines = &d.lines;
    let Some(item) = lines.get(at).and_then(|line| line.node.look.drags.as_ref()) else {
        return false;
    };
    let ways = [
        (Key::ArrowUp, sibling(lines, at, true), Spot::Before),
        (Key::ArrowDown, sibling(lines, at, false), Spot::After),
        (Key::ArrowRight, sibling(lines, at, true), Spot::On),
        (Key::ArrowLeft, parent(lines, at), Spot::After),
    ];
    for (key, to, spot) in ways {
        let Some(to) = to.and_then(|to| lines.get(to)) else { continue };
        let Some(takes) = &to.node.look.takes else { continue };
        let says = if spot == Spot::On { &takes.items } else { &takes.beside };
        let is_open = !says.is_empty() && !takes.refuses.contains(item);
        if is_open && pressed(Modifiers::ALT, key) {
            let drop = Drop { item: Some(item.clone()), spot, ..Drop::default() };
            d.act(to.node, On::Drop, Value::Drop(drop));
            return true;
        }
    }
    false
}
