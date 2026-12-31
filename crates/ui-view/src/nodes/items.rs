//! Lines of a list or a tree: a caret where there is something to fold, an icon, the name, a count
//! at the end, whose place the line's tools take while the pointer or the keyboard is on it.
//!
//! - **A click** does what the add-on says; a line that does nothing folds and unfolds. A double
//!   click or F2 opens the name for typing: Enter or leaving keeps it, Escape puts it back. A name
//!   the add-on refuses stays in its field.
//! - **A line with a key is the same line wherever it stands**: it keeps its fold, its focus and what
//!   is typed over it when it moves into another one.
//! - **Keys on a line**: Up and Down move between the lines, Left folds or goes to the line it is
//!   in, Right unfolds or goes to the first below it, Enter and Space click, F2 renames. Where
//!   lines have an order, Alt with the arrows moves the line: up and down past its neighbour,
//!   right into the line above, left behind the line it is in.
//! - What is folded stays folded for as long as the app runs.

mod keys;
mod naming;

use backspin_contract::view::{Kind, Node, On, Value};
use bsp_i18n::t;
use bsp_view::{Id, id_of, takes_click, tool_id};
use egui::accesskit::Role;
use egui::{Color32, DragAndDrop, EventFilter, Rect, Response, Sense, Ui, WidgetInfo, pos2, vec2};
use ui_theme::text;
use ui_theme::theme::icons;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_widgets::controls::menu;
use ui_widgets::{elide, focus, glyph};

pub(crate) use self::keys::keys;
use self::naming::Naming;
use crate::controls::{self, menus};
use crate::look;
use crate::painter::Drawer;
use crate::stage::{area, eid};

/// A line's height.
pub(crate) const ROW: f32 = 34.0;
/// The step of a level, the middles of the caret and the icon, the starts of the name behind an
/// icon and without one, and what a tree without anything to fold leaves out before them.
const INDENT: f32 = 16.0;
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
    /// `None` for the app's own ([`super::shelf`]).
    node: Option<&'d Node>,
    id: Id,
    level: usize,
    is_open: bool,
    has_lines: bool,
}

impl Line<'_> {
    /// The app's own line over the others.
    pub fn everything(id: Id) -> Self {
        Self { node: None, id, level: 0, is_open: false, has_lines: false }
    }
}

/// What has the keyboard while the line `id` has it.
pub(crate) fn focus_id(id: Id) -> egui::Id {
    eid(id.with("line"))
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

fn has_lines(node: &Node) -> bool {
    node.children.iter().any(|child| !child.kind.is_nothing())
}

fn is_naming_below(node: &Node) -> bool {
    node.children.iter().any(|child| child.look.is_renaming || is_naming_below(child))
}

fn open_id(id: Id) -> egui::Id {
    eid(id.with("open"))
}

fn is_open(ui: &Ui, node: &Node, id: Id) -> bool {
    has_lines(node)
        && (ui.data(|data| data.get_temp::<bool>(open_id(id))).unwrap_or(!own(node).starts_closed)
            || is_naming_below(node))
}

/// Whether `node` is a line whose parts are folded away.
pub(crate) fn is_folded(d: &Drawer<'_, '_>, ui: &Ui, node: &Node, id: Id) -> bool {
    matches!(node.kind, Kind::Item { .. }) && !is_open(ui, node, line_id(d, node, id))
}

fn set_open(ui: &Ui, id: Id, is_open: bool) {
    ui.data_mut(|data| data.insert_temp(open_id(id), is_open));
}

/// What the state of a line hangs on (module doc).
fn line_id(d: &Drawer<'_, '_>, node: &Node, id: Id) -> Id {
    if node.key.is_empty() { id } else { id_of(node, d.stage.id.with("lines"), || id) }
}

/// Puts the keyboard on the line `id` when it is drawn next.
fn focus_line(ui: &Ui, id: Id) {
    ui.memory_mut(|memory| memory.request_focus(focus_id(id)));
}

/// Where a name starts from the line's left at the top level.
const fn name_x(has_icon: bool, has_carets: bool) -> f32 {
    let own = if has_icon { NAME_X } else { PLAIN_NAME_X };
    if has_carets { own } else { own - NO_CARET }
}

pub(crate) fn wide(d: &Drawer<'_, '_>, ui: &Ui, node: &Node) -> f32 {
    let own = own(node);
    let end = elide::width(ui, own.trailing, TypeRole::Small.font());
    let name = elide::width(ui, own.label, TypeRole::Field.font());
    name_x(own.icon.is_some(), d.has_carets) + name + tokens::SPACE_S + end + END
}

pub(crate) fn high<'d>(d: &mut Drawer<'d, '_>, ui: &Ui, node: &'d Node, id: Id, width: f32) -> f32 {
    let id = line_id(d, node, id);
    if is_open(ui, node, id) { ROW + d.stacked(ui, node, id, width) } else { ROW }
}

