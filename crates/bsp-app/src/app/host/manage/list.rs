//! The settings' Add-ons page: every add-on, under the app's page head, as one list by name in the
//! settings pages' frame (`ui_widgets::layout::page`), so that twenty add-ons read at a glance.
//!
//! - **A row** has the add-on's icon, its name, one line under it, its switch and a chevron. The
//!   line says what the add-on is for; while the add-on has something to say (it works, waits,
//!   stopped, or cannot run here) it says that instead. An add-on that stopped has "Start again"
//!   beside its switch.
//! - **A click on the row** opens its details under it, one add-on at a time: everything the add-on
//!   may do with its exact rule (`super::rules`) and the servers it connects to, its version, the
//!   way to its page and "Uninstall" (`super::uninstall`).
//!
//! The list is the host's, which starts for it. A host that does not start says why, with "Start
//! again".

use backspin_contract::link::{AddonState, Condition};
use bsp_i18n::{Text, t, text};
use bsp_ipc::storage::message::status::{Activity, Status};
use egui::accesskit::Role;
use egui::{Align, Id, Layout, Rect, Sense, Ui, UiBuilder, WidgetInfo, pos2, vec2};
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, icons};
use ui_widgets::controls::buttons::Button;
use ui_widgets::controls::chips::Tone;
use ui_widgets::controls::toggles::{switch, switch_disabled};
use ui_widgets::glyph;
use ui_widgets::layout::page as frame;
use ui_widgets::layout::panel::{self, Rows, card};

use super::details;
use super::values::Changed;
use crate::app::host::line::State;
use crate::app::nav::Page;

/// The page's title, which the app's page head shows.
pub const TITLE: Text = text!("addons.title");
const NONE: Text = text!("addons.none");
/// Between a row's icon and its words, and between the controls at its right end.
const GAP: f32 = tokens::SPACE_M;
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
    Values(Changed),
}

/// One add-on as the page shows it.
pub struct Shown<'a> {
    pub addon: &'a AddonState,
    /// Its page, when it has one that can be opened now.
    pub page: Option<Page>,
    /// How a storage that runs is doing.
    pub status: Option<Status>,
}

/// Draws `shown` into `ui` (module doc); `host` is how the host stands, and whether it said what
/// there is.
pub fn show(
    ui: &mut Ui,
    mut shown: Vec<Shown<'_>>,
    (host, is_known): (&State, bool),
) -> Option<Asked> {
    shown.sort_by_key(|own| own.addon.package.name.to_lowercase());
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
        card(ui, None, |ui, rows| {
            let open_id = Id::unique("add-on details");
            let open: Option<String> = ui.data(|data| data.get_temp(open_id)).flatten();
            for (index, own) in shown.iter().enumerate() {
                let id = &own.addon.package.id;
                let is_open = open.as_ref() == Some(id);
                let ends = (index == 0, index + 1 == shown.len() && !is_open);
                let (is_clicked, picked) = row(ui, rows, host, own, (is_open, ends));
                if is_clicked {
                    let next = (!is_open).then(|| id.clone());
                    ui.data_mut(|data| data.insert_temp(open_id, next));
                }
                asked = picked.or(asked.take());
                if is_open {
                    asked = details::show(ui, own, text_left(ui)).or(asked.take());
                }
            }
        });
    });
    asked
}

/// Where the words of every row and its details begin, from the card's left edge.
fn text_left(ui: &Ui) -> f32 {
    ui.max_rect().left() + panel::ROW_PAD_X + tokens::ICON_LARGE + GAP
}

/// The row of `shown` (module doc), its details open (`is_open`), at the card's top or bottom
/// (`ends`): whether the row was clicked, and what the user asked.
fn row(
    ui: &mut Ui,
    rows: &mut Rows,
    host: &State,
    shown: &Shown<'_>,
    (is_open, ends): (bool, (bool, bool)),
) -> (bool, Option<Asked>) {
    let palette = theme::palette(ui.ctx());
    let (addon, package) = (shown.addon, &shown.addon.package);
    let line = line(host, shown);
    let (rect, has_line, response) = rows.clickable(ui, tokens::SETTINGS_ROW, ends);
    let label = t!("addons.details", name = &package.name);
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, &label));
    ui.ctx().accesskit_node_builder(response.id, |node| node.set_expanded(is_open));
    let inner = panel::row_inner(rect, has_line);
    let icon = package.icon.as_ref().and_then(|icon| icons::Icon::named(&icon.0));
    let icon = icon.unwrap_or(icons::SLIDERS_HORIZONTAL);
    let center = pos2(inner.left() + tokens::ICON_LARGE / 2.0, inner.center().y);
    glyph::paint(ui, icon, center, tokens::ICON_LARGE, palette.text_strong);

    let caret = if is_open { icons::CARET_UP } else { icons::CARET_DOWN };
    let center = pos2(inner.right() - tokens::ICON / 2.0, inner.center().y);
    glyph::paint(ui, caret, center, tokens::ICON, palette.text_secondary);

    let room = inner.with_max_x(inner.right() - tokens::ICON - GAP);
    let layout = Layout::right_to_left(Align::Center);
    let mut controls =
        ui.new_child(UiBuilder::new().id_salt(&package.id).max_rect(room).layout(layout));
    controls.spacing_mut().item_spacing.x = GAP;
    let mut asked = None;
    if matches!(addon.condition, Condition::Cannot(_)) {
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
    let right = controls.min_rect().left() - GAP;
    words(ui, (text_left(ui), right, inner.center().y), &package.name, &line);
    (response.clicked(), asked)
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
