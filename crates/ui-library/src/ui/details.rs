//! The details panel: at the wall's right, 360 wide until the user drags its line
//! (`super::areas::widths`), the wall reflowing beside it. "Clip details" with the clip's favourite
//! star (the toggle every favourite shows, `buttons::favourite`) and the close button, the clip's
//! picture, a line for one of two versions that both stayed (`Sidecar::interrupted`), its Name
//! (Rename and F2 focus it), what add-ons have to sort it by (the group `ORGANISE` in
//! `Place::Details`: its tags), Game, Recorded, Length and Size, what else add-ons say of it, each
//! part under its title, and at the bottom Previous clip and Next clip. Every change saves at once
//! through the page's writes; the name when the field is left or Enter is pressed. Whether the
//! panel is open outlives a restart (the app keeps it). While it is open and no text field has the
//! keyboard, Up and Down step to the previous and next clip, and a click on a tile shows that clip
//! here.

use std::rc::Rc;
use std::sync::Arc;

use backspin_contract::link::About;
use backspin_contract::place::{Content, Place};
use bsp_i18n::t;
use bsp_model::ids::ClipId;
use bsp_store::library::ClipEntry;
use egui::{
    Key, Modifiers, Rect, ScrollArea, Sense, Stroke, StrokeKind, TextEdit, Ui, UiBuilder, Vec2,
    pos2, vec2,
};
use ui_theme::keys;
use ui_theme::text;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, icons};
use ui_view::Added;
use ui_widgets::controls::buttons::{self, Button};
use ui_widgets::controls::field;
use ui_widgets::layout::panel;

use super::added::views;
use super::{Page, View, areas, picture};
use crate::logic::{Change, words};

/// The panel's usual width, its left line, its padding and the gap between its blocks (`width: 360px;
/// border-left: 1px; padding: 20px; gap: 16px`, `border-box`: the content starts 21 in).
pub const WIDTH: f32 = tokens::DETAILS_WIDTH;
const BORDER: f32 = 1.0;
const PAD: f32 = 20.0;
const GAP: f32 = 16.0;
/// The head row (a head's controls), the picture (320 by 180, 8 px corners) and the share of the
/// panel's height it takes at most in a wider one (our own).
const HEAD: f32 = tokens::HEAD_CONTROL;
const PICTURE: Vec2 = vec2(320.0, 180.0);
const PICTURE_SHARE: f32 = 0.4;
const PICTURE_RADIUS: u8 = 8;
/// A label above its control (`.lb`: 16 high, 8 above the control).
const LABEL: f32 = 16.0;
const LABEL_GAP: f32 = 8.0;
/// Between a footer button's words and its key cap (`.bt`: `gap: 8px`).
const FOOTER_HINT_GAP: f32 = 8.0;
/// The footer's buttons, 8 apart.
const FOOTER_GAP: f32 = tokens::SPACE_S;

/// Which field takes the keyboard when the panel opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Focus {
    None,
    Name,
}

/// The panel's state: open or not, the clip it shows and the fields' drafts.
#[derive(Default)]
pub(crate) struct Details {
    is_open: bool,
    /// What is in it stands somewhere else on the page, without the panel (`super::areas`).
    is_placed: bool,
    clip: Option<ClipId>,
    name: String,
    /// The tag of the language [`Self::name`] was taken in: a clip without a title of the user's
    /// is named by its events, and a draft in the words of another language would be a rename.
    named_in: &'static str,
    focus: Option<Focus>,
}

impl Details {
    pub fn is_open(&self) -> bool {
        self.is_open
    }

    pub fn set_open(&mut self, is_open: bool) {
        self.is_open = is_open;
    }

    pub fn set_placed(&mut self, is_placed: bool) {
        self.is_placed = is_placed;
    }

    /// Whether the details of a clip are there, so that a click on a tile shows that clip's.
    pub fn is_there(&self) -> bool {
        self.is_open || self.is_placed
    }

