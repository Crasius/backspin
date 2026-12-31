//! The Settings page's frame: the sidebar at the left on the deep colour with the 1 px line at its
//! right, 228 px wide until the user drags that line below the head (the window's caption), and the
//! section beside it.
//!
//! - **Sidebar**, from the top, 12 in: "Back to clips" (a 36 px item on the page head's middle
//!   line, with the 16 px chevron in the secondary colour, 10 above the search), "Search settings"
//!   (34 high on the panel fill with the line, its magnifier the library search's, 12 above the
//!   items), then the eight sections as 36 px items 2 apart (Export after Storage; About last): 14
//!   px words in the tint colour, the shown one on the control fill with the inset line and the
//!   primary colour. While the search holds a word, ui-settings shows what it finds on every page
//!   (`ui_settings::SettingsPage::finds`, from the same rows the pages draw), the sidebar keeps the
//!   pages that hold a result and says so when none does; a click on one opens it and empties the
//!   search.
//! - **Add-ons**, under the sections and a gap: the Add-ons item, then one item per page an
//!   add-on that runs brings into the settings, by the page's title (`nav`, Add-ons), and one for
//!   all pages of a group (`host::pages`). While the search holds a word each page has its own
//!   item, and they show only when its words or its group's hold it, or when it finds "Move
//!   clips", which stands on the page the shell names.
//! - **Support**, pinned to the sidebar's foot inside its padding: one quiet 32 px "Buy me a
//!   coffee" link, the 16 px cup and 13 px words in the secondary colour, lifted to the tint on the
//!   items' hover fill under the pointer, the address in its tooltip. A click asks the shell for
//!   the page ([`Asked::OpenLink`]); the browser is the shell's, the app itself sends nothing. The
//!   search never hides it. The sections and the add-ons stand in the room between the search and
//!   the link and scroll there when a short window cannot hold them all, so the link never covers
//!   an item and always stands at the foot. A build that asks for no tip (the store build,
//!   `ui_settings::Channel`) has no link, and the items' room reaches down to the padding at the
//!   foot.
//! - **Section**: ui-settings' page (`nav`, Settings sections).

use bsp_i18n::{Text, t, text};
use egui::accesskit::Role;
use egui::{
    CursorIcon, Rangef, Rect, Response, ScrollArea, Sense, Stroke, StrokeKind, Ui, WidgetInfo,
    pos2, vec2,
};
use ui_theme::text;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, Palette, icons};
use ui_widgets::controls::field::{self, SearchLook};
use ui_widgets::controls::splitter::{Bounds, Line, on_line};
use ui_widgets::layout::row;

use crate::app::host::pages::Tab;
use crate::app::nav::{Move, Page, Section};

/// The sidebar's padding (`16px 12px`; above, ours: "Back to clips" centres on the page head's
/// middle line beside it, where the section's title and the caption buttons centre), the gap
/// between its items (`gap: 2px`), and the gaps under "Back to clips" and the search: their margins
/// (8 and 10) and the items' gap.
const PAD_TOP: f32 = (tokens::HEADER_HEIGHT - 1.0 - tokens::NAV_ITEM) / 2.0;
const PAD_SIDE: f32 = tokens::SPACE_M;
const ITEM_GAP: f32 = tokens::SPACE_2XS;
const BACK_GAP: f32 = tokens::SPACE_S + ITEM_GAP;
const SEARCH_GAP: f32 = tokens::GAP_10 + ITEM_GAP;
/// The support link's height (32), the padding under it (the sides'), and its gap to the items'
/// room above it (the gap under the search).
const SUPPORT_HEIGHT: f32 = tokens::ROW_CONTROL;
const PAD_BOTTOM: f32 = PAD_SIDE;
const SUPPORT_GAP: f32 = SEARCH_GAP;
/// An item's words inset and the arrow's gap to them (`padding: 0 12px`, `gap: 8px`).
const ITEM_PAD: f32 = tokens::SPACE_M;
const ARROW_GAP: f32 = tokens::SPACE_S;
const BACK: Text = text!("sidebar.back");
const NONE_FOUND: Text = text!("sidebar.none_found");
/// The Add-ons item's words.
pub const ADDONS: Text = text!("sidebar.addons");
/// The support link's words and the page it opens (module doc, Support).
pub const SUPPORT: Text = text!("sidebar.support");
pub const SUPPORT_URL: &str = "https://buymeacoffee.com/northbyte";

