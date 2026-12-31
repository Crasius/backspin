//! The settings' Add-ons page: every add-on, under the app's page head, in the settings pages' frame
//! (`ui_widgets::layout::page`), so that twenty add-ons read at a glance.
//!
//! - **Groups** say what the add-ons in them are for ([`Group`]). The app reads that from what an
//!   add-on brings, so no author picks a word and none can stand in the wrong place. In a group they
//!   stand by name. Games, by far the most, have the left column and the others the right one.
//! - **A row** has the add-on's icon, for a game its picture, then its name, one line under it, its
//!   switch and a chevron. A game that is off has its picture faint. The line says what the add-on is
//!   for; while the add-on has something to say (it works, waits, stopped, rests, or cannot run here)
//!   it says that instead. An add-on that stopped has "Start again" beside its switch, and one that
//!   rests because another one is off has "Switch it on" (`super::others`), or the way to the
//!   version it needs (`super::updates`).
//! - **Newer versions** stand over the groups once the user looked for them (`super::updates`).
//! - **A click on the row** opens its details under it, one add-on at a time: everything the add-on
//!   may do with its exact rule (`super::rules`) and the servers it connects to, its version, the
//!   way to its page and "Uninstall" (`super::uninstall`).
//!
//! The list is the host's, which starts for it. A host that does not start says why, with "Start
//! again".

use backspin_contract::link::{AddonState, Condition, Updates};
use backspin_contract::package::{Package, Setup};
use backspin_contract::place::Place;
use bsp_i18n::{Text, t, text};
use bsp_ipc::storage::message::status::{Activity, Status};
use egui::accesskit::Role;
use egui::{
    Align, Align2, Color32, Context, Id, Layout, Rect, Response, Sense, TextureHandle, Ui,
    UiBuilder, Vec2, WidgetInfo, pos2, vec2,
};
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, icons};
use ui_widgets::controls::buttons::Button;
use ui_widgets::controls::chips::Tone;
use ui_widgets::controls::filmstrip::cover_uv;
use ui_widgets::controls::toggles::{switch, switch_disabled};
use ui_widgets::glyph;
use ui_widgets::layout::page as frame;
use ui_widgets::layout::panel::{self, Rows, card};

use super::details;
use super::values::Changed;
use super::{others, updates};
use crate::app::host::line::State;
use crate::app::nav::Page;

/// The page's title, which the app's page head shows.
pub const TITLE: Text = text!("addons.title");
const NONE: Text = text!("addons.none");
const GAMES: Text = text!("addons.groups.games");
const OVERLAYS: Text = text!("addons.groups.overlays");
const STORAGES: Text = text!("addons.groups.storages");
const LIBRARY: Text = text!("addons.groups.library");
const MORE: Text = text!("addons.groups.more");
/// Between a row's icon and its words, and between the controls at its right end.
const GAP: f32 = tokens::SPACE_M;
/// A game's picture in a row: Steam's header (460 by 215) as high as the row allows.
const PICTURE: Vec2 = vec2(86.0, 40.0);
/// How much is left of the picture of a game that is off.
const FAINT: f32 = 0.4;
/// Between a row's name and the line under it, as in every settings row.
const HINT_GAP: f32 = panel::HINT_GAP;

/// What the user asked of the Add-ons page or of one add-on's.
#[derive(Clone, Debug, PartialEq)]
pub enum Asked {
    /// The page an add-on has.
    Open(Page),
    Switch(String, bool),
    /// Start the add-on again.
    Restart(String),
    /// Try to reach the host again.
    StartHost,
    /// Uninstall the add-on, after the question.
    Uninstall(String),
    /// Look for newer versions (`super::updates`).
    LookForUpdates,
    /// Install the newest version of each of these, in this order.
    Update(Vec<String>),
    /// Install an add-on from a file.
    InstallFile,
    /// Take the update of the add-on out: the version that came with Backspin counts again.
    GoBack(String),
    Values(Changed),
}

/// One add-on as the page shows it.
pub struct Shown<'a> {
    pub addon: &'a AddonState,
    /// Its page, when it has one that can be opened now.
    pub page: Option<Page>,
    /// How a storage that runs is doing.
    pub status: Option<Status>,
    /// The picture of its game, once it is read; the icon stands in its place until then.
    pub picture: Option<TextureHandle>,
}

/// What an add-on is for (module doc), in the order the groups stand on the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Group {
    /// It brings a game.
    Games,
    /// It draws over the picture of a clip.
    Overlays,
    /// It keeps clips elsewhere.
    Storages,
    /// It works on the wall of clips or on the details of one.
    Library,
    More,
}

