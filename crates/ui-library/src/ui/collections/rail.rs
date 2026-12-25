//! The collections rail: "Collections" with New and Hide, All clips with the library's count, a
//! line, then the tree, each row with its caret, its mark (a stack, or a funnel for a collection
//! with rules), its name and its count with its sub-collections'.
//!
//! - **A click picks** the row's collection (the wall shows it); a double click or F2 renames
//!   it in place, where Enter or leaving keeps the name and Escape puts it back. A refused name
//!   says why in a toast and keeps the field.
//! - **Hover or focus shows the row's tools** in place of its count: New sub-collection and the
//!   menu (Rename, New sub-collection, Delete), which the right click opens too.
//! - **Keys on a row**: Up and Down move between the rows, Left folds or goes to the parent, Right
//!   unfolds or goes to the first child, Enter and Space pick, F2 renames, Delete asks to delete;
//!   Alt+Up and Alt+Down move the collection among its siblings, Alt+Left lifts it out of its
//!   parent, Alt+Right puts it into the sibling above.
//! - **Drops**: tiles' clips on a row are added to its collection, with Shift also taken out of the
//!   collection the wall shows; a row dropped on the upper or lower quarter of another goes before
//!   or after it, on its middle into it. Under the pointer a line says what the drop does, or why
//!   it cannot ("A collection cannot go inside itself…").
//!
//! The counts come from the page's collection index, counted once per change of the library or
//! the collections, never per frame (`crate::logic::collections::Index`).

use bsp_i18n::t;
use bsp_model::collection::{Collection, CollectionId};
use egui::accesskit::Role;
use egui::{
    Align2, Area, EventFilter, Id, Key, Modifiers, Order, Pos2, Rect, Response, ScrollArea, Sense,
    Stroke, Ui, Vec2, WidgetInfo, pos2, vec2,
};
use ui_theme::text;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, Palette, icons};
use ui_widgets::controls::buttons::Button;
use ui_widgets::controls::{field, menu};
use ui_widgets::{focus, glyph};

use super::{Dragged, ROW_PAD};
use crate::ui::{Page, View};

/// The head's height down to All clips' row, a row's height, the line under All clips with its room
/// (the head's words at 28, All clips at 49 to 83, the line at 90, the tree from 98).
const HEAD: f32 = 49.0;
const ROW: f32 = 34.0;
const LINE_ROOM: f32 = 15.0;
/// The rows' room at the rail's sides, the tree's step per level, the caret's and the mark's
/// centres and the name's start from a row's left (caret 22, mark 43, name 57 at the first level,
/// all 16 further per level).
const SIDE: f32 = 10.0;
const INDENT: f32 = 16.0;
const CARET_X: f32 = 12.0;
const MARK_X: f32 = 33.0;
const NAME_X: f32 = 47.0;
const MARK: f32 = 14.0;
/// A tool's square on a hovered row.
const TOOL: f32 = 24.0;

/// A row of the rail.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum RowKey {
    All,
    Collection(CollectionId),
}

/// What the rail keeps between frames.
#[derive(Default)]
pub(crate) struct RailState {
    renaming: Option<Renaming>,
    /// The row that takes the keyboard focus when it is drawn next.
    focus: Option<RowKey>,
}

struct Renaming {
    id: CollectionId,
    text: String,
    /// The field takes the focus and selects its words when drawn first.
    is_new: bool,
}

impl RailState {
    /// Puts the row of `id` into its rename with `name` in the field.
    pub fn rename(&mut self, id: CollectionId, name: &str) {
        self.renaming = Some(Renaming { id, text: name.to_owned(), is_new: true });
    }

    pub fn focus(&mut self, key: RowKey) {
        self.focus = Some(key);
    }
}

/// What the user did on the rail this frame.
enum Act {
    Pick(Option<CollectionId>),
    Fold(CollectionId),
    New(Option<CollectionId>),
    Rename(CollectionId),
    Delete(CollectionId),
    /// Move to (parent, place among its siblings without itself).
    Move(CollectionId, Option<CollectionId>, usize),
    AddClips(CollectionId, Vec<bsp_model::ids::ClipId>, bool),
    Hide,
}