/// What the user asked of the sidebar or the library head's gear (`actions::on_frame`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Asked {
    /// A move through the history: the gear, a section, an add-on's page or "Back to clips".
    Go(Move),
    /// Open this web page in the default browser: the support link.
    OpenLink(&'static str),
}

impl From<Move> for Asked {
    fn from(choice: Move) -> Self {
        Self::Go(choice)
    }
}

/// The narrowest the user may drag the sidebar, and what a wider one leaves the section: about what
/// it has in the smallest window (our own numbers).
const LEAST: f32 = 180.0;
const SECTION_LEAST: f32 = 480.0;

/// The widths the sidebar may have in `body`.
fn range(body: Rect) -> Rangef {
    Rangef::new(LEAST, (body.width() - SECTION_LEAST).max(tokens::SIDEBAR_WIDTH))
}

/// The sidebar's line in `body`, which the user drags to make it `width` wide.
pub fn line(ui: &Ui, body: Rect, width: &mut f32) {
    let (left, range) = (body.left(), range(body));
    let shown = range.clamp(*width);
    let line = Line {
        at: left + shown,
        shown: left + shown,
        along: Rangef::new(body.top() + tokens::HEADER_HEIGHT, body.bottom()),
        bounds: Bounds {
            range: Rangef::new(left + range.min, left + range.max),
            default: left + tokens::SIDEBAR_WIDTH,
        },
        size: shown,
    };
    if let Some(to) = on_line(ui, line, t!("sidebar.width")).1 {
        *width = to - left;
    }
}

/// The rects of the sidebar, `width` wide where it can be, and the section in `body`.
pub fn split(body: Rect, width: f32) -> (Rect, Rect) {
    let edge = body.left() + range(body).clamp(width);
    (
        Rect::from_min_max(body.min, pos2(edge, body.bottom())),
        Rect::from_min_max(pos2(edge, body.top()), body.max),
    )
}

/// Where the support link stands in the sidebar `rect`: across its padded width, on the padding
/// at its foot.
pub fn support_rect(rect: Rect) -> Rect {
    let bottom = rect.bottom() - PAD_BOTTOM;
    Rect::from_min_max(
        pos2(rect.left() + PAD_SIDE, bottom - SUPPORT_HEIGHT),
        pos2(rect.right() - PAD_SIDE, bottom),
    )
}

/// Draws the sidebar into `rect` with `current` shown, `query` in the search, the pages it `found`,
/// the page of "Move clips" when it finds that (`moves`),
/// and the add-ons' pages with their titles (`addon_pages`), with the support link when the build
/// `asks_for_tips`; what the user asked for.
pub fn show(
    ui: &mut Ui,
    rect: Rect,
    current: Page,
    (query, found, moves): (&mut String, &[Section], Option<Page>),
    (addon_pages, asks_for_tips): (&[Tab], bool),
) -> Option<Asked> {
    let palette = theme::palette(ui.ctx());
    ui.painter().rect_filled(rect, 0, palette.deep);
    ui.painter().vline(rect.right() - 0.5, rect.y_range(), Stroke::new(1.0, palette.line));
    let support = asks_for_tips.then(|| support_rect(rect));
    let bottom = support.map_or(rect.bottom() - PAD_BOTTOM, |link| link.top() - SUPPORT_GAP);
    let inner = Rect::from_min_max(
        pos2(rect.left() + PAD_SIDE, rect.top() + PAD_TOP),
        pos2(rect.right() - PAD_SIDE, bottom),
    );
    let mut picked = None;
    let width = inner.width();
    ui_widgets::within(ui, inner, |ui| {
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        if item(ui, (BACK.get(), Some(icons::CARET_LEFT)), false, width).clicked() {
            picked = Some(Page::Library);
        }
        ui.add_space(BACK_GAP);
        field::search_field(ui, query, (t!("sidebar.search"), SearchLook::Sidebar), width);
        ui.add_space(SEARCH_GAP);
        // On a window too short for the head, the room is empty rather than upside down.
        let top = ui.cursor().top();
        let room = Rect::from_min_max(
            pos2(inner.left(), top),
            pos2(inner.right(), inner.bottom().max(top)),
        );
        ui_widgets::within(ui, room, |ui| {
            let area = ScrollArea::vertical().id_salt("settings sidebar items");
            area.auto_shrink([false, false]).show(ui, |ui| {
                ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                if let Some(page) = pages(ui, (current, query, found, moves), addon_pages, width) {
                    picked = Some(page);
                }
            });
        });
    });
    if support.is_some_and(|link| support_link(ui, link).clicked()) {
        return Some(Asked::OpenLink(SUPPORT_URL));
    }
    picked.map(|page| Asked::Go(Move::Open(page)))
}

