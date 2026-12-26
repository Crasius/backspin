//! The popover of one rule of the picked collection, under the rule's value in the rule line, or "+
//! Rule"'s list of the rules the line can add.
//!
//! - **One list per rule**: the library's games; the moments the clips describe, each with "at
//!   least" and − and + once ticked; the library's tags by use with "A clip needs All / Any"; the
//!   ways a clip is saved; Starred or Not starred; the last 7, 30, 90 or 365 days; the places.
//!   A rule the line cannot edit (a date range, the length, the title, the session) shows only
//!   "Remove this rule" (`crate::logic::collections::rules`, module doc).
//! - **Every tick changes the collection at once** and the wall follows in the same frame; the
//!   definitions save after it (`crate::shelf`). A list left without a tick removes the rule.
//! - **"+ Rule"** lists the rules not set yet; a pick sets the rule to its first value (the
//!   library's most used game, moment or tag) and opens its list.
//! - **No "All / Any" for moments**: a collection's moments rule is "any of"
//!   (`bsp_model::collection::ClipFilter`); the tags keep theirs.
//!
//! Keys: Up and Down walk the rows, Enter and Space tick, Escape closes and gives the focus back
//! to the value; a press outside closes it as every popup of the app does.

use bsp_i18n::{inside, t};
use bsp_model::clip::{ClipKind, PlaceKind};
use bsp_model::collection::{ClipFilter, CollectionId};
use bsp_model::game::GameId;
use egui::{Area, Id, Key, Modifiers, Order, Rect, Sense, Ui, Vec2, pos2, vec2};
use ui_theme::pointer;
use ui_theme::theme::tokens;
use ui_theme::theme::{self, icons, motion, style};
use ui_widgets::controls::tabs::{self, Segments};
use ui_widgets::controls::toggles::Tri;

use super::rows::{self, Lead, Look, ROW};
use crate::logic::collections::rules::{self, LAST_DAYS, Rule};
use crate::logic::filter::{Field, Pick};
use crate::logic::place::Where;
use crate::ui::{Page, View};

/// The popover's width, its inner room, its heading's and its mode row's heights.
const WIDTH: f32 = 300.0;
const PAD: f32 = 1.0 + tokens::MENU_PAD;
const HEADING: f32 = 28.0;
const MODE: f32 = 40.0;
const LINE: f32 = 1.0 + 2.0 * tokens::MENU_PAD;
/// The most tags and games a list offers (our own number: the most used ones).
const MOST: usize = 10;
/// The "at least" steps' squares.
const STEP: f32 = 24.0;

/// The open popover.
pub(crate) struct Open {
    collection: CollectionId,
    /// `None` while it lists the rules to add.
    rule: Option<Rule>,
    anchor: Rect,
    /// The row that takes the focus when drawn next.
    focus: Option<usize>,
}

impl Open {
    pub fn adding(collection: CollectionId, anchor: Rect) -> Self {
        Self { collection, rule: None, anchor, focus: Some(0) }
    }

    pub fn editing(collection: CollectionId, rule: Rule, anchor: Rect) -> Self {
        Self { collection, rule: Some(rule), anchor, focus: Some(0) }
    }
}

/// What a row does.
#[derive(Clone, Debug, PartialEq)]
enum Act {
    Start(Rule),
    Game(GameId),
    Event(String),
    AtLeast(String, u32),
    Tag(String),
    AllTags(bool),
    SavedAs(ClipKind),
    Favourite(bool),
    LastDays(u32),
    Place(PlaceKind),
    Clear,
}

/// One part of the popover.
enum Item {
    Heading(String),
    Row {
        lead: Lead,
        label: String,
        act: Act,
        at_least: Option<(String, u32)>,
    },
    /// "A clip needs All / Any" for the tags.
    Mode(bool),
    Line,
}

fn id() -> Id {
    Id::unique("collections rule popover")
}