/// One visible row: its collection, its depth and whether it has children.
struct Row {
    id: CollectionId,
    name: String,
    parent: Option<CollectionId>,
    has_rules: bool,
    depth: usize,
    has_children: bool,
}

fn row_id(key: RowKey) -> Id {
    Id::unique(("collections rail row", key))
}

/// The rail in `rect` (module doc).
pub(super) fn show(ui: &mut Ui, rect: Rect, page: &mut Page<'_>, view: &mut View<'_>) {
    let palette = theme::palette(ui.ctx());
    ui.painter().vline(rect.right() - 0.5, rect.y_range(), Stroke::new(1.0, palette.line));
    let mut acts = Vec::new();
    head(ui, rect, &palette, &mut acts);
    let rows_rect = Rect::from_min_max(pos2(rect.left(), rect.top() + HEAD), rect.max);
    ui_widgets::within(ui, rows_rect, |ui| {
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        let area = ScrollArea::vertical().id_salt("collections rail").auto_shrink(false);
        area.show(ui, |ui| rows(ui, page, &palette, &mut acts));
    });
    let now = ui.input(|input| input.time);
    for act in acts {
        answer(ui, page, view, now, act);
    }
}

fn head(ui: &mut Ui, rect: Rect, palette: &Palette, acts: &mut Vec<Act>) {
    let middle = rect.top() + HEAD / 2.0 + 4.0;
    let words = text::line(
        ui,
        t!("collections.title"),
        TypeRole::Label.font(),
        palette.text_secondary,
        140.0,
    );
    let at = pos2(rect.left() + SIDE + 8.0, middle - words.size().y / 2.0);
    ui.painter().galley(at, words, palette.text_secondary);
    let size = vec2(tokens::ROW_CONTROL, tokens::ROW_CONTROL);
    let hide = Rect::from_center_size(pos2(rect.right() - SIDE - size.x / 2.0, middle), size);
    let new = hide.translate(vec2(-size.x, 0.0));
    let new_clicked = ui_widgets::within(ui, new, |ui| {
        Button::icon_small(icons::PLUS, t!("collections.new_tip")).show(ui).clicked()
    });
    let hide_clicked = ui_widgets::within(ui, hide, |ui| {
        Button::icon_small(icons::SIDEBAR_SIMPLE, t!("collections.hide_tip")).show(ui).clicked()
    });
    if new_clicked {
        acts.push(Act::New(None));
    }
    if hide_clicked {
        acts.push(Act::Hide);
    }
}

/// The visible rows of the tree: the children of a folded collection are left out.
fn visible(page: &Page<'_>) -> Vec<Row> {
    let collections = page.shelf.collections();
    let folded = &page.state.collections.folded;
    let mut shown = Vec::new();
    let mut hidden_below: Option<usize> = None;
    for (depth, held) in collections.walk() {
        if hidden_below.is_some_and(|below| depth > below) {
            continue;
        }
        hidden_below = None;
        let has_children = collections.children(Some(held.id())).next().is_some();
        if has_children && folded.contains(&held.id()) {
            hidden_below = Some(depth);
        }
        shown.push(Row {
            id: held.id(),
            name: held.name().to_owned(),
            parent: held.parent(),
            has_rules: held.filter().is_some(),
            depth,
            has_children,
        });
    }
    shown
}