pub(crate) fn draw<'d>(d: &mut Drawer<'d, '_>, ui: &mut Ui, node: &'d Node, id: Id, rect: Rect) {
    let id = line_id(d, node, id);
    let line = Rect::from_min_size(rect.min, vec2(rect.width(), ROW));
    let is_open = is_open(ui, node, id);
    if is_open && is_naming_below(node) {
        // What was opened for a name stays open after it.
        set_open(ui, id, true);
    }
    draw_line(d, ui, node, id, (line, is_open));
    if is_open {
        d.stage.level += 1;
        d.column(ui, node, id, area(rect.with_min_y(line.bottom())));
        d.stage.level -= 1;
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
    if node.look.drags.is_some() || node.look.clip.is_some() {
        sense |= Sense::drag();
    }
    let response = ui.interact(rect, focus_id(id), sense);
    let is_selected = d.is_lit(node);
    let naming = naming::naming(d, ui, node, id);
    let label = match &naming {
        Some(Naming { text, sent: Some(_), .. }) => text.trim(),
        _ => own.label,
    };
    let naming = naming.as_ref().filter(|naming| naming.sent.is_none()).cloned();
    let name = if node.look.name.is_empty() || label != own.label {
        spoken(label, own.trailing)
    } else {
        node.look.name.clone()
    };
    describe(d, ui, &response, &name, (is_selected, has_lines.then_some(is_open)));
    d.stage.lines.push(Line { node: Some(node), id, level: d.stage.level, is_open, has_lines });
    lock_arrows(ui, &response);
    let is_under = is_under_pointer(ui, rect);
    let is_lit = is_under
        || response.has_focus()
        || is_tool_open(ui, id)
        || (!node.look.menu.is_empty() && menu::is_open(ui, &response));
    let has_tools = is_lit && naming.is_none() && !node.tools.is_empty() && ui.is_enabled();
    #[expect(clippy::cast_precision_loss, reason = "a tree's depth")]
    let indent = INDENT * d.stage.level as f32;
    let name_left = rect.left() + indent + name_x(own.icon.is_some(), d.has_carets);
    paint_plate(d, ui, &response, (is_selected, is_under));
    if has_lines {
        caret(d, ui, id, rect.left() + indent + CARET_X, (rect, is_open));
    }
    if let Some(icon) = own.icon {
        let left = if d.has_carets { ICON_X } else { ICON_X - NO_CARET };
        let ink =
            look::tone(node.look.tone, &d.stage.palette).unwrap_or(d.stage.palette.text_secondary);
        glyph::paint(ui, icon, pos2(rect.left() + indent + left, rect.center().y), ICON, ink);
    }
    let right = if has_tools {
        tools(d, ui, node, id, &response)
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
        naming::type_name(d, ui, node, id, (naming, place));
    } else {
        let ink = match (node.look.is_muted, is_selected) {
            (true, _) => d.stage.palette.text_secondary,
            (false, true) => d.stage.palette.text_strong,
            (false, false) => d.stage.palette.text_primary,
        };
        let is_cut = paint_name(ui, label, ink, (name_left, right), rect);
        if is_cut && node.look.hint.is_empty() {
            response.clone().on_hover_text(label);
        }
    }
    focus::ring_inside(ui, &response, rect, tokens::RADIUS_SMALL);
    touched(d, ui, node, id, (&response, is_open, has_lines));
    let own = d.stage.knows(response.id);
    d.keyed(node, own);
    let look = &node.look;
    d.offered(ui, node, id, area(response.rect));
    controls::attend(&mut d.stage, ui, (look, &look.hint), response, false);
}

/// Paints a line's name from `left` to a little before `right`; whether it was cut.
fn paint_name(ui: &Ui, words: &str, ink: Color32, (left, right): (f32, f32), rect: Rect) -> bool {
    let room = (right - tokens::SPACE_S - left).max(0.0);
    let name = text::line(ui, words, TypeRole::Field.font(), ink, room);
    let is_cut = name.elided;
    let at = pos2(left, rect.center().y - name.size().y / 2.0);
    ui.painter().galley(at, name, ink);
    is_cut
}

/// What a line of the app's own shows.
pub(crate) struct Row<'a> {
    pub label: &'a str,
    pub trailing: &'a str,
    pub is_selected: bool,
}

/// Draws a line of the app's own over the add-on's, its words `left` from its edge.
pub(crate) fn plain_row(
    d: &Drawer<'_, '_>,
    ui: &Ui,
    response: &Response,
    own: &Row<'_>,
    left: f32,
) {
    let rect = response.rect;
    lock_arrows(ui, response);
    paint_plate(d, ui, response, (own.is_selected, is_under_pointer(ui, rect)));
    let right = trailing(d, ui, own.trailing, rect);
    let ink =
        if own.is_selected { d.stage.palette.text_strong } else { d.stage.palette.text_primary };
    let is_cut = paint_name(ui, own.label, ink, (rect.left() + left, right), rect);
    focus::ring_inside(ui, response, rect, tokens::RADIUS_SMALL);
    if is_cut {
        response.clone().on_hover_text(own.label);
    }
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
        naming::start(ui, id, own(node).label);
    } else if response.double_clicked() && d.act(node, On::Open, Value::None) {
    } else if response.clicked() {
        if takes_click(node) {
            controls::clicked(d, ui, node, response);
        } else if has_lines {
            set_open(ui, id, !is_open);
        }
    }
}

