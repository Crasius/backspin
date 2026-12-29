//! The Add-ons page: every add-on once, by what it is for ([`Shelf`]), as the settings pages are
//! laid out: two columns of cards that stack in a narrow window.
//!
//! A row has the add-on's icon, its name, one sentence of what the user gets, and its switch. The
//! rest is a click away (`super::details`). While an add-on has a problem its row says that instead
//! of the sentence; nothing else on the page changes with what an add-on does, so it stays calm.
//!
//! The contract-2 storage add-ons stand under Storage with rows of their own
//! (`crate::app::addons::ui::list`) until they moved over.

use backspin_contract::link::{AddonState, Condition};
use backspin_contract::place::Place;
use bsp_i18n::{Text, t, text};
use egui::accesskit::Role;
use egui::{Align, Color32, Layout, Rect, Sense, Ui, UiBuilder, WidgetInfo, pos2};
use ui_theme::text::line;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, icons};
use ui_widgets::controls::buttons::Button;
use ui_widgets::controls::chips::Tone;
use ui_widgets::controls::toggles::{switch, switch_disabled};
use ui_widgets::layout::page as frame;
use ui_widgets::layout::panel::{self, Rows, card};
use ui_widgets::{feedback::states, glyph};

use super::line::State;
use super::sentences;

/// The page's title.
pub const TITLE: Text = text!("addon.title");
/// Between a row's icon and its words, and between the parts at its right end.
const GAP: f32 = tokens::SPACE_M;

/// What the user asked of the Add-ons page or of one add-on's.
#[derive(Clone, Debug, PartialEq)]
pub enum Asked {
    /// The page of this add-on.
    Open(String),
    Switch(String, bool),
    StartAgain(String),
    /// Try to reach the host again.
    StartHost,
    /// Pick the folder of an add-on from elsewhere.
    Add,
    /// Take an add-on out, after the question.
    Remove(String),
    /// Hide or show pieces that stand as one: add-on, contributions, whether they show.
    Pieces(String, Vec<String>, bool),
    /// The settings where the user picks the app's colours.
    Colours,
    Allow(String, backspin_contract::package::Permission, bool),
    /// An add-on's page in the settings.
    Settings(String, String),
    Values(super::values::Changed),
}

/// What an add-on is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shelf {
    Clips,
    Games,
    Storage,
    Looks,
}

impl Shelf {
    pub fn of(addon: &AddonState) -> Self {
        let setup = &addon.package.setup;
        let pieces = &setup.contributions;
        // One that groups the clips of a game alone is that game's.
        let mut walls = pieces.iter().filter(|piece| piece.place == Place::Wall).peekable();
        let is_of_games = walls.peek().is_some() && walls.all(|piece| piece.game.is_some());
        if setup.theme.is_some() {
            Self::Looks
        } else if !setup.games.is_empty() || !addon.package.has_code || is_of_games {
            Self::Games
        } else if pieces.iter().any(|piece| piece.place == Place::Storage) {
            Self::Storage
        } else {
            Self::Clips
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::Clips => t!("addon.shelf.clips"),
            Self::Games => t!("addon.shelf.games"),
            Self::Storage => t!("addon.shelf.storage"),
            Self::Looks => t!("addon.shelf.looks"),
        }
    }
}

/// An add-on's icon.
pub fn icon(addon: &AddonState) -> icons::Icon {
    let own = addon.package.icon.as_ref().and_then(|icon| icons::Icon::named(&icon.0));
    own.unwrap_or(match Shelf::of(addon) {
        Shelf::Clips => icons::STACK,
        Shelf::Games => icons::GAME_CONTROLLER,
        Shelf::Storage => icons::CLOUD,
        Shelf::Looks => icons::PALETTE,
    })
}

/// The page's head: its title, and the way to an add-on from elsewhere once there is one.
pub fn head(ui: &mut Ui, has_addons: bool) -> Option<Asked> {
    let row = ui.available_rect_before_wrap();
    let layout = Layout::right_to_left(Align::Center);
    let mut end = ui.new_child(UiBuilder::new().max_rect(row).layout(layout));
    let adds = has_addons && Button::subtle(t!("addon.add")).show(&mut end).clicked();
    let room = row.with_max_x(end.min_rect().left() - tokens::HEAD_GAP);
    let layout = Layout::left_to_right(Align::Center);
    let mut start = ui.new_child(UiBuilder::new().max_rect(room).layout(layout));
    panel::head_title(&mut start, TITLE.get());
    ui.advance_cursor_after_rect(row);
    adds.then_some(Asked::Add)
}