impl Group {
    fn of(setup: &Setup) -> Self {
        let is_in =
            |places: &[Place]| setup.contributions.iter().any(|c| places.contains(&c.place));
        if !setup.games.is_empty() {
            Self::Games
        } else if setup.is_storage() {
            Self::Storages
        } else if is_in(&[Place::Overlay]) {
            Self::Overlays
        } else if is_in(&LIBRARY_PLACES) {
            Self::Library
        } else {
            Self::More
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::Games => GAMES,
            Self::Overlays => OVERLAYS,
            Self::Storages => STORAGES,
            Self::Library => LIBRARY,
            Self::More => MORE,
        }
        .get()
    }
}

/// Where an add-on for the library stands.
const LIBRARY_PLACES: [Place; 8] = [
    Place::Wall,
    Place::WallHead,
    Place::WallTool,
    Place::Rail,
    Place::Card,
    Place::ClipMenu,
    Place::GroupMenu,
    Place::Details,
];

/// Draws `shown` into `ui` (module doc); `host` is how the host stands, and whether it said what
/// there is. `newer` is what there is beyond that, and of which add-on a page is open.
pub fn show(
    ui: &mut Ui,
    mut shown: Vec<Shown<'_>>,
    (host, is_known): (&State, bool),
    (updates, opens): (&Updates, &dyn Fn(&str) -> bool),
) -> Option<Asked> {
    shown.sort_by_key(|own| (group_of(own), own.addon.package.name.to_lowercase()));
    let all: Vec<&AddonState> = shown.iter().map(|own| own.addon).collect();
    let mut asked = None;
    frame::area("addons page").show(ui, |ui| {
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        if let (false, State::Down(why)) = (is_known, host) {
            let words = t!("addons.stopped_why", why = &why.said());
            if panel::message(ui, &words, Tone::Warning, Some(t!("start_again"))) {
                asked = Some(Asked::StartHost);
            }
            return;
        }
        if shown.is_empty() {
            // The host answers within a moment: nothing says there are none meanwhile.
            if is_known || matches!(host, State::Quiet) {
                panel::message(ui, NONE.get(), Tone::Neutral, None);
            }
            return;
        }
        asked = updates::block(ui, updates, &all, opens);
        let all = &(host, updates, &all[..]);
        let groups: Vec<_> = shown.chunk_by(|a, b| group_of(a) == group_of(b)).collect();
        // One kind alone has the whole width.
        let games = usize::from(groups.len() > 1 && group_of(&shown[0]) == Group::Games);
        let (left, right) = groups.split_at(games);
        if left.is_empty() {
            stack(ui, all, right, &mut asked);
            return;
        }
        let right = |ui: &mut Ui, asked: &mut _| stack(ui, all, right, asked);
        let left = |ui: &mut Ui, asked: &mut _| stack(ui, all, left, asked);
        frame::columns(ui, &mut asked, frame::CARD_MIN, left, Some(right));
    });
    asked
}

fn group_of(shown: &Shown<'_>) -> Group {
    Group::of(&shown.addon.package.setup)
}

/// Where it stands whose details are open: one add-on's at a time, over all groups.
fn open_id() -> Id {
    Id::unique("add-on details")
}

/// Opens the details of the add-on `id`.
pub fn open(ctx: &Context, id: &str) {
    ctx.data_mut(|data| data.insert_temp(open_id(), Some(id.to_owned())));
}

/// What a row goes by beside its own add-on: how the host stands, what there is beyond what is here,
/// and the add-ons in every group.
type Around<'a> = (&'a State, &'a Updates, &'a [&'a AddonState]);

/// `groups` one under the other, each a card under its title.
fn stack(ui: &mut Ui, around: &Around<'_>, groups: &[&[Shown<'_>]], asked: &mut Option<Asked>) {
    let open: Option<String> = ui.data(|data| data.get_temp(open_id())).flatten();
    for (at, group) in groups.iter().enumerate() {
        let Some(first) = group.first() else { continue };
        if at > 0 {
            ui.add_space(frame::LINE_GAP);
        }
        panel::group_title(ui, group_of(first).title());
        card(ui, None, |ui, rows| {
            for (index, own) in group.iter().enumerate() {
                let id = &own.addon.package.id;
                let is_open = open.as_ref() == Some(id);
                let ends = (index == 0, index + 1 == group.len() && !is_open);
                let (is_clicked, picked) = row(ui, rows, around, own, (is_open, ends));
                if is_clicked {
                    let next = (!is_open).then(|| id.clone());
                    ui.data_mut(|data| data.insert_temp(open_id(), next));
                }
                *asked = picked.or(asked.take());
                if is_open {
                    let left = text_left(ui, group_of(own));
                    *asked = details::show(ui, (own, around.2), left).or(asked.take());
                }
            }
        });
    }
}