/// The sections the search `found` and the add-ons' items (module doc) with `current` shown and
/// `query` in the search; the page picked. A pick while searching empties the search.
fn pages(
    ui: &mut Ui,
    (current, query, found, moves): (Page, &mut String, &[Section], Option<Page>),
    addon_pages: &[Tab],
    width: f32,
) -> Option<Page> {
    let palette = theme::palette(ui.ctx());
    let is_searching = !query.trim().is_empty();
    let mut picked = None;
    let mut shown = 0;
    for section in Section::ALL.into_iter().filter(|section| found.contains(section)) {
        if shown > 0 {
            ui.add_space(ITEM_GAP);
        }
        shown += 1;
        let is_current = Page::Settings(section) == current;
        if item(ui, (section.label(), None), is_current, width).clicked() {
            if is_searching {
                query.clear();
            }
            if !is_current {
                picked = Some(Page::Settings(section));
            }
        }
    }
    let addons = addon_items(ui, (current, query.trim(), moves), addon_pages, width);
    if shown == 0 && addons.is_none_or(|(count, _)| count == 0) {
        none_found(ui, width, &palette);
    }
    if let Some((_, Some(page))) = addons {
        query.clear();
        picked = Some(page);
    }
    picked
}

/// The Add-ons item and the add-ons' pages (module doc) with `current` shown and `query` in the
/// search; how many it drew and the page picked. `None` while the search finds none of them.
fn addon_items(
    ui: &mut Ui,
    (current, query, moves): (Page, &str, Option<Page>),
    addon_pages: &[Tab],
    width: f32,
) -> Option<(usize, Option<Page>)> {
    let query = query.to_lowercase();
    let holds = |words: &str| query.is_empty() || words.to_lowercase().contains(&query);
    let mut items: Vec<(&str, Page, bool)> = Vec::with_capacity(addon_pages.len() + 1);
    for tab in addon_pages {
        if query.is_empty() {
            items.push((&tab.title, tab.page, tab.has(current)));
            continue;
        }
        let is_group = holds(&tab.title);
        let found = tab
            .pages
            .iter()
            .filter(|(page, title)| is_group || holds(title) || moves == Some(*page));
        items.extend(found.map(|(page, title)| (title.as_str(), *page, *page == current)));
    }
    if items.is_empty() && !holds(ADDONS.get()) && moves.is_none() {
        return None;
    }
    // An add-on's settings without an item of their own belong to the list they opened from.
    let is_in_list = matches!(current, Page::Addons | Page::OneAddon(_));
    items.insert(0, (ADDONS.get(), Page::Addons, is_in_list));
    ui.add_space(SEARCH_GAP);
    let mut picked = None;
    for (index, (label, page, is_current)) in items.iter().enumerate() {
        if index > 0 {
            ui.add_space(ITEM_GAP);
        }
        if item(ui, (label, None), *is_current, width).clicked() && *page != current {
            picked = Some(*page);
        }
    }
    Some((items.len(), picked))
}