/// Draws the page into `ui`; `state` is how the host stands. `below` draws what still stands
/// under Storage from the contract before.
pub fn show(
    ui: &mut Ui,
    (addons, is_known, state): (&[AddonState], bool, &State),
    below: Option<&mut dyn FnMut(&mut Ui)>,
) -> Option<Asked> {
    let mut asked = None;
    frame::area("add-ons").show(ui, |ui| {
        ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
        if let (false, State::Down(why)) = (is_known, state) {
            let ways = states::Ways::one(t!("addon.try_again"));
            let words = (t!("addon.no_host"), why.said());
            if states::error(ui, (words.0, &words.1), ways).is_some() {
                asked = Some(Asked::StartHost);
            }
            return;
        }
        if !is_known && !matches!(state, State::Quiet) {
            // The host answers within a moment: nothing jumps in its place meanwhile.
            return;
        }
        if addons.is_empty() && below.is_none() {
            if states::empty(
                ui,
                icons::STACK,
                (t!("addon.none"), t!("addon.none_why")),
                states::Ways::one(t!("addon.add")),
            )
            .is_some()
            {
                asked = Some(Asked::Add);
            }
            return;
        }
        shelves(ui, addons, below, &mut asked);
    });
    asked
}

/// The add-ons of a shelf by name, as they stand whatever is switched.
fn on(addons: &[AddonState], shelf: Shelf) -> Vec<&AddonState> {
    let mut on: Vec<&AddonState> =
        addons.iter().filter(|addon| Shelf::of(addon) == shelf).collect();
    on.sort_by_key(|addon| addon.package.name.to_lowercase());
    on
}

/// What both columns of the list need: where a click goes, and what stands below Storage.
struct Sides<'a, 'b> {
    asked: &'a mut Option<Asked>,
    below: Option<&'a mut (dyn FnMut(&mut Ui) + 'b)>,
}

fn shelves<'a>(
    ui: &mut Ui,
    addons: &[AddonState],
    below: Option<&'a mut (dyn FnMut(&mut Ui) + '_)>,
    asked: &'a mut Option<Asked>,
) {
    let [clips, games, storage, looks] = [Shelf::Clips, Shelf::Games, Shelf::Storage, Shelf::Looks]
        .map(|shelf| (shelf, on(addons, shelf)));
    let mut state = Sides { asked, below };
    let right = |ui: &mut Ui, state: &mut Sides<'_, '_>| {
        group(ui, &games, state.asked);
        let has_more = state.below.is_some();
        let has_storage = !storage.1.is_empty() || has_more;
        if has_storage {
            space(ui, !games.1.is_empty());
            panel::group_title(ui, Shelf::Storage.title());
        }
        if !storage.1.is_empty() {
            rows(ui, &storage.1, state.asked);
        }
        if let Some(below) = &mut state.below {
            if !storage.1.is_empty() {
                ui.add_space(tokens::SPACE_S);
            }
            below(ui);
        }
        if !looks.1.is_empty() {
            space(ui, !games.1.is_empty() || has_storage);
            group(ui, &looks, state.asked);
        }
    };
    let left = |ui: &mut Ui, state: &mut Sides<'_, '_>| group(ui, &clips, state.asked);
    let has_right = !(games.1.is_empty() && storage.1.is_empty() && looks.1.is_empty())
        || state.below.is_some();
    if clips.1.is_empty() {
        right(ui, &mut state);
    } else {
        frame::columns(ui, &mut state, frame::CARD_MIN, left, has_right.then_some(right));
    }
}

fn space(ui: &mut Ui, is_needed: bool) {
    if is_needed {
        ui.add_space(frame::LINE_GAP);
    }
}

fn group(ui: &mut Ui, (shelf, addons): &(Shelf, Vec<&AddonState>), asked: &mut Option<Asked>) {
    if addons.is_empty() {
        return;
    }
    panel::group_title(ui, shelf.title());
    rows(ui, addons, asked);
}

fn rows(ui: &mut Ui, addons: &[&AddonState], asked: &mut Option<Asked>) {
    card(ui, None, |ui, rows| {
        for (index, addon) in addons.iter().enumerate() {
            let ends = (index == 0, index + 1 == addons.len());
            if let Some(picked) = row(ui, rows, addon, ends) {
                *asked = Some(picked);
            }
        }
    });
}