    /// The clip whose details are there.
    pub fn shown(&self) -> Option<ClipId> {
        self.clip.filter(|_| self.is_there())
    }

    /// Shows `entry` (a click on its tile while the panel is open, Previous, Next).
    pub fn show_clip(&mut self, entry: &ClipEntry) {
        let language = bsp_i18n::language().tag;
        let is_other = self.clip != Some(entry.id);
        if is_other || self.named_in != language {
            self.name = words::title(&entry.sidecar);
            self.named_in = language;
        }
        if is_other {
            self.clip = Some(entry.id);
        }
    }

    /// Opens the panel on `entry` with `focus` (Edit details, Rename).
    pub fn open_on(&mut self, entry: &ClipEntry, focus: Focus) {
        self.is_open = true;
        self.show_clip(entry);
        self.focus = Some(focus);
    }
}

/// What is in the panel at `rect`.
pub(super) fn inner(rect: Rect) -> Rect {
    rect.shrink(PAD).with_min_x(rect.left() + BORDER + PAD)
}

/// The clip the panel shows: the one it was opened on, while the wall has that.
pub(super) fn current<'p>(page: &Page<'p>) -> Option<&'p ClipEntry> {
    let own = page.state.details.clip.filter(|clip| page.derived.place(*clip).is_some());
    let clip = own.or_else(|| page.derived.clips().first().copied())?;
    page.model.entry(clip)
}

/// Draws the panel into `rect`.
pub(super) fn show(ui: &mut Ui, rect: Rect, page: &mut Page<'_>, view: &mut View<'_>) {
    let palette = theme::palette(ui.ctx());
    ui.painter().rect_filled(rect, 0, palette.panel);
    ui.painter().vline(rect.left() + 0.5, rect.y_range(), Stroke::new(1.0, palette.line));
    let inner = inner(rect);
    let entry = current(page);
    head(ui, Rect::from_min_size(inner.min, vec2(inner.width(), HEAD)), page, entry);
    let Some(entry) = entry else {
        return;
    };
    page.state.details.show_clip(entry);
    let below = inner.with_min_y(inner.top() + HEAD + GAP);
    let below = below.with_max_y(inner.bottom() - tokens::BAR_CONTROL - GAP);
    areas::show(ui, (page, view), areas::DETAILS, below);
    let beside = page.derived.neighbours(entry.id);
    footer(ui, inner, page, beside);
    steps(ui, page, beside);
}

/// What the app says of the clip, in `rect`.
pub(super) fn blocks(ui: &mut Ui, rect: Rect, page: &mut Page<'_>, view: &mut View<'_>) {
    let Some(entry) = current(page) else { return };
    // Not every page with them has the panel.
    page.state.details.show_clip(entry);
    let mut ui = ui.new_child(UiBuilder::new().id_salt("library details").max_rect(rect));
    let has_moved = view.has_moved(areas::DETAILS);
    let (sorts, more) = if has_moved { Default::default() } else { said(page, entry) };
    let is_taken = areas::is_taken(page, areas::DETAILS);
    let mut blocks = |ui: &mut Ui, end: f32| {
        ui.spacing_mut().item_spacing = vec2(0.0, GAP);
        picture_block(ui, page, entry, rect.height() * PICTURE_SHARE);
        if entry.sidecar.interrupted.is_some() {
            ui.label(
                egui::RichText::new(t!("details.both_versions"))
                    .font(TypeRole::Body.font())
                    .color(theme::palette(ui.ctx()).text_secondary),
            );
        }
        name_block(ui, page, entry);
        added(ui, (page, view), entry, &sorts);
        facts(ui, end, entry, (page.offset_minutes, page.today));
        added(ui, (page, view), entry, &more);
    };
    // Whoever stands there takes some of the room.
    if more.is_empty() && !is_taken {
        // The last row may end at the footer.
        blocks(&mut ui, rect.bottom() + GAP);
    } else {
        ui.set_max_height(rect.height());
        ScrollArea::vertical().auto_shrink(false).show(&mut ui, |ui| blocks(ui, f32::INFINITY));
    }
}