fn describe(
    d: &Drawer<'_, '_>,
    ui: &Ui,
    response: &Response,
    name: &str,
    (is_selected, is_open): (bool, Option<bool>),
) {
    response.widget_info(|| {
        WidgetInfo::selected(Role::TreeItem, response.enabled(), is_selected, name)
    });
    let level = d.stage.level + 1;
    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_level(level);
        node.set_selected(is_selected);
        if let Some(is_open) = is_open {
            node.set_expanded(is_open);
        }
    });
}

/// What a screen reader says of a line that has no name for it.
fn spoken(label: &str, trailing: &str) -> String {
    if trailing.is_empty() { label.to_owned() } else { format!("{label}, {trailing}") }
}

/// Whether the pointer is on a line and carries nothing: a drag lights only where it would land.
fn is_under_pointer(ui: &Ui, rect: Rect) -> bool {
    ui.rect_contains_pointer(rect) && !DragAndDrop::has_any_payload(ui.ctx())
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

fn paint_plate(
    d: &Drawer<'_, '_>,
    ui: &Ui,
    response: &Response,
    (is_selected, is_under): (bool, bool),
) {
    let fill = if is_selected {
        d.stage.palette.raise
    } else if response.enabled() && is_under {
        d.stage.palette.hover
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect_filled(response.rect, tokens::RADIUS_SMALL, fill);
}

fn caret(d: &Drawer<'_, '_>, ui: &Ui, id: Id, x: f32, (rect, is_open): (Rect, bool)) {
    let at = pos2(x, rect.center().y);
    let hit = Rect::from_center_size(at, vec2(INDENT, ROW));
    let toggle = ui.interact(hit, eid(id.with("caret")), Sense::CLICK);
    let name = if is_open { t!("item.fold") } else { t!("item.unfold") };
    toggle.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
    let icon = if is_open { icons::CARET_DOWN } else { icons::CARET_RIGHT };
    glyph::paint(ui, icon, at, tokens::ICON_SMALL, d.stage.palette.text_secondary);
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
    let ink = d.stage.palette.text_secondary;
    let galley = text::line(ui, words, TypeRole::Small.font(), ink, rect.width() / 2.0);
    let left = right - galley.size().x;
    ui.painter().galley(pos2(left, rect.center().y - galley.size().y / 2.0), galley, ink);
    left
}

fn is_tool_open(ui: &Ui, id: Id) -> bool {
    ui.data(|data| data.get_temp::<bool>(eid(id.with("tool open")))).unwrap_or(false)
}

/// The tools of a lit line from its end, small squares that take no Tab stop: the line's menu and
/// keys reach what they do. A menu without entries opens the line's own. Where they start.
fn tools<'d>(d: &mut Drawer<'d, '_>, ui: &mut Ui, node: &'d Node, id: Id, line: &Response) -> f32 {
    let rect = line.rect;
    let mut right = rect.right() - tokens::SPACE_XS;
    let mut is_open = false;
    for (at, tool) in node.tools.iter().enumerate().rev() {
        let tool_id = tool_id(id, tool, at);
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
            let width = d.wide(ui, tool, tool_id);
            let height = d.high(ui, tool, tool_id, width).min(ROW);
            let at = pos2(right - width, rect.center().y - height / 2.0);
            d.draw(ui, tool, tool_id, area(Rect::from_min_size(at, vec2(width, height))));
            right -= width + tokens::SPACE_XS;
            continue;
        };
        let place =
            Rect::from_center_size(pos2(right - TOOL / 2.0, rect.center().y), vec2(TOOL, TOOL));
        let response = small_tool(d, ui, (tool_id, place), icon, tool);
        if let Kind::Menu { entries, .. } = &tool.kind {
            let owner = if entries.is_empty() { line } else { &response };
            if response.clicked() {
                menu::toggle_below(ui, owner);
            }
            if !entries.is_empty() {
                menus::show(&mut d.stage, ui, owner, entries);
                is_open |= menu::is_open(ui, owner);
            }
        } else if response.clicked() {
            controls::clicked(d, ui, tool, &response);
        }
        right -= TOOL;
    }
    ui.data_mut(|data| data.insert_temp(eid(id.with("tool open")), is_open));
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
    let response = ui.interact(rect, eid(id), Sense::CLICK);
    response.widget_info(|| WidgetInfo::labeled(Role::Button, response.enabled(), hint));
    if response.hovered() {
        ui.painter().rect_filled(rect, tokens::RADIUS_SMALL, d.stage.palette.pressed);
    }
    glyph::paint(ui, icon, rect.center(), tokens::ICON_SMALL, d.stage.palette.text_control);
    if hint.is_empty() { response } else { response.on_hover_text(hint) }
}