fn row(ui: &mut Ui, rows: &mut Rows, addon: &AddonState, ends: (bool, bool)) -> Option<Asked> {
    let palette = theme::palette(ui.ctx());
    let (id, name) = (&addon.package.id, addon.package.name.as_str());
    let trouble = sentences::trouble(addon);
    let (rect, has_line, response) = rows.clickable(ui, tokens::SETTINGS_ROW, ends);
    let label = t!("addon.about", name);
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, &label));
    let inner = panel::row_inner(rect, has_line);
    let ink = if addon.is_on { palette.text_strong } else { palette.text_secondary };
    let center = pos2(inner.left() + tokens::ICON_LARGE / 2.0, inner.center().y);
    glyph::paint(ui, icon(addon), center, tokens::ICON_LARGE, ink);

    let layout = Layout::right_to_left(Align::Center);
    let mut controls = ui.new_child(UiBuilder::new().id_salt(id).max_rect(inner).layout(layout));
    controls.spacing_mut().item_spacing.x = GAP;
    let (opens, _) = controls.allocate_exact_size(egui::Vec2::splat(tokens::ICON), Sense::hover());
    let quiet = if response.hovered() { palette.text_primary } else { palette.text_faint };
    glyph::paint(ui, icons::CARET_RIGHT, opens.center(), tokens::ICON, quiet);
    let mut asked = None;
    if matches!(addon.condition, Condition::Cannot(_)) {
        switch_disabled(&mut controls, false, name);
    } else {
        let mut is_on = addon.is_on;
        if switch(&mut controls, &mut is_on, name).changed() {
            asked = Some(Asked::Switch(id.clone(), is_on));
        }
        let can_start = trouble.as_ref().is_some_and(|trouble| trouble.can_start);
        let again = t!("addon.start_again");
        let named = t!("addon.start_again_of", name);
        if can_start && Button::secondary(again).named(&named).show(&mut controls).clicked() {
            asked = Some(Asked::StartAgain(id.clone()));
        }
    }
    let left = inner.left() + tokens::ICON_LARGE + GAP;
    let room = Rect::from_min_max(
        pos2(left, inner.top()),
        pos2(controls.min_rect().left() - GAP, inner.bottom()),
    );
    let (words, ink) = match &trouble {
        Some(trouble) => (trouble.words.as_str(), palette.warning),
        None => (addon.package.description.as_str(), palette.text_secondary),
    };
    two_lines(ui, room, name, (words, ink));
    asked.or_else(|| response.clicked().then(|| Asked::Open(id.clone())))
}

/// A name over a line in the middle of `room`; a line that is cut says the whole on hover.
pub fn two_lines(ui: &Ui, room: Rect, name: &str, (words, ink): (&str, Color32)) {
    let palette = theme::palette(ui.ctx());
    let width = room.width().max(0.0);
    let title = line(ui, name, TypeRole::Label.font(), palette.text_primary, width);
    if words.is_empty() {
        let at = pos2(room.left(), room.center().y - title.size().y / 2.0);
        ui.painter().galley(at, title, palette.text_primary);
        return;
    }
    let below = line(ui, words, TypeRole::Small.font(), ink, width);
    let height = title.size().y + panel::HINT_GAP + below.size().y;
    let top = room.center().y - height / 2.0;
    let at = pos2(room.left(), top + title.size().y + panel::HINT_GAP);
    let id = ui.scope_id().with(("add-on line", name, words));
    let response = ui.interact(Rect::from_min_size(at, below.size()), id, Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, words));
    if below.elided {
        response.on_hover_text(words);
    }
    ui.painter().galley(pos2(room.left(), top), title, palette.text_primary);
    ui.painter().galley(at, below, ink);
}

/// The line of a problem with its way out, in a card of its own.
pub fn trouble_card(ui: &mut Ui, addon: &AddonState) -> Option<Asked> {
    let trouble = sentences::trouble(addon)?;
    let fix = trouble.can_start.then(|| t!("addon.start_again"));
    let pressed = card(ui, None, |ui, _| panel::message(ui, &trouble.words, Tone::Warning, fix));
    pressed.then(|| Asked::StartAgain(addon.package.id.clone()))
}