/// "Clip details", the panel's heading for a screen reader too, the clip's favourite star and the
/// close button in `row`.
fn head(ui: &mut Ui, row: Rect, page: &mut Page<'_>, entry: Option<&ClipEntry>) {
    let palette = theme::palette(ui.ctx());
    let words = t!("details.title");
    let title = text::line(ui, words, TypeRole::Heading.font(), palette.text_primary, row.width());
    let at = pos2(row.left(), row.center().y - title.size().y / 2.0);
    let heading = ui.interact(
        Rect::from_min_size(at, title.size()),
        egui::Id::unique("library details title"),
        Sense::hover(),
    );
    heading.widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::Label, true, words));
    ui.ctx().accesskit_node_builder(heading.id, |node| {
        node.set_role(egui::accesskit::Role::Heading);
        node.set_label(words);
    });
    ui.painter().galley(at, title, palette.text_primary);
    let close = Rect::from_min_size(pos2(row.right() - HEAD, row.top()), Vec2::splat(HEAD));
    let closed = ui_widgets::within(ui, close, |ui| {
        Button::icon(icons::X, t!("details.close")).head().show(ui)
    });
    if closed.clicked() {
        page.state.details.set_open(false);
    }
    let Some(entry) = entry else { return };
    let star = close.translate(vec2(-(HEAD + tokens::SPACE_XS), 0.0));
    let is_on = entry.sidecar.favourite;
    let pending = page.model.is_pending(entry.id);
    let clicked = ui_widgets::within(ui, star, |ui| {
        if pending {
            ui.disable();
        }
        buttons::favourite(is_on).head().show(ui).clicked()
    });
    if clicked {
        page.changes.push((entry.id, Change::Favourite(!is_on)));
    }
}

/// The clip's picture with a 1 px ring: 320 by 180 in the usual panel, across a wider one, where it is
/// cut to `high` at most, and smaller where somebody left it less room. It is 1 wider than the
/// panel's 319 of content (`width: 320px`), so it takes only the content's width: the controls below
/// keep theirs.
fn picture_block(ui: &mut Ui, page: &mut Page<'_>, entry: &ClipEntry, high: f32) {
    let room = ui.available_width();
    let is_in_panel = !page.state.added.is_replaced;
    let wide = if is_in_panel { room + BORDER } else { (room + BORDER).min(PICTURE.x) };
    let size = vec2(wide, (wide * PICTURE.y / PICTURE.x).min(high.max(PICTURE.y)));
    let (slot, _) = ui.allocate_exact_size(vec2(room, size.y), Sense::hover());
    let rect = Rect::from_min_size(slot.min, size);
    let ctx = ui.ctx().clone();
    let (pass, now) = (ctx.cumulative_pass_nr(), ctx.input(|input| input.time));
    let here = page.model.is_here(entry.id);
    let thumb =
        page.thumbs.thumb(entry, here, size.x.max(PICTURE.x) * ctx.pixels_per_point(), pass, now);
    let palette = theme::palette(ui.ctx());
    if let crate::thumbs::Thumb::Ready { texture, size, .. } = thumb {
        egui::Image::from_texture(egui::load::SizedTexture::new(texture, size))
            .uv(picture::cover(size, rect.size()))
            .corner_radius(PICTURE_RADIUS)
            .paint_at(ui, rect);
    } else {
        ui.painter().rect_filled(rect, PICTURE_RADIUS, palette.control);
    }
    ui.painter().rect_stroke(
        rect,
        PICTURE_RADIUS,
        Stroke::new(1.0, palette.line),
        StrokeKind::Outside,
    );
}