/// Where the words of a row of `group` and its details begin, from the card's left edge.
fn text_left(ui: &Ui, group: Group) -> f32 {
    ui.max_rect().left() + panel::ROW_PAD_X + mark_size(group).x + GAP
}

/// The place of what stands before a name: a game's picture, or an icon.
fn mark_size(group: Group) -> Vec2 {
    match group {
        Group::Games => PICTURE,
        _ => Vec2::splat(tokens::ICON_LARGE),
    }
}

/// Draws the picture or the icon of `shown` (module doc) into `rect`.
fn mark(ui: &Ui, shown: &Shown<'_>, rect: Rect) {
    if let Some(picture) = &shown.picture {
        // Cut in the middle to fill its place, as on the page Games.
        let uv = cover_uv(rect.aspect_ratio(), picture.aspect_ratio());
        let tint = if shown.addon.is_on { 1.0 } else { FAINT };
        egui::Image::new((picture.id(), rect.size()))
            .uv(uv)
            .tint(Color32::WHITE.gamma_multiply(tint))
            .corner_radius(tokens::RADIUS_SMALL)
            .paint_at(ui, rect);
        return;
    }
    icon(ui, shown.addon, rect);
}

fn icon(ui: &Ui, addon: &AddonState, rect: Rect) {
    let ink = theme::palette(ui.ctx()).text_strong;
    glyph::paint(ui, icon_of(&addon.package), rect.center(), tokens::ICON_LARGE, ink);
}

/// The icon of an add-on.
pub(super) fn icon_of(package: &Package) -> icons::Icon {
    let own = package.icon.as_ref().and_then(|icon| icons::Icon::named(&icon.0));
    own.unwrap_or(icons::SLIDERS_HORIZONTAL)
}

/// The row of `shown` (module doc), its details open (`is_open`), at the card's top or bottom
/// (`ends`): whether the row was clicked, and what the user asked.
fn row(
    ui: &mut Ui,
    rows: &mut Rows,
    (host, updates, _): &Around<'_>,
    shown: &Shown<'_>,
    (is_open, ends): (bool, (bool, bool)),
) -> (bool, Option<Asked>) {
    let (addon, package) = (shown.addon, &shown.addon.package);
    let line = line(host, shown);
    let (rect, has_line, response) = rows.clickable(ui, tokens::SETTINGS_ROW, ends);
    let label = t!("addons.details", name = &package.name);
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, &label));
    ui.ctx().accesskit_node_builder(response.id, |node| node.set_expanded(is_open));
    let inner = panel::row_inner(rect, has_line);
    let group = group_of(shown);
    let place = Align2::LEFT_CENTER.anchor_size(inner.left_center(), mark_size(group));
    mark(ui, shown, place);

    let room = inner.with_max_x(caret(ui, inner, is_open));
    let layout = Layout::right_to_left(Align::Center);
    let mut controls =
        ui.new_child(UiBuilder::new().id_salt(&package.id).max_rect(room).layout(layout));
    controls.spacing_mut().item_spacing.x = GAP;
    let mut asked = None;
    if addon.rests.is_none() && matches!(addon.condition, Condition::Cannot(_)) {
        switch_disabled(&mut controls, false, &package.name);
    } else {
        let mut is_on = addon.is_on;
        if switch(&mut controls, &mut is_on, &package.name).changed() {
            asked = Some(Asked::Switch(package.id.clone(), is_on));
        }
    }
    if line.is_stopped && Button::secondary(t!("start_again")).show(&mut controls).clicked() {
        asked = Some(match host {
            State::Down(_) => Asked::StartHost,
            _ => Asked::Restart(package.id.clone()),
        });
    }
    if let Some(rests) = &addon.rests {
        asked = others::mends(&mut controls, (&package.id, rests), updates).or(asked);
    }
    let right = controls.min_rect().left() - GAP;
    words(ui, (text_left(ui, group), right, inner.center().y), &package.name, &line);
    (response.clicked(), asked)
}

/// Draws whether a row is open at the right end of `inner`; where the room before it ends.
fn caret(ui: &Ui, inner: Rect, is_open: bool) -> f32 {
    let ink = theme::palette(ui.ctx()).text_secondary;
    let caret = if is_open { icons::CARET_UP } else { icons::CARET_DOWN };
    let center = pos2(inner.right() - tokens::ICON / 2.0, inner.center().y);
    glyph::paint(ui, caret, center, tokens::ICON, ink);
    inner.right() - tokens::ICON - GAP
}