/// Draws the popover while it is open.
pub(super) fn show(ui: &Ui, page: &mut Page<'_>, view: &mut View<'_>) {
    let Some(mut open) = page.state.collections.rule.take() else {
        return;
    };
    let ctx = ui.ctx();
    let Some(held) = page.shelf.collections().get(open.collection) else {
        return;
    };
    let filter = held.filter().cloned().unwrap_or_default();
    let items = items(page, &filter, open.rule);
    let height = items.iter().map(height_of).sum::<f32>() + 2.0 * PAD;
    let frame = place(open.anchor, vec2(WIDTH, height), ctx.content_rect());
    let palette = theme::palette(ctx);
    let mut acts = Vec::new();
    let mut ids = Vec::new();
    Area::new(id()).order(Order::Foreground).fixed_pos(frame.min).show(ctx, |ui| {
        ui.multiply_opacity(motion::progress(ctx, id().with("reveal"), true, motion::REVEAL));
        let (frame, _) = ui.allocate_exact_size(frame.size(), Sense::hover());
        ui.painter().add(style::popup_shape(&palette, frame));
        let mut top = frame.top() + PAD;
        for (at, item) in items.iter().enumerate() {
            let rect = Rect::from_min_size(
                pos2(frame.left() + PAD, top),
                vec2(frame.width() - 2.0 * PAD, height_of(item)),
            );
            draw(ui, (at, rect), item, &mut open, (&mut acts, &mut ids));
            top = rect.bottom();
        }
    });
    if let Some(next) = rows::arrows(ctx, &ids) {
        open.focus = Some(next);
        ui_widgets::focus::use_keyboard(ctx);
    }
    let escaped = ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape));
    if escaped || pointer::closes_popup(ctx, frame, Some(open.anchor)) {
        motion::hide(ctx, id().with("reveal"));
        return;
    }
    let now = ui.input(|input| input.time);
    let mut is_done = false;
    for act in acts {
        is_done |= apply(page, view, now, &mut open, &filter, act);
    }
    page.derive();
    if is_done {
        motion::hide(ctx, id().with("reveal"));
    } else {
        page.state.collections.rule = Some(open);
    }
}

fn height_of(item: &Item) -> f32 {
    match item {
        Item::Heading(_) => HEADING,
        Item::Row { .. } => ROW,
        Item::Mode(_) => MODE,
        Item::Line => LINE,
    }
}

/// Below `anchor`, its left edges aligned, inside the window.
fn place(anchor: Rect, size: Vec2, window: Rect) -> Rect {
    let room = window.shrink(tokens::SPACE_S);
    let below = anchor.bottom() + 4.0;
    let y = if below + size.y <= room.bottom() { below } else { anchor.top() - 4.0 - size.y };
    let x = anchor.left().min(room.right() - size.x).max(room.left());
    Rect::from_min_size(pos2(x, y.max(room.top())), size)
}

fn draw(
    ui: &mut Ui,
    (at, rect): (usize, Rect),
    item: &Item,
    open: &mut Open,
    (acts, ids): (&mut Vec<Act>, &mut Vec<Id>),
) {
    match item {
        Item::Heading(words) => rows::heading(ui, rect, words),
        Item::Line => rows::line(ui, rect),
        Item::Mode(is_all) => {
            rows::heading(ui, rect, t!("rule.edit.needs"));
            let modes = [t!("rule.edit.all"), t!("rule.edit.any")];
            let mut picked = usize::from(!*is_all);
            let width = tabs::segmented_width(ui, Segments::Toolbar, &modes, picked);
            let place = Rect::from_center_size(
                pos2(rect.right() - width / 2.0 - 6.0, rect.center().y),
                vec2(width, 28.0),
            );
            let changed = ui_widgets::within(ui, place, |ui| {
                tabs::segmented(ui, Segments::Toolbar, &modes, &mut picked)
            });
            if changed {
                acts.push(Act::AllTags(picked == 0));
            }
        }
        Item::Row { lead, label, act, at_least } => {
            let is_danger = *act == Act::Clear;
            let tail = if at_least.is_some() { t!("rule.edit.at_least") } else { "" };
            let mut row = rect;
            if at_least.is_some() {
                row.max.x -= 3.0 * STEP;
            }
            let look = Look { lead: *lead, muted: "", label, tail, is_danger };
            let response = rows::row(ui, (id().with(("row", at)), row), &look);
            if open.focus == Some(ids.len()) {
                response.request_focus();
                open.focus = None;
            }
            ids.push(response.id);
            if response.clicked() {
                acts.push(act.clone());
            }
            if let Some((kind, count)) = at_least {
                stepper(ui, rect, (kind, label, *count), acts);
            }
        }
    }
}