/// A label above a control (`.lb`: 12/600 in a 16 px line box, its half-leading floored as the
/// browser floors it, `ui_theme::text::half_leading`).
fn label(ui: &mut Ui, words: &str) {
    let palette = theme::palette(ui.ctx());
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), LABEL), Sense::hover());
    let galley =
        text::line(ui, words, TypeRole::Section.font(), palette.text_secondary, rect.width());
    let at = pos2(rect.left(), rect.top() + text::half_leading(LABEL, &galley));
    ui.painter().galley(at, galley, palette.text_secondary);
}

/// Name and its field; the rename goes out when the field is left or Enter is pressed.
fn name_block(ui: &mut Ui, page: &mut Page<'_>, entry: &ClipEntry) {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = LABEL_GAP;
        label(ui, t!("details.name_label"));
        let width = ui.available_width();
        let details = &mut page.state.details;
        let name = t!("details.name");
        let id = ui.make_persistent_id(("text field", name));
        // egui takes the focus from a field in the frame of a click elsewhere, and the click on Rename in
        // another clip's menu is one: the field has it from the next frame.
        let is_click = ui.input(|input| input.pointer.any_click());
        if details.focus == Some(Focus::Name) && is_click {
            ui.ctx().request_repaint();
        } else if details.focus == Some(Focus::Name) {
            // Rename and F2 select the whole name, so typing replaces it.
            let mut state = TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
            let all = egui::text::CCursorRange::select_all_str(&details.name);
            state.cursor.set_char_range(Some(all));
            state.store(ui.ctx(), id);
            ui.memory_mut(|memory| memory.request_focus(id));
            details.focus = None;
        }
        let size = egui::vec2(width, tokens::FIELD_HEIGHT);
        let response = field::text_field(ui, &mut details.name, (name, name), size);
        let entered = response.lost_focus();
        let (escaped, keyed) = ui.input(|input| {
            let escaped = input.key_pressed(Key::Escape);
            (escaped, escaped || input.key_pressed(Key::Enter))
        });
        let escaped = entered && escaped;
        if entered && keyed {
            // Enter and Escape hand the keyboard back to the clip on the wall.
            let id = page.state.grid.id_of(entry.id);
            ui.memory_mut(|memory| memory.request_focus(id));
        }
        let current = words::title(&entry.sidecar);
        if escaped {
            details.name.clone_from(&current);
        } else if entered {
            let name = details.name.trim().to_owned();
            if name.is_empty() {
                details.name.clone_from(&current);
            } else if name != current {
                page.changes.push((entry.id, Change::Title(name)));
            }
        }
    });
}

/// A part of an add-on and what it says about the clip.
type Said = (Rc<Added>, Arc<Content>);

pub(super) fn about(entry: &ClipEntry) -> About {
    About::Clip(backspin_contract::clip::ClipId(entry.id.as_u128()))
}

/// What add-ons say about the clip: what sorts it (its tags), and the rest.
fn said(page: &Page<'_>, entry: &ClipEntry) -> (Vec<Said>, Vec<Said>) {
    let Some(places) = page.places else { return Default::default() };
    let all = places.at(&Place::Details, Some(entry.sidecar.game.as_str())).into_iter();
    let shown = all.filter_map(|added| {
        let content = places.show(&added, about(entry))?;
        matches!(&*content, Content::View(_)).then_some((added, content))
    });
    // The only group a part of the details can say (`Place::takes_group`).
    shown.partition(|(added, _)| added.contribution.group.is_some())
}

/// The parts of add-ons about the clip.
pub(super) fn held(page: &Page<'_>) -> Vec<(Rc<Added>, About)> {
    let Some(entry) = current(page) else { return Vec::new() };
    let (sorts, more) = said(page, entry);
    sorts.into_iter().chain(more).map(|(added, _)| (added, about(entry))).collect()
}

