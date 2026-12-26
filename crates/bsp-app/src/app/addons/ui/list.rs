//! The settings' Add-ons page: every package discovery found, under the app's page head, as one
//! list by name in the settings pages' frame (`ui_widgets::layout::page`), so that fifteen add-ons
//! read at a glance.
//!
//! - **A row** has the add-on's icon, its name, one line under it, its switch and a chevron. The
//!   line says what the add-on is for; while the add-on has something to say (it works, waits,
//!   stopped, or cannot run here) it says that instead. An add-on that stopped has "Start again"
//!   beside its switch.
//! - **A click on the row** opens its details under it, one add-on at a time: everything the add-on
//!   may do with its exact rule (`bsp_addon::manifest`, What it may do) and the servers it connects
//!   to, its version, the way to its page and "Uninstall" (`super::uninstall`).
//!
//! Nothing here starts or stops a program itself: the switch is a setting, and the host follows
//! the settings.

use bsp_addon::manifest::{Hosts, Manifest, PermissionKind};
use bsp_addon::message::status::{Activity, Status};
use bsp_i18n::{Text, language, t, text};
use bsp_model::addon::AddonId;
use bsp_store::addons::Discovered;
use egui::accesskit::Role;
use egui::{Align, Id, Layout, Rect, Sense, Ui, UiBuilder, WidgetInfo, pos2, vec2};
use ui_settings::SettingsPage;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, icons};
use ui_widgets::controls::buttons::Button;
use ui_widgets::controls::chips::Tone;
use ui_widgets::controls::toggles::{switch, switch_disabled};
use ui_widgets::glyph;
use ui_widgets::layout::page as frame;
use ui_widgets::layout::panel::{self, Rows, card};

use super::super::Addons;
use super::super::link::LinkState;
use super::{details, page_icon, settings_pages, standing};

/// The page's title, which the app's page head shows.
pub const TITLE: Text = text!("addons.title");
const NONE: Text = text!("addons.none");
/// Between a row's icon and its words, and between the controls at its right end.
const GAP: f32 = tokens::SPACE_M;
/// Between a row's name and the line under it, as in every settings row.
const HINT_GAP: f32 = panel::HINT_GAP;

/// What the user asked of the page; a place is one of the host's list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Asked {
    /// Open the add-on page at this place.
    Open(usize),
    /// Start the add-on again.
    Restart(String),
    /// Uninstall the add-on at this place, after the question.
    Uninstall(usize),
}

/// One add-on as the page shows it.
pub(super) struct Shown<'a> {
    /// Its place in the host's list.
    pub at: usize,
    pub name: String,
    /// `None` for a manifest the base refused.
    pub manifest: Option<&'a Manifest>,
    /// Whether its page can be opened now.
    pub has_page: bool,
    found: &'a Discovered,
}