fn rows(ui: &mut Ui, page: &mut Page<'_>, palette: &Palette, acts: &mut Vec<Act>) {
    let width = ui.available_width();
    let picked = page.filter.collection;
    let all = ui.allocate_space(vec2(width, ROW)).1.shrink2(vec2(SIDE, 0.0));
    let count = page.model.shown().len().to_string();
    let response = ui.interact(all, row_id(RowKey::All), Sense::click());
    let look = Look { name: t!("collections.all"), count: &count, is_picked: picked.is_none() };
    paint_row(ui, &response, palette, &look, NAME_X - INDENT - 5.0);
    response.widget_info(|| {
        WidgetInfo::selected(
            Role::TreeItem,
            true,
            picked.is_none(),
            t!("collections.all_count", count = &count),
        )
    });
    take_focus(page, &response, RowKey::All);
    if response.clicked() {
        acts.push(Act::Pick(None));
    }
    let (_, line) = ui.allocate_space(vec2(width, LINE_ROOM));
    let shown = visible(page);
    // The line parts All clips from the collections: without one under it, it parts nothing.
    if !shown.is_empty() {
        let y = line.top() + 7.5;
        let x = line.left() + SIDE + 8.0..=line.right() - SIDE - 8.0;
        ui.painter().hline(x, y, Stroke::new(1.0, palette.line));
    }
    let keys: Vec<RowKey> = std::iter::once(RowKey::All)
        .chain(shown.iter().map(|row| RowKey::Collection(row.id)))
        .collect();
    row_keys(ui, &response, page, (RowKey::All, &keys), acts);
    for row in &shown {
        let rect = ui.allocate_space(vec2(width, ROW)).1.shrink2(vec2(SIDE, 0.0));
        tree_row(ui, rect, page, row, palette, acts);
        let key = RowKey::Collection(row.id);
        if let Some(response) = ui.ctx().read_response(row_id(key)) {
            row_keys(ui, &response, page, (key, &keys), acts);
        }
    }
    ui.add_space(tokens::SPACE_L);
}

/// What a row shows.
struct Look<'a> {
    name: &'a str,
    count: &'a str,
    is_picked: bool,
}

/// A row's fill, its name from `name_x` and its count; the focus ring.
fn paint_row(ui: &Ui, response: &Response, palette: &Palette, look: &Look<'_>, name_x: f32) {
    let rect = response.rect;
    let fill = if look.is_picked {
        palette.raise
    } else if response.hovered() {
        palette.hover
    } else {
        egui::Color32::TRANSPARENT
    };
    ui.painter().rect_filled(rect, tokens::RADIUS_SMALL, fill);
    let count = text::line(ui, look.count, TypeRole::Small.font(), palette.text_secondary, 60.0);
    let right = rect.right() - ROW_PAD;
    let count_left = right - count.size().x;
    if !look.count.is_empty() {
        let at = pos2(count_left, rect.center().y - count.size().y / 2.0);
        ui.painter().galley(at, count, palette.text_secondary);
    }
    let ink = if look.is_picked { palette.text_strong } else { palette.text_primary };
    let room = (count_left - tokens::SPACE_S - rect.left() - name_x).max(0.0);
    let name = text::line(ui, look.name, TypeRole::Field.font(), ink, room);
    let at = pos2(rect.left() + name_x, rect.center().y - name.size().y / 2.0);
    ui.painter().galley(at, name, ink);
    focus::ring_inside(ui, response, rect, tokens::RADIUS_SMALL);
}

fn take_focus(page: &mut Page<'_>, response: &Response, key: RowKey) {
    if page.state.collections.rail.focus == Some(key) {
        page.state.collections.rail.focus = None;
        response.request_focus();
        response.scroll_to_me(None);
    }
    if response.has_focus() {
        let filter = EventFilter {
            vertical_arrows: true,
            horizontal_arrows: true,
            ..EventFilter::default()
        };
        response.ctx.memory_mut(|memory| memory.set_focus_lock_filter(response.id, filter));
    }
}