/// One 36 px item: `label` with an optional leading `icon`; `is_current` marks the section shown.
fn item(
    ui: &mut Ui,
    (label, icon): (&str, Option<icons::Icon>),
    is_current: bool,
    width: f32,
) -> Response {
    let palette = theme::palette(ui.ctx());
    let (rect, response) = ui.allocate_exact_size(vec2(width, tokens::NAV_ITEM), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, label));
    // A section reads as selected or not; "Back to clips" is a plain button.
    if icon.is_none() {
        ui.ctx().accesskit_node_builder(response.id, |node| node.set_selected(is_current));
    }
    if !ui.is_rect_visible(rect) {
        return response;
    }
    if is_current {
        let edge = Stroke::new(1.0, palette.line);
        ui.painter().rect(rect, tokens::RADIUS_CONTROL, palette.control, edge, StrokeKind::Inside);
    } else {
        let fill = row::state_fill(ui, &response, egui::Color32::TRANSPARENT);
        ui.painter().rect_filled(rect, tokens::RADIUS_CONTROL, fill);
    }
    let ink = match (icon.is_some(), is_current) {
        (true, _) => palette.text_secondary,
        (false, true) => palette.text_primary,
        (false, false) => palette.text_tint,
    };
    let mut left = rect.left() + ITEM_PAD;
    if let Some(icon) = icon {
        let center = pos2(left + tokens::ICON / 2.0, rect.center().y);
        ui_widgets::glyph::paint(ui, icon, center, tokens::ICON, ink);
        left += tokens::ICON + ARROW_GAP;
    }
    let room = (rect.right() - ITEM_PAD - left).max(0.0);
    let words = text::line(ui, label, TypeRole::Field.font(), ink, room);
    let is_cut = words.elided;
    ui.painter().galley(pos2(left, rect.center().y - words.size().y / 2.0), words, ink);
    ui_widgets::focus::ring_inside(ui, &response, rect, tokens::RADIUS_CONTROL);
    if is_cut { response.on_hover_text(label) } else { response }
}

/// The support link in `rect` (module doc, Support): quieter than the items, a smaller type role
/// in the secondary colour.
fn support_link(ui: &mut Ui, rect: Rect) -> Response {
    let palette = theme::palette(ui.ctx());
    let id = ui.make_persistent_id("settings sidebar support");
    let response = ui.interact(rect, id, Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Link, true, SUPPORT.get()));
    let response = response.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(SUPPORT_URL);
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let fill = row::state_fill(ui, &response, egui::Color32::TRANSPARENT);
    ui.painter().rect_filled(rect, tokens::RADIUS_CONTROL, fill);
    let ink = if response.hovered() { palette.text_tint } else { palette.text_secondary };
    let icon_left = rect.left() + ITEM_PAD;
    let center = pos2(icon_left + tokens::ICON / 2.0, rect.center().y);
    ui_widgets::glyph::paint(ui, icons::COFFEE, center, tokens::ICON, ink);
    let left = icon_left + tokens::ICON + ARROW_GAP;
    let room = (rect.right() - ITEM_PAD - left).max(0.0);
    let words = text::line(ui, SUPPORT.get(), TypeRole::Body.font(), ink, room);
    ui.painter().galley(pos2(left, rect.center().y - words.size().y / 2.0), words, ink);
    ui_widgets::focus::ring_inside(ui, &response, rect, tokens::RADIUS_CONTROL);
    response
}

fn none_found(ui: &mut Ui, width: f32, palette: &Palette) {
    let (rect, response) = ui.allocate_exact_size(vec2(width, tokens::NAV_ITEM), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, NONE_FOUND.get()));
    let words =
        text::line(ui, NONE_FOUND.get(), TypeRole::Body.font(), palette.text_secondary, width);
    let at = pos2(rect.left() + ITEM_PAD, rect.center().y - words.size().y / 2.0);
    ui.painter().galley(at, words, palette.text_secondary);
}