/// "at least" − 3 +: the least count of a ticked moment, `kind` shown as `label`.
fn stepper(ui: &Ui, rect: Rect, (kind, label, count): (&str, &str, u32), acts: &mut Vec<Act>) {
    let palette = theme::palette(ui.ctx());
    let size = vec2(STEP, STEP);
    let plus = Rect::from_center_size(pos2(rect.right() - STEP / 2.0 - 2.0, rect.center().y), size);
    let value = plus.translate(vec2(-STEP, 0.0));
    let minus = value.translate(vec2(-STEP, 0.0));
    let words = count.to_string();
    let galley = ui_theme::text::line(
        ui,
        &words,
        tokens::TypeRole::Control.font(),
        palette.text_strong,
        STEP,
    );
    ui.painter().galley(value.center() - galley.size() / 2.0, galley, palette.text_strong);
    let less = t!("rule.edit.fewer", kind = inside(label));
    let more = t!("rule.edit.more", kind = inside(label));
    for (rect, icon, name, next) in [
        (minus, icons::MINUS, less.as_str(), count.saturating_sub(1).max(1)),
        (plus, icons::PLUS, more.as_str(), count.saturating_add(1)),
    ] {
        let response = ui.interact(rect, id().with((kind, icon)), Sense::click());
        response
            .widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::Button, true, name));
        if response.hovered() {
            ui.painter().rect_filled(rect, tokens::RADIUS_SMALL, palette.hover);
        }
        ui_widgets::glyph::paint(ui, icon, rect.center(), tokens::ICON_SMALL, palette.text_control);
        ui_widgets::focus::ring_inside(ui, &response, rect, tokens::RADIUS_SMALL);
        if response.clicked() && next != count {
            acts.push(Act::AtLeast(kind.to_owned(), next));
        }
    }
}

fn check(is_on: bool) -> Lead {
    Lead::Check(if is_on { Tri::On } else { Tri::Off })
}

fn plain(label: impl Into<String>, act: Act, lead: Lead) -> Item {
    Item::Row { lead, label: label.into(), act, at_least: None }
}

/// The popover's parts for `rule` over `filter` (module doc).
fn items(page: &Page<'_>, filter: &ClipFilter, rule: Option<Rule>) -> Vec<Item> {
    let Some(rule) = rule else {
        let mut items = vec![Item::Heading(t!("rule.edit.add").to_owned())];
        let free = Rule::EDITABLE.into_iter().filter(|rule| !rule.is_set(filter));
        items.extend(free.map(|rule| plain(rule.name(), Act::Start(rule), Lead::None)));
        return items;
    };
    let mut items = vec![Item::Heading(heading(rule).to_owned())];
    match rule {
        Rule::Games => items.extend(games(page, filter).into_iter().map(|(game, name)| {
            plain(name, Act::Game(game.clone()), check(filter.games.contains(&game)))
        })),
        Rule::Moments => {
            for kind in page.shelf.index.kinds().iter().filter(|kind| !kind.is_streak()) {
                let held = filter.events.iter().find(|event| event.kind == kind.id);
                items.push(Item::Row {
                    lead: check(held.is_some()),
                    label: kind.one().to_owned(),
                    act: Act::Event(kind.id.clone()),
                    at_least: held.map(|event| (kind.id.clone(), event.at_least.max(1))),
                });
            }
        }
        Rule::Tags => {
            let mut tags: Vec<String> =
                page.tags.by_use().iter().take(MOST).map(|held| held.tag.clone()).collect();
            if let Some(
                bsp_model::collection::filter::TagRule::AnyOf(held)
                | bsp_model::collection::filter::TagRule::AllOf(held),
            ) = &filter.tags
            {
                tags.extend(
                    held.iter().filter(|tag| !tags.contains(tag)).cloned().collect::<Vec<_>>(),
                );
            }
            items.extend(tags.into_iter().map(|tag| {
                let is_on = rules::has_tag(filter, &tag);
                plain(tag.clone(), Act::Tag(tag), check(is_on))
            }));
            items.push(Item::Mode(rules::is_all_tags(filter)));
        }
        Rule::SavedAs => items.extend(
            [ClipKind::Manual, ClipKind::Auto, ClipKind::Recording, ClipKind::Export].map(|kind| {
                plain(kind.label(), Act::SavedAs(kind), check(filter.saved_as.contains(&kind)))
            }),
        ),
        Rule::Favourite => {
            let stars = [(true, t!("rule.edit.starred")), (false, t!("rule.edit.not_starred"))];
            items.extend(stars.map(|(is_starred, label)| {
                plain(
                    label,
                    Act::Favourite(is_starred),
                    check(filter.favourite == Some(is_starred)),
                )
            }));
        }
        Rule::Created => items.extend(LAST_DAYS.map(|days| {
            let is_on =
                filter.created == Some(bsp_model::collection::filter::DateRule::LastDays(days));
            plain(t!("rule.edit.last_days", days), Act::LastDays(days), check(is_on))
        })),
        Rule::Places => items.extend(Where::ALL.map(|place| {
            plain(
                place.label(),
                Act::Place(place.kind()),
                check(filter.places.contains(&place.kind())),
            )
        })),
        Rule::Facets | Rule::Duration | Rule::Title => {}
    }
    items.push(Item::Line);
    items.push(plain(t!("rule.edit.remove"), Act::Clear, Lead::Icon(icons::TRASH)));
    items
}