fn tree_row(
    ui: &mut Ui,
    rect: Rect,
    page: &mut Page<'_>,
    row: &Row,
    palette: &Palette,
    acts: &mut Vec<Act>,
) {
    let id = row.id;
    let key = RowKey::Collection(id);
    let indent = INDENT * crate::ui::layout::float(row.depth);
    let is_renaming = page.state.collections.rail.renaming.as_ref().is_some_and(|r| r.id == id);
    let response = ui.interact(rect, row_id(key), Sense::click_and_drag());
    response.dnd_set_drag_payload(Dragged::Collection(id));
    let count = page.shelf.index.count(id);
    let count_text = count.to_string();
    let is_picked = page.filter.collection == Some(id);
    let is_lit = response.hovered() || response.has_focus() || menu::is_open(ui, &response);
    let has_tools = is_lit && !is_renaming && page.shelf.can_change();
    let shown_count = if has_tools || is_renaming { "" } else { count_text.as_str() };
    let name = if is_renaming { "" } else { row.name.as_str() };
    let look = Look { name, count: shown_count, is_picked };
    paint_row(ui, &response, palette, &look, NAME_X + indent);
    let middle = rect.center().y;
    if row.has_children {
        let is_folded = page.state.collections.folded.contains(&id);
        let caret = if is_folded { icons::CARET_RIGHT } else { icons::CARET_DOWN };
        let at = pos2(rect.left() + CARET_X + indent, middle);
        let hit = Rect::from_center_size(at, vec2(INDENT, ROW));
        let toggle = ui.interact(hit, row_id(key).with("caret"), Sense::CLICK);
        toggle.widget_info(|| {
            WidgetInfo::labeled(
                Role::Button,
                true,
                if is_folded { t!("collections.unfold") } else { t!("collections.fold") },
            )
        });
        glyph::paint(ui, caret, at, tokens::ICON_SMALL, palette.text_secondary);
        if toggle.clicked() {
            acts.push(Act::Fold(id));
        }
    }
    let mark = if row.has_rules { icons::FUNNEL_SIMPLE } else { icons::STACK };
    glyph::paint(
        ui,
        mark,
        pos2(rect.left() + MARK_X + indent, middle),
        MARK,
        palette.text_secondary,
    );
    let spoken = format!("{}, {}", row.name, crate::logic::words::clips(count));
    response.widget_info(|| WidgetInfo::selected(Role::TreeItem, true, is_picked, &spoken));
    let depth = row.depth;
    let folded = row.has_children.then(|| page.state.collections.folded.contains(&id));
    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_level(depth + 1);
        if let Some(is_folded) = folded {
            node.set_expanded(!is_folded);
        }
    });
    take_focus(page, &response, key);
    if is_renaming {
        rename_field(ui, rect, page, (id, indent), acts);
    } else if has_tools {
        tools(ui, rect, &response, id, acts);
    }
    if let Some(chosen) = menu::context_menu(ui, &response, &menu_entries()) {
        acts.push(match chosen {
            0 => Act::Rename(id),
            1 => Act::New(Some(id)),
            _ => Act::Delete(id),
        });
    }
    if response.double_clicked() {
        acts.push(Act::Rename(id));
    } else if response.clicked() {
        acts.push(Act::Pick(Some(id)));
    }
    drop_on(ui, &response, page, row, palette, acts);
}

fn menu_entries() -> [menu::Entry<'static>; 3] {
    [
        menu::Entry::item(t!("collections.rename")).shortcut("F2"),
        menu::Entry::item(t!("collections.new_sub")).shortcut("Ctrl+Shift+N"),
        menu::Entry::item(t!("collections.delete")).shortcut("Del").danger(),
    ]
}

/// New sub-collection and More on a lit row, where its count stands otherwise.
fn tools(ui: &mut Ui, rect: Rect, row: &Response, id: CollectionId, acts: &mut Vec<Act>) {
    let size = vec2(TOOL, TOOL);
    let more = Rect::from_center_size(pos2(rect.right() - 4.0 - TOOL / 2.0, rect.center().y), size);
    let sub = more.translate(vec2(-TOOL, 0.0));
    let sub_clicked = tool(ui, sub, (row.id.with("sub"), icons::PLUS, t!("collections.sub_tip")));
    let more_clicked =
        tool(ui, more, (row.id.with("more"), icons::DOTS_THREE, t!("collections.more_tip")));
    if sub_clicked {
        acts.push(Act::New(Some(id)));
    }
    if more_clicked {
        menu::toggle_below(ui, row);
    }
}