/// Draws the page into `ui` (module doc); the switches change `settings` at `now`.
pub fn show(ui: &mut Ui, addons: &Addons, settings: &mut SettingsPage, now: f64) -> Option<Asked> {
    let shown = by_name(addons);
    let mut asked = None;
    frame::area("addons page").show(ui, |ui| {
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        if shown.is_empty() {
            panel::message(ui, NONE.get(), Tone::Neutral, None);
            return;
        }
        card(ui, None, |ui, rows| {
            let open_id = Id::unique("add-on details");
            let open: Option<String> = ui.data(|data| data.get_temp(open_id)).flatten();
            for (index, addon) in shown.iter().enumerate() {
                let is_open = open.as_ref() == Some(&addon.name);
                let ends = (index == 0, index + 1 == shown.len() && !is_open);
                let state = (addons, &mut *settings, now);
                let (is_clicked, picked) = row(ui, rows, state, addon, (is_open, ends));
                if is_clicked {
                    let next = (!is_open).then(|| addon.name.clone());
                    ui.data_mut(|data| data.insert_temp(open_id, next));
                }
                asked = picked.or(asked.take());
                if is_open {
                    asked = details::show(ui, addon, text_left(ui)).or(asked.take());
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

/// The name of the add-on `found`: its folder's when the base refused its manifest.
pub(super) fn name_of(found: &Discovered) -> String {
    match &found.manifest {
        Ok(manifest) => manifest.name_in(language().tag).to_owned(),
        Err(_) => found.folder.file_name().unwrap_or_default().to_string_lossy().into_owned(),
    }
}

/// The host's add-ons by name.
fn by_name(addons: &Addons) -> Vec<Shown<'_>> {
    let pages = settings_pages(addons);
    let mut shown: Vec<Shown<'_>> = addons
        .listed()
        .iter()
        .enumerate()
        .map(|(at, found)| {
            let has_page = pages.iter().any(|(place, ..)| *place == at);
            let manifest = found.manifest.as_ref().ok();
            Shown { at, name: name_of(found), manifest, has_page, found }
        })
        .collect();
    shown.sort_by_key(|addon| addon.name.to_lowercase());
    shown
}

/// The row of `addon` (module doc), its details open (`is_open`), at the card's top or bottom
/// (`ends`): whether the row was clicked, and what the user asked.
fn row(
    ui: &mut Ui,
    rows: &mut Rows,
    (addons, settings, now): (&Addons, &mut SettingsPage, f64),
    addon: &Shown<'_>,
    (is_open, ends): (bool, (bool, bool)),
) -> (bool, Option<Asked>) {
    let palette = theme::palette(ui.ctx());
    let is_on = addon.found.id().is_some_and(|id| settings.settings().addons.enabled(id));
    let line = line(addons, addon, is_on);
    let (rect, has_line, response) = rows.clickable(ui, tokens::SETTINGS_ROW, ends);
    let label = t!("addons.details", name = &addon.name);
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, &label));
    ui.ctx().accesskit_node_builder(response.id, |node| node.set_expanded(is_open));
    let inner = panel::row_inner(rect, has_line);
    let icon = page_icon(addons, addon.at).unwrap_or(icons::SLIDERS_HORIZONTAL);
    let center = pos2(inner.left() + tokens::ICON_LARGE / 2.0, inner.center().y);
    glyph::paint(ui, icon, center, tokens::ICON_LARGE, palette.text_strong);

    let caret = if is_open { icons::CARET_UP } else { icons::CARET_DOWN };
    let center = pos2(inner.right() - tokens::ICON / 2.0, inner.center().y);
    glyph::paint(ui, caret, center, tokens::ICON, palette.text_secondary);

    let room = inner.with_max_x(inner.right() - tokens::ICON - GAP);
    let layout = Layout::right_to_left(Align::Center);
    let mut controls =
        ui.new_child(UiBuilder::new().id_salt(&addon.name).max_rect(room).layout(layout));
    controls.spacing_mut().item_spacing.x = GAP;
    let mut asked = None;
    if addon.found.runs_here() {
        let mut on = is_on;
        if switch(&mut controls, &mut on, &addon.name).changed()
            && let Some(id) = addon.found.id().and_then(AddonId::new)
        {
            settings.set_addon(id, on, now);
        }
    } else {
        switch_disabled(&mut controls, false, &addon.name);
    }
    if line.is_stopped && Button::secondary(t!("start_again")).show(&mut controls).clicked() {
        asked = addon.found.id().map(|id| Asked::Restart(id.to_owned()));
    }
    let right = controls.min_rect().left() - GAP;
    words(ui, (text_left(ui), right, inner.center().y), &addon.name, &line);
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

/// What the line under the name of `addon` says (module doc).
fn line(addons: &Addons, addon: &Shown<'_>, is_on: bool) -> Line {
    let warning = |words: String| Line { words, is_warning: true, is_stopped: false };
    let manifest = match &addon.found.manifest {
        Ok(manifest) => manifest,
        Err(why) => return warning(standing::refused(why)),
    };
    if let Some(why) = standing::sentence(manifest.standing()) {
        return warning(why.to_owned());
    }
    let about = || Line::quiet(manifest.description_in(language().tag).to_owned());
    if !is_on {
        return about();
    }
    let Some(link) = addons.link(&manifest.id) else {
        return Line::stopped(t!("addons.idle").to_owned());
    };
    match link.state() {
        LinkState::Connecting => Line::quiet(t!("starting").to_owned()),
        LinkState::Refused(why) => Line::stopped(t!("addons.refused", why = &why)),
        LinkState::Gone(why) => Line::stopped(t!("addons.stopped_why", why = &why)),
        LinkState::Ready => addons
            .status(&manifest.id)
            .and_then(|told| status(&told))
            .map_or_else(about, Line::quiet),
    }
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

/// The name of a kind of permission.
pub(super) fn kind(kind: PermissionKind) -> &'static str {
    match kind {
        PermissionKind::Network => t!("permission.network"),
        PermissionKind::Clips => t!("permission.clips"),
        PermissionKind::RemoveVideos => t!("permission.remove_videos"),
        PermissionKind::Credentials => t!("permission.credentials"),
        PermissionKind::Background => t!("permission.background"),
        PermissionKind::Browser => t!("permission.browser"),
        PermissionKind::GraphicsCard => t!("permission.graphics_card"),
        PermissionKind::Unknown => t!("permission.other"),
    }
}

/// The rule of a kind the add-on says without a sentence of its own.
pub(super) fn unsaid(kind: PermissionKind, manifest: &Manifest) -> &'static str {
    match (kind, &manifest.hosts) {
        (PermissionKind::Background, _) => t!("permission.in_background"),
        (_, Hosts::Loopback) => t!("permission.this_pc"),
        (_, Hosts::Configured) => t!("permission.configured"),
        _ => t!("permission.servers"),
    }
}