/// The row of `addon` in a question: its icon and its name over `line`, and the click that opens what
/// stands under it.
pub(super) fn folded(
    ui: &mut Ui,
    rows: &mut Rows,
    addon: &AddonState,
    (line, is_open, ends): (&str, bool, (bool, bool)),
) -> Response {
    let package = &addon.package;
    let (rect, has_line, response) = rows.clickable(ui, tokens::SETTINGS_ROW, ends);
    let label = format!("{}, {line}", package.name);
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, &label));
    ui.ctx().accesskit_node_builder(response.id, |node| node.set_expanded(is_open));
    let inner = panel::row_inner(rect, has_line);
    let size = Vec2::splat(tokens::ICON_LARGE);
    icon(ui, addon, Align2::LEFT_CENTER.anchor_size(inner.left_center(), size));
    let (left, right) = (inner.left() + size.x + GAP, caret(ui, inner, is_open));
    let line = Line::quiet(line.to_owned());
    words(ui, (left, right, inner.center().y), &package.name, &line);
    response
}

/// A row's name and the line under it, from `left` to `right` around `middle`. A line that is cut
/// says the whole as its tooltip.
fn words(ui: &Ui, (left, right, middle): (f32, f32, f32), name: &str, line: &Line) {
    let palette = theme::palette(ui.ctx());
    let room = (right - left).max(0.0);
    let ink = if line.is_warning { palette.warning } else { palette.text_secondary };
    let title = ui_theme::text::line(ui, name, TypeRole::Label.font(), palette.text_primary, room);
    let below = ui_theme::text::line(ui, &line.words, TypeRole::Small.font(), ink, room);
    let height = title.size().y + HINT_GAP + below.size().y;
    let top = middle - height / 2.0;
    let at = pos2(left, top + title.size().y + HINT_GAP);
    let place = Rect::from_min_size(at, below.size());
    let response = ui.interact(place, ui.scope_id().with(("add-on line", name)), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, &line.words));
    if below.elided {
        response.on_hover_text(&line.words);
    }
    ui.painter().galley(pos2(left, top), title, palette.text_primary);
    ui.painter().galley(at, below, ink);
}

/// The line under an add-on's name.
struct Line {
    words: String,
    is_warning: bool,
    /// It runs no more and can be started again.
    is_stopped: bool,
}

impl Line {
    fn quiet(words: String) -> Self {
        Self { words, is_warning: false, is_stopped: false }
    }

    fn stopped(words: String) -> Self {
        Self { words, is_warning: true, is_stopped: true }
    }
}

/// What the line under the name of `shown` says (module doc).
fn line(host: &State, shown: &Shown<'_>) -> Line {
    let addon = shown.addon;
    let about = || Line::quiet(addon.package.description.clone());
    match &addon.condition {
        Condition::Cannot(why) => Line { words: why.clone(), is_warning: true, is_stopped: false },
        _ if !addon.is_on => about(),
        Condition::Stopped(why) | Condition::Paused(why) => {
            Line::stopped(t!("addons.stopped_why", why))
        }
        Condition::Resting | Condition::Working => match host {
            State::Starting => Line::quiet(t!("starting").to_owned()),
            State::Down(_) => Line::stopped(t!("addons.idle").to_owned()),
            State::Up(_) | State::Quiet if addon.storage.is_none() && is_storage(addon) => {
                Line::quiet(t!("addons.not_set_up").to_owned())
            }
            State::Up(_) | State::Quiet => {
                shown.status.as_ref().and_then(status).map_or_else(about, Line::quiet)
            }
        },
    }
}

/// Whether clips can go to it, once it is set up.
fn is_storage(addon: &AddonState) -> bool {
    addon.package.setup.is_storage()
}

/// A running add-on's status in a sentence, when it has something to say.
fn status(status: &Status) -> Option<String> {
    match status.activity {
        Activity::Working => Some(t!("addons.working").to_owned()),
        Activity::Waiting => status.waits_for.as_ref().map(|why| t!("addons.waiting", why = why)),
        Activity::Paused => Some(t!("addons.paused").to_owned()),
        Activity::Stopped => Some(status.last_problem.as_ref().map_or_else(
            || t!("addons.stopped").to_owned(),
            |problem| t!("addons.stopped_problem", problem = &problem.message),
        )),
        Activity::Off => Some(t!("addons.not_set_up").to_owned()),
    }
}