/// A small icon button that takes no Tab stop: the row's keys reach what it does.
fn tool(ui: &Ui, rect: Rect, (id, icon, tip): (Id, icons::Icon, &str)) -> bool {
    let palette = theme::palette(ui.ctx());
    let response = ui.interact(rect, id, Sense::CLICK);
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, tip));
    if response.hovered() {
        ui.painter().rect_filled(rect, tokens::RADIUS_SMALL, palette.pressed);
    }
    glyph::paint(ui, icon, rect.center(), tokens::ICON_SMALL, palette.text_control);
    response.on_hover_text(tip).clicked()
}

/// The rename field over the row's name (module doc).
fn rename_field(
    ui: &mut Ui,
    rect: Rect,
    page: &mut Page<'_>,
    (id, indent): (CollectionId, f32),
    acts: &mut Vec<Act>,
) {
    let Some(renaming) = page.state.collections.rail.renaming.as_mut() else {
        return;
    };
    let left = rect.left() + NAME_X + indent - 6.0;
    let place = Rect::from_min_max(
        pos2(left, rect.top() + 3.0),
        pos2(rect.right() - 2.0, rect.bottom() - 3.0),
    );
    let words = (t!("collections.name_hint"), t!("collections.name"));
    let response = ui_widgets::within(ui, place, |ui| {
        field::text_field(ui, &mut renaming.text, words, place.size())
    });
    if std::mem::take(&mut renaming.is_new) {
        response.request_focus();
        select_all(ui, &response, renaming.text.chars().count());
    }
    if response.lost_focus() {
        let escaped = ui.input(|input| input.key_pressed(Key::Escape));
        if escaped {
            page.state.collections.rail.renaming = None;
        } else {
            acts.push(Act::Rename(id));
        }
        page.state.collections.rail.focus = Some(RowKey::Collection(id));
    }
}

fn select_all(ui: &Ui, response: &Response, chars: usize) {
    let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), response.id) else {
        return;
    };
    let range =
        egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(chars));
    state.cursor.set_char_range(Some(range));
    state.store(ui.ctx(), response.id);
}

/// What a drop on `row` does now, and its line under the pointer (module doc, Drops).
fn drop_on(
    ui: &Ui,
    response: &Response,
    page: &Page<'_>,
    row: &Row,
    palette: &Palette,
    acts: &mut Vec<Act>,
) {
    let Some(dragged) = response.dnd_hover_payload::<Dragged>() else {
        return;
    };
    let Some(pointer) = ui.ctx().pointer_hover_pos() else {
        return;
    };
    let collections = page.shelf.collections();
    let target = row.id;
    let path = collections.path_name(target);
    let rect = response.rect;
    let line = Stroke::new(2.0, palette.accent);
    let (said, act) = match dragged.as_ref() {
        Dragged::Clips(clips) => {
            ui.painter().rect_stroke(rect, tokens::RADIUS_SMALL, line, egui::StrokeKind::Inside);
            let moving =
                ui.input(|input| input.modifiers.shift) && page.filter.collection.is_some();
            let said = t!("collections.drop.clips", moving, count = clips.len(), path);
            (Ok(said), Act::AddClips(target, clips.clone(), moving))
        }
        Dragged::Collection(moved) => {
            let (parent, place, words) = where_to(page, (row, rect), *moved, pointer.y);
            let edge = match words {
                Zone::Into => None,
                Zone::Before => Some(rect.top()),
                Zone::After => Some(rect.bottom()),
            };
            match edge {
                Some(y) => {
                    ui.painter().hline(rect.x_range(), y, line);
                }
                None => {
                    ui.painter().rect_stroke(
                        rect,
                        tokens::RADIUS_SMALL,
                        line,
                        egui::StrokeKind::Inside,
                    );
                }
            }
            let mut tried = collections.clone();
            let said = tried.move_to(*moved, parent, place).map(|()| match words {
                Zone::Into => t!("collections.drop.into", path),
                Zone::Before | Zone::After => t!("collections.drop.here").to_owned(),
            });
            (said.map_err(|refusal| refusal.to_string()), Act::Move(*moved, parent, place))
        }
    };
    hint(ui, pointer, &said, palette);
    if response.dnd_release_payload::<Dragged>().is_some() {
        acts.push(act);
    }
}