/// Draws the parts `said`, each under its title.
fn added(
    ui: &mut Ui,
    (page, view): (&mut Page<'_>, &mut View<'_>),
    entry: &ClipEntry,
    said: &[Said],
) {
    let about = about(entry);
    for (added, content) in said {
        let Content::View(node) = &**content else { continue };
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = LABEL_GAP;
            if !added.contribution.title.is_empty() {
                label(ui, &added.contribution.title);
            }
            let room = ui.available_rect_before_wrap();
            let room = room.with_max_y(f32::INFINITY);
            let height = views::draw(ui, room, (page, view), (added, &about), node);
            ui.allocate_space(vec2(room.width(), height));
        });
    }
}

/// Game, Recorded, Length and Size: those that end above `end`, the footer's top, in a low window.
fn facts(ui: &mut Ui, end: f32, entry: &ClipEntry, (offset_minutes, today): (i32, words::Day)) {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let sidecar = &entry.sidecar;
        let recorded = words::recorded(sidecar.created, offset_minutes, today);
        for (name, value) in [
            (t!("details.game"), sidecar.game_name.as_str()),
            (t!("details.recorded"), recorded.as_str()),
            (t!("details.length"), &sidecar.duration.to_string()),
            (t!("details.size"), &entry.size.to_string()),
        ] {
            if ui.cursor().top() + tokens::DETAIL_ROW <= end {
                panel::detail_row(ui, name, value);
            }
        }
    });
}

/// The clips before and after the panel's on the wall.
type Beside = (Option<ClipId>, Option<ClipId>);

/// Previous clip and Next clip at the panel's bottom, with the 1 px inset edge (`.bt`).
fn footer(ui: &mut Ui, inner: Rect, page: &mut Page<'_>, (previous, next): Beside) {
    let height = tokens::BAR_CONTROL;
    let half = (inner.width() - FOOTER_GAP) / 2.0;
    let row = Rect::from_min_size(
        pos2(inner.left(), inner.bottom() - height),
        vec2(inner.width(), height),
    );
    let left = Rect::from_min_size(row.min, vec2(half, height));
    let right = Rect::from_min_size(pos2(row.right() - half, row.top()), vec2(half, height));
    let back = ui_widgets::within(ui, left, |ui| {
        if previous.is_none() {
            ui.disable();
        }
        Button::secondary(t!("details.previous"))
            .outlined()
            .key_hint("Up")
            .hint_gap(FOOTER_HINT_GAP)
            .bar()
            .min_width(half)
            .show(ui)
            .clicked()
    });
    let on = ui_widgets::within(ui, right, |ui| {
        if next.is_none() {
            ui.disable();
        }
        Button::secondary(t!("details.next"))
            .outlined()
            .key_hint("Down")
            .hint_gap(FOOTER_HINT_GAP)
            .bar()
            .min_width(half)
            .show(ui)
            .clicked()
    });
    let to = if back {
        previous
    } else if on {
        next
    } else {
        None
    };
    if let Some(to) = to {
        step_to(page, to);
    }
}

/// Up and Down while the panel is open and no text field has the keyboard.
fn steps(ui: &Ui, page: &mut Page<'_>, (previous, next): Beside) {
    if !ui.is_enabled() || keys::is_typing(ui.ctx()) || page.state.confirming.is_some() {
        return;
    }
    let (up, down) = ui.input_mut(|input| {
        (
            input.consume_key(Modifiers::NONE, Key::ArrowUp),
            input.consume_key(Modifiers::NONE, Key::ArrowDown),
        )
    });
    let to = if up {
        previous
    } else if down {
        next
    } else {
        None
    };
    if let Some(to) = to {
        step_to(page, to);
        ui.ctx().request_repaint();
    }
}

/// Shows `clip` in the panel and brings its tile into view.
fn step_to(page: &mut Page<'_>, clip: ClipId) {
    if let Some(entry) = page.model.entry(clip) {
        page.state.details.show_clip(entry);
        page.state.grid.reveal = Some(clip);
    }
}