fn heading(rule: Rule) -> &'static str {
    match rule {
        Rule::Games => t!("rule.edit.games"),
        Rule::Moments => t!("rule.edit.moments"),
        Rule::Tags => t!("rule.edit.tags"),
        Rule::Favourite => t!("rule.edit.favourites"),
        Rule::SavedAs
        | Rule::Created
        | Rule::Places
        | Rule::Facets
        | Rule::Duration
        | Rule::Title => rule.name(),
    }
}

/// The library's games by use, and the rule's games the library has no clip of.
fn games(page: &Page<'_>, filter: &ClipFilter) -> Vec<(GameId, String)> {
    let (choices, _) = page.derived.choices();
    let mut games: Vec<(GameId, String)> = choices
        .list(Field::Game)
        .map(|list| {
            list.values
                .iter()
                .take(MOST)
                .filter_map(|choice| match &choice.pick {
                    Pick::Game(game) => Some((game.clone(), choice.label.clone())),
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default();
    for game in &filter.games {
        if !games.iter().any(|(held, _)| held == game) {
            games.push((game.clone(), game.as_str().to_owned()));
        }
    }
    games
}

/// Carries out a row's act on the collection's rules (module doc); `true` when the rule it
/// shows is gone and the popover closes.
fn apply(
    page: &mut Page<'_>,
    view: &mut View<'_>,
    now: f64,
    open: &mut Open,
    filter: &ClipFilter,
    act: Act,
) -> bool {
    let filter = filter.clone();
    let changed = match act {
        Act::Start(rule) => {
            let first_game = games(page, &filter).first().map(|(game, _)| game.clone());
            let first_kind = page
                .shelf
                .index
                .kinds()
                .iter()
                .find(|kind| !kind.is_streak())
                .map(|kind| kind.id.clone());
            let first_tag = page.tags.by_use().first().map(|held| held.tag.clone());
            let started = rules::started(
                filter,
                rule,
                (first_game, first_kind.as_deref(), first_tag.as_deref()),
            );
            open.rule = Some(rule);
            open.focus = Some(0);
            let Some(started) = started else {
                return false;
            };
            started
        }
        Act::Game(game) => rules::toggle_game(filter, game),
        Act::Event(kind) => rules::toggle_event(filter, &kind),
        Act::AtLeast(kind, count) => rules::set_at_least(filter, &kind, count),
        Act::Tag(tag) => rules::toggle_tag(filter, &tag),
        Act::AllTags(is_all) => rules::set_all_tags(filter, is_all),
        Act::SavedAs(kind) => rules::toggle_saved_as(filter, kind),
        Act::Favourite(is_starred) => {
            let next = if filter.favourite == Some(is_starred) { None } else { Some(is_starred) };
            rules::set_favourite(filter, next)
        }
        Act::LastDays(days) => rules::set_last_days(filter, Some(days)),
        Act::Place(place) => rules::toggle_place(filter, place),
        Act::Clear => {
            let Some(rule) = open.rule else { return true };
            rules::cleared(filter, rule)
        }
    };
    let id = open.collection;
    super::change(page, view, now, |collections| collections.set_filter(id, Some(changed)));
    let kept = page.shelf.collections().get(id).and_then(|held| held.filter());
    open.rule.is_some_and(|rule| kept.is_none_or(|kept| !rule.is_set(kept)))
}