#[derive(Clone, Copy)]
enum Zone {
    Before,
    Into,
    After,
}

/// Where a collection dropped at `y` on `row` goes: its parent, its place among the siblings
/// without itself, and the zone.
fn where_to(
    page: &Page<'_>,
    (row, rect): (&Row, Rect),
    moved: CollectionId,
    y: f32,
) -> (Option<CollectionId>, usize, Zone) {
    let collections = page.shelf.collections();
    let quarter = rect.height() / 4.0;
    let target = row.id;
    let zone = if y < rect.top() + quarter {
        Zone::Before
    } else if y > rect.bottom() - quarter {
        Zone::After
    } else {
        Zone::Into
    };
    if let Zone::Into = zone {
        return (Some(target), usize::MAX, zone);
    }
    let parent = row.parent;
    let place = collections
        .children(parent)
        .filter(|held| held.id() != moved)
        .position(|held| held.id() == target)
        .unwrap_or(0);
    let place = if let Zone::After = zone { place + 1 } else { place };
    (parent, place, zone)
}

/// The line under the pointer that says what a drop does, or why not.
fn hint(ui: &Ui, pointer: Pos2, said: &Result<String, String>, palette: &Palette) {
    let (words, ink) = match said {
        Ok(words) => (words.as_str(), palette.text_primary),
        Err(words) => (words.as_str(), palette.error),
    };
    Area::new(Id::unique("collections drop hint"))
        .order(Order::Tooltip)
        .fixed_pos(pointer + vec2(16.0, 12.0))
        .pivot(Align2::LEFT_TOP)
        .interactable(false)
        .show(ui.ctx(), |ui| {
            theme::style::popup_frame(palette).show(ui, |ui| {
                let galley = text::line(ui, words, TypeRole::Body.font(), ink, 320.0);
                let (rect, _) = ui.allocate_exact_size(galley.size(), Sense::hover());
                ui.painter().galley(rect.min, galley, ink);
            });
        });
}

/// The keys of the focused row `key` among the visible `keys` (module doc, Keys on a row).
fn row_keys(
    ui: &Ui,
    response: &Response,
    page: &mut Page<'_>,
    (key, keys): (RowKey, &[RowKey]),
    acts: &mut Vec<Act>,
) {
    if !response.has_focus() {
        return;
    }
    let pressed =
        |modifiers: Modifiers, key: Key| ui.input_mut(|input| input.consume_key(modifiers, key));
    let at = keys.iter().position(|held| *held == key).unwrap_or(0);
    let collections = page.shelf.collections();
    let id = match key {
        RowKey::Collection(id) => Some(id),
        RowKey::All => None,
    };
    if let Some(id) = id
        && let Some(held) = collections.get(id)
    {
        let parent = held.parent();
        let siblings: Vec<CollectionId> =
            collections.children(parent).map(Collection::id).collect();
        let place = siblings.iter().position(|sibling| *sibling == id).unwrap_or(0);
        if pressed(Modifiers::ALT, Key::ArrowUp) && place > 0 {
            acts.push(Act::Move(id, parent, place - 1));
            return;
        }
        if pressed(Modifiers::ALT, Key::ArrowDown) && place + 1 < siblings.len() {
            acts.push(Act::Move(id, parent, place + 1));
            return;
        }
        if pressed(Modifiers::ALT, Key::ArrowLeft)
            && let Some(parent) = parent.and_then(|parent| collections.get(parent))
        {
            let above = parent.parent();
            let at_parent = collections.children(above).position(|held| held.id() == parent.id());
            acts.push(Act::Move(id, above, at_parent.map_or(usize::MAX, |at| at + 1)));
            return;
        }
        if pressed(Modifiers::ALT, Key::ArrowRight)
            && let Some(before) = place.checked_sub(1).and_then(|at| siblings.get(at))
        {
            acts.push(Act::Move(id, Some(*before), usize::MAX));
            page.state.collections.folded.remove(before);
            return;
        }
        let has_children = collections.children(Some(id)).next().is_some();
        let is_folded = page.state.collections.folded.contains(&id);
        if pressed(Modifiers::NONE, Key::ArrowLeft) {
            if has_children && !is_folded {
                acts.push(Act::Fold(id));
            } else if let Some(parent) = parent {
                page.state.collections.rail.focus = Some(RowKey::Collection(parent));
            }
        }
        if pressed(Modifiers::NONE, Key::ArrowRight) {
            if has_children && is_folded {
                acts.push(Act::Fold(id));
            } else if let Some(child) = collections.children(Some(id)).next() {
                page.state.collections.rail.focus = Some(RowKey::Collection(child.id()));
            }
        }
        if pressed(Modifiers::NONE, Key::F2) {
            acts.push(Act::Rename(id));
        }
        if pressed(Modifiers::NONE, Key::Delete) {
            acts.push(Act::Delete(id));
        }
    }
    if pressed(Modifiers::NONE, Key::ArrowDown) {
        page.state.collections.rail.focus = keys.get(at + 1).copied();
    }
    if pressed(Modifiers::NONE, Key::ArrowUp) {
        page.state.collections.rail.focus = at.checked_sub(1).and_then(|at| keys.get(at)).copied();
    }
    if pressed(Modifiers::NONE, Key::Enter) || pressed(Modifiers::NONE, Key::Space) {
        acts.push(Act::Pick(id));
    }
    if page.state.collections.rail.focus.is_some() {
        focus::use_keyboard(ui.ctx());
    }
}

/// Carries out what the user did on the rail.
fn answer(ui: &Ui, page: &mut Page<'_>, view: &mut View<'_>, now: f64, act: Act) {
    match act {
        Act::Pick(id) => {
            page.filter.collection = id;
            page.state.selection.clear();
        }
        Act::Fold(id) => {
            let folded = &mut page.state.collections.folded;
            if !folded.remove(&id) {
                folded.insert(id);
            }
        }
        Act::New(parent) => super::create_and_rename(page, view, now, parent),
        Act::Rename(id) => rename(page, view, now, id),
        Act::Delete(id) => page.state.collections.deleting = Some(id),
        Act::Move(id, parent, place) => {
            if super::change(page, view, now, |collections| collections.move_to(id, parent, place))
                .is_some()
            {
                page.state.collections.rail.focus = Some(RowKey::Collection(id));
            }
        }
        Act::AddClips(id, clips, moving) => {
            super::add_clips(page, view, now, (id, &clips));
            if let Some(from) = page.filter.collection.filter(|from| moving && *from != id) {
                let edit = bsp_model::collection::Edit::Remove(from);
                for clip in clips {
                    page.changes.push((clip, crate::logic::Change::Membership(edit)));
                }
            }
        }
        Act::Hide => page.state.collections.is_closed = true,
    }
    ui.ctx().request_repaint();
}

/// F2 or a double click starts the rename; a second call, the field's Enter or leaving, keeps
/// the name (module doc).
fn rename(page: &mut Page<'_>, view: &mut View<'_>, now: f64, id: CollectionId) {
    let rail = &mut page.state.collections.rail;
    let Some(renaming) = rail.renaming.take().filter(|renaming| renaming.id == id) else {
        let name = page.shelf.collections().get(id).map(|held| held.name().to_owned());
        if let Some(name) = name {
            page.state.collections.rail.rename(id, &name);
        }
        return;
    };
    let text = renaming.text.clone();
    if super::change(page, view, now, |collections| collections.rename(id, &text)).is_none() {
        page.state.collections.rail.renaming = Some(Renaming { is_new: true, ..renaming });
    }
}
